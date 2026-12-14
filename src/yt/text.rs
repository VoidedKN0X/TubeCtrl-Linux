// SPDX-License-Identifier: GPL-3.0-only
//! Reading InnerTube's text shapes ({simpleText}, {runs}, {content}) and the English numbers and
//! times in them (TubeCtrl always asks YouTube in English and formats them in your language).

use serde_json::Value;

/// The text of any of InnerTube's text shapes, or a plain string.
pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Object(o) => {
            if let Some(s) = o.get("simpleText").and_then(Value::as_str) {
                return s.to_string();
            }
            if let Some(s) = o.get("content").and_then(Value::as_str) {
                return s.to_string();
            }
            if let Some(runs) = o.get("runs").and_then(Value::as_array) {
                return runs.iter().filter_map(|r| r.get("text").and_then(Value::as_str)).collect();
            }
            String::new()
        }
        _ => String::new(),
    }
}

/// `text` of `v[key]` ("" when missing).
pub fn field(v: &Value, key: &str) -> String {
    v.get(key).map(text).unwrap_or_default()
}

pub fn str_at<'a>(v: &'a Value, ptr: &str) -> Option<&'a str> {
    v.pointer(ptr).and_then(Value::as_str)
}

/// "17:00", "1:02:03" → seconds.
pub fn parse_clock(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit() || c == ':') {
        return None;
    }
    let mut total = 0u32;
    for part in s.split(':') {
        total = total.checked_mul(60)?.checked_add(part.parse::<u32>().ok()?)?;
    }
    Some(total)
}

/// "1,788,590 views", "1.7M views", "68K", "12 watching", "No views" → the number.
pub fn parse_count(s: &str) -> Option<u64> {
    let s = s.trim();
    let lower = s.to_lowercase();
    if lower.starts_with("no ") {
        return Some(0);
    }
    let num: String = s.chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == ',').collect();
    if num.is_empty() {
        return None;
    }
    let rest = s[num.len()..].trim_start();
    let mult = match rest.chars().next() {
        Some('K') | Some('k') => 1_000.0,
        Some('M') => 1_000_000.0,
        Some('B') => 1_000_000_000.0,
        _ => 1.0,
    };
    let clean = num.replace(',', "");
    let v: f64 = clean.parse().ok()?;
    Some((v * mult).round() as u64)
}

/// A relative time ("3 days ago", "Streamed 2 weeks ago", "1 year ago") as (amount, unit) with
/// unit one of s, min, h, d, w, mo, y.
pub fn parse_relative(s: &str) -> Option<(u32, &'static str)> {
    let lower = s.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    for (i, w) in words.iter().enumerate() {
        if let Ok(n) = w.parse::<u32>() {
            let unit = words.get(i + 1).copied().unwrap_or("");
            let u = if unit.starts_with("sec") {
                "s"
            } else if unit.starts_with("min") {
                "min"
            } else if unit.starts_with("hour") {
                "h"
            } else if unit.starts_with("day") {
                "d"
            } else if unit.starts_with("week") {
                "w"
            } else if unit.starts_with("month") {
                "mo"
            } else if unit.starts_with("year") {
                "y"
            } else {
                continue;
            };
            return Some((n, u));
        }
    }
    None
}

/// Seconds a relative unit stands for (to sort feeds).
pub fn unit_seconds(unit: &str) -> i64 {
    match unit {
        "s" => 1,
        "min" => 60,
        "h" => 3600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        "mo" => 30 * 86_400,
        "y" => 365 * 86_400,
        _ => 0,
    }
}

/// The best (widest) picture in a {thumbnails:[…]} or {sources:[…]} list.
pub fn best_thumb(v: &Value) -> Option<String> {
    let list = v.get("thumbnails").or_else(|| v.get("sources")).and_then(Value::as_array)?;
    let best = list.iter().max_by_key(|t| t.get("width").and_then(Value::as_u64).unwrap_or(0))?;
    let url = best.get("url").and_then(Value::as_str)?;
    Some(if url.starts_with("//") { format!("https:{url}") } else { url.to_string() })
}

/// A small picture (avatars: the one closest to 88 px).
pub fn small_thumb(v: &Value) -> Option<String> {
    let list = v.get("thumbnails").or_else(|| v.get("sources")).and_then(Value::as_array)?;
    let best = list.iter().min_by_key(|t| (t.get("width").and_then(Value::as_i64).unwrap_or(88) - 88).abs())?;
    let url = best.get("url").and_then(Value::as_str)?;
    Some(if url.starts_with("//") { format!("https:{url}") } else { url.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers() {
        assert_eq!(parse_clock("17:00"), Some(1020));
        assert_eq!(parse_clock("1:02:03"), Some(3723));
        assert_eq!(parse_clock("LIVE"), None);
        assert_eq!(parse_count("1,788,590 views"), Some(1_788_590));
        assert_eq!(parse_count("1.7M views"), Some(1_700_000));
        assert_eq!(parse_count("68K"), Some(68_000));
        assert_eq!(parse_count("No views"), Some(0));
        assert_eq!(parse_relative("Streamed 2 weeks ago"), Some((2, "w")));
        assert_eq!(parse_relative("1 day ago"), Some((1, "d")));
    }
}
