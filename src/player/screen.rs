// SPDX-License-Identifier: GPL-3.0-only
//! The watch page: the video on top (with its controls, the seek bar showing SponsorBlock
//! segments and chapters, captions, the skip button and skip notices), the details under it
//! (title, likes and Return YouTube Dislike's dislikes, the channel, the description with
//! clickable times and links, chapters, comments, the queue and related videos). Turning the
//! phone sideways or the full-screen button shows only the video.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use super::{Mode, Player};
use crate::data::{library, prefs};
use crate::i18n::{f, t};
use crate::ui::cards::{self, Ctx};
use crate::ui::fmt;
use crate::ui::window::Window;
use crate::ui::{aside, images, rating, widgets};

fn now_ms() -> i64 {
    glib::monotonic_time() / 1000
}

struct Ui {
    page: adw::NavigationPage,
    root: gtk::Box,
    video: gtk::Overlay,
    frame: gtk::Box,
    picture: gtk::Picture,
    art: gtk::Picture,
    controls: gtk::Box,
    play: gtk::Button,
    prev: gtk::Button,
    next: gtk::Button,
    seek: gtk::Scale,
    marks: gtk::DrawingArea,
    time: gtk::Label,
    live: gtk::Label,
    spinner: adw::Spinner,
    caption: gtk::Label,
    notice: gtk::Box,
    notice_text: gtk::Label,
    undo: gtk::Button,
    skip: gtk::Button,
    error: gtk::Box,
    error_text: gtk::Label,
    bot_account: gtk::Button,
    bot_help: gtk::Button,
    hint: gtk::Label,
    details: gtk::ScrolledWindow,
    details_body: gtk::Box,
    full: gtk::Button,
    shown_at: Cell<i64>,
    shown: Cell<bool>,
    scrub: Rc<Cell<Option<i64>>>,
    updating: Rc<Cell<bool>>,
    details_key: RefCell<String>,
    /// The video that was drawn last.
    details_id: RefCell<String>,
    fullscreen: Cell<bool>,
}

thread_local! {
    static UI: RefCell<Option<Rc<Ui>>> = const { RefCell::new(None) };
}

fn current_ui() -> Option<Rc<Ui>> {
    UI.with(|u| u.borrow().clone())
}

fn overlay_button(icon: &str, tip: &str, css: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).tooltip_text(tip).css_classes(["player-square", css]).valign(gtk::Align::Center).build()
}

/// Shows the watch page for what `p` plays (pushes it, or goes back to it).
pub fn open(win: &Window, p: &Rc<Player>) {
    if let Some(ui) = current_ui() {
        if win.nav().find_page("watch").is_some() && ui.page.parent().is_some() {
            win.nav().pop_to_tag("watch");
            refresh(&ui, p);
            return;
        }
    }
    let ui = build(win, p);
    UI.with(|u| u.replace(Some(ui.clone())));
    win.push(&ui.page);
    refresh(&ui, p);
}

