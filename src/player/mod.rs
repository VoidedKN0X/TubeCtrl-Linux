// SPDX-License-Identifier: GPL-3.0-only
//! The player: what plays (a video, a Short, the queue), its streams, SponsorBlock skipping,
//! captions, speed, quality, sound only, the sleep timer, resume positions, background playback
//! with MPRIS (Phosh's lock screen and quick settings controls) and the watchdog that never leaves
//! an endless spinner (from JellyCtrl). One player exists at a time; the watch page, the Shorts
//! tab and the mini player all show it.

mod bar;
pub mod captions;
pub mod diag;
pub mod engine;
pub mod mini;
pub mod mpris;
pub mod relay;
pub mod screen;

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use crate::data::{library, prefs};
use crate::ext::sponsorblock::Segment;
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::window::Window;
use crate::yt::dash::Choice;
use crate::yt::models::Video;
use crate::yt::player::Streams;
use crate::yt::watch::WatchInfo;
use engine::{Engine, EngineState, LoadRequest};

/// No progress for this long while it should play: the stream or the pipeline is stuck.
const STALL_MS: i64 = 20_000;
/// A state change or seek this long on the engine's thread doesn't come back.
const STUCK_MS: i64 = 12_000;
/// Asked to play, ready to, but standing still in PAUSED this long: push it to PLAYING.
const KICK_MS: i64 = 3_000;
/// A video that has no length yet this long after starting is started again.
const START_MS: i64 = 7_000;
/// How often a video's addresses are asked for again after playback errors.
const MAX_ASKS: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The watch page (and the mini player).
    Video,
    /// The Shorts tab: loops, the next one is a swipe away.
    Short,
}

/// "Skipped: Sponsor  Undo" and the like.
#[derive(Clone, Debug)]
pub struct Notice {
    pub text: String,
    /// The segment to go back to with Undo.
    pub undo: Option<Segment>,
    pub until: i64,
}

/// Whether the page of a video is asked with your account (yt::watch), and so says your own rating.
fn asks_as_you() -> bool {
    let p = prefs::load();
    crate::data::account::signed_in() && (p.account_fetch || p.sync_history)
}

pub struct Player {
    pub win: Window,
    engine: RefCell<Rc<Engine>>,
    pub mode: Cell<Mode>,
    pub video: RefCell<Option<Video>>,
    pub streams: RefCell<Option<Streams>>,
    pub choice: RefCell<Option<Choice>>,
    pub watch: RefCell<Option<WatchInfo>>,
    /// The page around the video didn't load.
    pub watch_failed: Cell<bool>,
    /// The video whose page is being asked for.
    watch_asked: RefCell<Option<String>>,
    pub votes: RefCell<Option<crate::ext::Votes>>,
    pub segments: RefCell<Vec<Segment>>,
    /// Segments not to skip again (undone, or "skip once" done).
    skipped: RefCell<HashSet<String>>,
    pub notice: RefCell<Option<Notice>>,
    /// The segment you can skip with the button now.
    pub offer: RefCell<Option<Segment>>,
    muted_by_segment: Cell<bool>,
    pub queue: RefCell<Vec<Video>>,
    pub index: Cell<usize>,
    pub loading: Cell<bool>,
    pub error: RefCell<Option<String>>,
    pub audio_only: Cell<bool>,
    pub height_override: Cell<Option<u32>>,
    pub audio_track: RefCell<Option<String>>,
    pub speed: Cell<f64>,
    pub caption_lang: RefCell<Option<(String, Option<String>)>>,
    /// Turned off by hand for this video: they stay off when it's loaded again (another quality, software decoding).
    captions_off: Cell<bool>,
    captions: RefCell<Option<captions::Track>>,
    pub caption_text: RefCell<String>,
    /// Monotonic ms when the sleep timer stops playback; or at the end of this video.
    pub sleep_at: Cell<Option<i64>>,
    pub sleep_at_end: Cell<bool>,
    pub autoplay: Cell<bool>,
    /// Streams asked for before they are needed, and whose (the next Short).
    pub ahead: RefCell<Option<(String, Streams)>>,
    /// A Short has ended: true when the next one comes (else it repeats).
    pub short_ended: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    load_gen: Cell<u64>,
    listeners: RefCell<Vec<(gtk::glib::WeakRef<gtk::Widget>, Rc<dyn Fn()>)>>,
    closed: Cell<bool>,
    inhibit: Cell<u32>,
    last_saved: Cell<i64>,
    /// How often this video's addresses were asked for again after an error.
    reresolved: Cell<u32>,
    /// The relay's count of refused requests when this video was started.
    refusals: Cell<u32>,
    /// New addresses were asked for and aren't there yet.
    asking: Cell<bool>,
    // The watchdog (from JellyCtrl).
    progress_at: Cell<i64>,
    progress_sig: Cell<(i64, i32)>,
    recoveries: Cell<u32>,
    kicked_at: Cell<i64>,
    software_only: Cell<bool>,
    /// The hardware decoder gave an error in this video: software for the rest of it. The next one starts in hardware.
    software_now: Cell<bool>,
    shown_full_label: Cell<bool>,
    /// Signed in: this video was reported watched to your account.
    marked: Cell<bool>,
    // Reports to your YouTube account (only with "Sync watch history with YouTube" on): one id per
    // playback, the tracking addresses asked once per video, the last report's time.
    cpn: RefCell<String>,
    tracking: Rc<RefCell<Option<crate::yt::me::Tracking>>>,
    last_report: Cell<i64>,
    /// The error is YouTube's bot check: the screen offers what you can do about it.
    pub error_bot_check: Cell<bool>,
}

thread_local! {
    static ACTIVE: RefCell<Option<Rc<Player>>> = const { RefCell::new(None) };
}

/// How often a playing video's position is reported to your account.
const REPORT_MS: i64 = 60_000;
static REPORTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn now_ms() -> i64 {
    gtk::glib::monotonic_time() / 1000
}

/// The player, if one exists (something is loaded).
pub fn active() -> Option<Rc<Player>> {
    ACTIVE.try_with(|a| a.borrow().clone()).ok().flatten()
}

/// Something plays (or is paused) and should go on with the window closed.
pub fn is_playing_in_background() -> bool {
    active().is_some_and(|p| p.video.borrow().is_some() && !p.closed.get() && { let pr = prefs::load(); pr.background_play && pr.run_in_background })
}

fn hw_decoding_allowed() -> bool {
    crate::hook!("TUBECTRL_HW_DECODE").map(|v| v != "0").unwrap_or_else(|_| prefs::load().hw_decoding)
}

