// SPDX-License-Identifier: GPL-3.0-only
//! SponsorBlock's settings, like Morphe's and ReVanced's: on or off, what happens per category
//! (skip automatically, skip once, show a skip button, only mark it on the seek bar, ignore),
//! the skip notice with Undo, the minimum length, counting skips, and the server.

use adw::prelude::*;

use crate::data::prefs;
use crate::ext::sponsorblock::CATEGORIES;
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub fn actions() -> Vec<(String, String)> {
    vec![
        ("auto".into(), t("Skip automatically").into()),
        ("auto_once".into(), t("Skip automatically once").into()),
        ("manual".into(), t("Show a skip button").into()),
        ("show".into(), t("Show in the seek bar").into()),
        ("off".into(), t("Disable").into()),
    ]
}

fn swatch(rgb: u32) -> gtk::Widget {
    let b = gtk::DrawingArea::builder().width_request(14).height_request(14).valign(gtk::Align::Center).build();
    b.set_draw_func(move |_, cr, w, h| {
        cr.set_source_rgb(((rgb >> 16) & 0xFF) as f64 / 255.0, ((rgb >> 8) & 0xFF) as f64 / 255.0, (rgb & 0xFF) as f64 / 255.0);
        cr.arc(w as f64 / 2.0, h as f64 / 2.0, w.min(h) as f64 / 2.0, 0.0, std::f64::consts::TAU);
        let _ = cr.fill();
    });
    b.upcast()
}

fn fill(win: &Window, body: &gtk::Box) {
    while let Some(c) = body.first_child() {
        body.remove(&c);
    }
    let s = prefs::load();
    let g = Group::new(None).with_footer(t("SponsorBlock is a crowd-sourced database of video segments (sponsor.ajay.app). Only the first four characters of a video ID's hash are sent, never what you watch."));
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::switch_row(t("SponsorBlock"), Some(t("Skip sponsors, reminders, intros and more")), Some("tube-sponsorblock-symbolic"), s.sb_enabled, move |on| {
        prefs::update(|p| p.sb_enabled = on);
        fill(&w, &b);
    }));
    body.append(&g.root);
    if !s.sb_enabled {
        return;
    }
    let g = Group::new(Some(t("Categories")));
    for (key, name, desc, rgb) in CATEGORIES {
        let k = key.to_string();
        let mut opts = actions();
        if key == "poi_highlight" {
            opts = vec![("manual".into(), t("Show a \"Jump to highlight\" button").into()), ("show".into(), t("Show in the seek bar").into()), ("off".into(), t("Disable").into())];
        }
        if key == "exclusive_access" {
            opts = vec![("manual".into(), t("Say so when the video starts").into()), ("off".into(), t("Disable").into())];
        }
        let r = widgets::choice_row(win, t(name), None, opts, s.sb_action(key), move |v| {
            prefs::update(|p| {
                p.sb_actions.insert(k.clone(), v.clone());
            });
        });
        r.set_tooltip_text(Some(t(desc)));
        r.add_prefix(&swatch(rgb));
        g.add(&r);
    }
    body.append(&g.root);
    let g = Group::new(Some(t("Behaviour")));
    g.add(&widgets::switch_row(t("Skip notice"), Some(t("Says what was skipped, with Undo to go back")), None, s.sb_notice, |v| {
        prefs::update(|p| p.sb_notice = v);
    }));
    g.add(&widgets::switch_row(t("Segments in the seek bar"), Some(t("Coloured marks where segments are")), None, s.sb_markers, |v| {
        prefs::update(|p| p.sb_markers = v);
    }));
    let mins: Vec<(u32, String)> = [0u32, 1000, 2000, 3000, 5000, 10000].iter().map(|m| (*m, if *m == 0 { t("Any length").to_string() } else { f("{a0} s", &[("a0", &(m / 1000))]) })).collect();
    g.add(&widgets::choice_row(win, t("Leave out segments shorter than"), None, mins, s.sb_min_ms, |v| {
        prefs::update(|p| p.sb_min_ms = v);
    }));
    g.add(&widgets::switch_row(t("Count skips"), Some(t("Tell SponsorBlock a segment was skipped, so its authors see it helped (anonymous)")), None, s.sb_count_skips, |v| {
        prefs::update(|p| p.sb_count_skips = v);
    }));
    let w = win.clone();
    let server = if s.sb_server.is_empty() { "sponsor.ajay.app".to_string() } else { s.sb_server.clone() };
    g.add(&widgets::nav_row(t("Server"), Some(&server), None, move || {
        let w2 = w.clone();
        widgets::prompt(&w, t("SponsorBlock server"), Some(t("A mirror of the SponsorBlock API, for DeArrow too. Leave empty for sponsor.ajay.app.")), &prefs::load().sb_server, "https://sponsor.ajay.app", t("Save"), gtk::InputPurpose::Url, move |v| {
            let v = v.trim().to_string();
            if !v.is_empty() && !v.starts_with("https://") {
                w2.toast(t("Use an https:// address"));
                return;
            }
            if prefs::change(|p| p.sb_server = v).1 {
                w2.toast(t("Saved"));
            }
        });
    }));
    let (w, b) = (win.clone(), body.clone());
    g.add(&widgets::button_row(t("Reset to the defaults"), None, None, move || {
        prefs::update(|p| {
            p.sb_actions.clear();
            p.sb_min_ms = 0;
            p.sb_notice = true;
            p.sb_markers = true;
        });
        fill(&w, &b);
    }));
    body.append(&g.root);
}

pub fn open(win: &Window) {
    let body = widgets::column();
    fill(win, &body);
    let (page, _) = widgets::page(t("SponsorBlock"), &widgets::scroll(&body));
    win.push(&page);
}
