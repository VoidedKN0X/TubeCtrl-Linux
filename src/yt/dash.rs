// SPDX-License-Identifier: GPL-3.0-only
//! Picking the streams to play and handing them to GStreamer. Above 360p YouTube keeps picture
//! and sound in separate files; like NewPipe, TubeCtrl writes a small DASH manifest naming the
//! two (with their index ranges, so seeking fetches only what it needs, in small pieces YouTube
//! doesn't slow down) and GStreamer's DASH demuxer plays them in sync.
//!
//! Only MP4 files go in: GStreamer's DASH demuxer can't seek in WebM files without an index it
//! reads (seeks there stood still in testing). H.264 is decoded by the phone's hardware; AV1
//! (the only MP4 above 1080p) in software.

use std::fmt::Write as _;

use super::player::{Format, Streams};

#[derive(Clone, Debug)]
pub struct Choice {
    pub video: Option<Format>,
    pub audio: Option<Format>,
}

/// What to play: `max_height` (0 = no limit), `codec` "h264", "av1" or "any", `audio_only`,
/// `audio_track` the wanted dubbed track's name (None = the original).
pub fn choose(s: &Streams, max_height: u32, codec: &str, audio_only: bool, audio_track: Option<&str>) -> Choice {
    let audio = choose_audio(s, audio_track);
    if audio_only {
        return Choice { video: None, audio };
    }
    let usable: Vec<&Format> = s.formats.iter().filter(|f| f.is_video() && f.is_mp4() && f.init.is_some() && f.index.is_some() && f.codecs.len() > 2).collect();
    let limit = if max_height == 0 { u32::MAX } else { max_height };
    // The "short side" counts, so a vertical Short at 1080x1920 is "1080p".
    let side = |f: &Format| f.width.min(f.height).max(1);
    let fits = |f: &&&Format| side(f) <= limit;
    let rank = |f: &&Format| (side(f), f.fps.min(60), f.bitrate);
    let pick = |want: &str| usable.iter().filter(fits).filter(|f| want == "any" || f.codec() == want).max_by_key(|f| rank(f)).copied();
    let best_any = pick("any");
    let preferred = match codec {
        "av1" => pick("av1"),
        "any" => best_any,
        _ => pick("h264"),
    };
    // The preferred codec only when it isn't much smaller than the best there is.
    let video = match (preferred, best_any) {
        (Some(p), Some(b)) if side(p) >= side(b) || codec == "h264" && side(p) >= 720.min(side(b)) => Some(p.clone()),
        (_, Some(b)) => Some(b.clone()),
        (p, None) => p.cloned(),
    };
    let video = video.or_else(|| {
        // Nothing seekable: the old combined 360p file if there is one (played as one file).
        s.formats.iter().find(|f| f.is_video() && f.is_mp4() && f.codecs.contains("mp4a")).cloned()
    });
    Choice { video, audio }
}

fn choose_audio(s: &Streams, track: Option<&str>) -> Option<Format> {
    let all: Vec<&Format> = s.formats.iter().filter(|f| f.is_audio()).collect();
    let tracked: Vec<&Format> = match track {
        Some(t) => {
            let m: Vec<&Format> = all.iter().copied().filter(|f| f.audio_track.as_deref() == Some(t)).collect();
            if m.is_empty() { all.iter().copied().filter(|f| f.audio_default).collect() } else { m }
        }
        None => all.iter().copied().filter(|f| f.audio_default).collect(),
    };
    let pool = if tracked.is_empty() { all } else { tracked };
    let non_drc: Vec<&Format> = pool.iter().copied().filter(|f| !f.drc).collect();
    let pool = if non_drc.is_empty() { pool } else { non_drc };
    // AAC in MP4 (seekable through its index) first, the 128 kbit/s one (itag 140) if there.
    pool.iter().filter(|f| f.is_mp4() && f.init.is_some()).max_by_key(|f| (f.itag == 140, f.bitrate)).or_else(|| pool.iter().max_by_key(|f| f.bitrate)).map(|f| (*f).clone())
}

/// The names of the dubbed audio tracks (empty when there's only one).
pub fn audio_tracks(s: &Streams) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for f in s.formats.iter().filter(|f| f.is_audio()) {
        if let Some(t) = &f.audio_track {
            if !out.contains(t) {
                out.push(t.clone());
            }
        }
    }
    if out.len() < 2 { vec![] } else { out }
}

