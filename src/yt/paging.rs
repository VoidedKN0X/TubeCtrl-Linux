// SPDX-License-Identifier: GPL-3.0-only
//! How every endless list gets its next page. A list goes on for as long as YouTube hands out a
//! token for more, and only then ends:
//!  - items already in the list are left out (by ID), so a page of repeats adds nothing but
//!    doesn't end the list;
//!  - a page with nothing to show (only repeats, only Shorts while they're hidden, an empty shelf)
//!    but with a token is followed at once by the next one, [MAX_EMPTY] pages at most; after that
//!    the list waits for "Load more";
//!  - a token YouTube already gave (a loop) ends the list;
//!  - a failure keeps the token, so "Try again" continues where the list stopped.

use std::collections::HashSet;
use std::future::Future;

use super::models::{Item, Page, Video};

/// So many pages in a row with nothing to show are fetched without asking.
pub const MAX_EMPTY: usize = 3;

#[derive(Debug)]
pub enum Status {
    /// There is more: ask again with `next` when the list nears its end.
    More,
    /// YouTube gave no token: the real end.
    End,
    /// Several pages in a row had nothing to show: go on only when asked ("Load more").
    Paused,
    /// The request failed: `next` is the token to try again.
    Error(anyhow::Error),
}

#[derive(Debug)]
pub struct More {
    pub items: Vec<Item>,
    pub next: Option<String>,
    pub status: Status,
}

/// What a list remembers between pages: the IDs it shows and the tokens it used.
#[derive(Default)]
pub struct Seen {
    pub ids: HashSet<String>,
    pub tokens: HashSet<String>,
}

impl Seen {
    /// The items of `page` that are new to the list.
    pub fn fresh(&mut self, items: Vec<Item>) -> Vec<Item> {
        items.into_iter().filter(|i| !i.id().is_empty() && self.ids.insert(i.id().to_string())).collect()
    }
}

/// Fetches from `token` on until something to show arrived. `usable`: whether an item will show in
/// this list. `active`: false once the list is no longer on screen (nothing more is fetched then).
pub async fn more<F, Fut>(token: String, seen: &mut Seen, usable: impl Fn(&Item) -> bool, active: impl Fn() -> bool, fetch: F) -> More
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = anyhow::Result<Page>>,
{
    let mut out = vec![];
    let mut t = token;
    let mut empty = 0;
    seen.tokens.insert(t.clone());
    loop {
        let page = match fetch(t.clone()).await {
            Ok(p) => p,
            Err(e) => return More { items: out, next: Some(t), status: Status::Error(e) },
        };
        let fresh = seen.fresh(page.items);
        let any = fresh.iter().any(&usable);
        out.extend(fresh);
        let Some(next) = page.continuation.filter(|n| !n.is_empty() && seen.tokens.insert(n.clone())) else {
            return More { items: out, next: None, status: Status::End };
        };
        if any {
            return More { items: out, next: Some(next), status: Status::More };
        }
        empty += 1;
        if empty >= MAX_EMPTY || !active() {
            return More { items: out, next: Some(next), status: Status::Paused };
        }
        t = next;
    }
}

/// The rest of Home under its sections, page by page, for as long as there is something to give.
///
/// Signed in, that is YouTube's own Home feed: its "more" token is followed until YouTube gives
/// none. Without an account YouTube has no Home feed at all, so what comes is what the app can
/// honestly offer, in this order: more videos like the last ones you watched (each video's related
/// list, to its end), the rest of your subscriptions' newest videos, and the rest of Explore. That
/// is a finite list, and Home says so where it ends.
///
/// Tokens are this type's own ("yt", "rel", "subs", "ex" and where it was), so the list code
/// treats every source alike.
#[derive(Default)]
pub struct HomeMore {
    /// Videos already on the page (the sections above): never repeated.
    pub shown: HashSet<String>,
    /// The last videos you watched, newest first (`first_related_token` belongs to the first).
    pub recent: Vec<String>,
    pub first_related_token: Option<String>,
    pub subs: Vec<Video>,
    pub explore: Vec<Video>,
}

