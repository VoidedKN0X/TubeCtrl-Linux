// SPDX-License-Identifier: GPL-3.0-only
//! YouTube's own InnerTube API, the way NewPipe, yt-dlp and rustypipe use it: plain JSON over
//! HTTPS, no account, no ads. Nothing here ever asks for (or plays) an advert: the player answer's
//! ad parts are never read, and only the video's own streams are handed to GStreamer.
//!
//! YouTube changes InnerTube often. To keep working:
//! - every endpoint is parsed by walking the whole answer for the item shapes we know
//!   (lockupViewModel, videoRenderer, shortsLockupViewModel, …) instead of fixed paths, so a moved
//!   shelf or a new wrapper doesn't break a screen;
//! - the streams come from several player clients tried in turn (clients.rs), the one that worked
//!   last goes first; their names and versions can be updated without a new build in
//!   ~/.config/tubectrl/innertube.json;
//! - when every client fails, an optional Piped or Invidious instance (fallback.rs) is asked.

pub mod channel;
pub mod clients;
pub mod comments;
pub mod dash;
pub mod fallback;
pub mod feed;
pub mod links;
pub mod models;
pub mod parse;
pub mod player;
pub mod playerjs;
pub mod sandbox;
pub mod playlist;
pub mod search;
pub mod shorts;
pub mod text;
pub mod watch;
pub mod paging;
pub mod me;
pub mod history;

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};

pub use clients::ClientSpec;

/// The browser we pretend to be for the web client and pictures.
pub const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";

/// An answer from YouTube we can show as is.
#[derive(Debug)]
#[allow(dead_code)]
pub struct YtError {
    pub message: String,
    /// The video can't be played at all (private, removed, age-restricted, …), not a client problem.
    pub final_answer: bool,
    /// YouTube wants a sign-in before it plays this here: its check against automated use (often a VPN's address).
    pub bot_check: bool,
}

impl std::fmt::Display for YtError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for YtError {}

pub fn fail<T>(message: impl Into<String>) -> anyhow::Result<T> {
    Err(YtError { message: message.into(), final_answer: false, bot_check: false }.into())
}

/// The one HTTP client (rustls, gzip, timeouts).
pub fn http() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder().referer(false)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .gzip(true)
            .user_agent(WEB_UA)
            .build()
            .expect("http client")
    })
}

/// The region for trending-like shelves (from the phone's locale, e.g. "BE"); "US" when unknown.
pub fn region() -> String {
    for name in gtk::glib::language_names() {
        let n = name.as_str();
        if let Some((_, rest)) = n.split_once('_') {
            let cc: String = rest.chars().take_while(|c| c.is_ascii_alphabetic()).collect();
            if cc.len() == 2 {
                return cc.to_uppercase();
            }
        }
    }
    "US".into()
}

static VISITOR: Mutex<Option<String>> = Mutex::new(None);

/// A visitor ID, like a browser that never signed in gets. Asked for once per start and never
/// saved, so it doesn't follow you around; without one YouTube answers "Sign in to confirm
/// you're not a bot".
pub async fn visitor_data() -> anyhow::Result<String> {
    let known = || VISITOR.lock().ok().and_then(|v| v.clone());
    if let Some(v) = known() {
        return Ok(v);
    }
    // One asks, the others wait for it (Home starts with half a dozen requests at once).
    static ASKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ASKING.lock().await;
    if let Some(v) = known() {
        return Ok(v);
    }
    let vd = new_visitor().await?;
    if let Ok(mut g) = VISITOR.lock() {
        *g = Some(vd.clone());
    }
    Ok(vd)
}

/// Asks YouTube for a visitor ID of its own, not kept here (each new list of Shorts takes one: with
/// the same one YouTube starts with the same Shorts).
pub async fn new_visitor() -> anyhow::Result<String> {
    let base = crate::hook!("TUBECTRL_INNERTUBE_BASE").ok().filter(|_| crate::test_mode() || cfg!(test)).unwrap_or_else(|| "https://www.youtube.com".into());
    let body = http()
        .get(format!("{base}/sw.js_data"))
        .header("Cookie", "SOCS=CAI; PREF=hl=en&tz=UTC")
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let json = body.trim_start_matches(")]}'").trim();
    let v: Value = serde_json::from_str(json)?;
    // [["yt.sw.adr", null, [[[lang, region, …, …, visitorData (index 13), …]]]]]
    let vd = v.pointer("/0/2/0/0/13").and_then(Value::as_str).map(str::to_string).or_else(|| find_visitor(&v));
    let Some(vd) = vd.filter(|s| s.len() > 10) else { return fail("YouTube didn't hand out a visitor ID") };
    Ok(vd)
}

