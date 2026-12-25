// SPDX-License-Identifier: GPL-3.0-only
//! Which Shorts were on screen, so they don't come first again: only their IDs, the last [MAX] of
//! them, on this phone, sealed like the library (sealed.rs). Part of the watch history: nothing is kept
//! while that is off, and it goes with "Clear watch history" and "Forgot PIN?".

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use super::sealed;

/// So many are remembered.
pub const MAX: usize = 500;

/// Longest ago first; None: not read yet.
static SEEN: Mutex<Option<Vec<String>>> = Mutex::new(None);
/// The stored list couldn't be opened (no keyring yet): it isn't written over.
static LOCKED: AtomicBool = AtomicBool::new(false);
/// One write at a time (each writes what is known then, so the last one is right).
static WRITING: Mutex<()> = Mutex::new(());

fn path() -> PathBuf {
    super::library::data_dir().join("shorts-seen.json")
}

fn on() -> bool {
    super::prefs::load().history_enabled
}

fn known() -> Vec<String> {
    let Ok(mut s) = SEEN.lock() else { return vec![] };
    s.get_or_insert_with(read).clone()
}

fn read() -> Vec<String> {
    let r = sealed::read(&path());
    LOCKED.store(r == sealed::Read::Locked, Ordering::SeqCst);
    match r {
        sealed::Read::Data(b) => crate::intact::parse(&path(), &b).0,
        _ => vec![],
    }
}

/// The keyring answers after all: what was shown meanwhile joins the stored list.
#[cfg_attr(test, allow(dead_code))]
pub fn unlocked() {
    if !LOCKED.load(Ordering::SeqCst) {
        // (Nothing was written without the key.)
        if SEEN.lock().is_ok_and(|s| s.as_ref().is_some_and(|l| !l.is_empty())) {
            std::thread::spawn(save);
        }
        return;
    }
    let mut l = read();
    if let Ok(mut s) = SEEN.lock() {
        s.take().unwrap_or_default().iter().for_each(|id| push(&mut l, id));
        *s = Some(l);
    }
    std::thread::spawn(save);
}

fn push(list: &mut Vec<String>, id: &str) {
    list.retain(|x| x != id);
    list.push(id.to_string());
    let extra = list.len().saturating_sub(MAX);
    list.drain(..extra);
}

/// The Shorts shown before, longest ago first.
pub fn list() -> Vec<String> {
    if !on() {
        clear();
        return vec![];
    }
    known()
}

/// `id` is on screen now.
pub fn add(id: &str) {
    if id.is_empty() || !on() {
        return;
    }
    let mut l = known();
    push(&mut l, id);
    if let Ok(mut s) = SEEN.lock() {
        *s = Some(l);
    }
    // Off the main loop: this happens in the middle of a swipe.
    std::thread::spawn(save);
}

fn save() {
    let Ok(_one) = WRITING.lock() else { return };
    let l = SEEN.lock().ok().and_then(|s| s.clone()).unwrap_or_default();
    if LOCKED.load(Ordering::SeqCst) {
        return;
    }
    if l.is_empty() {
        sealed::delete(&path());
    } else if let Ok(j) = serde_json::to_vec(&l) {
        let _ = sealed::write_sealed(&path(), &j);
    }
}

/// Forgets them all (also a list that can't be opened).
pub fn clear() {
    LOCKED.store(false, Ordering::SeqCst);
    if let Ok(mut s) = SEEN.lock() {
        *s = Some(vec![]);
    }
    save();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn newest_last_each_once_and_bounded() {
        let mut l = vec![];
        for i in 0..MAX + 20 {
            push(&mut l, &format!("v{i}"));
        }
        assert_eq!(l.len(), MAX);
        assert_eq!((l[0].as_str(), l[MAX - 1].as_str()), ("v20", "v519"));
        push(&mut l, "v20");
        assert_eq!(l.len(), MAX);
        assert_eq!((l[0].as_str(), l[MAX - 1].as_str()), ("v21", "v20"));
    }
}
