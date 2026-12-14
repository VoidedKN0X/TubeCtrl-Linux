// SPDX-License-Identifier: GPL-3.0-only
//! The Home tab. Without an account YouTube has no home feed to give, so TubeCtrl makes its own:
//! what you were watching, the newest from your subscriptions, more like what you watched last
//! (its related videos) and Explore, the shelves of YouTube's own topic channels (Music, Gaming,
//! News, Sports, Live), the same for everyone, in your region.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;

use crate::data::{library, prefs};
use crate::i18n::{f, t};
use crate::ui::cards::{self, Ctx};
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::models::{Item, Shelf, Video};

/// YouTube's topic channels: key, name, channel ID.
pub const TOPICS: [(&str, &str, &str); 5] = [
    ("music", "Music", "UC-9-kyTW8ZkZNDHQJ6FgpwQ"),
    ("gaming", "Gaming", "UCOpNcN46UbXVtpKMrmU4Abg"),
    ("news", "News", "UCYfdidRxbB8Qhf0Nx7ioOYw"),
    ("sports", "Sports", "UCEgdi0XIXXZ-qJOFPf4JSKw"),
    ("live", "Live", "UC4R8DWoMoI7CAwX8_LjQHig"),
];

async fn topic(id: &str) -> anyhow::Result<Vec<Shelf>> {
    let v = crate::yt::web("browse", serde_json::json!({ "browseId": id })).await?;
    let mut shelves = crate::yt::parse::shelves(v.get("contents").unwrap_or(&v));
    if shelves.is_empty() {
        let items = crate::yt::parse::items(v.get("contents").unwrap_or(&v));
        if !items.is_empty() {
            shelves.push(Shelf { title: String::new(), items });
        }
    }
    Ok(shelves)
}

#[derive(Default)]
struct HomeData {
    /// Your account's recommendations (signed in).
    recommended: Vec<Video>,
    subs: Vec<Video>,
    because: Option<(String, Vec<Video>)>,
    explore: Vec<(String, Vec<Shelf>)>,
}

async fn load_all(sub_ids: Vec<String>, last: Option<Video>, explore: bool, related: bool) -> anyhow::Result<HomeData> {
    let mut d = HomeData::default();
    let signed = crate::data::account::signed_in();
    let rec_fut = async {
        if signed {
            crate::yt::me::home().await.map(|p| p.videos()).unwrap_or_default()
        } else {
            vec![]
        }
    };
    let subs_fut = async {
        if signed {
            crate::yt::me::subscriptions_feed().await.map(|p| p.videos())
        } else {
            crate::ui::subs::fetch_feed(sub_ids, false).await
        }
    };
    let because_fut = async {
        match last.filter(|_| related) {
            Some(v) => crate::yt::watch::info(&v.id).await.ok().map(|w| (v.title.clone(), w.related.into_iter().filter(|r| !r.short).take(8).collect::<Vec<_>>())),
            None => None,
        }
    };
    let explore_fut = async {
        if !explore {
            return vec![];
        }
        let futs = TOPICS.iter().filter(|t| t.0 != "sports").map(|(k, _, id)| async move { (k.to_string(), topic(id).await.unwrap_or_default()) });
        futures_util::future::join_all(futs).await
    };
    let (rec, subs, because, ex) = tokio::join!(rec_fut, subs_fut, because_fut, explore_fut);
    d.recommended = rec;
    d.subs = subs.unwrap_or_default();
    d.because = because.filter(|(_, v)| !v.is_empty());
    d.explore = ex.into_iter().filter(|(_, s)| !s.is_empty()).collect();
    Ok(d)
}

fn section(title: &str) -> gtk::Label {
    gtk::Label::builder().label(title).xalign(0.0).css_classes(["section-title"]).margin_start(20).margin_end(20).margin_top(18).margin_bottom(10).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// A sideways row of small cards (Continue watching).
fn rail(win: &Window, videos: &[Video]) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_margin_start(20);
    b.set_margin_end(20);
    for v in videos {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.set_size_request(200, -1);
        let (thumb, _) = cards::thumbnail(v, 200, 112);
        card.append(&thumb);
        card.append(&gtk::Label::builder().label(&v.title).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(20).css_classes(["row-title"]).build());
        let btn = gtk::Button::builder().child(&card).css_classes(["card-button"]).valign(gtk::Align::Start).build();
        let (w, v) = (win.clone(), v.clone());
        btn.connect_clicked(move |_| crate::player::play(&w, &v, None));
        b.append(&btn);
    }
    gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&b).build()
}

fn cards_box(win: &Window, videos: &[Video]) -> gtk::Box {
    let l = cards::video_list(win, videos, true, |_| Ctx::Plain);
    l.set_margin_start(20);
    l.set_margin_end(20);
    l
}

