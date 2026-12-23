// SPDX-License-Identifier: GPL-3.0-only
//! Settings: appearance, privacy and security (the app lock, histories), playback, captions,
//! SponsorBlock, Return YouTube Dislike and DeArrow, what the feeds show, links, the
//! YouTube connection (player client, fallback instance) and the backups.

use adw::prelude::*;

use crate::data::{defaults, library, lock, prefs};
use crate::i18n::{f, p, t};
use crate::rt;
use crate::ui::lock::Request;
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub const SEEK_STEPS: [u32; 4] = [5, 10, 15, 30];

/// Caption languages offered (code, name in its own language).
const LANGS: [(&str, &str); 16] = [
    ("en", "English"),
    ("nl", "Nederlands"),
    ("fr", "Français"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("it", "Italiano"),
    ("pt", "Português"),
    ("pl", "Polski"),
    ("tr", "Türkçe"),
    ("ru", "Русский"),
    ("uk", "Українська"),
    ("ar", "العربية"),
    ("hi", "हिन्दी"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("zh-Hans", "中文"),
];

pub fn lock_timeouts() -> Vec<(String, String)> {
    vec![
        ("IMMEDIATELY".into(), t("As soon as you leave the app").into()),
        ("MINUTE_1".into(), t("After 1 minute away").into()),
        ("MINUTES_5".into(), t("After 5 minutes away").into()),
        ("MINUTES_15".into(), t("After 15 minutes away").into()),
        ("HOUR_1".into(), t("After 1 hour away").into()),
        ("RESTART".into(), t("Only when the app restarts").into()),
    ]
}

fn quality_name(q: u32, auto: &str) -> String {
    if q == 0 { auto.to_string() } else { format!("{q}p") }
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Settings"), &widgets::scroll(&body));
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    // Back from the PIN or SponsorBlock pages: show the current state.
    let first = std::cell::Cell::new(true);
    page.connect_showing(move |_| {
        if !first.replace(false) {
            fill(&w, &b);
        }
    });
    win.push(&page);
}

fn update(f: impl FnOnce(&mut prefs::Prefs)) {
    prefs::update(f);
}

fn fill(win: &Window, body: &gtk::Box) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let s = prefs::load();

    // Appearance: theme, accent and glass.
    let g = Group::new(Some(t("Appearance")));
    let themes = vec![("system".to_string(), t("Follow system").to_string()), ("light".into(), t("Light").into()), ("dark".into(), t("Dark").into()), ("black".into(), t("Pure black").into())];
    g.add(&widgets::choice_row(win, t("Theme"), Some("preferences-desktop-appearance-symbolic"), themes, s.theme.clone(), |v| {
        update(|p| p.theme = v.clone());
        crate::theme::apply(&v);
    }));
    g.add(&widgets::switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), s.wallpaper_colour, |on| {
        let p = prefs::update(|p| p.wallpaper_colour = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
        crate::ui::blurbar::set_enabled(!p.reduce_transparency);
    }));
    g.add(&widgets::switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("view-reveal-symbolic"), s.reduce_transparency, |on| {
        let p = prefs::update(|p| p.reduce_transparency = on);
        crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
        crate::ui::blurbar::set_enabled(!p.reduce_transparency);
    }));
    body.append(&g.root);

    body.append(&privacy_group(win, &s).root);

    // Playback.
    let g = Group::new(Some(t("Playback"))).with_footer(t("H.264 is decoded by the phone's hardware and goes up to 1080p. AV1 goes up to 4K but is decoded in software, which is slower and uses more battery."));
    let qs = |auto: &str| -> Vec<(u32, String)> { prefs::QUALITIES.iter().map(|q| (*q, quality_name(*q, auto))).collect() };
    g.add(&widgets::choice_row(win, t("Quality on Wi-Fi"), Some("network-wireless-symbolic"), qs(t("Automatic (1080p)")), s.quality_wifi, |v| update(|p| p.quality_wifi = v)));
    g.add(&widgets::choice_row(win, t("Quality on mobile data"), Some("network-cellular-symbolic"), qs(t("Automatic (480p)")), s.quality_mobile, |v| update(|p| p.quality_mobile = v)));
    let codecs = vec![("h264".to_string(), t("H.264 (hardware decoding)").to_string()), ("av1".into(), t("AV1 (up to 4K, software)").into()), ("any".into(), t("Best available").into())];
    g.add(&widgets::choice_row(win, t("Video codec"), Some("video-x-generic-symbolic"), codecs, s.codec.clone(), |v| update(|p| p.codec = v)));
    let speeds: Vec<(i32, String)> = prefs::SPEEDS.iter().map(|x| ((x * 100.0) as i32, if (*x - 1.0).abs() < 0.01 { t("Normal").to_string() } else { format!("{x}×") })).collect();
    g.add(&widgets::choice_row(win, t("Default speed"), Some("media-seek-forward-symbolic"), speeds, (s.default_speed * 100.0) as i32, |v| update(|p| p.default_speed = v as f64 / 100.0)));
    g.add(&widgets::switch_row(t("Run in the background"), Some(t("New-video notifications and background playback while TubeCtrl is closed. Off: closing TubeCtrl quits it")), Some("preferences-system-time-symbolic"), s.run_in_background, |v| {
        update(|p| p.run_in_background = v);
        crate::data::notifier::sync_autostart();
    }));
    g.add(&widgets::switch_row(t("Background playback"), Some(t("Keeps playing with the screen off or TubeCtrl closed, with controls on the lock screen")), Some("audio-headphones-symbolic"), s.background_play, |v| {
        update(|p| {
            p.background_play = v;
            p.background_play_chosen = true;
        })
    }));
    g.add(&widgets::switch_row(t("Start as sound only"), Some(t("New videos start without the picture")), Some("audio-x-generic-symbolic"), s.audio_only, |v| update(|p| p.audio_only = v)));
    g.add(&widgets::switch_row(t("Autoplay"), Some(t("Plays the next video in the queue, or a related one, when one ends")), Some("media-playlist-consecutive-symbolic"), s.autoplay_next, |v| update(|p| p.autoplay_next = v)));
    g.add(&widgets::switch_row(t("Resume where you left off"), None, Some("media-playback-start-symbolic"), s.resume, |v| update(|p| p.resume = v)));
    let steps: Vec<(u32, String)> = SEEK_STEPS.iter().map(|v| (*v, p("{n} second", "{n} seconds", *v as i64, &[]))).collect();
    g.add(&widgets::choice_row(win, t("Double-tap skips"), Some("media-seek-backward-symbolic"), steps, s.seek_step_seconds, |v| update(|p| p.seek_step_seconds = v)));
    g.add(&widgets::switch_row(t("Swipe gestures"), Some(t("Sideways on the video to seek, down to minimise")), Some("view-paged-symbolic"), s.gestures, |v| update(|p| p.gestures = v)));
    g.add(&widgets::switch_row(t("Hardware decoding"), Some(t("Off decodes everything in software. A video the hardware decoder gets stuck on switches to software by itself.")), Some("preferences-system-symbolic"), s.hw_decoding, |v| update(|p| p.hw_decoding = v)));
    body.append(&g.root);

    // Captions.
    let g = Group::new(Some(t("Captions")));
    let mut langs: Vec<(String, String)> = vec![(String::new(), t("Off").into()), ("auto".into(), t("In your language when there are some").into())];
    langs.extend(LANGS.iter().map(|(c, n)| (c.to_string(), n.to_string())));
    g.add(&widgets::choice_row(win, t("Show captions"), Some("media-view-subtitles-symbolic"), langs, s.captions.clone(), |v| update(|p| p.captions = v)));
    let sizes: Vec<(u32, String)> = prefs::CAPTION_SIZES.iter().map(|v| (*v, f("{a0}%", &[("a0", v)]))).collect();
    g.add(&widgets::choice_row(win, t("Caption size"), None, sizes, s.caption_size, |v| update(|p| p.caption_size = v)));
    g.add(&widgets::switch_row(t("Auto-generated captions"), Some(t("Use YouTube's speech recognition when there are no real captions")), None, s.captions_auto, |v| update(|p| p.captions_auto = v)));
    body.append(&g.root);

    // SponsorBlock, RYD, DeArrow.
    let g = Group::new(Some(t("SponsorBlock and more"))).with_footer(t("These community services only get video IDs (SponsorBlock and DeArrow just the first characters of their hash), never anything about you."));
    let w = win.clone();
    let sb_sub = if s.sb_enabled { t("Skips sponsors and more, per category") } else { t("Off") };
    g.add(&widgets::nav_row(t("SponsorBlock"), Some(sb_sub), Some("tube-sponsorblock-symbolic"), move || crate::ui::sb_settings::open(&w)));
    g.add(&widgets::switch_row(t("Return YouTube Dislike"), Some(t("Shows the dislike count YouTube hides, estimated by returnyoutubedislike.com")), Some("tube-dislike-symbolic"), s.ryd_enabled, |v| update(|p| p.ryd_enabled = v)));
    g.add(&widgets::switch_row(t("DeArrow titles"), Some(t("Titles written by people instead of clickbait (dearrow.ajay.app)")), Some("text-editor-symbolic"), s.dearrow_titles, |v| update(|p| p.dearrow_titles = v)));
    g.add(&widgets::switch_row(t("DeArrow thumbnails"), Some(t("Pictures people picked from the video instead of clickbait ones")), Some("camera-photo-symbolic"), s.dearrow_thumbnails, |v| update(|p| p.dearrow_thumbnails = v)));
    body.append(&g.root);

    // Feeds.
    let g = Group::new(Some(t("Feeds")));
    g.add(&widgets::switch_row(t("Shorts in feeds"), Some(t("Shorts on Home, in Subscriptions and in lists")), Some("tube-shorts-symbolic"), s.show_shorts_in_feeds, |v| update(|p| p.show_shorts_in_feeds = v)));
    g.add(&widgets::switch_row(t("Explore on Home"), Some(t("Shelves from YouTube's Music, Gaming, News and Live channels")), Some("web-browser-symbolic"), s.home_explore, |v| update(|p| p.home_explore = v)));
    g.add(&widgets::switch_row(t("\"Because you watched\" on Home"), Some(t("Related videos of the last one you watched")), Some("view-list-symbolic"), s.home_related, |v| update(|p| p.home_related = v)));
    let w = win.clone();
    let bells = library::with(|l| l.subscriptions.iter().filter(|s| s.notify).count());
    g.add(&widgets::nav_row(t("New video notifications"), Some(&p("{n} channel with the bell on", "{n} channels with the bell on", bells as i64, &[])), Some("preferences-system-notifications-symbolic"), move || crate::ui::subs::manage(&w)));
    body.append(&g.root);


    body.append(&links_group(win).root);
    body.append(&youtube_group(win, &s).root);
    body.append(&crate::ui::backup::group(win));
}

