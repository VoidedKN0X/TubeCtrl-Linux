// SPDX-License-Identifier: GPL-3.0-only
//! The optional fallback: when none of the player clients works (YouTube changed something), a
//! Piped or Invidious instance you choose in Settings is asked for the streams instead. Its
//! addresses go through the instance (Invidious with local=true, Piped's proxy), so they work
//! whatever address the instance itself has. Off unless you set an instance.

use serde_json::Value;

use super::player::{Caption, Format, Streams};

fn num(v: &Value, k: &str) -> u64 {
    v.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0)
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn range_str(r: &str) -> Option<(u64, u64)> {
    let (a, b) = r.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

fn absolute(base: &str, u: &str) -> String {
    if u.starts_with("http") { u.to_string() } else { format!("{}{}", base.trim_end_matches('/'), u) }
}

/// Invidious' /api/v1/videos answer.
fn invidious(base: &str, v: &Value, id: &str) -> Streams {
    let mut formats = vec![];
    for f in v.get("adaptiveFormats").and_then(Value::as_array).into_iter().flatten() {
        let ty = s(f, "type");
        let (mime, rest) = ty.split_once(';').unwrap_or((ty, ""));
        let (w, h) = s(f, "size").split_once('x').map(|(a, b)| (a.parse().unwrap_or(0), b.parse().unwrap_or(0))).unwrap_or((0, 0));
        formats.push(Format {
            itag: num(f, "itag") as u32,
            mime: mime.trim().into(),
            codecs: rest.split('"').nth(1).unwrap_or("").into(),
            url: absolute(base, s(f, "url")),
            bitrate: num(f, "bitrate"),
            width: w,
            height: h,
            fps: num(f, "fps") as u32,
            init: range_str(s(f, "init")),
            index: range_str(s(f, "index")),
            content_length: Some(num(f, "clen")).filter(|x| *x > 0),
            audio_sample_rate: num(f, "audioSampleRate") as u32,
            audio_channels: num(f, "audioChannels") as u32,
            audio_default: true,
            quality_label: s(f, "qualityLabel").into(),
            ..Default::default()
        });
    }
    let captions = v
        .get("captions")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|c| Caption { lang: s(c, "language_code").into(), name: s(c, "label").into(), url: absolute(base, s(c, "url")), auto: s(c, "label").contains("auto") }).collect())
        .unwrap_or_default();
    Streams {
        tracking: None,
        video_id: id.into(),
        title: s(v, "title").into(),
        author: s(v, "author").into(),
        channel_id: s(v, "authorId").into(),
        length_s: num(v, "lengthSeconds") as u32,
        live: v.get("liveNow").and_then(Value::as_bool).unwrap_or(false),
        upcoming: v.get("isUpcoming").and_then(Value::as_bool).unwrap_or(false),
        description: s(v, "description").into(),
        views: Some(num(v, "viewCount")),
        thumbnail: None,
        hls: v.get("hlsUrl").and_then(Value::as_str).map(|u| absolute(base, u)),
        formats,
        captions,
        source: "invidious".into(),
        expires_at: now() + 3 * 3600,
        vertical: false,
    }
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Piped's /streams answer.
fn piped(v: &Value, id: &str) -> Streams {
    let mut formats = vec![];
    for (key, audio) in [("videoStreams", false), ("audioStreams", true)] {
        for f in v.get(key).and_then(Value::as_array).into_iter().flatten() {
            if !audio && !f.get("videoOnly").and_then(Value::as_bool).unwrap_or(false) {
                continue;
            }
            let (a, b) = (num(f, "initStart"), num(f, "initEnd"));
            let (c, d) = (num(f, "indexStart"), num(f, "indexEnd"));
            formats.push(Format {
                itag: num(f, "itag") as u32,
                mime: s(f, "mimeType").into(),
                codecs: s(f, "codec").into(),
                url: s(f, "url").into(),
                bitrate: num(f, "bitrate"),
                width: num(f, "width") as u32,
                height: num(f, "height") as u32,
                fps: num(f, "fps") as u32,
                init: if b > 0 { Some((a, b)) } else { None },
                index: if d > 0 { Some((c, d)) } else { None },
                content_length: Some(num(f, "contentLength")).filter(|x| *x > 0),
                audio_sample_rate: 44100,
                audio_channels: 2,
                audio_track: f.get("audioTrackName").and_then(Value::as_str).map(str::to_string),
                audio_default: s(f, "audioTrackType").is_empty() || s(f, "audioTrackType") == "ORIGINAL",
                quality_label: s(f, "quality").into(),
                ..Default::default()
            });
        }
    }
    let captions = v
        .get("subtitles")
        .and_then(Value::as_array)
        .map(|a| a.iter().map(|c| Caption { lang: s(c, "code").into(), name: s(c, "name").into(), url: s(c, "url").into(), auto: c.get("autoGenerated").and_then(Value::as_bool).unwrap_or(false) }).collect())
        .unwrap_or_default();
    Streams {
        tracking: None,
        video_id: id.into(),
        title: s(v, "title").into(),
        author: s(v, "uploader").into(),
        channel_id: s(v, "uploaderUrl").trim_start_matches("/channel/").into(),
        length_s: num(v, "duration") as u32,
        live: v.get("livestream").and_then(Value::as_bool).unwrap_or(false),
        upcoming: false,
        description: s(v, "description").into(),
        views: Some(num(v, "views")),
        thumbnail: v.get("thumbnailUrl").and_then(Value::as_str).map(str::to_string),
        hls: v.get("hls").and_then(Value::as_str).filter(|h| !h.is_empty()).map(str::to_string),
        formats,
        captions,
        source: "piped".into(),
        expires_at: now() + 3 * 3600,
        vertical: false,
    }
}

/// The streams from the fallback instance; Ok(None) when none is set.
pub async fn streams(id: &str) -> anyhow::Result<Option<Streams>> {
    let base = crate::data::prefs::read_fresh().fallback_instance.trim().trim_end_matches('/').to_string();
    if base.is_empty() {
        return Ok(None);
    }
    if !base.starts_with("https://") && !(crate::test_mode() && base.starts_with("http://127.0.0.1:")) {
        anyhow::bail!("{}", crate::i18n::t("The fallback instance needs an https:// address"));
    }
    if let Ok(Some(v)) = super::get_json(&format!("{base}/api/v1/videos/{id}?local=true")).await {
        if v.get("adaptiveFormats").is_some() {
            return Ok(Some(invidious(&base, &v, id)));
        }
    }
    if let Some(v) = super::get_json(&format!("{base}/streams/{id}")).await? {
        if v.get("videoStreams").is_some() || v.get("audioStreams").is_some() {
            return Ok(Some(piped(&v, id)));
        }
        if let Some(e) = v.get("error").and_then(Value::as_str) {
            anyhow::bail!("{e}");
        }
    }
    Ok(None)
}