/// The player, made when there's none yet.
fn ensure(win: &Window) -> Option<Rc<Player>> {
    if let Some(p) = active() {
        return Some(p);
    }
    let hw = hw_decoding_allowed();
    let engine = match Engine::new(hw) {
        Ok(e) => e,
        Err(e) => {
            win.toast(&f("Playback error: {a0}", &[("a0", &e)]));
            return None;
        }
    };
    let p = Rc::new(Player {
        win: win.clone(),
        engine: RefCell::new(engine),
        mode: Cell::new(Mode::Video),
        video: RefCell::new(None),
        streams: RefCell::new(None),
        choice: RefCell::new(None),
        watch: RefCell::new(None),
        watch_failed: Cell::new(false),
        watch_asked: RefCell::new(None),
        votes: RefCell::new(None),
        segments: RefCell::new(vec![]),
        skipped: RefCell::new(HashSet::new()),
        notice: RefCell::new(None),
        offer: RefCell::new(None),
        muted_by_segment: Cell::new(false),
        queue: RefCell::new(vec![]),
        index: Cell::new(0),
        loading: Cell::new(false),
        error: RefCell::new(None),
        audio_only: Cell::new(prefs::load().audio_only),
        height_override: Cell::new(None),
        audio_track: RefCell::new(None),
        speed: Cell::new(prefs::load().default_speed),
        caption_lang: RefCell::new(None),
        captions_off: Cell::new(false),
        captions: RefCell::new(None),
        caption_text: RefCell::new(String::new()),
        sleep_at: Cell::new(None),
        sleep_at_end: Cell::new(false),
        autoplay: Cell::new(prefs::load().autoplay_next),
        ahead: RefCell::new(None),
        short_ended: RefCell::new(None),
        load_gen: Cell::new(0),
        listeners: RefCell::new(vec![]),
        closed: Cell::new(false),
        inhibit: Cell::new(0),
        last_saved: Cell::new(0),
        reresolved: Cell::new(0),
        refusals: Cell::new(0),
        asking: Cell::new(false),
        progress_at: Cell::new(now_ms()),
        progress_sig: Cell::new((0, 0)),
        recoveries: Cell::new(0),
        kicked_at: Cell::new(0),
        software_only: Cell::new(!hw),
        software_now: Cell::new(false),
        shown_full_label: Cell::new(false),
        marked: Cell::new(false),
        cpn: RefCell::new(crate::yt::me::new_cpn()),
        tracking: Rc::new(RefCell::new(None)),
        last_report: Cell::new(0),
        error_bot_check: Cell::new(false),
    });
    ACTIVE.with(|a| a.replace(Some(p.clone())));
    p.wire_engine();
    {
        let w = Rc::downgrade(&p);
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(250), move || match w.upgrade() {
            Some(p) if !p.closed.get() => {
                p.tick();
                gtk::glib::ControlFlow::Continue
            }
            _ => gtk::glib::ControlFlow::Break,
        });
    }
    mpris::start();
    mini::follow();
    test_hooks(&p);
    Some(p)
}

/// For checking on a device (test instance only): TUBECTRL_TEST_SEEKS="8:600000,20:30000" seeks to
/// 600000 ms after 8 s, then to 30000 ms after 20 s; TUBECTRL_TEST_HANG=20 hangs the engine's
/// thread after 20 s (the watchdog takes over).
fn test_hooks(p: &Rc<Player>) {
    if !crate::test_mode() {
        return;
    }
    for (secs, ms) in crate::hook!("TUBECTRL_TEST_SEEKS").unwrap_or_default().split(',').filter_map(|s| s.split_once(':')).filter_map(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<i64>().ok()?))) {
        let w = Rc::downgrade(p);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(secs), move || {
            if let Some(p) = w.upgrade() {
                tracing::info!("test: seek to {ms} ms");
                p.seek_to(ms);
            }
        });
    }
    // TUBECTRL_TEST_HWFAIL="8,20": the hardware decoder gives an error after 8 s and after 20 s ("8:close": and the
    // player is closed at that moment; "8:other": and another video opened).
    for (secs, then) in crate::hook!("TUBECTRL_TEST_HWFAIL").unwrap_or_default().split(',').map(|s| s.split_once(':').unwrap_or((s, ""))).filter_map(|(s, then)| Some((s.parse::<u64>().ok()?, then.to_string()))) {
        let w = Rc::downgrade(p);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(secs), move || {
            if let Some(p) = w.upgrade() {
                tracing::info!("test: decoder error, hardware {}", p.engine().may_use_hw());
                p.engine().test_hw_error();
                match then.as_str() {
                    "close" => stop(),
                    "other" => p.load(&Video { id: "jNQXAC9IVRw".into(), ..Default::default() }, None),
                    _ => {}
                }
            }
        });
    }
    // TUBECTRL_TEST_QUALITY="8:360,16:auto" chooses a quality as the menu does.
    for (secs, h) in crate::hook!("TUBECTRL_TEST_QUALITY").unwrap_or_default().split(',').filter_map(|s| s.split_once(':')).filter_map(|(a, b)| Some((a.parse::<u64>().ok()?, b.parse::<u32>().ok()))) {
        let w = Rc::downgrade(p);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(secs), move || {
            if let Some(p) = w.upgrade() {
                tracing::info!("test: quality {h:?}");
                p.set_quality(h);
            }
        });
    }
    // TUBECTRL_TEST_STATS=2 writes the engine's state to the diagnostics log every 2 s.
    if let Some(secs) = crate::hook!("TUBECTRL_TEST_STATS").ok().and_then(|v| v.parse::<u32>().ok()) {
        let w = Rc::downgrade(p);
        gtk::glib::timeout_add_seconds_local(secs.max(1), move || match w.upgrade() {
            Some(p) if !p.closed.get() => {
                let st = p.state();
                diag::log("state", &format!("pos={}s playing={} {}", st.position_ms / 1000, st.play_when_ready, p.engine().diag_stats()));
                let id = p.current_video().map(|v| v.id).unwrap_or_default();
                let (hw, subtitle, error) = (p.engine().may_use_hw(), p.caption_lang.borrow().is_some(), p.error.borrow().clone());
                tracing::info!("test: {id} pos={} playing={} hw={hw} speed={} volume={} subtitle={subtitle} track={:?} error={error:?}", st.position_ms, st.play_when_ready, st.speed, p.engine().volume(), p.audio_track.borrow());
                gtk::glib::ControlFlow::Continue
            }
            _ => gtk::glib::ControlFlow::Break,
        });
    }
    // TUBECTRL_TEST_VOLUME=3: quiet, for checking the sound on a device at night.
    if let Some(v) = crate::hook!("TUBECTRL_TEST_VOLUME").ok().and_then(|v| v.parse::<i32>().ok()) {
        p.engine().set_volume(v);
    }
    if let Some(secs) = crate::hook!("TUBECTRL_TEST_HANG").ok().and_then(|v| v.parse::<u64>().ok()) {
        let w = Rc::downgrade(p);
        gtk::glib::timeout_add_local_once(std::time::Duration::from_secs(secs), move || {
            if let Some(p) = w.upgrade() {
                tracing::info!("test: engine hangs");
                p.engine().test_hang();
            }
        });
    }
}