/// Any string that looks like a visitor ID ("Cgt…"), wherever the answer put it.
fn find_visitor(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if s.starts_with("Cg") && s.len() > 40 && !s.contains(' ') => Some(s.clone()),
        Value::Array(a) => a.iter().find_map(find_visitor),
        Value::Object(o) => o.values().find_map(find_visitor),
        _ => None,
    }
}

#[cfg(test)]
pub fn set_visitor_for_tests(v: &str) {
    if let Ok(mut g) = VISITOR.lock() {
        *g = Some(v.to_string());
    }
}

/// Forgets the visitor ID (a new one is asked for next time: after a bot check, say).
pub fn reset_visitor() {
    if let Ok(mut g) = VISITOR.lock() {
        *g = None;
    }
}

/// POSTs `body` (plus the client context) to InnerTube's `endpoint` ("browse", "next", "search",
/// "player", "reel/reel_watch_sequence", …) as `client`.
pub async fn call(endpoint: &str, client: &ClientSpec, body: Value) -> anyhow::Result<Value> {
    call_as(endpoint, client, body, true).await
}

/// The watch page of the video you play (details, related videos, comments). It names that video,
/// so it only goes out with your account when you let YouTube see what you play ("Fetch videos
/// with my account" or history sync); otherwise without it, and your own rating isn't shown.
pub async fn watch(endpoint: &str, body: Value) -> anyhow::Result<Value> {
    let p = crate::data::prefs::read_fresh();
    call_as(endpoint, &clients::web(), body, p.account_fetch || p.sync_history).await
}

/// `with_account` false: without the sign-in, whatever the client.
pub async fn call_as(endpoint: &str, client: &ClientSpec, body: Value, with_account: bool) -> anyhow::Result<Value> {
    let vd = or_none(visitor_data().await)?;
    call_with(endpoint, client, body, with_account, &vd).await
}

/// Without a visitor ID a request still goes out, except when there is no connection: it would only
/// wait for the same answer.
fn or_none(vd: anyhow::Result<String>) -> anyhow::Result<String> {
    match vd {
        Err(e) if e.downcast_ref::<reqwest::Error>().is_some_and(reqwest::Error::is_connect) && !crate::test_mode_mocked() => Err(e),
        vd => Ok(vd.unwrap_or_default()),
    }
}

