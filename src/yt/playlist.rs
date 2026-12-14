// SPDX-License-Identifier: GPL-3.0-only
//! Public playlists: title, owner, count and the videos, page by page.

use serde_json::{Value, json};

use super::models::Page;
use super::parse::find;
use super::text::{field, text};

#[derive(Clone, Debug, Default)]
pub struct PlaylistPage {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub description: String,
    pub count_text: String,
    pub first: Page,
}

pub async fn open(id: &str) -> anyhow::Result<PlaylistPage> {
    let v = super::web("browse", json!({ "browseId": format!("VL{id}") })).await?;
    if let Some(a) = find(&v, "alertRenderer").or_else(|| find(&v, "alertWithButtonRenderer")) {
        if find(&v, "playlistVideoRenderer").is_none() && find(&v, "lockupViewModel").is_none() {
            return super::fail(a.get("text").map(text).unwrap_or_default());
        }
    }
    let mut p = PlaylistPage { id: id.to_string(), ..Default::default() };
    if let Some(m) = find(&v, "playlistMetadataRenderer") {
        p.title = m.get("title").and_then(Value::as_str).unwrap_or("").into();
        p.description = m.get("description").and_then(Value::as_str).unwrap_or("").into();
    }
    if let Some(h) = find(&v, "pageHeaderViewModel") {
        if p.title.is_empty() {
            p.title = h.pointer("/title/dynamicTextViewModel/text").map(text).unwrap_or_default();
        }
        for r in h.pointer("/metadata/contentMetadataViewModel/metadataRows").and_then(Value::as_array).into_iter().flatten() {
            for part in r.get("metadataParts").and_then(Value::as_array).into_iter().flatten() {
                // The owner sits next to their picture ("by Music").
                let t = part.get("text").or_else(|| part.pointer("/avatarStack/avatarStackViewModel/text")).map(text).unwrap_or_default();
                if t.contains("video") {
                    p.count_text = t;
                } else if p.channel.is_empty() && !t.is_empty() && t != "Playlist" {
                    if let Some(id) = find(part, "browseEndpoint").and_then(|b| b.get("browseId")).and_then(Value::as_str) {
                        p.channel = t.trim_start_matches("by ").to_string();
                        p.channel_id = id.to_string();
                    }
                }
            }
        }
    } else if let Some(h) = find(&v, "playlistHeaderRenderer") {
        p.channel = field(h, "ownerText");
        p.count_text = field(h, "numVideosText");
    }
    p.first = super::parse::page(v.get("contents").unwrap_or(&v));
    Ok(p)
}
