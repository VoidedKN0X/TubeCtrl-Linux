// SPDX-License-Identifier: GPL-3.0-only
//! Videos, channels and playlists as cards and rows, and the endless list that loads the next
//! page when you scroll to its end. DeArrow titles and thumbnails replace YouTube's when on.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::{library, prefs};
use crate::i18n::t;
use crate::ui::{fmt, images, widgets};
use crate::ui::window::Window;
use crate::yt::models::{Channel, Item, Page, Playlist, Video};

thread_local! {
    /// Cards waiting for DeArrow: video ID, title label, picture.
    static BRANDED: RefCell<Vec<(String, glib::WeakRef<gtk::Label>, glib::WeakRef<gtk::Picture>)>> = const { RefCell::new(Vec::new()) };
}

/// The title to show: DeArrow's when on and known.
fn title_of(v: &Video) -> String {
    if prefs::load().dearrow_titles {
        if let Some(t) = crate::ext::dearrow::cached(&v.id).and_then(|b| b.title) {
            return t;
        }
    }
    v.title.clone()
}

/// The pictures to try for `v` (DeArrow's when on and known), best first, for `px` device pixels.
fn thumb_chain(v: &Video, px: i32, vertical: bool) -> Vec<String> {
    if prefs::load().dearrow_thumbnails && !v.live {
        if let Some(tt) = crate::ext::dearrow::cached(&v.id).and_then(|b| b.thumb_time) {
            return vec![crate::ext::dearrow::thumb_url(&v.id, tt)];
        }
    }
    v.thumb_chain(px, vertical)
}

/// Asks DeArrow about these videos (when on) and updates their cards when it answers.
pub fn dearrow(videos: &[Video]) {
    let p = prefs::load();
    if !p.dearrow_titles && !p.dearrow_thumbnails {
        return;
    }
    let ids: Vec<String> = videos.iter().map(|v| v.id.clone()).collect();
    if ids.is_empty() {
        return;
    }
    crate::rt::spawn_local(async move {
        crate::rt::run(crate::ext::dearrow::fetch(ids)).await;
        let p = prefs::load();
        BRANDED.with(|b| {
            let mut b = b.borrow_mut();
            b.retain(|(id, l, pic)| {
                let (Some(l), Some(pic)) = (l.upgrade(), pic.upgrade()) else { return false };
                let Some(br) = crate::ext::dearrow::cached(id) else { return true };
                if p.dearrow_titles {
                    if let Some(t) = &br.title {
                        l.set_label(t);
                    }
                }
                if p.dearrow_thumbnails {
                    if let Some(tt) = br.thumb_time {
                        images::load(&pic, &crate::ext::dearrow::thumb_url(id, tt));
                    }
                }
                false
            });
        });
    });
}

/// How a thumbnail is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Thumb {
    /// 16:9 across the whole list (feed cards: edge to edge, square corners).
    Card,
    /// 16:9, this many px wide (rows, rails: rounded corners).
    Row(i32),
    /// 9:16 (Shorts), this many px wide, or 0: as wide as the grid gives.
    Short(i32),
}

/// Device pixels per logical pixel (3 on the FP6).
fn scale(win: &Window) -> i32 {
    win.widget().scale_factor().max(2)
}