// ---------------------------------------------------------------- the interface for the rest of the app

/// Opens the watch page for `v` and plays it (from `start_s`, else where you left off).
pub fn play(win: &Window, v: &Video, start_s: Option<u32>) {
    play_list(win, vec![v.clone()], 0, start_s);
}

/// Plays `list` from `index` (a playlist, the queue) on the watch page.
pub fn play_list(win: &Window, list: Vec<Video>, index: usize, start_s: Option<u32>) {
    let Some(p) = ensure(win) else { return };
    p.mode.set(Mode::Video);
    p.queue.replace(list);
    p.index.set(index);
    let v = p.queue.borrow().get(index).cloned();
    if let Some(v) = v {
        p.load(&v, start_s.map(|s| s as i64 * 1000));
    }
    screen::open(win, &p);
}

/// Plays a Short in the Shorts tab (no watch page).
pub fn play_short(win: &Window, v: &Video) -> Option<Rc<Player>> {
    let p = ensure(win)?;
    p.mode.set(Mode::Short);
    p.queue.replace(vec![v.clone()]);
    p.index.set(0);
    p.load(v, Some(0));
    Some(p)
}

/// Adds `v` after what plays now ("Play next") or at the end ("Add to queue").
pub fn enqueue(win: &Window, v: &Video, next: bool) {
    match active().filter(|p| p.video.borrow().is_some() && p.mode.get() == Mode::Video) {
        Some(p) => {
            let at = (p.index.get() + 1).min(p.queue.borrow().len());
            if next {
                p.queue.borrow_mut().insert(at, v.clone());
            } else {
                p.queue.borrow_mut().push(v.clone());
            }
            p.changed();
            win.toast(if next { t("Plays next") } else { t("Added to the queue") });
        }
        None => play(win, v, None),
    }
}

/// Pauses what plays (the window went away or the screen locked, without Background playback).
pub fn pause_for_background() {
    if let Some(p) = active() {
        if p.state().play_when_ready {
            tracing::info!("pause: no background playback");
            p.set_playing(false);
        }
    }
}

/// Without Background playback, locking the screen pauses (Phosh's org.gnome.ScreenSaver says
/// when it locks; the window isn't told).
pub fn pause_on_screen_lock() {
    use gtk::gio;
    let Ok(conn) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    #[allow(deprecated)]
    let _ = conn.signal_subscribe(None, Some("org.gnome.ScreenSaver"), Some("ActiveChanged"), Some("/org/gnome/ScreenSaver"), None, gio::DBusSignalFlags::NONE, |_, _, _, _, _, params| {
        let locked = params.get::<(bool,)>().map(|(b,)| b).unwrap_or(false);
        if locked && !prefs::load().background_play {
            pause_for_background();
        }
    });
}

/// Stops and forgets what plays (the mini player's ×, Stop on the lock screen).
pub fn stop() {
    if let Some(p) = active() {
        p.shutdown();
    }
}

impl Player {
    /// Calls `f` whenever something on screen should change, while `owner` is alive.
    pub fn listen(&self, owner: &impl gtk::prelude::IsA<gtk::Widget>, f: impl Fn() + 'static) {
        use gtk::prelude::*;
        self.listeners.borrow_mut().push((owner.upcast_ref::<gtk::Widget>().downgrade(), Rc::new(f)));
    }

    pub fn changed(&self) {
        let list: Vec<_> = {
            let mut l = self.listeners.borrow_mut();
            l.retain(|(w, _)| w.upgrade().is_some());
            l.iter().map(|(_, f)| f.clone()).collect()
        };
        for f in list {
            f();
        }
        mpris::update(&mpris_state(self));
    }

    /// Copies of what plays. Always through these before loading again: in
    /// `if let Some(s) = self.streams.borrow().clone() { … }` the borrow lasts for the whole block, and
    /// `start`/`load` put new values in the same cells (that was the crash on choosing a quality).
    fn current_streams(&self) -> Option<Streams> {
        self.streams.borrow().clone()
    }
    fn current_video(&self) -> Option<Video> {
        self.video.borrow().clone()
    }

    pub fn state(&self) -> EngineState {
        self.engine().state()
    }

    /// The engine playing now (a new one replaces it when it got stuck).
    pub fn engine(&self) -> Rc<Engine> {
        self.engine.borrow().clone()
    }

    pub fn is_live(&self) -> bool {
        self.streams.borrow().as_ref().is_some_and(|s| s.live) || self.engine().is_live()
    }

    fn wire_engine(self: &Rc<Self>) {
        let w = Rc::downgrade(self);
        self.engine().set_on_change(move || {
            if let Some(p) = w.upgrade() {
                p.on_engine_change();
            }
        });
    }

    fn on_engine_change(self: &Rc<Self>) {
        let st = self.state();
        if let Some(e) = st.error.clone() {
            if self.asking.get() {
                return;
            }
            if self.engine().hw_failed() {
                // The error of a video that is being left.
                if self.loading.get() || self.streams.borrow().is_none() {
                    return;
                }
                if !self.software_now.replace(true) {
                    self.go_on_in_software();
                    return;
                }
            }
            // Addresses expire after some hours, and YouTube may refuse one: ask again, twice at most.
            if self.reresolved.get() < MAX_ASKS && self.error.borrow().is_none() {
                tracing::warn!("player: playback error ({e}), asking YouTube again");
                self.ask_again(st.position_ms);
                return;
            }
            if self.error.borrow().is_none() {
                self.error.replace(Some(e));
            }
        }
        if st.ended {
            self.on_ended();
        }
        // The screen stays on only while a video plays: pausing (or Shorts pausing when you leave
        // their tab) lets the phone dim and lock again; so does an error. Shorts loop, so their end
        // doesn't count.
        let want = st.play_when_ready && st.error.is_none() && !self.closed.get() && (!st.ended || self.mode.get() == Mode::Short);
        if want != (self.inhibit.get() != 0) {
            self.keep_awake(want);
        }
        self.changed();
    }

    /// New addresses for this video, from another of our clients first: the one that gave the refused
    /// or broken ones mostly gets the same answer again.
    fn ask_again(self: &Rc<Self>, pos: i64) {
        // The old pipeline may report more than one error: one question is enough.
        if self.asking.replace(true) {
            return;
        }
        self.reresolved.set(self.reresolved.get() + 1);
        diag::log("error", &format!("action=re-resolve pos={}s", pos / 1000));
        let Some(v) = self.current_video() else { return };
        if let Some(s) = self.current_streams() {
            crate::yt::clients::refused(&v.id, &s.source);
        }
        let me = self.clone();
        gtk::glib::idle_add_local_once(move || me.load(&v, Some(pos)));
    }

