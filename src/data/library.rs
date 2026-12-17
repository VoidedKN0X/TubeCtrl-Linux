// SPDX-License-Identifier: GPL-3.0-only
//! Your library, kept only on this phone (~/.local/share/tubectrl/library.json): subscriptions,
//! watch history with resume positions, your playlists, Watch later, saved YouTube playlists and
//! searches. No Google account is involved; import from YouTube Takeout or NewPipe in import.rs.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::yt::models::{Playlist, Video};

const HISTORY_MAX: usize = 5000;
const SEARCHES_MAX: usize = 50;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Subscription {
    pub id: String,
    pub name: String,
    pub avatar: Option<String>,
    pub added_at: i64,
    /// New uploads are announced (with --background at login).
    pub notify: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct HistoryEntry {
    pub video: Video,
    pub watched_at: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LocalPlaylist {
    pub id: String,
    pub name: String,
    pub videos: Vec<Video>,
    pub created_at: i64,
}

/// Counters for the You page.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Stats {
    pub sb_skips: u64,
    pub sb_saved_ms: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Library {
    /// Marks the file as TubeCtrl's (exports carry it too).
    pub tubectrl_library: u32,
    pub subscriptions: Vec<Subscription>,
    pub history: Vec<HistoryEntry>,
    /// Video ID → (position ms, duration ms).
    pub positions: HashMap<String, (i64, i64)>,
    pub playlists: Vec<LocalPlaylist>,
    pub watch_later: Vec<Video>,
    pub saved_playlists: Vec<Playlist>,
    pub searches: Vec<String>,
    pub stats: Stats,
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join("tubectrl")
}

fn path() -> PathBuf {
    data_dir().join("library.json")
}

thread_local! {
    static LIB: RefCell<Option<Library>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

fn read() -> Library {
    std::fs::read(path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn write(l: &Library) {
    let p = path();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec(l) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

/// A copy of the library (main thread).
pub fn get() -> Library {
    with(|l| l.clone())
}

fn ensure_loaded() {
    LIB.with(|l| {
        if l.borrow().is_none() {
            let lib = read();
            l.replace(Some(lib));
        }
    });
}

/// Reads something from the library without copying all of it (may be nested).
pub fn with<T>(f: impl FnOnce(&Library) -> T) -> T {
    ensure_loaded();
    LIB.with(|l| f(l.borrow().as_ref().expect("library loaded")))
}

/// Changes the library, saves it and tells the screens.
pub fn update(f: impl FnOnce(&mut Library)) {
    LIB.with(|l| {
        let mut b = l.borrow_mut();
        let lib = b.get_or_insert_with(read);
        f(lib);
        lib.tubectrl_library = 1;
        write(lib);
    });
    changed();
}

/// Changes positions often (while playing): saved, but the screens aren't told.
fn update_quiet(f: impl FnOnce(&mut Library)) {
    LIB.with(|l| {
        let mut b = l.borrow_mut();
        let lib = b.get_or_insert_with(read);
        f(lib);
        write(lib);
    });
}

fn changed() {
    let list: Vec<_> = WATCHERS.with(|w| {
        let mut w = w.borrow_mut();
        w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
        w.iter().filter_map(|(_, f)| f.upgrade()).collect()
    });
    for f in list {
        f();
    }
}

/// Calls `f` after every change while `owner` is alive.
pub fn watch(owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
    use gtk::prelude::*;
    let weak = owner.upcast_ref::<gtk::Widget>().downgrade();
    // The owner keeps `f` (it goes with the owner's screen, release.rs); the list only a weak reference.
    let f: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(f);
    let f = crate::ui::release::tie(owner, f);
    WATCHERS.with(|w| w.borrow_mut().push((weak, f)));
}

// ---------------------------------------------------------------- subscriptions

pub fn is_subscribed(id: &str) -> bool {
    with(|l| l.subscriptions.iter().any(|s| s.id == id))
}

pub fn subscribe(id: &str, name: &str, avatar: Option<String>) {
    if id.is_empty() {
        return;
    }
    update(|l| {
        if !l.subscriptions.iter().any(|s| s.id == id) {
            l.subscriptions.push(Subscription { id: id.into(), name: name.into(), avatar, added_at: now(), notify: false });
        }
    });
}

pub fn unsubscribe(id: &str) {
    update(|l| l.subscriptions.retain(|s| s.id != id));
}

pub fn set_notify(id: &str, on: bool) {
    update(|l| {
        if let Some(s) = l.subscriptions.iter_mut().find(|s| s.id == id) {
            s.notify = on;
        }
    });
}

// ---------------------------------------------------------------- history and positions

/// Notes that `v` was opened (moves it to the top of the history).
pub fn watched(v: &Video) {
    if !crate::data::prefs::load().history_enabled || v.id.is_empty() {
        return;
    }
    update(|l| {
        let known = l.history.iter().position(|h| h.video.id == v.id).map(|i| l.history.remove(i).video);
        // Opened from a link (only its ID known yet): what was known about it stays.
        let video = match known {
            Some(k) if v.title.is_empty() => k,
            _ => v.clone(),
        };
        l.history.insert(0, HistoryEntry { video, watched_at: now() });
        l.history.truncate(HISTORY_MAX);
    });
}

pub fn remove_from_history(id: &str) {
    update(|l| {
        l.history.retain(|h| h.video.id != id);
        l.positions.remove(id);
    });
}

pub fn clear_history() {
    update(|l| {
        l.history.clear();
        l.positions.clear();
    });
}

/// Where you left `id` (ms), when it's worth resuming (not in the first or last few seconds).
pub fn resume_position(id: &str) -> Option<i64> {
    let (pos, dur) = with(|l| l.positions.get(id).copied())?;
    (pos > 5_000 && (dur <= 0 || pos < dur - 10_000)).then_some(pos)
}

/// How far into `id` you got (0..=1), for the progress line on pictures.
pub fn progress(id: &str) -> Option<f64> {
    let (pos, dur) = with(|l| l.positions.get(id).copied())?;
    (dur > 0 && pos > 0).then(|| (pos as f64 / dur as f64).clamp(0.0, 1.0))
}

pub fn save_position(id: &str, pos_ms: i64, dur_ms: i64) {
    if !crate::data::prefs::load().resume || id.is_empty() {
        return;
    }
    update_quiet(|l| {
        // Finished: kept as watched to the end.
        let pos = if dur_ms > 0 && pos_ms > dur_ms - 10_000 { dur_ms } else { pos_ms };
        l.positions.insert(id.to_string(), (pos, dur_ms));
        if l.positions.len() > HISTORY_MAX * 2 {
            let keep: std::collections::HashSet<String> = l.history.iter().map(|h| h.video.id.clone()).collect();
            l.positions.retain(|k, _| keep.contains(k));
        }
    });
}

// ---------------------------------------------------------------- watch later and playlists

pub fn in_watch_later(id: &str) -> bool {
    with(|l| l.watch_later.iter().any(|v| v.id == id))
}

pub fn toggle_watch_later(v: &Video) -> bool {
    let mut added = false;
    update(|l| {
        if l.watch_later.iter().any(|x| x.id == v.id) {
            l.watch_later.retain(|x| x.id != v.id);
        } else {
            l.watch_later.insert(0, v.clone());
            added = true;
        }
    });
    added
}

pub fn new_playlist(name: &str) -> String {
    let id = format!("local-{}-{}", now(), rand::random::<u32>());
    let i = id.clone();
    update(|l| l.playlists.push(LocalPlaylist { id: i, name: name.trim().into(), videos: vec![], created_at: now() }));
    id
}

pub fn add_to_playlist(pid: &str, v: &Video) {
    update(|l| {
        if let Some(p) = l.playlists.iter_mut().find(|p| p.id == pid) {
            if !p.videos.iter().any(|x| x.id == v.id) {
                p.videos.push(v.clone());
            }
        }
    });
}

pub fn remove_from_playlist(pid: &str, vid: &str) {
    update(|l| {
        if let Some(p) = l.playlists.iter_mut().find(|p| p.id == pid) {
            p.videos.retain(|x| x.id != vid);
        }
    });
}

/// Moves a video one place up (-1) or down (+1).
pub fn move_in_playlist(pid: &str, vid: &str, by: i32) {
    update(|l| {
        if let Some(p) = l.playlists.iter_mut().find(|p| p.id == pid) {
            if let Some(i) = p.videos.iter().position(|x| x.id == vid) {
                let j = (i as i32 + by).clamp(0, p.videos.len() as i32 - 1) as usize;
                p.videos.swap(i, j);
            }
        }
    });
}

pub fn rename_playlist(pid: &str, name: &str) {
    update(|l| {
        if let Some(p) = l.playlists.iter_mut().find(|p| p.id == pid) {
            p.name = name.trim().into();
        }
    });
}

pub fn delete_playlist(pid: &str) {
    update(|l| l.playlists.retain(|p| p.id != pid));
}

pub fn is_saved_playlist(id: &str) -> bool {
    with(|l| l.saved_playlists.iter().any(|p| p.id == id))
}

pub fn toggle_saved_playlist(p: &Playlist) {
    update(|l| {
        if l.saved_playlists.iter().any(|x| x.id == p.id) {
            l.saved_playlists.retain(|x| x.id != p.id);
        } else {
            l.saved_playlists.insert(0, p.clone());
        }
    });
}

/// A SponsorBlock segment of `ms` was skipped; every 100th is celebrated.
pub fn count_skip(ms: i64) -> bool {
    let mut milestone = false;
    update_quiet(|l| {
        l.stats.sb_skips += 1;
        l.stats.sb_saved_ms += ms.max(0);
        milestone = l.stats.sb_skips % 100 == 0;
    });
    milestone
}

// ---------------------------------------------------------------- searches

pub fn add_search(q: &str) {
    let q = q.trim();
    if q.is_empty() || !crate::data::prefs::load().search_history {
        return;
    }
    update(|l| {
        l.searches.retain(|s| !s.eq_ignore_ascii_case(q));
        l.searches.insert(0, q.to_string());
        l.searches.truncate(SEARCHES_MAX);
    });
}

pub fn remove_search(q: &str) {
    update(|l| l.searches.retain(|s| s != q));
}

// ---------------------------------------------------------------- whole library

/// Replaces everything (a restore) or adds to it (an import).
pub fn merge(other: Library, replace: bool) -> (usize, usize, usize) {
    let mut counts = (0, 0, 0);
    update(|l| {
        if replace {
            *l = Library::default();
        }
        for s in other.subscriptions {
            if !l.subscriptions.iter().any(|x| x.id == s.id) {
                l.subscriptions.push(s);
                counts.0 += 1;
            }
        }
        for h in other.history {
            if !l.history.iter().any(|x| x.video.id == h.video.id) {
                l.history.push(h);
                counts.1 += 1;
            }
        }
        l.history.sort_by(|a, b| b.watched_at.cmp(&a.watched_at));
        l.history.truncate(HISTORY_MAX);
        for (k, v) in other.positions {
            l.positions.entry(k).or_insert(v);
        }
        for p in other.playlists {
            match l.playlists.iter_mut().find(|x| x.name == p.name) {
                Some(x) => {
                    for v in p.videos {
                        if !x.videos.iter().any(|y| y.id == v.id) {
                            x.videos.push(v);
                        }
                    }
                }
                None => l.playlists.push(p),
            }
            counts.2 += 1;
        }
        for v in other.watch_later {
            if !l.watch_later.iter().any(|x| x.id == v.id) {
                l.watch_later.push(v);
            }
        }
        for p in other.saved_playlists {
            if !l.saved_playlists.iter().any(|x| x.id == p.id) {
                l.saved_playlists.push(p);
            }
        }
        for s in other.searches {
            if !l.searches.contains(&s) {
                l.searches.push(s);
            }
        }
    });
    counts
}

/// Forgets everything (Forget PIN, "Delete all data").
pub fn wipe() {
    LIB.with(|l| l.replace(Some(Library::default())));
    let _ = std::fs::remove_file(path());
    let _ = std::fs::remove_file(data_dir().join("feed.json"));
    changed();
}
