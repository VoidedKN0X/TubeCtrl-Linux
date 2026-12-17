// SPDX-License-Identifier: GPL-3.0-only
//! The Shorts tab: full-screen vertical videos, one swipe up for the next. The feed is YouTube's
//! own endless Shorts sequence (the one anyone gets without an account); a Short opened from a
//! channel or a link plays first, with the rest of that channel's Shorts after it. Likes and
//! dislikes come from Return YouTube Dislike; SponsorBlock works here too.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::window::Window;
use crate::ui::{fmt, images, widgets};
use crate::yt::models::Video;

struct Page {
    root: gtk::Overlay,
    /// The thumbnail, until the video shows.
    art: gtk::Picture,
    picture: gtk::Picture,
    title: gtk::Label,
    channel: gtk::Label,
    likes: gtk::Label,
    dislikes: gtk::Label,
    sub_box: gtk::Box,
    progress: gtk::ProgressBar,
    paused: gtk::Image,
}

struct Shorts {
    win: Window,
    carousel: adw::Carousel,
    videos: RefCell<Vec<Video>>,
    pages: RefCell<Vec<Page>>,
    next: RefCell<Option<String>>,
    loading: Cell<bool>,
    current: Cell<Option<usize>>,
    visible: Cell<bool>,
    /// The player this listens to (its first picture shows at once).
    listening: RefCell<std::rc::Weak<crate::player::Player>>,
    /// The follow timer runs (only while visible).
    ticking: Cell<bool>,
    status: gtk::Stack,
}

thread_local! {
    static SHORTS: RefCell<Option<Rc<Shorts>>> = const { RefCell::new(None) };
    static REMEMBERED: RefCell<Vec<Video>> = const { RefCell::new(Vec::new()) };
}

/// Shorts listed on a channel: opening one plays these after it.
pub fn remember_list(list: Vec<Video>) {
    REMEMBERED.with(|r| r.replace(list));
}

fn side_button(icon: &str, tip: &str) -> (gtk::Button, gtk::Label) {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["shorts-side"]).build();
    let l = gtk::Label::builder().css_classes(["shorts-count"]).build();
    (b, l)
}

