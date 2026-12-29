// SPDX-License-Identifier: GPL-3.0-only
//! The Shorts tab: full-screen vertical videos, one swipe up for the next. The feed is YouTube's
//! own endless Shorts sequence (the one anyone gets without an account); a Short opened from a
//! channel or a link plays first, with the rest of that channel's Shorts after it. Likes and
//! dislikes come from Return YouTube Dislike; SponsorBlock works here too. A Short repeats, or with "Auto-scroll
//! Shorts" on the next one comes when it ends.
//!
//! The list and your place in it stay for a quick look elsewhere. After [AWAY_SECS] away, or once the
//! window was closed (TubeCtrl may go on running without one), a new list comes: asked as a new
//! visitor and without the Shorts that were on screen before (data/seen.rs).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::data::seen;
use crate::i18n::t;
use crate::ui::pull::Refresh;
use crate::ui::window::Window;
use crate::ui::{images, rating, widgets};
use crate::yt::models::Video;

/// So long away from Shorts (another tab, another app), and you start with new ones.
const AWAY_SECS: i64 = 30 * 60;

fn away_secs() -> i64 {
    crate::hook!("TUBECTRL_TEST_SHORTS_AWAY").ok().filter(|_| crate::test_mode()).and_then(|v| v.parse().ok()).unwrap_or(AWAY_SECS)
}

/// Whether a list left at `left` is too old at `now` (seconds; a clock set back counts as long ago).
fn too_old(left: Option<i64>, now: i64, limit: i64) -> bool {
    left.is_some_and(|l| now - l >= limit || now < l)
}

struct Page {
    root: gtk::Overlay,
    /// The thumbnail, until the video shows.
    art: gtk::Picture,
    picture: gtk::Picture,
    title: gtk::Label,
    channel: gtk::Label,
    /// Title and "...more" (the description).
    head: gtk::Button,
    rating: Rc<rating::Rating>,
    sub_box: gtk::Box,
    progress: gtk::ProgressBar,
    paused: gtk::Image,
    /// Why this Short doesn't play, with Retry.
    error: gtk::Box,
    error_text: gtk::Label,
    side: Side,
    info: gtk::Box,
    more_word: gtk::Label,
}

/// The buttons beside a Short. Without room for all of them above each other, Auto-scroll and Share are in the menu
/// under "More" only; in a window as low as the keyboard leaves (or a phone on its side) they stand in a row.
struct Side {
    root: gtk::Box,
    auto: gtk::ToggleButton,
    /// Auto-scroll and Share, with their words.
    rest: Vec<gtk::Widget>,
    /// The words that say nothing the icon's name doesn't.
    words: Vec<gtk::Widget>,
    /// Auto-scroll isn't among the buttons.
    left_out: Rc<Cell<bool>>,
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
    /// The visitor `next` belongs to.
    visitor: RefCell<String>,
    /// When you left Shorts (None: they're in front of you).
    left: Cell<Option<i64>>,
    /// Goes up when the list is replaced: an answer asked for before that is dropped.
    turn: Cell<u64>,
    /// How far this list was seen (Shorts up to here were on screen).
    reached: Cell<usize>,
    pull: Rc<Refresh>,
    /// The next Short is coming by itself.
    moving: Cell<bool>,
    /// A finger is on the page.
    held: Cell<bool>,
    /// The Short after this one, asked for shortly before this one ends (only for Auto-scroll).
    ahead: RefCell<Option<(String, Ahead)>>,
    /// The size the pages are laid out for.
    size: Cell<(i32, i32)>,
}

#[derive(Clone, Copy, PartialEq)]
enum Ahead {
    Asked,
    Known,
    /// No connection: asked again before the next end.
    Failed,
}

/// This long before its end (ms) the next one is asked for.
const AHEAD_MS: i64 = 8000;

thread_local! {
    static SHORTS: RefCell<Option<Rc<Shorts>>> = const { RefCell::new(None) };
    static REMEMBERED: RefCell<Vec<Video>> = const { RefCell::new(Vec::new()) };
}

/// Shorts listed on a channel: opening one plays these after it.
pub fn remember_list(list: Vec<Video>) {
    REMEMBERED.with(|r| r.replace(list));
}

fn auto_on() -> bool {
    crate::data::prefs::load().auto_scroll_shorts
}