/// `call` as the visitor `vd` (none when empty).
async fn call_with(endpoint: &str, client: &ClientSpec, mut body: Value, with_account: bool, vd: &str) -> anyhow::Result<Value> {
    let mut ctx = client.context(&region());
    if !vd.is_empty() {
        ctx["client"]["visitorData"] = json!(vd);
    }
    body["context"] = ctx;
    // Tests point InnerTube at a local mock (a test instance or cargo test only).
    let base = crate::hook!("TUBECTRL_INNERTUBE_BASE").ok().filter(|_| crate::test_mode() || cfg!(test)).unwrap_or_else(|| format!("https://{}", client.host));
    let url = format!("{base}/youtubei/v1/{endpoint}?prettyPrint=false");
    let nr = crate::data::account::sign_in_nr();
    let auth = if with_account { crate::data::account::auth_headers(&client.key).await } else { vec![] };
    let signed = !auth.is_empty();
    let mut req = http()
        .post(&url)
        .header("Content-Type", "application/json")
        .header("User-Agent", &client.user_agent)
        .header("X-YouTube-Client-Name", client.id.to_string())
        .header("X-YouTube-Client-Version", &client.version)
        .header("Origin", format!("https://{}", client.host))
        .json(&body);
    if !auth.iter().any(|(k, _)| k == "Cookie") {
        req = req.header("Cookie", "SOCS=CAI; PREF=hl=en&tz=UTC");
    }
    for (k, v) in &auth {
        req = req.header(k.as_str(), v.as_str());
    }
    if !vd.is_empty() {
        req = req.header("X-Goog-Visitor-Id", vd);
    }
    let r = req.send().await?;
    let status = r.status();
    if signed {
        // YouTube rotates the session cookies now and then: keep the new ones.
        let set: Vec<String> = r.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok().map(str::to_string)).collect();
        if !set.is_empty() {
            let _ = tokio::task::spawn_blocking(move || crate::data::account::rotated(nr, &set)).await;
        }
    }
    let text = r.text().await?;
    if !status.is_success() {
        let msg = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.pointer("/error/message").and_then(Value::as_str).map(str::to_string)).unwrap_or_default();
        tracing::warn!("innertube {endpoint} ({}): HTTP {status} {msg}", client.key);
        return fail(format!("YouTube: HTTP {} {msg}", status.as_u16()).trim().to_string());
    }
    let v: Value = serde_json::from_str(&text)?;
    if signed {
        if let Some(ds) = v.pointer("/responseContext/mainAppWebResponseContext/datasyncId").and_then(Value::as_str) {
            let ds = ds.to_string();
            let _ = tokio::task::spawn_blocking(move || crate::data::account::saw_datasync(nr, &ds)).await;
        }
    }
    Ok(v)
}

/// `call` as the signed-in client (web with cookies or TV with a token).
pub async fn signed(endpoint: &str, body: Value) -> anyhow::Result<Value> {
    let known = crate::data::account::ended().await;
    let answer = if known { Ok(Value::Null) } else { call(endpoint, &clients::signed_in(), body).await };
    // (YouTube answers without the sign-in as if there were no account, and nothing said why it's all gone.)
    if known || crate::data::account::ended().await {
        let text = crate::i18n::t("YouTube no longer accepts the sign-in. Sign in again.");
        gtk::glib::MainContext::default().invoke(move || crate::ui::window::say_ended(text));
        return fail(text);
    }
    answer
}

/// `call` as the web client (search, channels, playlists, comments, related videos).
pub async fn web(endpoint: &str, body: Value) -> anyhow::Result<Value> {
    call(endpoint, &clients::web(), body).await
}

/// `web` as the visitor `vd` instead of the app's own.
pub async fn web_as(endpoint: &str, body: Value, vd: &str) -> anyhow::Result<Value> {
    call_with(endpoint, &clients::web(), body, true, vd).await
}

/// GETs `url` as text (RSS feeds, search suggestions, the APIs of SponsorBlock & co).
pub async fn get_text(url: &str) -> anyhow::Result<String> {
    let r = http().get(url).send().await?;
    let status = r.status();
    if !status.is_success() {
        return fail(format!("HTTP {}", status.as_u16()));
    }
    Ok(r.text().await?)
}

/// GETs `url` as JSON; 404 is Ok(None).
pub async fn get_json(url: &str) -> anyhow::Result<Option<Value>> {
    let r = http().get(url).header("Accept", "application/json").send().await?;
    if r.status().as_u16() == 404 {
        return Ok(None);
    }
    if !r.status().is_success() {
        return fail(format!("HTTP {}", r.status().as_u16()));
    }
    Ok(Some(r.json().await?))
}

