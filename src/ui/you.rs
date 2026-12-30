// SPDX-License-Identifier: GPL-3.0-only
//! You: there's no account, so this is about you on this phone: what you watched, how much
//! SponsorBlock saved you, your lists, settings and About.

use adw::prelude::*;

use crate::data::library;
use crate::i18n::{f, p, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

const SPONSOR_URL: &str = "https://github.com/sponsors/VoidedKN0X";
const REPO_URL: &str = "https://github.com/VoidedKN0X/TubeCtrl-Linux";
const ISSUES_URL: &str = "https://github.com/VoidedKN0X/TubeCtrl-Linux/issues";
const LICENCE_URL: &str = "https://www.gnu.org/licenses/gpl-3.0.html";

fn stat(value: &str, label: &str) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 2);
    b.set_hexpand(true);
    b.append(&gtk::Label::builder().label(value).xalign(0.0).css_classes(["stat-value", "numeric"]).build());
    b.append(&gtk::Label::builder().label(label).xalign(0.0).wrap(true).css_classes(["dim-label", "caption"]).build());
    b
}

fn minutes(ms: i64) -> String {
    let m = ms / 60_000;
    if m >= 120 { f("{a0} h", &[("a0", &(m / 60))]) } else { f("{a0} min", &[("a0", &m)]) }
}

/// Your YouTube account (optional).
fn account_group(win: &Window) -> gtk::Widget {
    use crate::data::account;
    let add_sign_in = |g: &Group| {
        let w = win.clone();
        g.add(&widgets::nav_row(t("Sign in with Google"), Some(t("Optional: your subscriptions, history, playlists and recommendations from your account")), Some("avatar-default-symbolic"), move || crate::ui::signin::open(&w)));
    };
    let g = Group::new(Some(t("YouTube account")));
    match account::current() {
        Some(a) => {
            let name = if a.name.is_empty() { t("Signed in").to_string() } else { a.name.clone() };
            let how = if a.kind == "oauth" { t("Signed in with a code") } else { t("Signed in with Google") };
            let sub = if a.handle.is_empty() { how.to_string() } else { format!("{} · {how}", a.handle) };
            let r = widgets::row(&name, Some(&sub), None);
            r.add_prefix(&crate::ui::images::avatar(a.avatar.as_deref(), &name, 40));
            g.add(&r);
            let w = win.clone();
            g.add(&widgets::button_row(t("Sign out"), None, Some("system-log-out-symbolic"), move || crate::ui::signin::sign_out(&w)));
        }
        // Not signed out: not known yet.
        None if account::unknown() => {
            g.add(&widgets::button_row(t("Your sign-in can't be read now"), Some(t("This phone's keyring isn't answering. Tap to try again")), Some("dialog-password-symbolic"), crate::ui::home::try_keyring));
            if !account::waiting() {
                add_sign_in(&g);
            }
        }
        None if account::damaged() => {
            g.add(&widgets::row(t("Your saved sign-in can't be opened"), Some(t("It's damaged, and is kept until you sign in again or sign out")), Some("dialog-warning-symbolic")));
            add_sign_in(&g);
            let w = win.clone();
            g.add(&widgets::button_row(t("Sign out"), None, Some("system-log-out-symbolic"), move || crate::ui::signin::sign_out(&w)));
        }
        None => add_sign_in(&g),
    }
    g.root.clone().upcast()
}

/// What depends on the account and the library: the account, the numbers and your lists.
fn fill_top(win: &Window, body: &gtk::Box) {
    let lib = library::get();
    body.append(&account_group(win));
    let locked = library::locked();
    if locked {
        // Nothing may look like "none" while it can't be read.
        let g = Group::new(None);
        g.add(&widgets::button_row(t("Your library can't be read now"), Some(t("This phone's keyring isn't answering. Tap to try again")), Some("dialog-password-symbolic"), crate::ui::home::try_keyring));
        body.append(&g.root);
    }
    // The hero: how much SponsorBlock saved.
    let hero = gtk::Box::new(gtk::Orientation::Vertical, 6);
    hero.add_css_class("hero");
    hero.set_margin_start(20);
    hero.set_margin_end(20);
    hero.set_margin_top(6);
    hero.append(&gtk::Label::builder().label(t("Time SponsorBlock saved you")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["hero-label"]).build());
    hero.append(&gtk::Label::builder().label(minutes(lib.stats.sb_saved_ms)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).css_classes(["big-number", "numeric"]).build());
    hero.append(&gtk::Label::builder().label(p("{n} segment skipped", "{n} segments skipped", lib.stats.sb_skips as i64, &[])).xalign(0.0).wrap(true).css_classes(["hero-sub"]).build());
    hero.set_visible(!locked);
    body.append(&hero);
    // (Below each other where their words don't fit beside each other: large text.)
    let stats = adw::WrapBox::builder().child_spacing(12).line_spacing(8).wrap_policy(adw::WrapPolicy::Minimum).justify(adw::JustifyMode::Fill).justify_last_line(true).build();
    stats.add_css_class("ctrl-card");
    stats.set_margin_start(20);
    stats.set_margin_end(20);
    stats.set_margin_top(14);
    stats.append(&stat(&lib.history.len().to_string(), t("Videos watched")));
    stats.append(&stat(&lib.subscriptions.len().to_string(), t("Subscriptions")));
    stats.append(&stat(&lib.playlists.len().to_string(), t("Playlists")));
    stats.set_visible(!locked);
    body.append(&stats);

    let g = Group::new(Some(t("Your stuff"))).with_footer(t("Everything here stays on this phone. Only when you sign in does YouTube see your account; TubeCtrl itself sends nothing about you anywhere."));
    let w = win.clone();
    g.add(&widgets::nav_row(t("History"), None, Some("document-open-recent-symbolic"), move || crate::ui::library::open_history(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Watch later"), (!locked).then(|| p("{n} video", "{n} videos", lib.watch_later.len() as i64, &[])).as_deref(), Some("preferences-system-time-symbolic"), move || crate::ui::library::open_watch_later(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Subscriptions"), None, Some("tube-subscriptions-symbolic"), move || crate::ui::subs::manage(&w)));
    body.append(&g.root);
}

