// SPDX-License-Identifier: GPL-3.0-only
//! TubeCtrl for Linux phones: YouTube without ads, with SponsorBlock, Return YouTube Dislike and
//! DeArrow built in, on GTK4/libadwaita. Talks to YouTube's own InnerTube API (no sign-in) and
//! plays the streams with GStreamer.

/// A test or debug hook from the environment (`<APP>_TAB`, …): only in builds with the
/// `testhooks` feature; release builds don't read (or contain) them.
#[macro_export]
macro_rules! hook {
    ($name:literal) => {{
        #[cfg(feature = "testhooks")]
        let v = std::env::var($name);
        #[cfg(not(feature = "testhooks"))]
        let v: Result<String, std::env::VarError> = Err(std::env::VarError::NotPresent);
        v
    }};
}

mod data;
mod direct;
mod ext;
mod haptic;
mod i18n;
mod intact;
mod picsize;
mod player;
mod rt;
mod saved;
mod theme;
mod ui;
mod yt;

use std::sync::atomic::{AtomicBool, Ordering};

use adw::prelude::*;
use gtk::gio;

/// Started with --background (at login, for new-video notifications): no window.
static BACKGROUND: AtomicBool = AtomicBool::new(false);

/// TubeCtrl is on screen (or its window is open).
static FOREGROUND: AtomicBool = AtomicBool::new(false);

pub const APP_ID: &str = "com.vknxworks.TubeCtrl";

/// TUBECTRL_TEST=1: a separate instance for testing (its own app ID, keyring items and MPRIS
/// name; point HOME and the XDG folders at a temporary folder too). It never touches the TubeCtrl
/// you use or its library.
pub fn test_mode() -> bool {
    if !cfg!(feature = "testhooks") {
        return false;
    }
    static T: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *T.get_or_init(|| crate::hook!("TUBECTRL_TEST").ok().map(std::ffi::OsString::from).is_some())
}

/// A test instance or cargo test that talks to a local mock instead of YouTube.
pub fn test_mode_mocked() -> bool {
    hook!("TUBECTRL_INNERTUBE_BASE").is_ok()
}

/// The application ID (also the keyring items' "application" attribute).
pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.TubeCtrl.Test" } else { APP_ID }
}

pub fn set_foreground(on: bool) {
    FOREGROUND.store(on, Ordering::SeqCst);
}

#[allow(dead_code)]
pub fn is_foreground() -> bool {
    FOREGROUND.load(Ordering::SeqCst)
}

/// Background playback or new-video checks keep TubeCtrl running with the window closed.
pub fn background_busy() -> bool {
    player::is_playing_in_background() || data::notifier::wanted()
}

/// This program's path for desktop entries (autostart, web links): never the " (deleted)" that
/// /proc/self/exe shows while an update replaces the running file.
pub fn exe_path() -> String {
    let p = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let p = p.strip_suffix(" (deleted)").unwrap_or(&p).to_string();
    if p.is_empty() { "tubectrl".to_string() } else { p }
}

