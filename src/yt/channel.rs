// SPDX-License-Identifier: GPL-3.0-only
//! Channels: the header (name, handle, picture, banner, subscribers, about) and the Videos,
//! Shorts, Live and Playlists tabs, page by page. @handles and custom addresses are resolved.

use serde_json::{Value, json};

use super::models::{Channel, Item, Page};
use super::parse::{find, find_all};
use super::text::{best_thumb, small_thumb, str_at, text};

pub const TABS: [(&str, &str); 4] = [("videos", "EgZ2aWRlb3PyBgQKAjoA"), ("shorts", "EgZzaG9ydHPyBgUKA5oBAA%3D%3D"), ("streams", "EgdzdHJlYW1z8gYECgJ6AA%3D%3D"), ("playlists", "EglwbGF5bGlzdHPyBgQKAkIA")];

#[derive(Clone, Debug, Default)]
pub struct ChannelPage {
    pub channel: Channel,
    pub banner: Option<String>,
    pub description: String,
    /// The tabs the channel has (of videos, shorts, streams, playlists) and their params.
    pub tabs: Vec<(String, String)>,
    /// The first tab's (Videos') first page.
    pub first: Page,
}

/// "UC…" as is; "@handle", "c/name", "user/name" or a whole address through resolve_url.
pub async fn resolve(id_or_url: &str) -> anyhow::Result<String> {
    let s = id_or_url.trim();
    if s.starts_with("UC") && s.len() == 24 {
        return Ok(s.to_string());
    }
    let url = if s.starts_with("http") { s.to_string() } else { format!("https://www.youtube.com/{}", s.trim_start_matches('/')) };
    let v = super::web("navigation/resolve_url", json!({ "url": url })).await?;
    match str_at(&v, "/endpoint/browseEndpoint/browseId") {
        Some(id) => Ok(id.to_string()),
        None => super::fail(crate::i18n::t("This channel doesn't exist")),
    }
}

fn header(v: &Value, id: &str) -> (Channel, Option<String>, String) {
    let mut c = Channel { id: id.to_string(), ..Default::default() };
    let mut description = String::new();
    if let Some(m) = find(v, "channelMetadataRenderer") {
        c.name = m.get("title").and_then(Value::as_str).unwrap_or("").into();
        description = m.get("description").and_then(Value::as_str).unwrap_or("").into();
        c.avatar = m.get("avatar").and_then(small_thumb);
        if let Some(u) = m.get("vanityChannelUrl").and_then(Value::as_str) {
            if let Some(h) = u.rsplit('/').next().filter(|h| h.starts_with('@')) {
                c.handle = h.to_string();
            }
        }
    }
    let mut banner = None;
    if let Some(h) = find(v, "pageHeaderViewModel") {
        if c.name.is_empty() {
            c.name = h.pointer("/title/dynamicTextViewModel/text").map(text).unwrap_or_default();
        }
        if let Some(img) = h.pointer("/image/decoratedAvatarViewModel/avatar/avatarViewModel/image") {
            c.avatar = c.avatar.clone().or_else(|| small_thumb(img));
        }
        banner = h.pointer("/banner/imageBannerViewModel/image").and_then(best_thumb);
        let mut parts = vec![];
        for r in h.pointer("/metadata/contentMetadataViewModel/metadataRows").and_then(Value::as_array).into_iter().flatten() {
            for p in r.get("metadataParts").and_then(Value::as_array).into_iter().flatten() {
                parts.push(p.get("text").map(text).unwrap_or_default());
            }
        }
        for p in parts {
            if p.starts_with('@') && c.handle.is_empty() {
                c.handle = p;
            } else if p.contains("subscriber") {
                c.subscribers = p;
            } else if p.contains("video") {
                c.video_count = p;
            }
        }
    } else if let Some(h) = find(v, "c4TabbedHeaderRenderer") {
        c.subscribers = h.get("subscriberCountText").map(text).unwrap_or_default();
        banner = h.get("banner").and_then(best_thumb);
    }
    (c, banner, description)
}

fn tabs(v: &Value) -> Vec<(String, String)> {
    let mut out = vec![];
    let mut found = vec![];
    find_all(v, "tabRenderer", &mut found);
    for t in found {
        let url = str_at(t, "/endpoint/commandMetadata/webCommandMetadata/url").unwrap_or("");
        let params = str_at(t, "/endpoint/browseEndpoint/params").unwrap_or("");
        for (name, default) in TABS {
            if url.ends_with(&format!("/{name}")) {
                out.push((name.to_string(), if params.is_empty() { default.to_string() } else { params.to_string() }));
            }
        }
    }
    if out.is_empty() {
        out = TABS.iter().map(|(n, p)| (n.to_string(), p.to_string())).collect();
    }
    out
}

/// Fills in the channel's name on its own videos (its tabs leave it out).
fn own(mut p: Page, c: &Channel) -> Page {
    for i in p.items.iter_mut() {
        if let Item::Video(v) = i {
            if v.channel.is_empty() {
                v.channel = c.name.clone();
            }
            if v.channel_id.is_empty() {
                v.channel_id = c.id.clone();
            }
        }
    }
    p
}

/// The channel's header and first page of videos.
pub async fn open(id_or_handle: &str) -> anyhow::Result<ChannelPage> {
    let id = resolve(id_or_handle).await?;
    let v = super::web("browse", json!({ "browseId": id, "params": TABS[0].1 })).await?;
    if let Some(alert) = find(&v, "alertRenderer") {
        if find(&v, "channelMetadataRenderer").is_none() {
            return super::fail(alert.get("text").map(text).unwrap_or_default());
        }
    }
    let (c, banner, description) = header(&v, &id);
    let tabs = tabs(&v);
    let first = own(super::parse::page(v.get("contents").unwrap_or(&v)), &c);
    Ok(ChannelPage { channel: c, banner, description, tabs, first })
}

/// A tab's first page (`params` from [ChannelPage::tabs]).
pub async fn tab(id: &str, params: &str, channel: &Channel) -> anyhow::Result<Page> {
    let v = super::web("browse", json!({ "browseId": id, "params": params })).await?;
    Ok(own(super::parse::page(v.get("contents").unwrap_or(&v)), channel))
}

/// The next page of any browse list (channel tabs, playlists).
pub async fn more(token: &str, channel: Option<&Channel>) -> anyhow::Result<Page> {
    let v = super::web("browse", json!({ "continuation": token })).await?;
    let root = v.get("onResponseReceivedActions").unwrap_or(&v);
    let p = super::parse::page(root);
    Ok(match channel {
        Some(c) => own(p, c),
        None => p,
    })
}

/// Just the channel's name and picture (for subscriptions imported by ID only).
pub async fn about(id: &str) -> anyhow::Result<Channel> {
    let v = super::web("browse", json!({ "browseId": id })).await?;
    Ok(header(&v, id).0)
}
