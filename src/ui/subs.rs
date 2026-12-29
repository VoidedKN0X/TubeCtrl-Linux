// SPDX-License-Identifier: GPL-3.0-only
//! The Subscriptions tab: your channels along the top, then everything they uploaded lately,
//! newest first (from their RSS feeds, kept for half an hour). And the page to manage them.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::data::{library, sealed};
use crate::i18n::{f, p, t};
use crate::ui::cards;
use crate::ui::window::Window;
use crate::ui::{images, widgets};
use crate::yt::models::Video;

const FRESH_SECS: i64 = 30 * 60;

#[derive(Default, Serialize, Deserialize)]
struct Cache {
    at: i64,
    ids: Vec<String>,
    videos: Vec<Video>,
}

fn cache_path() -> std::path::PathBuf {
    library::data_dir().join("feed.json")
}

/// The newest videos of these channels, newest first (from the cache when it's fresh, unless `force`).
pub async fn fetch_feed(mut ids: Vec<String>, force: bool) -> anyhow::Result<Vec<Video>> {
    ids.sort();
    if ids.is_empty() {
        return Ok(vec![]);
    }
    // One at a time: Home and the Subscriptions tab start together, and the second uses what the first got.
    static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ASKING.lock().await;
    let now = library::now();
    let cached: Option<Cache> = match sealed::read(&cache_path()) {
        sealed::Read::Data(b) => serde_json::from_slice(&b).ok(),
        _ => None,
    };
    if let Some(c) = &cached {
        if !force && c.ids == ids && now - c.at < FRESH_SECS {
            return Ok(c.videos.clone());
        }
    }
    let results: Vec<(String, anyhow::Result<Vec<Video>>)> = futures_util::stream::iter(ids.clone()).map(|id| async move { (id.clone(), crate::yt::feed::channel(&id).await) }).buffer_unordered(8).collect().await;
    let mut videos = vec![];
    let mut failed = 0;
    for (id, r) in results {
        match r {
            Ok(v) => videos.extend(v),
            Err(_) => {
                failed += 1;
                // Keep what the cache had for that channel.
                if let Some(c) = &cached {
                    videos.extend(c.videos.iter().filter(|v| v.channel_id == id).cloned());
                }
            }
        }
    }
    if failed == ids.len() {
        anyhow::bail!("{}", t("Couldn't load your subscriptions' videos"));
    }
    videos.sort_by(|a, b| b.published_at.unwrap_or(0).cmp(&a.published_at.unwrap_or(0)));
    videos.dedup_by(|a, b| a.id == b.id);
    videos.truncate(600);
    let c = Cache { at: now, ids, videos: videos.clone() };
    if let Ok(j) = serde_json::to_vec(&c) {
        let _ = sealed::write_sealed(&cache_path(), &j);
    }
    Ok(videos)
}