impl Shorts {
    fn page_for(self: &Rc<Self>, v: &Video) -> Page {
        let root = gtk::Overlay::builder().css_classes(["shorts-page"]).hexpand(true).vexpand(true).overflow(gtk::Overflow::Hidden).build();
        // The picture ends above the floating tab bar (the bar never covers the video); the title and
        // buttons sit on its lower part, as on YouTube.
        let art = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).margin_bottom(widgets::BOTTOM_CLEARANCE).build();
        images::load(&art, &v.thumbnail.clone().unwrap_or_else(|| format!("https://i.ytimg.com/vi/{}/hq2.jpg", v.id)));
        root.set_child(Some(&art));
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).hexpand(true).vexpand(true).margin_bottom(widgets::BOTTOM_CLEARANCE).visible(false).build();
        root.add_overlay(&picture);
        let shade = gtk::Box::builder().css_classes(["shorts-shade"]).can_target(false).build();
        root.add_overlay(&shade);
        let paused = gtk::Image::builder().icon_name("media-playback-start-symbolic").pixel_size(56).css_classes(["shorts-paused"]).halign(gtk::Align::Center).valign(gtk::Align::Center).visible(false).can_target(false).build();
        root.add_overlay(&paused);
        // Bottom left: channel and title, above the tab bar.
        let info = gtk::Box::new(gtk::Orientation::Vertical, 8);
        info.set_valign(gtk::Align::End);
        info.set_halign(gtk::Align::Start);
        info.set_margin_start(20);
        info.set_margin_end(84);
        info.set_margin_bottom(widgets::BOTTOM_CLEARANCE + 4);
        let sub_box = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        let channel = gtk::Label::builder().label(&v.channel).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["shorts-channel"]).build();
        sub_box.append(&channel);
        info.append(&sub_box);
        let title = gtk::Label::builder().label(&v.title).xalign(0.0).wrap(true).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["shorts-title"]).build();
        info.append(&title);
        root.add_overlay(&info);
        // Right: like, dislike, comments, share, more.
        let side = gtk::Box::new(gtk::Orientation::Vertical, 4);
        side.set_valign(gtk::Align::End);
        side.set_halign(gtk::Align::End);
        side.set_margin_end(12);
        side.set_margin_bottom(widgets::BOTTOM_CLEARANCE + 4);
        let (like, likes) = side_button("tube-like-symbolic", t("Likes"));
        like.set_can_target(false);
        side.append(&like);
        side.append(&likes);
        let (dislike, dislikes) = side_button("tube-dislike-symbolic", t("Dislikes, estimated by Return YouTube Dislike"));
        dislike.set_can_target(false);
        side.append(&dislike);
        side.append(&dislikes);
        let (comments, cl) = side_button("chat-message-new-symbolic", t("Comments"));
        cl.set_label(t("Comments"));
        let (w, id) = (self.win.clone(), v.id.clone());
        comments.connect_clicked(move |_| crate::ui::comments::open_for(&w, &id));
        side.append(&comments);
        side.append(&cl);
        let (share, sl) = side_button("send-to-symbolic", t("Share"));
        sl.set_label(t("Share"));
        let (w, vv) = (self.win.clone(), v.clone());
        share.connect_clicked(move |_| crate::ui::menus::share(&w, &format!("https://www.youtube.com/shorts/{}", vv.id), &vv.title));
        side.append(&share);
        side.append(&sl);
        let (more, _) = side_button("view-more-symbolic", t("More"));
        let (w, me) = (self.win.clone(), Rc::downgrade(self));
        let vid = v.id.clone();
        more.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let v = me.videos.borrow().iter().find(|x| x.id == vid).cloned();
            if let Some(v) = v {
                crate::ui::menus::video(&w, &Video { short: false, ..v }, &crate::ui::cards::Ctx::Plain);
            }
        });
        side.append(&more);
        root.add_overlay(&side);
        let progress = gtk::ProgressBar::builder().css_classes(["shorts-progress"]).valign(gtk::Align::End).margin_bottom(widgets::BOTTOM_CLEARANCE).build();
        root.add_overlay(&progress);
        // A tap pauses and plays.
        let tap = gtk::GestureClick::new();
        tap.connect_released(|_, n, _, _| {
            if n == 1 {
                if let Some(p) = crate::player::active() {
                    p.toggle_play();
                }
            }
        });
        root.add_controller(tap);
        Page { root, art, picture, title, channel, likes, dislikes, sub_box, progress, paused }
    }

    fn add(self: &Rc<Self>, list: Vec<Video>) {
        let first = self.videos.borrow().is_empty();
        for v in list {
            if self.videos.borrow().iter().any(|x| x.id == v.id) {
                continue;
            }
            let p = self.page_for(&v);
            self.carousel.append(&p.root);
            self.pages.borrow_mut().push(p);
            self.videos.borrow_mut().push(v);
        }
        self.status.set_visible_child_name(if self.videos.borrow().is_empty() { "status" } else { "shorts" });
        if first && !self.videos.borrow().is_empty() && self.visible.get() {
            self.play_at(0);
        }
    }

    fn load_more(self: &Rc<Self>) {
        if self.loading.replace(true) {
            return;
        }
        let token = self.next.borrow().clone();
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(async move {
                match token {
                    Some(t) => crate::yt::shorts::more(&t).await,
                    None => crate::yt::shorts::seedless().await,
                }
            })
            .await;
            me.loading.set(false);
            match r {
                Ok(seq) => {
                    me.next.replace(seq.next);
                    me.add(seq.ids.into_iter().map(|id| Video { id, short: true, ..Default::default() }).collect());
                }
                Err(e) => {
                    if me.videos.borrow().is_empty() {
                        me.status.set_visible_child_name("status");
                    }
                    me.win.toast(&crate::ui::util::humanize(&e));
                }
            }
        });
    }

    fn play_at(self: &Rc<Self>, i: usize) {
        let Some(v) = self.videos.borrow().get(i).cloned() else { return };
        if let Some(old) = self.current.get() {
            if let Some(p) = self.pages.borrow().get(old) {
                p.picture.set_visible(false);
                p.art.set_opacity(1.0);
                p.picture.set_paintable(gtk::gdk::Paintable::NONE);
            }
        }
        self.current.set(Some(i));
        if let Some(player) = crate::player::play_short(&self.win, &v) {
            let known = self.listening.borrow().ptr_eq(&Rc::downgrade(&player));
            if !known {
                self.listening.replace(Rc::downgrade(&player));
                let me = Rc::downgrade(self);
                player.listen(&self.carousel, move || {
                    if let Some(me) = me.upgrade().filter(|m| m.visible.get()) {
                        me.refresh();
                    }
                });
            }
            self.refresh();
        }
        // Near the end: more.
        if i + 3 >= self.videos.borrow().len() {
            self.load_more();
        }
    }

    /// Follows the player: title, channel, likes, progress.
    fn refresh(self: &Rc<Self>) {
        let Some(i) = self.current.get() else { return };
        let Some(p) = crate::player::active() else { return };
        if p.mode.get() != crate::player::Mode::Short {
            return;
        }
        let pages = self.pages.borrow();
        let Some(page) = pages.get(i) else { return };
        let paintable = p.engine().paintable();
        if page.picture.paintable().as_ref() != Some(&paintable) {
            page.picture.set_paintable(Some(&paintable));
        }
        // The thumbnail stays until this Short's first picture is there: the player still holds the
        // previous Short's last picture and then goes black, which flashed on every swipe.
        let ready = p.engine().has_picture();
        if page.picture.is_visible() != ready {
            page.picture.set_visible(ready);
            // A Short that isn't full height sits on black, not on pieces of its thumbnail.
            page.art.set_opacity(if ready { 0.0 } else { 1.0 });
        }
        if let Some(v) = p.video.borrow().as_ref() {
            if v.id == self.videos.borrow().get(i).map(|x| x.id.clone()).unwrap_or_default() {
                if page.title.label() != v.title && !v.title.is_empty() {
                    page.title.set_label(&v.title);
                }
                if page.channel.label() != v.channel && !v.channel.is_empty() {
                    page.channel.set_label(&v.channel);
                    if page.sub_box.last_child().map(|c| c.is::<gtk::Button>()) != Some(true) && !v.channel_id.is_empty() {
                        let b = crate::ui::cards::subscribe_button(&v.channel_id, &v.channel, None, true);
                        page.sub_box.append(&b);
                        let ch = gtk::GestureClick::new();
                        let (w, id) = (self.win.clone(), v.channel_id.clone());
                        ch.connect_released(move |_, _, _, _| crate::ui::channel::open(&w, &id));
                        page.channel.add_controller(ch);
                    }
                }
                if let Some(vs) = self.videos.borrow_mut().get_mut(i) {
                    if vs.title.is_empty() {
                        vs.title = v.title.clone();
                        vs.channel = v.channel.clone();
                        vs.channel_id = v.channel_id.clone();
                    }
                }
            }
        }
        if let Some(votes) = p.votes.borrow().as_ref() {
            page.likes.set_label(&fmt::compact(votes.likes));
            page.dislikes.set_label(&fmt::compact(votes.dislikes));
        }
        let st = p.state();
        page.paused.set_visible(!st.play_when_ready && !p.loading.get());
        page.progress.set_fraction(if st.duration_ms > 0 { (st.position_ms as f64 / st.duration_ms as f64).clamp(0.0, 1.0) } else { 0.0 });
    }
}

