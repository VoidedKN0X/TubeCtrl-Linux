// SPDX-License-Identifier: GPL-3.0-only
//! DeArrow (the SponsorBlock team's): titles and thumbnails people wrote and picked instead of
//! clickbait ones. Asked privately like SponsorBlock (a four-character hash prefix for many videos
//! at once), kept in memory for this session. Off unless switched on in Settings.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Branding {
    pub title: Option<String>,
    /// Seconds into the video for the thumbnail.
    pub thumb_time: Option<f64>,
}

static CACHE: Mutex<Option<HashMap<String, Branding>>> = Mutex::new(None);
static ASKED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

/// What DeArrow knows for `id`, if it was fetched already.
pub fn cached(id: &str) -> Option<Branding> {
    CACHE.lock().ok().and_then(|c| c.as_ref().and_then(|m| m.get(id).cloned()))
}

/// The DeArrow thumbnail address for `id` at `time`.
pub fn thumb_url(id: &str, time: f64) -> String {
    format!("https://dearrow-thumb.ajay.app/api/v1/getThumbnail?videoID={id}&time={time}")
}

/// Cleans DeArrow's title marks: a leading ">" means "leave the case as it is".
fn clean(t: &str) -> String {
    t.trim_start_matches('>').trim().to_string()
}

fn parse(v: &Value) -> Branding {
    let ok = |x: &Value| x.get("locked").and_then(Value::as_bool).unwrap_or(false) || x.get("votes").and_then(Value::as_i64).unwrap_or(0) >= 0;
    let title = v.get("titles").and_then(Value::as_array).and_then(|a| a.iter().find(|t| ok(t))).filter(|t| !t.get("original").and_then(Value::as_bool).unwrap_or(false)).and_then(|t| t.get("title").and_then(Value::as_str)).map(clean);
    let thumb_time = v.get("thumbnails").and_then(Value::as_array).and_then(|a| a.iter().find(|t| ok(t))).filter(|t| !t.get("original").and_then(Value::as_bool).unwrap_or(false)).and_then(|t| t.get("timestamp").and_then(Value::as_f64));
    Branding { title, thumb_time }
}

/// Fetches the branding for these videos (one request per hash prefix not asked before).
pub async fn fetch(ids: Vec<String>) {
    let mut prefixes: Vec<String> = vec![];
    {
        let Ok(mut asked) = ASKED.lock() else { return };
        let asked = asked.get_or_insert_with(Default::default);
        for id in &ids {
            let p = super::sponsorblock::prefix(id);
            if asked.insert(p.clone()) {
                prefixes.push(p);
            }
        }
    }
    let server = super::sponsorblock::server();
    for p in prefixes {
        let Ok(Some(v)) = crate::yt::get_json(&format!("{server}/api/branding/{p}")).await else { continue };
        if let (Some(obj), Ok(mut c)) = (v.as_object(), CACHE.lock()) {
            let m = c.get_or_insert_with(HashMap::new);
            for (id, b) in obj {
                m.insert(id.clone(), parse(b));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn picks_voted_title() {
        let v: serde_json::Value = serde_json::from_str(r#"{"titles":[{"title":">Real title","original":false,"votes":2,"locked":false}],"thumbnails":[{"timestamp":12.5,"original":false,"votes":0,"locked":false}]}"#).unwrap();
        let b = super::parse(&v);
        assert_eq!(b.title.as_deref(), Some("Real title"));
        assert_eq!(b.thumb_time, Some(12.5));
        let v: serde_json::Value = serde_json::from_str(r#"{"titles":[{"title":"x","original":true,"votes":5}],"thumbnails":[{"timestamp":1,"original":false,"votes":-2}]}"#).unwrap();
        let b = super::parse(&v);
        assert!(b.title.is_none() && b.thumb_time.is_none());
    }
}
