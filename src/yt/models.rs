// SPDX-License-Identifier: GPL-3.0-only
//! What the screens show: videos, channels, playlists, pages of them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Video {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    /// Seconds; None for live streams and when YouTube didn't say.
    pub duration_s: Option<u32>,
    pub views: Option<u64>,
    /// "3 days ago" as YouTube said it (English), or "" when unknown.
    pub published: String,
    /// When it came out (Unix seconds), when known exactly (RSS feeds) or estimated.
    pub published_at: Option<i64>,
    pub live: bool,
    pub upcoming: bool,
    pub short: bool,
    pub channel_avatar: Option<String>,
    /// A picture other than the usual one at i.ytimg.com/vi/<id>/ (live thumbnails, shorts).
    pub thumbnail: Option<String>,
    /// How much of it your YouTube account has watched (1..=100), on lists fetched signed in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub watched_percent: Option<u8>,
}

impl Video {
    /// The picture: YouTube's own address for this video (medium size, 320×180; small places).
    pub fn thumb_url(&self) -> String {
        if let Some(t) = &self.thumbnail {
            return t.clone();
        }
        format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", self.id)
    }
    /// A bigger picture that every video has (480×360; the lock screen's media controls).
    pub fn thumb_large(&self) -> String {
        format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", self.id)
    }
    /// The pictures to try, best first, for a thumbnail `px` device pixels wide (logical width ×
    /// scale): never smaller than that when YouTube has one that big, so nothing is upscaled.
    /// i.ytimg.com: hq720 1280×720 (16:9; missing for some old or low-resolution videos),
    /// sddefault 640×480 and hqdefault 480×360 (4:3 with black bars above and below: cropping them
    /// to 16:9, as ContentFit::Cover in a 16:9 box does, leaves exactly the picture),
    /// mqdefault 320×180, and for Shorts oar2 (9:16).
    pub fn thumb_chain(&self, px: i32, vertical: bool) -> Vec<String> {
        let mut out = vec![];
        if let Some(t) = &self.thumbnail {
            out.push(t.clone());
        }
        let base = format!("https://i.ytimg.com/vi/{}/", self.id);
        if vertical {
            out.push(format!("{base}oar2.jpg"));
        }
        let sizes: &[&str] = if px > 480 { &["hq720", "sddefault", "hqdefault", "mqdefault"] } else if px > 320 { &["hqdefault", "hq720", "mqdefault"] } else { &["mqdefault", "hqdefault"] };
        for s in sizes {
            out.push(format!("{base}{s}.jpg"));
        }
        out
    }
    pub fn watch_url(&self) -> String {
        if self.short { format!("https://www.youtube.com/shorts/{}", self.id) } else { format!("https://www.youtube.com/watch?v={}", self.id) }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub handle: String,
    pub avatar: Option<String>,
    /// "17M subscribers" as YouTube said it.
    pub subscribers: String,
    pub video_count: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Playlist {
    pub id: String,
    pub title: String,
    pub channel: String,
    pub channel_id: String,
    pub count: Option<u32>,
    pub thumbnail: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Item {
    Video(Video),
    Channel(Channel),
    Playlist(Playlist),
}

impl Item {
    pub fn id(&self) -> &str {
        match self {
            Item::Video(v) => &v.id,
            Item::Channel(c) => &c.id,
            Item::Playlist(p) => &p.id,
        }
    }
}

/// One page of a list, and how to get the next one.
#[derive(Clone, Debug, Default)]
pub struct Page {
    pub items: Vec<Item>,
    pub continuation: Option<String>,
}

impl Page {
    pub fn videos(&self) -> Vec<Video> {
        self.items.iter().filter_map(|i| if let Item::Video(v) = i { Some(v.clone()) } else { None }).collect()
    }
}

/// A named row of items (a topic channel's shelves).
#[derive(Clone, Debug, Default)]
pub struct Shelf {
    pub title: String,
    pub items: Vec<Item>,
}

/// A chapter of a video.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Chapter {
    pub title: String,
    pub start_ms: i64,
    pub thumbnail: Option<String>,
}
