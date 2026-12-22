// SPDX-License-Identifier: GPL-3.0-only
//! The watch page's details (the "next" endpoint): likes, the channel, chapters, related videos
//! and where the comments start.

use serde_json::{Value, json};

use super::models::{Chapter, Video};
use super::parse::{find, find_all, videos};
use super::text::{field, parse_count, small_thumb, str_at, text};

#[derive(Clone, Debug, Default)]
pub struct WatchInfo {
    pub title: String,
    pub views: Option<u64>,
    /// "Dec 13, 2026" or "Streamed live on …".
    pub date: String,
    pub likes_text: String,
    pub channel: String,
    pub channel_id: String,
    pub channel_avatar: Option<String>,
    pub subscribers: String,
    pub description: String,
    pub chapters: Vec<Chapter>,
    pub related: Vec<Video>,
    pub related_more: Option<String>,
    pub comments_token: Option<String>,
    pub comment_count: String,
    /// Your rating when signed in: "like", "dislike" or "none".
    pub my_rating: String,
}

pub async fn info(id: &str) -> anyhow::Result<WatchInfo> {
    let v = super::watch("next", json!({ "videoId": id, "contentCheckOk": true, "racyCheckOk": true })).await?;
    Ok(parse(&v))
}

pub fn parse(v: &Value) -> WatchInfo {
    let mut w = WatchInfo { my_rating: super::me::rating_in(v), ..Default::default() };
    if let Some(p) = find(v, "videoPrimaryInfoRenderer") {
        w.title = field(p, "title");
        // originalViewCount is "0" on some videos now: then the text ("1,234,567 views").
        w.views = p.pointer("/viewCount/videoViewCountRenderer/originalViewCount").and_then(Value::as_str).and_then(|s| s.parse().ok()).filter(|n: &u64| *n > 0).or_else(|| p.pointer("/viewCount/videoViewCountRenderer/viewCount").map(text).as_deref().and_then(parse_count));
        w.date = field(p, "dateText");
    }
    if let Some(s) = find(v, "videoSecondaryInfoRenderer") {
        if let Some(o) = s.pointer("/owner/videoOwnerRenderer") {
            w.channel = field(o, "title");
            w.channel_id = str_at(o, "/navigationEndpoint/browseEndpoint/browseId").unwrap_or("").to_string();
            w.channel_avatar = o.get("thumbnail").and_then(small_thumb);
            w.subscribers = field(o, "subscriberCountText");
        }
        w.description = s.get("attributedDescription").map(text).unwrap_or_default();
    }
    if let Some(l) = find(v, "likeButtonViewModel") {
        if let Some(t) = find(l, "title").and_then(Value::as_str) {
            w.likes_text = t.to_string();
        }
    }
    // Chapters: the player bar's markers, else the description's chapter list.
    let mut ch = vec![];
    find_all(v, "chapterRenderer", &mut ch);
    w.chapters = ch.iter().map(|c| Chapter { title: field(c, "title"), start_ms: c.get("timeRangeStartMillis").and_then(Value::as_i64).unwrap_or(0), thumbnail: c.get("thumbnail").and_then(super::text::best_thumb) }).collect();
    if w.chapters.is_empty() {
        let mut mk = vec![];
        find_all(v, "macroMarkersListItemRenderer", &mut mk);
        for m in mk {
            let t = field(m, "timeDescription");
            if let Some(secs) = super::text::parse_clock(&t) {
                let title = field(m, "title");
                if !w.chapters.iter().any(|c| c.start_ms == secs as i64 * 1000) {
                    w.chapters.push(Chapter { title, start_ms: secs as i64 * 1000, thumbnail: m.get("thumbnail").and_then(super::text::best_thumb) });
                }
            }
        }
    }
    if let Some(sec) = v.pointer("/contents/twoColumnWatchNextResults/secondaryResults") {
        w.related = videos(sec);
        w.related_more = super::parse::continuation(sec);
    }
    // Comments: the item section for them holds the first token.
    let mut sections = vec![];
    find_all(v, "itemSectionRenderer", &mut sections);
    for s in sections {
        // The first one also brings the "Top / Newest" header.
        if s.get("sectionIdentifier").and_then(Value::as_str) == Some("comment-item-section") && w.comments_token.is_none() {
            w.comments_token = super::parse::continuation(s);
        }
    }
    let mut panels = vec![];
    find_all(v, "engagementPanelSectionListRenderer", &mut panels);
    for p in panels {
        if p.get("panelIdentifier").and_then(Value::as_str) == Some("engagement-panel-comments-section") {
            if let Some(h) = p.pointer("/header/engagementPanelTitleHeaderRenderer") {
                w.comment_count = field(h, "contextualInfo");
            }
            if w.comments_token.is_none() {
                w.comments_token = super::parse::continuation(p);
            }
        }
    }
    w
}

/// More related videos.
pub async fn more_related(token: &str) -> anyhow::Result<super::models::Page> {
    let v = super::watch("next", serde_json::json!({ "continuation": token })).await?;
    Ok(super::parse::page(v.get("onResponseReceivedEndpoints").unwrap_or(&v)))
}

/// Chapters written in the description ("00:00 Intro" lines), for videos without real ones.
pub fn chapters_from_description(desc: &str) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = vec![];
    for line in desc.lines() {
        let l = line.trim();
        let first = l.split_whitespace().next().unwrap_or("");
        let stamp = first.trim_matches(|c: char| !c.is_ascii_digit() && c != ':');
        if !stamp.contains(':') {
            continue;
        }
        if let Some(secs) = super::text::parse_clock(stamp) {
            let title = l[first.len()..].trim().trim_start_matches(['-', '–', '|', ':']).trim().to_string();
            out.push(Chapter { title, start_ms: secs as i64 * 1000, thumbnail: None });
        }
    }
    // Real chapter lists start at 0:00 and go up.
    if out.len() >= 2 && out[0].start_ms == 0 && out.windows(2).all(|w| w[0].start_ms < w[1].start_ms) { out } else { vec![] }
}

#[cfg(test)]
mod tests {
    #[test]
    fn description_chapters() {
        let c = super::chapters_from_description("Hello\n00:00 Intro\n00:05 The cool thing\n1:00:17 End");
        assert_eq!(c.len(), 3);
        assert_eq!(c[2].start_ms, 3617_000);
        assert_eq!(c[1].title, "The cool thing");
    }
}
