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
use crate::ui::cards;
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::models::{Item, Shelf, Video};
use crate::yt::paging::{HomeFetch, HomeMore, Rotation};
use crate::ui::cards::Row;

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
    /// Why nothing came (no connection), said on the page.
    error: Option<anyhow::Error>,
    /// YouTube's token for more of the account's Home feed.
    rec_token: Option<String>,
    /// The related videos of the last one you watched (all of the first answer) and the token for more.
    related: Vec<Video>,
    related_token: Option<String>,
    /// The last videos you watched, newest first ("more like what you watched" goes through them).
    recent: Vec<String>,
    /// The sections that didn't load, by name (Explore's by their topic).
    failed: Vec<String>,
}

impl HomeData {
    /// After a refresh: a section that didn't load stays as it was.
    fn keep(&mut self, old: &HomeData) {
        for k in std::mem::take(&mut self.failed) {
            match k.as_str() {
                "recommended" => (self.recommended, self.rec_token) = (old.recommended.clone(), old.rec_token.clone()),
                "subs" => self.subs = old.subs.clone(),
                "because" => (self.because, self.related, self.related_token) = (old.because.clone(), old.related.clone(), old.related_token.clone()),
                topic => self.explore.extend(old.explore.iter().filter(|(t, _)| t == topic).cloned()),
            }
        }
        let place = |k: &str| TOPICS.iter().position(|t| t.0 == k);
        self.explore.sort_by_key(|(k, _)| place(k));
    }
}

/// How many of each section show before the endless part.
const REC_FIRST: usize = 24;
const SUBS_FIRST: usize = 6;
const BECAUSE_FIRST: usize = 8;
const EXPLORE_FIRST: usize = 4;
/// "More like what you watched" goes through this many of your last videos.
const RECENT_FOR_MORE: usize = 5;

/// YouTube, as the endless part of Home asks it.
struct Live;

impl HomeFetch for Live {
    async fn related(&self, id: String) -> anyhow::Result<(Vec<Video>, Option<String>)> {
        let w = crate::yt::watch::info(&id).await?;
        Ok((w.related, w.related_more))
    }
    async fn more_related(&self, token: String) -> anyhow::Result<crate::yt::models::Page> {
        crate::yt::watch::more_related(&token).await
    }
    async fn account(&self, token: String) -> anyhow::Result<crate::yt::models::Page> {
        crate::yt::me::more(&token).await
    }
}

/// `asked`: a refresh, past the caches; with nothing new at all it fails, so what is there stays.
async fn load_all(sub_ids: Vec<String>, recent: Vec<Video>, explore: bool, related: bool, asked: bool) -> anyhow::Result<HomeData> {
    let mut d = HomeData::default();
    let signed = crate::data::account::signed_in();
    let last = recent.first().cloned();
    d.recent = if related { recent.iter().map(|v| v.id.clone()).collect() } else { vec![] };
    let rec_fut = async {
        if signed {
            crate::yt::me::home().await.map(|p| (p.videos(), p.continuation)).ok()
        } else {
            Some((vec![], None))
        }
    };
    let subs_fut = async {
        if signed {
            crate::yt::me::subscriptions_feed().await.map(|p| p.videos())
        } else {
            crate::ui::subs::fetch_feed(sub_ids, asked).await
        }
    };
    let because_fut = async {
        match last.filter(|_| related) {
            Some(v) => crate::yt::watch::info(&v.id).await.map(|w| Some((v.title.clone(), w.related.into_iter().filter(|r| !r.short).collect::<Vec<_>>(), w.related_more))),
            None => Ok(None),
        }
    };
    let explore_fut = async {
        if !explore {
            return vec![];
        }
        let futs = TOPICS.iter().filter(|t| t.0 != "sports").map(|(k, _, id)| async move { (k.to_string(), topic(id).await) });
        futures_util::future::join_all(futs).await
    };
    let (rec, subs, because, ex) = tokio::join!(rec_fut, subs_fut, because_fut, explore_fut);
    if rec.is_none() {
        d.failed.push("recommended".into());
    }
    (d.recommended, d.rec_token) = rec.unwrap_or_default();
    let mut error = None;
    d.subs = subs.unwrap_or_else(|e| {
        d.failed.push("subs".into());
        error = Some(e);
        vec![]
    });
    if let Some((title, videos, token)) = because.unwrap_or_else(|e| {
        d.failed.push("because".into());
        error = Some(e);
        None
    }) {
        if !videos.is_empty() {
            d.because = Some((title, videos.iter().take(BECAUSE_FIRST).cloned().collect()));
            d.related = videos;
            d.related_token = token;
        }
    }
    for (k, shelves) in ex {
        match shelves {
            Ok(s) if !s.is_empty() => d.explore.push((k, s)),
            Ok(_) => {}
            Err(e) => {
                d.failed.push(k);
                error = Some(e);
            }
        }
    }
    if d.recommended.is_empty() && d.subs.is_empty() && d.because.is_none() && d.explore.is_empty() {
        match error {
            Some(e) if asked => return Err(e),
            e => d.error = e,
        }
    }
    Ok(d)
}

