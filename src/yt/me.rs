// SPDX-License-Identifier: GPL-3.0-only
//! Your YouTube account, when you signed in (data/account.rs): recommendations, the
//! subscriptions feed and list, history, Watch later, liked videos and your playlists, and the
//! actions: like, dislike, subscribe, add to playlists, and marking a video watched so it shows in
//! your history and resumes on your other devices. The same InnerTube calls youtube.com (or the
//! YouTube TV app, for a code sign-in) makes; never anything about ads.

use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::models::{Channel, Item, Page};
use super::parse::{find, find_all};
use super::text::{small_thumb, str_at, text};

/// The account's name, handle and picture.
pub async fn about() -> anyhow::Result<(String, String, Option<String>)> {
    let v = super::signed("account/account_menu", json!({})).await?;
    let h = find(&v, "activeAccountHeaderRenderer");
    let name = h.and_then(|h| h.get("accountName")).map(text).or_else(|| find(&v, "accountName").map(text)).unwrap_or_default();
    let handle = h.and_then(|h| h.get("channelHandle")).map(text).unwrap_or_default();
    let photo = h.and_then(|h| h.get("accountPhoto")).and_then(small_thumb);
    if name.is_empty() {
        return super::fail(crate::i18n::t("YouTube didn't accept the sign-in"));
    }
    Ok((name, handle, photo))
}

async fn browse(id: &str) -> anyhow::Result<Page> {
    let v = super::signed("browse", json!({ "browseId": id })).await?;
    if find(&v, "itemSectionRenderer").is_none() && find(&v, "richGridRenderer").is_none() && find(&v, "tvBrowseRenderer").is_none() && find(&v, "playlistVideoListRenderer").is_none() {
        // Signed out meanwhile (cookies revoked): say so.
        if find(&v, "signInPromoRenderer").is_some() || find(&v, "feedNudgeRenderer").is_some() && id != "FEwhat_to_watch" {
            return super::fail(crate::i18n::t("YouTube no longer accepts the sign-in. Sign in again."));
        }
    }
    Ok(super::parse::page(v.get("contents").unwrap_or(&v)))
}

/// More of any signed-in list.
pub async fn more(token: &str) -> anyhow::Result<Page> {
    let v = super::signed("browse", json!({ "continuation": token })).await?;
    Ok(super::parse::page(v.get("onResponseReceivedActions").or_else(|| v.get("continuationContents")).unwrap_or(&v)))
}

/// Recommendations (your home feed).
pub async fn home() -> anyhow::Result<Page> {
    browse("FEwhat_to_watch").await
}

/// The newest from your subscriptions.
pub async fn subscriptions_feed() -> anyhow::Result<Page> {
    browse("FEsubscriptions").await
}

pub async fn history() -> anyhow::Result<Page> {
    browse("FEhistory").await
}

/// Watch later ("WL") or liked videos ("LL"), or one of your playlists.
pub async fn playlist(id: &str) -> anyhow::Result<Page> {
    browse(&format!("VL{id}")).await
}

static SUBSCRIBED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

/// The channels you're subscribed to (all pages).
pub async fn channels() -> anyhow::Result<Vec<Channel>> {
    let mut page = browse("FEchannels").await?;
    let mut out: Vec<Channel> = vec![];
    for _ in 0..20 {
        out.extend(page.items.iter().filter_map(|i| if let Item::Channel(c) = i { Some(c.clone()) } else { None }));
        match page.continuation.take() {
            Some(t) => page = more(&t).await?,
            None => break,
        }
    }
    if let Ok(mut s) = SUBSCRIBED.lock() {
        *s = Some(out.iter().map(|c| c.id.clone()).collect());
    }
    Ok(out)
}

/// Whether you're subscribed (as far as the last list said; None when unknown).
pub fn is_subscribed(id: &str) -> Option<bool> {
    SUBSCRIBED.lock().ok().and_then(|s| s.as_ref().map(|s| s.contains(id)))
}

pub async fn subscribe(channel_id: &str, on: bool) -> anyhow::Result<()> {
    super::signed(if on { "subscription/subscribe" } else { "subscription/unsubscribe" }, json!({ "channelIds": [channel_id] })).await?;
    if let Ok(mut s) = SUBSCRIBED.lock() {
        let set = s.get_or_insert_with(HashSet::new);
        if on {
            set.insert(channel_id.to_string());
        } else {
            set.remove(channel_id);
        }
    }
    Ok(())
}