/// YouTube links: the default app for app links, and optionally all web links.
fn links_group(win: &Window) -> Group {
    let g = Group::new(Some(t("Links"))).with_footer(t("Linux has one app for all web links, not one per site. With \"Web links too\", TubeCtrl gets every web link, opens YouTube's itself and passes all others straight on to your browser."));
    let is = defaults::is_default();
    let w = win.clone();
    let r = widgets::button_row(
        if is { t("TubeCtrl opens YouTube links") } else { t("Use as default for YouTube links") },
        Some(t("Links to vnd.youtube: and youtube: from other apps and web pages")),
        Some("insert-link-symbolic"),
        move || {
            if defaults::make_default() {
                w.toast(t("TubeCtrl opens YouTube links now"));
            } else {
                w.toast(t("Couldn't change the default app"));
            }
        },
    );
    if is {
        r.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
    }
    g.add(&r);
    let w = win.clone();
    g.add(&widgets::switch_row(t("Web links too"), Some(t("youtube.com and youtu.be links open here; every other link goes to your browser")), Some("web-browser-symbolic"), defaults::takes_web_links(), move |on| {
        if !defaults::set_web_links(on) {
            w.toast(t("Couldn't change the default app"));
        }
    }));
    let w = win.clone();
    g.add(&widgets::button_row(t("Open a link from the clipboard"), None, Some("edit-paste-symbolic"), move || {
        let w2 = w.clone();
        w.widget().clipboard().read_text_async(gtk::gio::Cancellable::NONE, move |r| match r {
            Ok(Some(text)) => crate::ui::open_link(&w2, text.trim()),
            _ => w2.toast(t("The clipboard has no link")),
        });
    }));
    g
}