/// What [HomeMore] asks YouTube: a video's related videos (and the token for more), more of them,
/// and more of the account's Home feed.
pub trait HomeFetch {
    fn related(&self, id: String) -> impl Future<Output = anyhow::Result<(Vec<Video>, Option<String>)>> + Send;
    fn more_related(&self, token: String) -> impl Future<Output = anyhow::Result<Page>> + Send;
    fn account(&self, token: String) -> impl Future<Output = anyhow::Result<Page>> + Send;
}

/// What Home's sections showed lately, so asking again gives other videos: YouTube's topic channels
/// and related lists hold many more than a section shows, but give them in the same order each time.
/// Only while TubeCtrl runs.
#[derive(Default)]
pub struct Rotation {
    round: u32,
    shown: std::collections::HashMap<String, u32>,
}

impl Rotation {
    /// Home was asked again; gives how many times that was.
    pub fn turn(&mut self) -> u32 {
        self.round += 1;
        let old = self.round.saturating_sub(50);
        self.shown.retain(|_, r| *r >= old);
        self.round
    }
    pub fn note(&mut self, id: &str) {
        self.shown.insert(id.to_string(), self.round);
    }
    /// Never shown first, then longest ago; otherwise YouTube's order.
    pub fn order<T>(&self, list: &mut [T], id: impl Fn(&T) -> &str) {
        list.sort_by_key(|v| self.shown.get(id(v)).map_or(0, |r| r + 1));
    }
}

const SEP: char = '\n';
pub const CHUNK: usize = 30;

impl HomeMore {
    /// Where to start: YouTube's token for the account's feed when there is one, else the app's own sources.
    pub fn start(&self, account_token: Option<&str>) -> Option<String> {
        match (account_token, &self.first_related_token) {
            (Some(t), _) => Some(format!("yt{SEP}{t}")),
            _ if self.recent.is_empty() => self.local("subs", 0),
            (_, Some(t)) => Some(format!("rel{SEP}0{SEP}{t}")),
            _ => self.after_related(0),
        }
    }

    fn after_related(&self, i: usize) -> Option<String> {
        if i + 1 < self.recent.len() { Some(format!("rel{SEP}{}{SEP}", i + 1)) } else { self.local("subs", 0) }
    }

    fn local(&self, kind: &str, offset: usize) -> Option<String> {
        if kind == "subs" {
            if offset < self.subs.len() { Some(format!("subs{SEP}{offset}")) } else { self.local("ex", 0) }
        } else if offset < self.explore.len() {
            Some(format!("ex{SEP}{offset}"))
        } else {
            None
        }
    }

    fn fresh(&self, videos: impl IntoIterator<Item = Video>) -> Vec<Item> {
        videos.into_iter().filter(|v| !self.shown.contains(&v.id)).map(Item::Video).collect()
    }

