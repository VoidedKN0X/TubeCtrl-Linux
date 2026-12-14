// SPDX-License-Identifier: GPL-3.0-only
//! Captions: YouTube's timed text (json3) for the chosen track, drawn by the player screen itself
//! (size from the settings). A track can also be machine-translated into your language by YouTube.

use serde_json::Value;

#[derive(Clone, Debug, Default)]
pub struct Cue {
    pub start_ms: i64,
    pub end_ms: i64,
    pub text: String,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub cues: Vec<Cue>,
}

impl Track {
    /// The text on screen at `ms` (several cues at once are joined).
    pub fn at(&self, ms: i64) -> String {
        // Cues are sorted by start: only those starting before `ms` can be on.
        let end = self.cues.partition_point(|c| c.start_ms <= ms);
        let mut lines: Vec<&str> = vec![];
        for c in self.cues[..end].iter().rev().take(8) {
            if ms < c.end_ms && !c.text.trim().is_empty() {
                lines.insert(0, c.text.trim());
            }
        }
        lines.join("\n")
    }
}

pub fn parse(v: &Value) -> Track {
    let mut cues = vec![];
    for e in v.get("events").and_then(Value::as_array).into_iter().flatten() {
        let Some(segs) = e.get("segs").and_then(Value::as_array) else { continue };
        let text: String = segs.iter().filter_map(|s| s.get("utf8").and_then(Value::as_str)).collect();
        if text.trim().is_empty() {
            continue;
        }
        let start = e.get("tStartMs").and_then(Value::as_i64).unwrap_or(0);
        let dur = e.get("dDurationMs").and_then(Value::as_i64).unwrap_or(2000);
        cues.push(Cue { start_ms: start, end_ms: start + dur, text });
    }
    cues.sort_by_key(|c| c.start_ms);
    // Auto-generated captions overlap (each line stays until the next one ends): cut them off.
    for i in 0..cues.len().saturating_sub(1) {
        let next = cues[i + 1].start_ms;
        if cues[i].end_ms > next && cues[i].text.contains('\n') {
            cues[i].end_ms = next;
        }
    }
    Track { cues }
}

/// Fetches `url` (a caption track's address), translated into `translate` when given.
pub async fn fetch(url: &str, translate: Option<&str>) -> anyhow::Result<Track> {
    let mut u = format!("{url}&fmt=json3");
    if let Some(l) = translate {
        u.push_str(&format!("&tlang={l}"));
    }
    let text = crate::yt::get_text(&u).await?;
    if text.trim().is_empty() {
        anyhow::bail!("{}", crate::i18n::t("YouTube sent no captions"));
    }
    Ok(parse(&serde_json::from_str(&text)?))
}

#[cfg(test)]
mod tests {
    #[test]
    fn cues() {
        let v: serde_json::Value = serde_json::from_str(r#"{"events":[{"tStartMs":0,"dDurationMs":1000,"segs":[{"utf8":"Hello"}]},{"tStartMs":1500,"dDurationMs":1000,"segs":[{"utf8":"wor"},{"utf8":"ld"}]}]}"#).unwrap();
        let t = super::parse(&v);
        assert_eq!(t.at(500), "Hello");
        assert_eq!(t.at(1200), "");
        assert_eq!(t.at(2000), "world");
    }
}
