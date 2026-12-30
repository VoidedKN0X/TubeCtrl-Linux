// SPDX-License-Identifier: GPL-3.0-only
//! Your library, kept only on this phone (~/.local/share/tubectrl/library.json): subscriptions,
//! watch history with resume positions, your playlists, Watch later, saved YouTube playlists and
//! searches. The file is sealed (sealed.rs) with a key from the keyring. No Google account is involved; import from YouTube Takeout or NewPipe in import.rs.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::sealed;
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
    /// History sync: per video, the watched share (1..=100) your YouTube account had when TubeCtrl
    /// last looked or last reported. A different share on the next look means you watched on
    /// another device since, so YouTube's position is the newer one.
    pub yt_seen: HashMap<String, u8>,
    /// Videos you removed from the history here but kept on YouTube: not brought back until you
    /// watch them again.
    pub yt_hidden: std::collections::BTreeSet<String>,
}

/// One entry of your YouTube history: the video, the watched share and roughly when (Unix
/// seconds), as far as YouTube says.
#[derive(Clone, Debug)]
pub struct Remote {
    pub video: Video,
    pub percent: Option<u8>,
    pub at: Option<i64>,
}

impl Library {
    /// YouTube's share differs from what was last seen there: you watched on another device since.
    pub fn remote_changed(&self, id: &str, percent: Option<u8>) -> bool {
        match (self.yt_seen.get(id), percent) {
            (Some(base), Some(p)) => (p as i32 - *base as i32).abs() > 1,
            _ => false,
        }
    }

    /// TubeCtrl told YouTube how far you are: that is now what YouTube has.
    pub fn reported(&mut self, id: &str, pos_ms: i64, dur_ms: i64) {
        if id.is_empty() || dur_ms <= 0 {
            return;
        }
        self.yt_seen.insert(id.to_string(), (pos_ms * 100 / dur_ms).clamp(1, 100) as u8);
        self.trim_seen();
    }

    fn trim_seen(&mut self) {
        if self.yt_seen.len() > HISTORY_MAX * 2 {
            let keep: std::collections::HashSet<&String> = self.history.iter().map(|h| &h.video.id).collect();
            self.yt_seen.retain(|k, _| keep.contains(k));
        }
    }

    /// Removes one entry here. What YouTube has of it stays hidden here (it is only removed there when you say so).
    pub fn remove_history(&mut self, id: &str) {
        self.history.retain(|h| h.video.id != id);
        self.positions.remove(id);
        if self.yt_seen.contains_key(id) {
            self.yt_hidden.insert(id.to_string());
        }
    }

    pub fn clear_all_history(&mut self) {
        self.history.clear();
        self.positions.clear();
        self.yt_hidden = self.yt_seen.keys().cloned().collect();
    }

    /// After the same was done on YouTube: nothing left to remember about it (None: about anything).
    pub fn forget_remote(&mut self, id: Option<&str>) {
        match id {
            Some(id) => {
                self.yt_seen.remove(id);
                self.yt_hidden.remove(id);
            }
            None => {
                self.yt_seen.clear();
                self.yt_hidden.clear();
            }
        }
    }