/// Against the real YouTube, read only (public videos, no account): `cargo test -- --ignored`.
#[cfg(test)]
mod live_tests {
    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
    }

    #[test]
    #[ignore]
    fn related_metadata() {
        rt().block_on(async {
            let w = super::watch::info("aqz-KE-bpKQ").await.expect("next");
            println!("watch: views={:?} date={} likes={}", w.views, w.date, w.likes_text);
            for v in w.related.iter().take(6) {
                println!("related: '{}' channel='{}' views={:?} published='{}' short={}", v.title, v.channel, v.views, v.published, v.short);
            }
            let named = w.related.iter().filter(|v| !v.channel.is_empty() && v.views.is_some()).count();
            assert!(named * 2 > w.related.len(), "{named} of {} with channel and views", w.related.len());
        });
    }

    #[test]
    #[ignore]
    fn shorts_are_new_each_time() {
        rt().block_on(async {
            let a = super::shorts::fresh(Default::default(), vec![]).await.expect("shorts");
            let shown: Vec<String> = a.ids.iter().take(5).cloned().collect();
            let b = super::shorts::fresh(Default::default(), shown.clone()).await.expect("shorts again");
            println!("shorts: {} then {}, {} in both, more={}", a.ids.len(), b.ids.len(), b.ids.iter().filter(|i| a.ids.contains(i)).count(), b.next.is_some());
            assert!(a.ids[0] != b.ids[0] && b.ids.iter().take(3).all(|i| !shown.contains(i)));
        });
    }

    #[test]
    #[ignore]
    fn player_search_channel_playlist_comments() {
        rt().block_on(async {
            let s = super::player::streams("2Dnj9Dw-lX0").await.expect("streams");
            println!("source={} formats={} captions={} title={}", s.source, s.formats.len(), s.captions.len(), s.title);
            let c = super::dash::choose(&s, 1080, "h264", false, None);
            println!("video={:?} audio={:?}", c.video.as_ref().map(|v| (v.itag, v.height)), c.audio.as_ref().map(|a| a.itag));
            assert!(c.video.is_some() && c.audio.is_some());
            let (p, _) = super::search::search("linus tech tips", Default::default()).await.expect("search");
            println!("search: {} items, more={}", p.items.len(), p.continuation.is_some());
            assert!(p.items.len() > 5);
            let more = super::search::more(p.continuation.as_deref().unwrap()).await.expect("more");
            println!("search page 2: {}", more.items.len());
            let ch = super::channel::open("@LinusTechTips").await.expect("channel");
            println!("channel: {} {} {} tabs={:?} videos={}", ch.channel.name, ch.channel.handle, ch.channel.subscribers, ch.tabs.iter().map(|t| &t.0).collect::<Vec<_>>(), ch.first.items.len());
            assert!(!ch.first.items.is_empty());
            let shorts = super::channel::tab(&ch.channel.id, &ch.tabs.iter().find(|t| t.0 == "shorts").unwrap().1, &ch.channel).await.expect("shorts tab");
            println!("shorts tab: {}", shorts.items.len());
            let w = super::watch::info("2Dnj9Dw-lX0").await.expect("next");
            println!("watch: '{}' views={:?} likes={} chan={} chapters={} related={} comments={}", w.title, w.views, w.likes_text, w.channel, w.chapters.len(), w.related.len(), w.comments_token.is_some());
            assert!(!w.related.is_empty());
            let cp = super::comments::page(w.comments_token.as_deref().unwrap()).await.expect("comments");
            println!("comments: {} sort={} first={:?}", cp.comments.len(), cp.sort_tokens.len(), cp.comments.first().map(|c| (&c.author, &c.likes)));
            assert!(!cp.comments.is_empty());
            let pl = super::playlist::open("PLFgquLnL59alCl_2TQvOiD5Vgm1hCaGSI").await.expect("playlist");
            println!("playlist: '{}' {} {} items={}", pl.title, pl.channel, pl.count_text, pl.first.items.len());
            let sh = super::shorts::fresh(Default::default(), vec![]).await.expect("shorts");
            println!("shorts feed: {} next={}", sh.ids.len(), sh.next.is_some());
            let feed = super::feed::channel("UCXuqSBlHAE6Xw-yeJA0Tunw").await.expect("rss");
            println!("rss: {}", feed.len());
            let segs = crate::ext::sponsorblock::segments("2Dnj9Dw-lX0").await.expect("sb");
            println!("sponsorblock: {:?}", segs.iter().map(|s| (&s.category, s.start_ms)).collect::<Vec<_>>());
            assert!(segs.iter().any(|s| s.category == "sponsor"));
            let v = crate::ext::votes("2Dnj9Dw-lX0").await.expect("ryd");
            println!("ryd: {:?}", v);
            let sug = super::search::suggestions("linus te").await.expect("suggest");
            println!("suggestions: {sug:?}");
        });
    }
}