pub fn open(win: &Window) {
    let body = widgets::column();
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&slot);
    let fill = {
        let (win, slot, shown) = (win.clone(), slot.downgrade(), std::cell::RefCell::new(None));
        move || {
            use crate::data::account;
            let Some(slot) = slot.upgrade() else { return };
            // Again when something of it changed: also when the keyring answers late.
            let who = account::current().map(|a| (a.kind, a.name, a.handle, a.avatar));
            let now = Some((who, (account::unknown(), account::damaged()), library::locked(), library::with(|l| [l.stats.sb_saved_ms, l.stats.sb_skips as i64, l.history.len() as i64, l.subscriptions.len() as i64, l.playlists.len() as i64, l.watch_later.len() as i64])));
            if *shown.borrow() != now {
                shown.replace(now);
                while let Some(c) = slot.first_child() {
                    slot.remove(&c);
                }
                fill_top(&win, &slot);
            }
        }
    };
    fill();
    let again = widgets::gently(&slot, std::rc::Rc::new(fill));
    library::watch(&slot, move || again());

    let g = Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Settings"), None, Some("emblem-system-symbolic"), move || crate::ui::settings::open(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("SponsorBlock"), None, Some("tube-sponsorblock-symbolic"), move || crate::ui::sb_settings::open(&w)));
    body.append(&g.root);

    let g = Group::new(Some(t("About")));
    for (title, sub, icon, url) in [
        (t("Report a bug"), t("Found a problem or have an idea? Open an issue on GitHub"), "dialog-warning-symbolic", ISSUES_URL),
        (t("Source code"), "github.com/VoidedKN0X/TubeCtrl-Linux", "text-x-generic-symbolic", REPO_URL),
        (t("Licence"), t("GNU General Public License v3.0"), "text-editor-symbolic", LICENCE_URL),
    ] {
        let w = win.clone();
        g.add(&widgets::nav_row(title, Some(sub), Some(icon), move || widgets::open_url(&w, url)));
    }
    let w = win.clone();
    g.add(&widgets::nav_row(t("Open-source parts"), Some(t("Software included in TubeCtrl, and its licences")), Some("text-x-generic-symbolic"), move || {
        // The notices of what is built in: the solver's own header (it names its parts and their licences) and its licence.
        let header: String = crate::yt::playerjs::solver_header();
        let body = format!(
            "{}\n\nyt-dlp/ejs 0.9.0\n\n{}\n\n{}",
            t("TubeCtrl includes yt-dlp's challenge solver (yt-dlp/ejs, public domain), with meriyah (ISC) and astring (MIT). It runs YouTube's player code in a sandbox when videos are fetched with your account. TubeCtrl is built with GTK, libadwaita, GStreamer and WebKitGTK (LGPL) and Rust crates under MIT or Apache-2.0 licences."),
            crate::yt::playerjs::SOLVER_LICENCE.trim(),
            header
        );
        widgets::text_dialog(&w, t("Open-source parts"), &body);
    }));
    g.add(&widgets::row(t("Not affiliated with YouTube or Google"), Some(t("TubeCtrl uses YouTube's public web interface like NewPipe does. SponsorBlock, Return YouTube Dislike and DeArrow are community projects.")), Some("dialog-information-symbolic")));
    body.append(&g.root);

    let w = win.clone();
    let support = widgets::cta(t("Support TubeCtrl"), Some("emblem-favorite-symbolic"), move |_| widgets::open_url(&w, SPONSOR_URL));
    support.set_margin_start(20);
    support.set_margin_end(20);
    support.set_margin_top(16);
    body.append(&support);
    let sub = widgets::text(t("TubeCtrl is free and open source. Sponsor development on GitHub"), &["dim-label", "caption"]);
    sub.set_justify(gtk::Justification::Center);
    sub.set_xalign(0.5);
    sub.set_margin_top(8);
    sub.set_margin_start(20);
    sub.set_margin_end(20);
    body.append(&sub);
    for s in [f("TubeCtrl {a0} · VKNXWorks", &[("a0", &env!("CARGO_PKG_VERSION"))]).to_uppercase(), t("AD-FREE · TELEMETRY-FREE · ARM64").to_string()] {
        // Wraps (centred) when large text makes it wider than the screen.
        body.append(&gtk::Label::builder().label(s).css_classes(["ctrl-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).margin_top(10).margin_start(20).margin_end(20).build());
    }
    let (page, _) = widgets::page(t("You"), &widgets::scroll(&body));
    win.push(&page);
}
