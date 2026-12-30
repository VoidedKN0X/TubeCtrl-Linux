// SPDX-License-Identifier: GPL-3.0-only
//! Comments, read only (writing needs a Google account): top or newest first, pinned and
//! creator's hearts marked, replies on their own page, more as you scroll.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::{f, p, t};
use crate::ui::window::Window;
use crate::ui::{images, widgets};
use crate::yt::comments::{Comment, CommentPage};

fn comment_widget(win: &Window, c: &Comment, replies: bool) -> gtk::Widget {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.add_css_class("comment");
    let av = images::avatar(c.avatar.as_deref(), c.author.trim_start_matches('@'), 36);
    av.set_valign(gtk::Align::Start);
    row.append(&av);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_hexpand(true);
    let head = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if c.pinned {
        head.append(&gtk::Image::builder().icon_name("view-pin-symbolic").pixel_size(12).css_classes(["dim-label"]).build());
    }
    let author = gtk::Label::builder().label(&c.author).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["comment-author"]).build();
    if c.by_creator {
        author.add_css_class("creator");
    }
    head.append(&author);
    if !c.published.is_empty() {
        head.append(&gtk::Label::builder().label(&c.published).css_classes(["card-subtitle"]).build());
    }
    col.append(&head);
    let text = gtk::Label::builder().label(&c.text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["comment-text"]).build();
    col.append(&text);
    let foot = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    if !c.likes.is_empty() && c.likes != "0" {
        let l = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        l.append(&gtk::Image::builder().icon_name("tube-like-symbolic").pixel_size(14).css_classes(["dim-label"]).build());
        l.append(&gtk::Label::builder().label(&c.likes).css_classes(["card-subtitle"]).build());
        foot.append(&l);
    }
    if c.hearted {
        foot.append(&gtk::Image::builder().icon_name("emblem-favorite-symbolic").pixel_size(14).css_classes(["heart"]).tooltip_text(t("Loved by the creator")).build());
    }
    if replies {
        if let Some(tok) = &c.replies_token {
            let n = c.reply_count.parse::<i64>().unwrap_or(0);
            let label = if n > 0 { p("{n} reply", "{n} replies", n, &[]) } else if c.reply_count.is_empty() { t("Replies").to_string() } else { f("{a0} replies", &[("a0", &c.reply_count)]) };
            let b = gtk::Button::builder().label(label).css_classes(["flat", "replies-button"]).build();
            let (w, tok, c2) = (win.clone(), tok.clone(), c.clone());
            b.connect_clicked(move |_| open_replies(&w, &c2, &tok));
            foot.append(&b);
        }
    }
    col.append(&foot);
    row.append(&col);
    row.upcast()
}

struct List {
    win: Window,
    list: gtk::Box,
    next: RefCell<Option<String>>,
    busy: Cell<bool>,
    replies: bool,
}

impl List {
    fn append(&self, page: CommentPage) {
        for c in &page.comments {
            self.list.append(&comment_widget(&self.win, c, self.replies));
        }
        self.next.replace(page.next);
    }
    fn more(self: &Rc<Self>) {
        if self.busy.get() {
            return;
        }
        let Some(tok) = self.next.borrow_mut().take() else { return };
        self.busy.set(true);
        let me = self.clone();
        crate::rt::spawn_local(async move {
            let again = tok.clone();
            let r = crate::rt::run(async move { crate::yt::comments::page(&tok).await }).await;
            me.busy.set(false);
            match r {
                Ok(p) => me.append(p),
                Err(e) => {
                    // Keep the place: scrolling on tries this page again instead of ending the list.
                    me.next.replace(Some(again));
                    me.win.toast(&crate::ui::util::humanize(&e));
                }
            }
        });
    }
}

fn list_view(win: &Window, first: CommentPage, replies: bool, header: Option<&gtk::Widget>) -> gtk::ScrolledWindow {
    let col = widgets::column();
    if let Some(h) = header {
        col.append(h);
    }
    let list = gtk::Box::new(gtk::Orientation::Vertical, 18);
    list.set_margin_start(20);
    list.set_margin_end(20);
    col.append(&list);
    let l = Rc::new(List { win: win.clone(), list, next: RefCell::new(None), busy: Cell::new(false), replies });
    if first.comments.is_empty() {
        col.append(&widgets::empty("chat-message-new-symbolic", t("No comments"), None));
    }
    l.append(first);
    let sc = widgets::scroll(&col);
    let weak = Rc::downgrade(&l);
    sc.vadjustment().connect_value_changed(move |a| {
        if a.value() + a.page_size() > a.upper() - 800.0 {
            if let Some(l) = weak.upgrade() {
                l.more();
            }
        }
    });
    unsafe { sc.set_data("tubectrl-comments", l) };
    sc
}

fn open_replies(win: &Window, parent: &Comment, token: &str) {
    let tok = token.to_string();
    let (w, parent) = (win.clone(), parent.clone());
    let loader = widgets::Loader::fixed(move |_| {
        let tok = tok.clone();
        async move { crate::yt::comments::page(&tok).await }
    }, move |page| {
        let head = comment_widget(&w, &parent, false);
        head.set_margin_start(20);
        head.set_margin_end(20);
        head.set_margin_bottom(14);
        head.add_css_class("comment-parent");
        let replies = list_view(&w, page, false, Some(&head));
        replies.upcast()
    });
    let (page, _) = widgets::page(t("Replies"), &loader.root);
    win.push(&page);
}

/// The comments of a video, starting from `token` (from the watch page's details).
pub fn open(win: &Window, token: &str, count: &str) {
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    let sort_tokens: Rc<RefCell<Vec<(String, String)>>> = Rc::new(RefCell::new(vec![]));
    let load: Rc<dyn Fn(String)> = {
        let (w, content, sort_tokens) = (win.clone(), content.clone(), sort_tokens.clone());
        Rc::new(move |tok: String| {
            while let Some(c) = content.first_child() {
                content.remove(&c);
            }
            let (w2, st) = (w.clone(), sort_tokens.clone());
            let loader = widgets::Loader::fixed(move |_| {
                let tok = tok.clone();
                async move { crate::yt::comments::page(&tok).await }
            }, move |page| {
                if !page.sort_tokens.is_empty() {
                    st.replace(page.sort_tokens.clone());
                }
                list_view(&w2, page, true, None).upcast()
            });
            content.append(&loader.root);
        })
    };
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let st = sort_tokens.clone();
    let l2 = load.clone();
    let chips = widgets::chips(vec![(0usize, t("Top").to_string()), (1, t("Newest").to_string())], Some(0), move |i| {
        let tok = st.borrow().get(i).map(|(_, t)| t.clone());
        if let Some(tok) = tok {
            l2(tok);
        }
    });
    root.append(&chips);
    root.append(&content);
    load(token.to_string());
    let title = if count.is_empty() { t("Comments").to_string() } else { f("Comments {a0}", &[("a0", &count)]) };
    let (page, _) = widgets::page(&title, &root);
    win.push(&page);
}

/// The comments of `video_id` (looks up where they start first).
pub fn open_for(win: &Window, video_id: &str) {
    let id = video_id.to_string();
    let w = win.clone();
    crate::rt::spawn_local(async move {
        let r = crate::rt::run(async move { crate::yt::watch::info(&id).await }).await;
        match r {
            Ok(info) => match info.comments_token {
                Some(tok) => open(&w, &tok, &info.comment_count),
                None => w.toast(t("Comments are turned off")),
            },
            Err(e) => w.toast(&crate::ui::util::humanize(&e)),
        }
    });
}