/// Puts what the sections didn't show lately first (your subscriptions stay newest first).
fn renew(d: &mut HomeData, r: &Rotation) {
    r.order(&mut d.recommended, |v| &v.id);
    r.order(&mut d.related, |v| &v.id);
    if let Some((_, videos)) = &mut d.because {
        *videos = d.related.iter().take(BECAUSE_FIRST).cloned().collect();
    }
    for shelf in d.explore.iter_mut().flat_map(|(_, s)| s) {
        r.order(&mut shelf.items, |i| i.id());
    }
}

/// Home's loader (set once the tab is built).
type Again = Rc<RefCell<Option<Rc<widgets::Loader<HomeData>>>>>;

fn section(title: &str) -> gtk::Label {
    gtk::Label::builder().label(title).xalign(0.0).css_classes(["section-title"]).margin_start(20).margin_end(20).margin_top(18).margin_bottom(10).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

/// A sideways row of small cards (Continue watching).
fn rail(win: &Window, videos: &[Video]) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    b.set_margin_start(20);
    b.set_margin_end(20);
    for v in videos {
        let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
        card.set_size_request(200, -1);
        card.add_css_class("rail-card");
        let (thumb, _) = cards::thumbnail(win, v, cards::Thumb::Row(200));
        card.append(&thumb);
        card.append(&gtk::Label::builder().label(&v.title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(20).css_classes(["row-title"]).build());
        let btn = gtk::Button::builder().child(&card).css_classes(["card-button"]).valign(gtk::Align::Start).build();
        let (w, v) = (win.clone(), v.clone());
        btn.connect_clicked(move |_| crate::player::play(&w, &v, None));
        b.append(&btn);
    }
    crate::ui::widgets::hrail(&b)
}

/// Feed cards as rows of the list (edge to edge, like YouTube's feed).
fn cards(rows: &mut Vec<Row>, shown: &mut std::collections::HashSet<String>, videos: &[Video]) {
    for v in videos {
        shown.insert(v.id.clone());
        rows.push(Row::Item(Item::Video(v.clone())));
    }
    cards::dearrow(videos);
}

fn section_row(rows: &mut Vec<Row>, title: &str) {
    rows.push(Row::Widget(section(title).upcast()));
}

fn kept(items: &[Item]) -> Vec<Video> {
    items.iter().filter(|i| cards::keep(i)).filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).collect()
}