fn build(win: &Window, p: &Rc<Player>) -> Rc<Ui> {
    let picture = gtk::Picture::builder().paintable(&p.engine().paintable()).content_fit(gtk::ContentFit::Contain).hexpand(true).vexpand(true).build();
    let art = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).visible(false).build();
    let video = gtk::Overlay::builder().css_classes(["player-root"]).overflow(gtk::Overflow::Hidden).build();
    video.set_focusable(true);
    // The pictures are overlays: they never decide the size (a 1080p picture's natural size
    // would push the details away); the area is 16:9 of the width (layout()).
    let bg = gtk::Box::new(gtk::Orientation::Vertical, 0);
    video.set_child(Some(&bg));
    video.add_overlay(&art);
    video.add_overlay(&picture);
    // Captions, above the controls' bottom edge.
    let caption = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(36).margin_start(16).margin_end(16).css_classes(["player-caption"]).visible(false).can_target(false).build();
    video.add_overlay(&caption);
    // The controls.
    let controls = gtk::Box::new(gtk::Orientation::Vertical, 0);
    controls.add_css_class("player-controls");
    let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    top.set_margin_start(10);
    top.set_margin_end(10);
    top.set_margin_top(8);
    let down = overlay_button("go-down-symbolic", t("Minimise"), "player-small");
    top.append(&down);
    let spacer = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    spacer.set_hexpand(true);
    top.append(&spacer);
    let live = gtk::Label::builder().label(t("LIVE")).css_classes(["thumb-badge", "live"]).valign(gtk::Align::Center).visible(false).build();
    top.append(&live);
    let cc = overlay_button("media-view-subtitles-symbolic", t("Captions"), "player-small");
    top.append(&cc);
    let gear = overlay_button("emblem-system-symbolic", t("Settings"), "player-small");
    top.append(&gear);
    controls.append(&top);
    let mid = gtk::Box::new(gtk::Orientation::Horizontal, 28);
    mid.set_halign(gtk::Align::Center);
    mid.set_valign(gtk::Align::Center);
    mid.set_vexpand(true);
    let prev = overlay_button("media-skip-backward-symbolic", t("Previous"), "player-mid");
    let play = gtk::Button::builder().icon_name("media-playback-pause-symbolic").tooltip_text(t("Play or pause")).css_classes(["player-play"]).valign(gtk::Align::Center).build();
    let next = overlay_button("media-skip-forward-symbolic", t("Next"), "player-mid");
    mid.append(&prev);
    mid.append(&play);
    mid.append(&next);
    controls.append(&mid);
    let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    bottom.set_margin_start(10);
    bottom.set_margin_end(6);
    bottom.set_margin_bottom(2);
    let time = gtk::Label::builder().css_classes(["player-mono", "numeric"]).build();
    bottom.append(&time);
    let s2 = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    s2.set_hexpand(true);
    bottom.append(&s2);
    let full = gtk::Button::builder().icon_name("view-fullscreen-symbolic").tooltip_text(t("Full screen")).css_classes(["flat", "player-flat"]).build();
    bottom.append(&full);
    controls.append(&bottom);
    let seek = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).draw_value(false).css_classes(["player-seek"]).build();
    seek.set_range(0.0, 1.0);
    let marks = gtk::DrawingArea::builder().can_target(false).height_request(4).valign(gtk::Align::Center).margin_start(10).margin_end(10).build();
    let seek_box = gtk::Overlay::new();
    seek_box.set_child(Some(&seek));
    seek_box.add_overlay(&marks);
    seek_box.set_margin_start(4);
    seek_box.set_margin_end(4);
    controls.append(&seek_box);
    video.add_overlay(&controls);
    // The spinner, the skip button, notices, hints, errors.
    let spinner = adw::Spinner::builder().width_request(48).height_request(48).halign(gtk::Align::Center).valign(gtk::Align::Center).can_target(false).build();
    video.add_overlay(&spinner);
    let skip = gtk::Button::builder().css_classes(["player-skip"]).halign(gtk::Align::End).valign(gtk::Align::End).margin_end(14).margin_bottom(52).visible(false).build();
    video.add_overlay(&skip);
    let notice = gtk::Box::builder().orientation(gtk::Orientation::Horizontal).spacing(10).css_classes(["player-notice"]).halign(gtk::Align::Start).valign(gtk::Align::End).margin_start(14).margin_bottom(52).visible(false).build();
    let notice_text = gtk::Label::builder().wrap(true).max_width_chars(28).build();
    let undo = gtk::Button::builder().label(t("Undo")).css_classes(["flat", "notice-undo"]).build();
    notice.append(&notice_text);
    notice.append(&undo);
    video.add_overlay(&notice);
    let hint = gtk::Label::builder().css_classes(["player-hint"]).halign(gtk::Align::Center).valign(gtk::Align::Center).visible(false).can_target(false).build();
    video.add_overlay(&hint);
    let error = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).css_classes(["player-error"]).halign(gtk::Align::Fill).valign(gtk::Align::Fill).visible(false).build();
    let error_text = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).max_width_chars(34).vexpand(true).valign(gtk::Align::End).margin_start(20).margin_end(20).build();
    let retry = gtk::Button::builder().label(t("Try again")).css_classes(["pill", "suggested-action"]).halign(gtk::Align::Center).build();
    // YouTube's robot check: what you can do, and (signed in) fetching with your account.
    let bot_account = gtk::Button::builder().label(t("Fetch with my account")).css_classes(["pill"]).halign(gtk::Align::Center).visible(false).build();
    let bot_help = gtk::Button::builder().label(t("What you can do")).css_classes(["flat"]).halign(gtk::Align::Center).visible(false).build();
    let error_buttons = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).valign(gtk::Align::Start).vexpand(true).build();
    error_buttons.append(&retry);
    error_buttons.append(&bot_account);
    error_buttons.append(&bot_help);
    error.append(&error_text);
    error.append(&error_buttons);
    video.add_overlay(&error);
    let frame = gtk::Box::new(gtk::Orientation::Vertical, 0);
    frame.append(&video);
    video.set_vexpand(true);
    frame.add_css_class("player-frame");
    // Details under the video.
    let details_body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    details_body.set_margin_bottom(24);
    let details = widgets::scroll(&details_body);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&frame);
    root.append(&details);
    let page = adw::NavigationPage::builder().title(t("Watch")).tag("watch").child(&root).build();
    let ui = Rc::new(Ui {
        page,
        root,
        video,
        frame,
        picture,
        art,
        controls,
        play,
        prev,
        next,
        seek,
        marks,
        time,
        live,
        spinner,
        caption,
        notice,
        notice_text,
        undo,
        skip,
        error,
        error_text,
        bot_account,
        bot_help,
        hint,
        details,
        details_body,
        full,
        shown_at: Cell::new(now_ms()),
        shown: Cell::new(true),
        scrub: Rc::new(Cell::new(None)),
        updating: Rc::new(Cell::new(false)),
        details_key: RefCell::new(String::new()),
        details_id: RefCell::default(),
        fullscreen: Cell::new(false),
    });
    wire(win, p, &ui, down, cc, gear, retry);
    layout(win, &ui);
    let (w2, uiw) = (win.clone(), Rc::downgrade(&ui));
    p.listen(&ui.root, move || {
        if let (Some(ui), Some(p)) = (uiw.upgrade(), super::active()) {
            refresh(&ui, &p);
        }
        let _ = &w2;
    });
    // TUBECTRL_TEST_SCROLL=12: after 12 s, scrolls the details to the end (what a swipe does) and
    // prints where it got and any gesture under the details that could take a swipe first.
    // TUBECTRL_TEST_DESC=12: opens the description sheet.
    if crate::test_mode() {
        if let Some(secs) = crate::hook!("TUBECTRL_TEST_SCROLL").ok().and_then(|v| v.parse::<u32>().ok()) {
            let uiw = Rc::downgrade(&ui);
            glib::timeout_add_seconds_local_once(secs, move || {
                let Some(ui) = uiw.upgrade() else { return };
                let a = ui.details.vadjustment();
                eprintln!("TEST scroll: before value={} upper={} page={} kinetic={}", a.value(), a.upper(), a.page_size(), ui.details.is_kinetic_scrolling());
                a.set_value(a.upper() - a.page_size());
                eprintln!("TEST scroll: after value={} (end={})", a.value(), a.upper() - a.page_size());
                fn audit(w: &gtk::Widget, out: &mut Vec<String>) {
                    for c in w.observe_controllers().iter::<glib::Object>().flatten() {
                        if let Ok(ec) = c.downcast::<gtk::EventController>() {
                            let drag = ec.is::<gtk::GestureDrag>() || ec.is::<gtk::GestureSwipe>() || ec.is::<gtk::GestureLongPress>();
                            if drag && !w.is::<gtk::ScrolledWindow>() {
                                out.push(format!("{} {:?} on {} {:?}", ec.type_().name(), ec.propagation_phase(), w.type_().name(), w.css_classes()));
                            }
                        }
                    }
                    if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
                        if !sw.has_css_class("hrail") {
                            out.push(format!("nested scroller {:?} kinetic={}", sw.css_classes(), sw.is_kinetic_scrolling()));
                        } else if sw.is_kinetic_scrolling() {
                            out.push(format!("hrail with kinetic drag {:?}", sw.css_classes()));
                        }
                    }
                    let mut c = w.first_child();
                    while let Some(ch) = c {
                        audit(&ch, out);
                        c = ch.next_sibling();
                    }
                }
                let mut out = vec![];
                audit(ui.details_body.upcast_ref(), &mut out);
                let capture: Vec<&String> = out.iter().filter(|l| l.contains("Capture") || l.contains("scroller") || l.contains("kinetic")).collect();
                eprintln!("TEST scroll: {} drag-type controllers under the details, {} that could take a swipe first", out.len(), capture.len());
                for l in &out {
                    eprintln!("TEST scroll:   {l}");
                }
                let mut rows = 0;
                let mut c = ui.details_body.first_child();
                while let Some(ch) = c {
                    if ch.has_css_class("item-list") {
                        let mut r = ch.first_child();
                        while let Some(x) = r {
                            rows += 1;
                            r = x.next_sibling();
                        }
                    }
                    c = ch.next_sibling();
                }
                eprintln!("TEST scroll: {rows} related/queue rows");
            });
        }
        if let Some(secs) = crate::hook!("TUBECTRL_TEST_DESC").ok().and_then(|v| v.parse::<u32>().ok()) {
            let uiw = Rc::downgrade(&ui);
            glib::timeout_add_seconds_local_once(secs, move || {
                let Some(ui) = uiw.upgrade() else { return };
                fn find(w: &gtk::Widget) -> Option<gtk::Button> {
                    if w.has_css_class("watch-head") {
                        return w.clone().downcast::<gtk::Button>().ok();
                    }
                    let mut c = w.first_child();
                    while let Some(ch) = c {
                        if let Some(b) = find(&ch) {
                            return Some(b);
                        }
                        c = ch.next_sibling();
                    }
                    None
                }
                if let Some(b) = find(ui.details_body.upcast_ref()) {
                    b.emit_clicked();
                }
            });
        }
    }
    let w4 = win.clone();
    ui.page.connect_hidden(move |_| {
        // Leaving the page: the mini player takes over; full screen ends.
        w4.widget().unfullscreen();
        w4.place_mini_player();
    });
    let w5 = win.clone();
    let full = Rc::new(Cell::new(false));
    let (w6, full2) = (win.clone(), full.clone());
    crate::ui::covered::watch(
        &ui.page,
        move || {
            full.set(w5.widget().is_fullscreen());
            w5.widget().unfullscreen();
        },
        move || {
            if full2.take() {
                w6.widget().fullscreen();
            }
        },
    );
    let uiw = Rc::downgrade(&ui);
    ui.page.connect_shown(move |_| {
        if let Some(ui) = uiw.upgrade() {
            ui.video.grab_focus();
        }
    });
    ui
}

fn landscape(win: &Window) -> bool {
    let (w, h) = (win.widget().width(), win.widget().height());
    w > 0 && h > 0 && w as f64 > h as f64 * 1.15
}

/// Full screen when asked for or when the phone is sideways: no details, no rounded frame.
fn layout(win: &Window, ui: &Ui) {
    let full = ui.fullscreen.get() || landscape(win);
    ui.details.set_visible(!full);
    ui.frame.set_vexpand(full);
    if full {
        ui.frame.set_size_request(-1, -1);
    } else {
        let w = win.widget().width().max(320).min(900);
        ui.frame.set_size_request(-1, w * 9 / 16);
    }
    if full {
        ui.root.add_css_class("player-full");
    } else {
        ui.root.remove_css_class("player-full");
    }
    ui.full.set_icon_name(if full { "view-restore-symbolic" } else { "view-fullscreen-symbolic" });
}

fn set_fullscreen(win: &Window, ui: &Ui, on: bool) {
    ui.fullscreen.set(on);
    if on {
        win.widget().fullscreen();
    } else {
        win.widget().unfullscreen();
    }
    layout(win, ui);
}

fn show_controls(ui: &Ui, on: bool) {
    ui.shown.set(on);
    ui.shown_at.set(now_ms());
    ui.controls.set_opacity(if on { 1.0 } else { 0.0 });
    ui.controls.set_can_target(on);
}