/// A thumbnail with its run time (or LIVE) and the watched part as a red line, always in its
/// aspect ratio (aspect.rs), sharp: the picture asked for is at least as many device pixels as shown.
pub fn thumbnail(win: &Window, v: &Video, kind: Thumb) -> (gtk::Widget, gtk::Picture) {
    let o = gtk::Overlay::builder().css_classes(["art", "thumb"]).overflow(gtk::Overflow::Hidden).build();
    let ph = gtk::Box::builder().css_classes(["art-placeholder"]).hexpand(true).vexpand(true).build();
    o.set_child(Some(&ph));
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).build();
    let sc = scale(win);
    let (ratio, width, px, vertical) = match kind {
        Thumb::Card => {
            let w = win.widget().width();
            (16.0 / 9.0, 0, (if w > 0 { w.min(720) } else { 400 }) * sc, false)
        }
        Thumb::Row(w) => (16.0 / 9.0, w, w * sc, false),
        Thumb::Short(w) => (9.0 / 16.0, w, (if w > 0 { w } else { 180 }) * sc * 16 / 9, true),
    };
    images::load_chain(&pic, thumb_chain(v, px, vertical));
    o.add_overlay(&pic);
    if !vertical {
        if let Some(b) = fmt::badge(v) {
            let l = gtk::Label::builder().label(&b).css_classes(["thumb-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).build();
            if v.live {
                l.add_css_class("live");
            }
            o.add_overlay(&l);
        }
    }
    if let Some(pr) = library::progress(&v.id) {
        let bar = gtk::ProgressBar::builder().fraction(pr).css_classes(["art-progress"]).valign(gtk::Align::End).build();
        o.add_overlay(&bar);
    }
    let a = crate::ui::aspect::Aspect::new(&o, ratio, width);
    a.set_valign(gtk::Align::Start);
    (a.upcast(), pic)
}

fn more_button(win: &Window, v: &Video, ctx: &menus_ctx::Ctx) -> gtk::Button {
    let b = gtk::Button::builder().icon_name("view-more-symbolic").tooltip_text(t("More")).css_classes(["flat", "circular", "card-more"]).valign(gtk::Align::Start).build();
    let (w, v, ctx) = (win.clone(), v.clone(), ctx.clone());
    b.connect_clicked(move |_| crate::ui::menus::video(&w, &v, &ctx));
    b
}

pub mod menus_ctx {
    /// Where a video card sits (some menus offer more there).
    #[derive(Clone, Debug, Default, PartialEq)]
    pub enum Ctx {
        #[default]
        Plain,
        History,
        WatchLater,
        /// One of your playlists (its ID).
        Local(String),
        Queue(usize),
    }
}
pub use menus_ctx::Ctx;

/// A video as a big card (Home, Subscriptions), like YouTube's phone feed: the 16:9 picture edge
/// to edge, then the channel's picture, the title (two lines) and "channel · views · age".
pub fn video_card(win: &Window, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.add_css_class("video-card");
    let (thumb, pic) = thumbnail(win, v, Thumb::Card);
    root.append(&thumb);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("card-meta");
    let av = images::avatar(v.channel_avatar.as_deref(), &v.channel, 36);
    av.set_valign(gtk::Align::Start);
    av.set_visible(v.channel_avatar.is_some());
    row.append(&av);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["card-title"]).build();
    text.append(&title);
    text.append(&gtk::Label::builder().label(fmt::video_meta(v, true)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["card-subtitle"]).build());
    row.append(&text);
    row.append(&more_button(win, v, ctx));
    root.append(&row);
    register(v, &title, &pic);
    clickable(win, &root, v, ctx)
}

/// A video as a row (search results, related, queue, playlists): YouTube's small 16:9 picture on
/// the left with rounded corners, the text on the right.
pub fn video_row(win: &Window, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("video-row");
    let (thumb, pic) = thumbnail(win, v, Thumb::Row(160));
    row.append(&thumb);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["row-title"]).build();
    text.append(&title);
    let meta = fmt::video_meta(v, true);
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["card-subtitle"]).build());
    }
    row.append(&text);
    row.append(&more_button(win, v, ctx));
    register(v, &title, &pic);
    clickable(win, &row, v, ctx)
}

/// A Short as a tile (shelf, grid): 9:16 picture with rounded corners, the title and the views.
pub fn short_card(win: &Window, v: &Video, width: i32) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 6);
    root.add_css_class("shorts-card");
    let (thumb, pic) = thumbnail(win, v, Thumb::Short(width));
    root.append(&thumb);
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).max_width_chars(1).css_classes(["row-title"]).build();
    root.append(&title);
    if let Some(n) = v.views {
        root.append(&gtk::Label::builder().label(fmt::views(n)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["card-subtitle"]).build());
    }
    if width > 0 {
        root.set_size_request(width, -1);
    }
    register(v, &title, &pic);
    let w = clickable(win, &root, v, &Ctx::Plain);
    w.set_valign(gtk::Align::Start);
    w
}

