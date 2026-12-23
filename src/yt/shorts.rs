// SPDX-License-Identifier: GPL-3.0-only
//! The Shorts feed: YouTube's own endless sequence (reel_watch_sequence), started without a
//! seed (what anyone sees without an account).

use std::collections::HashSet;
use std::future::Future;

use serde_json::{Value, json};

use super::text::str_at;

/// Short IDs, the token for more and the visitor it belongs to.
#[derive(Clone, Debug, Default)]
pub struct Sequence {
    pub ids: Vec<String>,
    pub next: Option<String>,
    pub visitor: String,
}

/// With fewer new Shorts than this, a list asks for more at once.
const ENOUGH: usize = 3;
/// So many further pages at most.
const MORE_PAGES: usize = 3;

fn entries(v: &Value) -> Sequence {
    let ids = v
        .get("entries")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|e| str_at(e, "/command/reelWatchEndpoint/videoId").map(str::to_string)).collect())
        .unwrap_or_default();
    Sequence { ids, next: str_at(v, "/continuationEndpoint/continuationCommand/token").map(str::to_string), visitor: String::new() }
}

/// A feed of Shorts with no starting point, as a visitor of its own (YouTube starts the same visitor
/// with the same Shorts), without the ones in `seen` (longest ago first).
pub async fn fresh(have: HashSet<String>, seen: Vec<String>) -> anyhow::Result<Sequence> {
    let vd = super::or_none(super::new_visitor().await)?;
    let first = seedless(&vd).await?;
    let mut out = unseen(first, &have, &seen, |t| next_page(t, vd.clone())).await;
    out.visitor = vd;
    Ok(out)
}

/// The list goes on from `token`, without the ones it `have` and the ones in `seen`.
pub async fn more(token: String, visitor: String, have: HashSet<String>, seen: Vec<String>) -> anyhow::Result<Sequence> {
    let first = next_page(token, visitor.clone()).await?;
    let mut out = unseen(first, &have, &seen, |t| next_page(t, visitor.clone())).await;
    out.visitor = visitor;
    Ok(out)
}

async fn next_page(token: String, vd: String) -> anyhow::Result<Sequence> {
    Ok(entries(&super::web_as("reel/reel_watch_sequence", json!({ "continuation": token }), &vd).await?))
}

async fn seedless(vd: &str) -> anyhow::Result<Sequence> {
    let v = super::web_as("reel/reel_item_watch", json!({ "params": "CA8%3D", "inputType": "REEL_WATCH_INPUT_TYPE_SEEDLESS", "disablePlayerResponse": true }), vd).await?;
    let first = str_at(&v, "/replacementEndpoint/reelWatchEndpoint/videoId").map(str::to_string);
    let mut seq = match str_at(&v, "/sequenceContinuation") {
        Some(t) => entries(&super::web_as("reel/reel_watch_sequence", json!({ "sequenceParams": t }), vd).await?),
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

/// Leaves out what was shown before. With too few left the next pages are asked too, and when all
/// of it was shown before, that is what comes, the one shown longest ago first: never nothing.
async fn unseen<F, Fut>(first: Sequence, have: &HashSet<String>, seen: &[String], page: F) -> Sequence
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = anyhow::Result<Sequence>>,
{
    let mut out = Sequence::default();
    let mut old: Vec<(usize, String)> = vec![];
    let mut cur = first;
    let mut asked = 0;
    loop {
        for id in cur.ids {
            if have.contains(&id) || out.ids.contains(&id) || old.iter().any(|(_, o)| *o == id) {
                continue;
            }
            match seen.iter().position(|s| *s == id) {
                Some(at) => old.push((at, id)),
                None => out.ids.push(id),
            }
        }
        out.next = cur.next;
        if out.ids.len() >= ENOUGH || asked == MORE_PAGES {
            break;
        }
        let Some(t) = out.next.clone() else { break };
        asked += 1;
        // (A page that fails now is asked again when the list nears its end.)
        let Ok(p) = page(t).await else { break };
        cur = p;
    }
    if out.ids.is_empty() {
        old.sort();
        out.ids = old.into_iter().map(|(_, id)| id).collect();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn seq(ids: &[&str], next: Option<&str>) -> Sequence {
        Sequence { ids: ids.iter().map(|s| s.to_string()).collect(), next: next.map(str::to_string), visitor: String::new() }
    }
    fn list(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|s| s.to_string()).collect()
    }
    /// Runs [unseen] over `first` and the pages "1", "2", ...; gives the result and how many were asked.
    fn run(first: Sequence, pages: &[Sequence], have: &[&str], seen: &[&str]) -> (Sequence, usize) {
        let asked = Cell::new(0);
        let have = have.iter().map(|s| s.to_string()).collect();
        let r = tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(unseen(first, &have, &list(seen), |t| {
            asked.set(asked.get() + 1);
            let p = pages.get(t.parse::<usize>().unwrap() - 1).cloned();
            async move { p.ok_or_else(|| anyhow::anyhow!("no connection")) }
        }));
        (r, asked.get())
    }

    #[test]
    fn shown_ones_are_left_out() {
        let (r, asked) = run(seq(&["a", "b", "c", "d", "e"], Some("1")), &[], &[], &["b", "a"]);
        assert_eq!(r.ids, ["c", "d", "e"]);
        assert_eq!((r.next.as_deref(), asked), (Some("1"), 0));
    }

    #[test]
    fn too_few_asks_for_more() {
        let (r, asked) = run(seq(&["a", "b"], Some("1")), &[seq(&["b", "c"], Some("2")), seq(&["d", "e", "c"], Some("3"))], &["e"], &["a"]);
        assert_eq!(r.ids, ["b", "c", "d"]);
        assert_eq!((r.next.as_deref(), asked), (Some("3"), 2));
    }

    #[test]
    fn only_shown_ones_come_longest_ago_first() {
        let pages = [seq(&["c"], Some("2")), seq(&["a"], Some("3")), seq(&["b"], Some("4")), seq(&["x"], None)];
        let (r, asked) = run(seq(&["d"], Some("1")), &pages, &[], &["a", "b", "c", "d"]);
        assert_eq!(r.ids, ["a", "b", "c", "d"]);
        assert_eq!((r.next.as_deref(), asked), (Some("4"), 3));
    }

    #[test]
    fn a_failing_page_keeps_what_there_is() {
        let (r, _) = run(seq(&["a", "b"], Some("1")), &[], &[], &["a"]);
        assert_eq!(r.ids, ["b"]);
        assert_eq!(r.next.as_deref(), Some("1"));
        let (r, _) = run(seq(&["a"], None), &[], &[], &["a"]);
        assert_eq!(r.ids, ["a"]);
    }
}
