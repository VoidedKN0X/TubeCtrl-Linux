// SPDX-License-Identifier: GPL-3.0-only
//! The Library tab and its lists, all kept on this phone: history, Watch later, your playlists,
//! and saved YouTube playlists.

use adw::prelude::*;

use crate::data::library;
use crate::i18n::{f, p, t};
use crate::ui::cards::{self, Ctx};
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::models::Video;

fn rail(win: &Window, videos: &[Video]) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_margin_start(20);
    b.set_margin_end(20);
    for v in videos {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.set_size_request(168, -1);
        card.add_css_class("rail-card");
        let (thumb, _) = cards::thumbnail(win, v, cards::Thumb::Row(168));
        card.append(&thumb);
        card.append(&gtk::Label::builder().label(&v.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).css_classes(["row-title"]).build());
        card.append(&gtk::Label::builder().label(&v.channel).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(16).css_classes(["card-subtitle"]).build());
        let btn = gtk::Button::builder().child(&card).css_classes(["card-button"]).valign(gtk::Align::Start).build();
        let (w, v2) = (win.clone(), v.clone());
        btn.connect_clicked(move |_| cards::open_video(&w, &v2, &Ctx::History));
        cards::menu_on_hold(win, &btn, v, &Ctx::History);
        b.append(&btn);
    }
    crate::ui::widgets::hrail(&b)
}

