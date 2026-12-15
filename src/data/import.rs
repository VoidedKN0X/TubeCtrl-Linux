// SPDX-License-Identifier: GPL-3.0-only
//! Importing a library from elsewhere, recognised by what's inside the file:
//! - YouTube Takeout: subscriptions.csv, watch-history.json, a playlist's "… videos.csv" (and the
//!   older playlist CSV with its header block);
//! - NewPipe: the subscriptions export (JSON);
//! - FreeTube: the subscriptions/profiles export (.db, one JSON object per line);
//! - LibreTube: the backup JSON (subscriptions, history, playlists, watch positions);
//! - TubeCtrl's own library export;
//! - any text file with channel addresses, one per line.

use serde_json::Value;

use super::library::{HistoryEntry, Library, LocalPlaylist, Subscription};
use crate::yt::links::{Target, parse as parse_link};
use crate::yt::models::Video;

fn channel_id_from_url(u: &str) -> Option<String> {
    match parse_link(u) {
        Some(Target::Channel(c)) if c.starts_with("UC") => Some(c),
        _ => None,
    }
}

fn csv_line(line: &str) -> Vec<String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut cur)),
            _ => cur.push(c),
        }
    }
    out.push(cur);
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

fn valid_video_id(s: &str) -> bool {
    s.len() == 11 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// What `content` (the file `name`) holds, as a library to merge. Err when nothing was recognised.
pub fn parse(name: &str, content: &str) -> anyhow::Result<Library> {
    let mut lib = Library::default();
    let trimmed = content.trim_start_matches('\u{feff}').trim();
    let now = super::library::now();
    // The whole file as one JSON value (a FreeTube file with several lines isn't one: it's read below).
    let whole = if trimmed.starts_with('{') || trimmed.starts_with('[') { serde_json::from_str::<Value>(trimmed).ok() } else { None };
    if let Some(v) = whole {
        {
            // TubeCtrl's own export.
            if v.get("tubectrl_library").is_some() {
                return Ok(serde_json::from_value(v)?);
            }
            // NewPipe subscriptions, LibreTube's "subscriptions" (channelId/url/name), and a FreeTube
            // profiles file with one line (its subscriptions have "id").
            if let Some(subs) = v.get("subscriptions").and_then(Value::as_array) {
                for s in subs {
                    let id = s
                        .get("channelId")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .or_else(|| s.get("url").and_then(Value::as_str).and_then(channel_id_from_url))
                        .or_else(|| s.get("id").and_then(Value::as_str).filter(|i| i.starts_with("UC")).map(str::to_string));
                    if let Some(id) = id {
                        let name = s.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                        let avatar = s.get("avatar").or_else(|| s.get("thumbnail")).and_then(Value::as_str).map(str::to_string);
                        lib.subscriptions.push(Subscription { id, name, avatar, added_at: now, notify: false });
                    }
                }
            }
            // LibreTube: watchHistory, playlists, watchPositions.
            if let Some(h) = v.get("watchHistory").and_then(Value::as_array) {
                for e in h {
                    let id = e.get("videoId").and_then(Value::as_str).unwrap_or("");
                    if valid_video_id(id) {
                        lib.history.push(HistoryEntry {
                            video: Video { id: id.into(), title: e.get("title").and_then(Value::as_str).unwrap_or("").into(), channel: e.get("uploader").and_then(Value::as_str).unwrap_or("").into(), channel_id: e.get("uploaderUrl").and_then(Value::as_str).unwrap_or("").trim_start_matches("/channel/").into(), duration_s: e.get("duration").and_then(Value::as_u64).map(|d| d as u32), ..Default::default() },
                            watched_at: e.get("currentTime").and_then(Value::as_i64).map(|t| t / 1000).unwrap_or(now),
                        });
                    }
                }
            }
            if let Some(ps) = v.get("playlists").and_then(Value::as_array) {
                for p in ps {
                    let name = p.pointer("/playlist/name").or_else(|| p.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
                    let videos: Vec<Video> = p
                        .get("videos")
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(|x| {
                            let id = x.get("videoId").and_then(Value::as_str)?;
                            valid_video_id(id).then(|| Video { id: id.into(), title: x.get("title").and_then(Value::as_str).unwrap_or("").into(), channel: x.get("uploader").and_then(Value::as_str).unwrap_or("").into(), ..Default::default() })
                        }).collect())
                        .unwrap_or_default();
                    if !name.is_empty() {
                        lib.playlists.push(LocalPlaylist { id: format!("local-{now}-{}", rand::random::<u32>()), name, videos, created_at: now });
                    }
                }
            }
            if let Some(ps) = v.get("watchPositions").and_then(Value::as_array) {
                for p in ps {
                    if let (Some(id), Some(pos)) = (p.get("videoId").and_then(Value::as_str), p.get("position").and_then(Value::as_i64)) {
                        lib.positions.insert(id.into(), (pos, 0));
                    }
                }
            }
            // Takeout's watch-history.json: [{title: "Watched …", titleUrl, subtitles: [{name, url}], time}].
            if let Some(a) = v.as_array() {
                for e in a {
                    let Some(url) = e.get("titleUrl").and_then(Value::as_str) else { continue };
                    let Some(Target::Video(id, _)) = parse_link(url) else { continue };
                    let title = e.get("title").and_then(Value::as_str).unwrap_or("");
                    let title = title.strip_prefix("Watched ").unwrap_or(title).to_string();
                    let ch = e.pointer("/subtitles/0");
                    lib.history.push(HistoryEntry {
                        video: Video {
                            id,
                            title,
                            channel: ch.and_then(|c| c.get("name")).and_then(Value::as_str).unwrap_or("").into(),
                            channel_id: ch.and_then(|c| c.get("url")).and_then(Value::as_str).and_then(channel_id_from_url).unwrap_or_default(),
                            ..Default::default()
                        },
                        watched_at: e.get("time").and_then(Value::as_str).and_then(crate::yt::feed::parse_date).unwrap_or(now),
                    });
                }
            }
        }
    } else if trimmed.lines().next().is_some_and(|l| l.trim_start().starts_with('{')) {
        // FreeTube: one JSON object per line, profiles with subscriptions [{id, name, thumbnail}]. (A
        // single-line file is read as JSON above, with the same "id" field.)
        for line in trimmed.lines() {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            for s in v.get("subscriptions").and_then(Value::as_array).into_iter().flatten() {
                if let Some(id) = s.get("id").and_then(Value::as_str).filter(|i| i.starts_with("UC")) {
                    if !lib.subscriptions.iter().any(|x| x.id == id) {
                        lib.subscriptions.push(Subscription { id: id.into(), name: s.get("name").and_then(Value::as_str).unwrap_or("").into(), avatar: s.get("thumbnail").and_then(Value::as_str).map(str::to_string), added_at: now, notify: false });
                    }
                }
            }
        }
    } else {
        // CSV: subscriptions (Channel Id,Channel Url,Channel Title), or a playlist's videos.
        let mut videos = vec![];
        for line in trimmed.lines() {
            let cols = csv_line(line);
            let first = cols.first().map(String::as_str).unwrap_or("");
            if first.starts_with("UC") && first.len() == 24 {
                let name = cols.get(2).cloned().unwrap_or_default();
                lib.subscriptions.push(Subscription { id: first.into(), name, avatar: None, added_at: now, notify: false });
            } else if valid_video_id(first) {
                videos.push(Video { id: first.into(), ..Default::default() });
            } else if let Some(id) = channel_id_from_url(line.trim()) {
                lib.subscriptions.push(Subscription { id, name: String::new(), avatar: None, added_at: now, notify: false });
            }
        }
        if !videos.is_empty() {
            let base = std::path::Path::new(name).file_stem().and_then(|s| s.to_str()).unwrap_or("Imported");
            let pname = base.trim_end_matches("-videos").trim_end_matches(" videos").trim().to_string();
            lib.playlists.push(LocalPlaylist { id: format!("local-{now}-{}", rand::random::<u32>()), name: if pname.is_empty() { "Imported".into() } else { pname }, videos, created_at: now });
        }
    }
    if lib.subscriptions.is_empty() && lib.history.is_empty() && lib.playlists.is_empty() && lib.positions.is_empty() {
        anyhow::bail!("{}", crate::i18n::t("Nothing in this file could be imported"));
    }
    Ok(lib)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takeout_csv() {
        let l = parse("subscriptions.csv", "Channel Id,Channel Url,Channel Title\nUCXuqSBlHAE6Xw-yeJA0Tunw,http://www.youtube.com/channel/UCXuqSBlHAE6Xw-yeJA0Tunw,\"Tech, Tips\"\n").unwrap();
        assert_eq!(l.subscriptions.len(), 1);
        assert_eq!(l.subscriptions[0].name, "Tech, Tips");
    }

    #[test]
    fn newpipe_json() {
        let l = parse("subs.json", r#"{"app_version":"0.27","subscriptions":[{"service_id":0,"url":"https://www.youtube.com/channel/UCXuqSBlHAE6Xw-yeJA0Tunw","name":"A"}]}"#).unwrap();
        assert_eq!(l.subscriptions[0].id, "UCXuqSBlHAE6Xw-yeJA0Tunw");
    }

    #[test]
    fn takeout_history() {
        let l = parse("watch-history.json", r#"[{"header":"YouTube","title":"Watched A video","titleUrl":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","subtitles":[{"name":"Chan","url":"https://www.youtube.com/channel/UCXuqSBlHAE6Xw-yeJA0Tunw"}],"time":"2024-01-02T03:04:05.000Z"}]"#).unwrap();
        assert_eq!(l.history[0].video.title, "A video");
        assert_eq!(l.history[0].video.channel_id, "UCXuqSBlHAE6Xw-yeJA0Tunw");
    }

    #[test]
    fn playlist_csv() {
        let l = parse("Music-videos.csv", "Video ID,Playlist Video Creation Timestamp\ndQw4w9WgXcQ,2024-01-01T00:00:00+00:00\n").unwrap();
        assert_eq!(l.playlists[0].name, "Music");
        assert_eq!(l.playlists[0].videos.len(), 1);
    }

    #[test]
    fn freetube_one_line() {
        let l = parse("profiles.db", "{\"name\":\"All\",\"subscriptions\":[{\"id\":\"UCXuqSBlHAE6Xw-yeJA0Tunw\",\"name\":\"A\",\"thumbnail\":\"https://x\"}]}\n").unwrap();
        assert_eq!(l.subscriptions.len(), 1);
        assert_eq!(l.subscriptions[0].id, "UCXuqSBlHAE6Xw-yeJA0Tunw");
        assert_eq!(l.subscriptions[0].name, "A");
        assert_eq!(l.subscriptions[0].avatar.as_deref(), Some("https://x"));
    }

    #[test]
    fn freetube_lines() {
        let l = parse("subscriptions.db", "{\"name\":\"All\",\"subscriptions\":[{\"id\":\"UCXuqSBlHAE6Xw-yeJA0Tunw\",\"name\":\"A\"}]}\n{\"name\":\"Other\",\"subscriptions\":[{\"id\":\"UCaaaaaaaaaaaaaaaaaaaaaa\",\"name\":\"B\"},{\"id\":\"UCXuqSBlHAE6Xw-yeJA0Tunw\",\"name\":\"A\"}]}\n").unwrap();
        assert_eq!(l.subscriptions.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["A", "B"]);
    }

    #[test]
    fn nothing() {
        assert!(parse("x.txt", "hello").is_err());
    }
}