    pub async fn page(&self, token: &str, yt: &impl HomeFetch) -> anyhow::Result<Page> {
        let mut parts = token.splitn(3, SEP);
        let kind = parts.next().unwrap_or("");
        let second = parts.next().unwrap_or("");
        match kind {
            "yt" => {
                let p = yt.account(token[3..].to_string()).await?;
                Ok(Page { items: p.items.into_iter().filter(|i| !self.shown.contains(i.id())).collect(), continuation: p.continuation.map(|t| format!("yt{SEP}{t}")) })
            }
            "rel" => {
                let i: usize = second.parse().unwrap_or(0);
                let cont = parts.next().unwrap_or("");
                let (videos, next) = if cont.is_empty() {
                    yt.related(self.recent.get(i).cloned().unwrap_or_default()).await?
                } else {
                    let p = yt.more_related(cont.to_string()).await?;
                    (p.videos(), p.continuation)
                };
                let next = next.filter(|n| n != cont).map(|n| format!("rel{SEP}{i}{SEP}{n}")).or_else(|| self.after_related(i));
                Ok(Page { items: self.fresh(videos.into_iter().filter(|v| !v.short)), continuation: next })
            }
            _ => {
                let offset: usize = second.parse().unwrap_or(0);
                let list = if kind == "subs" { &self.subs } else { &self.explore };
                let end = list.len().min(offset + CHUNK);
                Ok(Page { items: self.fresh(list[offset.min(end)..end].iter().cloned()), continuation: self.local(kind, end) })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::yt::parse;
    use serde_json::Value;
    use std::cell::{Cell, RefCell};

    fn lockup(id: &str) -> String {
        format!(r#"{{"richItemRenderer":{{"content":{{"lockupViewModel":{{"contentId":"{id}","contentType":"LOCKUP_CONTENT_TYPE_VIDEO","metadata":{{"lockupMetadataViewModel":{{"title":{{"content":"Video {id}"}}}}}}}}}}}}}}"#)
    }
    fn old(id: &str) -> String {
        format!(r#"{{"richItemRenderer":{{"content":{{"videoRenderer":{{"videoId":"{id}","title":{{"runs":[{{"text":"Video {id}"}}]}}}}}}}}}}"#)
    }
    fn cont(token: &str) -> String {
        format!(r#"{{"continuationItemRenderer":{{"continuationEndpoint":{{"continuationCommand":{{"token":"{token}"}}}}}}}}"#)
    }
    fn ids(n: usize, from: usize) -> Vec<String> {
        (from..from + n).map(|i| format!("v{i:09}ab")).collect()
    }
    fn vids(n: usize, from: usize) -> Vec<Video> {
        ids(n, from).into_iter().map(|id| Video { id, ..Default::default() }).collect()
    }
    fn items(n: usize, from: usize) -> Vec<Item> {
        vids(n, from).into_iter().map(Item::Video).collect()
    }
    fn block<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }

    /// The first page of Home: a rich grid with a Shorts shelf, an advert, and the token at the end.
    fn home(ids: &[String], token: Option<&str>) -> Value {
        let mut parts: Vec<String> = ids.iter().map(|i| lockup(i)).collect();
        parts.push(r#"{"richSectionRenderer":{"content":{"richShelfRenderer":{"title":{"runs":[{"text":"Shorts"}]},"contents":[{"richItemRenderer":{"content":{"shortsLockupViewModel":{"entityId":"shorts-shelf-item-SSSSSSSSSS1","onTap":{"innertubeCommand":{"reelWatchEndpoint":{"videoId":"SSSSSSSSSS1"}}},"overlayMetadata":{"primaryText":{"content":"A Short"}}}}}}]}}}}"#.into());
        parts.push(r#"{"richItemRenderer":{"content":{"adSlotRenderer":{"x":{"videoRenderer":{"videoId":"ADADADADADA","title":{"simpleText":"Buy"}}}}}}}"#.into());
        if let Some(t) = token {
            parts.push(cont(t));
        }
        serde_json::from_str(&format!(
            r#"{{"contents":{{"twoColumnBrowseResultsRenderer":{{"tabs":[{{"tabRenderer":{{"content":{{"richGridRenderer":{{"header":{{"feedFilterChipBarRenderer":{{"contents":[{{"chipCloudChipRenderer":{{"navigationEndpoint":{{"continuationCommand":{{"token":"CHIP"}}}}}}}}]}}}},"contents":[{}]}}}}}}}}]}}}}}}"#,
            parts.join(",")
        ))
        .unwrap()
    }

    /// A "more" answer in the shapes YouTube uses.
    fn more_json(shape: &str, ids: &[String], token: Option<&str>) -> Page {
        let mut parts: Vec<String> = ids.iter().map(|i| old(i)).collect();
        let plain = ids.iter().map(|i| format!(r#"{{"videoRenderer":{{"videoId":"{i}","title":{{"runs":[{{"text":"t"}}]}}}}}}"#)).collect::<Vec<_>>().join(",");
        let text = match shape {
            "append" | "reload" => {
                parts.extend(token.map(cont));
                let key = if shape == "append" { "appendContinuationItemsAction" } else { "reloadContinuationItemsCommand" };
                format!(r#"{{"onResponseReceivedActions":[{{"{key}":{{"continuationItems":[{}]}}}}]}}"#, parts.join(","))
            }
            "commands" => format!(r#"{{"onResponseReceivedCommands":[{{"appendContinuationItemsAction":{{"continuationItems":[{{"itemSectionRenderer":{{"contents":[{plain}]}}}}{}]}}}}]}}"#, token.map(|t| format!(",{}", cont(t))).unwrap_or_default()),
            "button" => {
                parts.extend(token.map(|t| format!(r#"{{"continuationItemRenderer":{{"button":{{"buttonRenderer":{{"text":{{"simpleText":"Show more"}},"command":{{"continuationCommand":{{"token":"{t}"}}}}}}}}}}}}"#)));
                format!(r#"{{"onResponseReceivedActions":[{{"appendContinuationItemsAction":{{"continuationItems":[{}]}}}}]}}"#, parts.join(","))
            }
            _ => format!(
                r#"{{"continuationContents":{{"gridContinuation":{{"items":[{}]{}}}}}}}"#,
                ids.iter().map(|i| format!(r#"{{"gridVideoRenderer":{{"videoId":"{i}","title":{{"simpleText":"t"}}}}}}"#)).collect::<Vec<_>>().join(","),
                token.map(|t| format!(r#","continuations":[{{"nextContinuationData":{{"continuation":"{t}"}}}}]"#)).unwrap_or_default()
            ),
        };
        let v: Value = serde_json::from_str(&text).unwrap();
        parse::page(v.get("onResponseReceivedActions").or_else(|| v.get("onResponseReceivedCommands")).or_else(|| v.get("continuationContents")).unwrap_or(&v))
    }

    #[test]
    fn first_page_token_is_the_lists_own() {
        let v = home(&ids(30, 0), Some("T1"));
        let p = parse::page(v.get("contents").unwrap());
        // 30 videos and the Short; never the advert; the token is the grid's, not a chip's.
        assert_eq!(p.items.len(), 31);
        assert!(p.items.iter().all(|i| i.id() != "ADADADADADA"));
        assert_eq!(p.continuation.as_deref(), Some("T1"));
        assert!(parse::page(home(&ids(3, 0), None).get("contents").unwrap()).continuation.is_none());
    }

    #[test]
    fn every_shape_of_more() {
        for shape in ["append", "reload", "commands", "button", "legacy"] {
            let p = more_json(shape, &ids(20, 100), Some("NEXT"));
            assert_eq!(p.items.len(), 20, "{shape}");
            assert_eq!(p.continuation.as_deref(), Some("NEXT"), "{shape}");
            assert!(more_json(shape, &ids(5, 100), None).continuation.is_none(), "{shape}");
        }
    }

    /// A feed of answers, each a list of items (None: the request fails once).
    struct Feed {
        pages: Vec<Option<Vec<Item>>>,
        calls: Cell<usize>,
        failed: RefCell<HashSet<usize>>,
    }
    impl Feed {
        fn new(pages: Vec<Option<Vec<Item>>>) -> Self {
            Self { pages, calls: Cell::new(0), failed: Default::default() }
        }
        async fn fetch(&self, token: String) -> anyhow::Result<Page> {
            self.calls.set(self.calls.get() + 1);
            let n: usize = token[1..].parse().unwrap();
            let items = match &self.pages[n] {
                Some(i) => i.clone(),
                None if self.failed.borrow_mut().insert(n) => anyhow::bail!("no connection"),
                None => vec![],
            };
            Ok(Page { items, continuation: (n + 1 < self.pages.len()).then(|| format!("T{}", n + 1)) })
        }
    }
    fn short(id: &str) -> Item {
        Item::Video(Video { id: id.into(), short: true, ..Default::default() })
    }
    #[test]
    fn asking_again_gives_others_first() {
        let mut r = Rotation::default();
        let mut l = vids(6, 0);
        let mut tops = vec![];
        for round in 0..3 {
            if round > 0 {
                r.turn();
            }
            // YouTube's answer, the same each time.
            l.sort_by(|a, b| a.id.cmp(&b.id));
            r.order(&mut l, |v| &v.id);
            l[..2].iter().for_each(|v| r.note(&v.id));
            tops.push(l[..2].iter().map(|v| v.id.clone()).collect::<Vec<_>>());
        }
        assert_eq!(tops.concat(), ids(6, 0));
        // All shown: the ones of longest ago again.
        r.turn();
        r.order(&mut l, |v| &v.id);
        assert_eq!(l[0].id, ids(1, 0)[0]);
    }

    fn not_short(i: &Item) -> bool {
        !matches!(i, Item::Video(v) if v.short)
    }

    #[test]
    fn goes_on_until_youtube_ends() {
        // 40 pages of 30: 1200 videos, each once, and then the end.
        let feed = Feed::new((0..40).map(|n| Some(items(30, n * 30))).collect());
        let mut seen = Seen::default();
        let mut all = vec![];
        let mut token = Some("T0".to_string());
        let mut last = None;
        while let Some(t) = token {
            let r = block(more(t, &mut seen, |_| true, || true, |t| feed.fetch(t)));
            all.extend(r.items);
            token = r.next.filter(|_| matches!(r.status, Status::More));
            last = Some(r.status);
        }
        assert_eq!(all.len(), 1200);
        assert_eq!(all.iter().map(|i| i.id().to_string()).collect::<HashSet<_>>().len(), 1200);
        assert!(matches!(last, Some(Status::End)));
        assert_eq!(feed.calls.get(), 40);
    }

    #[test]
    fn empty_and_repeated_pages_dont_end_the_list() {
        let feed = Feed::new(vec![Some(items(30, 0)), Some(vec![]), Some(items(30, 30)), Some(items(30, 0)), Some(vec![short("S1"), short("S2")]), Some(items(30, 60))]);
        let mut seen = Seen::default();
        let r = block(more("T0".into(), &mut seen, not_short, || true, |t| feed.fetch(t)));
        assert!(matches!(r.status, Status::More));
        // One call goes through the empty page to the next 30.
        let r = block(more(r.next.unwrap(), &mut seen, not_short, || true, |t| feed.fetch(t)));
        assert_eq!(r.items.len(), 30);
        assert_eq!(r.next.as_deref(), Some("T3"));
        // Repeats, Shorts (hidden here), then 30 new ones and the end.
        let r = block(more(r.next.unwrap(), &mut seen, not_short, || true, |t| feed.fetch(t)));
        assert_eq!(r.items.len(), 32);
        assert_eq!(r.items.iter().filter(|i| not_short(i)).count(), 30);
        assert!(matches!(r.status, Status::End));
        assert!(r.next.is_none());
    }

    #[test]
    fn many_empty_pages_wait_for_load_more() {
        let mut pages = vec![Some(items(10, 0))];
        pages.extend((0..7).map(|_| Some(vec![])));
        pages.push(Some(items(10, 10)));
        let feed = Feed::new(pages);
        let mut seen = Seen::default();
        let (mut token, mut pauses, mut count) = (Some("T0".to_string()), 0, 0);
        while let Some(t) = token {
            let r = block(more(t, &mut seen, |_| true, || true, |t| feed.fetch(t)));
            count += r.items.len();
            if matches!(r.status, Status::Paused) {
                pauses += 1;
            }
            token = r.next;
        }
        // Three empty pages at most without asking: two taps on "Load more" get through seven.
        assert_eq!(pauses, 2);
        assert_eq!(count, 20);
    }

    #[test]
    fn failure_keeps_the_token() {
        let feed = Feed::new(vec![Some(items(10, 0)), None, Some(items(10, 20))]);
        let mut seen = Seen::default();
        let r = block(more("T0".into(), &mut seen, |_| true, || true, |t| feed.fetch(t)));
        let r = block(more(r.next.unwrap(), &mut seen, |_| true, || true, |t| feed.fetch(t)));
        assert!(matches!(&r.status, Status::Error(e) if e.to_string() == "no connection"));
        assert_eq!(r.next.as_deref(), Some("T1"));
        // "Try again" continues where it stopped.
        let r = block(more(r.next.unwrap(), &mut seen, |_| true, || true, |t| feed.fetch(t)));
        assert_eq!(r.items.len(), 10);
        assert!(matches!(r.status, Status::End));
    }

    #[test]
    fn looping_token_ends_and_hidden_lists_stop() {
        let calls = Cell::new(0);
        let r = block(more("A".into(), &mut Seen::default(), |_| true, || true, |_| {
            calls.set(calls.get() + 1);
            async { Ok(Page { items: vec![], continuation: Some("A".into()) }) }
        }));
        assert!(matches!(r.status, Status::End));
        assert_eq!(calls.get(), 1);
        // Once the list is off screen nothing more is fetched.
        let feed = Feed::new(vec![Some(vec![]), Some(vec![]), Some(items(5, 0))]);
        let r = block(more("T0".into(), &mut Seen::default(), |_| true, || false, |t| feed.fetch(t)));
        assert!(matches!(r.status, Status::Paused));
        assert_eq!(feed.calls.get(), 1);
    }

    struct Yt {
        related_calls: std::sync::Mutex<Vec<String>>,
    }
    impl HomeFetch for Yt {
        async fn related(&self, id: String) -> anyhow::Result<(Vec<Video>, Option<String>)> {
            self.related_calls.lock().unwrap().push(id);
            let mut v = vids(20, 300);
            v.push(Video { id: "SHORT000001".into(), short: true, ..Default::default() });
            Ok((v, Some("B1".into())))
        }
        async fn more_related(&self, token: String) -> anyhow::Result<Page> {
            Ok(match token.as_str() {
                "R1" => Page { items: items(20, 100), continuation: Some("R2".into()) },
                "R2" => Page { items: items(10, 120), continuation: None },
                _ => Page { items: items(10, 320), continuation: None },
            })
        }
        async fn account(&self, token: String) -> anyhow::Result<Page> {
            let n: usize = token.parse().unwrap();
            Ok(Page { items: items(30, n * 30), continuation: (n < 19).then(|| (n + 1).to_string()) })
        }
    }

    #[test]
    fn home_signed_in_follows_youtube() {
        let yt = Yt { related_calls: Default::default() };
        let src = HomeMore { shown: [ids(1, 5)[0].clone()].into(), subs: vids(40, 500), explore: vids(40, 700), ..Default::default() };
        let (mut token, mut count) = (src.start(Some("0")), 0);
        while let Some(t) = token {
            let p = block(src.page(&t, &yt)).unwrap();
            count += p.items.len();
            token = p.continuation;
        }
        // 20 pages of 30, less the one already shown above; the end is YouTube's.
        assert_eq!(count, 599);
    }

    #[test]
    fn home_signed_out_is_finite() {
        let yt = Yt { related_calls: Default::default() };
        let src = HomeMore { recent: vec!["last".into(), "before".into()], first_related_token: Some("R1".into()), subs: vids(70, 500), explore: vids(45, 700), ..Default::default() };
        let mut seen = Seen::default();
        let (mut token, mut all, mut last) = (src.start(None), vec![], None);
        while let Some(t) = token {
            let r = block(more(t, &mut seen, |_| true, || true, |t| { let (src, yt) = (&src, &yt); async move { src.page(&t, yt).await } }));
            all.extend(r.items);
            token = r.next;
            last = Some(r.status);
        }
        // More like the last video (30), like the one before (30, never Shorts), the subscriptions (70), Explore (45).
        assert_eq!(*yt.related_calls.lock().unwrap(), vec!["before".to_string()]);
        assert_eq!(all.len(), 30 + 30 + 70 + 45);
        assert!(all.iter().all(|i| i.id() != "SHORT000001"));
        assert!(matches!(last, Some(Status::End)));
        // Nothing to offer at all: no token to start with.
        assert!(HomeMore::default().start(None).is_none());
    }
}