    /// Your YouTube history (`remote`, newest first) merged into this one, by video: entries this
    /// phone doesn't have are added where YouTube files them; a video you watched further on another
    /// device since the last look moves up and takes YouTube's position; a position only this phone
    /// has, or one YouTube hasn't changed, stays.
    pub fn merge_remote(&mut self, remote: &[Remote], now: i64) {
        let mut anchor = now;
        for r in remote {
            let id = &r.video.id;
            if id.is_empty() {
                continue;
            }
            let base = self.yt_seen.get(id).copied();
            let changed = matches!((base, r.percent), (Some(b), Some(p)) if (p as i32 - b as i32).abs() > 1);
            if let Some(p) = r.percent {
                self.yt_seen.insert(id.clone(), p);
            }
            if self.yt_hidden.contains(id) {
                if !changed {
                    continue;
                }
                self.yt_hidden.remove(id);
            }
            let t = (anchor - 1).min(r.at.unwrap_or(anchor - 1));
            let local = self.history.iter().position(|h| h.video.id == *id);
            match local {
                None => {
                    self.history.push(HistoryEntry { video: r.video.clone(), watched_at: t });
                    anchor = t;
                }
                Some(i) if changed && self.history[i].watched_at < t => {
                    self.history[i].watched_at = t;
                    anchor = t;
                }
                _ => {}
            }
            let known = local.and_then(|i| self.history[i].video.duration_s);
            let dur_ms = r.video.duration_s.or(known).map(|s| s as i64 * 1000).or_else(|| self.positions.get(id).map(|p| p.1)).unwrap_or(0);
            if let Some(p) = r.percent {
                if dur_ms > 0 && !r.video.short && (changed || (base.is_none() && !self.positions.contains_key(id))) {
                    self.positions.insert(id.clone(), (if p >= 95 { dur_ms } else { dur_ms * p as i64 / 100 }, dur_ms));
                }
            }
        }
        self.history.sort_by(|a, b| b.watched_at.cmp(&a.watched_at));
        self.history.truncate(HISTORY_MAX);
        self.trim_seen();
    }

    /// Where you left `id` (ms), when it's worth resuming (not in the first or last few seconds).
    pub fn resume_at(&self, id: &str) -> Option<i64> {
        let (pos, dur) = self.positions.get(id).copied()?;
        (pos > 5_000 && (dur <= 0 || pos < dur - 10_000)).then_some(pos)
    }
}

/// A watched share of 1..94 % of a known length, as a position (ms); nothing for "just started" or "finished".
pub fn resume_from_percent(percent: Option<u8>, duration_s: Option<u32>) -> Option<i64> {
    let (p, d) = (percent? as i64, duration_s? as i64);
    if d < 30 || !(1..=94).contains(&p) {
        return None;
    }
    Some(d * 10 * p).filter(|ms| *ms > 5_000)
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn data_dir() -> PathBuf {
    gtk::glib::user_data_dir().join("tubectrl")
}

pub fn path() -> PathBuf {
    data_dir().join("library.json")
}

thread_local! {
    static LIB: RefCell<Option<Library>> = const { RefCell::new(None) };
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn()>)>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    /// The library is sealed and the keyring didn't give the key (yet): what happens meanwhile is
    /// kept in memory only, and joins the library when it opens ([unlocked]).
    static LOCKED: Cell<bool> = const { Cell::new(false) };
    /// The history was cleared meanwhile: that goes for the sealed one too.
    static CLEARED: Cell<bool> = const { Cell::new(false) };
}

/// The library can't be opened right now (nothing may be concluded from it being empty).
pub fn locked() -> bool {
    ensure_loaded();
    LOCKED.get()
}

fn read() -> Library {
    let p = path();
    let (l, locked) = read_at(&p);
    LOCKED.set(locked);
    l
}

fn read_at(p: &Path) -> (Library, bool) {
    match sealed::read(p) {
        sealed::Read::Missing => (Library::default(), false),
        sealed::Read::Locked => (Library::default(), true),
        // What can be read of a damaged one; the whole file is kept first (else nothing is written).
        sealed::Read::Data(b) => {
            let (mut l, state): (Library, _) = crate::intact::parse(p, &b);
            if state == crate::intact::State::Damaged {
                // (A row that lost its video or channel is no use.)
                l.subscriptions.retain(|s| !s.id.is_empty());
                l.history.retain(|h| !h.video.id.is_empty());
                l.watch_later.retain(|v| !v.id.is_empty());
                l.playlists.iter_mut().for_each(|p| p.videos.retain(|v| !v.id.is_empty()));
            }
            (l, false)
        }
    }
}

/// The library as it must be on disk, until it is ([save]).
static PENDING: Mutex<Option<Vec<u8>>> = Mutex::new(None);
/// One write at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// Off the main loop: a long history takes a tenth of a second to seal and sync.
fn write(l: &Library) {
    if LOCKED.get() {
        return;
    }
    if let Ok(j) = serde_json::to_vec(l) {
        *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(j);
        std::thread::spawn(save);
    }
}