    /// The hardware decoder gave an error (seen on the phone at a jump in an H.264 Baseline video of 640 x 360; asking
    /// YouTube again changed nothing, the picture stayed black): the same streams go on from there with software decoding.
    fn go_on_in_software(self: &Rc<Self>) {
        self.asking.set(true);
        let (me, generation) = (self.clone(), self.load_gen.get());
        gtk::glib::idle_add_local_once(move || {
            // Another video was opened, or the player was closed, in between.
            if me.load_gen.get() != generation || me.closed.get() {
                return;
            }
            // (Now, not when the error came: a jump or a tap on pause in between counts.)
            let st = me.state();
            diag::log("error", &format!("action=software pos={}s", st.position_ms / 1000));
            me.replace_engine();
            me.asking.set(false);
            if let Some(s) = me.current_streams() {
                me.start(s, st.position_ms, generation);
                if !st.play_when_ready {
                    me.engine().pause();
                }
            }
        });
    }

    /// Whether what plays now may be decoded in hardware.
    fn wants_hw(&self) -> bool {
        !self.software_only.get() && !self.software_now.get()
    }

    /// Leaves the current engine behind (its thread may never come back from a stuck decoder) and
    /// starts over with a new one.
    fn replace_engine(self: &Rc<Self>) {
        let old = self.engine();
        let new = match Engine::new(self.wants_hw()) {
            Ok(e) => e,
            Err(e) => {
                tracing::warn!("player: no new engine: {e}");
                return;
            }
        };
        new.set_volume(old.volume());
        new.set_muted(old.muted());
        old.release();
        self.engine.replace(new);
        self.wire_engine();
        self.progress_at.set(now_ms());
        self.changed();
    }

    /// Loads `v` (resolving its streams) and plays it from `start_ms` (None: where you left off).
    pub fn load(self: &Rc<Self>, v: &Video, start_ms: Option<i64>) {
        let generation = self.load_gen.get() + 1;
        self.load_gen.set(generation);
        let same = self.video.borrow().as_ref().is_some_and(|x| x.id == v.id);
        if !same {
            self.asking.set(false);
            self.report_watched();
            self.marked.set(false);
            self.tracking.replace(None);
            self.cpn.replace(crate::yt::me::new_cpn());
            self.save_position();
            self.streams.replace(None);
            self.watch.replace(None);
            self.votes.replace(None);
            self.segments.replace(vec![]);
            self.skipped.borrow_mut().clear();
            self.captions.replace(None);
            self.caption_text.replace(String::new());
            self.audio_track.replace(None);
            self.height_override.set(None);
            self.shown_full_label.set(false);
            self.recoveries.set(0);
            self.reresolved.set(0);
            self.software_now.set(false);
            self.captions_off.set(false);
            // The next Short: the one swiped away stops now, not when the next one's streams are known.
            if self.mode.get() == Mode::Short {
                self.engine().halt();
            }
        }
        self.video.replace(Some(v.clone()));
        self.notice.replace(None);
        self.offer.replace(None);
        self.loading.set(true);
        self.error.replace(None);
        if self.mode.get() == Mode::Video {
            library::watched(v);
        }
        self.keep_awake(true);
        self.changed();
        self.error_bot_check.set(false);
        let resume = if self.mode.get() == Mode::Short { Some(0) } else { start_ms.or_else(|| library::resume_for(v, crate::data::account::signed_in() && prefs::load().sync_history)) };
        let me = self.clone();
        let vid = v.id.clone();
        let ahead = self.ahead.take().filter(|(id, _)| !same && *id == vid);
        rt::spawn_local(async move {
            let id2 = vid.clone();
            let r = match ahead {
                Some((_, s)) => Ok(s),
                None => rt::run(async move { crate::yt::player::streams(&id2).await }).await,
            };
            if me.load_gen.get() != generation || me.closed.get() {
                return;
            }
            me.asking.set(false);
            match r {
                Ok(s) => me.start(s, resume.unwrap_or(0), generation),
                Err(e) => {
                    me.loading.set(false);
                    let bot = e.downcast_ref::<crate::yt::YtError>().is_some_and(|y| y.bot_check);
                    me.error_bot_check.set(bot);
                    me.error.replace(Some(if bot { t("YouTube won't play this here: it asks for proof that you're not a robot.").to_string() } else { crate::ui::util::humanize(&e) }));
                    me.changed();
                }
            }
        });
        if !same {
            self.fetch_extras(&v.id, generation);
        }
        // (In Shorts only your own rating is needed at once; the description asks for the page itself.)
        if self.mode.get() == Mode::Video || asks_as_you() {
            self.ask_watch();
        }
    }

    fn start(self: &Rc<Self>, s: Streams, start_ms: i64, generation: u64) {
        // Fill in what the list didn't know (a link, an import).
        if let Some(v) = self.video.borrow_mut().as_mut() {
            if v.title.is_empty() {
                v.title = s.title.clone();
            }
            if v.channel.is_empty() {
                v.channel = s.author.clone();
            }
            if v.channel_id.is_empty() {
                v.channel_id = s.channel_id.clone();
            }
            if v.duration_s.is_none() && s.length_s > 0 {
                v.duration_s = Some(s.length_s);
            }
            v.live = s.live;
        }
        if self.mode.get() == Mode::Video {
            if let Some(v) = self.current_video() {
                library::watched(&v);
            }
        }
        if s.upcoming && s.formats.is_empty() && s.hls.is_none() {
            self.loading.set(false);
            self.error.replace(Some(t("This live stream or premiere hasn't started yet").into()));
            self.streams.replace(Some(s));
            self.changed();
            return;
        }
        let p = prefs::load();
        let metered = crate::data::network::state() == crate::data::network::Net::Metered;
        let max_h = self.height_override.get().unwrap_or_else(|| p.max_height(metered));
        let (uri, choice) = match () {
            _ if s.live => (s.hls.clone().unwrap_or_default(), Choice { video: None, audio: None }),
            _ => {
                let c = crate::yt::dash::choose(&s, max_h, &p.codec, self.audio_only.get(), self.audio_track.borrow().as_deref());
                // GStreamer fetches the streams through the relay (same route as the request that
                // got them, the client's user agent).
                let ua = crate::yt::clients::user_agent_of(&s.source).unwrap_or_default();
                let mut relayed = c.clone();
                for f in [&mut relayed.video, &mut relayed.audio].into_iter().flatten() {
                    f.url = relay::local_url(&f.url, &ua);
                }
                match crate::yt::dash::uri(&s, &relayed) {
                    Ok(u) => (u, c),
                    Err(_) => (s.hls.clone().unwrap_or_default(), c),
                }
            }
        };
        if uri.is_empty() {
            self.loading.set(false);
            self.error.replace(Some(t("YouTube didn't hand out this video's streams").into()));
            self.streams.replace(Some(s));
            self.changed();
            return;
        }
        let (_, why) = crate::yt::player::last_account();
        diag::log("load", &format!("{}{}", diag::describe(&s.source, &choice, start_ms, s.live), if why.is_empty() || why == "account" { String::new() } else { format!(" account={why}") }));
        let live = s.live;
        self.choice.replace(Some(choice));
        let caption_tracks = s.captions.clone();
        self.streams.replace(Some(s));
        self.progress_at.set(now_ms());
        self.refusals.set(relay::refusals());
        let (start_ms, speed) = if live { (0, 1.0) } else { (start_ms, self.speed.get()) };
        let video = live || self.choice.borrow().as_ref().is_some_and(|c| c.video.is_some());
        if self.engine().spent() || self.engine().may_use_hw() != self.wants_hw() {
            self.replace_engine();
        }
        self.engine().load(LoadRequest { url: uri, start_ms, paused: false, speed, video });
        self.loading.set(false);
        // Captions as set (or as chosen for the previous video).
        if self.caption_lang.borrow().is_none() && !self.captions_off.get() {
            if let Some(choice) = pick_caption(&caption_tracks) {
                self.caption_lang.replace(Some(choice));
            }
        }
        self.load_captions(generation);
        self.changed();
    }