fn show_hint(hint: &gtk::Label, text: &str) {
    hint.set_label(text);
    hint.set_visible(true);
    let stamp = now_ms();
    unsafe { hint.set_data("hint-at", stamp) };
    let h = hint.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(900), move || {
        if unsafe { h.data::<i64>("hint-at").map(|v| *v.as_ref()) } == Some(stamp) {
            h.set_visible(false);
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn wire(win: &Window, p: &Rc<Player>, ui: &Rc<Ui>, down: gtk::Button, cc: gtk::Button, gear: gtk::Button, retry: gtk::Button) {
    let pw = Rc::downgrade(p);
    let with = move |f: fn(&Rc<Player>)| {
        let pw = pw.clone();
        move |_: &gtk::Button| {
            if let Some(p) = pw.upgrade() {
                f(&p)
            }
        }
    };
    ui.play.connect_clicked(with(|p| p.toggle_play()));
    ui.prev.connect_clicked(with(|p| p.previous()));
    ui.next.connect_clicked(with(|p| p.next()));
    retry.connect_clicked(with(|p| p.retry()));
    let w = win.clone();
    ui.bot_help.connect_clicked(move |_| {
        crate::ui::widgets::text_dialog(
            &w,
            t("YouTube's robot check"),
            t("YouTube judges the internet address you come from, and often turns away the addresses of VPNs and data centres. TubeCtrl has already tried every player client and a fresh visitor ID.\n\nWhat helps:\n• Signed in? Turn on \"Fetch videos with my account\" in Settings › YouTube connection: YouTube rarely asks an account for this check.\n• Turn off your VPN, or switch it to another server, and tap Try again.\n• Try again later, or on another network (Wi-Fi instead of mobile data, or the other way round).\n• In Settings › YouTube connection: pick another player client or set a fallback instance.\n\nBeing signed in alone doesn't lift this check: unless that switch is on, videos are fetched without your account."),
        );
    });
    let (w, pw) = (win.clone(), Rc::downgrade(p));
    ui.bot_account.connect_clicked(move |_| {
        let pw = pw.clone();
        crate::ui::widgets::confirm(
            &w,
            t("Fetch videos with your account?"),
            Some(t("TubeCtrl then asks YouTube for videos as you. That gets around the robot check, and YouTube sees which videos you play, as in its own app.\n\nYouTube doesn't allow unofficial apps: in rare cases it restricts an account that uses one.\n\nYou can turn this off in Settings › YouTube connection.")),
            t("Turn on"),
            false,
            move || {
                crate::data::prefs::update(|p| p.account_fetch = true);
                if let Some(p) = pw.upgrade() {
                    p.retry();
                }
            },
        );
    });
    ui.skip.connect_clicked(with(|p| p.skip_offer()));
    ui.undo.connect_clicked(with(|p| p.undo_skip()));
    let w = win.clone();
    down.connect_clicked(move |_| {
        w.widget().unfullscreen();
        w.pop();
    });
    let (w, pw) = (win.clone(), Rc::downgrade(p));
    gear.connect_clicked(move |_| {
        if let Some(p) = pw.upgrade() {
            settings_sheet(&w, &p);
        }
    });
    let (w, pw) = (win.clone(), Rc::downgrade(p));
    cc.connect_clicked(move |_| {
        if let Some(p) = pw.upgrade() {
            captions_sheet(&w, &p);
        }
    });
    let (w, uiw) = (win.clone(), Rc::downgrade(ui));
    ui.full.connect_clicked(move |_| {
        if let Some(ui) = uiw.upgrade() {
            let on = !(ui.fullscreen.get() || landscape(&w));
            set_fullscreen(&w, &ui, on);
        }
    });
    // Every button keeps the controls up a little longer.
    for b in [&ui.play, &ui.prev, &ui.next, &ui.full] {
        let uiw = Rc::downgrade(ui);
        b.connect_clicked(move |_| {
            if let Some(ui) = uiw.upgrade() {
                show_controls(&ui, true);
            }
        });
    }
    // The seek bar: moving it shows the time; letting go seeks.
    {
        let (scrub, upd, time) = (ui.scrub.clone(), ui.updating.clone(), ui.time.clone());
        let uiw = Rc::downgrade(ui);
        ui.seek.connect_value_changed(move |s| {
            if upd.get() {
                return;
            }
            let ms = s.value() as i64;
            scrub.set(Some(ms));
            time.set_label(&fmt::clock(ms));
            if let Some(ui) = uiw.upgrade() {
                show_controls(&ui, true);
            }
        });
        let (pw, scrub) = (Rc::downgrade(p), ui.scrub.clone());
        super::bar::when_let_go(&ui.seek, move || {
            if let (Some(p), Some(ms)) = (pw.upgrade(), scrub.take()) {
                p.seek_to(ms);
            }
        });
    }
    // SponsorBlock segments and chapter marks on the seek bar.
    {
        let pw = Rc::downgrade(p);
        ui.marks.set_draw_func(move |_, cr, w, h| {
            let Some(p) = pw.upgrade() else { return };
            let dur = p.state().duration_ms.max(1) as f64;
            let pr = prefs::load();
            if pr.sb_enabled && pr.sb_markers {
                for s in p.segments.borrow().iter() {
                    if s.action == "full" || pr.sb_action(&s.category) == "off" {
                        continue;
                    }
                    let c = crate::ext::sponsorblock::color(&s.category);
                    cr.set_source_rgb(((c >> 16) & 0xFF) as f64 / 255.0, ((c >> 8) & 0xFF) as f64 / 255.0, (c & 0xFF) as f64 / 255.0);
                    let x0 = s.start_ms as f64 / dur * w as f64;
                    let x1 = if s.action == "poi" { x0 + 3.0 } else { (s.end_ms as f64 / dur * w as f64).max(x0 + 2.0) };
                    cr.rectangle(x0, 0.0, x1 - x0, h as f64);
                    let _ = cr.fill();
                }
            }
            // Chapter gaps.
            if let Some(wi) = p.watch.borrow().as_ref() {
                cr.set_source_rgba(0.0, 0.0, 0.0, 0.9);
                for c in wi.chapters.iter().skip(1) {
                    let x = c.start_ms as f64 / dur * w as f64;
                    cr.rectangle(x - 1.0, 0.0, 2.0, h as f64);
                    let _ = cr.fill();
                }
            }
        });
    }
    // Taps: one shows or hides the controls, two on a side skip.
    let tap = gtk::GestureClick::new();
    {
        let (pw, uiw) = (Rc::downgrade(p), Rc::downgrade(ui));
        tap.connect_released(move |g, n, x, _| {
            let (Some(p), Some(ui)) = (pw.upgrade(), uiw.upgrade()) else { return };
            let w = ui.video.width() as f64;
            if n == 2 && (x < w * 0.4 || x > w * 0.6) && !p.is_live() {
                let fwd = x > w * 0.6;
                let step = prefs::load().seek_step_seconds.max(1) as i64;
                p.seek_by(if fwd { step * 1000 } else { -step * 1000 });
                show_hint(&ui.hint, &f(if fwd { "+{a0}s" } else { "−{a0}s" }, &[("a0", &step)]));
                g.set_state(gtk::EventSequenceState::Claimed);
                return;
            }
            if n == 1 {
                show_controls(&ui, !ui.shown.get());
            }
        });
    }
    ui.video.add_controller(tap);
    // Dragging sideways seeks (a full width is three minutes).
    let drag = gtk::GestureDrag::new();
    let mode = Rc::new(Cell::new(0u8));
    let start_pos = Rc::new(Cell::new(0i64));
    let target = Rc::new(Cell::new(None::<i64>));
    {
        let (pw, mode, start_pos) = (Rc::downgrade(p), mode.clone(), start_pos.clone());
        drag.connect_drag_begin(move |_, _, _| {
            mode.set(0);
            if let Some(p) = pw.upgrade() {
                start_pos.set(p.state().position_ms);
            }
        });
    }
    {
        let (pw, uiw, mode, start_pos, target) = (Rc::downgrade(p), Rc::downgrade(ui), mode.clone(), start_pos.clone(), target.clone());
        drag.connect_drag_update(move |g, dx, dy| {
            if !prefs::load().gestures {
                return;
            }
            let (Some(p), Some(ui)) = (pw.upgrade(), uiw.upgrade()) else { return };
            if mode.get() == 0 {
                let sideways = |g: &gtk::GestureDrag| dx.abs() > 24.0 && dx.abs() > dy.abs() && !(dx > 0.0 && aside::from_edge(g));
                if !p.is_live() && (aside::right(g, dx, dy) || sideways(g)) {
                    mode.set(1);
                    g.set_state(gtk::EventSequenceState::Claimed);
                } else if dy > 60.0 && dy.abs() > dx.abs() * 2.0 {
                    // A swipe down: minimise (or leave full screen), like YouTube.
                    mode.set(2);
                    g.set_state(gtk::EventSequenceState::Claimed);
                } else if dy < -60.0 && dy.abs() > dx.abs() * 2.0 {
                    // A swipe up: full screen.
                    mode.set(3);
                    g.set_state(gtk::EventSequenceState::Claimed);
                } else {
                    return;
                }
            }
            if mode.get() == 1 {
                let dur = p.state().duration_ms;
                if dur <= 0 {
                    return;
                }
                let w = ui.video.width().max(1) as f64;
                let delta = (dx / w * 180_000.0) as i64;
                let to = (start_pos.get() + delta).clamp(0, dur);
                target.set(Some(to));
                let d = delta / 1000;
                show_hint(&ui.hint, &f(if d >= 0 { "+{a0}s  to {a1}" } else { "−{a0}s  to {a1}" }, &[("a0", &d.abs()), ("a1", &fmt::clock(to))]));
            }
        });
    }
    {
        let (pw, target, mode, w) = (Rc::downgrade(p), target.clone(), mode.clone(), win.clone());
        let uiw = Rc::downgrade(ui);
        drag.connect_drag_end(move |_, _, _| {
            if mode.get() == 2 || mode.get() == 3 {
                let Some(ui) = uiw.upgrade() else { return };
                let full = ui.fullscreen.get() || landscape(&w);
                match (mode.get(), full) {
                    (2, true) => set_fullscreen(&w, &ui, false),
                    (2, false) => {
                        w.widget().unfullscreen();
                        w.pop();
                    }
                    (3, false) => set_fullscreen(&w, &ui, true),
                    _ => {}
                }
                return;
            }
            if let (Some(p), Some(to)) = (pw.upgrade(), target.take()) {
                p.seek_to(to);
            }
        });
    }
    ui.video.add_controller(drag);
    // Keyboard: space/k plays and pauses, arrows/j/l skip, f full screen, Escape leaves it.
    let keys = gtk::EventControllerKey::new();
    {
        let (pw, uiw, w) = (Rc::downgrade(p), Rc::downgrade(ui), win.clone());
        keys.connect_key_pressed(move |_, k, _, _| {
            let (Some(p), Some(ui)) = (pw.upgrade(), uiw.upgrade()) else { return glib::Propagation::Proceed };
            show_controls(&ui, true);
            let step = prefs::load().seek_step_seconds.max(1) as i64 * 1000;
            match k {
                gdk::Key::space | gdk::Key::k => p.toggle_play(),
                gdk::Key::Left | gdk::Key::j => p.seek_by(-step),
                gdk::Key::Right | gdk::Key::l => p.seek_by(step),
                gdk::Key::f => set_fullscreen(&w, &ui, !ui.fullscreen.get()),
                gdk::Key::Escape if ui.fullscreen.get() => set_fullscreen(&w, &ui, false),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
    }
    ui.root.add_controller(keys);
    let _ = cards::Ctx::Plain;
}

/// Brings the screen up to date (called on every change and four times a second).
fn refresh(ui: &Rc<Ui>, p: &Rc<Player>) {
    // Sideways (or full screen): only the video.
    let full = ui.fullscreen.get() || landscape(&p.win);
    if full == ui.details.is_visible() {
        layout(&p.win, ui);
    }
    let st = p.state();
    // The engine may have been replaced (the watchdog): show the new one's picture.
    let paintable = p.engine().paintable();
    if ui.picture.paintable().as_ref() != Some(&paintable) {
        ui.picture.set_paintable(Some(&paintable));
    }
    let v = p.video.borrow().clone();
    let audio_only = p.audio_only.get() && !p.is_live();
    ui.art.set_visible(audio_only);
    ui.picture.set_visible(!audio_only);
    if audio_only {
        if let Some(v) = &v {
            let chain = v.thumb_chain(1280, false);
            if unsafe { ui.art.data::<String>("tubectrl-url").map(|u| u.as_ref().clone()) } != chain.first().cloned() {
                images::load_chain(&ui.art, chain);
            }
        }
    }
    let playing = st.play_when_ready && !st.ended;
    ui.play.set_icon_name(if st.ended { "view-refresh-symbolic" } else if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    ui.next.set_sensitive(p.has_next());
    let live = p.is_live();
    ui.live.set_visible(live);
    ui.seek.set_sensitive(!live);
    let loading = p.loading.get() || (st.buffering && p.error.borrow().is_none());
    ui.spinner.set_visible(loading);
    // Time and seek bar (not while you're dragging it).
    if ui.scrub.get().is_none() {
        ui.updating.set(true);
        let dur = st.duration_ms.max(0);
        ui.seek.set_range(0.0, dur.max(1) as f64);
        ui.seek.set_value(st.position_ms as f64);
        ui.updating.set(false);
        ui.time.set_label(&if live { t("Live").to_string() } else { format!("{} / {}", fmt::clock(st.position_ms), fmt::clock(dur)) });
    }
    ui.marks.queue_draw();
    // Controls hide after 3 s while playing.
    if ui.shown.get() && playing && !loading && now_ms() - ui.shown_at.get() > 3500 && ui.scrub.get().is_none() {
        show_controls(ui, false);
    }
    if !playing && !ui.shown.get() {
        show_controls(ui, true);
    }
    // Captions.
    let cap = p.caption_text.borrow().clone();
    ui.caption.set_visible(!cap.is_empty());
    if ui.caption.label() != cap {
        ui.caption.set_label(&cap);
        let size = prefs::load().caption_size.max(50);
        ui.caption.set_attributes(Some(&{
            let a = gtk::pango::AttrList::new();
            a.insert(gtk::pango::AttrFloat::new_scale(size as f64 / 100.0));
            a
        }));
    }
    // SponsorBlock: skip button and notices.
    match p.offer.borrow().as_ref() {
        Some(s) => {
            ui.skip.set_label(&if s.action == "poi" { t("Jump to highlight").to_string() } else { f("Skip {a0}", &[("a0", &super::category_name(&s.category))]) });
            ui.skip.set_visible(true);
        }
        None => ui.skip.set_visible(false),
    }
    match p.notice.borrow().as_ref() {
        Some(n) => {
            ui.notice_text.set_label(&n.text);
            ui.undo.set_visible(n.undo.is_some());
            ui.notice.set_visible(true);
        }
        None => ui.notice.set_visible(false),
    }
    match p.error.borrow().as_ref() {
        Some(e) => {
            ui.error_text.set_label(e);
            let bot = p.error_bot_check.get();
            ui.bot_help.set_visible(bot);
            // Signed in, and videos aren't fetched with the account yet: offered here, with what it means.
            ui.bot_account.set_visible(bot && crate::data::account::signed_in() && !crate::data::prefs::load().account_fetch && crate::yt::sandbox::supported());
            ui.error.set_visible(true);
        }
        None => ui.error.set_visible(false),
    }
    // The details: rebuilt only when what they show changed.
    let key = format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        v.as_ref().map(|v| v.id.as_str()).unwrap_or(""),
        v.as_ref().map(|v| v.title.len()).unwrap_or(0),
        p.watch.borrow().is_some(),
        p.watch_failed.get(),
        p.votes.borrow().is_some(),
        p.queue.borrow().len(),
        p.index.get(),
        p.autoplay.get()
    );
    if *ui.details_key.borrow() != key {
        ui.details_key.replace(key);
        fill_details(ui, p);
    }
}

fn action_chip(icon: &str, label: &str) -> gtk::Button {
    let c = adw::ButtonContent::builder().icon_name(icon).label(label).build();
    gtk::Button::builder().child(&c).css_classes(["action-chip"]).build()
}

/// Description text as Pango markup with links and clickable times.
fn description_markup(desc: &str) -> String {
    let mut out = String::new();
    for (li, line) in desc.lines().enumerate() {
        if li > 0 {
            out.push('\n');
        }
        let mut first = true;
        for word in line.split(' ') {
            if !first {
                out.push(' ');
            }
            first = false;
            let w = word.trim_end_matches(['.', ',', ')', ';']);
            let rest = &word[w.len()..];
            if w.starts_with("http://") || w.starts_with("https://") {
                out.push_str(&format!("<a href=\"{}\">{}</a>{}", glib::markup_escape_text(w), glib::markup_escape_text(w), glib::markup_escape_text(rest)));
            } else if w.contains(':') && w.chars().all(|c| c.is_ascii_digit() || c == ':') && crate::yt::text::parse_clock(w).is_some() {
                let secs = crate::yt::text::parse_clock(w).unwrap_or(0);
                out.push_str(&format!("<a href=\"tubectrl-time:{secs}\">{}</a>{}", glib::markup_escape_text(w), glib::markup_escape_text(rest)));
            } else if w.starts_with('#') && w.len() > 1 {
                out.push_str(&format!("<a href=\"tubectrl-search:{}\">{}</a>{}", glib::markup_escape_text(w), glib::markup_escape_text(w), glib::markup_escape_text(rest)));
            } else {
                out.push_str(&glib::markup_escape_text(word));
            }
        }
    }
    out
}

fn fill_details(ui: &Rc<Ui>, p: &Rc<Player>) {
    let body = &ui.details_body;
    // The same video drawn again stays where it is; another one starts at its title.
    let id = p.video.borrow().as_ref().map(|v| v.id.clone()).unwrap_or_default();
    if ui.details_id.replace(id.clone()) == id {
        widgets::stay(body);
    } else if let Some(sc) = body.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() {
        sc.vadjustment().set_value(0.0);
    }
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let win = p.win.clone();
    let Some(v) = p.video.borrow().clone() else { return };
    let watch = p.watch.borrow().clone();
    let pad = gtk::Box::new(gtk::Orientation::Vertical, 10);
    pad.set_margin_start(20);
    pad.set_margin_end(20);
    pad.set_margin_top(14);
    let Some(Told { title, meta, .. }) = told(p) else { return };
    // Title and "views · date …more": a tap opens the description sheet (YouTube's layout; the
    // labels aren't selectable, so a swipe that starts on them scrolls the page).
    let head = gtk::Box::new(gtk::Orientation::Vertical, 4);
    let title_l = gtk::Label::builder().label(&title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).width_chars(1).css_classes(["watch-title"]).build();
    head.append(&title_l);
    let meta_markup = format!("{}  <b>{}</b>", glib::markup_escape_text(&meta), glib::markup_escape_text(t("...more")));
    head.append(&gtk::Label::builder().label(meta_markup).use_markup(true).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).width_chars(1).css_classes(["card-subtitle"]).build());
    let head_b = gtk::Button::builder().child(&head).css_classes(["card-button", "watch-head"]).build();
    {
        let (w, pw) = (win.clone(), Rc::downgrade(p));
        head_b.connect_clicked(move |_| {
            if let Some(p) = pw.upgrade() {
                description_sheet(&w, &p);
            }
        });
    }
    pad.append(&head_b);
    // Actions.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let votes = p.votes.borrow().clone();
    let ryd = prefs::load().ryd_enabled;
    let like_pill = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    like_pill.add_css_class("like-pill");
    let signed = crate::data::account::signed_in();
    let side = |icon: &str, tip: &str| {
        let bx = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bx.append(&gtk::Image::from_icon_name(icon));
        let l = gtk::Label::new(None);
        bx.append(&l);
        (gtk::Button::builder().child(&bx).tooltip_text(tip).css_classes(["flat", "like-side"]).build(), l)
    };
    let (like, likes) = side("tube-like-symbolic", if signed { t("Like") } else { t("Likes") });
    like_pill.append(&like);
    let (dislike, dislikes) = side("tube-dislike-symbolic", t("Dislikes, estimated by Return YouTube Dislike"));
    if ryd || signed {
        like_pill.append(&gtk::Separator::new(gtk::Orientation::Vertical));
        like_pill.append(&dislike);
    }
    let words = watch.as_ref().map(|w| w.likes_text.clone()).unwrap_or_default();
    let counts = rating::Counts {
        likes: votes.as_ref().map(|r| r.likes).or_else(|| rating::exact(&words)),
        dislikes: votes.as_ref().filter(|_| ryd).map(|r| r.dislikes),
        no_likes: if words.is_empty() { t("Like").to_string() } else { words },
        no_dislikes: String::new(),
    };
    if ryd {
        // Room for a number ("100K", "100 Tsd.") from the start: nothing moves when it comes, and nothing stands there when none does.
        dislikes.set_width_chars(fmt::compact(100_000).chars().filter(|c| c.is_alphanumeric()).count() as i32);
        dislikes.set_xalign(0.0);
    }
    rating::wire(&win, &v.id, rating::Buttons { like, likes, dislike, dislikes }, counts);
    actions.append(&like_pill);
    let share = action_chip("send-to-symbolic", t("Share"));
    let (w, url, ti) = (win.clone(), v.watch_url(), v.title.clone());
    let pw = Rc::downgrade(p);
    share.connect_clicked(move |_| {
        // With the current time when past the start.
        let pos = pw.upgrade().map(|p| p.state().position_ms / 1000).unwrap_or(0);
        let u = if pos > 5 { format!("https://youtu.be/{}?t={pos}", url.rsplit('=').next().unwrap_or("")) } else { url.clone() };
        crate::ui::menus::share(&w, &u, &ti);
    });
    actions.append(&share);
    let in_wl = library::in_watch_later(&v.id);
    let save = action_chip(if in_wl { "object-select-symbolic" } else { "preferences-system-time-symbolic" }, t("Watch later"));
    let (w, vv) = (win.clone(), v.clone());
    save.connect_clicked(move |b| {
        // Signed in: your account's Watch later.
        if crate::data::account::signed_in() {
            let (w2, id) = (w.clone(), vv.id.clone());
            crate::rt::spawn_local(async move {
                match crate::rt::run(async move { crate::yt::me::add_to_playlist("WL", &id, true).await }).await {
                    Ok(()) => w2.toast(t("Saved to Watch later")),
                    Err(e) => w2.toast(&crate::ui::util::humanize(&e)),
                }
            });
            let _ = b;
            return;
        }
        let added = library::toggle_watch_later(&vv);
        if let Some(c) = b.child().and_downcast::<adw::ButtonContent>() {
            c.set_icon_name(if added { "object-select-symbolic" } else { "preferences-system-time-symbolic" });
        }
        let w = w.clone();
        crate::data::library::when_saved(move || w.toast(if added { t("Saved to Watch later") } else { t("Removed from Watch later") }));
    });
    actions.append(&save);
    let add = action_chip("list-add-symbolic", t("Save"));
    let (w, vv) = (win.clone(), v.clone());
    add.connect_clicked(move |_| crate::ui::menus::add_to_playlist(&w, &vv));
    actions.append(&add);
    let audio = action_chip("audio-headphones-symbolic", t("Audio only"));
    if p.audio_only.get() {
        audio.add_css_class("active");
    }
    let pw = Rc::downgrade(p);
    audio.connect_clicked(move |_| {
        if let Some(p) = pw.upgrade() {
            p.set_audio_only(!p.audio_only.get());
            p.changed();
        }
    });
    actions.append(&audio);
    let web = action_chip("web-browser-symbolic", t("Open on youtube.com"));
    let (w, url) = (win.clone(), v.watch_url());
    web.connect_clicked(move |_| widgets::open_url(&w, &url));
    actions.append(&web);
    pad.append(&widgets::hrail(&actions));
    // The channel.
    let (cid, cname) = (watch.as_ref().map(|w| w.channel_id.clone()).filter(|c| !c.is_empty()).unwrap_or(v.channel_id.clone()), watch.as_ref().map(|w| w.channel.clone()).filter(|c| !c.is_empty()).unwrap_or(v.channel.clone()));
    if !cid.is_empty() {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let avatar = watch.as_ref().and_then(|w| w.channel_avatar.clone()).or(v.channel_avatar.clone());
        row.append(&images::avatar(avatar.as_deref(), &cname, 40));
        let txt = gtk::Box::new(gtk::Orientation::Vertical, 0);
        txt.set_hexpand(true);
        txt.set_valign(gtk::Align::Center);
        txt.append(&gtk::Label::builder().label(&cname).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["row-title"]).build());
        if let Some(s) = watch.as_ref().map(|w| w.subscribers.clone()).filter(|s| !s.is_empty()) {
            txt.append(&gtk::Label::builder().label(s).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["card-subtitle"]).build());
        }
        row.append(&txt);
        let chb = gtk::Button::builder().child(&row).css_classes(["card-button"]).hexpand(true).build();
        let (w, id) = (win.clone(), cid.clone());
        chb.connect_clicked(move |_| crate::ui::channel::open(&w, &id));
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(&chb);
        // (In large text the button has a line of its own: beside it the channel's name had a few letters a line.)
        let sub = cards::subscribe_button(&cid, &cname, avatar, true);
        if cards::large_text() {
            sub.set_halign(gtk::Align::Start);
            sub.set_margin_start(52);
            pad.append(&line);
            pad.append(&sub);
        } else {
            line.append(&sub);
            pad.append(&line);
        }
    }
    // Comments. While the page loads the card is there already, so that what's below doesn't move then.
    let comments_card = |label: &str| {
        let b = gtk::Button::builder().css_classes(["comments-card"]).build();
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        row.append(&gtk::Image::from_icon_name("chat-message-new-symbolic"));
        row.append(&gtk::Label::builder().label(label).xalign(0.0).hexpand(true).css_classes(["row-title"]).build());
        row.append(&gtk::Image::from_icon_name("go-next-symbolic"));
        b.set_child(Some(&row));
        b
    };
    if watch.is_none() && !p.watch_failed.get() && p.mode.get() == Mode::Video {
        let b = comments_card(t("Comments"));
        b.set_sensitive(false);
        pad.append(&b);
    }
    if let Some(w) = watch.as_ref() {
        if let Some(tok) = &w.comments_token {
            let label = if w.comment_count.is_empty() { t("Comments").to_string() } else { f("Comments {a0}", &[("a0", &w.comment_count)]) };
            let b = comments_card(&label);
            let (win2, tok, count) = (win.clone(), tok.clone(), w.comment_count.clone());
            b.connect_clicked(move |_| crate::ui::comments::open(&win2, &tok, &count));
            pad.append(&b);
        }
    }
    body.append(&pad);
    // The queue (more than this one video).
    let queue = p.queue.borrow().clone();
    // (Nothing after the one playing: no section; the queue may also have shrunk meanwhile.)
    if queue.len() > 1 && p.index.get() + 1 < queue.len() && p.mode.get() == Mode::Video {
        let head = widgets::label(&f("Queue · {a0}/{a1}", &[("a0", &(p.index.get() + 1)), ("a1", &queue.len())]));
        head.set_margin_start(20);
        head.set_margin_top(18);
        head.set_margin_bottom(8);
        body.append(&head);
        let rest: Vec<_> = queue.iter().enumerate().skip(p.index.get() + 1).take(30).collect();
        let vids: Vec<_> = rest.iter().map(|(_, v)| (*v).clone()).collect();
        let idx: Vec<usize> = rest.iter().map(|(i, _)| *i).collect();
        let l = cards::video_list(&win, &vids, false, move |i| Ctx::Queue(idx.get(i).copied().unwrap_or(0)));
        l.set_margin_start(20);
        l.set_margin_end(20);
        body.append(&l);
    }
    // Related videos, with Autoplay.
    if let Some(w) = watch.as_ref() {
        if !w.related.is_empty() {
            let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            head.set_margin_start(20);
            head.set_margin_end(20);
            head.set_margin_top(18);
            head.set_margin_bottom(8);
            head.append(&gtk::Label::builder().label(t("Up next")).xalign(0.0).hexpand(true).css_classes(["section-title"]).build());
            // (Large text: the switch and its name on a line of their own.)
            let auto = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            auto.append(&gtk::Label::builder().label(t("Autoplay")).xalign(0.0).hexpand(true).css_classes(["dim-label"]).build());
            let sw = gtk::Switch::builder().active(p.autoplay.get()).valign(gtk::Align::Center).build();
            let pw = Rc::downgrade(p);
            sw.connect_active_notify(move |s| {
                if let Some(p) = pw.upgrade() {
                    p.autoplay.set(s.is_active());
                    widgets::haptic(crate::haptic::TOUCH);
                }
            });
            auto.append(&sw);
            head.append(&auto);
            crate::ui::fit::row(&head);
            body.append(&head);
            let rel: Vec<_> = w.related.iter().filter(|r| cards::keep(&crate::yt::models::Item::Video((*r).clone()))).cloned().collect();
            let l = cards::video_list(&win, &rel, false, |_| Ctx::Plain);
            l.set_margin_start(20);
            l.set_margin_end(20);
            body.append(&l);
            // More of them for as long as YouTube has more: "Show more" (and "Retry" when it failed).
            if let Some(token) = w.related_more.clone() {
                related_more(&win, &body, &l, token, rel.iter().map(|v| v.id.clone()).collect());
            }
        }
    }
}

/// "Show more" under the related videos: the next page each time, until YouTube gives no token.
fn related_more(win: &Window, body: &gtk::Box, list: &gtk::Box, token: String, ids: std::collections::HashSet<String>) {
    let b = gtk::Button::builder().label(t("Show more")).css_classes(["pill"]).halign(gtk::Align::Center).margin_top(14).build();
    let seen = Rc::new(RefCell::new(crate::yt::paging::Seen { ids, tokens: Default::default() }));
    let next = Rc::new(RefCell::new(Some(token)));
    let (win, list) = (win.clone(), list.clone());
    b.connect_clicked(move |b| {
        let Some(token) = next.borrow_mut().take() else { return };
        b.set_sensitive(false);
        let (b, win, list, seen, next) = (b.clone(), win.clone(), list.clone(), seen.clone(), next.clone());
        crate::rt::spawn_local(async move {
            use crate::yt::paging::{self, Status};
            let mut s = seen.take();
            let r = paging::more(token, &mut s, cards::keep, || true, |t| crate::rt::run(async move { crate::yt::watch::more_related(&t).await })).await;
            seen.replace(s);
            let videos: Vec<_> = r.items.iter().filter(|i| cards::keep(i)).filter_map(|i| if let crate::yt::models::Item::Video(v) = i { (!v.short).then(|| v.clone()) } else { None }).collect();
            for v in &videos {
                list.append(&cards::video_row(&win, v, &Ctx::Plain));
            }
            cards::dearrow(&videos);
            next.replace(r.next);
            b.set_sensitive(true);
            match r.status {
                Status::End => b.set_visible(false),
                Status::Error(e) => {
                    b.set_label(t("Retry"));
                    win.toast(&crate::ui::util::humanize(&e));
                }
                _ => b.set_label(t("Show more")),
            }
        });
    });
    body.append(&b);
}

/// What the description sheet says of the video that plays.
#[derive(Clone, PartialEq)]
struct Told {
    title: String,
    /// "views · date"
    meta: String,
    desc: String,
    chapters: Vec<crate::yt::models::Chapter>,
    /// In Shorts: the channel's ID and name (the watch page has it below).
    channel: Option<(String, String)>,
}

fn told(p: &Rc<Player>) -> Option<Told> {
    let v = p.video.borrow().clone()?;
    let (watch, streams) = (p.watch.borrow(), p.streams.borrow());
    let (watch, streams) = (watch.as_ref(), streams.as_ref());
    // Title (DeArrow's when on; YouTube's own a tap away).
    let mut title = v.title.clone();
    if prefs::load().dearrow_titles {
        if let Some(t2) = crate::ext::dearrow::cached(&v.id).and_then(|b| b.title) {
            title = t2;
        }
    }
    if title.is_empty() {
        title = watch.map(|w| w.title.clone()).unwrap_or_default();
    }
    let mut meta: Vec<String> = vec![];
    let views = watch.and_then(|w| w.views).or(streams.and_then(|s| s.views)).or(v.views).filter(|n| *n > 0);
    if let Some(n) = views {
        meta.push(if v.live { fmt::watching(n) } else { fmt::views(n) });
    }
    if let Some(d) = watch.map(|w| w.date.clone()).filter(|d| !d.is_empty()) {
        meta.push(d);
    } else {
        let age = fmt::published(&v);
        if !age.is_empty() {
            meta.push(age);
        }
    }
    let desc = streams.map(|s| s.description.clone()).filter(|d| !d.is_empty()).or_else(|| watch.map(|w| w.description.clone())).unwrap_or_default();
    let mut chapters = watch.map(|w| w.chapters.clone()).unwrap_or_default();
    if chapters.is_empty() {
        chapters = crate::yt::watch::chapters_from_description(&desc);
    }
    let channel = (p.mode.get() == Mode::Short && !v.channel_id.is_empty() && !v.channel.is_empty()).then_some((v.channel_id, v.channel));
    Some(Told { title, meta: meta.join(" · "), desc, chapters, channel })
}

/// The first link takes the cursor when a sheet opens: that must not scroll a long text to somewhere halfway.
fn stays_at_top(content: &gtk::Box) {
    let Some(v) = content.parent().and_downcast::<gtk::Viewport>() else { return };
    v.set_scroll_to_focus(false);
    let v = v.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
        if let Some(v) = v.upgrade() {
            v.set_scroll_to_focus(true);
        }
    });
}

/// The description sheet (YouTube's "...more"): title, views and date, the whole description with
/// clickable links, times and hashtags, and the chapters (a tap seeks there). What comes in while it's open is added.
pub fn description_sheet(win: &Window, p: &Rc<Player>) {
    let Some(first) = told(p) else { return };
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    let id = p.video.borrow().as_ref().map(|v| v.id.clone()).unwrap_or_default();
    fill_description(win, p, &content, &first, &id);
    let shown = RefCell::new(first);
    let (w, pw, c) = (win.clone(), Rc::downgrade(p), content.downgrade());
    p.listen(&content, move || {
        let (Some(p), Some(c)) = (pw.upgrade(), c.upgrade()) else { return };
        if p.video.borrow().as_ref().map(|v| &v.id) != Some(&id) {
            return;
        }
        let Some(now) = told(&p).filter(|n| *shown.borrow() != *n) else { return };
        let had = c.focus_child().is_some();
        fill_description(&w, &p, &c, &now, &id);
        shown.replace(now);
        // (The cursor stays in the sheet: without it, Escape and Back wouldn't close it.)
        if had {
            stays_at_top(&c);
            c.child_focus(gtk::DirectionType::TabForward);
        }
    });
    sheet(win, t("Description"), &content);
    stays_at_top(&content);
    p.ask_watch();
}

fn fill_description(win: &Window, p: &Rc<Player>, content: &gtk::Box, told: &Told, id: &str) {
    while let Some(c) = content.first_child() {
        content.remove(&c);
    }
    // (By the time of the tap another video may play.)
    let seek = {
        let (pw, id) = (Rc::downgrade(p), id.to_string());
        move |ms: i64| {
            if let Some(p) = pw.upgrade().filter(|p| p.video.borrow().as_ref().map(|v| &v.id) == Some(&id)) {
                p.seek_to(ms);
            }
        }
    };
    fn close(w: &impl IsA<gtk::Widget>) {
        if let Some(d) = w.ancestor(adw::Dialog::static_type()).and_downcast::<adw::Dialog>() {
            d.close();
        }
    }
    content.append(&gtk::Label::builder().label(&told.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).width_chars(1).css_classes(["watch-title"]).build());
    if let Some((id, name)) = &told.channel {
        let l = gtk::Label::builder().label(name).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).width_chars(1).css_classes(["row-title"]).build();
        let b = gtk::Button::builder().child(&l).css_classes(["card-button", "sheet-channel"]).build();
        let (w, id) = (win.clone(), id.clone());
        b.connect_clicked(move |b| {
            close(b);
            crate::ui::channel::open(&w, &id);
        });
        content.append(&b);
    }
    if !told.meta.is_empty() {
        content.append(&gtk::Label::builder().label(&told.meta).xalign(0.0).wrap(true).width_chars(1).css_classes(["card-subtitle"]).build());
    }
    if !told.desc.is_empty() {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.add_css_class("ctrl-card");
        let l = gtk::Label::builder().use_markup(true).label(description_markup(&told.desc)).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).width_chars(1).build();
        let (w, seek) = (win.clone(), seek.clone());
        l.connect_activate_link(move |l, uri| {
            if let Some(s) = uri.strip_prefix("tubectrl-time:") {
                if let Ok(secs) = s.parse::<i64>() {
                    seek(secs * 1000);
                }
                close(l);
            } else if let Some(q) = uri.strip_prefix("tubectrl-search:") {
                close(l);
                crate::ui::search::open(&w, Some(q));
            } else if crate::yt::links::parse(uri).is_some() {
                close(l);
                crate::ui::open_link(&w, uri);
            } else {
                widgets::open_url(&w, uri);
            }
            glib::Propagation::Stop
        });
        crate::ui::links::free(&l);
        card.append(&l);
        content.append(&card);
    }
    if !told.chapters.is_empty() {
        content.append(&widgets::label(t("Chapters")));
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        for c in &told.chapters {
            let r = adw::ActionRow::builder().title(glib::markup_escape_text(&c.title)).activatable(true).build();
            r.add_prefix(&gtk::Label::builder().label(fmt::clock(c.start_ms)).css_classes(["accent-text", "numeric"]).build());
            let (seek, ms) = (seek.clone(), c.start_ms);
            r.connect_activated(move |r| {
                seek(ms);
                close(r);
            });
            list.append(&r);
        }
        content.append(&list);
    }
}

