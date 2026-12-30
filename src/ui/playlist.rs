// SPDX-License-Identifier: GPL-3.0-only
//! A YouTube playlist: title, owner, count, Play all, Save to your library, and its videos.

use adw::prelude::*;

use crate::data::library;
use crate::i18n::t;
use crate::ui::cards::Endless;
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::models::Playlist;
use crate::yt::playlist::PlaylistPage;

fn show(win: &Window, p: PlaylistPage) -> gtk::Widget {
    let head = gtk::Box::new(gtk::Orientation::Vertical, 8);
    head.set_margin_start(20);
    head.set_margin_end(20);
    head.set_margin_bottom(14);
    head.append(&gtk::Label::builder().label(&p.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["channel-name"]).build());
    let meta: Vec<&str> = [p.channel.as_str(), p.count_text.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !meta.is_empty() {
        head.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    }
    if !p.description.is_empty() {
        head.append(&gtk::Label::builder().label(&p.description).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).build());
    }
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    let videos = p.first.videos();
    let play = widgets::cta(t("Play all"), Some("media-playback-start-symbolic"), {
        let (w, v) = (win.clone(), videos.clone());
        move |_| crate::player::play_list(&w, v.clone(), 0, None)
    });
    play.set_hexpand(true);
    actions.append(&play);
    let saved = Playlist { id: p.id.clone(), title: p.title.clone(), channel: p.channel.clone(), channel_id: p.channel_id.clone(), count: None, thumbnail: videos.first().map(|v| v.thumb_url()) };
    let save = gtk::Button::builder().css_classes(["round-action"]).valign(gtk::Align::Center).build();
    let set = {
        let (b, id) = (save.clone(), p.id.clone());
        move || {
            let on = library::is_saved_playlist(&id);
            b.set_icon_name(if on { "object-select-symbolic" } else { "bookmark-new-symbolic" });
            b.set_tooltip_text(Some(if on { t("Remove from your library") } else { t("Save to your library") }));
            if on { b.add_css_class("active") } else { b.remove_css_class("active") }
        }
    };
    set();
    library::watch(&save, set);
    save.connect_clicked(move |_| library::toggle_saved_playlist(&saved));
    actions.append(&save);
    head.append(&actions);
    let w = win.clone();
    let e = Endless::new(win, Some(head.upcast_ref()), p.first, false, move |tok| async move { crate::yt::channel::more(&tok, None).await });
    e.set_inset(20);
    let _ = w;
    e.widget().upcast()
}

pub fn open(win: &Window, id: &str) {
    let id = id.to_string();
    let w = win.clone();
    let loader = widgets::Loader::new(move |_| {
        let id = id.clone();
        async move { crate::yt::playlist::open(&id).await }
    }, move |p| show(&w, p));
    let (page, _) = widgets::page(t("Playlist"), &loader.root);
    win.push(&page);
}
