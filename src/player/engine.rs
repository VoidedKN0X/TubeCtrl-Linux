// SPDX-License-Identifier: GPL-3.0-only
//! The playback engine (from JellyCtrl): one GStreamer playbin3 drawing into a gtk4paintablesink.
//! playbin3 plugs in dashdemux2 for the manifests TubeCtrl writes (picture and sound from separate
//! files, in sync) and hlsdemux2 for live streams. Captions are drawn by the player screen itself.
//!
//! Video is decoded by the phone's hardware (V4L2 stateful decoders, Qualcomm iris: v4l2h264dec,
//! v4l2h265dec, v4l2vp9dec) when it can: an 18 Mbit/s 1080p HEVC film takes under a core that way
//! instead of one and a half. With seeks and resume points on the engine's own thread and the
//! first picture not shown before the resume seek, they seek reliably (41 random seeks in a row
//! on the phone, each done in under 2 s; 1.0.4 turned them off because they hung there). An engine that still gets stuck is replaced by one that decodes in software (gst-libav, dav1d,
//! libvpx) for the rest of that video. TUBECTRL_HW_DECODE=0 always decodes in software.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use gst::prelude::*;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::PaintableExt;


#[derive(Clone, Debug, Default, PartialEq)]
pub struct EngineState {
    pub position_ms: i64,
    pub duration_ms: i64,
    pub play_when_ready: bool,
    pub buffering: bool,
    pub ended: bool,
    pub error: Option<String>,
    pub speed: f64,
    /// How full the network buffer is (0..=100).
    pub buffer_percent: i32,
}

/// What to load.
#[derive(Clone, Debug)]
pub struct LoadRequest {
    pub url: String,
    pub start_ms: i64,
    pub paused: bool,
    /// Playback speed (1.0 = normal).
    pub speed: f64,
    /// There's a picture (not sound only).
    pub video: bool,
}

const NET_BUFFER_NS: i64 = 30_000_000_000;
const NET_BUFFER_BYTES: i32 = 96 * 1024 * 1024;
/// Playback starts (and goes on after running dry) once this share of the buffer is filled (3 s),
/// and pauses to buffer only when it's nearly empty.
const NET_HIGH_WATERMARK: f64 = 0.10;
const NET_LOW_WATERMARK: f64 = 0.01;

/// Work on the pipeline, done in order on the engine's own thread.
type Job = Box<dyn FnOnce(&gst::Element) + Send>;

/// The engine's thread stopped what played before: the main loop starts the new address (going
/// from NULL needs the main loop: gtk4paintablesink waits for it there), then lets the thread go on.
struct Start {
    generation: u64,
    uri: String,
    done: std::sync::mpsc::Sender<()>,
}

pub struct Engine {
    playbin: gst::Element,
    /// The gtk4paintablesink (inside glsinkbin when there's GL).
    sink: gst::Element,
    paintable: gdk::Paintable,
    state: RefCell<EngineState>,
    on_change: RefCell<Option<Rc<dyn Fn()>>>,
    req: RefCell<Option<LoadRequest>>,
    /// Seek to this once the pipeline is ready (ms).
    pending_seek: Cell<Option<i64>>,
    /// A seek on its way (ms): the position until it lands.
    seeking_to: Cell<Option<i64>>,
    is_live: Cell<bool>,
    /// DASH or HLS (no waiting on buffering messages).
    adaptive: Cell<bool>,
    seek_tries: Cell<u32>,
    vol: Cell<i32>,
    user_muted: Cell<bool>,
    /// TubeCtrl's own volume and mute, inside the pipeline (see `audio_filter`).
    fader: Option<gst::Element>,
    /// Muted while the start position is sought (DASH/HLS start playing first).
    start_muted: Cell<bool>,
    buffering_pct: Cell<i32>,
    _bus: RefCell<Option<gst::bus::BusWatchGuard>>,
    /// State changes, seeks and track switches go to the engine's thread, never the main loop:
    /// the V4L2 decoders can block there until GTK hands back the frames it shows, which it can
    /// only do from the main loop (that was a frozen window for good).
    jobs: RefCell<Option<std::sync::mpsc::Sender<Job>>>,
    starts: async_channel::Sender<Start>,
    load_gen: Cell<u64>,
    /// When the job the engine's thread is busy with started (monotonic ms; 0 = idle).
    job_since: Arc<AtomicI64>,
    /// Position and length (ms, -1 = unknown), queried on a thread of their own: a query from
    /// the main loop can wait on a streaming thread that itself waits for the main loop (GTK's
    /// video sink while playbin3 plugs decoders in), which froze the whole window in testing.
    polled: Arc<(AtomicI64, AtomicI64)>,
    polling: Arc<std::sync::atomic::AtomicBool>,
    /// For the diagnostics log: the decoders and converters playbin plugged in.
    elements: Arc<std::sync::Mutex<Vec<String>>>,
    /// Frames the sink reported late (QoS) since the load.
    qos_dropped: Cell<u64>,
    /// When buffering and the last seek started (monotonic ms, 0 = not), for the diagnostics log.
    buffering_since: Cell<i64>,
    seek_since: Cell<i64>,
    /// Whether it should be playing (read by queued state changes when they run).
    want_playing: Arc<std::sync::atomic::AtomicBool>,
    targets_queued: Arc<std::sync::atomic::AtomicUsize>,
    /// When the newest load (or restart at another position) was asked for (monotonic ms).
    loaded_at: Cell<i64>,
    /// The newest load has been started (what the paintable gets from now on belongs to it).
    started: Cell<bool>,
    /// A start was given up before any decoder was there. GStreamer 1.28's playbin3 aborts the
    /// program when such a pipeline starts again ("Padname src_0 is not unique"): it needs replacing.
    spent: Cell<bool>,
    /// The hardware video decoders may be used.
    hw: bool,
    /// The hardware video decoder gave an error in what was loaded last.
    hw_failed: Cell<bool>,
    /// The paintable shows a picture of the newest load. Before that it still holds the previous
    /// video's, and then plain black.
    has_picture: Cell<bool>,
    /// The stream's own mute was cleared for this start.
    stream_unmuted: Cell<bool>,
    /// Closed while a DASH/HLS start position waits: the video decoder gets nothing from the beginning
    /// of the stream (see `gate_decoder`).
    gate: Arc<Gate>,
}