/// `place`: where the sideways history row stands.
fn fill(win: &Window, body: &gtk::Box, place: &std::rc::Rc<std::cell::Cell<f64>>) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let lib = library::get();
    if crate::data::account::signed_in() {
        let g = widgets::Group::new(Some(t("Your YouTube account")));
        let w = win.clone();
        g.add(&widgets::nav_row(t("History"), None, Some("document-open-recent-symbolic"), move || account_list(&w, t("History"), "history")));
        let w = win.clone();
        g.add(&widgets::nav_row(t("Watch later"), None, Some("preferences-system-time-symbolic"), move || account_list(&w, t("Watch later"), "WL")));
        let w = win.clone();
        g.add(&widgets::nav_row(t("Liked videos"), None, Some("tube-like-symbolic"), move || account_list(&w, t("Liked videos"), "LL")));
        let w = win.clone();
        g.add(&widgets::nav_row(t("Playlists"), None, Some("view-list-symbolic"), move || account_list(&w, t("Playlists"), "playlists")));
        body.append(&g.root);
        let l = widgets::label(t("On this phone"));
        l.add_css_class("group-title");
        body.append(&l);
    }
    // History: the last ones sideways, "See all" opens the whole list.
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    head.set_margin_start(20);
    head.set_margin_end(12);
    head.set_margin_top(14);
    head.set_margin_bottom(8);
    head.append(&gtk::Label::builder().label(t("History")).xalign(0.0).hexpand(true).css_classes(["section-title"]).build());
    let all = gtk::Button::builder().label(t("See all")).css_classes(["flat"]).halign(gtk::Align::End).build();
    let w = win.clone();
    all.connect_clicked(move |_| open_history(&w));
    head.append(&all);
    // (Large text: the button stands below the heading when there is no room beside it.)
    crate::ui::fit::row(&head);
    body.append(&head);
    if lib.history.is_empty() {
        let msg = if crate::data::prefs::load().history_enabled { t("Videos you watch show up here.") } else { t("Watch history is off (Settings).") };
        body.append(&gtk::Label::builder().label(msg).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).margin_start(20).margin_end(20).css_classes(["dim-label"]).build());
    } else {
        let recent: Vec<Video> = lib.history.iter().take(12).map(|h| h.video.clone()).collect();
        let r = rail(win, &recent);
        widgets::rail_at(&r, place);
        body.append(&r);
    }
    let g = widgets::Group::new(None);
    let w = win.clone();
    g.add(&widgets::nav_row(t("Watch later"), Some(&p("{n} video", "{n} videos", lib.watch_later.len() as i64, &[])), Some("preferences-system-time-symbolic"), move || open_watch_later(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Subscriptions"), Some(&p("{n} channel", "{n} channels", lib.subscriptions.len() as i64, &[])), Some("tube-subscriptions-symbolic"), move || crate::ui::subs::manage(&w)));
    body.append(&g.root);
    // Your playlists.
    let pg = widgets::Group::new(Some(t("Playlists")));
    let w = win.clone();
    let new = widgets::button_row(t("New playlist"), None, Some("list-add-symbolic"), move || {
        let w2 = w.clone();
        widgets::prompt(&w, t("New playlist"), None, "", t("Name"), t("Create"), gtk::InputPurpose::FreeForm, move |name| {
            if !name.trim().is_empty() {
                let id = library::new_playlist(&name);
                open_local_playlist(&w2, &id);
            }
        });
    });
    pg.add(&new);
    for pl in &lib.playlists {
        let (w, id) = (win.clone(), pl.id.clone());
        pg.add(&widgets::nav_row(&pl.name, Some(&p("{n} video", "{n} videos", pl.videos.len() as i64, &[])), Some("view-list-symbolic"), move || open_local_playlist(&w, &id)));
    }
    for sp in &lib.saved_playlists {
        let (w, id) = (win.clone(), sp.id.clone());
        let sub = if sp.channel.is_empty() { t("Saved from YouTube").to_string() } else { f("Saved from YouTube · {a0}", &[("a0", &sp.channel)]) };
        pg.add(&widgets::nav_row(&sp.title, Some(&sub), Some("bookmark-new-symbolic"), move || crate::ui::playlist::open(&w, &id)));
    }
    body.append(&pg.root);
    let ig = widgets::Group::new(None);
    let w = win.clone();
    ig.add(&widgets::nav_row(t("Import"), Some(t("From YouTube Takeout, NewPipe, FreeTube or LibreTube")), Some("folder-open-symbolic"), move || crate::ui::backup::import(&w)));
    body.append(&ig.root);
}

/// A list from your YouTube account: "history", "playlists" or a playlist ID ("WL", "LL").
pub fn account_list(win: &Window, title: &str, which: &str) {
    let which = which.to_string();
    let w = win.clone();
    let loader = widgets::Loader::new(
        move |_| {
            let which = which.clone();
            async move {
                match which.as_str() {
                    "history" => crate::yt::me::history().await,
                    "playlists" => crate::yt::me::playlists().await,
                    id => crate::yt::me::playlist(id).await,
                }
            }
        },
        move |page| {
            if page.items.is_empty() {
                return widgets::empty("view-list-symbolic", t("Nothing here"), None).upcast();
            }
            let e = cards::Endless::new(&w, None, page, false, |tok| async move { crate::yt::me::more(&tok).await });
            e.set_inset(20);
            e.widget().upcast()
        },
    );
    let (page, _) = widgets::page(title, &loader.root);
    win.push(&page);
}

pub fn tab(win: &Window) -> gtk::Widget {
    let body = widgets::column();
    body.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    let place = std::rc::Rc::new(std::cell::Cell::new(0.0));
    fill(win, &body, &place);
    let (w, b) = (win.clone(), body.clone());
    let again = widgets::gently(&body, std::rc::Rc::new(move || fill(&w, &b, &place)));
    library::watch(&body, move || again());
    synced(win, widgets::scroll(&body)).upcast()
}

/// With history sync on, what you watched elsewhere comes from YouTube: pulling the list down asks
/// for it now. Everything else here is on the phone, so without it a pull does nothing.
fn synced(win: &Window, list: gtk::ScrolledWindow) -> gtk::Overlay {
    let r = crate::ui::pull::Refresh::new(&list);
    let (w, r2) = (win.clone(), r.clone());
    crate::ui::pull::on_pull(&list, move || {
        if crate::data::history_sync::enabled() && r2.begin(true) {
            let r3 = r2.clone();
            read_history(&w, 1, move || r3.end());
        }
    });
    r.root.clone()
}

/// Reads your YouTube history (sync on) and says when that didn't work.
fn read_history(win: &Window, pages: usize, done: impl FnOnce() + 'static) {
    let w = win.clone();
    crate::data::history_sync::refresh(true, pages, move |r| {
        done();
        match r {
            Some(Err(e)) => w.toast(&f("Your YouTube history couldn't be read: {a0}", &[("a0", &e)])),
            Some(Ok(())) if crate::data::history_sync::paused() == Some(true) => w.toast(t("Your YouTube account's watch history is paused: YouTube doesn't record what you watch, here or elsewhere.")),
            _ => {}
        }
    });
}

/// A page listing videos from the library, rebuilt when it changes. `synced_too`: the history.
fn list_page(win: &Window, title: &str, synced_too: bool, empty: (&'static str, &'static str), get: impl Fn() -> Vec<Video> + 'static, ctx: impl Fn(usize) -> Ctx + Clone + 'static) -> (adw::NavigationPage, adw::HeaderBar) {
    let body = widgets::column();
    let stack = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.set_vexpand(true);
    let get = std::rc::Rc::new(get);
    let fill = {
        let (w, stack, get, ctx) = (win.clone(), stack.clone(), get.clone(), ctx.clone());
        move || {
            while let Some(c) = stack.first_child() {
                stack.remove(&c);
            }
            let videos = get();
            if videos.is_empty() {
                stack.append(&widgets::empty("view-list-symbolic", empty.0, Some(empty.1)));
                return;
            }
            // Big lists: the first 200 (more as you scroll would need paging the library; 200 covers most).
            let shown: Vec<Video> = videos.iter().take(300).cloned().collect();
            let play = widgets::cta(t("Play all"), Some("media-playback-start-symbolic"), {
                let (w, v) = (w.clone(), shown.clone());
                move |_| crate::player::play_list(&w, v.clone(), 0, None)
            });
            play.set_margin_start(20);
            play.set_margin_end(20);
            play.set_margin_top(6);
            play.set_margin_bottom(14);
            stack.append(&play);
            let l = cards::video_list(&w, &shown, false, ctx.clone());
            l.set_margin_start(20);
            l.set_margin_end(20);
            stack.append(&l);
        }
    };
    fill();
    let again = widgets::gently(&stack, std::rc::Rc::new(fill));
    library::watch(&stack, move || again());
    body.append(&stack);
    let list = widgets::scroll(&body);
    if synced_too { widgets::page(title, &synced(win, list)) } else { widgets::page(title, &list) }
}

pub fn open_history(win: &Window) {
    let (page, header) = list_page(win, t("History"), true, (t("No history"), t("Videos you watch show up here.")), || library::with(|l| l.history.iter().map(|h| h.video.clone()).collect()), |_| Ctx::History);
    let w = win.clone();
    let clear = widgets::icon_button("edit-clear-all-symbolic", t("Clear history"), move |_| widgets::clear_history(&w));
    clear.add_css_class("square-button");
    clear.set_valign(gtk::Align::Center);
    header.pack_end(&clear);
    win.push(&page);
    // With history sync on: what you watched on your other devices, read now (three pages).
    read_history(win, 3, || {});
}

pub fn open_watch_later(win: &Window) {
    let (page, _) = list_page(win, t("Watch later"), false, (t("Nothing saved"), t("Save videos for later from their ⋮ menu.")), || library::with(|l| l.watch_later.clone()), |_| Ctx::WatchLater);
    win.push(&page);
}

pub fn open_local_playlist(win: &Window, id: &str) {
    let name = library::with(|l| l.playlists.iter().find(|p| p.id == id).map(|p| p.name.clone()));
    let Some(name) = name else { return };
    let id2 = id.to_string();
    let id3 = id.to_string();
    let (page, header) = list_page(win, &name, false, (t("Empty playlist"), t("Add videos from their ⋮ menu.")), move || library::with(|l| l.playlists.iter().find(|p| p.id == id2).map(|p| p.videos.clone()).unwrap_or_default()), move |_| Ctx::Local(id3.clone()));
    let (w, pid) = (win.clone(), id.to_string());
    let more = widgets::icon_button("view-more-symbolic", t("More"), move |_| {
        let mut a: Vec<(&'static str, String, Box<dyn Fn()>)> = vec![];
        let (w2, pid2) = (w.clone(), pid.clone());
        a.push((
            "document-edit-symbolic",
            t("Rename").into(),
            Box::new(move || {
                let cur = library::with(|l| l.playlists.iter().find(|p| p.id == pid2).map(|p| p.name.clone())).unwrap_or_default();
                let pid3 = pid2.clone();
                widgets::prompt(&w2, t("Rename playlist"), None, &cur, t("Name"), t("Rename"), gtk::InputPurpose::FreeForm, move |n| {
                    if !n.trim().is_empty() {
                        library::rename_playlist(&pid3, &n);
                    }
                });
            }),
        ));
        let (w2, pid2) = (w.clone(), pid.clone());
        a.push((
            "edit-delete-symbolic",
            t("Delete playlist").into(),
            Box::new(move || {
                let (w3, pid3) = (w2.clone(), pid2.clone());
                widgets::confirm(&w2, t("Delete this playlist?"), None, t("Delete"), true, move || {
                    library::delete_playlist(&pid3);
                    w3.pop();
                });
            }),
        ));
        crate::ui::menus::sheet(&w, t("Playlist"), a);
    });
    more.add_css_class("square-button");
    more.set_valign(gtk::Align::Center);
    header.pack_end(&more);
    win.push(&page);
}