/// The page: its sections, then the endless part. Signed in that is YouTube's Home feed, for as long
/// as YouTube has more; signed out, more like what you watched, the rest of your subscriptions' new
/// videos and the rest of Explore, and where those end the page says so.
fn show(win: &Window, d: &HomeData, chip: &str, again: &Again, rotation: &RefCell<Rotation>) -> gtk::Widget {
    let mut rows: Vec<Row> = vec![];
    let mut shown = std::collections::HashSet::new();
    let mut any = false;
    let mut first = crate::yt::models::Page::default();
    let mut source = HomeMore::default();
    let mut account_feed = false;
    let note = |videos: &[Video]| videos.iter().for_each(|v| rotation.borrow_mut().note(&v.id));
    if chip == "all" {
        let cont: Vec<Video> = library::with(|l| l.history.iter().filter(|h| library::progress(&h.video.id).is_some_and(|p| p > 0.03 && p < 0.95)).take(10).map(|h| h.video.clone()).collect());
        if !cont.is_empty() {
            section_row(&mut rows, t("Continue watching"));
            rows.push(Row::Widget(rail(win, &cont).upcast()));
            any = true;
        }
        let rec_all: Vec<Video> = d.recommended.iter().filter(|v| cards::keep(&Item::Video((*v).clone()))).cloned().collect();
        let rec = &rec_all[..rec_all.len().min(REC_FIRST)];
        if !rec.is_empty() {
            section_row(&mut rows, t("Recommended for you"));
            cards(&mut rows, &mut shown, rec);
            note(rec);
            any = true;
        }
        let subs_all: Vec<Video> = d.subs.iter().filter(|v| !v.short).cloned().collect();
        let subs = &subs_all[..subs_all.len().min(SUBS_FIRST)];
        if !subs.is_empty() {
            section_row(&mut rows, t("New from your subscriptions"));
            cards(&mut rows, &mut shown, subs);
            any = true;
        }
        if let Some((title, videos)) = &d.because {
            section_row(&mut rows, &f("Because you watched {a0}", &[("a0", title)]));
            cards(&mut rows, &mut shown, videos);
            note(videos);
            any = true;
        }
        // Explore: the first shelf of each topic, a few videos each.
        for (key, shelves) in &d.explore {
            let name = TOPICS.iter().find(|t| t.0 == key).map(|t| t.1).unwrap_or("");
            if let Some(s) = shelves.first() {
                let vids: Vec<Video> = kept(&s.items).into_iter().take(EXPLORE_FIRST).collect();
                if !vids.is_empty() {
                    let title = if s.title.is_empty() { t(name).to_string() } else { format!("{} · {}", t(name), s.title) };
                    section_row(&mut rows, &title);
                    cards(&mut rows, &mut shown, &vids);
                    note(&vids);
                    any = true;
                }
            }
        }
        // The endless part: what the sections didn't show, then page after page.
        account_feed = !rec_all.is_empty();
        let shelves: Vec<Vec<Video>> = d.explore.iter().flat_map(|(_, s)| s.iter().map(|s| kept(&s.items))).collect();
        let mut explore = vec![];
        let mut seen = std::collections::HashSet::new();
        // Explore's other videos, a few of each shelf in turn.
        for n in (0..shelves.iter().map(Vec::len).max().unwrap_or(0)).step_by(4) {
            for s in &shelves {
                explore.extend(s.iter().skip(n).take(4).filter(|v| seen.insert(v.id.clone())).cloned());
            }
        }
        let rest: &[Video] = if account_feed { &rec_all[rec.len()..] } else { &d.related[d.related.len().min(BECAUSE_FIRST)..] };
        first.items = rest.iter().filter(|v| !shown.contains(&v.id)).cloned().map(Item::Video).collect();
        source = HomeMore { shown, recent: d.recent.clone(), first_related_token: d.related_token.clone(), subs: subs_all[subs.len()..].to_vec(), explore };
        // (Nothing came: the reason and its "Retry" for the whole page, no second one under it.)
        if d.error.is_none() {
            first.continuation = source.start(if account_feed { d.rec_token.as_deref() } else { None });
        }
        if !first.items.is_empty() || first.continuation.is_some() {
            section_row(&mut rows, if account_feed { t("More recommendations") } else { t("More to watch") });
        }
    } else if let Some((_, shelves)) = d.explore.iter().find(|(k, _)| k == chip) {
        for s in shelves {
            let vids = kept(&s.items);
            if vids.is_empty() {
                continue;
            }
            if !s.title.is_empty() {
                section_row(&mut rows, &s.title);
            }
            cards(&mut rows, &mut shown, &vids);
            note(&vids[..vids.len().min(EXPLORE_FIRST)]);
            any = true;
        }
    }
    if let Some(e) = &d.error {
        let again = again.clone();
        let v = widgets::error_view(e, move || {
            let l = again.borrow().clone();
            if let Some(l) = l {
                l.refresh();
            }
        });
        if !any {
            return v.upcast();
        }
        v.add_css_class("compact");
        rows.push(Row::Widget(v.upcast()));
    }
    if !any && first.items.is_empty() && first.continuation.is_none() {
        let w = win.clone();
        return widgets::empty_with_button("go-home-symbolic", t("Nothing here yet"), Some(t("Subscribe to channels, or search for something to watch. Explore can be switched on in Settings.")), t("Search"), move || crate::ui::search::open(&w, None)).upcast();
    }
    let source = std::sync::Arc::new(source);
    let list = cards::Endless::with_rows(win, rows, first, true, move |tok| {
        let source = source.clone();
        async move { source.page(&tok, &Live).await }
    });
    if chip == "all" && !account_feed && d.error.is_none() {
        list.set_end_text(t("That's all for now. Signed out, YouTube has no Home feed of its own: these were videos like the ones you watched, the newest from your subscriptions and Explore. Refresh for new ones, or search."));
    }
    list.widget().upcast()
}

