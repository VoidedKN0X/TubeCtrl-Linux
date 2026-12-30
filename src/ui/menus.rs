// SPDX-License-Identifier: GPL-3.0-only
//! The ⋮ menu of a video (and the long press): play next, queue, sound only, Watch later, add
//! to a playlist, share, open on YouTube, the channel, and removing it from where it is.

use adw::prelude::*;

use crate::data::library;
use crate::i18n::{f, t};
use crate::ui::cards::Ctx;
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::models::Video;

/// A bottom sheet of actions: (icon, label, action).
pub fn sheet(win: &Window, title: &str, actions: Vec<(&'static str, String, Box<dyn Fn()>)>) {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    for (icon, label, act) in actions {
        let r = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&label)).activatable(true).build();
        r.add_prefix(&widgets::row_tile(icon));
        let d2 = d.clone();
        r.connect_activated(move |_| {
            d2.close();
            act();
        });
        list.append(&r);
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(18);
    body.append(&list);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&body).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&super::widgets::sheet_bar(title));
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

type Action = (&'static str, String, Box<dyn Fn()>);

pub fn video(win: &Window, v: &Video, ctx: &Ctx) {
    video_and(win, v, ctx, None);
}

/// As [video], with `first` above the rest.
pub fn video_and(win: &Window, v: &Video, ctx: &Ctx, first: Option<Action>) {
    let mut a: Vec<Action> = first.into_iter().collect();
    let (w, vv) = (win.clone(), v.clone());
    a.push(("media-skip-forward-symbolic", t("Play next").into(), Box::new(move || crate::player::enqueue(&w, &vv, true))));
    let (w, vv) = (win.clone(), v.clone());
    a.push(("view-list-ordered-symbolic", t("Add to queue").into(), Box::new(move || crate::player::enqueue(&w, &vv, false))));
    let (w, vv) = (win.clone(), v.clone());
    a.push((
        "audio-headphones-symbolic",
        t("Play as audio only").into(),
        Box::new(move || {
            if let Some(p) = crate::player::active() {
                p.audio_only.set(true);
            } else {
                crate::data::prefs::update(|p| p.audio_only = true);
            }
            crate::player::play(&w, &vv, None);
        }),
    ));
    let in_wl = library::in_watch_later(&v.id);
    let (w, vv) = (win.clone(), v.clone());
    a.push((
        "preferences-system-time-symbolic",
        if in_wl { t("Remove from Watch later").into() } else { t("Save to Watch later").into() },
        Box::new(move || {
            let added = library::toggle_watch_later(&vv);
            let w = w.clone();
            crate::data::library::when_saved(move || w.toast(if added { t("Saved to Watch later") } else { t("Removed from Watch later") }));
        }),
    ));
    let (w, vv) = (win.clone(), v.clone());
    a.push(("list-add-symbolic", t("Add to playlist").into(), Box::new(move || add_to_playlist(&w, &vv))));
    let (w, vv) = (win.clone(), v.clone());
    a.push(("send-to-symbolic", t("Share").into(), Box::new(move || share(&w, &vv.watch_url(), &vv.title))));
    if !v.channel_id.is_empty() {
        let (w, id) = (win.clone(), v.channel_id.clone());
        a.push(("avatar-default-symbolic", f("Go to {a0}", &[("a0", &if v.channel.is_empty() { t("the channel").to_string() } else { v.channel.clone() })]), Box::new(move || crate::ui::channel::open(&w, &id))));
    }
    let (w, url) = (win.clone(), v.watch_url());
    a.push(("web-browser-symbolic", t("Open on youtube.com").into(), Box::new(move || widgets::open_url(&w, &url))));
    match ctx {
        Ctx::History => {
            let (id, w) = (v.id.clone(), win.clone());
            a.push((
                "edit-delete-symbolic",
                t("Remove from history").into(),
                Box::new(move || {
                    // In your YouTube history too? Only when you say so.
                    if crate::data::history_sync::on() {
                        let (id1, id2, w2) = (id.clone(), id.clone(), w.clone());
                        widgets::youtube_too(
                            &w,
                            t("Remove from YouTube's history too?"),
                            t("\"Only here\" removes the video from the history on this phone and leaves your YouTube account's history as it is."),
                            true,
                            move || library::remove_from_history(&id1),
                            move || {
                                library::remove_from_history(&id2);
                                widgets::on_youtube(&w2, crate::data::history_sync::remove_remote(id2.clone()));
                            },
                        );
                    } else {
                        library::remove_from_history(&id);
                    }
                }),
            ));
        }
        Ctx::Local(pid) => {
            let (pid1, id1) = (pid.clone(), v.id.clone());
            a.push(("list-remove-symbolic", t("Remove from this playlist").into(), Box::new(move || library::remove_from_playlist(&pid1, &id1))));
            let (pid, id) = (pid.clone(), v.id.clone());
            let (pid2, id2) = (pid.clone(), id.clone());
            a.push(("go-up-symbolic", t("Move up").into(), Box::new(move || library::move_in_playlist(&pid, &id, -1))));
            a.push(("go-down-symbolic", t("Move down").into(), Box::new(move || library::move_in_playlist(&pid2, &id2, 1))));
        }
        Ctx::Queue(i) => {
            let i = *i;
            a.push((
                "list-remove-symbolic",
                t("Remove from the queue").into(),
                Box::new(move || {
                    if let Some(p) = crate::player::active() {
                        p.remove_from_queue(i);
                    }
                }),
            ));
        }
        _ => {}
    }
    sheet(win, &v.title, a);
}

/// Copies a link and offers it to other apps (Phosh has no share sheet: the clipboard is it).
pub fn share(win: &Window, url: &str, _title: &str) {
    win.widget().clipboard().set_text(url);
    win.toast(t("Link copied"));
}

pub fn add_to_playlist(win: &Window, v: &Video) {
    if crate::data::account::signed_in() {
        account_playlists(win, v);
        return;
    }
    let lists = library::with(|l| l.playlists.iter().map(|p| (p.id.clone(), p.name.clone(), p.videos.iter().any(|x| x.id == v.id))).collect::<Vec<_>>());
    let mut a: Vec<(&'static str, String, Box<dyn Fn()>)> = vec![];
    let (w, vv) = (win.clone(), v.clone());
    a.push((
        "list-add-symbolic",
        t("New playlist").into(),
        Box::new(move || {
            let (w2, vv) = (w.clone(), vv.clone());
            widgets::prompt(&w, t("New playlist"), None, "", t("Name"), t("Create"), gtk::InputPurpose::FreeForm, move |name| {
                if name.trim().is_empty() {
                    return;
                }
                let id = library::new_playlist(&name);
                library::add_to_playlist(&id, &vv);
                let (w3, name) = (w2.clone(), name.trim().to_string());
                library::when_saved(move || w3.toast(&f("Added to {a0}", &[("a0", &name)])));
            });
        }),
    ));
    for (id, name, has) in lists {
        let (w, vv) = (win.clone(), v.clone());
        let n2 = name.clone();
        a.push((
            if has { "object-select-symbolic" } else { "view-list-symbolic" },
            name,
            Box::new(move || {
                let text = if has {
                    library::remove_from_playlist(&id, &vv.id);
                    f("Removed from {a0}", &[("a0", &n2)])
                } else {
                    library::add_to_playlist(&id, &vv);
                    f("Added to {a0}", &[("a0", &n2)])
                };
                let w = w.clone();
                library::when_saved(move || w.toast(&text));
            }),
        ));
    }
    sheet(win, t("Add to playlist"), a);
}


/// Signed in: your account's playlists, with this video in them or not.
fn account_playlists(win: &Window, v: &Video) {
    let (w, vv) = (win.clone(), v.clone());
    crate::rt::spawn_local(async move {
        let id = vv.id.clone();
        let r = crate::rt::run(async move { crate::yt::me::playlists_for(&id).await }).await;
        let lists = match r {
            Ok(l) => l,
            Err(e) => {
                w.toast(&crate::ui::util::humanize(&e));
                return;
            }
        };
        let mut a: Vec<(&'static str, String, Box<dyn Fn()>)> = vec![];
        let (w2, v2) = (w.clone(), vv.clone());
        a.push((
            "list-add-symbolic",
            t("New playlist").into(),
            Box::new(move || {
                let (w3, vid) = (w2.clone(), v2.id.clone());
                widgets::prompt(&w2, t("New playlist"), Some(t("A private playlist on your YouTube account")), "", t("Name"), t("Create"), gtk::InputPurpose::FreeForm, move |name| {
                    if name.trim().is_empty() {
                        return;
                    }
                    let (w4, vid, name) = (w3.clone(), vid.clone(), name.trim().to_string());
                    crate::rt::spawn_local(async move {
                        let n2 = name.clone();
                        match crate::rt::run(async move { crate::yt::me::create_playlist(&n2, &vid).await }).await {
                            Ok(_) => w4.toast(&f("Added to {a0}", &[("a0", &name)])),
                            Err(e) => w4.toast(&crate::ui::util::humanize(&e)),
                        }
                    });
                });
            }),
        ));
        for (pid, name, has) in lists {
            let (w2, vid, n2) = (w.clone(), vv.id.clone(), name.clone());
            a.push((
                if has { "object-select-symbolic" } else { "view-list-symbolic" },
                name,
                Box::new(move || {
                    let (w3, vid, pid, n2) = (w2.clone(), vid.clone(), pid.clone(), n2.clone());
                    crate::rt::spawn_local(async move {
                        match crate::rt::run(async move { crate::yt::me::add_to_playlist(&pid, &vid, !has).await }).await {
                            Ok(()) => w3.toast(&if has { f("Removed from {a0}", &[("a0", &n2)]) } else { f("Added to {a0}", &[("a0", &n2)]) }),
                            Err(e) => w3.toast(&crate::ui::util::humanize(&e)),
                        }
                    });
                }),
            ));
        }
        sheet(&w, t("Save to playlist"), a);
    });
}
