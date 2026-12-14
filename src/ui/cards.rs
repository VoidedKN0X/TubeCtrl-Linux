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

fn thumb_of(v: &Video) -> String {
    if prefs::load().dearrow_thumbnails && !v.live {
        if let Some(tt) = crate::ext::dearrow::cached(&v.id).and_then(|b| b.thumb_time) {
            return crate::ext::dearrow::thumb_url(&v.id, tt);
        }
    }
    v.thumb_url()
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

/// A thumbnail with its run time (or LIVE) and the watched part as a red line.
pub fn thumbnail(v: &Video, width: i32, height: i32) -> (gtk::Overlay, gtk::Picture) {
    let o = gtk::Overlay::builder().css_classes(["art", "thumb"]).overflow(gtk::Overflow::Hidden).build();
    o.set_size_request(width, height);
    let ph = gtk::Box::builder().css_classes(["art-placeholder"]).hexpand(true).vexpand(true).build();
    o.set_child(Some(&ph));
    let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).build();
    images::load(&pic, &thumb_of(v));
    o.add_overlay(&pic);
    if let Some(b) = fmt::badge(v) {
        let l = gtk::Label::builder().label(&b).css_classes(["thumb-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).build();
        if v.live {
            l.add_css_class("live");
        }
        o.add_overlay(&l);
    }
    if let Some(pr) = library::progress(&v.id) {
        let bar = gtk::ProgressBar::builder().fraction(pr).css_classes(["art-progress"]).valign(gtk::Align::End).build();
        o.add_overlay(&bar);
    }
    if crate::data::downloads::local_file(&v.id).is_some() {
        let i = gtk::Image::builder().icon_name("folder-download-symbolic").css_classes(["thumb-saved"]).halign(gtk::Align::Start).valign(gtk::Align::End).build();
        o.add_overlay(&i);
    }
    (o, pic)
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

/// A video as a big card (Home, Subscriptions): the picture across, the channel's picture, the
/// title and a line with channel, views and age.
pub fn video_card(win: &Window, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.add_css_class("video-card");
    // 16:9 across the column (the column is the window less the 20 px gutters, at most 720).
    let w = win.widget().width();
    let width = if w > 0 { w.min(760) - 40 } else { 320 };
    let (thumb, pic) = thumbnail(v, -1, (width * 9 / 16).max(120));
    thumb.set_hexpand(true);
    root.append(&thumb);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    if let Some(a) = &v.channel_avatar {
        let av = images::avatar(Some(a), &v.channel, 36);
        av.set_valign(gtk::Align::Start);
        row.append(&av);
    }
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-title"]).build();
    text.append(&title);
    text.append(&gtk::Label::builder().label(fmt::video_meta(v, true)).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    row.append(&text);
    row.append(&more_button(win, v, ctx));
    root.append(&row);
    register(v, &title, &pic);
    clickable(win, &root, v, ctx)
}

/// A video as a row: a small picture on the left, the text on the right.
pub fn video_row(win: &Window, v: &Video, ctx: &Ctx) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("video-row");
    let (thumb, pic) = thumbnail(v, 152, 86);
    thumb.set_valign(gtk::Align::Start);
    row.append(&thumb);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    let title = gtk::Label::builder().label(title_of(v)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build();
    text.append(&title);
    let meta = fmt::video_meta(v, true);
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
    }
    row.append(&text);
    row.append(&more_button(win, v, ctx));
    register(v, &title, &pic);
    clickable(win, &row, v, ctx)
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
    let o = images::art(p.thumbnail.as_deref(), 152, 86, None, "thumb");
    if let Some(n) = p.count {
        o.add_overlay(&gtk::Label::builder().label(crate::i18n::p("{n} video", "{n} videos", n as i64, &[])).css_classes(["thumb-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).build());
    }
    o.set_valign(gtk::Align::Start);
    row.append(&o);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_hexpand(true);
    text.append(&gtk::Label::builder().label(&p.title).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build());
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
        for i in page.items.iter().filter(|i| keep(i)) {
            self.list.append(&item(&self.win, i, self.big, &Ctx::Plain));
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

/// A plain list of videos (no more pages).
pub fn video_list(win: &Window, videos: &[Video], big: bool, ctx: impl Fn(usize) -> Ctx) -> gtk::Box {
    let list = gtk::Box::new(gtk::Orientation::Vertical, if big { 22 } else { 14 });
    list.add_css_class("item-list");
    for (i, v) in videos.iter().enumerate() {
        let c = ctx(i);
        list.append(&if big { video_card(win, v, &c) } else { video_row(win, v, &c) });
    }
    dearrow(videos);
    list
}
