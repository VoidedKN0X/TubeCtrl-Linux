// SPDX-License-Identifier: GPL-3.0-only
//! A channel: banner, picture, name, handle, subscribers, Subscribe (kept on this phone), about,
//! and its Videos, Shorts, Live and Playlists tabs.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::cards::{self, Endless};
use crate::ui::pull::Refresh;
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
    text.append(&gtk::Label::builder().label(&c.name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["channel-name"]).build());
    let meta: Vec<&str> = [c.handle.as_str(), c.subscribers.as_str(), c.video_count.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
    if !meta.is_empty() {
        text.append(&gtk::Label::builder().label(meta.join(" · ")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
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
    // The channel as it was last asked for (a pull on its Videos asks for the whole page again).
    let cp = Rc::new(RefCell::new(Rc::new(cp)));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    let area = Refresh::new(&content);
    let switch: Switch = Rc::new(RefCell::new(None));
    let show_page = {
        let (w, content, cp, switch) = (win.clone(), content.clone(), cp.clone(), Rc::downgrade(&switch));
        Rc::new(move |kind: String, page: Page| {
            while let Some(c) = content.first_child() {
                content.remove(&c);
                crate::ui::release::removed(&c);
            }
            let cp = cp.borrow().clone();
            let hdr = header(&w, &cp);
            let Some(switch) = switch.upgrade() else { return };
            let tabs = tab_chips(&cp, &kind, &switch);
            let top = gtk::Box::new(gtk::Orientation::Vertical, 10);
            top.append(&hdr);
            top.append(&tabs);
            top.set_margin_bottom(10);
            let list = if page.items.is_empty() {
                let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
                col.append(&top);
                col.append(&widgets::empty("video-x-generic-symbolic", t("Nothing here"), None));
                widgets::scroll(&col)
            } else {
                let ch = cp.channel.clone();
                if kind == "shorts" {
                    // Shorts open in the Shorts player with the rest of the channel's Shorts after them.
                    crate::ui::shorts::remember_list(page.videos());
                }
                let e = Endless::new(&w, Some(top.upcast_ref()), page, false, move |tok| {
                    let ch = ch.clone();
                    async move { crate::yt::channel::more(&tok, Some(&ch)).await }
                });
                e.set_inset(20);
                e.widget()
            };
            // (Weak: the list goes when another tab's comes.)
            let sw = Rc::downgrade(&switch);
            crate::ui::pull::on_pull(&list, move || {
                let f = sw.upgrade().and_then(|s| s.borrow().clone());
                if let Some(f) = f {
                    f(kind.clone(), true);
                }
            });
            content.append(&list);
        })
    };
    // Tab switching from the chips, and asking for the tab again: one request at a time, and
    // switching goes before an answer still on its way.
    {
        let turn = Rc::new(Cell::new(0u64));
        let (cp, show_page, area) = (cp.clone(), show_page.clone(), area.clone());
        switch.replace(Some(Rc::new(move |kind: String, again: bool| {
            let now = cp.borrow().clone();
            if again && area.busy() {
                return;
            }
            let me = turn.get() + 1;
            turn.set(me);
            area.end();
            if kind == "videos" && !again {
                show_page(kind, now.first.clone());
                return;
            }
            area.begin(true);
            let params = now.tabs.iter().find(|(k, _)| *k == kind).map(|(_, p)| p.clone()).unwrap_or_default();
            let (id, ch) = (now.channel.id.clone(), now.channel.clone());
            let (cp, sp, area, turn) = (cp.clone(), show_page.clone(), area.clone(), turn.clone());
            crate::rt::spawn_local(async move {
                let whole = kind == "videos";
                let r = crate::rt::run(async move {
                    if whole {
                        crate::yt::channel::open(&id).await.map(|c| (c.first.clone(), Some(c)))
                    } else {
                        crate::yt::channel::tab(&id, &params, &ch).await.map(|p| (p, None))
                    }
                })
                .await;
                if turn.get() != me {
                    return;
                }
                area.end();
                match r {
                    Ok((page, channel)) => {
                        if let Some(c) = channel {
                            cp.replace(Rc::new(c));
                        }
                        sp(kind, page);
                    }
                    Err(e) => crate::ui::pull::failed(&e),
                }
            });
        })));
    }
    let first = cp.borrow().first.clone();
    show_page("videos".into(), first);
    let root: gtk::Widget = area.root.clone().upcast();
    // The page keeps its tab switcher.
    unsafe { root.set_data("tubectrl-switch", switch) };
    root
}

/// Shows a tab (its name; true: asked again).
type Switch = Rc<RefCell<Option<Rc<dyn Fn(String, bool)>>>>;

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
                f(k, false);
            }
        }
    })
}

/// How the page of a channel is known (its cards don't open it once more).
pub fn page_name(id: &str) -> String {
    format!("channel-{id}")
}

pub fn open(win: &Window, id_or_handle: &str) {
    let id = id_or_handle.to_string();
    let w = win.clone();
    let page_of: Rc<gtk::glib::WeakRef<adw::NavigationPage>> = Rc::default();
    let loader = widgets::Loader::fixed(move |_| {
        let id = id.clone();
        async move { crate::yt::channel::open(&id).await }
    }, {
        let page_of = page_of.clone();
        move |cp: ChannelPage| {
            if let Some(p) = page_of.upgrade() {
                p.set_widget_name(&page_name(&cp.channel.id));
            }
            show(&w, cp)
        }
    });
    let (page, _) = widgets::page("", &loader.root);
    page_of.set(Some(&page));
    win.push(&page);
}