fn side_button(icon: &str, tip: &str) -> (gtk::Button, gtk::Label) {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tip).halign(gtk::Align::Center).css_classes(["shorts-side"]).build();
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
        let title = gtk::Label::builder().label(&v.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["shorts-title"]).build();
        let head_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        head_box.append(&title);
        let more_word = gtk::Label::builder().label(t("...more")).xalign(0.0).css_classes(["shorts-more"]).build();
        head_box.append(&more_word);
        let head = gtk::Button::builder().child(&head_box).css_classes(["card-button", "shorts-head"]).visible(!v.title.is_empty()).build();
        let (w, vid) = (self.win.clone(), v.id.clone());
        head.connect_clicked(move |_| {
            // (Only of the Short that plays: halfway a swipe that is still the other one.)
            if let Some(p) = crate::player::active().filter(|p| p.video.borrow().as_ref().map(|v| &v.id) == Some(&vid)) {
                crate::player::screen::description_sheet(&w, &p);
            }
        });
        info.append(&head);
        root.add_overlay(&info);
        // Right: like, dislike, comments, share, more.
        let side = gtk::Box::new(gtk::Orientation::Vertical, 4);
        side.set_valign(gtk::Align::End);
        side.set_halign(gtk::Align::End);
        side.set_margin_end(12);
        side.set_margin_bottom(widgets::BOTTOM_CLEARANCE + 4);
        let (like, likes) = side_button("tube-like-symbolic", t("Likes"));
        side.append(&like);
        side.append(&likes);
        let (dislike, dislikes) = side_button("tube-dislike-symbolic", t("Dislikes, estimated by Return YouTube Dislike"));
        side.append(&dislike);
        side.append(&dislikes);
        let rating = rating::wire(&self.win, &v.id, rating::Buttons { like, likes, dislike, dislikes }, Default::default());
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
        let auto = gtk::ToggleButton::builder().icon_name("media-playlist-consecutive-symbolic").tooltip_text(t("Auto-scroll Shorts")).active(auto_on()).halign(gtk::Align::Center).css_classes(["shorts-side"]).build();
        let al = gtk::Label::builder().label(t("Auto")).css_classes(["shorts-count"]).build();
        let mw = Rc::downgrade(self);
        auto.connect_clicked(move |b| {
            if let Some(me) = mw.upgrade() {
                me.set_auto(b.is_active());
            }
        });
        side.append(&auto);
        side.append(&al);
        let left_out = Rc::new(Cell::new(false));
        let (more, _) = side_button("view-more-symbolic", t("More"));
        let out = left_out.clone();
        let (w, me) = (self.win.clone(), Rc::downgrade(self));
        let vid = v.id.clone();
        more.connect_clicked(move |_| {
            let Some(me) = me.upgrade() else { return };
            let v = me.videos.borrow().iter().find(|x| x.id == vid).cloned();
            if let Some(v) = v {
                let on = auto_on();
                let mw = Rc::downgrade(&me);
                let auto: (&'static str, String, Box<dyn Fn()>) = (if on { "object-select-symbolic" } else { "media-playlist-consecutive-symbolic" }, if on { t("Auto-scroll on") } else { t("Auto-scroll off") }.to_string(), Box::new(move || {
                    if let Some(me) = mw.upgrade() {
                        me.set_auto(!on);
                    }
                }));
                crate::ui::menus::video_and(&w, &Video { short: false, ..v }, &crate::ui::cards::Ctx::Plain, out.get().then_some(auto));
            }
        });
        side.append(&more);
        let rest = vec![auto.clone().upcast(), al.clone().upcast(), share.clone().upcast(), sl.clone().upcast()];
        let words = vec![cl.clone().upcast(), sl.clone().upcast(), al.clone().upcast()];
        // (A tap that just misses a button doesn't pause the Short.)
        let beside = gtk::GestureClick::new();
        beside.connect_released(|g, _, _, _| {
            g.set_state(gtk::EventSequenceState::Claimed);
        });
        side.add_controller(beside);
        root.add_overlay(&side);
        let progress = gtk::ProgressBar::builder().css_classes(["shorts-progress"]).valign(gtk::Align::End).margin_bottom(widgets::BOTTOM_CLEARANCE).build();
        root.add_overlay(&progress);
        let error_text = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["shorts-title"]).build();
        let error = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).halign(gtk::Align::Center).valign(gtk::Align::Center).margin_start(24).margin_end(84).css_classes(["shorts-error"]).visible(false).build();
        error.append(&error_text);
        let retry = gtk::Button::builder().label(t("Retry")).halign(gtk::Align::Center).css_classes(["pill"]).build();
        retry.connect_clicked(|_| {
            if let Some(p) = crate::player::active() {
                p.retry();
            }
        });
        error.append(&retry);
        root.add_overlay(&error);
        // A tap pauses and plays; not a finger that stayed, nor a swipe while the next one comes by itself.
        let tap = gtk::GestureClick::new();
        let down = Rc::new(Cell::new(None::<(std::time::Instant, f64, f64)>));
        let d = down.clone();
        tap.connect_pressed(move |_, _, x, y| d.set(Some((std::time::Instant::now(), x, y))));
        tap.connect_released(move |_, n, x, y| {
            let short = down.take().is_some_and(|(at, x0, y0)| at.elapsed().as_millis() < 500 && (x - x0).hypot(y - y0) < 16.0);
            if n == 1 && short {
                if let Some(p) = crate::player::active() {
                    p.toggle_play();
                }
            }
        });
        root.add_controller(tap);
        Page { root, art, picture, title, channel, head, rating, sub_box, progress, paused, error, error_text, side: Side { root: side, auto, rest, words, left_out }, info, more_word }
    }

    fn add(self: &Rc<Self>, list: Vec<Video>) {
        let first = self.videos.borrow().is_empty();
        for v in list {
            if self.videos.borrow().iter().any(|x| x.id == v.id) {
                continue;
            }
            let p = self.page_for(&v);
            self.carousel.append(&p.root);
            self.lay_out(&p);
            self.pages.borrow_mut().push(p);
            self.videos.borrow_mut().push(v);
        }
        self.status.set_visible_child_name(if self.videos.borrow().is_empty() { "status" } else { "shorts" });
        if first && !self.videos.borrow().is_empty() && self.visible.get() {
            self.play_at(0);
        }
    }

    /// Room for the title and the buttons, whatever the height of the window and the size of the text.
    fn lay_out(&self, p: &Page) {
        let (w, h) = self.size.get();
        if h <= 0 {
            return;
        }
        // (Below this the tab bar steps aside: room.rs.)
        let low = h < 260;
        let below = if low { 0 } else { widgets::BOTTOM_CLEARANCE };
        for x in [p.art.upcast_ref::<gtk::Widget>(), p.picture.upcast_ref(), p.progress.upcast_ref()] {
            x.set_margin_bottom(below);
        }
        for x in [&p.side.root, &p.info] {
            x.set_margin_bottom(below + 4);
        }
        p.title.set_lines(if low { 1 } else { 3 });
        p.more_word.set_visible(!low);
        let s = &p.side;
        let room = h - below - 12;
        // With the words under the icons (not in very large text: they would be as wide as the title), without the two in
        // the menu, without words; in a row; both.
        for (row, less, words) in [(false, false, true), (false, true, true), (false, false, false), (false, true, false), (true, false, false), (true, true, false)] {
            s.root.set_orientation(if row { gtk::Orientation::Horizontal } else { gtk::Orientation::Vertical });
            s.words.iter().for_each(|x| x.set_visible(words));
            s.rest.iter().for_each(|x| x.set_visible(!less && (words || !s.words.contains(x))));
            s.left_out.set(less);
            let (high, across) = (s.root.measure(gtk::Orientation::Vertical, -1).1, s.root.measure(gtk::Orientation::Horizontal, -1).1);
            p.info.set_margin_end(across + 24);
            if if row { across <= w / 2 } else { high <= room && (!words || across <= w / 5) } {
                break;
            }
        }
    }

    fn set_auto(&self, on: bool) {
        crate::data::prefs::update(|p| p.auto_scroll_shorts = on);
        self.show_auto();
        self.win.toast(if on { t("Auto-scroll on") } else { t("Auto-scroll off") });
    }

    fn show_auto(&self) {
        let on = auto_on();
        for p in self.pages.borrow().iter() {
            if p.side.auto.is_active() != on {
                p.side.auto.set_active(on);
            }
        }
    }

    /// The Short on screen has ended: whether the next one comes. Not while something of yours is going on (a sheet, a
    /// finger on the page, another app in front, the lock): then it repeats, and at its next end it is asked again.
    fn ended(self: &Rc<Self>) -> bool {
        if self.moving.get() {
            return true;
        }
        let Some(i) = self.current.get().filter(|_| auto_on() && self.visible.get() && self.carousel.is_mapped()) else { return false };
        let ours = crate::player::active().is_some_and(|p| p.mode.get() == crate::player::Mode::Short && p.video.borrow().as_ref().map(|v| &v.id) == self.videos.borrow().get(i).map(|v| &v.id));
        let win = self.win.widget();
        let seen = win.is_active() && !win.is_suspended() && !crate::ui::cover::shown(win) && win.visible_dialog().is_none();
        if !ours || !seen || self.held.get() || self.pull.busy() || (self.carousel.position() - i as f64).abs() > 0.001 {
            return false;
        }
        if i + 1 >= self.carousel.n_pages() as usize {
            self.more_please(true);
            return false;
        }
        // Its addresses are here, or YouTube said why not (it shows that then). Without a connection this one repeats.
        let next = self.videos.borrow().get(i + 1).map(|v| v.id.clone()).unwrap_or_default();
        let ahead = self.ahead.borrow().as_ref().filter(|(id, _)| *id == next).map(|(_, a)| *a);
        if ahead == Some(Ahead::Failed) {
            self.ahead.replace(None);
        }
        if ahead != Some(Ahead::Known) {
            return false;
        }
        self.moving.set(true);
        // (A swipe of yours in this moment would go one further.)
        self.carousel.set_interactive(false);
        self.carousel.scroll_to(&self.carousel.nth_page(i as u32 + 1), true);
        let me = Rc::downgrade(self);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
            let Some(me) = me.upgrade() else { return };
            me.moved();
            // It didn't come (something took the page away meanwhile): this one again.
            if me.current.get() == Some(i) {
                if let Some(p) = crate::player::active().filter(|p| p.mode.get() == crate::player::Mode::Short && p.state().ended) {
                    p.short_again();
                }
            }
        });
        true
    }

    fn ask_ahead(self: &Rc<Self>, i: usize) {
        let Some(id) = self.videos.borrow().get(i).map(|v| v.id.clone()) else { return };
        if self.ahead.borrow().as_ref().is_some_and(|(a, _)| *a == id) {
            return;
        }
        self.ahead.replace(Some((id.clone(), Ahead::Asked)));
        let me = Rc::downgrade(self);
        crate::rt::spawn_local(async move {
            let i = id.clone();
            let r = crate::rt::run(async move { crate::yt::player::streams(&i).await }).await;
            let Some(me) = me.upgrade().filter(|me| me.ahead.borrow().as_ref().is_some_and(|(a, _)| *a == id)) else { return };
            // (No answer at all; YouTube's "no" has a status or is an error of its own.)
            let offline = r.as_ref().err().is_some_and(|e| e.chain().any(|e| e.downcast_ref::<reqwest::Error>().is_some_and(|e| e.status().is_none() && !e.is_decode())));
            me.ahead.replace(Some((id.clone(), if offline { Ahead::Failed } else { Ahead::Known })));
            if let (Ok(s), Some(p)) = (r, crate::player::active()) {
                p.ahead.replace(Some((id, s)));
            }
        });
    }

    fn moved(&self) {
        if self.moving.replace(false) {
            self.carousel.set_interactive(true);
        }
    }

    /// The next Shorts at the list's end (or the first ones, when there are none).
    fn load_more(self: &Rc<Self>) {
        self.more_please(false);
    }

    /// `quiet`: nobody asked for them (a Short that ended): no message when there are none.
    fn more_please(self: &Rc<Self>, quiet: bool) {
        if self.videos.borrow().is_empty() {
            return self.renew(false);
        }
        if self.loading.replace(true) {
            return;
        }
        let (token, visitor) = (self.next.borrow().clone(), self.visitor.borrow().clone());
        let have = self.videos.borrow().iter().map(|v| v.id.clone()).collect();
        let seen = seen::list();
        let (me, turn) = (self.clone(), self.turn.get());
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(async move {
                match token {
                    Some(t) => crate::yt::shorts::more(t, visitor, have, seen).await,
                    None => crate::yt::shorts::fresh(have, seen).await,
                }
            })
            .await;
            if me.turn.get() != turn {
                return;
            }
            me.loading.set(false);
            match r {
                Ok(seq) => {
                    me.next.replace(seq.next);
                    me.visitor.replace(seq.visitor);
                    me.add(shorts(seq.ids));
                }
                Err(_) if quiet => {}
                Err(e) => me.win.toast(&crate::ui::util::humanize(&e)),
            }
        });
    }

    /// A new list instead of this one. `keep`: this one stays on screen (and plays) until the new one
    /// is there (pulled down, the tab tapped); else a loading page shows, and this one comes back only
    /// if there is no new one.
    fn renew(self: &Rc<Self>, keep: bool) {
        if !self.pull.begin(keep) {
            return;
        }
        if !keep {
            self.status.set_visible_child_name("loading");
        }
        // Also what is on its way for the end of the old list.
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        self.loading.set(true);
        let mut seen = seen::list();
        // The ones you saw in this list, also when no history is kept.
        for v in self.videos.borrow().iter().take(self.reached.get()) {
            if !seen.contains(&v.id) {
                seen.push(v.id.clone());
            }
        }
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(crate::yt::shorts::fresh(Default::default(), seen)).await;
            if me.turn.get() != turn {
                return;
            }
            me.pull.end();
            me.loading.set(false);
            match r {
                Ok(seq) => {
                    me.empty_list();
                    me.next.replace(seq.next);
                    me.visitor.replace(seq.visitor);
                    me.add(shorts(seq.ids));
                }
                Err(e) => {
                    let none = me.videos.borrow().is_empty();
                    me.status.set_visible_child_name(if none { "status" } else { "shorts" });
                    if !keep && !none && me.visible.get() {
                        me.go_on();
                    }
                    me.win.toast(&crate::ui::util::humanize(&e));
                }
            }
        });
    }

    /// Takes every page away. (Removing pages moves the carousel, page-changed: not "visible"
    /// meanwhile, so that doesn't start an old Short.)
    fn empty_list(&self) {
        let on = self.visible.replace(false);
        self.moved();
        self.held.set(false);
        while self.carousel.n_pages() > 0 {
            let c = self.carousel.nth_page(0);
            self.carousel.remove(&c);
            crate::ui::release::removed(&c);
        }
        self.pages.borrow_mut().clear();
        self.videos.borrow_mut().clear();
        self.current.set(None);
        self.reached.set(0);
        self.visible.set(on);
    }

    /// The Short on screen plays (again).
    fn go_on(self: &Rc<Self>) {
        let i = self.carousel.position().round() as usize;
        let playing = crate::player::active().filter(|p| p.mode.get() == crate::player::Mode::Short && p.video.borrow().as_ref().map(|v| v.id.clone()) == self.videos.borrow().get(i).map(|v| v.id.clone()));
        match playing {
            Some(p) => p.set_playing(true),
            None => self.play_at(i),
        }
    }

    /// Shorts are in front of you: a new list when you were away for long or there is none, else on
    /// where you were (`play`).
    fn back(self: &Rc<Self>, play: bool) {
        let old = too_old(self.left.take(), crate::data::library::now(), away_secs());
        if self.videos.borrow().is_empty() || old {
            if old {
                pause();
            }
            self.renew(false);
        } else if play {
            self.go_on();
        }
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
        if self.moving.get() {
            // (Your swipe may have been for the one that just went: a moment more.)
            let me = Rc::downgrade(self);
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(400), move || {
                if let Some(me) = me.upgrade() {
                    me.moved();
                }
            });
        }
        self.current.set(Some(i));
        self.reached.set(self.reached.get().max(i + 1));
        seen::add(&v.id);
        if let Some(player) = crate::player::play_short(&self.win, &v) {
            let known = self.listening.borrow().ptr_eq(&Rc::downgrade(&player));
            let me = Rc::downgrade(self);
            player.short_ended.replace(Some(Rc::new(move || me.upgrade().is_some_and(|me| me.ended()))));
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
                    page.head.set_visible(true);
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
        if p.video.borrow().as_ref().map(|v| v.id.as_str()) == self.videos.borrow().get(i).map(|v| v.id.as_str()) {
            let (votes, words) = (p.votes.borrow().clone(), p.watch.borrow().as_ref().map(|w| w.likes_text.clone()).unwrap_or_default());
            page.rating.counts(rating::Counts { likes: votes.as_ref().map(|v| v.likes).or_else(|| rating::exact(&words)), dislikes: votes.as_ref().map(|v| v.dislikes), no_likes: words, no_dislikes: String::new() });
        }
        let st = p.state();
        let error = p.error.borrow().clone().unwrap_or_default();
        page.error.set_visible(!error.is_empty());
        if page.error_text.label() != error {
            page.error_text.set_label(&error);
        }
        if page.side.auto.is_active() != auto_on() {
            page.side.auto.set_active(auto_on());
        }
        page.paused.set_visible(!st.play_when_ready && !p.loading.get() && error.is_empty());
        if st.duration_ms > 0 && st.duration_ms - st.position_ms < AHEAD_MS && st.play_when_ready && auto_on() {
            self.ask_ahead(i + 1);
        }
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
            s.renew(false);
        }
        let _ = &w;
    });
    status.add_named(&retry, Some("status"));
    status.add_named(&carousel, Some("shorts"));
    status.set_visible_child_name("loading");
    let pull = Refresh::new(&status);
    // Behind the lock no Short plays.
    crate::ui::covered::watch(&carousel, || tab_visible(false), || tab_visible(true));
    let me = Rc::new(Shorts { win: win.clone(), carousel: carousel.clone(), videos: RefCell::new(vec![]), pages: RefCell::new(vec![]), next: RefCell::new(None), loading: Cell::new(false), current: Cell::new(None), listening: RefCell::new(std::rc::Weak::new()), visible: Cell::new(false), ticking: Cell::new(false), status: status.clone(), visitor: Default::default(), left: Cell::new(None), turn: Cell::new(0), reached: Cell::new(0), pull: pull.clone(), moving: Cell::new(false), held: Cell::new(false), ahead: RefCell::new(None), size: Cell::new((0, 0)) });
    watch_touch(&me);
    watch_size(&me);
    pull_on_first(&me);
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
    pull.root.clone().upcast()
}