fn sheet(win: &Window, title: &str, content: &gtk::Box) -> adw::Dialog {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_margin_bottom(18);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(620).child(content).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::sheet_bar(title));
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
    d
}

fn check_list(items: Vec<(String, bool, Box<dyn Fn()>)>, dialog: Rc<RefCell<Option<adw::Dialog>>>) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    for (label, on, act) in items {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&label)).activatable(true).build();
        if on {
            r.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
            r.add_css_class("selected-row");
        }
        let d = dialog.clone();
        r.connect_activated(move |_| {
            if let Some(d) = d.borrow().as_ref() {
                d.close();
            }
            act();
        });
        list.append(&r);
    }
    list
}

fn captions_sheet(win: &Window, p: &Rc<Player>) {
    let tracks = p.streams.borrow().as_ref().map(|s| s.captions.clone()).unwrap_or_default();
    let cur = p.caption_lang.borrow().clone();
    let d: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let mut items: Vec<(String, bool, Box<dyn Fn()>)> = vec![];
    let pw = Rc::downgrade(p);
    items.push((t("Off").into(), cur.is_none(), Box::new(move || {
        if let Some(p) = pw.upgrade() {
            p.set_captions(None);
        }
    })));
    let mine = crate::i18n::language().to_string();
    for c in &tracks {
        let label = if c.auto { f("{a0} (auto-generated)", &[("a0", &c.name)]) } else { c.name.clone() };
        let pw = Rc::downgrade(p);
        let lang = c.lang.clone();
        items.push((label, cur.as_ref().is_some_and(|(l, tr)| *l == c.lang && tr.is_none()), Box::new(move || {
            if let Some(p) = pw.upgrade() {
                p.set_captions(Some((lang.clone(), None)));
            }
        })));
    }
    // YouTube's machine translation into your language.
    if let Some(first) = tracks.iter().find(|c| !c.auto).or(tracks.first()) {
        if !tracks.iter().any(|c| c.lang == mine) {
            let pw = Rc::downgrade(p);
            let (lang, m2) = (first.lang.clone(), mine.clone());
            items.push((f("Translated into your language ({a0})", &[("a0", &mine)]), cur.as_ref().is_some_and(|(_, tr)| tr.is_some()), Box::new(move || {
                if let Some(p) = pw.upgrade() {
                    p.set_captions(Some((lang.clone(), Some(m2.clone()))));
                }
            })));
        }
    }
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    if tracks.is_empty() {
        body.append(&widgets::text(t("This video has no captions."), &["dim-label"]));
    }
    body.append(&check_list(items, d.clone()));
    d.replace(Some(sheet(win, t("Captions"), &body)));
}