/// Keeps the pictures before the start position away from the video decoder.
#[derive(Default)]
struct Gate {
    closed: std::sync::atomic::AtomicBool,
    /// Closed from the next start on.
    wanted: std::sync::atomic::AtomicBool,
    /// The main loop was told that the decoder is there and the seek can go.
    told: std::sync::atomic::AtomicBool,
    /// The DASH/HLS demuxer, which takes the seek before anything is shown.
    demuxer: std::sync::Mutex<Option<gst::Element>>,
    /// A flushing seek of this video can hang the V4L2 decoder for good (see `watch_buffer_size`).
    flush_hangs: std::sync::atomic::AtomicBool,
    /// Whether it can isn't known yet: a V4L2 decoder is there, its first picture isn't.
    flush_unknown: std::sync::atomic::AtomicBool,
    /// A decoder was plugged in since the last start.
    decoding: std::sync::atomic::AtomicBool,
}

/// GStreamer (seen with 1.28.9) flushes a V4L2 decoder with its buffer pool locked. A buffer whose
/// size isn't the pool's is thrown away during that, which asks for the same lock again: the seek
/// never comes back. It happens when the driver's picture size isn't a whole number of memory pages,
/// as it is for 854x480 (645120 announced, 647168 handed out). The first decoded picture tells.
fn watch_buffer_size(el: &gst::Element, gate: &Arc<Gate>) {
    let Some(pad) = el.static_pad("src") else { return };
    let gate = gate.clone();
    pad.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(gst::PadProbeData::Buffer(b)) = &info.data {
            // SAFETY: the buffer is borrowed for this call, and its pool (when it has one) lives as
            // long as it does; from_glib_none takes its own reference.
            let pool: Option<gst::BufferPool> = unsafe { gst::glib::translate::from_glib_none((*b.as_ptr()).pool) };
            let size = pool.and_then(|p| p.config().params()).map(|(_, size, _, _)| size as usize).unwrap_or(0);
            // Its size is trimmed now; on the way back to the pool it gets all of its memory again.
            gate.flush_unknown.store(false, Ordering::SeqCst);
            if size > 0 && size != b.maxsize() {
                gate.flush_hangs.store(true, Ordering::SeqCst);
                super::diag::log("decoder", &format!("seeks=restart pool={size} buffer={}", b.maxsize()));
            }
        }
        gst::PadProbeReturn::Remove
    });
}

const SEEK_FLAGS: gst::SeekFlags = gst::SeekFlags::FLUSH.union(gst::SeekFlags::ACCURATE);

fn at(ms: i64) -> gst::ClockTime {
    gst::ClockTime::from_mseconds(ms.max(0) as u64)
}

/// Seeks the whole pipeline to `ms` at `speed`.
fn seek(pb: &gst::Element, speed: f64, ms: i64) -> bool {
    pb.seek(speed, SEEK_FLAGS, gst::SeekType::Set, at(ms), gst::SeekType::None, gst::ClockTime::NONE).is_ok()
}

fn mono_ms() -> i64 {
    glib::monotonic_time() / 1000
}

fn is_hw_decoder(factory: &str, klass: &str) -> bool {
    factory.starts_with("v4l2") && klass.contains("Decoder") && klass.contains("Video")
}

/// Lets playbin pick the V4L2 hardware video decoders, or keeps it away from them (their rank,
/// read when the next video is plugged together; one video engine runs at a time).
fn set_hw_decoding(on: bool) {
    static RANKS: std::sync::OnceLock<Vec<(gst::ElementFactory, gst::Rank)>> = std::sync::OnceLock::new();
    let ranks = RANKS.get_or_init(|| {
        gst::Registry::get()
            .features_by_plugin("video4linux2")
            .into_iter()
            .filter_map(|f| f.downcast::<gst::ElementFactory>().ok())
            .filter(|ef| ef.klass().contains("Decoder") && ef.klass().contains("Video"))
            .map(|ef| {
                let r = ef.rank();
                (ef, r)
            })
            .collect()
    });
    for (ef, rank) in ranks {
        ef.set_rank(if on { *rank } else { gst::Rank::NONE });
    }
}

/// Starting further in (a resume, another quality): nothing from the beginning of the stream reaches
/// the decoder; its first buffer asks the main loop for the seek instead, and the seek's flush opens
/// the gate. Decoding the beginning first and seeking then hung in the flush of the V4L2 decoder
/// (480p: every time; GStreamer 1.28's buffer pool waits for itself there), until the watchdog
/// started over after 12 s.
fn gate_decoder(el: &gst::Element, gate: &Arc<Gate>) {
    let Some(pad) = el.static_pad("sink") else { return };
    let (gate, el) = (gate.clone(), el.downgrade());
    pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_FLUSH, move |_, info| {
        match &info.data {
            Some(gst::PadProbeData::Event(ev)) => {
                if ev.type_() == gst::EventType::FlushStop && gate.told.load(Ordering::SeqCst) {
                    gate.closed.store(false, Ordering::SeqCst);
                }
                gst::PadProbeReturn::Ok
            }
            Some(gst::PadProbeData::Buffer(_)) if gate.closed.load(Ordering::SeqCst) => {
                if !gate.told.swap(true, Ordering::SeqCst) {
                    if let Some(el) = el.upgrade() {
                        let _ = el.post_message(gst::message::Application::new(gst::Structure::new_empty("start-position")));
                    }
                }
                gst::PadProbeReturn::Drop
            }
            _ => gst::PadProbeReturn::Ok,
        }
    });
}