/// YouTube's Shorts shelf in a feed: a heading and a sideways row of 9:16 tiles.
pub fn shorts_shelf(win: &Window, shorts: &[Video]) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    col.add_css_class("shorts-shelf");
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    head.set_margin_start(12);
    head.set_margin_end(12);
    head.append(&gtk::Image::from_icon_name("tube-shorts-symbolic"));
    head.append(&gtk::Label::builder().label(t("Shorts")).xalign(0.0).css_classes(["section-title"]).build());
    col.append(&head);
    let rail = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    rail.set_margin_start(12);
    rail.set_margin_end(12);
    for v in shorts {
        rail.append(&short_card(win, v, 150));
    }
    col.append(&widgets::hrail(&rail));
    col.upcast()
}

/// Shorts as a grid (a channel's Shorts tab, the Shorts filter): two or three 9:16 tiles a line.
pub fn shorts_grid(win: &Window, shorts: &[Video]) -> gtk::FlowBox {
    let g = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(2).max_children_per_line(3).column_spacing(8).row_spacing(14).build();
    g.add_css_class("shorts-grid");
    for v in shorts {
        g.append(&short_card(win, v, 0));
    }
    g
}

fn register(v: &Video, title: &gtk::Label, pic: &gtk::Picture) {
    let p = prefs::load();
    if (p.dearrow_titles || p.dearrow_thumbnails) && crate::ext::dearrow::cached(&v.id).is_none() {
        BRANDED.with(|b| b.borrow_mut().push((v.id.clone(), title.downgrade(), pic.downgrade())));
    }
}

fn clickable(win: &Window, content: &gtk::Box, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let b = gtk::Button::builder().child(content).css_classes(["card-button"]).build();
    let (w, v2, c2) = (win.clone(), v.clone(), ctx.clone());
    b.connect_clicked(move |_| open_video(&w, &v2, &c2));
    // Long press: the same menu as ⋮.
    let lp = gtk::GestureLongPress::new();
    let (w, v2, c2) = (win.clone(), v.clone(), ctx.clone());
    lp.connect_pressed(move |g, _, _| {
        g.set_state(gtk::EventSequenceState::Claimed);
        crate::ui::menus::video(&w, &v2, &c2);
    });
    b.add_controller(lp);
    b.upcast()
}

/// Opens a video: a Short in the Shorts player, anything else on the watch page (in the queue
/// when it's one of the queue's).
pub fn open_video(win: &Window, v: &Video, ctx: &Ctx) {
    match ctx {
        Ctx::Queue(i) => {
            if let Some(p) = crate::player::active() {
                p.jump_to(*i);
                crate::player::screen::open(win, &p);
            }
        }
        _ if v.short => crate::ui::shorts::open_one(win, &v.id),
        _ => crate::player::play(win, v, None),
    }
}

/// A channel as a row: its round picture, name, handle and subscribers.
pub fn channel_row(win: &Window, c: &Channel) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    row.add_css_class("video-row");
    let av = images::avatar(c.avatar.as_deref(), &c.name, 56);
    row.append(&av);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.append(&gtk::Label::builder().label(&c.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build());
    let meta: Vec<&str> = [c.handle.as_str(), c.subscribers.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    }
    row.append(&text);
    row.append(&subscribe_button(&c.id, &c.name, c.avatar.clone(), true));
    let b = gtk::Button::builder().child(&row).css_classes(["card-button"]).build();
    let (w, id) = (win.clone(), c.id.clone());
    b.connect_clicked(move |_| crate::ui::channel::open(&w, &id));
    b.upcast()
}