pub fn tab(win: &Window) -> gtk::Widget {
    let carousel = adw::Carousel::builder().orientation(gtk::Orientation::Vertical).vexpand(true).hexpand(true).allow_scroll_wheel(true).build();
    let status = gtk::Stack::new();
    status.add_named(&widgets::loading(), Some("loading"));
    let w = win.clone();
    let retry = widgets::empty_with_button("tube-shorts-symbolic", t("No Shorts"), Some(t("YouTube didn't send any Shorts. Check your connection.")), t("Retry"), move || {
        if let Some(s) = SHORTS.with(|s| s.borrow().clone()) {
            s.status.set_visible_child_name("loading");
            s.load_more();
        }
        let _ = &w;
    });
    status.add_named(&retry, Some("status"));
    status.add_named(&carousel, Some("shorts"));
    status.set_visible_child_name("loading");
    let me = Rc::new(Shorts { win: win.clone(), carousel: carousel.clone(), videos: RefCell::new(vec![]), pages: RefCell::new(vec![]), next: RefCell::new(None), loading: Cell::new(false), current: Cell::new(None), listening: RefCell::new(std::rc::Weak::new()), visible: Cell::new(false), ticking: Cell::new(false), status: status.clone() });
    let mw = Rc::downgrade(&me);
    carousel.connect_page_changed(move |_, i| {
        if let Some(me) = mw.upgrade() {
            if me.visible.get() && me.current.get() != Some(i as usize) {
                me.play_at(i as usize);
            }
        }
    });
    SHORTS.with(|s| s.replace(Some(me.clone())));
    // For checking on a device: TUBECTRL_TEST_SHORTS_NEXT=8 swipes to the next Short every 8 s.
    if crate::test_mode() {
        if let Some(secs) = crate::hook!("TUBECTRL_TEST_SHORTS_NEXT").ok().and_then(|v| v.parse::<u32>().ok()) {
            let c = carousel.clone();
            gtk::glib::timeout_add_seconds_local(secs, move || {
                let i = c.position().round() as u32 + 1;
                if i < c.n_pages() {
                    c.scroll_to(&c.nth_page(i), true);
                }
                gtk::glib::ControlFlow::Continue
            });
        }
    }
    status.upcast()
}

