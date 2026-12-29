// SPDX-License-Identifier: GPL-3.0-only
//! The app's settings: a JSON file in ~/.config/tubectrl. Nothing secret is in here.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

use serde::{Deserialize, Serialize};

/// Picture heights offered (0 = automatic).
pub const QUALITIES: [u32; 9] = [0, 144, 240, 360, 480, 720, 1080, 1440, 2160];
pub const SPEEDS: [f64; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];
pub const CAPTION_SIZES: [u32; 5] = [75, 100, 125, 150, 200];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Prefs {
    /// TubeCtrl may keep running with the window closed (new-video checks, background playback).
    pub run_in_background: bool,
    /// Keep a small technical playback log (for bug reports). Off unless you turn it on.
    pub playback_diagnostics: bool,
    /// "system", "light", "dark" or "black".
    pub theme: String,
    /// The tones come from the phone's accent colour instead of TubeCtrl's red.
    pub wallpaper_colour: bool,
    /// Solid panels instead of glass.
    pub reduce_transparency: bool,
    /// App lock: "IMMEDIATELY", "MINUTE_1", "MINUTES_5", "MINUTES_15", "HOUR_1" or "RESTART".
    pub lock_timeout: String,

    // Playback
    /// Highest picture on Wi-Fi and on mobile data (0 = automatic: 1080 / 480).
    pub quality_wifi: u32,
    pub quality_mobile: u32,
    /// "h264" (hardware decoding, up to 1080p), "av1" (software, up to 4K) or "any".
    pub codec: String,
    pub default_speed: f64,
    /// Keep playing with the window closed or the screen off (off unless you turned it on: closing
    /// the window stops playback and quits, like YouTube without Premium).
    pub background_play: bool,
    /// You set Background playback yourself (1.0.0 had it on by default: that doesn't count).
    pub background_play_chosen: bool,
    /// Start new videos as sound only.
    pub audio_only: bool,
    pub autoplay_next: bool,
    /// The next Short comes by itself when one ends.
    pub auto_scroll_shorts: bool,
    pub resume: bool,
    pub seek_step_seconds: u32,
    pub gestures: bool,
    /// "" = off, "auto" = your language when there is one, else a language code.
    pub captions: String,
    pub caption_size: u32,
    /// Auto-generated captions count too.
    pub captions_auto: bool,
    pub hw_decoding: bool,
    /// "auto" or one client to try first (yt/clients.rs).
    pub player_client: String,
    /// A Piped or Invidious instance asked when YouTube itself fails ("" = none).
    pub fallback_instance: String,

    // SponsorBlock, RYD, DeArrow
    pub sb_enabled: bool,
    /// Category → "auto", "auto_once", "manual", "show" or "off".
    pub sb_actions: BTreeMap<String, String>,
    pub sb_server: String,
    /// Segments shorter than this (ms) are left alone.
    pub sb_min_ms: u32,
    /// Show "Skipped sponsor  Undo" after an automatic skip.
    pub sb_notice: bool,
    /// Tell SponsorBlock a segment was skipped (anonymous view counter).
    pub sb_count_skips: bool,
    /// Colour segments on the seek bar.
    pub sb_markers: bool,
    pub ryd_enabled: bool,
    pub dearrow_titles: bool,
    pub dearrow_thumbnails: bool,

    // Content
    /// Shorts in Home, Subscriptions and channel lists.
    pub show_shorts_in_feeds: bool,
    /// Home's shelves from YouTube's topic channels (Music, Gaming, News, Sports, Live).
    pub home_explore: bool,
    /// Related videos of what you watched last, on Home.
    pub home_related: bool,
    pub history_enabled: bool,
    /// Signed in: also tell your YouTube account what you watch and how far (its history and the
    /// resume point on your other devices). Off unless you turn it on: "Watch history" itself is
    /// "on this phone only".
    pub sync_history: bool,
    /// Signed in: fetch videos with your account (YouTube then sees what you play). Off unless you turn it on.
    pub account_fetch: bool,
    pub search_history: bool,
    /// The browser that had web links before TubeCtrl took them (desktop entry id).
    pub browser_id: String,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            run_in_background: true,
            playback_diagnostics: false,
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
            lock_timeout: "IMMEDIATELY".into(),
            quality_wifi: 0,
            quality_mobile: 0,
            codec: "h264".into(),
            default_speed: 1.0,
            background_play: false,
            background_play_chosen: false,
            audio_only: false,
            autoplay_next: true,
            auto_scroll_shorts: false,
            resume: true,
            seek_step_seconds: 10,
            gestures: true,
            captions: String::new(),
            caption_size: 100,
            captions_auto: false,
            hw_decoding: true,
            player_client: "auto".into(),
            fallback_instance: String::new(),
            sb_enabled: true,
            sb_actions: BTreeMap::new(),
            sb_server: String::new(),
            sb_min_ms: 0,
            sb_notice: true,
            sb_count_skips: false,
            sb_markers: true,
            ryd_enabled: true,
            dearrow_titles: false,
            dearrow_thumbnails: false,
            show_shorts_in_feeds: true,
            home_explore: true,
            home_related: true,
            history_enabled: true,
            sync_history: false,
            account_fetch: false,
            search_history: true,
            browser_id: String::new(),
        }
    }
}