/// The audio filter: scaletempo (faster or slower keeps the voice's pitch), then a volume element
/// of TubeCtrl's own, which is returned. Mute (yours, and the silence while a start position is
/// sought) and the volume are set there, never on the stream the phone's sound server sees: that one
/// is remembered per app (WirePlumber's restore-stream), so a mute that was on when a video was
/// replaced or the app closed came back at every start, and TubeCtrl played without sound for good.
fn audio_filter(playbin: &gst::Element) -> Option<gst::Element> {
    let tempo = gst::ElementFactory::make("scaletempo").build().ok();
    let fader = gst::ElementFactory::make("volume").build().ok();
    let parts: Vec<&gst::Element> = [tempo.as_ref(), fader.as_ref()].into_iter().flatten().collect();
    match parts.as_slice() {
        [] => {}
        [one] => playbin.set_property("audio-filter", *one),
        _ => {
            let bin = gst::Bin::new();
            let linked = bin.add_many(parts.iter().copied()).is_ok() && gst::Element::link_many(parts.iter().copied()).is_ok();
            let pads = parts[0].static_pad("sink").zip(parts[parts.len() - 1].static_pad("src"));
            let ghosts = pads.and_then(|(i, o)| Some((gst::GhostPad::builder_with_target(&i).ok()?.name("sink").build(), gst::GhostPad::builder_with_target(&o).ok()?.name("src").build())));
            match ghosts {
                Some((i, o)) if linked && bin.add_pad(&i).is_ok() && bin.add_pad(&o).is_ok() => playbin.set_property("audio-filter", &bin),
                _ => return None,
            }
        }
    }
    fader
}

