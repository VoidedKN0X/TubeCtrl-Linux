// SPDX-License-Identifier: GPL-3.0-only
//! Turning InnerTube answers into items. Instead of following fixed paths (which YouTube moves
//! around every few weeks), the whole answer is walked and every shape we know is picked up
//! wherever it sits: the old renderers (videoRenderer, gridVideoRenderer, playlistVideoRenderer,
//! reelItemRenderer, channelRenderer, playlistRenderer) and the new view models (lockupViewModel,
//! shortsLockupViewModel). Ads (adSlotRenderer, promotedVideoRenderer, …) are never picked up.

use serde_json::Value;

use super::models::{Channel, Item, Page, Playlist, Shelf, Video};
use super::text::{best_thumb, field, parse_clock, parse_count, small_thumb, str_at, text};

/// Keys that are never walked into: ads, page furniture, the player's own overlays.
const SKIP: &[&str] = &[
    "adSlotRenderer",
    "promotedSparklesWebRenderer",
    "promotedVideoRenderer",
    "displayAdRenderer",
    "searchPyvRenderer",
    "adSlotAndLayoutMetadata",
    "playerAds",
    "adPlacements",
    "topbar",
    "frameworkUpdates",
    "playerOverlays",
    "menu",
    "menuButton",
    "header",
    "engagementPanels",
    "responseContext",
    "microformat",
    "overlay",
    "thumbnailOverlays",
    "sheetViewModel",
];

/// Every item in `v`, in order, each once.
pub fn items(v: &Value) -> Vec<Item> {
    let mut out = vec![];
    walk(v, &mut out);
    let mut seen = std::collections::HashSet::new();
    out.retain(|i| !i.id().is_empty() && seen.insert(i.id().to_string()));
    out
}

pub fn videos(v: &Value) -> Vec<Video> {
    items(v).into_iter().filter_map(|i| if let Item::Video(v) = i { Some(v) } else { None }).collect()
}

/// The items and the token for more.
pub fn page(v: &Value) -> Page {
    Page { items: items(v), continuation: continuation(v) }
}