fn channels_row(win: &Window) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    b.set_margin_start(20);
    b.set_margin_end(20);
    b.set_margin_top(6);
    b.set_margin_bottom(10);
    let subs = library::with(|l| l.subscriptions.clone());
    for s in subs.iter() {
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        col.append(&images::avatar(s.avatar.as_deref(), &s.name, 52));
        col.append(&gtk::Label::builder().label(&s.name).max_width_chars(8).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption"]).build());
        let btn = gtk::Button::builder().child(&col).css_classes(["card-button"]).build();
        let (w, id) = (win.clone(), s.id.clone());
        btn.connect_clicked(move |_| crate::ui::channel::open(&w, &id));
        b.append(&btn);
    }
    let all = gtk::Button::builder().label(t("Manage")).css_classes(["lib-chip"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    all.connect_clicked(move |_| manage(&w));
    // Beside the channels, not after the last of them: there it was out of sight.
    all.set_margin_end(20);
    b.set_margin_end(10);
    let rail = crate::ui::widgets::hrail(&b);
    rail.set_hexpand(true);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    line.append(&rail);
    line.append(&all);
    line.upcast()
}

/// The account's channels along the top (loaded in the background).
fn account_channels_row(win: &Window) -> gtk::Widget {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    b.set_margin_start(20);
    b.set_margin_end(20);
    b.set_margin_top(6);
    b.set_margin_bottom(10);
    let (w, b2) = (win.clone(), b.clone());
    crate::rt::spawn_local(async move {
        let Ok(list) = crate::rt::run(crate::yt::me::channels()).await else { return };
        for c in list {
            let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
            col.append(&images::avatar(c.avatar.as_deref(), &c.name, 52));
            col.append(&gtk::Label::builder().label(&c.name).max_width_chars(8).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption"]).build());
            let btn = gtk::Button::builder().child(&col).css_classes(["card-button"]).build();
            let (w, id) = (w.clone(), c.id.clone());
            btn.connect_clicked(move |_| crate::ui::channel::open(&w, &id));
            b2.append(&btn);
        }
    });
    crate::ui::widgets::hrail(&b).upcast()
}

fn empty(win: &Window) -> gtk::Widget {
    let s = widgets::empty("tube-subscriptions-symbolic", t("No subscriptions yet"), Some(t("Subscribe on a channel's page, or import your subscriptions from YouTube Takeout, NewPipe, FreeTube or LibreTube. They stay on this phone.")));
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_halign(gtk::Align::Center);
    let w = win.clone();
    let imp = gtk::Button::builder().label(t("Import subscriptions")).css_classes(["pill", "suggested-action"]).build();
    imp.connect_clicked(move |_| crate::ui::backup::import(&w));
    let w = win.clone();
    let find = gtk::Button::builder().label(t("Find channels")).css_classes(["pill"]).build();
    find.connect_clicked(move |_| crate::ui::search::open(&w, None));
    // (Large text: they take a second line instead of making the page wider than the screen.)
    for x in [&imp, &find] {
        crate::ui::fit::button(x);
        b.append(x);
    }
    s.set_child(Some(&b));
    s.upcast()
}

pub fn tab(win: &Window) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let kind = Rc::new(RefCell::new("all".to_string()));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    let cache: Rc<RefCell<Option<Rc<Vec<Video>>>>> = Rc::new(RefCell::new(None));
    let show = {
        let (w, kind) = (win.clone(), kind.clone());
        Rc::new(move |videos: &[Video]| -> gtk::Widget {
            let k = kind.borrow().clone();
            let list: Vec<Video> = videos
                .iter()
                .filter(|v| match k.as_str() {
                    "videos" => !v.short,
                    "shorts" => v.short,
                    _ => !v.short || crate::data::prefs::load().show_shorts_in_feeds,
                })
                .cloned()
                .collect();
            if list.is_empty() {
                return widgets::empty("tube-subscriptions-symbolic", t("No videos"), Some(t("Nothing new from your channels."))).upcast();
            }
            // Everything the channels' feeds gave (only what is on screen is built), and where it ends, why.
            let page = crate::yt::models::Page { items: list.into_iter().map(crate::yt::models::Item::Video).collect(), continuation: None };
            let e = cards::Endless::new(&w, None, page, true, |_| async { Ok(crate::yt::models::Page::default()) });
            e.set_end_text(t("That's all: YouTube's channel feeds list only each channel's newest videos. Open a channel for its older ones."));
            e.widget().upcast()
        })
    };
    let set_content = {
        let content = content.clone();
        Rc::new(move |w: &gtk::Widget| {
            while let Some(c) = content.first_child() {
                content.remove(&c);
            }
            content.append(w);
        })
    };
    let header = gtk::Box::new(gtk::Orientation::Vertical, 0);
    // Asks again for the list on screen, and shows it another way (the chips).
    type Again = Rc<dyn Fn()>;
    type Set = Rc<dyn Fn(&gtk::Widget)>;
    let current: Rc<RefCell<Option<(Again, Set)>>> = Rc::new(RefCell::new(None));
    let load = {
        let (w, cache, show, set_content, header, current) = (win.clone(), cache.clone(), show.clone(), set_content.clone(), header.clone(), current.clone());
        Rc::new(move || {
            while let Some(c) = header.first_child() {
                header.remove(&c);
            }
            current.replace(None);
            cache.replace(None);
            // Signed in: your account's subscriptions.
            if crate::data::account::signed_in() {
                header.append(&account_channels_row(&w));
                let w2 = w.clone();
                let loader = widgets::Loader::new(|_| crate::yt::me::subscriptions_feed(), move |page| {
                    let e = cards::Endless::new(&w2, None, page, true, |tok| async move { crate::yt::me::more(&tok).await });
                    e.widget().upcast()
                });
                set_content(loader.root.upcast_ref());
                let l2 = loader.clone();
                current.replace(Some((Rc::new(move || loader.refresh()), Rc::new(move |w| l2.set(w)))));
                return;
            }
            let ids: Vec<String> = library::with(|l| l.subscriptions.iter().map(|s| s.id.clone()).collect());
            // Nothing may be concluded while the keyring is silent (the banner above says so).
            if ids.is_empty() && crate::ui::home::keyring_silent() {
                set_content(&widgets::loading());
                return;
            }
            if ids.is_empty() {
                set_content(&empty(&w));
                return;
            }
            header.append(&channels_row(&w));
            let (cache, show) = (cache.clone(), show.clone());
            let loader = widgets::Loader::new(move |asked| fetch_feed(ids.clone(), asked), move |v| {
                let v = Rc::new(v);
                cache.replace(Some(v.clone()));
                show(&v)
            });
            set_content(loader.root.upcast_ref());
            let l2 = loader.clone();
            current.replace(Some((Rc::new(move || loader.refresh()), Rc::new(move |w| l2.set(w)))));
        })
    };
    let chips_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let (cache2, show2, cur2) = (cache.clone(), show.clone(), current.clone());
    let chips = widgets::chips(vec![("all".to_string(), t("All").to_string()), ("videos".into(), t("Videos").into()), ("shorts".into(), t("Shorts").into())], Some("all".to_string()), move |k| {
        kind.replace(k);
        let videos = cache2.borrow().clone();
        let set = cur2.borrow().as_ref().map(|(_, set)| set.clone());
        if let (Some(v), Some(set)) = (videos, set) {
            set(&show2(&v));
        }
    });
    chips.set_hexpand(true);
    chips_row.append(&chips);
    let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Refresh")).css_classes(["flat", "circular"]).margin_end(14).valign(gtk::Align::Center).build();
    let l2 = load.clone();
    refresh.connect_clicked(move |_| {
        let again = current.borrow().as_ref().map(|(again, _)| again.clone());
        match again {
            Some(again) => again(),
            None => l2(),
        }
    });
    chips_row.append(&refresh);
    root.append(&chips_row);
    root.append(&header);
    root.append(&content);
    load();
    // Subscribing or unsubscribing anywhere, or the keyring answering: the list again (the cache keeps it quick).
    let state = || (library::with(|l| l.subscriptions.len()), crate::ui::home::keyring_silent());
    let count = Rc::new(std::cell::Cell::new(state()));
    let l3 = load.clone();
    library::watch(&root, move || {
        let n = state();
        if count.replace(n) != n {
            l3();
        }
    });
    root.upcast()
}

/// Your channels: open, ring the bell (notifications of new uploads), unsubscribe.
pub fn manage(win: &Window) {
    let body = widgets::column();
    let (page, _) = widgets::page(t("Subscriptions"), &widgets::scroll(&body));
    let fill = {
        let (w, body) = (win.clone(), body.clone());
        move || {
            while let Some(c) = body.first_child() {
                body.remove(&c);
            }
            let subs = library::with(|l| l.subscriptions.clone());
            let g = widgets::Group::new(Some(&p("{n} channel", "{n} channels", subs.len() as i64, &[])));
            g.set_footer(Some(t("The bell checks the channel for new videos and tells you, also with TubeCtrl closed (Settings → Notifications).")));
            let mut sorted = subs.clone();
            sorted.sort_by_key(|s| s.name.to_lowercase());
            for s in sorted {
                let r = widgets::row(&s.name, None, None);
                r.add_prefix(&images::avatar(s.avatar.as_deref(), &s.name, 36));
                let bell = gtk::ToggleButton::builder().icon_name(if s.notify { "tube-bell-symbolic" } else { "tube-bell-off-symbolic" }).active(s.notify).tooltip_text(t("Notify me of new videos")).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
                let id = s.id.clone();
                bell.connect_toggled(move |b| {
                    b.set_icon_name(if b.is_active() { "tube-bell-symbolic" } else { "tube-bell-off-symbolic" });
                    library::set_notify(&id, b.is_active());
                    crate::data::notifier::sync_autostart();
                });
                r.add_suffix(&bell);
                let un = gtk::Button::builder().icon_name("list-remove-symbolic").tooltip_text(t("Unsubscribe")).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
                let (w2, id, name) = (w.clone(), s.id.clone(), s.name.clone());
                un.connect_clicked(move |_| {
                    let id = id.clone();
                    widgets::confirm(&w2, &f("Unsubscribe from {a0}?", &[("a0", &name)]), None, t("Unsubscribe"), true, move || library::unsubscribe(&id));
                });
                r.add_suffix(&un);
                r.set_activatable(true);
                let (w2, id) = (w.clone(), s.id.clone());
                r.connect_activated(move |_| crate::ui::channel::open(&w2, &id));
                g.add(&r);
            }
            body.append(&g.root);
        }
    };
    fill();
    let again = widgets::gently(&body, Rc::new(fill));
    library::watch(&body, move || again());
    win.push(&page);
}
