// SPDX-License-Identifier: GPL-3.0-only
//! The Shorts feed: YouTube's own endless sequence (reel_watch_sequence), started without a
//! seed (what anyone sees without an account).

use serde_json::{Value, json};

use super::text::str_at;

/// Short IDs and the token for more.
#[derive(Clone, Debug, Default)]
pub struct Sequence {
    pub ids: Vec<String>,
    pub next: Option<String>,
}

fn entries(v: &Value) -> Sequence {
    let ids = v
        .get("entries")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|e| str_at(e, "/command/reelWatchEndpoint/videoId").map(str::to_string)).collect())
        .unwrap_or_default();
    Sequence { ids, next: str_at(v, "/continuationEndpoint/continuationCommand/token").map(str::to_string) }
}

/// A feed of Shorts with no starting point.
pub async fn seedless() -> anyhow::Result<Sequence> {
    let v = super::web("reel/reel_item_watch", json!({ "params": "CA8%3D", "inputType": "REEL_WATCH_INPUT_TYPE_SEEDLESS", "disablePlayerResponse": true })).await?;
    let first = str_at(&v, "/replacementEndpoint/reelWatchEndpoint/videoId").map(str::to_string);
    let mut seq = match str_at(&v, "/sequenceContinuation") {
        Some(t) => entries(&super::web("reel/reel_watch_sequence", json!({ "sequenceParams": t })).await?),
        None => Sequence::default(),
    };
    if let Some(f) = first {
        if !seq.ids.contains(&f) {
            seq.ids.insert(0, f);
        }
    }
    if seq.ids.is_empty() {
        return super::fail(crate::i18n::t("YouTube didn't send any Shorts"));
    }
    Ok(seq)
}

pub async fn more(token: &str) -> anyhow::Result<Sequence> {
    Ok(entries(&super::web("reel/reel_watch_sequence", json!({ "continuation": token })).await?))
}