/// "Subscribe" / "Subscribed" (kept on this phone).
pub fn subscribe_button(id: &str, name: &str, avatar: Option<String>, small: bool) -> gtk::Button {
    let b = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["subscribe"]).build();
    if small {
        b.add_css_class("small");
    }
    let set = {
        let (b, id) = (b.clone(), id.to_string());
        move || {
            let on = if crate::data::account::signed_in() { crate::yt::me::is_subscribed(&id).unwrap_or(false) } else { library::is_subscribed(&id) };
            b.set_label(if on { t("Subscribed") } else { t("Subscribe") });
            if on { b.add_css_class("on") } else { b.remove_css_class("on") }
        }
    };
    set();
    library::watch(&b, set);
    let (id, name) = (id.to_string(), name.to_string());
    b.connect_clicked(move |b| {
        // Signed in: on your YouTube account.
        if crate::data::account::signed_in() {
            let on = !crate::yt::me::is_subscribed(&id).unwrap_or(false);
            let (b2, i2) = (b.clone(), id.clone());
            crate::rt::spawn_local(async move {
                let r = crate::rt::run(async move { crate::yt::me::subscribe(&i2, on).await }).await;
                match r {
                    Ok(()) => {
                        b2.set_label(if on { t("Subscribed") } else { t("Subscribe") });
                        if on { b2.add_css_class("on") } else { b2.remove_css_class("on") }
                        widgets::haptic("button-pressed");
                    }
                    Err(e) => {
                        if let Some(w) = crate::ui::window::Window::current() {
                            w.toast(&crate::ui::util::humanize(&e));
                        }
                    }
                }
            });
            return;
        }
        if library::is_subscribed(&id) {
            library::unsubscribe(&id);
        } else {
            library::subscribe(&id, &name, avatar.clone());
            widgets::haptic("button-pressed");
            let _ = b;
        }
    });
    b
}

/// A playlist as a row: its picture with the count, title and owner.
pub fn playlist_row(win: &Window, p: &Playlist) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("video-row");
    let o = images::art(p.thumbnail.as_deref(), 160, 90, None, "thumb");
    if let Some(n) = p.count {
        o.add_overlay(&gtk::Label::builder().label(crate::i18n::p("{n} video", "{n} videos", n as i64, &[])).css_classes(["thumb-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).build());
    }
    // Exactly as wide as the videos' pictures: a 4:3 cover made the row's picture wider.
    let pic = crate::ui::aspect::Aspect::new(&o, 16.0 / 9.0, 160);
    pic.set_valign(gtk::Align::Start);
    row.append(&pic);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&gtk::Label::builder().label(&p.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["row-title"]).build());
    let mut meta = vec![t("Playlist").to_string()];
    if !p.channel.is_empty() {
        meta.push(p.channel.clone());
    }
    text.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    row.append(&text);
    let b = gtk::Button::builder().child(&row).css_classes(["card-button"]).build();
    let (w, id) = (win.clone(), p.id.clone());
    b.connect_clicked(move |_| crate::ui::playlist::open(&w, &id));
    b.upcast()
}

/// Any item as a row (or a big card for videos when `big`).
pub fn item(win: &Window, i: &Item, big: bool, ctx: &Ctx) -> gtk::Widget {
    match i {
        Item::Video(v) if big => video_card(win, v, ctx),
        Item::Video(v) => video_row(win, v, ctx),
        Item::Channel(c) => channel_row(win, c),
        Item::Playlist(p) => playlist_row(win, p),
    }
}

/// Shorts are left out where the setting says so.
pub fn keep(i: &Item) -> bool {
    match i {
        Item::Video(v) => !v.short || prefs::load().show_shorts_in_feeds,
        _ => true,
    }
}

type MoreFn = Rc<dyn Fn(String) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<Page>> + Send>>>;

/// A list that shows `first` and fetches the next page with `more` when you scroll near its end.
pub struct Endless {
    /// Weak: the scrolled window owns this list (no cycle).
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    /// Held until the caller takes it with [Endless::widget] (then the window holds it).
    hold: RefCell<Option<gtk::ScrolledWindow>>,
    pub list: gtk::Box,
    next: RefCell<Option<String>>,
    busy: Cell<bool>,
    more: MoreFn,
    big: bool,
    win: Window,
    spinner: gtk::Widget,
}

impl Endless {
    pub fn new<F, Fut>(win: &Window, header: Option<&gtk::Widget>, first: Page, big: bool, more: F) -> Rc<Self>
    where
        F: Fn(String) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<Page>> + Send + 'static,
    {
        let list = gtk::Box::new(gtk::Orientation::Vertical, if big { 22 } else { 14 });
        list.add_css_class("item-list");
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        if let Some(h) = header {
            col.append(h);
        }
        col.append(&list);
        let spinner = widgets::loading();
        spinner.set_visible(false);
        col.append(&spinner);
        col.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
        let scroller = widgets::scroll(&col);
        let me = Rc::new(Self { scroller: scroller.downgrade(), hold: RefCell::new(Some(scroller.clone())), list, next: RefCell::new(None), busy: Cell::new(false), more: Rc::new(move |t| Box::pin(more(t))), big, win: win.clone(), spinner });
        me.append(first);
        let weak = Rc::downgrade(&me);
        scroller.vadjustment().connect_value_changed(move |a| {
            if a.value() + a.page_size() > a.upper() - 1200.0 {
                if let Some(m) = weak.upgrade() {
                    m.load_more();
                }
            }
        });
        unsafe { scroller.set_data("tubectrl-endless", me.clone()) };
        me
    }

    /// The scrolled list to put on screen.
    pub fn widget(&self) -> gtk::ScrolledWindow {
        if let Some(s) = self.hold.borrow_mut().take() {
            return s;
        }
        self.scroller.upgrade().expect("list on screen")
    }

    pub fn append(&self, page: Page) {
        let videos: Vec<Video> = page.items.iter().filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).collect();
        let items: Vec<&Item> = page.items.iter().filter(|i| keep(i)).collect();
        let shorts: Vec<Video> = items.iter().filter_map(|i| if let Item::Video(v) = i { v.short.then(|| v.clone()) } else { None }).collect();
        if !shorts.is_empty() && shorts.len() == items.len() {
            // All Shorts (a channel's Shorts tab): a grid of 9:16 tiles.
            let g = shorts_grid(&self.win, &shorts);
            if self.big {
                g.set_margin_start(12);
                g.set_margin_end(12);
            }
            self.list.append(&g);
        } else {
            let mut shelf_done = false;
            for i in items {
                match i {
                    // Shorts among other videos: one shelf where the first of them was.
                    Item::Video(v) if v.short && self.big => {
                        if !shelf_done {
                            shelf_done = true;
                            self.list.append(&shorts_shelf(&self.win, &shorts));
                        }
                    }
                    _ => self.list.append(&item(&self.win, i, self.big, &Ctx::Plain)),
                }
            }
        }
        dearrow(&videos);
        self.next.replace(page.continuation);
    }

    fn load_more(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(token) = self.next.borrow_mut().take() else { return };
        self.busy.set(true);
        self.spinner.set_visible(true);
        let fut = (self.more)(token);
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let r = crate::rt::run(fut).await;
            me.busy.set(false);
            me.spinner.set_visible(false);
            match r {
                Ok(p) => me.append(p),
                Err(e) => me.win.toast(&crate::ui::util::humanize(&e)),
            }
        });
    }
}