impl Engine {
    /// `hw`: the hardware video decoders may be used.
    pub fn new(hw: bool) -> anyhow::Result<Rc<Engine>> {
        // Set up with the first video, not before the app's first window (16 ms on the phone).
        gst::init()?;
        set_hw_decoding(hw);
        // playbin3: dashdemux2 and hlsdemux2 only work there.
        let playbin = gst::ElementFactory::make("playbin3").build()?;
        // Faster or slower speeds keep the voice's pitch.
        let fader = audio_filter(&playbin);
        let sink = gst::ElementFactory::make("gtk4paintablesink").build().map_err(|_| anyhow::anyhow!("gtk4paintablesink"))?;
        let paintable: gdk::Paintable = sink.property("paintable");
        // With a GL context the frames stay on the GPU.
        let gl = paintable.find_property("gl-context").is_some() && paintable.property::<Option<gdk::GLContext>>("gl-context").is_some();
        let video_sink = if gl {
            match gst::ElementFactory::make("glsinkbin").property("sink", &sink).build() {
                Ok(b) => b,
                Err(_) => sink.clone(),
            }
        } else {
            sink.clone()
        };
        playbin.set_property("video-sink", &video_sink);
        // A deep network buffer: up to 30 s (at most 96 MB) of the stream is kept ahead, so a
        // Wi-Fi hiccup or a connection that has to be made again doesn't stop the picture. The
        // default (2 s, 2 MB: about 1 s of an 18 Mbit/s film) ran dry several times a minute.
        if playbin.find_property("buffer-duration").is_some() {
            playbin.set_property("buffer-duration", NET_BUFFER_NS);
            playbin.set_property("buffer-size", NET_BUFFER_BYTES);
        }
        let (jtx, jrx) = std::sync::mpsc::channel::<Job>();
        let pb = playbin.clone();
        let job_since = Arc::new(AtomicI64::new(0));
        let busy = job_since.clone();
        std::thread::Builder::new().name("tubectrl-player".into()).spawn(move || {
            while let Ok(job) = jrx.recv() {
                busy.store(mono_ms(), Ordering::SeqCst);
                job(&pb);
                busy.store(0, Ordering::SeqCst);
            }
            // Closed: stop for good (off the main loop too).
            let _ = pb.set_state(gst::State::Null);
        })?;
        let (stx, srx) = async_channel::unbounded::<Start>();
        let e = Rc::new(Engine {
            playbin,
            sink: sink.clone(),
            paintable,
            state: RefCell::new(EngineState { speed: 1.0, ..Default::default() }),
            on_change: RefCell::new(None),
            req: RefCell::new(None),
            pending_seek: Cell::new(None),
            seeking_to: Cell::new(None),
            is_live: Cell::new(false),
            adaptive: Cell::new(false),
            seek_tries: Cell::new(0),
            vol: Cell::new(100),
            user_muted: Cell::new(false),
            fader,
            start_muted: Cell::new(false),
            buffering_pct: Cell::new(100),
            _bus: RefCell::new(None),
            jobs: RefCell::new(Some(jtx)),
            starts: stx,
            load_gen: Cell::new(0),
            job_since,
            polled: Arc::new((AtomicI64::new(-1), AtomicI64::new(-1))),
            polling: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            elements: Arc::new(std::sync::Mutex::new(vec![])),
            qos_dropped: Cell::new(0),
            buffering_since: Cell::new(0),
            seek_since: Cell::new(0),
            want_playing: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            targets_queued: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            loaded_at: Cell::new(0),
            started: Cell::new(false),
            spent: Cell::new(false),
            hw,
            hw_failed: Cell::new(false),
            has_picture: Cell::new(false),
            stream_unmuted: Cell::new(false),
            gate: Arc::new(Gate::default()),
        });
        let weak = Rc::downgrade(&e);
        glib::MainContext::default().spawn_local(async move {
            while let Ok(st) = srx.recv().await {
                let Some(e) = weak.upgrade() else { break };
                // Only the newest load starts (an older one was replaced while it waited).
                if st.generation == e.load_gen.get() && e.jobs.borrow().is_some() {
                    let pb = &e.playbin;
                    pb.set_property("uri", &st.uri);
                    // The stream itself is never muted by TubeCtrl: a mute the sound server remembers
                    // from before (see `audio_filter`) goes when this stream starts.
                    pb.set_property("mute", false);
                    e.started.set(true);
                    match pb.set_state(gst::State::Paused) {
                        Ok(gst::StateChangeSuccess::NoPreroll) => e.is_live.set(true),
                        Ok(_) => e.is_live.set(false),
                        Err(_) => e.state.borrow_mut().error = Some(crate::i18n::t("This video can't be played on this phone").into()),
                    }
                    let _ = st.done.send(());
                    // DASH/HLS only finish prerolling once asked to play (see update_target), and
                    // their buffering messages are ignored: ask now.
                    if e.adaptive.get() {
                        e.update_target();
                    }
                    e.changed();
                    continue;
                }
                let _ = st.done.send(());
            }
        });
        let weak = Rc::downgrade(&e);
        e.paintable.connect_invalidate_contents(move |p| {
            let Some(e) = weak.upgrade() else { return };
            // Emptied (after a stop) it has no size; a picture has.
            if !e.has_picture.get() && e.started.get() && p.intrinsic_width() > 0 {
                e.has_picture.set(true);
                e.changed();
            }
        });
        e.playbin.connect("source-setup", false, |args| {
            crate::direct::source(&args[1].get::<gst::Element>().ok()?);
            None
        });
        // For the diagnostics log: the decoders and demuxers playbin3 plugged in.
        if let Some(bin) = e.playbin.downcast_ref::<gst::Bin>() {
            let (elements, gate) = (e.elements.clone(), e.gate.clone());
            bin.connect_deep_element_added(move |_, _, el| {
                let name = el.factory().map(|f| f.name().to_string()).unwrap_or_default();
                let klass = el.factory().map(|f| f.klass().to_string()).unwrap_or_default();
                if name == "dashdemux2" || name == "hlsdemux2" {
                    if let Ok(mut d) = gate.demuxer.lock() {
                        *d = Some(el.clone());
                    }
                }
                if klass.contains("Decoder") && klass.contains("Video") {
                    gate.decoding.store(true, Ordering::SeqCst);
                    gate_decoder(el, &gate);
                    if name.starts_with("v4l2") {
                        gate.flush_unknown.store(true, Ordering::SeqCst);
                        watch_buffer_size(el, &gate);
                    }
                }
                if name == "queue2" {
                    el.set_property("high-watermark", NET_HIGH_WATERMARK);
                    el.set_property("low-watermark", NET_LOW_WATERMARK);
                }
                if klass.contains("Decoder") || klass.contains("Demuxer") || name.contains("convert") || name == "queue2" || name.starts_with("v4l2") {
                    if let Ok(mut l) = elements.lock() {
                        if !l.contains(&name) {
                            l.push(name.clone());
                        }
                    }
                }
            });
        }
        {
            let (pb, polled, polling) = (e.playbin.clone(), e.polled.clone(), e.polling.clone());
            let _ = std::thread::Builder::new().name("tubectrl-position".into()).spawn(move || {
                while polling.load(Ordering::SeqCst) {
                    let p = pb.query_position::<gst::ClockTime>().map(|p| p.mseconds() as i64).unwrap_or(-1);
                    let d = pb.query_duration::<gst::ClockTime>().map(|d| d.mseconds() as i64).unwrap_or(-1);
                    polled.0.store(p, Ordering::SeqCst);
                    polled.1.store(d, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            });
        }
        let weak = Rc::downgrade(&e);
        let bus = e.playbin.bus().expect("bus");
        let guard = bus
            .add_watch_local(move |_, msg| {
                if let Some(e) = weak.upgrade() {
                    e.on_message(msg);
                }
                glib::ControlFlow::Continue
            })
            .ok();
        e._bus.replace(guard);
        Ok(e)
    }

    fn set_show_preroll(&self, on: bool) {
        if self.sink.find_property("show-preroll-frame").is_some() && self.sink.property::<bool>("show-preroll-frame") != on {
            self.sink.set_property("show-preroll-frame", on);
        }
    }

    /// Runs `job` on the engine's thread, after what was asked before.
    fn run(&self, job: impl FnOnce(&gst::Element) + Send + 'static) {
        if let Some(tx) = self.jobs.borrow().as_ref() {
            let _ = tx.send(Box::new(job));
        }
    }

    /// How long the engine's thread has been stuck in one job (a state change or seek that
    /// doesn't come back), in ms; 0 when it isn't busy.
    pub fn stuck_ms(&self) -> i64 {
        match self.job_since.load(Ordering::SeqCst) {
            0 => 0,
            t => (mono_ms() - t).max(0),
        }
    }

    /// For the diagnostics log: the pipeline's state, the decoders in use, what reaches the
    /// screen (format and size) and the frames shown and dropped.
    pub fn diag_stats(&self) -> String {
        let (_, cur, pending) = self.playbin.state(gst::ClockTime::ZERO);
        let mut out = format!("state={cur:?}{} buffer={}%", if pending != gst::State::VoidPending { format!(">{pending:?}") } else { String::new() }, self.buffering_pct.get());
        if let Ok(l) = self.elements.lock() {
            out.push_str(&format!(" elements={}", l.join(",")));
        }
        if let Some(caps) = self.sink.static_pad("sink").and_then(|p| p.current_caps()) {
            if let Some(st) = caps.structure(0) {
                let fmt = st.get::<String>("format").unwrap_or_default();
                let mem = caps.features(0).map(|f| f.to_string().replace("memory:", "")).unwrap_or_default();
                out.push_str(&format!(" sinkcaps={fmt}/{}/{}x{}", mem, st.get::<i32>("width").unwrap_or(0), st.get::<i32>("height").unwrap_or(0)));
            }
        }
        if self.sink.find_property("stats").is_some() {
            let st: gst::Structure = self.sink.property("stats");
            out.push_str(&format!(" rendered={} dropped={}", st.get::<u64>("rendered").unwrap_or(0), st.get::<u64>("dropped").unwrap_or(0)));
        }
        out.push_str(&format!(" qos={}", self.qos_dropped.get()));
        if let Some(f) = &self.fader {
            out.push_str(&format!(" muted={} volume={:.2}", f.property::<bool>("mute"), f.property::<f64>("volume")));
        }
        out
    }

    pub fn may_use_hw(&self) -> bool {
        self.hw
    }

    /// The hardware video decoder gave an error (nothing else: not the network, an address or the sound).
    pub fn hw_failed(&self) -> bool {
        self.hw_failed.get()
    }

    /// For checking on a device without that decoder: as when it gives an error now.
    pub fn test_hw_error(&self) {
        self.hw_failed.set(true);
        self.state.borrow_mut().error = Some("test".into());
        self.changed();
    }

    /// A V4L2 hardware decoder is plugged in.
    pub fn uses_hw_decoder(&self) -> bool {
        self.elements.lock().map(|l| l.iter().any(|n| n.starts_with("v4l2"))).unwrap_or(false)
    }

    /// Standing in PAUSED although nothing is missing (buffer full, no seek on its way).
    pub fn paused_but_ready(&self) -> bool {
        let (_, cur, pending) = self.playbin.state(gst::ClockTime::ZERO);
        cur == gst::State::Paused && pending == gst::State::VoidPending && self.buffering_pct.get() >= 100 && self.pending_seek.get().is_none() && self.seeking_to.get().is_none() && !self.is_live.get()
    }

    /// For tests: the engine's thread hangs for a minute, then the pipeline stops (as a hung
    /// decoder would leave it).
    pub fn test_hang(&self) {
        self.run(|pb| {
            std::thread::sleep(std::time::Duration::from_secs(60));
            let _ = pb.set_state(gst::State::Null);
        });
        self.run(|_| {});
    }

    pub fn paintable(&self) -> gdk::Paintable {
        self.paintable.clone()
    }

    pub fn set_on_change(&self, f: impl Fn() + 'static) {
        self.on_change.replace(Some(Rc::new(f)));
    }

    fn changed(&self) {
        let f = self.on_change.borrow().clone();
        if let Some(f) = f {
            f();
        }
    }

    pub fn state(&self) -> EngineState {
        let mut s = self.state.borrow().clone();
        let (p, d) = (self.polled.0.load(Ordering::SeqCst), self.polled.1.load(Ordering::SeqCst));
        if p >= 0 {
            s.position_ms = p;
        }
        if d >= 0 {
            s.duration_ms = d;
        }
        if let Some(p) = self.pending_seek.get().or(self.seeking_to.get()) {
            s.position_ms = p;
        }
        s.buffer_percent = self.buffering_pct.get();
        s
    }

    /// This engine can't start anything again: use a new one.
    pub fn spent(&self) -> bool {
        self.spent.get() || self.gave_up()
    }

    /// Started, and no video decoder came so far.
    fn gave_up(&self) -> bool {
        self.started.get() && self.req.borrow().as_ref().is_some_and(|r| r.video) && self.adaptive.get() && !self.gate.decoding.load(Ordering::SeqCst)
    }

    /// Loads `req` (stops what played before).
    pub fn load(&self, req: LoadRequest) {
        self.spent.set(self.spent());
        let generation = self.load_gen.get() + 1;
        self.load_gen.set(generation);
        self.loaded_at.set(mono_ms());
        self.stream_unmuted.set(false);
        self.hw_failed.set(false);
        self.started.set(false);
        self.has_picture.set(false);
        self.seeking_to.set(None);
        self.polled.0.store(-1, Ordering::SeqCst);
        self.polled.1.store(-1, Ordering::SeqCst);
        let uri = req.url.clone();
        self.adaptive.set(uri.ends_with(".mpd") || uri.contains(".m3u8") || uri.contains("/manifest/"));
        let sought = req.start_ms > 0 || (req.speed - 1.0).abs() > 0.001;
        self.pending_seek.set(sought.then_some(req.start_ms));
        // Starting further in: the first picture isn't shown before the seek there. GTK would hold
        // on to it, and the flush of a V4L2 decoder for that seek waits until it gets every picture
        // back, so the video stood still. (Not for DASH/HLS: there playbin3 never finished
        // prerolling without it.)
        let adaptive = self.adaptive.get();
        self.set_show_preroll(!sought || adaptive);
        if adaptive && sought && !self.start_muted.replace(true) {
            self.apply_mute();
        }
        {
            let mut s = self.state.borrow_mut();
            *s = EngineState { play_when_ready: !req.paused, buffering: true, speed: req.speed, ..Default::default() };
        }
        self.buffering_pct.set(100);
        self.is_live.set(false);
        self.qos_dropped.set(0);
        self.buffering_since.set(0);
        self.seek_since.set(0);
        self.seek_tries.set(0);
        if let Ok(mut l) = self.elements.lock() {
            l.clear();
        }
        self.gate.wanted.store(adaptive && sought, Ordering::SeqCst);
        self.req.replace(Some(req));
        let gate = self.gate.clone();
        let starts = self.starts.clone();
        self.run(move |pb| {
            let t = mono_ms();
            let _ = pb.set_state(gst::State::Null);
            super::diag::log("stopped", &format!("took={}ms", mono_ms() - t));
            // Nothing streams now: ready for the next stream.
            if let Ok(mut d) = gate.demuxer.lock() {
                *d = None;
            }
            gate.told.store(false, Ordering::SeqCst);
            gate.flush_hangs.store(false, Ordering::SeqCst);
            gate.flush_unknown.store(false, Ordering::SeqCst);
            gate.decoding.store(false, Ordering::SeqCst);
            gate.closed.store(gate.wanted.load(Ordering::SeqCst), Ordering::SeqCst);
            let (done, wait) = std::sync::mpsc::channel();
            if starts.send_blocking(Start { generation, uri, done }).is_ok() {
                // Nothing else touches the pipeline until the main loop has started it.
                let _ = wait.recv();
            }
        });
        self.changed();
    }

    pub fn loaded_at(&self) -> i64 {
        self.loaded_at.get()
    }

    /// The paintable shows a picture of what was loaded last.
    pub fn has_picture(&self) -> bool {
        self.has_picture.get()
    }

    /// Stops what plays because something else is about to be loaded (its address isn't known yet).
    pub fn halt(&self) {
        self.spent.set(self.spent());
        self.load_gen.set(self.load_gen.get() + 1);
        self.started.set(false);
        self.has_picture.set(false);
        self.pending_seek.set(None);
        self.seeking_to.set(None);
        self.polled.0.store(-1, Ordering::SeqCst);
        self.polled.1.store(-1, Ordering::SeqCst);
        {
            let mut s = self.state.borrow_mut();
            (s.position_ms, s.duration_ms, s.ended, s.error) = (0, 0, false, None);
        }
        self.run(|pb| {
            let _ = pb.set_state(gst::State::Null);
        });
    }

    /// A live stream (no seeking past the live edge, no fixed length).
    pub fn is_live(&self) -> bool {
        self.is_live.get()
    }

    /// A seek that hasn't landed after a few seconds (playbin3 sometimes drops the first seek
    /// after prerolling a DASH manifest) is sent again; after three tries playback just starts.
    pub fn check_seek(&self) {
        let (Some(ms), since) = (self.seeking_to.get(), self.seek_since.get()) else { return };
        if since == 0 || mono_ms() - since < 3000 || self.stuck_ms() > 0 {
            return;
        }
        let tries = self.seek_tries.get() + 1;
        self.seek_tries.set(tries);
        if tries <= 3 && self.restart_at(ms) {
            return;
        }
        super::diag::log("seek-retry", &format!("to={}s try={tries}", ms / 1000));
        if tries > 3 {
            if self.start_muted.replace(false) {
                self.apply_mute();
            }
            self.seeking_to.set(None);
            self.seek_since.set(0);
            self.set_show_preroll(true);
            self.state.borrow_mut().buffering = false;
            self.update_target();
            self.changed();
            return;
        }
        self.seek_since.set(mono_ms());
        let speed = self.state.borrow().speed;
        self.run(move |pb| {
            let _ = seek(pb, speed, ms);
        });
    }

    fn on_message(&self, msg: &gst::Message) {
        use gst::MessageView;
        match msg.view() {
            MessageView::Eos(_) => {
                tracing::debug!("engine: end of stream at {} ms", self.state().position_ms);
                self.state.borrow_mut().ended = true;
                self.changed();
            }
            MessageView::Error(err) => {
                let text = format!("{}", err.error());
                tracing::warn!("playback error: {text} ({:?})", err.debug());
                if err.src().and_then(|e| e.downcast_ref::<gst::Element>()?.factory()).is_some_and(|f| is_hw_decoder(&f.name(), &f.klass())) {
                    self.hw_failed.set(true);
                }
                // GStreamer's own words ("Internal data stream error.") say nothing to who watches: either
                // the phone can't decode it, or the stream broke off.
                use gst::StreamError as S;
                let said = match err.error().kind::<S>() {
                    Some(S::CodecNotFound | S::Decode | S::Decrypt | S::DecryptNokey) => "This video can't be played on this phone",
                    _ => "Playback got stuck. Check the connection and try again.",
                };
                self.state.borrow_mut().error = Some(crate::i18n::t(said).into());
                self.changed();
            }
            MessageView::AsyncDone(_) => {
                if let (Some(ms), t) = (self.seeking_to.get(), self.seek_since.replace(0)) {
                    if t > 0 {
                        super::diag::log("seeked", &format!("to={}s took={}ms", ms / 1000, mono_ms() - t));
                    }
                }
                self.seeking_to.set(None);
                self.seek_tries.set(0);
                self.unmute_stream();
                if self.pending_seek.get().is_none() && self.start_muted.replace(false) {
                    self.apply_mute();
                }
                if self.pending_seek.get().is_none() {
                    self.set_show_preroll(true);
                }
                if let Some(ms) = self.pending_seek.take() {
                    if self.restart_at(ms) {
                        return;
                    }
                    self.seeking_to.set(Some(ms));
                    self.seek_since.set(mono_ms());
                    // ACCURATE like every other seek: the resume point, not the keyframe before it.
                    let speed = self.state.borrow().speed;
                    self.run(move |pb| {
                        let ok = seek(pb, speed, ms);
                        super::diag::log("start-seek", &format!("to={}s accepted={ok}", ms / 1000));
                    });
                    return;
                }
                self.state.borrow_mut().buffering = false;
                self.update_target();
                self.changed();
            }
            MessageView::Application(m) if m.structure().is_some_and(|s| s.name() == "start-position") => {
                let Some(ms) = self.pending_seek.take() else {
                    self.gate.closed.store(false, Ordering::SeqCst);
                    return;
                };
                self.seeking_to.set(Some(ms));
                self.seek_since.set(mono_ms());
                let gate = self.gate.clone();
                let speed = self.state.borrow().speed;
                self.run(move |pb| {
                    let demuxer = gate.demuxer.lock().ok().and_then(|d| d.clone());
                    let mut ok = demuxer.is_some_and(|d| d.send_event(gst::event::Seek::new(speed, SEEK_FLAGS, gst::SeekType::Set, at(ms), gst::SeekType::None, gst::ClockTime::NONE)));
                    let via = if ok { "demuxer" } else { "playbin" };
                    if !ok {
                        gate.closed.store(false, Ordering::SeqCst);
                        ok = seek(pb, speed, ms);
                    }
                    super::diag::log("start-seek", &format!("to={}s accepted={ok} via={via}", ms / 1000));
                });
            }
            MessageView::Buffering(b) => {
                // DASH and HLS (adaptivedemux2) report their own fill level, which stays at 0 in
                // PAUSED after a seek: waiting for 100 there never ends. They pause by themselves
                // when data runs out (and the watchdog is there), so only plain files wait.
                if self.is_live.get() || self.adaptive.get() {
                    return;
                }
                let pct = b.percent();
                if pct < 100 && self.buffering_since.get() == 0 {
                    self.buffering_since.set(mono_ms());
                } else if pct >= 100 && self.buffering_since.get() > 0 {
                    let mode = b.buffering_stats();
                    super::diag::log("buffered", &format!("took={}ms mode={:?} in={}kbit/s", mono_ms() - self.buffering_since.replace(0), mode.0, mode.1 / 1000 * 8));
                }
                self.buffering_pct.set(pct);
                self.state.borrow_mut().buffering = pct < 100;
                self.update_target();
                self.changed();
            }
            MessageView::StateChanged(sc) => {
                if sc.src().map(|s| s == &self.playbin).unwrap_or(false) {
                    if sc.current() == gst::State::Playing {
                        self.state.borrow_mut().buffering = false;
                        self.unmute_stream();
                    }
                    // Prerolled with a start position waiting: playbin3 doesn't always post
                    // ASYNC_DONE for a DASH manifest, so the first arrival in PAUSED or PLAYING starts the seek.
                    if sc.pending() == gst::State::VoidPending && sc.current() >= gst::State::Paused && self.pending_seek.get().is_some() && self.seeking_to.get().is_none() {
                        super::diag::log("prerolled", "via=state-changed");
                        if let Some(ms) = self.pending_seek.take().filter(|ms| !self.restart_at(*ms)) {
                            self.seeking_to.set(Some(ms));
                            self.seek_since.set(mono_ms());
                            let speed = self.state.borrow().speed;
                            self.run(move |pb| {
                                let ok = seek(pb, speed, ms);
                                super::diag::log("start-seek", &format!("to={}s accepted={ok}", ms / 1000));
                            });
                        }
                    } else if sc.pending() == gst::State::VoidPending && sc.current() >= gst::State::Paused {
                        // Settled somewhere else than wanted (a change raced with another): once more.
                        self.update_target();
                    }
                    self.changed();
                }
            }
            MessageView::Qos(_) => self.qos_dropped.set(self.qos_dropped.get() + 1),
            MessageView::StreamsSelected(_) | MessageView::StreamCollection(_) => {}
            _ => {}
        }
    }

    /// Playing or paused as wanted (paused while buffering).
    fn update_target(&self) {
        let s = self.state.borrow().clone();
        if s.error.is_some() {
            return;
        }
        // Not before the start position is reached: playing from 0 first would show (and hand GTK)
        // pictures from the wrong place.
        // DASH/HLS: playbin3 on the phone only finishes prerolling once asked to play, so those go to
        // PLAYING (muted, the start position follows at once) instead of waiting in PAUSED.
        let want = if s.play_when_ready && (self.pending_seek.get().is_none() || self.adaptive.get()) && (self.buffering_pct.get() >= 100 || self.is_live.get()) && !s.ended { gst::State::Playing } else { gst::State::Paused };
        let playing = want == gst::State::Playing;
        self.want_playing.store(playing, Ordering::SeqCst);
        let (_, cur, pending) = self.playbin.state(gst::ClockTime::ZERO);
        let heading = if pending == gst::State::VoidPending { cur } else { pending };
        // A change that is still queued decides with the newest wish when it runs, so a quick
        // "pause" then "play" (a short buffering dip) can never leave it paused for good: the
        // pause used to be queued, the play skipped because the state hadn't changed yet.
        if heading == want && self.targets_queued.load(Ordering::SeqCst) == 0 {
            return;
        }
        self.targets_queued.fetch_add(1, Ordering::SeqCst);
        let wish = self.want_playing.clone();
        let queued = self.targets_queued.clone();
        self.run(move |pb| {
            queued.fetch_sub(1, Ordering::SeqCst);
            let want = if wish.load(Ordering::SeqCst) { gst::State::Playing } else { gst::State::Paused };
            let (_, cur, pending) = pb.state(gst::ClockTime::ZERO);
            let heading = if pending == gst::State::VoidPending { cur } else { pending };
            // Not while nothing is loaded (stopped, or the start failed).
            if heading != want && heading >= gst::State::Paused {
                let _ = pb.set_state(want);
            }
        });
    }

    pub fn play(&self) {
        {
            let mut s = self.state.borrow_mut();
            if s.ended {
                s.ended = false;
            }
            s.play_when_ready = true;
        }
        self.update_target();
        self.changed();
    }

    pub fn pause(&self) {
        self.state.borrow_mut().play_when_ready = false;
        self.update_target();
        self.changed();
    }

    pub fn seek_to(&self, ms: i64) {
        let ms = ms.max(0);
        self.state.borrow_mut().ended = false;
        let (_, cur, _) = self.playbin.state(gst::ClockTime::ZERO);
        if cur < gst::State::Paused || self.pending_seek.get().is_some() {
            // Still starting: it starts there.
            if self.adaptive.get() {
                self.gate.wanted.store(true, Ordering::SeqCst);
                if !self.gate.decoding.load(Ordering::SeqCst) {
                    self.gate.closed.store(true, Ordering::SeqCst);
                }
            }
            self.pending_seek.set(Some(ms));
            return;
        }
        if self.restart_at(ms) {
            return;
        }
        let speed = self.state.borrow().speed;
        self.seeking_to.set(Some(ms));
        self.seek_since.set(mono_ms());
        self.run(move |pb| {
            let _ = seek(pb, speed, ms);
        });
        self.update_target();
        self.changed();
    }

    pub fn set_speed(&self, speed: f64) {
        self.state.borrow_mut().speed = speed;
        let pos = self.polled.0.load(Ordering::SeqCst);
        // Not started yet: the start seek takes the speed along.
        if pos >= 0 && self.pending_seek.get().is_none() && !self.restart_at(pos) {
            self.run(move |pb| {
                let _ = seek(pb, speed, pos);
            });
        }
        self.changed();
    }

    /// Goes to `ms` by starting this video again there, when a flushing seek could hang its decoder.
    fn restart_at(&self, ms: i64) -> bool {
        if self.gave_up() {
            // Still starting: it starts there instead.
            self.gate.closed.store(true, Ordering::SeqCst);
            self.pending_seek.set(Some(ms));
            self.changed();
            return true;
        }
        let g = &self.gate;
        if !(g.flush_hangs.load(Ordering::SeqCst) || g.flush_unknown.load(Ordering::SeqCst)) || !self.adaptive.get() {
            return false;
        }
        let Some(req) = self.req.borrow().clone() else { return false };
        let (paused, speed) = (!self.state.borrow().play_when_ready, self.state.borrow().speed);
        self.load(LoadRequest { start_ms: ms, paused, speed, ..req });
        true
    }

    /// 0..=100.
    // Volume and mute are kept here and set on the engine's thread: playbin3's audio sink
    // properties can wait on a streaming thread that is busy plugging things in, and the main
    // loop must never wait on that.
    pub fn volume(&self) -> i32 {
        self.vol.get()
    }
    pub fn set_volume(&self, v: i32) {
        let v = v.clamp(0, 100);
        self.vol.set(v);
        match &self.fader {
            Some(f) => f.set_property("volume", v as f64 / 100.0),
            None => self.run(move |pb| pb.set_property("volume", v as f64 / 100.0)),
        }
    }
    pub fn muted(&self) -> bool {
        self.user_muted.get()
    }
    pub fn set_muted(&self, m: bool) {
        self.user_muted.set(m);
        self.apply_mute();
    }
    /// The sound server brings back what it remembered for TubeCtrl when the stream appears: a mute
    /// from an older version goes here. Once per start.
    fn unmute_stream(&self) {
        if !self.stream_unmuted.replace(true) {
            self.run(|pb| {
                if pb.property::<bool>("mute") {
                    super::diag::log("sound", "stream was muted: unmuted");
                }
                pb.set_property("mute", false);
            });
        }
    }

    fn apply_mute(&self) {
        let m = self.user_muted.get() || self.start_muted.get();
        match &self.fader {
            Some(f) => f.set_property("mute", m),
            // Without the volume element (GStreamer's base plugins missing): only your own mute, and
            // never the silence of a start, which could be left behind.
            None => {
                let m = self.user_muted.get();
                self.run(move |pb| pb.set_property("mute", m));
            }
        }
    }

    /// Stops for good: the engine's thread shuts the pipeline down once it's done with what was
    /// asked before, so a decoder that takes its time to stop never holds up the window.
    pub fn release(&self) {
        self.polling.store(false, Ordering::SeqCst);
        self._bus.replace(None);
        self.on_change.replace(None);
        self.jobs.replace(None);
    }
}

#[cfg(test)]
mod tests {
    use super::is_hw_decoder;

    #[test]
    fn only_the_hardware_video_decoder_leads_to_software() {
        for (name, klass, is) in [
            ("v4l2h264dec", "Codec/Decoder/Video/Hardware", true),
            ("v4l2vp9dec", "Codec/Decoder/Video/Hardware", true),
            ("v4l2src", "Source/Video", false),
            ("avdec_h264", "Codec/Decoder/Video", false),
            ("avdec_aac", "Codec/Decoder/Audio", false),
            ("souphttpsrc", "Source/Network", false),
            ("pulsesink", "Sink/Audio", false),
            ("qtdemux", "Codec/Demuxer", false),
        ] {
            assert_eq!(is_hw_decoder(name, klass), is, "{name}");
        }
    }
}