/// Whether a finger is on the page (also once a swipe has taken it over from the buttons).
fn watch_touch(me: &Rc<Shorts>) {
    let g = gtk::EventControllerLegacy::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    let mw = Rc::downgrade(me);
    g.connect_event(move |_, e| {
        use gtk::gdk::EventType::*;
        if let Some(me) = mw.upgrade() {
            match e.event_type() {
                TouchBegin | ButtonPress => me.held.set(true),
                TouchEnd | TouchCancel | ButtonRelease => me.held.set(false),
                _ => {}
            }
        }
        gtk::glib::Propagation::Proceed
    });
    me.carousel.add_controller(g);
}

/// The pages follow the size of the window: turned, or a keyboard over a part of it.
fn watch_size(me: &Rc<Shorts>) {
    let mw = Rc::downgrade(me);
    let start = move |win: &adw::ApplicationWindow| {
        let Some(s) = win.surface() else { return };
        let mw = mw.clone();
        s.connect_layout(move |_, w, h| {
            let Some(me) = mw.upgrade().filter(|me| me.size.get() != (w, h)) else { return };
            me.size.set((w, h));
            let mw = mw.clone();
            gtk::glib::idle_add_local_once(move || {
                if let Some(me) = mw.upgrade() {
                    me.pages.borrow().iter().for_each(|p| me.lay_out(p));
                }
            });
        });
    };
    let win = me.win.widget();
    if win.surface().is_some() {
        me.size.set((win.width(), win.height()));
        start(win);
    } else {
        win.connect_realize(start);
    }
}