/// "like", "dislike" or "none".
pub async fn rate(video_id: &str, rating: &str) -> anyhow::Result<()> {
    let ep = match rating {
        "like" => "like/like",
        "dislike" => "like/dislike",
        _ => "like/removelike",
    };
    super::signed(ep, json!({ "target": { "videoId": video_id } })).await?;
    Ok(())
}

/// Your playlists, and whether `video_id` is in each.
pub async fn playlists_for(video_id: &str) -> anyhow::Result<Vec<(String, String, bool)>> {
    let v = super::signed("playlist/get_add_to_playlist", json!({ "videoIds": [video_id] })).await?;
    let mut opts = vec![];
    find_all(&v, "playlistAddToOptionRenderer", &mut opts);
    let mut out: Vec<(String, String, bool)> = opts.iter().filter_map(|o| Some((o.get("playlistId")?.as_str()?.to_string(), o.get("title").map(text).unwrap_or_default(), o.get("containsSelectedVideos").and_then(Value::as_str) == Some("ALL")))).collect();
    // Newer answers: list items with a toggle.
    if out.is_empty() {
        let mut items = vec![];
        find_all(&v, "listItemViewModel", &mut items);
        for i in items {
            let title = i.get("title").map(text).unwrap_or_default();
            if let Some(pid) = find(i, "playlistId").and_then(Value::as_str) {
                let on = find(i, "isToggled").and_then(Value::as_bool).unwrap_or(false);
                out.push((pid.to_string(), title, on));
            }
        }
    }
    Ok(out)
}

pub async fn add_to_playlist(playlist_id: &str, video_id: &str, add: bool) -> anyhow::Result<()> {
    let action = if add { json!({ "action": "ACTION_ADD_VIDEO", "addedVideoId": video_id }) } else { json!({ "action": "ACTION_REMOVE_VIDEO_BY_VIDEO_ID", "removedVideoId": video_id }) };
    let v = super::signed("browse/edit_playlist", json!({ "playlistId": playlist_id, "actions": [action] })).await?;
    if v.get("status").and_then(Value::as_str).is_some_and(|s| s != "STATUS_SUCCEEDED") {
        return super::fail(crate::i18n::t("YouTube didn't change the playlist"));
    }
    Ok(())
}

/// A new private playlist with `video_id` in it.
pub async fn create_playlist(title: &str, video_id: &str) -> anyhow::Result<String> {
    let v = super::signed("playlist/create", json!({ "title": title, "videoIds": [video_id], "privacyStatus": "PRIVATE" })).await?;
    Ok(v.get("playlistId").and_then(Value::as_str).unwrap_or("").to_string())
}

/// Your rating of a video on the watch page answer: "like", "dislike" or "none".
pub fn rating_in(next: &Value) -> String {
    match find(next, "likeStatus").and_then(Value::as_str) {
        Some("LIKE") => "like".into(),
        Some("DISLIKE") => "dislike".into(),
        _ => "none".into(),
    }
}

/// Marks a video watched up to `pos_s` (your history, and where it resumes on your other
/// devices): the player answer's playback tracking addresses, as youtube.com and yt-dlp's
/// --mark-watched use them.
pub async fn mark_watched(video_id: &str, pos_s: f64, len_s: f64) -> anyhow::Result<()> {
    let client = super::clients::signed_in();
    let v = super::player::ask(&client, video_id).await?;
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";
    let cpn: String = (0..16).map(|_| ALPHABET[(rand::random::<u8>() & 63) as usize] as char).collect();
    let auth = crate::data::account::auth_headers(&client.key).await;
    for (full, key) in [(false, "videostatsPlaybackUrl"), (true, "videostatsWatchtimeUrl")] {
        let Some(base) = str_at(&v, &format!("/playbackTracking/{key}/baseUrl")) else { continue };
        let mut u = url::Url::parse(base)?;
        let keep: Vec<(String, String)> = u.query_pairs().filter(|(k, _)| !["ver", "cpn", "cmt", "el", "st", "et"].contains(&k.as_ref())).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        {
            let mut q = u.query_pairs_mut();
            q.clear();
            for (k, v) in keep {
                q.append_pair(&k, &v);
            }
            q.append_pair("ver", "2");
            q.append_pair("cpn", &cpn);
            q.append_pair("cmt", &format!("{pos_s:.1}"));
            q.append_pair("el", "detailpage");
            if full {
                q.append_pair("st", "0");
                q.append_pair("et", &format!("{:.1}", pos_s.min(len_s)));
            }
        }
        let mut req = super::http().get(u.as_str());
        for (k, val) in &auth {
            req = req.header(k.as_str(), val.as_str());
        }
        let _ = req.send().await;
    }
    Ok(())
}