fn walk(v: &Value, out: &mut Vec<Item>) {
    match v {
        Value::Object(o) => {
            for (k, val) in o {
                if SKIP.contains(&k.as_str()) {
                    continue;
                }
                if let Some(item) = parse_one(k, val) {
                    out.push(item);
                    continue;
                }
                walk(val, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
        _ => {}
    }
}

/// The renderer `key` with body `v` as an item (None for other keys, or one that isn't usable).
fn parse_one(key: &str, v: &Value) -> Option<Item> {
    match key {
        "videoRenderer" | "compactVideoRenderer" | "gridVideoRenderer" | "videoCardRenderer" => video_renderer(v).map(Item::Video),
        "playlistVideoRenderer" | "playlistPanelVideoRenderer" => playlist_video(v).map(Item::Video),
        "reelItemRenderer" => reel_item(v).map(Item::Video),
        "shortsLockupViewModel" => shorts_lockup(v).map(Item::Video),
        "lockupViewModel" => lockup(v),
        "channelRenderer" | "gridChannelRenderer" => channel_renderer(v).map(Item::Channel),
        // The TV client's (code sign-in) lists.
        "tileRenderer" => tile(v),
        "playlistRenderer" | "gridPlaylistRenderer" | "compactPlaylistRenderer" => playlist_renderer(v).map(Item::Playlist),
        _ => None,
    }
}

fn browse_id(v: &Value) -> Option<String> {
    // A browseEndpoint anywhere under `v` that leads to a channel.
    match v {
        Value::Object(o) => {
            if let Some(id) = o.get("browseEndpoint").and_then(|b| b.get("browseId")).and_then(Value::as_str) {
                if id.starts_with("UC") {
                    return Some(id.to_string());
                }
            }
            o.values().find_map(browse_id)
        }
        Value::Array(a) => a.iter().find_map(browse_id),
        _ => None,
    }
}

fn badge_texts(v: &Value) -> Vec<String> {
    let mut out = vec![];
    if let Some(list) = v.get("badges").and_then(Value::as_array) {
        for b in list {
            if let Some(m) = b.get("metadataBadgeRenderer") {
                out.push(m.get("label").and_then(Value::as_str).unwrap_or(m.get("style").and_then(Value::as_str).unwrap_or("")).to_string());
            }
        }
    }
    out
}

fn video_renderer(v: &Value) -> Option<Video> {
    let id = v.get("videoId")?.as_str()?.to_string();
    let owner = v.get("ownerText").or_else(|| v.get("longBylineText")).or_else(|| v.get("shortBylineText"));
    let length = field(v, "lengthText");
    let views_text = field(v, "viewCountText");
    let badges = badge_texts(v);
    let live = badges.iter().any(|b| b.contains("LIVE")) || views_text.contains("watching");
    let upcoming = v.get("upcomingEventData").is_some();
    let length = if length.is_empty() {
        // The time sits in an overlay on newer answers.
        v.pointer("/thumbnailOverlays").and_then(Value::as_array).and_then(|a| a.iter().find_map(|o| o.get("thumbnailOverlayTimeStatusRenderer").map(|t| field(t, "text")))).unwrap_or_default()
    } else {
        length
    };
    Some(Video {
        id,
        title: field(v, "title"),
        channel: owner.map(text).unwrap_or_default(),
        channel_id: owner.and_then(browse_id).unwrap_or_default(),
        duration_s: parse_clock(&length),
        views: parse_count(&views_text),
        published: field(v, "publishedTimeText"),
        live,
        upcoming,
        short: v.pointer("/navigationEndpoint/reelWatchEndpoint").is_some(),
        channel_avatar: v.pointer("/channelThumbnailSupportedRenderers/channelThumbnailWithLinkRenderer/thumbnail").and_then(small_thumb).or_else(|| v.get("channelThumbnail").and_then(small_thumb)),
        thumbnail: if live { v.get("thumbnail").and_then(best_thumb) } else { None },
        // Lists fetched with your account say how far you got (the red line under a picture on youtube.com).
        watched_percent: v.get("thumbnailOverlays").and_then(Value::as_array).and_then(|a| a.iter().find_map(|o| o.pointer("/thumbnailOverlayResumePlaybackRenderer/percentDurationWatched").and_then(|p| p.as_u64().or_else(|| p.as_str().and_then(|s| s.parse().ok()))))).filter(|p| (1..=100).contains(p)).map(|p| p as u8),
        ..Default::default()
    })
}

fn playlist_video(v: &Value) -> Option<Video> {
    let id = v.get("videoId")?.as_str()?.to_string();
    let byline = v.get("shortBylineText").or_else(|| v.get("longBylineText"));
    // "1.2M views • 3 years ago"
    let info = field(v, "videoInfo");
    let mut parts = info.split(['•', '·']).map(str::trim);
    let views = parts.next().and_then(parse_count);
    let published = parts.next().unwrap_or("").to_string();
    let length = field(v, "lengthText");
    Some(Video {
        id,
        title: field(v, "title"),
        channel: byline.map(text).unwrap_or_default(),
        channel_id: byline.and_then(browse_id).unwrap_or_default(),
        duration_s: v.get("lengthSeconds").and_then(|l| l.as_str().and_then(|s| s.parse().ok()).or(l.as_u64().map(|n| n as u32))).or_else(|| parse_clock(&length)),
        views,
        published,
        ..Default::default()
    })
}

fn reel_item(v: &Value) -> Option<Video> {
    let id = v.get("videoId")?.as_str()?.to_string();
    Some(Video { id, title: field(v, "headline"), views: parse_count(&field(v, "viewCountText")), short: true, ..Default::default() })
}

fn shorts_lockup(v: &Value) -> Option<Video> {
    let id = str_at(v, "/onTap/innertubeCommand/reelWatchEndpoint/videoId").map(str::to_string).or_else(|| v.get("entityId").and_then(Value::as_str).and_then(|e| e.rsplit('-').next()).map(str::to_string))?;
    let title = v.pointer("/overlayMetadata/primaryText").map(text).filter(|s| !s.is_empty()).unwrap_or_else(|| v.get("accessibilityText").and_then(Value::as_str).unwrap_or("").split(',').next().unwrap_or("").to_string());
    Some(Video {
        id,
        title,
        views: v.pointer("/overlayMetadata/secondaryText").map(text).as_deref().and_then(parse_count),
        short: true,
        thumbnail: v.pointer("/thumbnail").and_then(best_thumb),
        ..Default::default()
    })
}

fn lockup(v: &Value) -> Option<Item> {
    let id = v.get("contentId")?.as_str()?.to_string();
    let kind = v.get("contentType").and_then(Value::as_str).unwrap_or("");
    let md = v.pointer("/metadata/lockupMetadataViewModel")?;
    let title = md.get("title").map(text).unwrap_or_default();
    // The rows of metadata: each a list of parts ("Linus Tech Tips" | "1.7M views", "1 day ago").
    // The watch page's related videos say just "219K" with a play icon (the accessibility label has
    // "219 thousand views") and give the channel without a link: read those too.
    let mut parts: Vec<(String, Option<String>)> = vec![];
    let mut first_row_first: Option<String> = None;
    if let Some(rows) = md.pointer("/metadata/contentMetadataViewModel/metadataRows").and_then(Value::as_array) {
        for (ri, r) in rows.iter().enumerate() {
            for (pi, p) in r.get("metadataParts").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let mut t = p.get("text").map(text).unwrap_or_default();
                let ch = p.get("text").and_then(browse_id);
                let a11y = p.get("accessibilityLabel").and_then(Value::as_str).unwrap_or("");
                if (a11y.contains(" view") || a11y.contains(" watching")) && !t.contains("view") && !t.contains("watching") {
                    t = format!("{t} {}", if a11y.contains(" watching") { "watching" } else { "views" });
                }
                // "17y ago" → "17 years ago" (what the rest of the app reads and translates).
                if a11y.ends_with(" ago") && t.ends_with(" ago") {
                    t = a11y.to_string();
                }
                if ri == 0 && pi == 0 && ch.is_none() {
                    first_row_first = Some(t.clone());
                }
                if !t.is_empty() {
                    parts.push((t, ch));
                }
            }
        }
    }
    let is_stat = |t: &str| t.contains("view") || t.contains("watching") || t.contains("ago") || t.starts_with("Streamed") || t.starts_with("Premier") || t.starts_with("Scheduled");
    let channel_part = parts.iter().find(|(_, c)| c.is_some()).cloned().or_else(|| first_row_first.filter(|t| !t.is_empty() && !is_stat(t) && parts.len() > 1).map(|t| (t, None)));
    let avatar_cid = md.pointer("/image/decoratedAvatarViewModel").and_then(browse_id);
    let channel_id = channel_part.as_ref().and_then(|(_, c)| c.clone()).or(avatar_cid).unwrap_or_default();
    let channel = channel_part.map(|(t, _)| t).unwrap_or_default();
    let badges: Vec<String> = collect_badges(v.get("contentImage").unwrap_or(&Value::Null));
    match kind {
        "LOCKUP_CONTENT_TYPE_VIDEO" | "LOCKUP_CONTENT_TYPE_SHORT" | "" => {
            let views = parts.iter().find(|(t, _)| t.contains("view") || t.contains("watching")).and_then(|(t, _)| parse_count(t));
            let published = parts.iter().find(|(t, _)| t.contains("ago") || t.starts_with("Streamed") || t.starts_with("Premier") || t.starts_with("Scheduled")).map(|(t, _)| t.clone()).unwrap_or_default();
            let live = badges.iter().any(|b| b == "LIVE") || parts.iter().any(|(t, _)| t.contains("watching"));
            let upcoming = badges.iter().any(|b| b.eq_ignore_ascii_case("upcoming")) || published.starts_with("Scheduled") || published.starts_with("Premieres");
            let duration = badges.iter().find_map(|b| parse_clock(b));
            Some(Item::Video(Video {
                id,
                title,
                channel,
                channel_id,
                duration_s: duration,
                views,
                published,
                live,
                upcoming,
                short: kind == "LOCKUP_CONTENT_TYPE_SHORT" || badges.iter().any(|b| b == "SHORTS"),
                channel_avatar: md.pointer("/image/decoratedAvatarViewModel/avatar/avatarViewModel/image").and_then(small_thumb),
                thumbnail: if live { v.pointer("/contentImage/thumbnailViewModel/image").and_then(best_thumb) } else { None },
                ..Default::default()
            }))
        }
        "LOCKUP_CONTENT_TYPE_PLAYLIST" | "LOCKUP_CONTENT_TYPE_PODCAST" | "LOCKUP_CONTENT_TYPE_ALBUM" => {
            // Mixes (RD…) only play as a watch queue; they aren't real playlists.
            if id.starts_with("RD") {
                return None;
            }
            let count = badges.iter().find_map(|b| b.split_whitespace().next().and_then(|n| n.replace(',', "").parse::<u32>().ok()));
            let thumb = v.pointer("/contentImage/collectionThumbnailViewModel/primaryThumbnail/thumbnailViewModel/image").and_then(best_thumb);
            Some(Item::Playlist(Playlist { id, title, channel, channel_id, count, thumbnail: thumb }))
        }
        "LOCKUP_CONTENT_TYPE_CHANNEL" => Some(Item::Channel(Channel { id, name: title, ..Default::default() })),
        _ => None,
    }
}

/// Every badge text on a picture (duration, LIVE, SHORTS, "12 videos").
fn collect_badges(v: &Value) -> Vec<String> {
    let mut out = vec![];
    fn go(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(o) => {
                if let Some(b) = o.get("thumbnailBadgeViewModel") {
                    if let Some(t) = b.get("text").and_then(Value::as_str) {
                        out.push(t.to_string());
                    }
                    if b.get("badgeStyle").and_then(Value::as_str) == Some("THUMBNAIL_OVERLAY_BADGE_STYLE_LIVE") {
                        out.push("LIVE".into());
                    }
                }
                for (k, x) in o {
                    if k != "thumbnailBadgeViewModel" {
                        go(x, out);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| go(x, out)),
            _ => {}
        }
    }
    go(v, &mut out);
    out
}

fn tile(v: &Value) -> Option<Item> {
    let kind = v.get("contentType").and_then(Value::as_str).unwrap_or("");
    let title = v.pointer("/metadata/tileMetadataRenderer/title").map(text).unwrap_or_default();
    let mut lines: Vec<String> = vec![];
    for l in v.pointer("/metadata/tileMetadataRenderer/lines").and_then(Value::as_array).into_iter().flatten() {
        for it in l.pointer("/lineRenderer/items").and_then(Value::as_array).into_iter().flatten() {
            let t = it.pointer("/lineItemRenderer/text").map(text).unwrap_or_default();
            if !t.trim().is_empty() && t.trim() != "•" {
                lines.push(t);
            }
        }
    }
    let thumb = v.pointer("/header/tileHeaderRenderer/thumbnail").and_then(best_thumb);
    match kind {
        "TILE_CONTENT_TYPE_VIDEO" | "TILE_CONTENT_TYPE_SHORT" => {
            let id = str_at(v, "/onSelectCommand/watchEndpoint/videoId").or_else(|| str_at(v, "/onSelectCommand/reelWatchEndpoint/videoId")).or_else(|| v.get("contentId").and_then(Value::as_str))?.to_string();
            let mut duration = None;
            let mut live = false;
            let mut ov = vec![];
            find_all(v.pointer("/header").unwrap_or(&Value::Null), "thumbnailOverlayTimeStatusRenderer", &mut ov);
            for o in ov {
                let t = field(o, "text");
                live |= t == "LIVE" || o.get("style").and_then(Value::as_str) == Some("LIVE");
                duration = duration.or_else(|| parse_clock(&t));
            }
            let channel = lines.first().filter(|l| !l.contains("view") && !l.contains("ago")).cloned().unwrap_or_default();
            Some(Item::Video(Video {
                id,
                title,
                channel,
                channel_id: v.get("menu").and_then(browse_id).unwrap_or_default(),
                duration_s: duration,
                views: lines.iter().find(|l| l.contains("view") || l.contains("watching")).and_then(|l| parse_count(l)),
                published: lines.iter().find(|l| l.contains("ago")).cloned().unwrap_or_default(),
                live,
                short: kind == "TILE_CONTENT_TYPE_SHORT",
                ..Default::default()
            }))
        }
        "TILE_CONTENT_TYPE_CHANNEL" => {
            let id = str_at(v, "/onSelectCommand/browseEndpoint/browseId")?.to_string();
            Some(Item::Channel(Channel { id, name: title, avatar: thumb, subscribers: lines.into_iter().find(|l| l.contains("subscriber")).unwrap_or_default(), ..Default::default() }))
        }
        "TILE_CONTENT_TYPE_PLAYLIST" => {
            let id = str_at(v, "/onSelectCommand/watchEndpoint/playlistId").or_else(|| str_at(v, "/onSelectCommand/browseEndpoint/browseId").map(|b| b.trim_start_matches("VL")))?.to_string();
            Some(Item::Playlist(Playlist { id, title, thumbnail: thumb, ..Default::default() }))
        }
        _ => None,
    }
}

fn channel_renderer(v: &Value) -> Option<Channel> {
    let id = v.get("channelId")?.as_str()?.to_string();
    // Since 2024 the "subscribers" field holds the handle and the "videos" one the subscribers.
    let a = field(v, "subscriberCountText");
    let b = field(v, "videoCountText");
    let (handle, subs) = if a.starts_with('@') { (a, b) } else { (String::new(), a) };
    Some(Channel { id, name: field(v, "title"), handle, avatar: v.get("thumbnail").and_then(small_thumb), subscribers: subs, video_count: String::new() })
}

fn playlist_renderer(v: &Value) -> Option<Playlist> {
    let id = v.get("playlistId")?.as_str()?.to_string();
    let byline = v.get("shortBylineText").or_else(|| v.get("longBylineText"));
    let count = v.get("videoCount").and_then(|c| c.as_str()).and_then(|s| s.replace(',', "").parse().ok()).or_else(|| parse_count(&field(v, "videoCountText")).map(|n| n as u32));
    let thumb = v.pointer("/thumbnails/0").and_then(best_thumb).or_else(|| v.get("thumbnail").and_then(best_thumb));
    Some(Playlist { id, title: field(v, "title"), channel: byline.map(text).unwrap_or_default(), channel_id: byline.and_then(browse_id).unwrap_or_default(), count, thumbnail: thumb })
}

/// The token for the next page: the last continuationItemRenderer (or nextContinuationData).
pub fn continuation(v: &Value) -> Option<String> {
    let mut found = None;
    fn go(v: &Value, found: &mut Option<String>) {
        match v {
            Value::Object(o) => {
                if let Some(c) = o.get("continuationItemRenderer") {
                    let t = str_at(c, "/continuationEndpoint/continuationCommand/token").or_else(|| str_at(c, "/button/buttonRenderer/command/continuationCommand/token"));
                    if let Some(t) = t {
                        *found = Some(t.to_string());
                    }
                }
                if let Some(t) = o.get("nextContinuationData").and_then(|n| n.get("continuation")).and_then(Value::as_str) {
                    *found = Some(t.to_string());
                }
                for (k, x) in o {
                    if k != "continuationItemRenderer" && !SKIP.contains(&k.as_str()) {
                        go(x, found);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| go(x, found)),
            _ => {}
        }
    }
    go(v, &mut found);
    found
}

/// Shelves with a title (richShelfRenderer, shelfRenderer, reelShelfRenderer, itemSectionRenderer
/// with a header): a topic channel's home.
pub fn shelves(v: &Value) -> Vec<Shelf> {
    let mut out = vec![];
    fn go(v: &Value, out: &mut Vec<Shelf>) {
        match v {
            Value::Object(o) => {
                for key in ["richShelfRenderer", "shelfRenderer", "reelShelfRenderer"] {
                    if let Some(s) = o.get(key) {
                        let title = field(s, "title");
                        let it = items(s.get("contents").or_else(|| s.get("content")).or_else(|| s.get("items")).unwrap_or(s));
                        if !it.is_empty() {
                            out.push(Shelf { title, items: it });
                        }
                        return;
                    }
                }
                for (k, x) in o {
                    if !SKIP.contains(&k.as_str()) {
                        go(x, out);
                    }
                }
            }
            Value::Array(a) => a.iter().for_each(|x| go(x, out)),
            _ => {}
        }
    }
    go(v, &mut out);
    out
}

/// The first value of `key` anywhere in `v`.
pub fn find<'a>(v: &'a Value, key: &str) -> Option<&'a Value> {
    match v {
        Value::Object(o) => o.get(key).or_else(|| o.values().find_map(|x| find(x, key))),
        Value::Array(a) => a.iter().find_map(|x| find(x, key)),
        _ => None,
    }
}

/// Every value of `key` anywhere in `v`.
pub fn find_all<'a>(v: &'a Value, key: &str, out: &mut Vec<&'a Value>) {
    match v {
        Value::Object(o) => {
            for (k, x) in o {
                if k == key {
                    out.push(x);
                } else {
                    find_all(x, key, out);
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| find_all(x, key, out)),
        _ => {}
    }
}
