// SPDX-License-Identifier: GPL-3.0-only
//! The one window: a navigation stack (tabs at the bottom, pushed screens on top), toasts, the
//! mini player, and the app lock watching when you leave and come back.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    overlay: gtk::Overlay,
    tabs: RefCell<Option<adw::ViewStack>>,
    /// Where the mini player goes on pushed screens (under them) and on the tabs (above the tab bar).
    bottom_slot: gtk::Box,
    home_slot: RefCell<Option<gtk::glib::WeakRef<gtk::Box>>>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
}

impl Window {
    pub fn new(app: &adw::Application) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        nav.set_vexpand(true);
        column.append(&nav);
        let bottom_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bottom_slot.add_css_class("mini-slot");
        column.append(&bottom_slot);
        toasts.set_child(Some(&column));
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&toasts));
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("TubeCtrl")
            .default_width(400)
            .default_height(800)
            .width_request(360)
            .height_request(120)
            .build();
        // (Otherwise it leaves nothing of the search below the field.)
        crate::ui::room::only_with(&win, &bottom_slot);
        crate::ui::cover::install(&win, &overlay);
        crate::ui::calm::dialogs(&win);
        crate::ui::inview::pages(&win);
        crate::ui::touchtext::install(&win);
        crate::ui::widgets::watch_press(&win);
        // Closing the window stops playback and quits, unless Background playback is on (then it
        // keeps playing, with the lock screen's media controls) or new-video checks keep TubeCtrl
        // running without a window (then nothing plays).
        // Closed screens are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        win.connect_close_request(|w| {
            crate::ui::shorts::closed();
            if !crate::data::prefs::load().background_play {
                crate::player::stop();
            }
            if crate::background_busy() {
                w.set_visible(false);
                crate::ui::lock::on_background();
                gtk::glib::Propagation::Stop
            } else {
                if let Some(a) = w.application() {
                    a.quit();
                }
                gtk::glib::Propagation::Proceed
            }
        });
        win.connect_is_active_notify(|w| {
            crate::set_foreground(w.is_active() || w.is_visible());
            if w.is_active() {
                crate::ui::lock::on_foreground();
                in_front_signed_in();
            } else {
                crate::ui::lock::on_background();
            }
        });
        win.connect_visible_notify(|w| {
            crate::set_foreground(w.is_visible());
            // Hidden without Background playback: pause.
            if !w.is_visible() && !crate::data::prefs::load().background_play {
                crate::player::pause_for_background();
            }
        });
        // Shorts: away for a while, then back (another app on top, or the phone asleep).
        win.connect_is_active_notify(|w| {
            if w.is_active() {
                crate::data::library::try_again();
                crate::data::account::again();
            }
            crate::ui::shorts::window_active(w.is_active() && !w.is_suspended());
        });
        win.connect_suspended_notify(|w| {
            // Another app on top, or the screen off, without Background playback: pause.
            if w.is_suspended() && !crate::data::prefs::load().background_play {
                crate::player::pause_for_background();
            }
            crate::ui::shorts::window_active(w.is_active() && !w.is_suspended());
        });
        crate::player::pause_on_screen_lock();
        // Sideways lists swipe by finger inside vertical pages (widgets::hrail).
        crate::ui::widgets::install_hswipe(&win);
        // TUBECTRL_WIDTHS=8 (test mode): every 8 s, prints the window's width and every shown widget
        // that sticks out past its right edge (or asks for more width than the window has).
        if crate::test_mode() {
            if let Some(secs) = crate::hook!("TUBECTRL_WIDTHS").ok().and_then(|v| v.parse::<u32>().ok()) {
                let ww = win.downgrade();
                gtk::glib::timeout_add_seconds_local(secs, move || {
                    let Some(win) = ww.upgrade() else { return gtk::glib::ControlFlow::Break };
                    let width = win.width() as f32;
                    let (min, _, _, _) = win.measure(gtk::Orientation::Horizontal, -1);
                    let mut bad = 0;
                    fn walk(w: &gtk::Widget, win: &adw::ApplicationWindow, width: f32, bad: &mut u32) {
                        if !w.is_mapped() {
                            return;
                        }
                        if let Some(b) = w.compute_bounds(win) {
                            if (b.x() + b.width() > width + 1.5 || b.x() < -1.5) && !w.is::<gtk::Scrollbar>() && w.ancestor(gtk::Scrollbar::static_type()).is_none() {
                                // Only the outermost offender of a branch (and not inside scrollers).
                                let mut in_rail = false;
                                let mut a = w.parent();
                                while let Some(x) = a {
                                    if x.has_css_class("hrail") || x.has_css_class("filter-chips") {
                                        in_rail = true;
                                        break;
                                    }
                                    a = x.parent();
                                }
                                if !in_rail {
                                    *bad += 1;
                                    eprintln!("WIDTHS: sticks out: {} {:?} x={} w={}", w.type_().name(), w.css_classes(), b.x(), b.width());
                                    return;
                                }
                            }
                        }
                        let mut c = w.first_child();
                        while let Some(ch) = c {
                            walk(&ch, win, width, bad);
                            c = ch.next_sibling();
                        }
                    }
                    walk(win.upcast_ref(), &win, width, &mut bad);
                    // And what asks for more width than the window has (the chain down to it).
                    fn mins(w: &gtk::Widget, width: i32, depth: usize) {
                        let mut c = w.first_child();
                        while let Some(ch) = c {
                            if ch.is_visible() {
                                let (m, _, _, _) = ch.measure(gtk::Orientation::Horizontal, -1);
                                if m > width && ch.ancestor(gtk::Viewport::static_type()).is_none() {
                                    eprintln!("WIDTHS: asks {m}: {} {} {:?}", depth, ch.type_().name(), ch.css_classes());
                                }
                                if ch.is_mapped() {
                                    mins(&ch, width, depth + 1);
                                }
                            }
                            c = ch.next_sibling();
                        }
                    }
                    mins(win.upcast_ref(), width as i32, 0);
                    // Something sticks out: the widest child at each level, down from the window.
                    if bad > 0 {
                        let mut cur: Option<gtk::Widget> = Some(win.clone().upcast());
                        for depth in 0..18 {
                            let Some(w) = cur.take() else { break };
                            let mut best: Option<(i32, gtk::Widget)> = None;
                            let mut c = w.first_child();
                            while let Some(ch) = c {
                                if ch.is_mapped() {
                                    let (m, _, _, _) = ch.measure(gtk::Orientation::Horizontal, -1);
                                    eprintln!("WIDTHS: chain {depth} {} {:?} min={m} alloc={}", ch.type_().name(), ch.css_classes(), ch.width());
                                    if best.as_ref().is_none_or(|(bm, _)| m > *bm) {
                                        best = Some((m, ch.clone()));
                                    }
                                }
                                c = ch.next_sibling();
                            }
                            cur = best.map(|(_, w)| w);
                        }
                    }
                    eprintln!("WIDTHS: window {width} px, minimum {min} px, {bad} sticking out");
                    gtk::glib::ControlFlow::Continue
                });
            }
        }
        let this = Self(Rc::new(Inner { win, nav, toasts, overlay, tabs: RefCell::new(None), bottom_slot, home_slot: RefCell::new(None) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        let w = this.clone();
        this.0.nav.connect_visible_page_notify(move |_| w.place_mini_player());
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        // Locked before it's on the screen again, not once it is.
        crate::ui::lock::before_showing();
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    /// The layer over everything (the easter egg plays there).
    pub fn overlay(&self) -> &gtk::Overlay {
        &self.0.overlay
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn pop(&self) {
        self.0.nav.pop();
    }
    pub fn toast(&self, t: &str) {
        // A long text wraps (a toast wider than the phone would stick out of the window).
        let toast = adw::Toast::new("");
        // Fewer characters a line when the text is large, or the message is measured wider than the screen,
        // too low for its lines, and the first and last line are cut off.
        let chars = (30.0 * 98304.0 / gtk::Settings::default().map_or(98304, |s| s.gtk_xft_dpi()).max(98304) as f64) as i32;
        let label = gtk::Label::builder().label(t).wrap(t.chars().count() as i32 > chars).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(chars).justify(gtk::Justification::Center).build();
        toast.set_custom_title(Some(&label));
        toast.set_timeout(4);
        // Over the floating tab bar (and the mini player on it) while the tabs show, not on it.
        let tabs = self.0.nav.visible_page().and_then(|p| p.tag()).is_some_and(|t| t == "home");
        let mini = self.0.home_slot.borrow().as_ref().and_then(|w| w.upgrade()).is_some_and(|b| b.height() > 0);
        for (class, on) in [("above-bar", tabs && !mini), ("above-mini", tabs && mini)] {
            if on {
                self.0.toasts.add_css_class(class);
            } else {
                self.0.toasts.remove_css_class(class);
            }
        }
        self.0.toasts.add_toast(toast);
    }
    pub fn set_tabs(&self, s: Option<adw::ViewStack>) {
        self.0.tabs.replace(s);
    }
    /// Shows a main tab ("home", "shorts", "subscriptions", "library"), closing pushed screens.
    pub fn select_tab(&self, name: &str) {
        self.0.nav.pop_to_tag("home");
        // Not borrowed while switching: the tab's notify handlers run at once.
        let tabs = self.0.tabs.borrow().clone();
        if let Some(s) = tabs {
            s.set_visible_child_name(name);
        }
    }

    /// The home screen's place for the mini player, above the tab bar.
    pub fn set_home_mini_slot(&self, slot: &gtk::Box) {
        self.0.home_slot.replace(Some(slot.downgrade()));
        self.place_mini_player();
    }

    /// Puts the mini player above the tab bar on the tabs, under pushed screens, and nowhere on the
    /// watch page, the Shorts tab and the lock screens.
    pub fn place_mini_player(&self) {
        let mini = crate::player::mini::widget(self);
        let tag = self.0.nav.visible_page().and_then(|p| p.tag()).map(|t| t.to_string()).unwrap_or_default();
        let on_shorts = self.0.tabs.borrow().as_ref().and_then(|s| s.visible_child_name()).as_deref() == Some("shorts");
        let target: Option<gtk::Box> = match tag.as_str() {
            "home" if on_shorts => None,
            "home" => self.0.home_slot.borrow().as_ref().and_then(|w| w.upgrade()),
            "watch" | "lock" | "pin" | "blank" => None,
            _ => Some(self.0.bottom_slot.clone()),
        };
        let parent = mini.parent().and_downcast::<gtk::Box>();
        if parent.as_ref() == target.as_ref() {
            return;
        }
        if let Some(p) = parent {
            p.remove(&mini);
        }
        if let Some(t) = target {
            t.append(&mini);
        }
    }

    /// Builds the main screen, with the lock screen over it when the app lock is on and closed.
    pub fn start(&self) {
        if crate::data::lock::enabled() && !crate::data::lock::is_open() {
            // Nothing of the library is shown while locked.
            self.0.nav.replace(&[blank()]);
            crate::ui::lock::lock_screen(self);
            return;
        }
        self.show_main();
    }

    /// After the lock screen: the tabs again.
    pub fn unlocked(&self) {
        // Pages that were open stay as they were.
        if self.0.nav.find_page("home").is_none() {
            self.show_main();
            in_front_signed_in();
        }
    }

    /// The keyring was late with the sign-in: the tabs are made again with it, under whatever is
    /// open on top of them.
    pub fn account_arrived(&self) {
        let nav = &self.0.nav;
        let mut pages: Vec<adw::NavigationPage> = nav.navigation_stack().iter::<adw::NavigationPage>().flatten().collect();
        let Some(home) = pages.iter_mut().find(|p| p.tag().as_deref() == Some("home")) else { return };
        let tab = self.0.tabs.borrow().as_ref().and_then(|s| s.visible_child_name());
        self.ask_channels();
        self.set_tabs(None);
        *home = crate::ui::home::page(self);
        nav.replace(&pages);
        let tabs = self.0.tabs.borrow().clone();
        if let (Some(s), Some(tab)) = (tabs, tab) {
            s.set_visible_child_name(&tab);
        }
    }

    pub fn show_main(&self) {
        self.ask_channels();
        self.set_tabs(None);
        self.0.nav.replace(&[crate::ui::home::page(self)]);
        tell_unreadable(self.widget());
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.widget().is_visible() && !(crate::data::lock::enabled() && !crate::data::lock::is_open());
            if now {
                me.toast(crate::i18n::t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        crate::saved::later();
    }

    fn ask_channels(&self) {
        // Signed in: which channels you follow, for the Subscribe buttons.
        if crate::data::account::signed_in() {
            crate::rt::spawn_local(async {
                if let Err(e) = crate::rt::run(crate::yt::me::channels()).await {
                    tracing::warn!("account: subscriptions: {e}");
                }
            });
        }
    }
}

/// In front, and at the first unlock (before it the sign-in can't be read).
fn in_front_signed_in() {
    // History sync (only when you turned it on): what you watched elsewhere, at most every quarter of an hour.
    crate::data::history_sync::refresh(false, 1, |_| {});
    // "Fetch videos with my account": the player code is made ready before the first video needs it.
    if crate::data::prefs::load().account_fetch && crate::data::account::signed_in() {
        crate::rt::rt().spawn(async {
            let _ = crate::yt::playerjs::warm_up().await;
        });
    }
}

fn blank() -> adw::NavigationPage {
    adw::NavigationPage::builder().title("TubeCtrl").tag("blank").child(&gtk::Box::new(gtk::Orientation::Vertical, 0)).build()
}

/// Says once per start that Google ended the sign-in (yt::signed): the start page only leaves its part out.
pub fn say_ended(text: &'static str) {
    thread_local!(static SAID: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    let locked = crate::data::lock::enabled() && !crate::data::lock::is_open();
    if let Some(w) = Window::current().filter(|w| !locked && w.widget().is_visible() && !SAID.get()) {
        SAID.set(true);
        w.toast(text);
    }
}

/// Says once what of the app's own files couldn't be read.
pub fn tell_unreadable(win: &impl IsA<gtk::Widget>) {
    // Behind the app lock the note stays where it is: unlocking calls this again.
    if win.as_ref().downcast_ref::<adw::ApplicationWindow>().is_some_and(crate::ui::cover::shown) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::library::path(), crate::i18n::t("Library: some subscriptions, history or playlists may be missing.")),
        (crate::data::prefs::path(), crate::i18n::t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::lock::lost_file(), crate::i18n::t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again.")),
    ]);
}