pub fn tab(win: &Window) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let chip = Rc::new(RefCell::new("all".to_string()));
    let cache: Rc<RefCell<Option<Rc<HomeData>>>> = Rc::new(RefCell::new(None));
    let rotation = Rc::new(RefCell::new(Rotation::default()));
    let again: Again = Rc::new(RefCell::new(None));
    let loader = {
        let (w, chip, cache, again, rotation, rot) = (win.clone(), chip.clone(), cache.clone(), again.clone(), rotation.clone(), rotation.clone());
        widgets::Loader::new(
            move |asked| {
                let p = prefs::load();
                let subs: Vec<String> = library::with(|l| l.subscriptions.iter().map(|s| s.id.clone()).collect());
                let mut last: Vec<Video> = library::with(|l| l.history.iter().filter(|h| !h.video.short).take(RECENT_FOR_MORE).map(|h| h.video.clone()).collect());
                // Each time you ask: more like the next one you watched.
                if asked {
                    let n = rot.borrow_mut().turn() as usize;
                    let len = last.len().max(1);
                    last.rotate_left(n % len);
                }
                load_all(subs, last, p.home_explore, p.home_related, asked)
            },
            move |mut d| {
                renew(&mut d, &rotation.borrow());
                if let Some(old) = cache.borrow().as_ref() {
                    d.keep(old);
                }
                let d = Rc::new(d);
                cache.replace(Some(d.clone()));
                show(&w, &d, &chip.borrow(), &again, &rotation)
            },
        )
    };
    again.replace(Some(loader.clone()));
    let mut items: Vec<(String, String)> = vec![("all".into(), t("All").into())];
    if prefs::load().home_explore {
        for (k, n, _) in TOPICS {
            items.push((k.into(), t(n).into()));
        }
    }
    let chips_row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let (w, l2) = (win.clone(), loader.clone());
    let chips = widgets::chips(items, Some("all".to_string()), move |k| {
        chip.replace(k.clone());
        // (Not there yet: the answer on its way shows it.)
        let cached = cache.borrow().clone();
        if let Some(d) = cached {
            l2.set(&show(&w, &d, &k, &again, &rotation));
        }
    });
    chips.set_hexpand(true);
    chips_row.append(&chips);
    let refresh = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(t("Refresh")).css_classes(["flat", "circular"]).margin_end(14).valign(gtk::Align::Center).build();
    let l3 = loader.clone();
    refresh.connect_clicked(move |_| l3.refresh());
    chips_row.append(&refresh);
    root.append(&chips_row);
    root.append(&loader.root);
    root.upcast()
}