fn show(win: &Window, d: &HomeData, chip: &str) -> gtk::Widget {
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let mut any = false;
    if chip == "all" {
        let cont: Vec<Video> = library::with(|l| l.history.iter().filter(|h| library::progress(&h.video.id).is_some_and(|p| p > 0.03 && p < 0.95)).take(10).map(|h| h.video.clone()).collect());
        if !cont.is_empty() {
            col.append(&section(t("Continue watching")));
            col.append(&rail(win, &cont));
            any = true;
        }
        let rec: Vec<Video> = d.recommended.iter().filter(|v| cards::keep(&Item::Video((*v).clone()))).take(24).cloned().collect();
        if !rec.is_empty() {
            col.append(&section(t("Recommended for you")));
            col.append(&cards_box(win, &rec));
            any = true;
        }
        let subs: Vec<Video> = d.subs.iter().filter(|v| !v.short).take(6).cloned().collect();
        if !subs.is_empty() {
            col.append(&section(t("New from your subscriptions")));
            col.append(&cards_box(win, &subs));
            any = true;
        }
        if let Some((title, videos)) = &d.because {
            col.append(&section(&f("Because you watched {a0}", &[("a0", title)])));
            col.append(&cards_box(win, videos));
            any = true;
        }
        // Explore: the first shelf of each topic, a few videos each.
        for (key, shelves) in &d.explore {
            let name = TOPICS.iter().find(|t| t.0 == key).map(|t| t.1).unwrap_or("");
            if let Some(s) = shelves.first() {
                let vids: Vec<Video> = s.items.iter().filter(|i| cards::keep(i)).filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).take(4).collect();
                if !vids.is_empty() {
                    let title = if s.title.is_empty() { t(name).to_string() } else { format!("{} · {}", t(name), s.title) };
                    col.append(&section(&title));
                    col.append(&cards_box(win, &vids));
                    any = true;
                }
            }
        }
    } else if let Some((_, shelves)) = d.explore.iter().find(|(k, _)| k == chip) {
        for s in shelves {
            let vids: Vec<Video> = s.items.iter().filter(|i| cards::keep(i)).filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).collect();
            if vids.is_empty() {
                continue;
            }
            if !s.title.is_empty() {
                col.append(&section(&s.title));
            }
            col.append(&cards_box(win, &vids));
            any = true;
        }
    }
    if !any {
        let w = win.clone();
        return widgets::empty_with_button("go-home-symbolic", t("Nothing here yet"), Some(t("Subscribe to channels, or search for something to watch. Explore can be switched on in Settings.")), t("Search"), move || crate::ui::search::open(&w, None)).upcast();
    }
    col.set_margin_bottom(widgets::BOTTOM_CLEARANCE);
    widgets::scroll(&col).upcast()
}

pub fn tab(win: &Window) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let chip = Rc::new(RefCell::new("all".to_string()));
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
    holder.set_vexpand(true);
    let cache: Rc<RefCell<Option<Rc<HomeData>>>> = Rc::new(RefCell::new(None));
    let loader: Rc<RefCell<Option<Rc<widgets::Loader<HomeData>>>>> = Rc::new(RefCell::new(None));
    let set_child = {
        let holder = holder.clone();
        move |w: &gtk::Widget| {
            while let Some(c) = holder.first_child() {
                holder.remove(&c);
            }
            holder.append(w);
        }
    };
    let build = {
        let (w, chip, cache, loader, set_child) = (win.clone(), chip.clone(), cache.clone(), loader.clone(), set_child.clone());
        Rc::new(move || {
            let p = prefs::load();
            let subs: Vec<String> = library::with(|l| l.subscriptions.iter().map(|s| s.id.clone()).collect());
            let last = library::with(|l| l.history.iter().find(|h| !h.video.short).map(|h| h.video.clone()));
            let (w2, chip2, cache2) = (w.clone(), chip.clone(), cache.clone());
            let l = widgets::Loader::new(
                move || load_all(subs.clone(), last.clone(), p.home_explore, p.home_related),
                move |d| {
                    let d = Rc::new(d);
                    cache2.replace(Some(d.clone()));
                    show(&w2, &d, &chip2.borrow())
                },
            );
            set_child(l.stack.upcast_ref());
            loader.replace(Some(l));
        })
    };
    let mut items: Vec<(String, String)> = vec![("all".into(), t("All").into())];
    if prefs::load().home_explore {
        for (k, n, _) in TOPICS {
            items.push((k.into(), t(n).into()));
        }
    }
    let chips_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let (w, cache2, b2, set2) = (win.clone(), cache.clone(), build.clone(), set_child.clone());
    let chip2 = chip.clone();
    let chips = widgets::chips(items, Some("all".to_string()), move |k| {
        chip2.replace(k.clone());
        let cached = cache2.borrow().clone();
        match cached {
            Some(d) => set2(&show(&w, &d, &k)),
            None => b2(),
        }
    });
    chips.set_hexpand(true);
    chips_row.append(&chips);
    let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Refresh")).css_classes(["flat", "circular"]).margin_end(14).valign(gtk::Align::Center).build();
    let b3 = build.clone();
    refresh.connect_clicked(move |_| b3());
    chips_row.append(&refresh);
    root.append(&chips_row);
    root.append(&holder);
    build();
    root.upcast()
}
