// SPDX-License-Identifier: GPL-3.0-only
//! Downloads: a video (picture and sound joined into one MP4) to ~/Videos/TubeCtrl, or just the
//! sound (M4A) to ~/Music/TubeCtrl. Streams come in 10 MB pieces (YouTube slows one long
//! request down), an interrupted download carries on where it stopped, and GStreamer joins the
//! pieces without converting anything. Nothing with DRM exists on YouTube's free videos.

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::yt::models::Video;

const CHUNK: u64 = 10 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Download {
    pub id: String,
    pub video: Video,
    pub audio_only: bool,
    pub height: u32,
    /// The finished file.
    pub path: String,
    /// "queued", "running", "waiting" (for Wi-Fi), "done", "failed" or "cancelled".
    pub state: String,
    pub error: String,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub created_at: i64,
}

static LIST: Mutex<Vec<Download>> = Mutex::new(Vec::new());
static GEN: AtomicU64 = AtomicU64::new(0);
static WORKER: AtomicBool = AtomicBool::new(false);
static CANCEL: Mutex<Option<String>> = Mutex::new(None);

fn file() -> PathBuf {
    super::library::data_dir().join("downloads.json")
}

fn save(list: &[Download]) {
    let p = file();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(j) = serde_json::to_vec_pretty(list) {
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, j).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
}

fn bump() {
    GEN.fetch_add(1, Ordering::SeqCst);
}

/// Changes counter: the downloads screen redraws when it moves.
pub fn generation() -> u64 {
    GEN.load(Ordering::SeqCst)
}

fn edit(id: &str, f: impl FnOnce(&mut Download)) {
    if let Ok(mut l) = LIST.lock() {
        if let Some(d) = l.iter_mut().find(|d| d.id == id) {
            f(d);
        }
        save(&l);
    }
    bump();
}

pub fn list() -> Vec<Download> {
    LIST.lock().map(|l| l.clone()).unwrap_or_default()
}

/// Reads the list and carries on with unfinished downloads.
pub fn start() {
    let mut l: Vec<Download> = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    for d in l.iter_mut() {
        if d.state == "running" || d.state == "waiting" {
            d.state = "queued".into();
        }
        // A finished file that was deleted in the file manager goes from the list.
    }
    l.retain(|d| d.state != "done" || std::path::Path::new(&d.path).exists());
    if let Ok(mut g) = LIST.lock() {
        *g = l;
    }
    kick();
}

/// Downloads are going on (keeps the app running with the window closed).
pub fn busy() -> bool {
    LIST.lock().map(|l| l.iter().any(|d| d.state == "queued" || d.state == "running" || d.state == "waiting")).unwrap_or(false)
}

/// The finished download of `video_id` (played instead of streaming).
pub fn local_file(video_id: &str) -> Option<Download> {
    LIST.lock().ok()?.iter().find(|d| d.video.id == video_id && d.state == "done" && std::path::Path::new(&d.path).exists()).cloned()
}

pub fn add(video: &Video, audio_only: bool, height: u32) {
    let d = Download { id: format!("{}-{}", crate::data::library::now(), rand::random::<u32>()), video: video.clone(), audio_only, height, state: "queued".into(), created_at: crate::data::library::now(), ..Default::default() };
    if let Ok(mut l) = LIST.lock() {
        l.insert(0, d);
        save(&l);
    }
    bump();
    kick();
}

pub fn cancel(id: &str) {
    if let Ok(mut c) = CANCEL.lock() {
        *c = Some(id.to_string());
    }
    edit(id, |d| {
        if d.state != "done" {
            d.state = "cancelled".into();
        }
    });
}

pub fn retry(id: &str) {
    edit(id, |d| {
        d.state = "queued".into();
        d.error.clear();
    });
    kick();
}

/// Removes the entry (and the file when `delete_file`).
pub fn remove(id: &str, delete_file: bool) {
    if let Ok(mut l) = LIST.lock() {
        if let Some(d) = l.iter().find(|d| d.id == id) {
            if delete_file && !d.path.is_empty() {
                let _ = std::fs::remove_file(&d.path);
            }
            cleanup_parts(d);
        }
        l.retain(|d| d.id != id);
        save(&l);
    }
    bump();
}

