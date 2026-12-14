// SPDX-License-Identifier: GPL-3.0-only
//! Text for videos in your language: view counts, ages, run times, clocks, sizes, card lines.

use crate::i18n::{f, p, t};
use crate::yt::models::Video;
use crate::yt::text::{parse_relative, unit_seconds};

/// "1:02:03" or "2:03".
pub fn clock(ms: i64) -> String {
    let total = (ms / 1000).max(0);
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

/// "1.4 GB".
pub fn bytes(b: u64) -> String {
    if b < 1024 {
        return format!("{b} B");
    }
    let units = ["KB", "MB", "GB", "TB"];
    let mut v = b as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", units[i])
}

/// 1234 → "1.2K", 1700000 → "1.7M" (the decimal sign of your language).
pub fn compact(n: u64) -> String {
    let (v, unit) = match n {
        n if n >= 1_000_000_000 => (n as f64 / 1e9, t("B")),
        n if n >= 1_000_000 => (n as f64 / 1e6, t("M")),
        n if n >= 1_000 => (n as f64 / 1e3, t("K")),
        n => return n.to_string(),
    };
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    let s = s.trim_end_matches(".0").to_string();
    let s = if crate::i18n::language() == "en" { s } else { s.replace('.', ",") };
    format!("{s}{unit}")
}

pub fn views(n: u64) -> String {
    p("{n} view", "{n} views", n as i64, &[]).replace(&n.to_string(), &compact(n))
}

pub fn watching(n: u64) -> String {
    f("{a0} watching", &[("a0", &compact(n))])
}

/// "3 days ago" from an amount and unit.
fn ago(n: u32, unit: &str) -> String {
    let n64 = n as i64;
    match unit {
        "s" => p("{n} second ago", "{n} seconds ago", n64, &[]),
        "min" => p("{n} minute ago", "{n} minutes ago", n64, &[]),
        "h" => p("{n} hour ago", "{n} hours ago", n64, &[]),
        "d" => p("{n} day ago", "{n} days ago", n64, &[]),
        "w" => p("{n} week ago", "{n} weeks ago", n64, &[]),
        "mo" => p("{n} month ago", "{n} months ago", n64, &[]),
        _ => p("{n} year ago", "{n} years ago", n64, &[]),
    }
}

/// How long ago a Unix time was, in the biggest fitting unit.
pub fn ago_since(at: i64) -> String {
    let d = (crate::data::library::now() - at).max(0);
    for (unit, secs) in [("y", unit_seconds("y")), ("mo", unit_seconds("mo")), ("w", unit_seconds("w")), ("d", 86_400), ("h", 3600), ("min", 60)] {
        if d >= secs {
            return ago((d / secs) as u32, unit);
        }
    }
    t("just now").to_string()
}

/// When `v` came out, in your language ("3 days ago", "Streamed 2 weeks ago").
pub fn published(v: &Video) -> String {
    if let Some(at) = v.published_at {
        return ago_since(at);
    }
    if v.published.is_empty() {
        return String::new();
    }
    match parse_relative(&v.published) {
        Some((n, u)) if v.published.starts_with("Streamed") => f("Streamed {a0}", &[("a0", &ago(n, u))]),
        Some((n, u)) => ago(n, u),
        None => v.published.clone(),
    }
}

/// The line under a video's title: channel · views · age.
pub fn video_meta(v: &Video, with_channel: bool) -> String {
    let mut parts: Vec<String> = vec![];
    if with_channel && !v.channel.is_empty() {
        parts.push(v.channel.clone());
    }
    if v.live {
        parts.push(match v.views {
            Some(n) => watching(n),
            None => t("Live").into(),
        });
    } else {
        if let Some(n) = v.views {
            parts.push(views(n));
        }
        let age = published(v);
        if !age.is_empty() {
            parts.push(age);
        }
    }
    if v.upcoming {
        parts.push(t("Upcoming").into());
    }
    parts.join(" · ")
}

/// The badge on a picture: the run time, LIVE or SHORTS.
pub fn badge(v: &Video) -> Option<String> {
    if v.live {
        return Some(t("LIVE").into());
    }
    if v.upcoming {
        return Some(t("UPCOMING").into());
    }
    if v.short && v.duration_s.is_none() {
        return Some(t("SHORTS").into());
    }
    v.duration_s.filter(|d| *d > 0).map(|d| clock(d as i64 * 1000))
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact() {
        assert_eq!(super::compact(999), "999");
        assert_eq!(super::compact(1_200), "1.2K");
        assert_eq!(super::compact(17_000_000), "17M");
        assert_eq!(super::clock(3_723_000), "1:02:03");
    }
}