    /// SponsorBlock segments, Return YouTube Dislike votes and the watch page details, side by side.
    fn fetch_extras(self: &Rc<Self>, id: &str, generation: u64) {
        let p = prefs::load();
        if p.sb_enabled {
            let (me, id) = (self.clone(), id.to_string());
            rt::spawn_local(async move {
                let r = rt::run(async move { crate::ext::sponsorblock::segments(&id).await }).await;
                if me.load_gen.get() == generation {
                    match r {
                        Ok(s) => {
                            tracing::info!("sponsorblock: {} segments", s.len());
                            me.segments.replace(s);
                            me.changed();
                        }
                        Err(e) => tracing::warn!("sponsorblock: {e}"),
                    }
                }
            });
        }
        if p.ryd_enabled {
            let (me, id) = (self.clone(), id.to_string());
            rt::spawn_local(async move {
                let r = rt::run(async move { crate::ext::votes(&id).await }).await;
                if me.load_gen.get() == generation {
                    if let Ok(Some(v)) = r {
                        me.votes.replace(Some(v));
                        me.changed();
                    }
                }
            });
        }
    }

    /// The page around the video: details, your own rating, related videos, comments. Once per video.
    pub fn ask_watch(self: &Rc<Self>) {
        let Some(id) = self.video.borrow().as_ref().map(|v| v.id.clone()) else { return };
        if self.watch.borrow().is_some() || self.watch_asked.borrow().as_ref() == Some(&id) {
            return;
        }
        self.watch_asked.replace(Some(id.clone()));
        self.watch_failed.set(false);
        let (me, as_you, taps) = (self.clone(), asks_as_you(), crate::ui::rating::taps(&id));
        rt::spawn_local(async move {
            let i = id.clone();
            let r = rt::run(async move { crate::yt::watch::info(&i).await }).await;
            if me.watch_asked.borrow().as_ref() == Some(&id) {
                me.watch_asked.replace(None);
            }
            if let (Ok(w), true) = (&r, as_you) {
                crate::ui::rating::learn(&id, &w.my_rating, taps);
            }
            if me.closed.get() || me.video.borrow().as_ref().map(|v| &v.id) != Some(&id) {
                return;
            }
            match r {
                Ok(w) => {
                    me.watch.replace(Some(w));
                }
                Err(e) => {
                    tracing::warn!("watch page: {e}");
                    me.watch_failed.set(true);
                }
            }
            me.changed();
        });
    }

    fn load_captions(self: &Rc<Self>, generation: u64) {
        self.captions.replace(None);
        self.caption_text.replace(String::new());
        let Some((lang, translate)) = self.caption_lang.borrow().clone() else { return };
        let track = self.streams.borrow().as_ref().and_then(|s| s.captions.iter().find(|c| c.lang == lang).or_else(|| s.captions.iter().find(|c| c.lang.starts_with(&lang))).cloned());
        let Some(track) = track else { return };
        let me = self.clone();
        rt::spawn_local(async move {
            let r = rt::run(async move { captions::fetch(&track.url, translate.as_deref()).await }).await;
            if me.load_gen.get() == generation {
                match r {
                    Ok(t) => me.captions.replace(Some(t)),
                    Err(e) => {
                        tracing::warn!("captions: {e}");
                        None
                    }
                };
            }
        });
    }

    /// Captions in `lang` (translated into `translate`), or off with None.
    pub fn set_captions(self: &Rc<Self>, choice: Option<(String, Option<String>)>) {
        self.captions_off.set(choice.is_none());
        self.caption_lang.replace(choice);
        self.load_captions(self.load_gen.get());
        self.changed();
    }

    /// Reloads the same video where it is (another quality, sound only, another audio track).
    pub fn reload_here(self: &Rc<Self>) {
        let st = self.state();
        if let Some(s) = self.current_streams() {
            let g = self.load_gen.get();
            self.start(s, st.position_ms, g);
            // Paused stays paused.
            if !st.play_when_ready && !st.ended {
                self.engine().pause();
            }
        }
    }

    pub fn set_audio_only(self: &Rc<Self>, on: bool) {
        if self.audio_only.get() == on {
            return;
        }
        self.audio_only.set(on);
        if !self.is_live() {
            self.reload_here();
        }
        self.changed();
    }

    pub fn set_quality(self: &Rc<Self>, height: Option<u32>) {
        self.height_override.set(height);
        self.reload_here();
    }

    pub fn set_audio_track(self: &Rc<Self>, track: Option<String>) {
        self.audio_track.replace(track);
        self.reload_here();
    }

    pub fn set_speed(&self, s: f64) {
        self.speed.set(s);
        if !self.is_live() {
            self.engine().set_speed(s);
        }
        self.changed();
    }

    pub fn toggle_play(&self) {
        let e = self.engine();
        if e.state().play_when_ready {
            e.pause();
            // Paused: where you are goes to your account now (another device can continue from here).
            if self.marked.get() {
                self.report_watched();
            }
        } else {
            e.play();
        }
        self.changed();
    }

    pub fn set_playing(&self, on: bool) {
        let e = self.engine();
        if on { e.play() } else { e.pause() }
        if !on && self.marked.get() {
            self.report_watched();
        }
        self.changed();
    }

