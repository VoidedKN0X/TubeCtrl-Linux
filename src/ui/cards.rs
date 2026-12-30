// SPDX-License-Identifier: GPL-3.0-only
//! Videos, channels and playlists as cards and rows, and the endless list that loads the next
//! page when you scroll to its end. DeArrow titles and thumbnails replace YouTube's when on.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::data::{library, prefs};
use crate::i18n::{f, t};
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
    {
        let (pic, urls) = (pic.downgrade(), thumb_chain(v, px, vertical));
        crate::ui::near::load(move || {
            if let Some(pic) = pic.upgrade() {
                images::load_chain(&pic, urls);
            }
        });
    }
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
    if v.channel_id.is_empty() || v.channel_avatar.is_none() {
        row.append(&av);
    } else {
        row.append(&channel_picture(win, v, ctx, &av));
    }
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

/// The channel's picture in a card opens the channel, as on YouTube (on the channel's own page, the video like the rest of
/// the card). What takes the tap is larger than the picture, without moving anything.
fn channel_picture(win: &Window, v: &Video, ctx: &Ctx, av: &adw::Avatar) -> gtk::Button {
    let name = if v.channel.is_empty() { t("the channel") } else { v.channel.as_str() };
    let name = f("Go to {a0}", &[("a0", &name)]);
    let b = gtk::Button::builder().child(av).tooltip_text(&name).valign(gtk::Align::Start).focus_on_click(false).css_classes(["card-button", "card-channel"]).build();
    b.update_property(&[gtk::accessible::Property::Label(&name)]);
    let (w, v, ctx) = (win.clone(), v.clone(), ctx.clone());
    b.connect_clicked(move |b| {
        let here = b.ancestor(adw::NavigationPage::static_type()).is_some_and(|p| p.widget_name() == crate::ui::channel::page_name(&v.channel_id));
        if here {
            open_video(&w, &v, &ctx);
        } else {
            crate::ui::channel::open(&w, &v.channel_id);
        }
    });
    b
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
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(if large_text() { 4 } else { 2 }).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["row-title"]).build();
    text.append(&title);
    let meta = fmt::video_meta(v, true);
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(if large_text() { 5 } else { 3 }).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["card-subtitle"]).build());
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
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(if large_text() { 4 } else { 2 }).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).max_width_chars(1).css_classes(["row-title"]).build();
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
        BRANDED.with(|b| {
            let mut b = b.borrow_mut();
            // Rows come and go as a long list scrolls: forget the cards that are gone.
            if b.len() > 400 {
                b.retain(|(_, l, _)| l.upgrade().is_some());
            }
            b.push((v.id.clone(), title.downgrade(), pic.downgrade()));
        });
    }
}

/// A button takes the tap on its way in, so before the ⋮ or Subscribe button inside it: its turn comes after.
fn tap_after_inside(b: &gtk::Button) {
    for c in b.observe_controllers().iter::<glib::Object>().flatten() {
        if let Ok(g) = c.downcast::<gtk::GestureClick>() {
            g.set_propagation_phase(gtk::PropagationPhase::Bubble);
        }
    }
}

fn clickable(win: &Window, content: &gtk::Box, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let b = gtk::Button::builder().child(content).css_classes(["card-button"]).build();
    let (w, v2, c2) = (win.clone(), v.clone(), ctx.clone());
    b.connect_clicked(move |b| {
        b.grab_focus();
        open_video(&w, &v2, &c2);
    });
    tap_after_inside(&b);
    menu_on_hold(win, &b, v, ctx);
    b.upcast()
}