/// Every picture height offered, best first (for the quality menu).
pub fn heights(s: &Streams) -> Vec<u32> {
    let mut h: Vec<u32> = s.formats.iter().filter(|f| f.is_video() && f.is_mp4() && f.init.is_some()).map(|f| f.width.min(f.height)).collect();
    h.sort_unstable_by(|a, b| b.cmp(a));
    h.dedup();
    h
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn representation(out: &mut String, f: &Format) {
    let _ = write!(out, r#"<Representation id="{}" bandwidth="{}" codecs="{}""#, f.itag, f.bitrate.max(1), esc(&f.codecs));
    if f.is_video() {
        let _ = write!(out, r#" width="{}" height="{}" frameRate="{}""#, f.width, f.height, f.fps.max(1));
    } else {
        let _ = write!(out, r#" audioSamplingRate="{}""#, if f.audio_sample_rate > 0 { f.audio_sample_rate } else { 44100 });
    }
    out.push('>');
    if f.is_audio() {
        let _ = write!(out, r#"<AudioChannelConfiguration schemeIdUri="urn:mpeg:dash:23003:3:audio_channel_configuration:2011" value="{}"/>"#, f.audio_channels.max(1));
    }
    let _ = write!(out, "<BaseURL>{}</BaseURL>", esc(&f.url));
    if let (Some(i), Some(x)) = (f.init, f.index) {
        let _ = write!(out, r#"<SegmentBase indexRange="{}-{}"><Initialization range="{}-{}"/></SegmentBase>"#, x.0, x.1, i.0, i.1);
    }
    out.push_str("</Representation>");
}

/// A DASH manifest for the chosen streams.
pub fn manifest(c: &Choice, duration_s: u32) -> String {
    let mut out = String::new();
    let _ = write!(
        out,
        r#"<?xml version="1.0" encoding="UTF-8"?><MPD xmlns="urn:mpeg:dash:schema:mpd:2011" profiles="urn:mpeg:dash:profile:isoff-on-demand:2011" type="static" mediaPresentationDuration="PT{}S" minBufferTime="PT2S"><Period>"#,
        duration_s.max(1)
    );
    for f in [&c.video, &c.audio].into_iter().flatten() {
        let _ = write!(out, r#"<AdaptationSet mimeType="{}" subsegmentAlignment="true" startWithSAP="1">"#, esc(&f.mime));
        representation(&mut out, f);
        out.push_str("</AdaptationSet>");
    }
    out.push_str("</Period></MPD>");
    out
}

/// Where manifests go: the session's runtime folder (memory, only yours, gone at logout).
fn dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR").map(std::path::PathBuf::from).filter(|p| p.is_dir()).unwrap_or_else(|| gtk::glib::user_cache_dir());
    base.join(if crate::test_mode() { "tubectrl-test" } else { "tubectrl" })
}

/// The address GStreamer opens for `c`: a manifest file when picture and sound are separate (or
/// the stream has an index), the stream itself when it's one combined file.
pub fn uri(s: &Streams, c: &Choice) -> anyhow::Result<String> {
    let indexed = |f: &Option<Format>| f.as_ref().map(|f| f.init.is_some() && f.index.is_some() && f.is_mp4()).unwrap_or(true);
    let combined = c.video.as_ref().is_some_and(|v| v.codecs.contains("mp4a"));
    if combined {
        return Ok(c.video.as_ref().map(|v| v.url.clone()).unwrap_or_default());
    }
    if c.video.is_none() {
        if let Some(a) = &c.audio {
            if !indexed(&c.audio) {
                return Ok(a.url.clone());
            }
        }
    }
    if c.video.is_none() && c.audio.is_none() {
        anyhow::bail!("no streams");
    }
    let d = dir();
    std::fs::create_dir_all(&d)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&d, std::fs::Permissions::from_mode(0o700));
    }
    let name = format!("{}-{}-{}.mpd", s.video_id.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect::<String>(), c.video.as_ref().map(|v| v.itag).unwrap_or(0), c.audio.as_ref().map(|a| a.itag).unwrap_or(0));
    let path = d.join(name);
    std::fs::write(&path, manifest(c, s.length_s))?;
    Ok(gtk::glib::filename_to_uri(&path, None)?.to_string())
}

/// Removes the manifests (they hold signed addresses).
pub fn clean() {
    let _ = std::fs::remove_dir_all(dir());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(itag: u32, mime: &str, codecs: &str, w: u32, h: u32, br: u64) -> Format {
        Format { itag, mime: mime.into(), codecs: codecs.into(), url: format!("https://x/{itag}?a=1&b=2"), bitrate: br, width: w, height: h, fps: 30, init: Some((0, 700)), index: Some((701, 800)), audio_default: true, ..Default::default() }
    }

    #[test]
    fn picks_h264_and_aac() {
        let s = Streams {
            video_id: "abc".into(),
            length_s: 60,
            formats: vec![
                fmt(137, "video/mp4", "avc1.640028", 1920, 1080, 4_000_000),
                fmt(399, "video/mp4", "av01.0.08M.08", 1920, 1080, 2_000_000),
                fmt(401, "video/mp4", "av01.0.12M.08", 3840, 2160, 9_000_000),
                fmt(136, "video/mp4", "avc1.4d401f", 1280, 720, 2_000_000),
                fmt(303, "video/webm", "vp9", 1920, 1080, 3_000_000),
                fmt(140, "audio/mp4", "mp4a.40.2", 0, 0, 130_000),
                fmt(251, "audio/webm", "opus", 0, 0, 140_000),
            ],
            ..Default::default()
        };
        let c = choose(&s, 1080, "h264", false, None);
        assert_eq!(c.video.as_ref().unwrap().itag, 137);
        assert_eq!(c.audio.as_ref().unwrap().itag, 140);
        let c = choose(&s, 0, "av1", false, None);
        assert_eq!(c.video.as_ref().unwrap().itag, 401);
        let c = choose(&s, 720, "h264", false, None);
        assert_eq!(c.video.as_ref().unwrap().itag, 136);
        let m = manifest(&c, 60);
        assert!(m.contains("a=1&amp;b=2") && m.contains(r#"indexRange="701-800""#));
        assert!(choose(&s, 0, "h264", true, None).video.is_none());
        assert_eq!(heights(&s), vec![2160, 1080, 720]);
    }
}