    pub fn seek_to(&self, ms: i64) {
        self.engine().seek_to(ms);
        mpris::seeked(ms);
        self.changed();
    }

    pub fn seek_by(&self, delta: i64) {
        let st = self.state();
        let to = (st.position_ms + delta).clamp(0, st.duration_ms.max(0));
        self.seek_to(to);
    }

    pub fn has_next(&self) -> bool {
        self.index.get() + 1 < self.queue.borrow().len() || (self.autoplay.get() && self.related_next().is_some())
    }

    fn related_next(&self) -> Option<Video> {
        let w = self.watch.borrow();
        let played: HashSet<String> = self.queue.borrow().iter().map(|v| v.id.clone()).collect();
        w.as_ref()?.related.iter().find(|v| !played.contains(&v.id) && !v.live && !v.short).cloned()
    }

    pub fn next(self: &Rc<Self>) {
        let i = self.index.get() + 1;
        let next = self.queue.borrow().get(i).cloned();
        match next {
            Some(v) => {
                self.index.set(i);
                self.load(&v, None);
            }
            None => {
                if let Some(v) = self.related_next() {
                    self.queue.borrow_mut().push(v.clone());
                    self.index.set(i);
                    self.load(&v, None);
                }
            }
        }
    }

    pub fn previous(self: &Rc<Self>) {
        if self.state().position_ms > 5_000 || self.index.get() == 0 {
            self.seek_to(0);
            return;
        }
        let i = self.index.get() - 1;
        let v = self.queue.borrow().get(i).cloned();
        if let Some(v) = v {
            self.index.set(i);
            self.load(&v, None);
        }
    }

    pub fn jump_to(self: &Rc<Self>, i: usize) {
        let v = self.queue.borrow().get(i).cloned();
        if let Some(v) = v {
            self.index.set(i);
            self.load(&v, None);
        }
    }

    pub fn remove_from_queue(self: &Rc<Self>, i: usize) {
        if i == self.index.get() || i >= self.queue.borrow().len() {
            return;
        }
        self.queue.borrow_mut().remove(i);
        if i < self.index.get() {
            self.index.set(self.index.get() - 1);
        }
        self.changed();
    }

    /// Shorts loop, like on YouTube.
    pub fn short_again(&self) {
        self.engine().seek_to(0);
        self.engine().play();
    }