/// Keeps the Short on screen in step with the player, only while the Shorts tab shows (a timer
/// running all the time woke the phone 2.5 times a second for nothing).
fn follow(me: &Rc<Shorts>) {
    if me.ticking.replace(true) {
        return;
    }
    let mw = Rc::downgrade(me);
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(400), move || match mw.upgrade() {
        Some(me) if me.visible.get() => {
            me.refresh();
            gtk::glib::ControlFlow::Continue
        }
        Some(me) => {
            me.ticking.set(false);
            gtk::glib::ControlFlow::Break
        }
        None => gtk::glib::ControlFlow::Break,
    });
}

/// The Shorts tab came into view (play) or went (pause).
pub fn tab_visible(on: bool) {
    let Some(me) = SHORTS.with(|s| s.borrow().clone()) else { return };
    if me.visible.replace(on) == on {
        return;
    }
    if on {
        follow(&me);
        if me.videos.borrow().is_empty() {
            me.load_more();
        } else {
            let i = me.carousel.position().round() as usize;
            let same = crate::player::active().is_some_and(|p| p.mode.get() == crate::player::Mode::Short && p.video.borrow().as_ref().map(|v| v.id.clone()) == me.videos.borrow().get(i).map(|v| v.id.clone()));
            if same {
                if let Some(p) = crate::player::active() {
                    p.set_playing(true);
                }
            } else {
                me.play_at(i);
            }
        }
    } else if let Some(p) = crate::player::active() {
        if p.mode.get() == crate::player::Mode::Short {
            p.set_playing(false);
        }
    }
}

/// Plays the Short `id` in the Shorts tab (first, then what was listed with it, then the feed).
pub fn open_one(win: &Window, id: &str) {
    win.select_tab("shorts");
    let Some(me) = SHORTS.with(|s| s.borrow().clone()) else { return };
    let mut list: Vec<Video> = REMEMBERED.with(|r| r.borrow().clone());
    let start = list.iter().position(|v| v.id == id);
    let list: Vec<Video> = match start {
        Some(i) => list.split_off(i),
        None => vec![Video { id: id.to_string(), short: true, ..Default::default() }],
    };
    // Put them in front of what's there: start over with them. Removing pages moves the carousel
    // (page-changed): not "visible" meanwhile, so that doesn't start the old Shorts.
    me.visible.set(false);
    while me.carousel.n_pages() > 0 {
        let c = me.carousel.nth_page(0);
        me.carousel.remove(&c);
    }
    me.pages.borrow_mut().clear();
    me.videos.borrow_mut().clear();
    me.current.set(None);
    me.visible.set(true);
    follow(&me);
    me.add(list);
    if me.current.get().is_none() {
        me.play_at(0);
    }
}