fn settings_sheet(win: &Window, p: &Rc<Player>) {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let d: Rc<RefCell<Option<adw::Dialog>>> = Rc::new(RefCell::new(None));
    let streams = p.streams.borrow().clone();
    // Quality.
    let cur_h = p.choice.borrow().as_ref().and_then(|c| c.video.as_ref().map(|v| v.width.min(v.height)));
    let q_sub = match (p.audio_only.get(), cur_h, p.height_override.get()) {
        (true, _, _) => t("Sound only").to_string(),
        (_, Some(h), None) => f("Auto ({a0}p)", &[("a0", &h)]),
        (_, Some(h), Some(_)) => format!("{h}p"),
        _ => t("Auto").to_string(),
    };
    let (w, pw, dd) = (win.clone(), Rc::downgrade(p), d.clone());
    let heights = streams.as_ref().map(crate::yt::dash::heights).unwrap_or_default();
    list.append(&widgets::nav_row(t("Quality"), Some(&q_sub), Some("video-display-symbolic"), move || {
        let Some(p) = pw.upgrade() else { return };
        if let Some(d) = dd.borrow().as_ref() {
            d.close();
        }
        let mut opts: Vec<(Option<u32>, String)> = vec![(None, t("Auto").into())];
        for h in &heights {
            opts.push((Some(*h), if *h > 1080 && prefs::load().codec == "h264" { f("{a0}p (AV1, software)", &[("a0", h)]) } else { format!("{h}p") }));
        }
        let pw2 = Rc::downgrade(&p);
        widgets::choose(&w, t("Quality"), None, opts, Some(p.height_override.get()), move |h| {
            if let Some(p) = pw2.upgrade() {
                if p.audio_only.get() {
                    p.audio_only.set(false);
                }
                p.set_quality(h);
            }
        });
    }));
    // Speed.
    let (w, pw, dd) = (win.clone(), Rc::downgrade(p), d.clone());
    let sp = p.speed.get();
    list.append(&widgets::nav_row(t("Playback speed"), Some(&format!("{sp}×")), Some("media-seek-forward-symbolic"), move || {
        if let Some(d) = dd.borrow().as_ref() {
            d.close();
        }
        let opts: Vec<(i32, String)> = prefs::SPEEDS.iter().map(|s| ((s * 100.0) as i32, if (*s - 1.0).abs() < 0.01 { t("Normal").to_string() } else { format!("{s}×") })).collect();
        let pw2 = pw.clone();
        widgets::choose(&w, t("Playback speed"), None, opts, Some((sp * 100.0) as i32), move |v| {
            if let Some(p) = pw2.upgrade() {
                p.set_speed(v as f64 / 100.0);
            }
        });
    }));
    // Audio track (dubbed versions).
    let tracks = streams.as_ref().map(crate::yt::dash::audio_tracks).unwrap_or_default();
    if !tracks.is_empty() {
        let (w, pw, dd) = (win.clone(), Rc::downgrade(p), d.clone());
        let cur = p.audio_track.borrow().clone();
        let cur_name = cur.clone().unwrap_or_else(|| t("Original").to_string());
        list.append(&widgets::nav_row(t("Audio track"), Some(&cur_name), Some("audio-x-generic-symbolic"), move || {
            if let Some(d) = dd.borrow().as_ref() {
                d.close();
            }
            let mut opts: Vec<(Option<String>, String)> = vec![(None, t("Original").into())];
            for tr in &tracks {
                opts.push((Some(tr.clone()), tr.clone()));
            }
            let pw2 = pw.clone();
            widgets::choose(&w, t("Audio track"), None, opts, Some(cur.clone()), move |v| {
                if let Some(p) = pw2.upgrade() {
                    p.set_audio_track(v);
                }
            });
        }));
    }
    // Sound only.
    let pw = Rc::downgrade(p);
    list.append(&widgets::switch_row(t("Sound only"), Some(t("No picture: less data, and the screen may go off")), Some("audio-headphones-symbolic"), p.audio_only.get(), move |on| {
        if let Some(p) = pw.upgrade() {
            p.set_audio_only(on);
        }
    }));
    // Sleep timer.
    let (w, pw, dd) = (win.clone(), Rc::downgrade(p), d.clone());
    let sleep_sub = if p.sleep_at_end.get() {
        t("At the end of this video").to_string()
    } else if let Some(at) = p.sleep_at.get() {
        f("In {a0} min", &[("a0", &((at - now_ms()) / 60_000 + 1))])
    } else {
        t("Off").to_string()
    };
    list.append(&widgets::nav_row(t("Sleep timer"), Some(&sleep_sub), Some("weather-clear-night-symbolic"), move || {
        if let Some(d) = dd.borrow().as_ref() {
            d.close();
        }
        let opts: Vec<(i64, String)> = vec![(0, t("Off").into()), (5, f("{a0} minutes", &[("a0", &5)])), (10, f("{a0} minutes", &[("a0", &10)])), (15, f("{a0} minutes", &[("a0", &15)])), (30, f("{a0} minutes", &[("a0", &30)])), (45, f("{a0} minutes", &[("a0", &45)])), (60, f("{a0} minutes", &[("a0", &60)])), (-1, t("At the end of this video").into())];
        let pw2 = pw.clone();
        widgets::choose(&w, t("Sleep timer"), None, opts, None, move |m| {
            if let Some(p) = pw2.upgrade() {
                p.set_sleep(m);
            }
        });
    }));
    // Stream info.
    if let Some(s) = &streams {
        let c = p.choice.borrow().clone();
        let mut info = vec![f("Source: {a0}", &[("a0", &s.source)])];
        if let Some(v) = c.as_ref().and_then(|c| c.video.clone()) {
            info.push(format!("{} {}x{} {}fps {} kbit/s", v.codecs, v.width, v.height, v.fps, v.bitrate / 1000));
        }
        if let Some(a) = c.as_ref().and_then(|c| c.audio.clone()) {
            info.push(format!("{} {} kbit/s", a.codecs, a.bitrate / 1000));
        }
        let e = p.engine();
        info.push(if e.uses_hw_decoder() { t("Decoded by the phone's hardware").to_string() } else { t("Decoded in software").to_string() });
        list.append(&widgets::row(t("Stream"), Some(&info.join("\n")), Some("dialog-information-symbolic")));
    }
    body.append(&list);
    d.replace(Some(sheet(win, t("Settings"), &body)));
}

#[cfg(test)]
mod tests {
    #[test]
    fn description_markup_parses() {
        let d = "ABC News Live is ABC News’ award-winning 24/7 streaming.\n\nLATEST NEWS: https://abcnews.com\nSUBSCRIBE: https://trib.al/2ijNdQb \nWatch: http://abcn.ws/3bzvQQn \n\n#livenews #news\n00:00 Intro <b> & \"q\" 'x'\n12:34 Part";
        let m = super::description_markup(d);
        // GTK's label takes <a href> itself; the rest must be valid Pango markup.
        let stripped = m.replace("</a>", "");
        let re_open: String = {
            let mut out = String::new();
            let mut rest = stripped.as_str();
            while let Some(i) = rest.find("<a href=\"") {
                out.push_str(&rest[..i]);
                let after = &rest[i..];
                let end = after.find('>').unwrap();
                rest = &after[end + 1..];
            }
            out.push_str(rest);
            out
        };
        assert!(gtk::pango::parse_markup(&re_open, '\0').is_ok(), "{m}");
        println!("{m}");
    }
}