/// Writes what is still to be written (each time the newest). Also called when TubeCtrl quits. False: it couldn't be
/// saved, which is said (saved.rs); the next change, or quitting, tries it again.
pub fn save() -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    let Some(j) = PENDING.lock().unwrap_or_else(|e| e.into_inner()).take() else { return true };
    let t = std::time::Instant::now();
    if let Err(e) = sealed::write(&path(), &j) {
        tracing::warn!("saving the library: {e}");
        // (Unless something newer waits already.)
        PENDING.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert(j);
        return crate::saved::tell(Err::<(), ()>(()));
    }
    tracing::debug!("library saved: {} bytes in {:?}", j.len(), t.elapsed());
    true
}

/// [then] once the last change is on the disk; not when it couldn't be saved. (While the library can't be opened
/// nothing is written yet: that is said on its own.)
pub fn when_saved(then: impl FnOnce() + 'static) {
    gtk::glib::spawn_future_local(async move {
        if gtk::gio::spawn_blocking(save).await.unwrap_or(false) {
            then();
        }
    });
}

/// A library that was written while the keyring was silent is sealed when the key is there (not on the main loop).
pub fn seal_now() -> bool {
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    sealed::seal_now(&path())
}

/// TubeCtrl quits: what is still to be written is, and an ordinary library is sealed if the keyring answers now.
pub fn finish() {
    save();
    if sealed::ordinary(&path()) {
        sealed::again();
        seal_now();
    }
}

/// The key is still needed: the library can't be opened, or lies there as an ordinary file.
pub fn needs_key() -> bool {
    locked() || sealed::ordinary(&path())
}

/// (Called by sealed.rs.) The data key is there after all (the keyring was slow, or is unlocked now): the library opens,
/// with what happened meanwhile added to it.
#[cfg_attr(test, allow(dead_code))]
pub fn unlocked() {
    super::seen::unlocked();
    if !LOCKED.get() {
        std::thread::spawn(seal_now);
        return;
    }
    let (mut stored, locked) = read_at(&path());
    if locked {
        return;
    }
    LOCKED.set(false);
    let since = LIB.with(|l| l.take()).unwrap_or_default();
    // Watched again meanwhile: the later time counts.
    stored.history.retain(|h| !since.history.iter().any(|s| s.video.id == h.video.id));
    LIB.with(|l| l.replace(Some(stored)));
    if CLEARED.replace(false) {
        update_quiet(Library::clear_all_history);
    }
    let stats = since.stats.clone();
    let newer = since.positions.clone();
    merge(since, false);
    update_quiet(|l| {
        // What was played meanwhile is the newer position.
        l.positions.extend(newer);
        l.stats.sb_skips += stats.sb_skips;
        l.stats.sb_saved_ms += stats.sb_saved_ms;
    });
    super::notifier::sync_autostart();
    // (It may have turned out to be damaged only now. Behind the lock it is said after unlocking.)
    #[cfg(not(test))]
    if let Some(w) = crate::ui::window::Window::current().filter(|_| !super::lock::enabled() || super::lock::is_open()) {
        crate::ui::window::tell_unreadable(w.widget());
    }
}

