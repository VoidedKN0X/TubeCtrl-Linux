// SPDX-License-Identifier: GPL-3.0-only
//! The mini player: the video keeps playing small above the tab bar (or under pushed screens)
//! when you leave the watch page; tap it to go back, × to stop. Phosh has no picture-in-picture
//! (no floating windows), so this is TubeCtrl's own.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use super::Mode;
use crate::i18n::t;
use crate::ui::images;
use crate::ui::window::Window;

struct Mini {
    root: gtk::Box,
    picture: gtk::Picture,
    art: gtk::Picture,
    title: gtk::Label,
    channel: gtk::Label,
    play: gtk::Button,
    progress: gtk::ProgressBar,
}

thread_local! {
    static MINI: RefCell<Option<Rc<Mini>>> = const { RefCell::new(None) };
}

fn build(win: &Window) -> Rc<Mini> {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("mini-player");
    root.set_overflow(gtk::Overflow::Hidden);
    let progress = gtk::ProgressBar::builder().css_classes(["mini-progress"]).build();
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
    row.set_margin_start(8);
    row.set_margin_end(8);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    let vid = gtk::Overlay::builder().css_classes(["mini-video"]).overflow(gtk::Overflow::Hidden).build();
    let art = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).build();
    vid.set_child(Some(&art));
    vid.add_overlay(&picture);
    // Exactly 100×56 (16:9): the video's own size never widens the bar.
    let vid_box = crate::ui::aspect::Aspect::new(&vid, 16.0 / 9.0, 100);
    vid_box.set_valign(gtk::Align::Center);
    row.append(&vid_box);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    // Titles shrink to "…" rather than widen the bar, in any language.
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).max_width_chars(1).hexpand(true).css_classes(["row-title"]).build();
    let channel = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).max_width_chars(1).hexpand(true).css_classes(["card-subtitle"]).build();
    text.append(&title);
    text.append(&channel);
    row.append(&text);
    let play = gtk::Button::builder().icon_name("media-playback-pause-symbolic").tooltip_text(t("Play or pause")).css_classes(["mini-play"]).valign(gtk::Align::Center).build();
    play.connect_clicked(|_| {
        if let Some(p) = super::active() {
            p.toggle_play();
        }
    });
    row.append(&play);
    let close = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(t("Stop")).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
    close.connect_clicked(|_| super::stop());
    row.append(&close);
    root.append(&progress);
    root.append(&row);
    let tap = gtk::GestureClick::new();
    let w = win.clone();
    tap.connect_released(move |g, _, x, _| {
        // Not when the tap was on a button.
        if let Some(widget) = g.widget() {
            if let Some(picked) = widget.pick(x, 20.0, gtk::PickFlags::DEFAULT) {
                if picked.ancestor(gtk::Button::static_type()).is_some() || picked.is::<gtk::Button>() {
                    return;
                }
            }
        }
        if let Some(p) = super::active() {
            super::screen::open(&w, &p);
        }
    });
    root.add_controller(tap);
    // A swipe down closes it (and stops), like YouTube's.
    let drag = gtk::GestureDrag::new();
    drag.connect_drag_update(|g, dx, dy| {
        if dy > 24.0 && dy > dx.abs() * 1.5 {
            g.set_state(gtk::EventSequenceState::Claimed);
        }
    });
    drag.connect_drag_end(|_, dx, dy| {
        if dy > 48.0 && dy > dx.abs() * 1.5 {
            super::stop();
        }
    });
    root.add_controller(drag);
    Rc::new(Mini { root, picture, art, title, channel, play, progress })
}

fn refresh(m: &Mini) {
    let Some(p) = super::active() else {
        m.root.set_visible(false);
        return;
    };
    let v = p.video.borrow().clone();
    let show = v.is_some() && p.mode.get() == Mode::Video;
    m.root.set_visible(show);
    let Some(v) = v else { return };
    let paintable = p.engine().paintable();
    if m.picture.paintable().as_ref() != Some(&paintable) {
        m.picture.set_paintable(Some(&paintable));
    }
    m.picture.set_visible(!p.audio_only.get());
    let url = v.thumb_url();
    if unsafe { m.art.data::<String>("tubectrl-url").map(|u| u.as_ref().clone()) } != Some(url.clone()) {
        images::load(&m.art, &url);
    }
    if m.title.label() != v.title {
        m.title.set_label(&v.title);
    }
    if m.channel.label() != v.channel {
        m.channel.set_label(&v.channel);
    }
    let st = p.state();
    m.play.set_icon_name(if st.play_when_ready && !st.ended { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    m.progress.set_fraction(if st.duration_ms > 0 { (st.position_ms as f64 / st.duration_ms as f64).clamp(0.0, 1.0) } else { 0.0 });
}

/// The one mini player (the window puts it where it belongs).
pub fn widget(win: &Window) -> gtk::Box {
    if let Some(m) = MINI.with(|m| m.borrow().clone()) {
        refresh(&m);
        return m.root.clone();
    }
    let m = build(win);
    MINI.with(|x| x.replace(Some(m.clone())));
    follow();
    refresh(&m);
    m.root.clone()
}

thread_local! {
    static FOLLOWING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Follows the player while there is one (called when a player starts); once it's gone, a last
/// refresh hides the bar and the timer stops (it used to wake the phone twice a second for ever).
pub fn follow() {
    if MINI.with(|m| m.borrow().is_none()) || FOLLOWING.with(|f| f.replace(true)) {
        return;
    }
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
        let Some(m) = MINI.with(|m| m.borrow().clone()) else {
            FOLLOWING.with(|f| f.set(false));
            return gtk::glib::ControlFlow::Break;
        };
        if m.root.is_mapped() || m.root.is_visible() {
            refresh(&m);
        } else if super::active().is_some_and(|p| p.video.borrow().is_some() && p.mode.get() == Mode::Video) {
            refresh(&m);
        }
        if super::active().is_none() {
            refresh(&m);
            FOLLOWING.with(|f| f.set(false));
            return gtk::glib::ControlFlow::Break;
        }
        gtk::glib::ControlFlow::Continue
    });
}