fn main() -> gtk::glib::ExitCode {
    // The sandbox child (YouTube's player code for "Fetch videos with my account"): reads one script,
    // runs it in a bare JavaScript engine, prints the result. Nothing else of TubeCtrl starts.
    if std::env::args().nth(1).as_deref() == Some(yt::sandbox::CHILD_ARG) {
        data::guard::harden_process();
        yt::sandbox::child_main();
    }
    // Before any thread is there.
    direct::keep();
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_env("TUBECTRL_LOG").unwrap_or_else(|_| "warn".into()))
        .init();
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // The library's key: asked for now, so it's there when the first screen needs it.
    data::sealed::again();
    // The sign-in too.
    data::account::again();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    gio::resources_register_include!("tubectrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app_id()).flags(gio::ApplicationFlags::HANDLES_OPEN | gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: TubeCtrl locks with it, except while something
        // plays (sound only goes on with the screen off).
        data::guard::on_screen_lock(|| {
            let playing = player::active().is_some_and(|p| p.state().play_when_ready);
            if data::lock::enabled() && data::lock::is_open() && !playing {
                ui::lock::lock_now();
            }
        });
        let p = data::prefs::load();
        // For checking screens on a device: TUBECTRL_THEME=light|dark|black overrides the setting.
        let theme = crate::hook!("TUBECTRL_THEME").unwrap_or(p.theme.clone());
        // Icons ship inside the binary, so the phone's icon theme needn't have them.
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/TubeCtrl/icons");
        }
        #[cfg(feature = "testhooks")]
        ui::soak::font("TUBECTRL_TEST_FONT");
        theme::init("/com/vknxworks/TubeCtrl", &theme, p.wallpaper_colour, p.reduce_transparency);
        ui::blurbar::set_enabled(!p.reduce_transparency);
        data::notifier::start();
        let quit = gio::SimpleAction::new("quit", None);
        let a = app.clone();
        quit.connect_activate(move |_, _| a.quit());
        app.add_action(&quit);
        // A tapped notification, desktop action or media control: "subscriptions", "watch/<id>", …
        let open = gio::SimpleAction::new("open", Some(gtk::glib::VariantTy::STRING));
        let a = app.clone();
        open.connect_activate(move |_, v| {
            if let Some(target) = v.and_then(|v| v.str().map(str::to_owned)) {
                activate(&a, true);
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, &target);
                }
            }
        });
        app.add_action(&open);
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().map(|a| a.to_string_lossy().to_string()).collect();
        let background = args.iter().any(|a| a == "--background");
        activate(app, !background && !BACKGROUND.swap(false, Ordering::SeqCst));
        // A link (youtube.com, youtu.be, vnd.youtube:) or a page ("--page=search").
        for a in args.iter().skip(1) {
            if let Some(target) = a.strip_prefix("--page=") {
                if let Some(w) = ui::window::Window::current() {
                    ui::open_target(&w, target);
                }
            } else if !a.starts_with("--") {
                if let Some(w) = ui::window::Window::current() {
                    ui::open_link(&w, a);
                }
            }
        }
        0.into()
    });
    app.connect_activate(|app| activate(app, !BACKGROUND.swap(false, Ordering::SeqCst)));
    app.connect_open(|app, files, _| {
        // Web links that aren't YouTube's (TubeCtrl takes web links when set to) go straight on
        // to the browser, without showing TubeCtrl.
        let mut ours = vec![];
        for f in files {
            let uri = f.uri().to_string();
            if yt::links::parse(&uri).is_none() && (uri.starts_with("http://") || uri.starts_with("https://")) {
                data::defaults::forward_to_browser(&uri);
            } else {
                ours.push(uri);
            }
        }
        if ours.is_empty() {
            return;
        }
        activate(app, true);
        let Some(w) = ui::window::Window::current() else { return };
        for u in ours {
            ui::open_link(&w, &u);
        }
    });
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--background") {
        args.remove(i);
        BACKGROUND.store(true, Ordering::SeqCst);
    }
    let code = app.run_with_args(&args);
    data::library::finish();
    code
}

fn activate(app: &adw::Application, show: bool) {
    if let Some(w) = ui::window::Window::current() {
        if show {
            w.present();
        }
        return;
    }
    let win = ui::window::Window::new(app);
    // Stay alive while the window is hidden (background playback, notifications); quits when nothing keeps it.
    std::mem::forget(app.hold());
    win.start();
    data::defaults::migrate();
    // Keeps the autostart entry right (its program path after an update, or gone when no bell is on).
    data::notifier::sync_autostart();
    // TUBECTRL_TEST_WEBLINKS=on|off (test mode, temporary XDG dirs): turns "Web links too" on or
    // off and prints who has https links after 3 s.
    if test_mode() {
        // TUBECTRL_TEST_PROFILES=1: lists the browser profiles sign-in would read (names only; no
        // cookies are read).
        if crate::hook!("TUBECTRL_TEST_PROFILES").is_ok() {
            let def = data::browser_cookies::default_app().and_then(|a| a.id()).map(|s| s.to_string());
            eprintln!("TEST profiles: default browser {def:?}");
            for b in data::browser_cookies::installed() {
                eprintln!("TEST profiles: {} ({}, {:?}): started={} cookie stores={:?}", b.name, b.id, b.family, data::browser_cookies::has_profile(&b), data::browser_cookies::cookie_files(&b));
            }
        }
        if let Ok(v) = crate::hook!("TUBECTRL_TEST_WEBLINKS") {
            eprintln!("TEST weblinks: before: {:?}", data::defaults::web_default());
            eprintln!("TEST weblinks: set {v}: {}", data::defaults::set_web_links(v == "on"));
            gtk::glib::timeout_add_seconds_local_once(3, || eprintln!("TEST weblinks: after: {:?} takes={}", data::defaults::web_default(), data::defaults::takes_web_links()));
        }
    }
    if show {
        win.present();
    }
    let a = app.clone();
    gtk::glib::timeout_add_seconds_local(20, move || {
        let visible = ui::window::Window::current().is_some_and(|w| w.widget().is_visible());
        if !visible && !background_busy() {
            a.quit();
            return gtk::glib::ControlFlow::Break;
        }
        gtk::glib::ControlFlow::Continue
    });
}