/// Your playlists (the Playlists page, or the library's shelf).
pub async fn playlists() -> anyhow::Result<Page> {
    let p = browse("FEplaylist_aggregation").await?;
    if p.items.iter().any(|i| matches!(i, Item::Playlist(_))) {
        return Ok(p);
    }
    let lib = browse("FElibrary").await?;
    Ok(Page { items: lib.items.into_iter().filter(|i| matches!(i, Item::Playlist(_))).collect(), continuation: None })
}

/// Signed-in calls against a local mock of InnerTube and Google's OAuth endpoints: the headers
/// (cookies, SAPISIDHASH, Bearer token), bodies and how the answers are read.
#[cfg(test)]
mod mock_tests {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    use crate::data::account::{self, Account};

    struct Req {
        path: String,
        headers: String,
        body: String,
    }

    fn serve(port_out: &mut u16) -> Arc<Mutex<Vec<Req>>> {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        *port_out = l.local_addr().unwrap().port();
        let port = *port_out;
        let log = Arc::new(Mutex::new(vec![]));
        let log2 = log.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = vec![];
                let mut tmp = [0u8; 8192];
                // Headers, then the body by Content-Length.
                loop {
                    let n = s.read(&mut tmp).unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&tmp[..n]);
                    let text = String::from_utf8_lossy(&buf).to_string();
                    if let Some(i) = text.find("\r\n\r\n") {
                        let len = text[..i].lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                        if buf.len() >= i + 4 + len {
                            break;
                        }
                    }
                }
                let text = String::from_utf8_lossy(&buf).to_string();
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let path = head.lines().next().unwrap_or("").split(' ').nth(1).unwrap_or("").to_string();
                let answer = if path.contains("account/account_menu") {
                    r#"{"actions":[{"openPopupAction":{"popup":{"multiPageMenuRenderer":{"header":{"activeAccountHeaderRenderer":{"accountName":{"simpleText":"Alex"},"channelHandle":{"simpleText":"@alex"},"accountPhoto":{"thumbnails":[{"url":"https://yt3.ggpht.com/x=s88","width":88}]}}}}}}}],"responseContext":{"mainAppWebResponseContext":{"datasyncId":"111||222","loggedOut":false}}}"#.to_string()
                } else if path.contains("/browse") && body.contains("FEsubscriptions") {
                    r#"{"contents":{"twoColumnBrowseResultsRenderer":{"tabs":[{"tabRenderer":{"content":{"richGridRenderer":{"contents":[{"richItemRenderer":{"content":{"lockupViewModel":{"contentId":"dQw4w9WgXcQ","contentType":"LOCKUP_CONTENT_TYPE_VIDEO","metadata":{"lockupMetadataViewModel":{"title":{"content":"A new video"},"metadata":{"contentMetadataViewModel":{"metadataRows":[{"metadataParts":[{"text":{"content":"Chan","commandRuns":[{"onTap":{"innertubeCommand":{"browseEndpoint":{"browseId":"UCaaaaaaaaaaaaaaaaaaaaaa"}}}}]}}]},{"metadataParts":[{"text":{"content":"12K views"}},{"text":{"content":"2 hours ago"}}]}]}}}},"contentImage":{"thumbnailViewModel":{"overlays":[{"thumbnailBottomOverlayViewModel":{"badges":[{"thumbnailBadgeViewModel":{"text":"10:05"}}]}}]}}}}}},{"continuationItemRenderer":{"continuationEndpoint":{"continuationCommand":{"token":"NEXT"}}}}]}}}}]}}}"#.to_string()
                } else if path.contains("/browse") && body.contains("FEchannels") {
                    r#"{"contents":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[{"channelRenderer":{"channelId":"UCaaaaaaaaaaaaaaaaaaaaaa","title":{"simpleText":"Chan"},"subscriberCountText":{"simpleText":"@chan"},"videoCountText":{"simpleText":"1M subscribers"}}}]}}]}}}"#.to_string()
                } else if path.contains("/browse") && body.contains("FEwhat_to_watch") {
                    // The TV client's shape (code sign-in).
                    r#"{"contents":{"tvBrowseRenderer":{"content":{"tvSurfaceContentRenderer":{"content":{"sectionListRenderer":{"contents":[{"shelfRenderer":{"content":{"horizontalListRenderer":{"items":[{"tileRenderer":{"contentType":"TILE_CONTENT_TYPE_VIDEO","onSelectCommand":{"watchEndpoint":{"videoId":"dQw4w9WgXcQ"}},"metadata":{"tileMetadataRenderer":{"title":{"simpleText":"TV tile"},"lines":[{"lineRenderer":{"items":[{"lineItemRenderer":{"text":{"simpleText":"Chan"}}}]}},{"lineRenderer":{"items":[{"lineItemRenderer":{"text":{"simpleText":"1.2M views"}}},{"lineItemRenderer":{"text":{"simpleText":"3 days ago"}}}]}}]}},"header":{"tileHeaderRenderer":{"thumbnailOverlays":[{"thumbnailOverlayTimeStatusRenderer":{"text":{"simpleText":"4:20"}}}]}}}}]}}}}]}}}}}}}"#.to_string()
                } else if path.contains("/player") {
                    format!(r#"{{"playabilityStatus":{{"status":"OK"}},"playbackTracking":{{"videostatsPlaybackUrl":{{"baseUrl":"http://127.0.0.1:{port}/api/stats/playback?docid=dQw4w9WgXcQ&len=212.0&ver=2"}},"videostatsWatchtimeUrl":{{"baseUrl":"http://127.0.0.1:{port}/api/stats/watchtime?docid=dQw4w9WgXcQ&len=212.0"}}}}}}"#)
                } else if path.contains("get_add_to_playlist") {
                    r#"{"contents":[{"addToPlaylistRenderer":{"playlists":[{"playlistAddToOptionRenderer":{"playlistId":"PLmine","title":{"simpleText":"Mine"},"containsSelectedVideos":"ALL"}}]}}]}"#.to_string()
                } else if path.contains("/device/code") {
                    r#"{"device_code":"DEV","user_code":"ABC-DEF-GHI","expires_in":1800,"interval":5,"verification_url":"https://www.google.com/device"}"#.to_string()
                } else if path.contains("/token") {
                    r#"{"access_token":"ya29.mock","expires_in":3600,"refresh_token":"1//refresh","token_type":"Bearer"}"#.to_string()
                } else if path.contains("edit_playlist") {
                    r#"{"status":"STATUS_SUCCEEDED"}"#.to_string()
                } else {
                    "{}".to_string()
                };
                log2.lock().unwrap().push(Req { path, headers: head.to_string(), body: body.to_string() });
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nSet-Cookie: SAPISID=rotated; Path=/; Secure\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", answer.len(), answer);
            }
        });
        log
    }

    #[test]
    #[cfg_attr(not(feature = "testhooks"), ignore = "needs the testhooks feature")]
    fn signed_in_calls() {
        let mut port = 0;
        let log = serve(&mut port);
        // SAFETY: the only test that sets these, before any request is made.
        unsafe {
            std::env::set_var("TUBECTRL_INNERTUBE_BASE", format!("http://127.0.0.1:{port}"));
            std::env::set_var("TUBECTRL_OAUTH_BASE", format!("http://127.0.0.1:{port}"));
        }
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            super::super::set_visitor_for_tests("CgtestVisitor");
            // Browser sign-in: cookies plus SAPISIDHASH on the web client.
            account::set(Account { kind: "cookies".into(), cookies: vec![("LOGIN_INFO".into(), "li".into()), ("SAPISID".into(), "sid1".into()), ("__Secure-3PAPISID".into(), "sid3".into())], ..Default::default() });
            let (name, handle, photo) = super::about().await.unwrap();
            assert_eq!((name.as_str(), handle.as_str()), ("Alex", "@alex"));
            assert!(photo.is_some());
            // The datasync ID's user part is kept for the hash, and the rotated cookie too.
            let a = account::current().unwrap();
            assert_eq!(a.user_session_id, "222");
            assert!(a.cookies.iter().any(|(n, v)| n == "SAPISID" && v == "rotated"));
            let feed = super::subscriptions_feed().await.unwrap();
            let v = feed.videos();
            assert_eq!(v[0].id, "dQw4w9WgXcQ");
            assert_eq!(v[0].duration_s, Some(605));
            assert_eq!(feed.continuation.as_deref(), Some("NEXT"));
            assert_eq!(super::channels().await.unwrap()[0].id, "UCaaaaaaaaaaaaaaaaaaaaaa");
            assert_eq!(super::is_subscribed("UCaaaaaaaaaaaaaaaaaaaaaa"), Some(true));
            super::rate("dQw4w9WgXcQ", "like").await.unwrap();
            super::subscribe("UCbbbbbbbbbbbbbbbbbbbbbb", true).await.unwrap();
            let pl = super::playlists_for("dQw4w9WgXcQ").await.unwrap();
            assert_eq!(pl, vec![("PLmine".to_string(), "Mine".to_string(), true)]);
            super::add_to_playlist("WL", "dQw4w9WgXcQ", true).await.unwrap();
            super::mark_watched("dQw4w9WgXcQ", 30.0, 212.0).await.unwrap();
            {
                let l = log.lock().unwrap();
                let like = l.iter().find(|r| r.path.contains("like/like")).unwrap();
                let h = like.headers.to_lowercase();
                assert!(h.contains("authorization: sapisidhash ") && h.contains("sapisid3phash"), "{h}");
                assert!(h.contains("_u"), "the user session part: {h}");
                assert!(h.contains("cookie: socs=cai; login_info=li"), "{h}");
                assert!(h.contains("x-origin: https://www.youtube.com") && h.contains("x-goog-authuser: 0"));
                assert!(like.body.contains(r#""videoId":"dQw4w9WgXcQ""#) && like.body.contains(r#""clientName":"WEB""#));
                assert!(l.iter().any(|r| r.path.contains("subscription/subscribe") && r.body.contains("UCbbbbbbbbbbbbbbbbbbbbbb")));
                assert!(l.iter().any(|r| r.path.contains("edit_playlist") && r.body.contains("ACTION_ADD_VIDEO") && r.body.contains(r#""playlistId":"WL""#)));
                let stats = l.iter().find(|r| r.path.starts_with("/api/stats/watchtime")).unwrap();
                assert!(stats.path.contains("cpn=") && stats.path.contains("el=detailpage") && stats.path.contains("cmt=30.0") && stats.path.contains("docid=dQw4w9WgXcQ"));
                assert!(stats.headers.to_lowercase().contains("authorization: sapisidhash"));
                // Never an ads call.
                assert!(!l.iter().any(|r| r.path.contains("ad") && r.path.contains("break")));
            }
            // Code sign-in: the TV client with a Bearer token.
            let code = account::device_code().await.unwrap();
            assert_eq!(code.user_code, "ABC-DEF-GHI");
            let a = account::poll_device(&code).await.unwrap().unwrap();
            assert_eq!(a.refresh_token, "1//refresh");
            account::set(a);
            assert_eq!(account::client_key(), "tv");
            let home = super::home().await.unwrap();
            let v = home.videos();
            assert_eq!((v[0].title.as_str(), v[0].channel.as_str(), v[0].duration_s, v[0].views), ("TV tile", "Chan", Some(260), Some(1_200_000)));
            let l = log.lock().unwrap();
            let tv = l.iter().rev().find(|r| r.body.contains("FEwhat_to_watch")).unwrap();
            assert!(tv.headers.to_lowercase().contains("authorization: bearer ya29.mock"));
            assert!(tv.body.contains(r#""clientName":"TVHTML5""#));
            assert!(!tv.headers.to_lowercase().contains("sapisidhash"));
            drop(l);
            account::sign_out();
            assert!(!account::signed_in());
        });
    }
}
