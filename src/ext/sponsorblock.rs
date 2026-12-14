// SPDX-License-Identifier: GPL-3.0-only
//! SponsorBlock (sponsor.ajay.app): segments people marked in videos (sponsors, self promotion,
//! "like and subscribe", intros, …), each skipped, offered with a button, only marked on the seek
//! bar, or ignored, per category as you set it. Asked privately: only the first four characters
//! of the video ID's SHA-256 go to the server, which answers for every video starting with them.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::Digest;

/// Categories: key, name, description, colour (SponsorBlock's own).
pub const CATEGORIES: [(&str, &str, &str, u32); 10] = [
    ("sponsor", "Sponsor", "Paid promotion, paid referrals and direct advertisements", 0x00D400),
    ("selfpromo", "Unpaid/Self promotion", "Merch, donations, or the channel's own other content", 0xFFFF00),
    ("interaction", "Interaction reminder", "\"Like and subscribe\" and similar reminders", 0xCC00FF),
    ("intro", "Intermission/Intro animation", "An interval without actual content: a pause, a static frame, an intro animation", 0x00FFFF),
    ("outro", "Endcards/Credits", "Credits or the end cards, after the actual content", 0x0202ED),
    ("preview", "Preview/Recap", "A recap of earlier episodes or a preview of what's coming", 0x008FD6),
    ("music_offtopic", "Music: Non-music section", "Parts of music videos without music", 0xFF9900),
    ("filler", "Filler tangent/Jokes", "Tangents and jokes not needed to understand the main content", 0x7300FF),
    ("poi_highlight", "Highlight", "The part of the video most people are looking for", 0xFF1684),
    ("exclusive_access", "Exclusive access", "The whole video shows a product or service the creator got free or early", 0x008A5C),
];

/// What to do with a category: "auto", "auto_once", "manual", "show" or "off".
pub fn default_action(cat: &str) -> &'static str {
    match cat {
        "sponsor" => "auto",
        "selfpromo" | "interaction" | "poi_highlight" | "exclusive_access" => "manual",
        "intro" | "outro" | "preview" | "filler" => "show",
        "music_offtopic" => "manual",
        _ => "off",
    }
}

pub fn color(cat: &str) -> u32 {
    CATEGORIES.iter().find(|c| c.0 == cat).map(|c| c.3).unwrap_or(0xAAAAAA)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Segment {
    pub uuid: String,
    pub category: String,
    /// "skip", "mute", "full", "poi" or "chapter".
    pub action: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub votes: i64,
    pub locked: bool,
    /// Chapters' names.
    pub description: String,
}

impl Segment {
    pub fn contains(&self, ms: i64) -> bool {
        ms >= self.start_ms && ms < self.end_ms
    }
}

pub fn prefix(video_id: &str) -> String {
    hex::encode(sha2::Sha256::digest(video_id.as_bytes()))[..4].to_string()
}

/// The server (a mirror can be set; SponsorBlock's own by default).
pub fn server() -> String {
    let s = crate::data::prefs::read_fresh().sb_server;
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() { "https://sponsor.ajay.app".into() } else { s.to_string() }
}

/// The segments for `video_id`, of every category (the settings decide what happens with each).
pub async fn segments(video_id: &str) -> anyhow::Result<Vec<Segment>> {
    let cats: Vec<&str> = CATEGORIES.iter().map(|c| c.0).collect();
    let url = format!(
        "{}/api/skipSegments/{}?categories={}&actionTypes={}",
        server(),
        prefix(video_id),
        url::form_urlencoded::byte_serialize(serde_json::to_string(&cats)?.as_bytes()).collect::<String>(),
        url::form_urlencoded::byte_serialize(r#"["skip","mute","full","poi","chapter"]"#.as_bytes()).collect::<String>()
    );
    let Some(v) = crate::yt::get_json(&url).await? else { return Ok(vec![]) };
    let mut out = vec![];
    for entry in v.as_array().into_iter().flatten() {
        if entry.get("videoID").and_then(Value::as_str) != Some(video_id) {
            continue;
        }
        for s in entry.get("segments").and_then(Value::as_array).into_iter().flatten() {
            let seg = s.get("segment").and_then(Value::as_array);
            let a = seg.and_then(|x| x.first()).and_then(Value::as_f64).unwrap_or(0.0);
            let b = seg.and_then(|x| x.get(1)).and_then(Value::as_f64).unwrap_or(0.0);
            out.push(Segment {
                uuid: s.get("UUID").and_then(Value::as_str).unwrap_or("").into(),
                category: s.get("category").and_then(Value::as_str).unwrap_or("").into(),
                action: s.get("actionType").and_then(Value::as_str).unwrap_or("skip").into(),
                start_ms: (a * 1000.0) as i64,
                end_ms: (b * 1000.0) as i64,
                votes: s.get("votes").and_then(Value::as_i64).unwrap_or(0),
                locked: s.get("locked").and_then(Value::as_i64).unwrap_or(0) == 1,
                description: s.get("description").and_then(Value::as_str).unwrap_or("").into(),
            });
        }
    }
    out.sort_by_key(|s| s.start_ms);
    Ok(out)
}

/// Tells SponsorBlock a segment was skipped (its view counter; anonymous, only when you allow it).
pub async fn count_skip(uuid: &str) {
    let url = format!("{}/api/viewedVideoSponsorTime?UUID={}", server(), url::form_urlencoded::byte_serialize(uuid.as_bytes()).collect::<String>());
    let _ = crate::yt::http().post(&url).send().await;
}

#[cfg(test)]
mod tests {
    #[test]
    fn prefix() {
        // sha256("2Dnj9Dw-lX0") starts with d595 (checked against the server).
        assert_eq!(super::prefix("2Dnj9Dw-lX0"), "d595");
    }
}