/// Long press: the same menu as ⋮ (and not the tap as well).
pub fn menu_on_hold(win: &Window, b: &gtk::Button, v: &Video, ctx: &Ctx) {
    let lp = gtk::GestureLongPress::new();
    let (w, v2, c2) = (win.clone(), v.clone(), ctx.clone());
    lp.connect_pressed(move |g, _, _| {
        crate::haptic::haptic(crate::app_id(), crate::haptic::FIRM);
        g.set_state(gtk::EventSequenceState::Claimed);
        crate::ui::menus::video(&w, &v2, &c2);
    });
    b.add_controller(lp);
    // (Else a press takes the focus and brings a card that is half in sight wholly into it, that move ends the long press, and
    // letting go opens the video. It gets the focus when the tap has counted.)
    b.set_focus_on_click(false);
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

/// Text of more than 1.25 times its size.
pub fn large_text() -> bool {
    gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304 * 5 / 4)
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
    text.append(&gtk::Label::builder().label(&c.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build());
    let meta: Vec<&str> = [c.handle.as_str(), c.subscribers.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    }
    row.append(&text);
    // (In large text the button beside them left the names a few letters a line.)
    let sub = subscribe_button(&c.id, &c.name, c.avatar.clone(), true);
    if large_text() {
        sub.set_halign(gtk::Align::Start);
        sub.set_margin_top(6);
        text.append(&sub);
    } else {
        row.append(&sub);
    }
    let b = gtk::Button::builder().child(&row).css_classes(["card-button"]).build();
    tap_after_inside(&b);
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
                        widgets::haptic(crate::haptic::TOUCH);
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
            widgets::haptic(crate::haptic::TOUCH);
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

/// What one row of an endless list shows.
pub enum Row {
    /// A widget of the caller's (a header, a section title, a rail): shown as it is.
    Widget(gtk::Widget),
    Item(Item),
    /// Shorts among other videos: one sideways shelf.
    Shelf(Vec<Video>),
    /// Nothing but Shorts: a grid of 9:16 tiles.
    Grid(Vec<Video>),
}

/// What the row under the list says.
#[derive(Clone, Copy, PartialEq)]
enum Tail {
    Idle,
    Loading,
    End,
    Paused,
    Error,
}

/// A few rows of the list that are built and let go together.
struct Chunk {
    holder: gtk::Box,
    rows: Vec<Row>,
    /// How many of `rows` are on screen as widgets (0: none, only the space they take).
    built: Cell<usize>,
    /// The caller's own widgets (headers, section titles): always there.
    pinned: bool,
}

/// Rows built and let go together (a few screens' worth).
const CHUNK: usize = 6;

/// A list that shows `first` and fetches the next page with `more` a screen or two before its end,
/// for as long as YouTube has more (see yt/paging.rs). Only the rows near the screen exist as
/// widgets, whatever the list's length: the list is kept in chunks of a few rows, built a row at a
/// time between frames as they come near, and let go (pictures included, their space kept) when
/// they are far away, so a page that arrives costs nothing until you scroll to it. Nothing is
/// fetched unless the list is on screen.
pub struct Endless {
    /// Weak: the scrolled window owns this list (no cycle).
    scroller: glib::WeakRef<gtk::ScrolledWindow>,
    /// Held until the caller takes it with [Endless::widget] (then the window holds it).
    hold: RefCell<Option<gtk::ScrolledWindow>>,
    column: gtk::Box,
    chunks: RefCell<Vec<Rc<Chunk>>>,
    /// A sweep (build what's near, let go what's far) is waiting for the main loop.
    sweeping: Cell<bool>,
    /// Height of the rows built so far and their number: what a chunk not yet built is taken to need.
    heights: Cell<(i64, i64)>,
    next: RefCell<Option<String>>,
    busy: Cell<bool>,
    tail: Cell<Tail>,
    seen: RefCell<crate::yt::paging::Seen>,
    more: MoreFn,
    big: bool,
    /// Space left and right of the rows (not of the caller's own widgets).
    inset: Cell<i32>,
    win: Window,
    tail_box: gtk::Box,
    spinner: gtk::Widget,
    note: gtk::Label,
    button: gtk::Button,
    end_text: RefCell<Option<String>>,
    /// Items in the list.
    count: Cell<usize>,
}

impl Endless {
    pub fn new<F, Fut>(win: &Window, header: Option<&gtk::Widget>, first: Page, big: bool, more: F) -> Rc<Self>
    where
        F: Fn(String) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<Page>> + Send + 'static,
    {
        Self::with_rows(win, header.map(|h| Row::Widget(h.clone())).into_iter().collect(), first, big, more)
    }

    /// As [Endless::new], with `rows` (sections, rails, cards) above the pages.
    pub fn with_rows<F, Fut>(win: &Window, rows: Vec<Row>, first: Page, big: bool, more: F) -> Rc<Self>
    where
        F: Fn(String) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<Page>> + Send + 'static,
    {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.add_css_class("item-list");
        let scroller = widgets::scroll(&column);

        // The row under the list: a small spinner, "Try again", "Load more" or "That's all for now".
        let tail_box = gtk::Box::new(gtk::Orientation::Vertical, 8);
        tail_box.set_halign(gtk::Align::Center);
        tail_box.set_margin_top(6);
        tail_box.set_margin_start(20);
        tail_box.set_margin_end(20);
        tail_box.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
        let spin = adw::Spinner::new();
        spin.set_size_request(28, 28);
        spin.set_halign(gtk::Align::Center);
        let spinner: gtk::Widget = spin.upcast();
        let note = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).css_classes(["dim-label", "list-end"]).build();
        let button = gtk::Button::builder().css_classes(["pill"]).halign(gtk::Align::Center).build();
        tail_box.append(&spinner);
        tail_box.append(&note);
        tail_box.append(&button);
        column.append(&tail_box);

        let me = Rc::new(Self {
            scroller: scroller.downgrade(),
            hold: RefCell::new(Some(scroller.clone())),
            column,
            chunks: Default::default(),
            sweeping: Cell::new(false),
            heights: Cell::new((0, 0)),
            next: RefCell::new(None),
            busy: Cell::new(false),
            tail: Cell::new(Tail::Idle),
            seen: Default::default(),
            more: Rc::new(move |t| Box::pin(more(t))),
            big,
            inset: Cell::new(0),
            win: win.clone(),
            tail_box,
            spinner,
            note,
            button,
            end_text: RefCell::new(None),
            count: Cell::new(0),
        });
        me.add_rows(rows);
        let fresh = me.seen.borrow_mut().fresh(first.items);
        me.append(fresh);
        let next = first.continuation.filter(|t| me.seen.borrow_mut().tokens.insert(t.clone()));
        me.set_tail(if next.is_some() { Tail::Idle } else { Tail::End }, None);
        me.next.replace(next);
        let weak = Rc::downgrade(&me);
        me.button.connect_clicked(move |_| {
            if let Some(m) = weak.upgrade() {
                m.load_more(true);
            }
        });
        // The next page comes two screens before the end, so scrolling never reaches a wall; also when
        // the list comes (back) on screen short of that, and after a page that didn't fill it.
        let weak = Rc::downgrade(&me);
        let near = move || {
            if let Some(m) = weak.upgrade() {
                m.sweep_soon();
                m.check_near();
            }
        };
        let a = scroller.vadjustment();
        let n = near.clone();
        a.connect_value_changed(move |_| n());
        let weak = Rc::downgrade(&me);
        a.connect_page_size_notify(move |_| {
            if let Some(m) = weak.upgrade() {
                m.sweep_soon();
            }
        });
        let n = near.clone();
        scroller.connect_map(move |_| {
            let n = n.clone();
            glib::idle_add_local_once(move || n());
        });
        unsafe { scroller.set_data("tubectrl-endless", me.clone()) };
        me
    }

    /// One row as a widget.
    fn build_row(&self, row: &Row) -> gtk::Widget {
        let gap = if self.big { 22 } else { 14 };
        let ins = self.inset.get();
        match row {
            Row::Widget(x) => x.clone(),
            Row::Item(i) => {
                let x = item(&self.win, i, self.big, &Ctx::Plain);
                x.set_margin_bottom(gap);
                x.set_margin_start(ins);
                x.set_margin_end(ins);
                x
            }
            Row::Shelf(v) => {
                let x = shorts_shelf(&self.win, v);
                x.set_margin_bottom(gap);
                x
            }
            Row::Grid(v) => {
                let g = shorts_grid(&self.win, v);
                let m = if self.big { 12 } else { ins };
                g.set_margin_start(m);
                g.set_margin_end(m);
                g.set_margin_bottom(gap);
                g.upcast()
            }
        }
    }

    /// Adds rows above the row at the list's end: the caller's own widgets as they are, the rest in
    /// chunks that are built when they come near the screen.
    fn add_rows(self: &Rc<Self>, rows: Vec<Row>) {
        let mut pending: Vec<Row> = vec![];
        let mut chunks = self.chunks.borrow_mut();
        let mut after: Option<gtk::Widget> = chunks.last().map(|c| c.holder.clone().upcast());
        let mut flush = |rows: Vec<Row>, pinned: bool, after: &mut Option<gtk::Widget>| {
            if rows.is_empty() {
                return;
            }
            let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let c = Rc::new(Chunk { holder: holder.clone(), rows, built: Cell::new(0), pinned });
            if pinned {
                for r in &c.rows {
                    holder.append(&self.build_row(r));
                }
                c.built.set(c.rows.len());
            } else {
                holder.set_size_request(-1, self.estimate(c.rows.len()));
            }
            self.column.insert_child_after(&holder, after.as_ref());
            *after = Some(holder.upcast());
            chunks.push(c);
        };
        for r in rows {
            if matches!(r, Row::Widget(_)) {
                flush(std::mem::take(&mut pending), false, &mut after);
                flush(vec![r], true, &mut after);
            } else {
                pending.push(r);
                if pending.len() == CHUNK {
                    flush(std::mem::take(&mut pending), false, &mut after);
                }
            }
        }
        flush(pending, false, &mut after);
        drop(chunks);
        self.sweep_soon();
    }

    /// The height `rows` rows are taken to need before they were ever built.
    fn estimate(&self, rows: usize) -> i32 {
        let (sum, n) = self.heights.get();
        let one = if n > 0 { sum / n } else if self.big { 330 } else { 104 };
        (one * rows as i64) as i32
    }

    fn sweep_soon(self: &Rc<Self>) {
        if self.sweeping.replace(true) {
            return;
        }
        let me = self.clone();
        glib::idle_add_local_once(move || {
            me.sweeping.set(false);
            me.sweep();
        });
    }

    /// Builds the chunks near the screen (the ones on it at once, the others a row at a time) and
    /// lets go the ones far from it, keeping the room they took.
    fn sweep(self: &Rc<Self>) {
        let Some(s) = self.scroller.upgrade() else { return };
        if !s.is_mapped() {
            return;
        }
        let a = s.vadjustment();
        let page = a.page_size().max(200.0);
        let (top, bottom) = (a.value(), a.value() + page);
        let chunks = self.chunks.borrow().clone();
        let mut y = 0.0;
        let mut more = false;
        let mut budget = 1;
        for c in &chunks {
            let h = if c.holder.height() > 0 { c.holder.height() as f64 } else { c.holder.height_request().max(0) as f64 };
            if let Some(b) = c.holder.compute_bounds(&self.column).filter(|_| c.holder.height() > 0) {
                y = b.y() as f64;
            }
            let (from, to) = (y, y + h);
            y = to;
            if c.pinned {
                continue;
            }
            let n = c.rows.len();
            let on_screen = from < bottom && to > top;
            let near = from < bottom + 2.0 * page && to > top - 1.5 * page;
            let far = from > bottom + 4.0 * page || to < top - 3.5 * page;
            if c.built.get() < n && near {
                // On screen: all of it now (a jump landed here). Coming up: a row a turn, between frames.
                let upto = if on_screen { n } else { (c.built.get() + budget).min(n) };
                budget -= (upto - c.built.get()).min(budget);
                #[cfg(feature = "testhooks")]
                let began = std::time::Instant::now();
                for r in &c.rows[c.built.get()..upto] {
                    c.holder.append(&self.build_row(r));
                }
                #[cfg(feature = "testhooks")]
                crate::ui::frametest::note(if on_screen { "rows-now" } else { "row" }, began.elapsed().as_secs_f64() * 1000.0);
                c.built.set(upto);
                if upto == n {
                    c.holder.set_size_request(-1, -1);
                    // Its real height, for the next estimate, once it is laid out.
                    let (me, c2) = (self.clone(), c.clone());
                    glib::idle_add_local_once(move || {
                        if c2.built.get() == c2.rows.len() && c2.holder.height() > 0 {
                            let (sum, k) = me.heights.get();
                            me.heights.set((sum + c2.holder.height() as i64, k + c2.rows.len() as i64));
                        }
                    });
                } else {
                    more = true;
                }
            } else if c.built.get() == n && far && c.holder.height() > 0 {
                c.holder.set_size_request(-1, c.holder.height());
                while let Some(w) = c.holder.first_child() {
                    c.holder.remove(&w);
                }
                c.built.set(0);
            }
        }
        if more {
            self.sweep_soon();
        }
    }

    /// Rows that exist as widgets right now (test runs).
    fn live(&self) -> usize {
        self.chunks.borrow().iter().map(|c| c.built.get()).sum()
    }

    /// The scrolled list to put on screen.
    pub fn widget(&self) -> gtk::ScrolledWindow {
        if let Some(s) = self.hold.borrow_mut().take() {
            return s;
        }
        self.scroller.upgrade().expect("list on screen")
    }

    /// Space left and right of the rows (rows of search results, playlists, channels).
    pub fn set_inset(&self, px: i32) {
        self.inset.set(px);
    }

    /// What the row under the list says when the list really ends (instead of "That's all for now").
    pub fn set_end_text(&self, text: &str) {
        self.end_text.replace(Some(text.to_string()));
        self.set_tail(self.tail.get(), None);
    }

    /// Whether the list is on screen: mapped, in a window that isn't hidden or covered.
    fn active(&self) -> bool {
        self.scroller.upgrade().is_some_and(|s| s.is_mapped()) && !self.win.widget().is_suspended()
    }

    fn check_near(self: &Rc<Self>) {
        let Some(s) = self.scroller.upgrade() else { return };
        let a = s.vadjustment();
        if a.value() + a.page_size() > a.upper() - 2.0 * a.page_size().max(400.0) {
            self.load_more(false);
        }
    }

    fn set_tail(&self, tail: Tail, error: Option<&str>) {
        self.tail.set(tail);
        self.tail_box.set_margin_top(if tail == Tail::Idle { 0 } else { 6 });
        self.spinner.set_visible(tail == Tail::Loading);
        self.button.set_visible(matches!(tail, Tail::Paused | Tail::Error));
        self.button.set_label(if tail == Tail::Error { t("Retry") } else { t("Load more") });
        let text = match tail {
            Tail::Error => error.map(str::to_string),
            Tail::End if self.count.get() > 0 || self.end_text.borrow().is_some() => Some(self.end_text.borrow().clone().unwrap_or_else(|| t("That's all for now").to_string())),
            _ => None,
        };
        self.note.set_visible(text.is_some());
        self.note.set_label(text.as_deref().unwrap_or(""));
        // Test runs (TUBECTRL_TEST_TAIL=1): "Try again" and "Load more" are pressed after a moment.
        #[cfg(feature = "testhooks")]
        if matches!(tail, Tail::Paused | Tail::Error) && crate::hook!("TUBECTRL_TEST_TAIL").is_ok() {
            eprintln!("TEST list: the end row shows {:?} ({})", self.button.label().unwrap_or_default(), self.note.label());
            let b = self.button.clone();
            glib::timeout_add_local_once(std::time::Duration::from_millis(800), move || b.emit_clicked());
        }
    }

    /// Adds items (new to the list) above the row at its end.
    fn append(self: &Rc<Self>, items: Vec<Item>) {
        let videos: Vec<Video> = items.iter().filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).collect();
        let items: Vec<Item> = items.into_iter().filter(keep).collect();
        let shorts: Vec<Video> = items.iter().filter_map(|i| if let Item::Video(v) = i { v.short.then(|| v.clone()) } else { None }).collect();
        let mut rows: Vec<Row> = vec![];
        self.count.set(self.count.get() + items.len());
        if !shorts.is_empty() && shorts.len() == items.len() {
            // All Shorts (a channel's Shorts tab): a grid of 9:16 tiles, a few lines a row.
            for part in shorts.chunks(6) {
                rows.push(Row::Grid(part.to_vec()));
            }
        } else {
            let mut shelf_done = false;
            for i in items {
                match &i {
                    // Shorts among other videos: one shelf where the first of them was.
                    Item::Video(v) if v.short && self.big => {
                        if !shelf_done {
                            shelf_done = true;
                            rows.push(Row::Shelf(shorts.clone()));
                        }
                    }
                    _ => rows.push(Row::Item(i)),
                }
            }
        }
        self.add_rows(rows);
        dearrow(&videos);
    }

    /// The next page. `asked`: "Load more" or "Try again" was tapped (else only near the list's end).
    fn load_more(self: &Rc<Self>, asked: bool) {
        if self.busy.get() || !self.active() {
            return;
        }
        match self.tail.get() {
            Tail::Idle => {}
            Tail::Paused | Tail::Error if asked => {}
            _ => return,
        }
        let Some(token) = self.next.borrow_mut().take() else { return };
        self.busy.set(true);
        self.set_tail(Tail::Loading, None);
        let me = self.clone();
        crate::rt::spawn_local(async move {
            use crate::yt::paging::{self, Status};
            let mut seen = me.seen.take();
            let fetch = me.more.clone();
            let m2 = me.clone();
            let r = paging::more(token, &mut seen, keep, move || m2.active(), move |t| crate::rt::run(fetch(t))).await;
            me.seen.replace(seen);
            me.busy.set(false);
            let n = r.items.len();
            me.append(r.items);
            me.next.replace(r.next);
            match r.status {
                Status::More => me.set_tail(Tail::Idle, None),
                Status::End => me.set_tail(Tail::End, None),
                Status::Paused => me.set_tail(Tail::Paused, None),
                Status::Error(e) => me.set_tail(Tail::Error, Some(&crate::ui::util::humanize(&e))),
            }
            if crate::test_mode() {
                eprintln!("TEST list: +{n} items, {} in all, {} rows built, tail={}", me.count.get(), me.live(), match me.tail.get() { Tail::Idle => "more", Tail::End => "end", Tail::Paused => "paused", Tail::Error => "error", Tail::Loading => "loading" });
            }
            // A page that didn't fill the screen: the next one, once this one is laid out.
            let m3 = me.clone();
            glib::idle_add_local_once(move || m3.check_near());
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
    /// Longer lists than this load their pictures as you scroll.
    const LONG: usize = 30;
    let near = crate::ui::near::Near::default();
    for (i, v) in videos.iter().enumerate() {
        if shelf && v.short && shorts.len() < videos.len() {
            if !shelf_done {
                shelf_done = true;
                list.append(&shorts_shelf(win, &shorts));
            }
            continue;
        }
        let c = ctx(i);
        if videos.len() > LONG {
            // A playlist or the history: each picture once its row is near.
            list.append(&near.row(|| if big { video_card(win, v, &c) } else { video_row(win, v, &c) }));
        } else {
            list.append(&if big { video_card(win, v, &c) } else { video_row(win, v, &c) });
        }
    }
    near.watch(&list);
    dearrow(videos);
    list
}
