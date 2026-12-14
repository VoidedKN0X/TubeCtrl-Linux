// SPDX-License-Identifier: GPL-3.0-only
//! Search with YouTube's filters (type, upload date, length, features, sort order) and the
//! suggestions as you type.

use base64::Engine;
use serde_json::{Value, json};

use super::models::Page;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Filters {
    /// 0 relevance, 1 rating, 2 upload date, 3 view count.
    pub sort: u8,
    /// 0 any, 1 last hour, 2 today, 3 this week, 4 this month, 5 this year.
    pub date: u8,
    /// 0 all, 1 videos, 2 channels, 3 playlists, 4 films.
    pub kind: u8,
    /// 0 any, 1 under 4 minutes, 3 4–20 minutes, 2 over 20 minutes.
    pub length: u8,
    pub live: bool,
    pub hd: bool,
    pub subtitles: bool,
    pub uhd: bool,
    pub creative_commons: bool,
}

fn varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        let b = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(b);
            break;
        }
        out.push(b | 0x80);
    }
}

impl Filters {
    pub fn is_default(&self) -> bool {
        *self == Filters::default()
    }

    /// YouTube's `params` for these filters (a small protobuf, base64).
    pub fn params(&self) -> Option<String> {
        if self.is_default() {
            return None;
        }
        let mut f = vec![];
        let mut field = |n: u64, v: u64| {
            if v > 0 {
                varint(&mut f, n << 3);
                varint(&mut f, v);
            }
        };
        field(1, self.date as u64);
        field(2, self.kind as u64);
        field(3, self.length as u64);
        field(4, self.hd as u64);
        field(5, self.subtitles as u64);
        field(6, self.creative_commons as u64);
        field(8, self.live as u64);
        field(14, self.uhd as u64);
        let mut out = vec![];
        if self.sort > 0 {
            out.push(0x08);
            varint(&mut out, self.sort as u64);
        }
        if !f.is_empty() {
            out.push(0x12);
            varint(&mut out, f.len() as u64);
            out.extend(f);
        }
        Some(base64::engine::general_purpose::STANDARD.encode(out))
    }
}

/// The first page of results for `query`.
pub async fn search(query: &str, filters: Filters) -> anyhow::Result<(Page, Option<String>)> {
    let mut body = json!({ "query": query });
    if let Some(p) = filters.params() {
        body["params"] = json!(p);
    }
    let v = super::web("search", body).await?;
    // "Showing results for …" when YouTube corrected the spelling.
    let corrected = super::parse::find(&v, "showingResultsForRenderer").and_then(|s| s.get("correctedQuery")).map(super::text::text).filter(|s| !s.is_empty());
    Ok((super::parse::page(v.get("contents").unwrap_or(&v)), corrected))
}

pub async fn more(token: &str) -> anyhow::Result<Page> {
    let v = super::web("search", json!({ "continuation": token })).await?;
    Ok(super::parse::page(v.get("onResponseReceivedCommands").unwrap_or(&v)))
}

/// Suggestions for what you've typed so far.
pub async fn suggestions(q: &str) -> anyhow::Result<Vec<String>> {
    let url = format!("https://suggestqueries.google.com/complete/search?client=firefox&ds=yt&hl=en&q={}", url::form_urlencoded::byte_serialize(q.as_bytes()).collect::<String>());
    let text = super::get_text(&url).await?;
    let v: Value = serde_json::from_str(&text)?;
    Ok(v.get(1).and_then(Value::as_array).map(|a| a.iter().filter_map(|s| s.as_str().map(str::to_string)).take(8).collect()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params() {
        assert_eq!(Filters { kind: 1, ..Default::default() }.params().as_deref(), Some("EgIQAQ=="));
        assert_eq!(Filters { kind: 2, ..Default::default() }.params().as_deref(), Some("EgIQAg=="));
        assert_eq!(Filters { sort: 2, ..Default::default() }.params().as_deref(), Some("CAI="));
        assert!(Filters::default().params().is_none());
    }
}