/// A plain list of videos (no more pages). Big: feed cards, with the Shorts among them in one
/// shelf (or a grid when they're all Shorts).
pub fn video_list(win: &Window, videos: &[Video], big: bool, ctx: impl Fn(usize) -> Ctx) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, if big { 22 } else { 14 });
    list.add_css_class("item-list");
    let shorts: Vec<Video> = videos.iter().filter(|v| v.short).cloned().collect();
    if big && !shorts.is_empty() && shorts.len() == videos.len() {
        let g = shorts_grid(win, &shorts);
        g.set_margin_start(12);
        g.set_margin_end(12);
        list.append(&g);
        dearrow(videos);
        return list;
    }
    // Shorts go in one shelf (feeds, related videos), but not in a queue (its order matters).
    // (Asked only when there is a first video: a caller's `ctx` may index its own list.)
    let shelf = big || (!videos.is_empty() && ctx(0) == Ctx::Plain);
    let mut shelf_done = false;
    for (i, v) in videos.iter().enumerate() {
        if shelf && v.short && shorts.len() < videos.len() {
            if !shelf_done {
                shelf_done = true;
                list.append(&shorts_shelf(win, &shorts));
            }
            continue;
        }
        let c = ctx(i);
        list.append(&if big { video_card(win, v, &c) } else { video_row(win, v, &c) });
    }
    dearrow(videos);
    list
}