    fn on_ended(self: &Rc<Self>) {
        if self.mode.get() == Mode::Short {
            let next = self.short_ended.borrow().clone();
            if !next.is_some_and(|f| f()) {
                self.short_again();
            }
            return;
        }
        self.save_position();
        if self.sleep_at_end.replace(false) {
            self.sleep_at.set(None);
            self.keep_awake(false);
            return;
        }
        if self.index.get() + 1 < self.queue.borrow().len() || self.autoplay.get() {
            let me = self.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || {
                if me.state().ended {
                    me.next();
                }
            });
        } else {
            self.keep_awake(false);
        }
    }

    pub fn retry(self: &Rc<Self>) {
        let v = self.video.borrow().clone();
        if let Some(v) = v {
            self.reresolved.set(0);
            self.recoveries.set(0);
            let pos = self.state().position_ms;
            self.replace_engine();
            self.load(&v, Some(pos));
        }
    }

    /// Skips the offered segment (the button), or jumps to the highlight.
    pub fn skip_offer(&self) {
        let seg = self.offer.borrow().clone();
        if let Some(s) = seg {
            if s.action == "poi" {
                self.seek_to(s.start_ms);
            } else {
                self.seek_to(s.end_ms);
                self.count_skip(&s);
            }
            self.skipped.borrow_mut().insert(s.uuid.clone());
            self.offer.replace(None);
            self.changed();
        }
    }

    /// Undo of an automatic skip: back to the segment's start; it isn't skipped again.
    pub fn undo_skip(&self) {
        let n = self.notice.borrow().clone();
        if let Some(Notice { undo: Some(s), .. }) = n {
            self.skipped.borrow_mut().insert(s.uuid.clone());
            self.seek_to(s.start_ms);
            self.notice.replace(None);
            self.changed();
        }
    }

    fn count_skip(&self, s: &Segment) {
        if library::count_skip(s.end_ms - s.start_ms) {
            let n = library::with(|l| l.stats.sb_skips);
            crate::ui::egg::fire(&f("{a0} segments skipped!", &[("a0", &n)]));
        }
        if prefs::load().sb_count_skips {
            let uuid = s.uuid.clone();
            rt::rt().spawn(async move { crate::ext::sponsorblock::count_skip(&uuid).await });
        }
    }

    /// SponsorBlock at the current position: skip, offer a button, mute, or leave alone.
    fn sponsorblock(&self, pos: i64, playing: bool) {
        let p = prefs::load();
        if !p.sb_enabled && self.segments.borrow().is_empty() {
            return;
        }
        let segs = self.segments.borrow().clone();
        // The whole video is labelled (sponsored, exclusive access): said once at the start.
        if !self.shown_full_label.get() {
            if let Some(full) = segs.iter().find(|s| s.action == "full" && p.sb_action(&s.category) != "off") {
                self.shown_full_label.set(true);
                let name = category_name(&full.category);
                self.notice.replace(Some(Notice { text: f("This whole video is labelled: {a0}", &[("a0", &name)]), undo: None, until: now_ms() + 5000 }));
            }
        }
        let mut offer: Option<Segment> = None;
        let mut mute = false;
        for s in &segs {
            let action = p.sb_action(&s.category);
            if action == "off" || action == "show" || s.action == "full" || s.action == "chapter" {
                continue;
            }
            if s.end_ms - s.start_ms < p.sb_min_ms as i64 && s.action != "poi" {
                continue;
            }
            if s.action == "poi" {
                // The highlight: offered in the first seconds, until you're past it.
                if pos < 15_000 && pos < s.start_ms && !self.skipped.borrow().contains(&s.uuid) {
                    offer = Some(s.clone());
                }
                continue;
            }
            if !s.contains(pos) {
                continue;
            }
            if s.action == "mute" {
                mute = true;
                continue;
            }
            let done = self.skipped.borrow().contains(&s.uuid);
            match action.as_str() {
                "auto" | "auto_once" if !done && playing => {
                    tracing::info!("sponsorblock: skipping {} {}..{} ms", s.category, s.start_ms, s.end_ms);
                    diag::log("sponsorblock", &format!("skip category={} from={}s to={}s", s.category, s.start_ms / 1000, s.end_ms / 1000));
                    let to = s.end_ms.min(self.state().duration_ms.max(s.end_ms));
                    self.engine().seek_to(to);
                    if action == "auto_once" {
                        self.skipped.borrow_mut().insert(s.uuid.clone());
                    }
                    self.count_skip(s);
                    if p.sb_notice {
                        self.notice.replace(Some(Notice { text: f("Skipped: {a0}", &[("a0", &category_name(&s.category))]), undo: Some(s.clone()), until: now_ms() + 5000 }));
                    }
                    return;
                }
                "manual" if !done => offer = Some(s.clone()),
                _ => {}
            }
        }
        if mute != self.muted_by_segment.get() {
            self.muted_by_segment.set(mute);
            self.engine().set_muted(mute);
        }
        if *self.offer.borrow() != offer {
            self.offer.replace(offer);
        }
    }

    fn tick(self: &Rc<Self>) {
        if self.video.borrow().is_none() {
            return;
        }
        self.watchdog();
        self.engine().check_seek();
        let st = self.state();
        let playing = st.play_when_ready && !st.buffering && !st.ended;
        self.sponsorblock(st.position_ms, playing);
        if let Some(c) = self.captions.borrow().as_ref() {
            let text = c.at(st.position_ms);
            if *self.caption_text.borrow() != text {
                self.caption_text.replace(text);
            }
        }
        let expired = self.notice.borrow().as_ref().is_some_and(|n| now_ms() > n.until);
        if expired {
            self.notice.replace(None);
        }
        if let Some(at) = self.sleep_at.get() {
            if now_ms() >= at {
                self.sleep_at.set(None);
                self.engine().pause();
                self.keep_awake(false);
                self.win.toast(t("Sleep timer: paused"));
            }
        }
        if now_ms() - self.last_saved.get() > 5000 && playing {
            self.save_position();
        }
        // Signed in: in your account's history once it really plays, then once a minute (battery:
        // one small request), so another device can continue from about here.
        if playing && st.position_ms > 10_000 && (!self.marked.get() || now_ms() - self.last_report.get() > REPORT_MS) {
            self.report_watched();
        }
        self.changed();
    }

    /// Tells your YouTube account (when signed in, with history on) how far you watched.
    fn report_watched(&self) {
        // Never for Shorts or live streams, and only with "Sync watch history with YouTube" on.
        if self.mode.get() == Mode::Short || self.is_live() {
            return;
        }
        if !crate::data::account::signed_in() || !prefs::load().sync_history {
            return;
        }
        let Some(v) = self.video.borrow().clone() else { return };
        let st = self.state();
        if st.position_ms <= 0 {
            return;
        }
        let first = !self.marked.replace(true);
        self.last_report.set(now_ms());
        let (pos, len) = (st.position_ms as f64 / 1000.0, st.duration_ms.max(st.position_ms) as f64 / 1000.0);
        let cpn = self.cpn.borrow().clone();
        // The addresses to report to: the ones that came with the video when it was fetched with your
        // account, else asked once per video with the sign-in (that request fetches no streams).
        let known = self.tracking.borrow().clone().filter(|t| t.video_id == v.id).or_else(|| self.streams.borrow().as_ref().and_then(|s| s.tracking.clone()).filter(|t| t.video_id == v.id));
        let slot = self.tracking.clone();
        rt::spawn_local(async move {
            let id = v.id.clone();
            let r = rt::run(async move {
                // One after the other, so "started" never arrives after "this far".
                let _one = REPORTING.lock().await;
                let t = match known {
                    Some(t) => Some(t),
                    None => crate::yt::me::tracking(&id).await.unwrap_or(None),
                };
                match t {
                    Some(t) => {
                        let ok = crate::yt::me::report(&t, &cpn, pos, len, first).await;
                        (Some(t), ok)
                    }
                    None => (None, false),
                }
            })
            .await;
            if let (Some(t), ok) = r {
                // What YouTube now has for this video: the next look at your YouTube history compares with it.
                if ok {
                    library::update_silently(|l| l.reported(&t.video_id, (pos * 1000.0) as i64, (len * 1000.0) as i64));
                }
                slot.replace(Some(t));
            }
        });
    }

    fn save_position(&self) {
        self.last_saved.set(now_ms());
        if self.mode.get() == Mode::Short || self.is_live() {
            return;
        }
        let Some(v) = self.video.borrow().clone() else { return };
        let st = self.state();
        if st.duration_ms > 0 {
            library::save_position(&v.id, st.position_ms, st.duration_ms);
        }
    }

    /// Never an endless spinner: a stuck pipeline is started again where it was (with software
    /// decoding when the hardware decoder hung), then the error screen says so with "Try again".
    fn watchdog(self: &Rc<Self>) {
        let now = now_ms();
        let e = self.engine();
        let active = self.streams.borrow().is_some() && !self.loading.get() && self.error.borrow().is_none();
        let stuck = e.stuck_ms();
        let st = e.state();
        let waiting = active && st.play_when_ready && !st.ended && st.error.is_none();
        let (pos, best) = self.progress_sig.get();
        if !waiting || st.position_ms != pos || st.buffer_percent > best {
            self.progress_sig.set((st.position_ms, if st.position_ms != pos { st.buffer_percent } else { st.buffer_percent.max(best) }));
            self.progress_at.set(now);
        }
        let idle = now - self.progress_at.get();
        if waiting && stuck == 0 && idle > KICK_MS && e.paused_but_ready() && self.kicked_at.get() < self.progress_at.get() {
            self.kicked_at.set(now);
            diag::log("watchdog", &format!("reason=paused-while-ready action=play pos={}s {}", st.position_ms / 1000, e.diag_stats()));
            e.play();
            return;
        }
        // The stream's first request was refused: GStreamer keeps quiet about that.
        if waiting && st.duration_ms <= 0 && relay::refusals() != self.refusals.get() && self.reresolved.get() < MAX_ASKS {
            self.refusals.set(relay::refusals());
            self.ask_again(st.position_ms);
            return;
        }
        // A DASH start that never got going (playbin3 now and then never finishes prerolling on
        // the phone; a fresh pipeline then starts at once): no length known after 7 s.
        let never_started = waiting && !self.is_live() && st.duration_ms <= 0 && e.loaded_at() > 0 && now - e.loaded_at() > START_MS;
        if active && never_started && self.recoveries.get() < 4 {
            self.recoveries.set(self.recoveries.get() + 1);
            diag::log("watchdog", &format!("reason=never-started action=restart try={} {}", self.recoveries.get(), e.diag_stats()));
            self.replace_engine();
            let pos = st.position_ms;
            if let Some(s) = self.current_streams() {
                self.start(s, pos, self.load_gen.get());
            }
            return;
        }
        let stalled = active && (stuck > STUCK_MS || (waiting && idle > STALL_MS));
        if !stalled {
            return;
        }
        let reason = if stuck > STUCK_MS {
            "engine-busy"
        } else if st.buffering {
            "network"
        } else {
            "frozen"
        };
        let step = self.recoveries.get();
        self.recoveries.set(step + 1);
        tracing::warn!("player: stuck at {} ms ({reason}); step {step}", st.position_ms);
        diag::log("watchdog", &format!("reason={reason} step={step} pos={}s busy={stuck}ms no_progress={idle}ms {}", st.position_ms / 1000, e.diag_stats()));
        if reason != "network" && !self.software_only.get() && e.uses_hw_decoder() {
            self.software_only.set(true);
            diag::log("watchdog", "decoder=software from now on");
        }
        self.replace_engine();
        if step < 2 {
            self.notice.replace(Some(Notice { text: t("Playback got stuck - starting again").into(), undo: None, until: now + 4000 }));
            // The second time with new addresses from YouTube.
            if step == 1 {
                self.reresolved.set(0);
                if let Some(v) = self.current_video() {
                    self.streams.replace(None);
                    self.load(&v, Some(st.position_ms));
                    return;
                }
            }
            if let Some(s) = self.current_streams() {
                self.start(s, st.position_ms, self.load_gen.get());
            }
        } else {
            self.error.replace(Some(t("Playback got stuck. Check the connection and try again.").into()));
            self.changed();
        }
    }

    /// Keeps the screen on while a video plays.
    pub fn keep_awake(&self, on: bool) {
        use gtk::prelude::*;
        let Some(app) = self.win.widget().application() else { return };
        let cookie = self.inhibit.replace(0);
        if cookie != 0 {
            app.uninhibit(cookie);
        }
        if on && !self.audio_only.get() {
            let c = app.inhibit(Some(self.win.widget()), gtk::ApplicationInhibitFlags::IDLE, Some(t("Playing a video")));
            self.inhibit.set(c);
        } else if on {
            // Sound only: the screen may go off, but the phone mustn't suspend.
            let c = app.inhibit(Some(self.win.widget()), gtk::ApplicationInhibitFlags::SUSPEND, Some(t("Playing")));
            self.inhibit.set(c);
        }
    }

    /// Stops for good: saves the position, lets go of the engine and the lock screen controls.
    pub fn shutdown(&self) {
        self.report_watched();
        self.save_position();
        self.closed.set(true);
        self.keep_awake(false);
        self.engine().release();
        mpris::stop();
        crate::yt::dash::clean();
        ACTIVE.with(|a| a.replace(None));
        self.video.replace(None);
        self.changed();
        self.win.place_mini_player();
    }

    /// Sleep timer: minutes from now, or at the end of this video (-1), or off (0).
    pub fn set_sleep(&self, minutes: i64) {
        self.sleep_at_end.set(minutes < 0);
        self.sleep_at.set(if minutes > 0 { Some(now_ms() + minutes * 60_000) } else { None });
        self.changed();
    }
}