/// Pulling the first Short down asks for new ones (the carousel itself does nothing with that swipe).
fn pull_on_first(me: &Rc<Shorts>) {
    let g = gtk::GestureDrag::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    let ours = Rc::new(Cell::new(false));
    let (o, mw) = (ours.clone(), Rc::downgrade(me));
    g.connect_drag_begin(move |g, _, _| {
        o.set(false);
        let first = mw.upgrade().is_some_and(|me| me.carousel.n_pages() > 0 && me.carousel.position() < 0.01 && !me.pull.busy());
        if !first {
            g.set_state(gtk::EventSequenceState::Denied);
        }
    });
    let (o, mw) = (ours.clone(), Rc::downgrade(me));
    g.connect_drag_update(move |g, dx, dy| {
        let Some(me) = mw.upgrade() else { return };
        if !o.get() {
            if dx.abs() < 10.0 && dy.abs() < 10.0 {
                return;
            }
            if dy < dx.abs() * 1.2 {
                g.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            o.set(true);
            g.set_state(gtk::EventSequenceState::Claimed);
        }
        me.pull.follow(dy);
    });
    let mw = Rc::downgrade(me);
    g.connect_drag_end(move |_, _, dy| {
        let Some(me) = mw.upgrade().filter(|_| ours.replace(false)) else { return };
        me.pull.let_go();
        if dy >= crate::ui::pull::DISTANCE {
            me.renew(true);
        }
    });
    me.pull.root.add_controller(g);
}

fn shorts(ids: Vec<String>) -> Vec<Video> {
    ids.into_iter().map(|id| Video { id, short: true, ..Default::default() }).collect()
}

/// The Short that plays pauses.
fn pause() {
    if let Some(p) = crate::player::active() {
        if p.mode.get() == crate::player::Mode::Short {
            p.set_playing(false);
        }
    }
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
        me.back(true);
    } else {
        me.left.set(Some(crate::data::library::now()));
        pause();
    }
}

