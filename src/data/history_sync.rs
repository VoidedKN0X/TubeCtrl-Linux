// SPDX-License-Identifier: GPL-3.0-only
//! The reading half of "Sync watch history with YouTube": your YouTube account's history merged
//! into the one on this phone. Asked when TubeCtrl comes to the front (at most every quarter of an
//! hour, one page) and when you open History (more pages); never in the background, and never
//! unless [`enabled`]. Main thread.

use std::cell::Cell;

use crate::data::{account, library, prefs};
use crate::rt;
use crate::yt::history::{self, Entry};

thread_local! {
    static LAST_AT: Cell<i64> = const { Cell::new(0) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// YouTube isn't recording at the moment (None: not known).
    static PAUSED: Cell<Option<bool>> = const { Cell::new(None) };
}

const EVERY_S: i64 = 15 * 60;

/// Signed in, with history sync on: changes to the history here can be offered for YouTube too.
pub fn on() -> bool {
    account::signed_in() && prefs::load().sync_history
}

/// YouTube's history is read and merged: signed in, sync on, and this phone keeps a history at all.
pub fn enabled() -> bool {
    on() && prefs::load().history_enabled
}

pub fn paused() -> Option<bool> {
    PAUSED.with(Cell::get)
}

/// Entries as the library merges them: a day other than today becomes that day's last second.
pub fn to_remote(entries: &[Entry], midnight_today: i64) -> Vec<library::Remote> {
    entries.iter().map(|e| library::Remote { video: e.video.clone(), percent: e.percent, at: e.days_ago.filter(|d| *d > 0).map(|d| midnight_today - (d - 1) * 86_400 - 1) }).collect()
}

fn midnight_today() -> i64 {
    let now = gtk::glib::DateTime::now_local().ok();
    now.and_then(|n| gtk::glib::DateTime::from_local(n.year(), n.month(), n.day_of_month(), 0, 0, 0.0).ok()).map(|d| d.to_unix()).unwrap_or_else(|| library::now() / 86_400 * 86_400)
}

/// Reads `pages` pages of your YouTube history and merges them; `force`: also when it was read a
/// moment ago. `done` hears whether it worked (None: nothing was asked).
pub fn refresh(force: bool, pages: usize, done: impl FnOnce(Option<Result<(), String>>) + 'static) {
    if !enabled() {
        PAUSED.with(|p| p.set(None));
        return done(None);
    }
    let now = library::now();
    if RUNNING.with(Cell::get) || (!force && now - LAST_AT.with(Cell::get) < EVERY_S) {
        return done(None);
    }
    RUNNING.with(|r| r.set(true));
    LAST_AT.with(|l| l.set(now));
    rt::spawn_local(async move {
        let r = rt::run(async move {
            let mut feed = history::first().await?;
            let paused = feed.paused();
            let mut all = std::mem::take(&mut feed.entries);
            for _ in 1..pages {
                let Some(token) = feed.continuation.clone() else { break };
                feed = history::more(&token).await?;
                all.append(&mut feed.entries);
            }
            anyhow::Ok((all, paused))
        })
        .await;
        RUNNING.with(|r| r.set(false));
        match r {
            Ok((entries, paused)) => {
                PAUSED.with(|p| p.set(Some(paused)));
                if enabled() {
                    let remote = to_remote(&entries, midnight_today());
                    library::update(|l| l.merge_remote(&remote, library::now()));
                }
                done(Some(Ok(())));
            }
            Err(e) => done(Some(Err(crate::ui::util::humanize(&e)))),
        }
    });
}

/// Removes one video from your YouTube history (you said so).
pub async fn remove_remote(id: String) -> bool {
    let id2 = id.clone();
    let ok = rt::run(async move { history::remove(&id2, 3).await.unwrap_or(false) }).await;
    if ok {
        library::update_silently(|l| l.forget_remote(Some(&id)));
    }
    ok
}

/// Clears your whole YouTube history (you said so).
pub async fn clear_remote() -> bool {
    let ok = rt::run(async { history::clear().await.unwrap_or(false) }).await;
    if ok {
        library::update_silently(|l| l.forget_remote(None));
    }
    ok
}

/// Pauses or resumes YouTube's own recording (you said so).
pub async fn set_recording(on: bool) -> bool {
    let ok = rt::run(async move { history::set_recording(on).await.unwrap_or(false) }).await;
    if ok {
        PAUSED.with(|p| p.set(Some(!on)));
    }
    ok
}

/// Whether YouTube records at the moment; None when it can't be told.
pub async fn recording() -> Option<bool> {
    rt::run(async { history::first().await.ok().map(|f| !f.paused()) }).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yt::models::Video;

    #[test]
    fn days_become_times() {
        let e = |d: Option<i64>| Entry { video: Video { id: "aaaaaaaaaaa".into(), ..Default::default() }, percent: None, days_ago: d, remove_token: None };
        let midnight = 1_800_000_000;
        let r = to_remote(&[e(Some(0)), e(Some(1)), e(Some(9)), e(None)], midnight);
        // Today and unknown: no time of their own (they keep YouTube's order from now on down).
        assert_eq!(r[0].at, None);
        assert_eq!(r[3].at, None);
        // Yesterday: its last second; nine days ago likewise.
        assert_eq!(r[1].at, Some(midnight - 1));
        assert_eq!(r[2].at, Some(midnight - 8 * 86_400 - 1));
    }
}
