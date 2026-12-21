// SPDX-License-Identifier: GPL-3.0-only
//! Your YouTube account's watch history (the History page of youtube.com, asked with the
//! sign-in): what you watched on any device, how far, and the handles YouTube gives to remove one
//! entry, clear everything, or pause and resume recording. Only read or used with "Sync watch
//! history with YouTube" on; nothing is removed, cleared or paused on YouTube unless you said so
//! in the dialog that asks.

use serde_json::{Value, json};

use super::models::{Item, Video};
use super::parse::{find, find_all};
use super::text::text;

/// One entry: the video, how much of it your account has watched (1..=100), how many days ago
/// YouTube files it (0 = today), and the token that removes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub video: Video,
    pub percent: Option<u8>,
    pub days_ago: Option<i64>,
    pub remove_token: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Feed {
    pub entries: Vec<Entry>,
    pub continuation: Option<String>,
    pub clear_token: Option<String>,
    pub pause_token: Option<String>,
    pub resume_token: Option<String>,
}

impl Feed {
    /// YouTube isn't recording at the moment (it offers "turn on" instead of "pause").
    pub fn paused(&self) -> bool {
        self.resume_token.is_some() && self.pause_token.is_none()
    }
}

/// A calendar day, for reading the page's section titles.
#[derive(Clone, Copy, Debug)]
pub struct Today {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 1 = Monday … 7 = Sunday.
    pub weekday: u32,
}

impl Today {
    pub fn now() -> Today {
        let d = gtk::glib::DateTime::now_local().expect("local time");
        Today { year: d.year(), month: d.month() as u32, day: d.day_of_month() as u32, weekday: d.day_of_week() as u32 }
    }
}

/// Days since 1970-01-01 of a calendar date; None when there is no such date.
fn days_from_civil(y: i32, m: u32, d: u32) -> Option<i64> {
    let month_days = [31, if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if !(1..=12).contains(&m) || d == 0 || d > month_days[(m - 1) as usize] {
        return None;
    }
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146097 + doe - 719468)
}

/// How many days ago a section title of the History page is (asked in English): "Today",
/// "Yesterday", "Monday", "Dec 12", "Dec 12, 2025".
pub fn days_ago(title: &str, today: Today) -> Option<i64> {
    let t = title.trim().to_lowercase();
    match t.as_str() {
        "" => return None,
        "today" => return Some(0),
        "yesterday" => return Some(1),
        _ => {}
    }
    const DAYS: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    if let Some(i) = DAYS.iter().position(|d| *d == t) {
        let back = (today.weekday as i64 - (i as i64 + 1) + 7) % 7;
        return Some(if back == 0 { 7 } else { back });
    }
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let (date, year) = match t.split_once(", ") {
        Some((d, y)) => (d, Some(y.parse::<i32>().ok()?)),
        None => (t.as_str(), None),
    };
    let (mon, day) = date.split_once(' ')?;
    let month = MONTHS.iter().position(|m| mon.trim_end_matches('.').starts_with(m) && mon.chars().all(|c| c.is_ascii_alphabetic() || c == '.'))? as u32 + 1;
    let day: u32 = day.parse().ok()?;
    let now = days_from_civil(today.year, today.month, today.day)?;
    let then = match year {
        Some(y) => days_from_civil(y, month, day)?,
        None => {
            let this_year = days_from_civil(today.year, month, day)?;
            if this_year > now { days_from_civil(today.year - 1, month, day)? } else { this_year }
        }
    };
    Some(now - then)
}

/// The first page.
pub async fn first() -> anyhow::Result<Feed> {
    Ok(parse(&super::signed("browse", json!({ "browseId": "FEhistory" })).await?, Today::now()))
}

pub async fn more(token: &str) -> anyhow::Result<Feed> {
    Ok(parse(&super::signed("browse", json!({ "continuation": token })).await?, Today::now()))
}