/// The caption track to start with: your language (or the one set), real ones before
/// auto-generated ones; None when captions are off.
fn pick_caption(tracks: &[crate::yt::player::Caption]) -> Option<(String, Option<String>)> {
    let p = prefs::load();
    if p.captions.is_empty() || tracks.is_empty() {
        return None;
    }
    let want = if p.captions == "auto" { crate::i18n::language().to_string() } else { p.captions.clone() };
    let usable = |c: &&crate::yt::player::Caption| p.captions_auto || !c.auto;
    if let Some(c) = tracks.iter().filter(usable).find(|c| c.lang == want || c.lang.starts_with(&format!("{want}-"))) {
        return Some((c.lang.clone(), None));
    }
    // Not in your language: YouTube's translation of the first real track.
    tracks.iter().find(usable).map(|c| (c.lang.clone(), Some(want)))
}

/// A SponsorBlock category's name in your language.
pub fn category_name(cat: &str) -> String {
    crate::ext::sponsorblock::CATEGORIES.iter().find(|c| c.0 == cat).map(|c| t(c.1).to_string()).unwrap_or_else(|| cat.to_string())
}

fn mpris_state(p: &Player) -> mpris::State {
    let st = p.state();
    let v = p.video.borrow().clone();
    mpris::State {
        item_id: v.as_ref().map(|v| v.id.clone()),
        title: v.as_ref().map(|v| v.title.clone()),
        artist: v.as_ref().map(|v| v.channel.clone()),
        art: v.as_ref().map(|v| v.thumb_large()),
        duration_ms: st.duration_ms,
        position_ms: st.position_ms,
        playing: st.play_when_ready && !st.ended,
        can_next: p.has_next(),
        volume: p.engine().volume(),
        muted: p.engine().muted(),
        rate: p.speed.get(),
    }
}

// MPRIS calls come here.
pub(crate) fn mpris_next() {
    if let Some(p) = active() {
        p.next();
    }
}
pub(crate) fn mpris_previous() {
    if let Some(p) = active() {
        p.previous();
    }
}
pub(crate) fn mpris_set_playing(on: bool) {
    if let Some(p) = active() {
        p.set_playing(on);
    }
}
pub(crate) fn mpris_toggle() {
    if let Some(p) = active() {
        p.toggle_play();
    }
}
pub(crate) fn mpris_seek_to(ms: i64) {
    if let Some(p) = active() {
        p.seek_to(ms);
    }
}
pub(crate) fn mpris_position() -> i64 {
    active().map(|p| p.state().position_ms).unwrap_or(0)
}
pub(crate) fn mpris_set_volume(v: i32) {
    if let Some(p) = active() {
        p.engine().set_volume(v);
        p.changed();
    }
}
pub(crate) fn mpris_set_rate(r: f64) {
    if let Some(p) = active() {
        p.set_speed(r.clamp(0.25, 3.0));
    }
}
pub(crate) fn mpris_raise() {
    if let (Some(w), Some(p)) = (Window::current(), active()) {
        w.present();
        if p.mode.get() == Mode::Video {
            screen::open(&w, &p);
        }
    }
}
pub(crate) fn mpris_state_now() -> mpris::State {
    active().map(|p| mpris_state(&p)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    /// Choosing a quality crashed: `if let Some(s) = self.streams.borrow().clone() { self.start(s, …) }`
    /// keeps the borrow for the whole block, and `start` replaces the streams. No such block may come
    /// back in the player.
    #[test]
    fn no_block_runs_with_a_cell_borrowed() {
        let src = include_str!("mod.rs").split("#[cfg(test)]").next().unwrap();
        for (i, l) in src.lines().enumerate() {
            let l = l.trim();
            let held = !l.starts_with("//") && (l.starts_with("if let ") || l.starts_with("match ") || l.starts_with("while let ")) && l.contains(".borrow().clone() {");
            assert!(!held, "mod.rs:{}: clone it into a variable first: {l}", i + 1);
        }
    }
}