fn target_dir(audio: bool) -> PathBuf {
    let kind = if audio { gtk::glib::UserDirectory::Music } else { gtk::glib::UserDirectory::Videos };
    let base = gtk::glib::user_special_dir(kind).unwrap_or_else(|| gtk::glib::home_dir().join(if audio { "Music" } else { "Videos" }));
    base.join("TubeCtrl")
}

fn safe_name(s: &str) -> String {
    let n: String = s.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() { '_' } else { c }).collect();
    let n = n.trim().trim_start_matches('.').to_string();
    let n: String = n.chars().take(120).collect();
    if n.is_empty() { "video".into() } else { n }
}

fn part_path(d: &Download, itag: u32) -> PathBuf {
    target_dir(d.audio_only).join(format!(".tubectrl-{}-{itag}.part", d.video.id))
}

fn cleanup_parts(d: &Download) {
    let dir = target_dir(d.audio_only);
    if let Ok(rd) = std::fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with(&format!(".tubectrl-{}-", d.video.id)) && name.ends_with(".part") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn kick() {
    if WORKER.swap(true, Ordering::SeqCst) {
        return;
    }
    crate::rt::rt().spawn(async {
        loop {
            let next = LIST.lock().ok().and_then(|l| l.iter().rev().find(|d| d.state == "queued").cloned());
            let Some(d) = next else { break };
            if crate::data::prefs::read_fresh().download_wifi_only && crate::data::network::state() == crate::data::network::Net::Metered {
                edit(&d.id, |x| x.state = "waiting".into());
                tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                edit(&d.id, |x| {
                    if x.state == "waiting" {
                        x.state = "queued".into();
                    }
                });
                continue;
            }
            edit(&d.id, |x| x.state = "running".into());
            let r = run(&d).await;
            let cancelled = CANCEL.lock().ok().and_then(|mut c| c.take()).is_some_and(|c| c == d.id);
            match r {
                Ok(path) => {
                    edit(&d.id, |x| {
                        x.state = "done".into();
                        x.path = path.to_string_lossy().to_string();
                        x.done_bytes = x.total_bytes;
                    });
                    let title = d.video.title.clone();
                    gtk::glib::MainContext::default().invoke(move || crate::ui::notify_download(&title));
                }
                Err(_) if cancelled => {
                    cleanup_parts(&d);
                }
                Err(e) => {
                    tracing::warn!("download failed: {e}");
                    edit(&d.id, |x| {
                        x.state = "failed".into();
                        x.error = e.to_string();
                    });
                }
            }
        }
        WORKER.store(false, Ordering::SeqCst);
        // Something queued after the loop looked: once more.
        if LIST.lock().map(|l| l.iter().any(|d| d.state == "queued")).unwrap_or(false) {
            kick();
        }
    });
}

fn is_cancelled(id: &str) -> bool {
    CANCEL.lock().ok().is_some_and(|c| c.as_deref() == Some(id)) || LIST.lock().ok().is_some_and(|l| l.iter().any(|d| d.id == id && d.state == "cancelled"))
}

async fn fetch(d: &Download, url: &str, path: &PathBuf, total: u64, done_before: u64) -> anyhow::Result<()> {
    let mut have = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    use tokio::io::AsyncWriteExt;
    let mut f = tokio::fs::OpenOptions::new().create(true).append(true).open(path).await?;
    while have < total {
        if is_cancelled(&d.id) {
            anyhow::bail!("cancelled");
        }
        let end = (have + CHUNK).min(total) - 1;
        let r = crate::yt::http().get(url).header("Range", format!("bytes={have}-{end}")).timeout(std::time::Duration::from_secs(120)).send().await?;
        if !r.status().is_success() {
            anyhow::bail!("HTTP {}", r.status().as_u16());
        }
        let mut s = r.bytes_stream();
        while let Some(chunk) = s.next().await {
            let chunk = chunk?;
            f.write_all(&chunk).await?;
            have += chunk.len() as u64;
            let shown = done_before + have;
            if let Ok(mut l) = LIST.lock() {
                if let Some(x) = l.iter_mut().find(|x| x.id == d.id) {
                    x.done_bytes = shown;
                }
            }
            bump();
        }
    }
    f.flush().await?;
    Ok(())
}

async fn run(d: &Download) -> anyhow::Result<PathBuf> {
    let s = crate::yt::player::streams(&d.video.id).await?;
    if s.live {
        anyhow::bail!("{}", crate::i18n::t("Live streams can't be downloaded"));
    }
    let c = crate::yt::dash::choose(&s, d.height, if d.height > 1080 { "av1" } else { "h264" }, d.audio_only, None);
    let mut parts: Vec<(crate::yt::player::Format, PathBuf)> = vec![];
    for f in [&c.video, &c.audio].into_iter().flatten() {
        parts.push((f.clone(), part_path(d, f.itag)));
    }
    if parts.is_empty() {
        anyhow::bail!("{}", crate::i18n::t("No stream to download"));
    }
    std::fs::create_dir_all(target_dir(d.audio_only))?;
    let mut total = 0;
    for (f, _) in &parts {
        total += match f.content_length {
            Some(n) => n,
            None => crate::yt::http().head(&f.url).send().await?.content_length().unwrap_or(0),
        };
    }
    edit(&d.id, |x| x.total_bytes = total);
    let mut before = 0;
    for (f, p) in &parts {
        let len = match f.content_length {
            Some(n) => n,
            None => crate::yt::http().head(&f.url).send().await?.content_length().unwrap_or(0),
        };
        fetch(d, &f.url, p, len, before).await?;
        before += len;
    }
    let title = if s.title.is_empty() { d.video.title.clone() } else { s.title.clone() };
    let ext = if d.audio_only { "m4a" } else { "mp4" };
    let mut out = target_dir(d.audio_only).join(format!("{}.{ext}", safe_name(&title)));
    if out.exists() {
        out = target_dir(d.audio_only).join(format!("{} [{}].{ext}", safe_name(&title), d.video.id));
    }
    let inputs: Vec<PathBuf> = parts.iter().map(|(_, p)| p.clone()).collect();
    let out2 = out.clone();
    let meta = (title.clone(), s.author.clone());
    tokio::task::spawn_blocking(move || mux(&inputs, &out2, &meta)).await??;
    cleanup_parts(d);
    Ok(out)
}

/// Joins the streams into one MP4/M4A file without converting them (GStreamer: parsebin → mp4mux).
fn mux(inputs: &[PathBuf], out: &PathBuf, meta: &(String, String)) -> anyhow::Result<()> {
    use gst::prelude::*;
    let pipeline = gst::Pipeline::new();
    let mux = gst::ElementFactory::make("mp4mux").property("faststart", true).build()?;
    let sink = gst::ElementFactory::make("filesink").property("location", out.to_string_lossy().to_string()).build()?;
    pipeline.add_many([&mux, &sink])?;
    mux.link(&sink)?;
    if let Some(ts) = mux.dynamic_cast_ref::<gst::TagSetter>() {
        let mut tags = gst::TagList::new();
        {
            let t = tags.get_mut().expect("tags");
            t.add::<gst::tags::Title>(&meta.0.as_str(), gst::TagMergeMode::Replace);
            if !meta.1.is_empty() {
                t.add::<gst::tags::Artist>(&meta.1.as_str(), gst::TagMergeMode::Replace);
            }
        }
        ts.merge_tags(&tags, gst::TagMergeMode::Replace);
    }
    for input in inputs {
        let src = gst::ElementFactory::make("filesrc").property("location", input.to_string_lossy().to_string()).build()?;
        let parse = gst::ElementFactory::make("parsebin").build()?;
        pipeline.add_many([&src, &parse])?;
        src.link(&parse)?;
        let m = mux.clone();
        parse.connect_pad_added(move |_, pad| {
            let caps = pad.current_caps().or_else(|| Some(pad.query_caps(None)));
            let name = caps.as_ref().and_then(|c| c.structure(0)).map(|s| s.name().to_string()).unwrap_or_default();
            let template = if name.starts_with("video/") { "video_%u" } else if name.starts_with("audio/") { "audio_%u" } else { return };
            if let Some(sinkpad) = m.request_pad_simple(template) {
                let _ = pad.link(&sinkpad);
            }
        });
    }
    pipeline.set_state(gst::State::Playing)?;
    let bus = pipeline.bus().expect("bus");
    let mut result = Ok(());
    for msg in bus.iter_timed(gst::ClockTime::from_seconds(1800)) {
        match msg.view() {
            gst::MessageView::Eos(_) => break,
            gst::MessageView::Error(e) => {
                result = Err(anyhow::anyhow!("{}", e.error()));
                break;
            }
            _ => {}
        }
    }
    let _ = pipeline.set_state(gst::State::Null);
    if result.is_err() {
        let _ = std::fs::remove_file(out);
    }
    result
}