/// How the last video was fetched while "Fetch videos with my account" is on; None before any.
pub fn account_fetch_note() -> Option<String> {
    let (with, note) = crate::yt::player::last_account();
    Some(match with? {
        true => t("Fetched with your account").to_string(),
        false => {
            let why = match note.as_str() {
                "bot-check" => t("YouTube asked for the robot check with your account too").to_string(),
                "refused" => t("YouTube refused the video for your account").to_string(),
                "no-plain-addresses" | "no-streams" => t("YouTube only offered a streaming format TubeCtrl can't play").to_string(),
                "addresses-refused" => t("the video's addresses were refused").to_string(),
                other => f("it didn't work ({a0})", &[("a0", &other.trim_start_matches("failed: "))]),
            };
            f("Fetched without your account: {a0}", &[("a0", &why)])
        }
    })
}

/// How TubeCtrl reaches YouTube, and what to do when YouTube changes something.
fn youtube_group(win: &Window, s: &prefs::Prefs) -> Group {
    let g = Group::new(Some(t("YouTube connection"))).with_footer(t("YouTube changes its private API often. TubeCtrl tries several player clients by itself and remembers the one that works; the fallback instance is only asked when all of them fail. A newer list of clients can be put in ~/.config/tubectrl/innertube.json without a new version."));
    // Only with an account, and only when you turn it on: YouTube then sees what you play.
    if crate::data::account::signed_in() {
        let can_run = crate::yt::sandbox::supported();
        let row = widgets::switch_row(
            t("Fetch videos with my account"),
            Some(if can_run {
                t("YouTube then sees which videos you play, as in its own app. This gets around its robot check. YouTube doesn't allow unofficial apps: in rare cases it restricts an account that uses one.")
            } else {
                t("Not possible with this build: it has no JavaScript engine to run YouTube's player code safely.")
            }),
            Some("avatar-default-symbolic"),
            s.account_fetch && can_run,
            move |v| {
                if !can_run {
                    return;
                }
                update(|p| p.account_fetch = v);
                // Made ready now, so the first video doesn't wait for it.
                if v {
                    rt::rt().spawn(async {
                        let _ = crate::yt::playerjs::warm_up().await;
                    });
                }
            },
        );
        row.set_sensitive(can_run);
        g.add(&row);
        if s.account_fetch && can_run {
            if let Some(note) = account_fetch_note() {
                g.add(&widgets::row(t("Last video"), Some(&note), Some("dialog-information-symbolic")));
            }
        }
    }
    let mut clients = vec![("auto".to_string(), t("Automatic").to_string())];
    clients.extend(crate::yt::clients::player_keys().into_iter().map(|k| (k.clone(), k)));
    g.add(&widgets::choice_row(win, t("Player client"), Some("network-server-symbolic"), clients, s.player_client.clone(), |v| update(|p| p.player_client = v)));
    let w = win.clone();
    let cur = s.fallback_instance.clone();
    let r = widgets::nav_row(t("Fallback instance"), Some(if cur.is_empty() { t("None") } else { &cur }), Some("network-workgroup-symbolic"), move || {
        let w2 = w.clone();
        widgets::prompt(&w, t("Fallback instance"), Some(t("The address of a Piped API or Invidious instance you trust, asked for a video's streams only when YouTube itself fails. Leave empty for none.")), &prefs::load().fallback_instance, "https://", t("Save"), gtk::InputPurpose::Url, move |v| {
            let v = v.trim().to_string();
            if !v.is_empty() && !v.starts_with("https://") {
                w2.toast(t("The fallback instance needs an https:// address"));
                return;
            }
            update(|p| p.fallback_instance = v);
            w2.toast(t("Saved"));
        });
    });
    g.add(&r);
    let w = win.clone();
    g.add(&widgets::button_row(t("Clear the picture cache"), None, Some("edit-clear-all-symbolic"), move || {
        crate::ui::images::clear_cache();
        w.toast(t("Done"));
    }));
    g.add(&widgets::switch_row(t("Save playback diagnostics"), Some(t("Keeps a small technical log of video playback on this phone, for bug reports")), Some("document-properties-symbolic"), prefs::load().playback_diagnostics, |on| {
        update(|p| p.playback_diagnostics = on);
        if !on {
            crate::player::diag::clear();
        }
    }));
    let w = win.clone();
    g.add(&widgets::button_row(t("Copy the playback log"), Some(t("Technical facts only (codecs, decoder, what the watchdog did), no titles or addresses")), Some("edit-copy-symbolic"), move || {
        let text = std::fs::read_to_string(crate::player::diag::path()).unwrap_or_default();
        if text.is_empty() {
            w.toast(t("The log is empty"));
        } else {
            widgets::copy(&w, &text);
        }
    }));
    g
}