/// Sends one of the feed's tokens (remove, clear, pause, resume); true when YouTube says it did it.
pub async fn feedback(token: &str) -> anyhow::Result<bool> {
    let v = super::signed("feedback", json!({ "feedbackTokens": [token], "isFeedbackTokenUnencrypted": false, "shouldMerge": false })).await?;
    Ok(v.pointer("/feedbackResponses/0/isProcessed").and_then(Value::as_bool) == Some(true))
}

/// Removes `video_id` from your YouTube history: looks for it on the first `pages` pages. False when it isn't there.
pub async fn remove(video_id: &str, pages: usize) -> anyhow::Result<bool> {
    let mut feed = first().await?;
    for _ in 0..pages {
        if let Some(e) = feed.entries.iter().find(|e| e.video.id == video_id) {
            return match &e.remove_token {
                Some(t) => feedback(t).await,
                None => Ok(false),
            };
        }
        let Some(token) = feed.continuation.clone() else { return Ok(false) };
        feed = more(&token).await?;
    }
    Ok(false)
}

pub async fn clear() -> anyhow::Result<bool> {
    match first().await?.clear_token {
        Some(t) => feedback(&t).await,
        None => Ok(false),
    }
}

/// Pauses (`on` = false) or resumes YouTube's own recording of what you watch. True when it is in that state afterwards.
pub async fn set_recording(on: bool) -> anyhow::Result<bool> {
    let f = first().await?;
    if f.paused() != on {
        return Ok(true);
    }
    match if on { f.resume_token } else { f.pause_token } {
        Some(t) => feedback(&t).await,
        None => Ok(false),
    }
}

// ---------------------------------------------------------------- reading the page

pub fn parse(v: &Value, today: Today) -> Feed {
    let root = v.get("contents").or_else(|| v.get("onResponseReceivedActions")).or_else(|| v.get("continuationContents")).unwrap_or(v);
    let mut entries: Vec<Entry> = vec![];
    walk(root, None, today, &mut entries);
    let mut seen = std::collections::HashSet::new();
    entries.retain(|e| !e.video.id.is_empty() && seen.insert(e.video.id.clone()));
    let actions = find(v, "browseFeedActionsRenderer");
    Feed { entries, continuation: super::parse::continuation(root), clear_token: action(actions, "DELETE"), pause_token: action(actions, "PAUSE_OUTLINED"), resume_token: action(actions, "PLAY_OUTLINED") }
}

