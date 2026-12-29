// SPDX-License-Identifier: GPL-3.0-only
//! A video's streams: the player endpoint asked as each player client in turn until one hands
//! out addresses that really play (one small range request checks that), then the Piped/Invidious
//! fallback. Only the formats, captions and details are read; the answer's ad fields
//! (adPlacements, playerAds, adSlots) are ignored, so no advert is ever fetched or played.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::text::{best_thumb, str_at};
use super::{ClientSpec, YtError, clients};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Format {
    pub itag: u32,
    /// "video/mp4", "audio/webm", …
    pub mime: String,
    pub codecs: String,
    pub url: String,
    pub bitrate: u64,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub init: Option<(u64, u64)>,
    pub index: Option<(u64, u64)>,
    pub content_length: Option<u64>,
    pub audio_sample_rate: u32,
    pub audio_channels: u32,
    /// "English original", "Dutch (dubbed)" for videos with several audio tracks.
    pub audio_track: Option<String>,
    pub audio_default: bool,
    /// Dynamic range compressed audio (quieter parts louder): skipped unless nothing else.
    pub drc: bool,
    pub quality_label: String,
}

impl Format {
    pub fn is_video(&self) -> bool {
        self.mime.starts_with("video/")
    }
    pub fn is_audio(&self) -> bool {
        self.mime.starts_with("audio/")
    }
    pub fn is_mp4(&self) -> bool {
        self.mime.ends_with("/mp4")
    }
    /// "h264", "av1", "vp9", "aac", "opus".
    pub fn codec(&self) -> &'static str {
        let c = self.codecs.as_str();
        if c.starts_with("avc1") {
            "h264"
        } else if c.starts_with("av01") {
            "av1"
        } else if c.starts_with("vp9") || c.starts_with("vp09") {
            "vp9"
        } else if c.starts_with("mp4a") {
            "aac"
        } else if c.starts_with("opus") {
            "opus"
        } else {
            "other"
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Caption {
    pub lang: String,
    pub name: String,
    pub url: String,
    /// Made by speech recognition.
    pub auto: bool,
}

#[derive(Clone, Debug, Default)]
#[allow(dead_code)]
pub struct Streams {
    pub video_id: String,
    pub title: String,
    pub author: String,
    pub channel_id: String,
    pub length_s: u32,
    pub live: bool,
    pub upcoming: bool,
    pub description: String,
    pub views: Option<u64>,
    pub thumbnail: Option<String>,
    pub formats: Vec<Format>,
    pub hls: Option<String>,
    pub captions: Vec<Caption>,
    /// Which client (or fallback instance) gave these.
    pub source: String,
    /// When the addresses stop working (Unix seconds).
    pub expires_at: i64,
    /// Taller than wide (a Short).
    pub vertical: bool,
    /// Where a playback is reported to (only on an answer fetched with your account).
    pub tracking: Option<super::me::Tracking>,
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

fn range(v: Option<&Value>) -> Option<(u64, u64)> {
    let v = v?;
    let s = v.get("start")?.as_str()?.parse().ok()?;
    let e = v.get("end")?.as_str()?.parse().ok()?;
    Some((s, e))
}

/// Without an account the clients hand out plain addresses; with one, `address` unscrambles them.
fn parse_format(f: &Value, address: &dyn Fn(&Value) -> Option<String>) -> Option<Format> {
    let url = address(f)?;
    let mime_full = f.get("mimeType")?.as_str()?;
    let (mime, rest) = mime_full.split_once(';').unwrap_or((mime_full, ""));
    let codecs = rest.split('"').nth(1).unwrap_or("").to_string();
    let n = |k: &str| f.get(k).and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
    Some(Format {
        itag: n("itag") as u32,
        mime: mime.trim().to_string(),
        codecs,
        url,
        bitrate: n("bitrate"),
        width: n("width") as u32,
        height: n("height") as u32,
        fps: n("fps") as u32,
        init: range(f.get("initRange")),
        index: range(f.get("indexRange")),
        content_length: Some(n("contentLength")).filter(|x| *x > 0),
        audio_sample_rate: n("audioSampleRate") as u32,
        audio_channels: n("audioChannels") as u32,
        audio_track: f.pointer("/audioTrack/displayName").and_then(Value::as_str).map(str::to_string),
        audio_default: f.pointer("/audioTrack/audioIsDefault").and_then(Value::as_bool).unwrap_or(true),
        drc: f.get("isDrc").and_then(Value::as_bool).unwrap_or(false) || f.get("xtags").and_then(Value::as_str).is_some_and(|x| x.contains("CggKA2RyYxIBMQ")),
        quality_label: f.get("qualityLabel").and_then(Value::as_str).unwrap_or("").to_string(),
    })
}

/// Reads a player answer (any client's).
pub fn parse_streams(v: &Value, source: &str) -> Streams {
    parse_streams_with(v, source, &|f| f.get("url").and_then(Value::as_str).map(str::to_string), &|m| Some(m.to_string()))
}

pub fn parse_streams_with(v: &Value, source: &str, address: &dyn Fn(&Value) -> Option<String>, manifest: &dyn Fn(&str) -> Option<String>) -> Streams {
    let d = v.get("videoDetails").cloned().unwrap_or(Value::Null);
    let sd = v.get("streamingData").cloned().unwrap_or(Value::Null);
    let mut formats: Vec<Format> = vec![];
    for key in ["adaptiveFormats", "formats"] {
        for f in sd.get(key).and_then(Value::as_array).into_iter().flatten() {
            if let Some(f) = parse_format(f, address) {
                formats.push(f);
            }
        }
    }
    let captions = v
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|c| {
                    Some(Caption {
                        lang: c.get("languageCode")?.as_str()?.to_string(),
                        name: c.get("name").map(super::text::text).unwrap_or_default(),
                        url: c.get("baseUrl")?.as_str()?.to_string(),
                        auto: c.get("kind").and_then(Value::as_str) == Some("asr"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let vertical = formats.iter().filter(|f| f.is_video()).any(|f| f.height > f.width && f.width > 0);
    Streams {
        video_id: d.get("videoId").and_then(Value::as_str).unwrap_or("").to_string(),
        title: d.get("title").and_then(Value::as_str).unwrap_or("").to_string(),
        author: d.get("author").and_then(Value::as_str).unwrap_or("").to_string(),
        channel_id: d.get("channelId").and_then(Value::as_str).unwrap_or("").to_string(),
        length_s: d.get("lengthSeconds").and_then(Value::as_str).and_then(|s| s.parse().ok()).unwrap_or(0),
        live: d.get("isLive").and_then(Value::as_bool).unwrap_or(false) || d.get("isLiveContent").and_then(Value::as_bool).unwrap_or(false) && sd.get("hlsManifestUrl").is_some() && d.get("lengthSeconds").and_then(Value::as_str) == Some("0"),
        upcoming: d.get("isUpcoming").and_then(Value::as_bool).unwrap_or(false),
        description: d.get("shortDescription").and_then(Value::as_str).unwrap_or("").to_string(),
        views: d.get("viewCount").and_then(Value::as_str).and_then(|s| s.parse().ok()),
        thumbnail: d.get("thumbnail").and_then(best_thumb),
        hls: sd.get("hlsManifestUrl").and_then(Value::as_str).and_then(manifest),
        formats,
        captions,
        source: source.to_string(),
        expires_at: now() + sd.get("expiresInSeconds").and_then(Value::as_str).and_then(|s| s.parse::<i64>().ok()).unwrap_or(5 * 3600),
        vertical,
        tracking: None,
    }
}

/// Asks one client for `id`'s player answer.
pub async fn ask(client: &ClientSpec, id: &str) -> anyhow::Result<Value> {
    ask_with(client, id, None).await
}

/// `sts`: the player code's timestamp, for clients whose addresses need it.
pub async fn ask_with(client: &ClientSpec, id: &str, sts: Option<u32>) -> anyhow::Result<Value> {
    let mut body = json!({
        "videoId": id,
        "contentCheckOk": true,
        "racyCheckOk": true,
        "playbackContext": { "contentPlaybackContext": { "html5Preference": "HTML5_PREF_WANTS" } },
    });
    if let Some(sts) = sts {
        body["playbackContext"]["contentPlaybackContext"]["signatureTimestamp"] = json!(sts);
    }
    super::call("player", client, body).await
}

/// How the last video was fetched while "Fetch videos with my account" is on: Some(true) with your
/// account, Some(false) without (the note says why), None when the switch is off or nothing played yet.
static LAST_ACCOUNT: std::sync::Mutex<(Option<bool>, String)> = std::sync::Mutex::new((None, String::new()));

pub fn last_account() -> (Option<bool>, String) {
    LAST_ACCOUNT.lock().map(|g| g.clone()).unwrap_or((None, String::new()))
}

fn note(with: Option<bool>, why: impl Into<String>) {
    if let Ok(mut g) = LAST_ACCOUNT.lock() {
        *g = (with, why.into());
    }
}

/// "Sign in to confirm you're not a bot" (answers are asked in English). Not the age check and not
/// a members-only or private video, which have their own reasons.
pub fn is_bot_check(status: &str, reason: &str) -> bool {
    let r = reason.to_lowercase();
    r.contains("not a bot") || (status == "LOGIN_REQUIRED" && r.contains("bot"))
}

/// `id`'s streams fetched with your account ("Fetch videos with my account"): the account client's
/// player answer, its addresses unscrambled with YouTube's player code in the sandbox. None when
/// that didn't give playable streams ([`last_account`] says why); the caller then goes on without
/// the account.
pub async fn account_streams(id: &str) -> Option<Streams> {
    let c = clients::account();
    if crate::data::account::auth_headers(&c.key).await.is_empty() {
        return None;
    }
    let r: anyhow::Result<Result<Streams, &'static str>> = async {
        let player = super::playerjs::current().await?;
        let v = ask_with(&c, id, Some(player.sts)).await?;
        let status = str_at(&v, "/playabilityStatus/status").unwrap_or("");
        if status != "OK" && status != "LIVE_STREAM_OFFLINE" {
            let reason = v.pointer("/playabilityStatus/reason").map(super::text::text).unwrap_or_default();
            return Ok(Err(if is_bot_check(status, &reason) { "bot-check" } else { "refused" }));
        }
        let sd = v.get("streamingData").cloned().unwrap_or(Value::Null);
        let formats: Vec<&Value> = ["adaptiveFormats", "formats"].iter().flat_map(|k| sd.get(*k).and_then(Value::as_array).into_iter().flatten()).collect();
        let mut ns = std::collections::BTreeSet::new();
        let mut lens = std::collections::BTreeSet::new();
        for f in &formats {
            let (n, len) = super::playerjs::needs(f);
            ns.extend(n);
            lens.extend(len);
        }
        ns.extend(sd.get("hlsManifestUrl").and_then(Value::as_str).and_then(super::playerjs::manifest_n));
        let solved = super::playerjs::solve(&player, &ns, &lens).await?;
        let mut s = parse_streams_with(&v, clients::ACCOUNT, &|f| super::playerjs::address(f, &solved), &|m| super::playerjs::manifest_address(m, &solved));
        s.tracking = super::me::Tracking::from_player(id, &v);
        if s.upcoming && s.formats.is_empty() && s.hls.is_none() {
            return Ok(Ok(s));
        }
        if s.formats.is_empty() && s.hls.is_none() {
            return Ok(Err(if !formats.is_empty() || sd.get("serverAbrStreamingUrl").is_some() { "no-plain-addresses" } else { "no-streams" }));
        }
        if !reachable(&s, &c.user_agent).await {
            // Perhaps YouTube moved on to a newer player since the id was asked.
            super::playerjs::forget_current();
            return Ok(Err("addresses-refused"));
        }
        Ok(Ok(s))
    }
    .await;
    match r {
        Ok(Ok(s)) => {
            note(Some(true), "account");
            tracing::info!("player: {id} with the account");
            Some(s)
        }
        Ok(Err(why)) => {
            note(Some(false), why);
            tracing::warn!("player: not with the account: {why}");
            None
        }
        Err(e) => {
            let m: String = e.to_string().chars().take(80).collect();
            tracing::warn!("player: not with the account: {m}");
            note(Some(false), format!("failed: {m}"));
            None
        }
    }
}

/// Checks the first bytes of one format really come (a 403 means this client's addresses need a
/// token now).
async fn reachable(s: &Streams, ua: &str) -> bool {
    let f = s.formats.iter().filter(|f| f.is_audio()).min_by_key(|f| f.bitrate).or(s.formats.first());
    let url = match (f, &s.hls) {
        (Some(f), _) => f.url.clone(),
        (None, Some(h)) => h.clone(),
        _ => return false,
    };
    match super::http().get(&url).header("Range", "bytes=0-1023").header("User-Agent", ua).send().await {
        Ok(r) => r.status().is_success(),
        Err(_) => false,
    }
}

/// The streams of `id`: every player client in turn, then the fallback instance (if one is set).
pub async fn streams(id: &str) -> anyhow::Result<Streams> {
    // With your account first, when you turned that on; everything below is the way without one.
    if crate::data::prefs::read_fresh().account_fetch && crate::data::account::signed_in() {
        if !clients::was_refused(id, clients::ACCOUNT) {
            if let Some(s) = account_streams(id).await {
                return Ok(s);
            }
        }
    } else {
        note(None, "");
    }
    let mut first_error: Option<String> = None;
    let mut bot_check = false;
    let mut retried_visitor = false;
    let mut no_connection = None;
    let list = clients::players_for(id);
    let mut i = 0;
    while i < list.len() {
        let c = &list[i];
        match ask(c, id).await {
            Ok(v) => {
                no_connection = None;
                let status = str_at(&v, "/playabilityStatus/status").unwrap_or("").to_string();
                let reason = v.pointer("/playabilityStatus/reason").map(super::text::text).unwrap_or_default();
                if status == "OK" || status == "LIVE_STREAM_OFFLINE" {
                    let s = parse_streams(&v, &c.key);
                    if s.upcoming && s.formats.is_empty() && s.hls.is_none() {
                        return Ok(s);
                    }
                    if (!s.formats.is_empty() || s.hls.is_some()) && reachable(&s, &c.user_agent).await {
                        clients::worked(&c.key);
                        tracing::info!("player: {id} from {}", c.key);
                        return Ok(s);
                    }
                    tracing::warn!("player: {} gave no usable streams for {id}", c.key);
                } else {
                    tracing::warn!("player: {} says {status} {reason}", c.key);
                    bot_check |= is_bot_check(&status, &reason);
                    // A bot check: once more with a new visitor ID.
                    if reason.to_lowercase().contains("bot") && !retried_visitor {
                        retried_visitor = true;
                        super::reset_visitor();
                        continue;
                    }
                    if first_error.is_none() && !reason.is_empty() {
                        first_error = Some(reason);
                    }
                }
            }
            Err(e) => {
                tracing::warn!("player: {} failed: {e}", c.key);
                // No connection: asking as another client waits just as long for nothing.
                if e.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_connect() || r.is_timeout()) {
                    no_connection = Some(e);
                    break;
                }
                // The connection broke off before an answer.
                if first_error.is_none() && e.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_request()) {
                    no_connection = Some(e);
                } else if first_error.is_none() {
                    first_error = Some(e.to_string());
                }
            }
        }
        i += 1;
    }
    match super::fallback::streams(id).await {
        Ok(Some(s)) => return Ok(s),
        Ok(None) => {}
        Err(e) => tracing::warn!("player: fallback failed: {e}"),
    }
    if let Some(e) = no_connection {
        return Err(e);
    }
    Err(YtError { message: first_error.unwrap_or_else(|| crate::i18n::t("YouTube didn't hand out this video's streams").to_string()), final_answer: true, bot_check }.into())
}