/// TubeCtrl came to the front, or looks for new videos: a library that didn't open, or isn't sealed, is tried again.
pub fn try_again() {
    if needs_key() {
        sealed::again();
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
    tell();
}

/// A change the screens needn't hear about (what YouTube was told).
pub fn update_silently(f: impl FnOnce(&mut Library)) {
    update_quiet(f)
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

/// Tells the screens to look again.
pub fn tell() {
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

/// Said when something was added before the keyring gave the key: until then it is only in memory.
fn not_kept_yet() {
    #[cfg(not(test))]
    if let Some(w) = crate::ui::window::Window::current().filter(|_| LOCKED.get()) {
        w.toast(crate::i18n::t("Saved as soon as this phone's keyring answers. Leave TubeCtrl open until then."));
    }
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
    not_kept_yet();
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
        l.yt_hidden.remove(&v.id);
    });
}

pub fn remove_from_history(id: &str) {
    update(|l| l.remove_history(id));
}

pub fn clear_history() {
    super::seen::clear();
    CLEARED.set(LOCKED.get());
    update(|l| l.clear_all_history());
}

/// Where `v` starts: your YouTube account's position (from the list it was opened from, with
/// history sync on) when this phone has none of its own, or when YouTube's changed since TubeCtrl
/// last looked (then you watched further on another device); else this phone's.
pub fn resume_for(v: &Video, sync: bool) -> Option<i64> {
    with(|l| {
        let remote = if sync { resume_from_percent(v.watched_percent, v.duration_s) } else { None };
        remote.filter(|_| !l.positions.contains_key(&v.id) || l.remote_changed(&v.id, v.watched_percent)).or_else(|| l.resume_at(&v.id))
    })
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
    not_kept_yet();
    added
}

pub fn new_playlist(name: &str) -> String {
    let id = format!("local-{}-{}", now(), rand::random::<u32>());
    let i = id.clone();
    update(|l| l.playlists.push(LocalPlaylist { id: i, name: name.trim().into(), videos: vec![], created_at: now() }));
    not_kept_yet();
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
    not_kept_yet();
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
    not_kept_yet();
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
        for (k, v) in other.yt_seen {
            l.yt_seen.entry(k).or_insert(v);
        }
        l.yt_hidden.extend(other.yt_hidden);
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
    LOCKED.set(false);
    CLEARED.set(false);
    let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take();
    sealed::delete(&path());
    sealed::delete(&data_dir().join("feed.json"));
    super::seen::clear();
    super::notifier::forget();
    tell();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn video(id: &str, dur: u32) -> Video {
        Video { id: id.into(), duration_s: Some(dur), ..Default::default() }
    }

    fn remote(id: &str, dur: u32, percent: Option<u8>, at: Option<i64>) -> Remote {
        Remote { video: video(id, dur), percent, at }
    }

    const NOW: i64 = 1_800_000_000;

    /// The library file through its whole life: 1.1.3's plain one, the move, no keyring, a killed
    /// move, a key that comes back, damage.
    #[test]
    fn sealed_library_is_never_lost() {
        let d = std::env::temp_dir().join(format!("tubectrl-lib-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("library.json");
        let key = |k| sealed::TEST_KEY.with(|t| t.set(k));
        let titles = |p: &Path| read_at(p).0.history.into_iter().map(|h| h.video.id).collect::<Vec<_>>();
        let mut l = Library { tubectrl_library: 1, ..Default::default() };
        l.history.push(HistoryEntry { video: video("aaaaaaaaaaa", 600), watched_at: NOW });
        let plain = serde_json::to_vec(&l).unwrap();
        std::fs::write(&p, &plain).unwrap();
        // Killed while writing the sealed copy: half a temporary file, the plain one untouched.
        std::fs::write(d.join("library.json.tmp"), &sealed::seal(&[7; 32], &plain)[..40]).unwrap();
        // No keyring: read, left alone.
        key(None);
        assert_eq!(titles(&p), ["aaaaaaaaaaa"]);
        assert_eq!(std::fs::read(&p).unwrap(), plain);
        // The keyring answers: sealed, the same content, no plain copy left.
        key(Some([7; 32]));
        assert_eq!(titles(&p), ["aaaaaaaaaaa"]);
        let on_disk = std::fs::read(&p).unwrap();
        assert!(sealed::is_sealed(&on_disk) && !d.join("library.json.tmp").exists());
        assert_eq!(titles(&p), ["aaaaaaaaaaa"]);
        // Locked keyring: said so, and a write is refused.
        key(None);
        assert!(read_at(&p).1);
        assert!(sealed::write(&p, b"{}").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), on_disk);
        key(Some([7; 32]));
        assert_eq!(titles(&p), ["aaaaaaaaaaa"]);
        // A new one made without a keyring is ordinary, and sealed as soon as the key is there.
        let new = d.join("new.json");
        key(None);
        sealed::write(&new, &plain).unwrap();
        assert!(sealed::ordinary(&new) && !sealed::seal_now(&new));
        assert_eq!(std::fs::read(&new).unwrap(), plain);
        // What can be made again isn't written at all then.
        assert!(sealed::write_sealed(&d.join("again.json"), &plain).is_err() && !d.join("again.json").exists());
        key(Some([7; 32]));
        assert!(sealed::seal_now(&new) && sealed::is_sealed(&std::fs::read(&new).unwrap()));
        assert_eq!(titles(&new), ["aaaaaaaaaaa"]);
        assert!(sealed::seal_now(&d.join("none.json")), "nothing there, nothing to seal");
        sealed::write_sealed(&d.join("again.json"), &plain).unwrap();
        assert!(!sealed::ordinary(&d.join("again.json")));
        // One row that isn't a video costs only itself, and the whole file is kept.
        let mut v = serde_json::to_value(&l).unwrap();
        v["history"].as_array_mut().unwrap().push(serde_json::json!({ "video": 7 }));
        v["stats"] = 5.into();
        let half = serde_json::to_vec(&v).unwrap();
        std::fs::write(&p, &half).unwrap();
        assert_eq!(titles(&p), ["aaaaaaaaaaa"]);
        // A file that isn't a library, or a sealed one that is cut off, is kept, not written over.
        std::fs::write(&p, b"{\"history\": oops").unwrap();
        assert!(titles(&p).is_empty());
        std::fs::write(&p, &on_disk[..60]).unwrap();
        assert!(titles(&p).is_empty());
        let kept: std::collections::BTreeSet<Vec<u8>> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".unreadable-")).map(|e| std::fs::read(e.path()).unwrap()).map(|b| sealed::open(&[7; 32], &b).unwrap_or(b)).collect();
        assert!(kept.contains(&half) && kept.contains(&b"{\"history\": oops"[..]) && kept.contains(&on_disk[..60]), "{}", kept.len());
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn first_look_adds_what_the_phone_does_not_have() {
        let mut l = Library::default();
        l.history.push(HistoryEntry { video: video("bbbbbbbbbbb", 1200), watched_at: NOW - 500 });
        l.positions.insert("bbbbbbbbbbb".into(), (300_000, 1_200_000));
        let feed = [remote("aaaaaaaaaaa", 600, Some(40), None), remote("bbbbbbbbbbb", 1200, Some(100), Some(NOW - 86_400)), remote("ccccccccccc", 300, None, Some(NOW - 9 * 86_400))];
        l.merge_remote(&feed, NOW);
        // Newest first: today's from YouTube, then the phone's own, then the older day.
        assert_eq!(l.history.iter().map(|h| h.video.id.as_str()).collect::<Vec<_>>(), ["aaaaaaaaaaa", "bbbbbbbbbbb", "ccccccccccc"]);
        // YouTube's position where the phone has none; the phone's own is kept the first time both have one.
        assert_eq!(l.resume_at("aaaaaaaaaaa"), Some(240_000));
        assert_eq!(l.resume_at("bbbbbbbbbbb"), Some(300_000));
        assert_eq!(l.yt_seen.get("aaaaaaaaaaa"), Some(&40));
        assert!(l.history[2].watched_at < NOW - 8 * 86_400);
        // The same page again changes nothing.
        let before = (l.history.clone().into_iter().map(|h| (h.video.id, h.watched_at)).collect::<Vec<_>>(), l.positions.clone());
        l.merge_remote(&feed, NOW + 60);
        assert_eq!(before, (l.history.iter().map(|h| (h.video.id.clone(), h.watched_at)).collect::<Vec<_>>(), l.positions.clone()));
    }

    #[test]
    fn watched_further_on_another_device_wins() {
        let mut l = Library::default();
        l.history.push(HistoryEntry { video: video("aaaaaaaaaaa", 600), watched_at: NOW - 5000 });
        l.history.insert(0, HistoryEntry { video: video("zzzzzzzzzzz", 100), watched_at: NOW - 100 });
        l.positions.insert("aaaaaaaaaaa".into(), (60_000, 600_000));
        // TubeCtrl reported 10 %: that is what YouTube has.
        l.reported("aaaaaaaaaaa", 60_000, 600_000);
        assert_eq!(l.yt_seen.get("aaaaaaaaaaa"), Some(&10));
        assert!(!l.remote_changed("aaaaaaaaaaa", Some(10)) && !l.remote_changed("aaaaaaaaaaa", Some(11)) && l.remote_changed("aaaaaaaaaaa", Some(40)));
        // YouTube now says 40 %: watched on the TV since. Its position is the newer one, and the video moves to the top.
        l.merge_remote(&[remote("aaaaaaaaaaa", 600, Some(40), None)], NOW);
        assert_eq!(l.resume_at("aaaaaaaaaaa"), Some(240_000));
        assert_eq!(l.history[0].video.id, "aaaaaaaaaaa");
        // Watched to the end elsewhere: finished here too (nothing to resume).
        l.merge_remote(&[remote("aaaaaaaaaaa", 600, Some(100), None)], NOW + 10);
        assert_eq!(l.resume_at("aaaaaaaaaaa"), None);
        assert_eq!(l.positions.get("aaaaaaaaaaa"), Some(&(600_000, 600_000)));
    }

    #[test]
    fn a_newer_position_on_this_phone_stays() {
        let mut l = Library::default();
        l.merge_remote(&[remote("aaaaaaaaaaa", 600, Some(40), None)], NOW);
        // Watched on here to 80 %, the report didn't get through; YouTube still says 40 %: unchanged there, so the phone's stays.
        l.positions.insert("aaaaaaaaaaa".into(), (480_000, 600_000));
        l.merge_remote(&[remote("aaaaaaaaaaa", 600, Some(40), None)], NOW + 100);
        assert_eq!(l.resume_at("aaaaaaaaaaa"), Some(480_000));
    }

    #[test]
    fn removed_only_here_stays_away_until_watched_again() {
        let feed = [remote("aaaaaaaaaaa", 600, Some(40), None), remote("ccccccccccc", 300, None, None)];
        let mut l = Library::default();
        l.merge_remote(&feed, NOW);
        l.remove_history("aaaaaaaaaaa");
        assert!(l.yt_hidden.contains("aaaaaaaaaaa"));
        // Still on YouTube, unchanged: not brought back.
        l.merge_remote(&feed, NOW + 10);
        assert!(!l.history.iter().any(|h| h.video.id == "aaaaaaaaaaa"));
        // Watched further on another device: it is history again.
        l.merge_remote(&[remote("aaaaaaaaaaa", 600, Some(70), None)], NOW + 20);
        assert!(l.history.iter().any(|h| h.video.id == "aaaaaaaaaaa"));
        assert_eq!(l.resume_at("aaaaaaaaaaa"), Some(420_000));
        // Cleared only here: what YouTube still has (and says how far) doesn't come back.
        l.clear_all_history();
        let feed = [remote("aaaaaaaaaaa", 600, Some(70), None), remote("ccccccccccc", 300, None, None)];
        l.merge_remote(&feed, NOW + 30);
        assert_eq!(l.history.iter().map(|h| h.video.id.as_str()).collect::<Vec<_>>(), ["ccccccccccc"]);
        // Removed or cleared on YouTube too: forgotten altogether.
        l.forget_remote(None);
        assert!(l.yt_seen.is_empty() && l.yt_hidden.is_empty());
    }

    #[test]
    fn resume_from_the_account() {
        assert_eq!(resume_from_percent(Some(50), Some(600)), Some(300_000));
        for (p, d) in [(Some(100), Some(600)), (Some(97), Some(600)), (None, Some(600)), (Some(50), None), (Some(50), Some(20)), (Some(1), Some(300))] {
            assert_eq!(resume_from_percent(p, d), None);
        }
    }
}