/// The window came to the front, or something else did.
pub fn window_active(on: bool) {
    let Some(me) = SHORTS.with(|s| s.borrow().clone()).filter(|me| me.visible.get()) else { return };
    if on {
        me.back(false);
    } else if me.left.get().is_none() {
        me.left.set(Some(crate::data::library::now()));
    }
}

/// The window was closed: TubeCtrl may go on without it, but the next time starts with new Shorts.
pub fn closed() {
    let Some(me) = SHORTS.with(|s| s.borrow().clone()) else { return };
    me.turn.set(me.turn.get() + 1);
    me.loading.set(false);
    me.pull.end();
    me.empty_list();
    me.next.replace(None);
    me.status.set_visible_child_name("loading");
}

/// The Shorts tab was tapped while it was open: the first Short, or new ones when it is there.
pub fn tapped_again() {
    let Some(me) = SHORTS.with(|s| s.borrow().clone()).filter(|me| me.carousel.n_pages() > 0) else { return };
    let at = me.carousel.position();
    if at < 0.5 {
        me.renew(true);
    } else {
        me.carousel.scroll_to(&me.carousel.nth_page(0), at < 3.5);
    }
}

/// Plays the Short `id` in the Shorts tab (first, then what was listed with it, then the feed).
pub fn open_one(win: &Window, id: &str) {
    // (In front already, as far as the tab is told: it needn't go on with, or ask for, a list that goes.)
    if let Some(me) = SHORTS.with(|s| s.borrow().clone()) {
        me.visible.set(true);
    }
    win.select_tab("shorts");
    let Some(me) = SHORTS.with(|s| s.borrow().clone()) else { return };
    let mut list: Vec<Video> = REMEMBERED.with(|r| r.borrow().clone());
    let start = list.iter().position(|v| v.id == id);
    let list: Vec<Video> = match start {
        Some(i) => list.split_off(i),
        None => vec![Video { id: id.to_string(), short: true, ..Default::default() }],
    };
    // Put them in front of what's there: start over with them (a new list still on its way is dropped).
    me.turn.set(me.turn.get() + 1);
    me.loading.set(false);
    me.pull.end();
    me.left.set(None);
    me.empty_list();
    me.visible.set(true);
    follow(&me);
    me.add(list);
    if me.current.get().is_none() {
        me.play_at(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_an_hour_away() {
        assert!(!too_old(None, 1000, AWAY_SECS));
        assert!(!too_old(Some(1000), 1000 + AWAY_SECS - 1, AWAY_SECS));
        assert!(too_old(Some(1000), 1000 + AWAY_SECS, AWAY_SECS));
        assert!(too_old(Some(1000), 10, AWAY_SECS));
    }
}