impl Prefs {
    /// Seconds away before the app lock asks again; None = only after a restart.
    pub fn lock_timeout_secs(&self) -> Option<i64> {
        match self.lock_timeout.as_str() {
            "MINUTE_1" => Some(60),
            "MINUTES_5" => Some(300),
            "MINUTES_15" => Some(900),
            "HOUR_1" => Some(3600),
            "RESTART" => None,
            _ => Some(0),
        }
    }

    /// What SponsorBlock does with `cat` (the setting, or the default).
    pub fn sb_action(&self, cat: &str) -> String {
        self.sb_actions.get(cat).cloned().unwrap_or_else(|| crate::ext::sponsorblock::default_action(cat).to_string())
    }

    /// The highest picture to pick now (on mobile data its own limit).
    pub fn max_height(&self, metered: bool) -> u32 {
        let q = if metered { self.quality_mobile } else { self.quality_wifi };
        match (q, metered) {
            (0, true) => 480,
            (0, false) => 1080,
            (q, _) => q,
        }
    }
}

pub fn dir() -> PathBuf {
    gtk::glib::user_config_dir().join("tubectrl")
}

pub fn path() -> PathBuf {
    dir().join("settings.json")
}

/// The settings as they are now, one copy for all threads: a thread with an old copy of its own would go on with what was
/// changed long ago.
static CACHE: Mutex<Option<Prefs>> = Mutex::new(None);
/// One change at a time.
static CHANGING: Mutex<()> = Mutex::new(());

fn cache() -> MutexGuard<'static, Option<Prefs>> {
    CACHE.lock().unwrap_or_else(|e| e.into_inner())
}

thread_local! {
    static WATCHERS: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, std::rc::Weak<dyn Fn(&Prefs)>)>> = const { RefCell::new(Vec::new()) };
}

/// The settings (any thread may call it).
pub fn load() -> Prefs {
    if let Some(p) = cache().clone() {
        return p;
    }
    let p = read_fresh();
    // (Changed while it was read: that counts.)
    cache().get_or_insert(p).clone()
}

/// Reads the file again, without the cache (from Tokio threads).
pub fn read_fresh() -> Prefs {
    let mut p: Prefs = crate::intact::load(&path());
    if !p.background_play_chosen {
        p.background_play = false;
    }
    p
}

/// False: it couldn't be saved, which is said (saved.rs).
fn write(p: &Prefs) -> bool {
    let ok = crate::saved::json(p, |b| crate::intact::write(&path(), b));
    *cache() = Some(p.clone());
    ok
}

fn tell_watchers(p: &Prefs) {
    let list: Vec<_> = WATCHERS
        .try_with(|w| {
            let mut w = w.borrow_mut();
            w.retain(|(r, f)| r.upgrade().is_some() && f.strong_count() > 0);
            w.iter().filter_map(|(_, f)| f.upgrade()).collect()
        })
        .unwrap_or_default();
    for f in list {
        f(p);
    }
}

/// Changes the settings with `f` and saves them.
pub fn update(f: impl FnOnce(&mut Prefs)) -> Prefs {
    change(f).0
}

/// As [update], and whether it was saved.
pub fn change(f: impl FnOnce(&mut Prefs)) -> (Prefs, bool) {
    let one = CHANGING.lock();
    let mut p = load();
    f(&mut p);
    let ok = write(&p);
    // (Before the watchers: they may change something themselves.)
    drop(one);
    tell_watchers(&p);
    (p, ok)
}


#[cfg(test)]
mod tests {
    use super::Prefs;

    #[test]
    fn history_is_only_synced_with_youtube_when_switched_on() {
        assert!(!Prefs::default().sync_history);
        // Videos are only fetched with your account when you turn that on.
        assert!(!Prefs::default().account_fetch);
        // Settings saved by a version before the switch: off, whatever "Watch history" says.
        let old: Prefs = serde_json::from_str(r#"{"history_enabled":true}"#).unwrap();
        assert!(old.history_enabled && !old.sync_history);
    }
}
