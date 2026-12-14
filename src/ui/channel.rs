// SPDX-License-Identifier: GPL-3.0-only
//! A channel: banner, picture, name, handle, subscribers, Subscribe (kept on this phone), about,
//! and its Videos, Shorts, Live and Playlists tabs.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::cards::{self, Endless};
use crate::ui::window::Window;
use crate::ui::{images, widgets};
use crate::yt::channel::ChannelPage;
use crate::yt::models::Page;

fn header(win: &Window, cp: &ChannelPage) -> gtk::Box {
    let c = &cp.channel;
    let b = gtk::Box::new(gtk::Orientation::Vertical, 10);
    b.set_margin_start(20);
    b.set_margin_end(20);
    if let Some(banner) = &cp.banner {
        let art = images::art(Some(banner), -1, 84, None, "channel-banner");
        b.append(&art);
    }
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    row.append(&images::avatar(c.avatar.as_deref(), &c.name, 72));
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.set_valign(gtk::Align::Center);
    text.set_hexpand(true);
    text.append(&gtk::Label::builder().label(&c.name).xalign(0.0).wrap(true).css_classes(["channel-name"]).build());
    let meta: Vec<&str> = [c.handle.as_str(), c.subscribers.as_str(), c.video_count.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).wrap(true).css_classes(["card-subtitle"]).build());
    }
    row.append(&text);
    b.append(&row);
    if !cp.description.is_empty() {
        let d = gtk::Label::builder().label(&cp.description).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label"]).selectable(false).build();
        let btn = gtk::Button::builder().child(&d).css_classes(["card-button"]).build();
        let (w, name, desc) = (win.clone(), c.name.clone(), cp.description.clone());
        btn.connect_clicked(move |_| about(&w, &name, &desc));
        b.append(&btn);
    }
    let sub = cards::subscribe_button(&c.id, &c.name, c.avatar.clone(), false);
    sub.set_halign(gtk::Align::Fill);
    b.append(&sub);
    b
}

fn about(win: &Window, name: &str, desc: &str) {
    let body = widgets::column();
    let l = widgets::text(desc, &[]);
    l.set_selectable(true);
    l.set_margin_start(20);
    l.set_margin_end(20);
    body.append(&l);
    let (page, _) = widgets::page(name, &widgets::scroll(&body));
    win.push(&page);
}

fn show(win: &Window, cp: ChannelPage) -> gtk::Widget {
    let cp = Rc::new(cp);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    let current: Rc<RefCell<Option<Rc<Endless>>>> = Rc::new(RefCell::new(None));
    let switch: Switch = Rc::new(RefCell::new(None));
    let show_page = {
        let (w, content, cp, current, switch) = (win.clone(), content.clone(), cp.clone(), current.clone(), Rc::downgrade(&switch));
        Rc::new(move |kind: String, page: Page| {
            while let Some(c) = content.first_child() {
                content.remove(&c);
            }
            let hdr = header(&w, &cp);
            let Some(switch) = switch.upgrade() else { return };
            let tabs = tab_chips(&cp, &kind, &switch);
            let top = gtk::Box::new(gtk::Orientation::Vertical, 10);
            top.append(&hdr);
            top.append(&tabs);
            top.set_margin_bottom(10);
            if page.items.is_empty() {
                let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
                col.append(&top);
                col.append(&widgets::empty("video-x-generic-symbolic", t("Nothing here"), None));
                content.append(&widgets::scroll(&col));
                return;
            }
            let ch = cp.channel.clone();
            // Shorts open in the Shorts player with the rest of the channel's Shorts after them.
            let is_shorts = kind == "shorts";
            let shorts: Vec<crate::yt::models::Video> = if is_shorts { page.videos() } else { vec![] };
            let e = Endless::new(&w, Some(top.upcast_ref()), page, false, move |tok| {
                let ch = ch.clone();
                async move { crate::yt::channel::more(&tok, Some(&ch)).await }
            });
            e.list.set_margin_start(20);
            e.list.set_margin_end(20);
            if is_shorts {
                // Clicking a Short in this list plays the whole list in the Shorts player.
                crate::ui::shorts::remember_list(shorts);
            }
            content.append(&e.widget());
            current.replace(Some(e));
        })
    };
    // Tab switching from the chips.
    {
        let (w, cp, show_page) = (win.clone(), cp.clone(), show_page.clone());
        switch.replace(Some(Rc::new(move |kind: String| {
            if kind == "videos" {
                show_page(kind, cp.first.clone());
                return;
            }
            let params = cp.tabs.iter().find(|(k, _)| *k == kind).map(|(_, p)| p.clone()).unwrap_or_default();
            let (id, ch, sp) = (cp.channel.id.clone(), cp.channel.clone(), show_page.clone());
            let w2 = w.clone();
            crate::rt::spawn_local(async move {
                let k2 = kind.clone();
                let r = crate::rt::run(async move { crate::yt::channel::tab(&id, &params, &ch).await }).await;
                match r {
                    Ok(p) => sp(k2, p),
                    Err(e) => w2.toast(&crate::ui::util::humanize(&e)),
                }
            });
        })));
    }
    show_page("videos".into(), cp.first.clone());
    root.append(&content);
    // The page keeps its tab switcher.
    unsafe { root.set_data("tubectrl-switch", switch) };
    root.upcast()
}

type Switch = Rc<RefCell<Option<Rc<dyn Fn(String)>>>>;

fn tab_chips(cp: &ChannelPage, selected: &str, switch: &Switch) -> gtk::ScrolledWindow {
    let names = |k: &str| match k {
        "videos" => t("Videos"),
        "shorts" => t("Shorts"),
        "streams" => t("Live"),
        _ => t("Playlists"),
    };
    let mut items: Vec<(String, String)> = vec![("videos".into(), t("Videos").into())];
    for (k, _) in &cp.tabs {
        if k != "videos" && !items.iter().any(|(x, _)| x == k) {
            items.push((k.clone(), names(k).into()));
        }
    }
    let sw = Rc::downgrade(switch);
    let sel = selected.to_string();
    widgets::chips(items, Some(selected.to_string()), move |k| {
        if k != sel {
            let f = sw.upgrade().and_then(|s| s.borrow().clone());
            if let Some(f) = f {
                f(k);
            }
        }
    })
}

pub fn open(win: &Window, id_or_handle: &str) {
    let id = id_or_handle.to_string();
    let w = win.clone();
    let loader = widgets::Loader::new(move || {
        let id = id.clone();
        async move { crate::yt::channel::open(&id).await }
    }, move |cp| show(&w, cp));
    let (page, _) = widgets::page("", &loader.stack);
    page.set_tag(Some("channel"));
    win.push(&page);
}
