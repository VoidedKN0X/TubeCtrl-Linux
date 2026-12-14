// SPDX-License-Identifier: GPL-3.0-only
//! Downloads: progress, play (offline), show in the file manager, cancel, retry, delete.

use adw::prelude::*;

use crate::data::downloads::{self, Download};
use crate::i18n::{f, t};
use crate::ui::window::Window;
use crate::ui::{cards, fmt, widgets};

fn row(win: &Window, d: &Download) -> gtk::Widget {
    let r = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    r.add_css_class("video-row");
    let (thumb, _) = cards::thumbnail(&d.video, 120, 68);
    thumb.set_valign(gtk::Align::Start);
    r.append(&thumb);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    col.set_hexpand(true);
    col.append(&gtk::Label::builder().label(&d.video.title).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build());
    let kind = if d.audio_only { t("Sound").to_string() } else { format!("{}p", d.height) };
    let status = match d.state.as_str() {
        "done" => f("{a0} · {a1}", &[("a0", &kind), ("a1", &fmt::bytes(d.total_bytes))]),
        "running" if d.total_bytes > 0 => f("{a0} of {a1}", &[("a0", &fmt::bytes(d.done_bytes)), ("a1", &fmt::bytes(d.total_bytes))]),
        "running" => t("Starting").to_string(),
        "queued" => t("Waiting").to_string(),
        "waiting" => t("Waiting for Wi-Fi").to_string(),
        "failed" => f("Failed: {a0}", &[("a0", &d.error)]),
        _ => t("Cancelled").to_string(),
    };
    let sl = gtk::Label::builder().label(status).xalign(0.0).wrap(true).css_classes(["card-subtitle"]).build();
    if d.state == "failed" {
        sl.add_css_class("error-text");
    }
    col.append(&sl);
    if d.state == "running" && d.total_bytes > 0 {
        col.append(&widgets::progress(d.done_bytes as f64 / d.total_bytes as f64, "accent"));
    }
    r.append(&col);
    let more = gtk::Button::builder().icon_name("view-more-symbolic").css_classes(["flat", "circular"]).valign(gtk::Align::Start).tooltip_text(t("More")).build();
    let (w, dd) = (win.clone(), d.clone());
    more.connect_clicked(move |_| menu(&w, &dd));
    r.append(&more);
    let b = gtk::Button::builder().child(&r).css_classes(["card-button"]).build();
    let (w, dd) = (win.clone(), d.clone());
    b.connect_clicked(move |_| {
        if dd.state == "done" {
            crate::player::play(&w, &dd.video, None);
        } else {
            menu(&w, &dd);
        }
    });
    b.upcast()
}

fn menu(win: &Window, d: &Download) {
    let mut a: Vec<(&'static str, String, Box<dyn Fn()>)> = vec![];
    match d.state.as_str() {
        "done" => {
            let (w, v) = (win.clone(), d.video.clone());
            a.push(("media-playback-start-symbolic", t("Play").into(), Box::new(move || crate::player::play(&w, &v, None))));
            let (w, path) = (win.clone(), d.path.clone());
            a.push((
                "folder-open-symbolic",
                t("Show in Files").into(),
                Box::new(move || {
                    crate::ui::lock::expect_return();
                    let file = gtk::gio::File::for_path(&path);
                    gtk::FileLauncher::new(Some(&file)).open_containing_folder(Some(w.widget()), gtk::gio::Cancellable::NONE, |_| {});
                }),
            ));
        }
        "failed" | "cancelled" => {
            let id = d.id.clone();
            a.push(("view-refresh-symbolic", t("Try again").into(), Box::new(move || downloads::retry(&id))));
        }
        _ => {
            let id = d.id.clone();
            a.push(("process-stop-symbolic", t("Cancel").into(), Box::new(move || downloads::cancel(&id))));
        }
    }
    if d.state == "done" {
        let (w, id) = (win.clone(), d.id.clone());
        a.push((
            "edit-delete-symbolic",
            t("Delete the file").into(),
            Box::new(move || {
                let id = id.clone();
                widgets::confirm(&w, t("Delete this download?"), Some(t("The file is deleted from the phone.")), t("Delete"), true, move || downloads::remove(&id, true));
            }),
        ));
    }
    let id = d.id.clone();
    a.push(("list-remove-symbolic", t("Remove from the list").into(), Box::new(move || downloads::remove(&id, false))));
    crate::ui::menus::sheet(win, &d.video.title, a);
}

fn fill(win: &Window, body: &gtk::Box) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let list = downloads::list();
    if list.is_empty() {
        body.append(&widgets::empty("folder-download-symbolic", t("No downloads"), Some(t("Download a video or its sound from its ⋮ menu or the watch page. They play without a connection."))));
        return;
    }
    let l = gtk::Box::new(gtk::Orientation::Vertical, 14);
    l.set_margin_start(20);
    l.set_margin_end(20);
    for d in &list {
        l.append(&row(win, d));
    }
    body.append(&l);
}

pub fn open(win: &Window) {
    let body = widgets::column();
    fill(win, &body);
    let (w, b) = (win.clone(), body.clone());
    let last = std::rc::Rc::new(std::cell::Cell::new(downloads::generation()));
    gtk::glib::timeout_add_local(std::time::Duration::from_millis(700), move || {
        if b.root().is_none() {
            return gtk::glib::ControlFlow::Break;
        }
        let g = downloads::generation();
        if last.replace(g) != g {
            fill(&w, &b);
        }
        gtk::glib::ControlFlow::Continue
    });
    let (page, _) = widgets::page(t("Downloads"), &widgets::scroll(&body));
    win.push(&page);
}
