// SPDX-License-Identifier: GPL-3.0-only
pub mod fit;
pub mod unreadable;
pub mod aside;
pub mod aspect;
pub mod backup;
// The shared blurbar.rs is identical in every Ctrl app; not every app uses all of it.
#[allow(dead_code)]
pub mod blurbar;
#[cfg(feature = "testhooks")]
pub mod frametest;
pub mod cards;
pub mod channel;
pub mod comments;
pub mod egg;
pub mod feed;
pub mod fmt;
pub mod home;
pub mod images;
pub mod library;
pub mod links;
pub mod cover;
pub mod calm;
pub mod inview;
pub mod room;
pub mod covered;
pub mod lock;
pub mod menus;
pub mod near;
pub mod playlist;
pub mod pull;
pub mod rating;
pub mod sb_settings;
pub mod search;
pub mod settings;
pub mod shorts;
pub mod signin;
pub mod subs;
pub mod through;
mod title_slot;
pub mod touchtext;
pub mod util;
pub mod hint;
pub mod widgets;
pub mod window;
pub mod you;

use gtk::prelude::*;

use crate::i18n::t;
use crate::yt::links::Target;
use crate::yt::models::Video;
use window::Window;

/// Opens what a desktop action, notification or TUBECTRL_PAGE points at: a tab name ("home",
/// "shorts", "subscriptions", "library"), "search", "search/<query>", "watch/<id>",
/// "channel/<id or @handle>", "playlist/<id>", "you", "settings", "sponsorblock",
/// "history", "watch-later", "import", "backup-save", "backup-restore", "app-lock",
/// "link/<address>", "comments/<id>".
pub fn open_target(win: &Window, target: &str) {
    if lock::opens_later(target) {
        return;
    }
    let (head, arg) = target.split_once('/').unwrap_or((target, ""));
    match head {
        "home" | "shorts" | "subscriptions" | "library" if arg.is_empty() => win.select_tab(head),
        "search" => search::open(win, if arg.is_empty() { None } else { Some(arg) }),
        "watch" if !arg.is_empty() => {
            let (id, t) = arg.split_once('/').map(|(a, b)| (a, b.parse().ok())).unwrap_or((arg, None));
            crate::player::play(win, &Video { id: id.into(), ..Default::default() }, t);
        }
        // (Tests only: it changes a setting.)
        #[cfg(feature = "testhooks")]
        "audio" if !arg.is_empty() => {
            if let Some(p) = crate::player::active() {
                p.audio_only.set(true);
            } else {
                crate::data::prefs::update(|p| p.audio_only = true);
            }
            crate::player::play(win, &Video { id: arg.into(), ..Default::default() }, None);
        }
        "short" if !arg.is_empty() => shorts::open_one(win, arg),
        "channel" if !arg.is_empty() => channel::open(win, arg),
        "playlist" if !arg.is_empty() => playlist::open(win, arg),
        "local-playlist" if !arg.is_empty() => library::open_local_playlist(win, arg),
        "comments" if !arg.is_empty() => comments::open_for(win, arg),
        "you" => you::open(win),
        "signin" => signin::open(win),
        "signin-browser" => signin::browser(win),
        #[cfg(feature = "testhooks")]
        "signin-browser-cookies" => signin::browser_default(win),
        "signin-code" => signin::code(win),
        "settings" => settings::open(win),
        "sponsorblock" => sb_settings::open(win),
        "history" => library::open_history(win),
        "watch-later" => library::open_watch_later(win),
        "import" => backup::import(win),
        "backup-save" => backup::save(win),
        "backup-restore" => backup::restore(win),
        "app-lock" => lock::pin_request(win, lock::Request::Enable, || {}),
        "link" => open_link(win, arg),
        "clipboard" => {
            let w = win.clone();
            win.widget().clipboard().read_text_async(gtk::gio::Cancellable::NONE, move |r| match r {
                Ok(Some(text)) => open_link(&w, text.trim()),
                _ => w.toast(t("The clipboard has no link")),
            });
        }
        _ => {}
    }
}

/// Opens a YouTube link (from another app, the command line or the clipboard).
pub fn open_link(win: &Window, link: &str) {
    if lock::opens_later(&format!("link/{link}")) {
        return;
    }
    match crate::yt::links::parse(link) {
        Some(Target::Video(id, t)) => crate::player::play(win, &Video { id, ..Default::default() }, t),
        Some(Target::Short(id)) => shorts::open_one(win, &id),
        Some(Target::Channel(c)) => channel::open(win, &c),
        Some(Target::Playlist(p)) => playlist::open(win, &p),
        Some(Target::Search(q)) => search::open(win, Some(&q)),
        // Another site's link reached TubeCtrl because it takes web links: on to the browser.
        None if link.starts_with("http://") || link.starts_with("https://") => {
            if !crate::data::defaults::forward_to_browser(link) {
                win.toast(t("That isn't a YouTube link"));
            }
        }
        None => win.toast(t("That isn't a YouTube link")),
    }
}
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