fn walk(x: &Value, day: Option<i64>, today: Today, out: &mut Vec<Entry>) {
    match x {
        Value::Object(o) => {
            if let Some(s) = o.get("itemSectionRenderer") {
                let d = s.pointer("/header/itemSectionHeaderRenderer/title").and_then(|t| days_ago(&text(t), today)).or(day);
                if let Some(c) = s.get("contents") {
                    walk(c, d, today, out);
                }
                return;
            }
            for (k, y) in o {
                match k.as_str() {
                    "videoRenderer" | "compactVideoRenderer" | "lockupViewModel" | "tileRenderer" | "reelItemRenderer" | "shortsLockupViewModel" => {
                        if let Some(Item::Video(video)) = super::parse::items(&json!({ k.as_str(): y })).into_iter().next() {
                            out.push(entry(video, y, day));
                        }
                    }
                    "browseFeedActionsRenderer" | "header" | "topbar" | "responseContext" | "frameworkUpdates" => {}
                    _ => walk(y, day, today, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|y| walk(y, day, today, out)),
        _ => {}
    }
}

fn num(v: Option<&Value>) -> Option<u64> {
    v.and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
}

fn entry(mut video: Video, raw: &Value, days_ago: Option<i64>) -> Entry {
    let percent = video.watched_percent.map(u64::from).or_else(|| num(find(raw, "thumbnailOverlayProgressBarViewModel").and_then(|p| p.get("startPercent")))).or_else(|| num(find(raw, "thumbnailOverlayResumePlaybackRenderer").and_then(|p| p.get("percentDurationWatched"))));
    video.watched_percent = None;
    Entry { video, percent: percent.filter(|p| (1..=100).contains(p)).map(|p| p as u8), days_ago, remove_token: remove_token(raw) }
}

fn token_under(v: &Value) -> Option<String> {
    find(v, "feedbackToken").and_then(Value::as_str).map(str::to_string)
}

/// The feedback token under the entry's "Remove from watch history" (the menu item with the bin icon).
fn remove_token(raw: &Value) -> Option<String> {
    // Older entries: a menu item with icon DELETE. Newer ones: a sheet's list item whose picture is DELETE.
    let mut items = vec![];
    find_all(raw, "menuServiceItemRenderer", &mut items);
    if let Some(t) = items.iter().filter(|m| m.pointer("/icon/iconType").and_then(Value::as_str) == Some("DELETE")).find_map(|m| token_under(m)) {
        return Some(t);
    }
    let mut items = vec![];
    find_all(raw, "listItemViewModel", &mut items);
    items.iter().filter(|l| find(l, "imageName").and_then(Value::as_str) == Some("DELETE")).find_map(|l| token_under(l))
}

/// The token behind the page's own button with `icon` (clear all, pause, turn on again).
fn action(actions: Option<&Value>, icon: &str) -> Option<String> {
    let mut buttons = vec![];
    find_all(actions?, "buttonRenderer", &mut buttons);
    buttons.iter().filter(|b| b.pointer("/icon/iconType").and_then(Value::as_str) == Some(icon)).find_map(|b| token_under(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-21 is a Monday.
    const TODAY: Today = Today { year: 2026, month: 12, day: 21, weekday: 1 };

    #[test]
    fn reads_the_page() {
        let feed = parse(&serde_json::from_str(include_str!("../../tests/history-feed.json")).unwrap(), TODAY);
        assert_eq!(feed.entries.iter().map(|e| e.video.id.as_str()).collect::<Vec<_>>(), ["aaaaaaaaaaa", "sssssssssss", "bbbbbbbbbbb", "ccccccccccc"]);
        let a = &feed.entries[0];
        assert_eq!(a.video.title, "Watched on the TV");
        assert_eq!(a.video.duration_s, Some(600));
        assert_eq!(a.percent, Some(40));
        assert_eq!(a.days_ago, Some(0));
        // The entry's own "remove" handle: the one with the bin, not another menu item's.
        assert_eq!(a.remove_token.as_deref(), Some("remove-aaa"));
        assert!(feed.entries[1].video.short);
        let b = &feed.entries[2];
        assert_eq!((b.percent, b.days_ago, b.remove_token.as_deref()), (Some(100), Some(1), Some("remove-bbb")));
        assert_eq!((feed.entries[3].percent, feed.entries[3].days_ago), (None, Some(9)));
        assert_eq!(feed.continuation.as_deref(), Some("NEXT-PAGE"));
        assert_eq!(feed.clear_token.as_deref(), Some("clear-all"));
        assert_eq!(feed.pause_token.as_deref(), Some("pause-it"));
        assert!(feed.resume_token.is_none() && !feed.paused());
    }

    #[test]
    fn section_days() {
        assert_eq!(days_ago("Today", TODAY), Some(0));
        assert_eq!(days_ago("Yesterday", TODAY), Some(1));
        // "Monday" on a Monday is last week's; "Sunday" was yesterday.
        assert_eq!(days_ago("Monday", TODAY), Some(7));
        assert_eq!(days_ago("Sunday", TODAY), Some(1));
        assert_eq!(days_ago("Dec 12", TODAY), Some(9));
        // A date later in the year than today was last year's.
        assert_eq!(days_ago("Dec 28", TODAY), Some(358));
        assert_eq!(days_ago("Mar 5, 2024", TODAY), Some(1021));
        assert_eq!(days_ago("Something else", TODAY), None);
        assert_eq!(days_ago("Feb 31", TODAY), None);
    }
}