/// Privacy and security: the shared Ctrl series app lock.
fn privacy_group(win: &Window, s: &prefs::Prefs) -> Group {
    let lock_on = lock::enabled();
    let g = Group::new(Some(t("Privacy and security")));
    if lock_on {
        g.set_footer(Some(t("A video that's already playing carries on while TubeCtrl is locked, with its controls on the lock screen; anything new needs an unlock.")));
    }
    let w = win.clone();
    g.add(&widgets::switch_row(
        t("App lock"),
        Some(t("Ask for an app PIN (and optionally your fingerprint) when opening TubeCtrl. Nothing of your library shows while it's locked.")),
        Some("system-lock-screen-symbolic"),
        lock_on,
        move |on| {
            if on == lock::enabled() {
                return;
            }
            let w2 = w.clone();
            crate::ui::lock::pin_request(&w, if on { Request::Enable } else { Request::Disable }, move || w2.toast(t("Saved")));
        },
    ));
    if lock_on {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Change app PIN"), Some(&f("At least {a0} digits, separate from your phone's PIN", &[("a0", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || {
            let w2 = w.clone();
            crate::ui::lock::pin_request(&w, Request::Change, move || w2.toast(t("Saved")));
        }));
        let fp = widgets::switch_row(
            t("Unlock with fingerprint"),
            Some(t("Your fingerprint, checked by the phone itself. The PIN is still needed after a restart and every 72 hours.")),
            Some("auth-fingerprint-symbolic"),
            lock::biometric_enabled(),
            |_| {},
        );
        let w = win.clone();
        let fp2 = fp.clone();
        // Turning it on needs a fingerprint match first.
        fp.connect_active_notify(move |r| {
            if r.is_active() == lock::biometric_enabled() {
                return;
            }
            if !r.is_active() {
                lock::disable_biometric();
                return;
            }
            let (w, fp2) = (w.clone(), fp2.clone());
            rt::spawn_local(async move {
                let fingers = crate::ui::lock::fingers().await;
                if fingers.as_deref().is_none_or(str::is_empty) {
                    w.toast(t("Set up a fingerprint on this phone first"));
                    fp2.set_active(false);
                    return;
                }
                w.toast(t("Confirm your fingerprint"));
                if crate::ui::lock::verify_fingerprint().await && lock::enable_biometric(&fingers.unwrap_or_default()) {
                    w.toast(t("Saved"));
                } else {
                    w.toast(t("Couldn't set up fingerprint unlock"));
                    fp2.set_active(false);
                }
            });
        });
        g.add(&fp);
        g.add(&widgets::choice_row(win, t("Lock again"), Some("preferences-system-time-symbolic"), lock_timeouts(), s.lock_timeout.clone(), |v| update(|p| p.lock_timeout = v)));
    }
    let w = win.clone();
    g.add(&widgets::switch_row(t("Watch history"), Some(t("Remember what you watch, on this phone only")), Some("document-open-recent-symbolic"), s.history_enabled, move |v| {
        update(|p| p.history_enabled = v);
        if !v {
            crate::data::seen::clear();
        }
        // With history sync on: the same in your YouTube account? Only when you say so.
        if !crate::data::history_sync::on() {
            return;
        }
        let w = w.clone();
        if !v {
            let w2 = w.clone();
            widgets::youtube_too(&w, t("Pause YouTube's watch history too?"), t("\"On YouTube too\" stops your YouTube account from recording what you watch, on all your devices, until you turn it back on."), false, || {}, move || widgets::on_youtube(&w2, crate::data::history_sync::set_recording(false)));
        } else {
            // Turning it back on: only asks when YouTube's own history is in fact paused.
            rt::spawn_local(async move {
                if crate::data::history_sync::recording().await == Some(false) {
                    let w2 = w.clone();
                    widgets::youtube_too(&w, t("Turn YouTube's watch history back on too?"), t("Your YouTube account's watch history is paused. \"On YouTube too\" lets it record what you watch again, on all your devices."), false, || {}, move || widgets::on_youtube(&w2, crate::data::history_sync::set_recording(true)));
                }
            });
        }
    }));
    if crate::data::account::signed_in() {
        g.add(&widgets::switch_row(
            t("Sync watch history with YouTube"),
            Some(t("Both ways: YouTube records what you watch here and how far, and what you watch on your other devices shows in History here, with where you were. Not for Shorts. Off: TubeCtrl adds nothing to your YouTube history and doesn't read it.")),
            Some("emblem-synchronizing-symbolic"),
            s.sync_history,
            |v| {
                update(|p| p.sync_history = v);
                if v {
                    crate::data::history_sync::refresh(true, 1, |_| {});
                }
            },
        ));
    }
    g.add(&widgets::switch_row(t("Search history"), None, Some("system-search-symbolic"), s.search_history, |v| update(|p| p.search_history = v)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Clear watch history"), None, Some("edit-clear-all-symbolic"), move || {
        widgets::clear_history(&w);
    }));
    let w = win.clone();
    g.add(&widgets::button_row(t("Clear search history"), None, Some("edit-clear-symbolic"), move || {
        library::update(|l| l.searches.clear());
        w.toast(t("Done"));
    }));
    g
}

