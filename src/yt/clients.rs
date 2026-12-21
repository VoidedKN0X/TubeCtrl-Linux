// SPDX-License-Identifier: GPL-3.0-only
//! The InnerTube clients TubeCtrl talks as. The web client browses (search, channels, comments);
//! the player clients hand out stream addresses that play without a "proof of origin" token and
//! without running YouTube's JavaScript. Which ones do changes every few months: the list follows
//! yt-dlp (2026.12), the client that worked last is tried first, and the list can be replaced
//! without a new build in ~/.config/tubectrl/innertube.json:
//!
//! ```json
//! { "web_version": "2.20260708.00.00",
//!   "player_clients": [ { "key": "visionos", "name": "VISIONOS", "version": "1.02", "id": 101,
//!                         "user_agent": "Mozilla/5.0 …", "extra": { "deviceMake": "Apple" } } ] }
//! ```

use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClientSpec {
    /// Our name for it ("visionos").
    pub key: String,
    /// InnerTube's clientName ("VISIONOS").
    pub name: String,
    pub version: String,
    /// X-YouTube-Client-Name.
    pub id: u32,
    pub user_agent: String,
    #[serde(default = "default_host")]
    pub host: String,
    /// More fields for context.client (device, OS).
    #[serde(default)]
    pub extra: serde_json::Map<String, Value>,
}

fn default_host() -> String {
    "www.youtube.com".into()
}

impl ClientSpec {
    pub fn context(&self, region: &str) -> Value {
        let mut c = json!({
            "clientName": self.name,
            "clientVersion": self.version,
            "hl": "en",
            "gl": region,
            "timeZone": "UTC",
            "utcOffsetMinutes": 0,
        });
        if !self.user_agent.is_empty() {
            c["userAgent"] = json!(self.user_agent);
        }
        for (k, v) in &self.extra {
            c[k] = v.clone();
        }
        json!({ "client": c })
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Overrides {
    web_version: Option<String>,
    player_clients: Vec<ClientSpec>,
    /// The client that takes an account (its addresses need the player code).
    account_client: Option<ClientSpec>,
}

fn overrides() -> Overrides {
    let p = crate::data::prefs::dir().join("innertube.json");
    std::fs::read(p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

fn spec(key: &str, name: &str, version: &str, id: u32, ua: &str, extra: Value) -> ClientSpec {
    ClientSpec { key: key.into(), name: name.into(), version: version.into(), id, user_agent: ua.into(), host: default_host(), extra: extra.as_object().cloned().unwrap_or_default() }
}

/// The desktop web client: search, browse, next (watch page, comments), reel.
pub fn web() -> ClientSpec {
    let version = overrides().web_version.unwrap_or_else(|| "2.20260708.00.00".into());
    spec("web", "WEB", &version, 1, super::WEB_UA, json!({ "platform": "DESKTOP" }))
}

/// The YouTube TV client (signed in with a TV code).
pub fn tv() -> ClientSpec {
    spec("tv", "TVHTML5", "7.20260707.07.00", 7, "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/25.lts.30.1034943-gold (unlike Gecko), Unknown_TV_Unknown_0/Unknown (Unknown, Unknown)", json!({}))
}

/// The client signed-in requests go through (web with cookies, TV with a token).
/// The client videos are fetched with when "Fetch videos with my account" is on: the one yt-dlp uses
/// with an account (2026.12: "tv_downgraded"). It takes the sign-in, asks for no proof-of-origin
/// token, and its stream addresses are unscrambled with YouTube's player code (playerjs.rs).
pub fn account() -> ClientSpec {
    overrides().account_client.unwrap_or_else(|| spec("tv_downgraded", "TVHTML5", "5.20260707", 7, "Mozilla/5.0 (ChromiumStylePlatform) Cobalt/Version", json!({})))
}

/// `Streams::source` of videos fetched with your account.
pub const ACCOUNT: &str = "account";

/// The User-Agent the streams of `source` are fetched with.
pub fn user_agent_of(source: &str) -> Option<String> {
    if source == ACCOUNT { Some(account().user_agent) } else { players().into_iter().find(|c| c.key == source).map(|c| c.user_agent) }
}

pub fn signed_in() -> ClientSpec {
    if crate::data::account::client_key() == "tv" { tv() } else { web() }
}

/// The built-in player clients, best first.
fn builtin_players() -> Vec<ClientSpec> {
    vec![
        // Every format up to 4K as plain addresses, no token, no JavaScript ("made for kids" videos excepted).
        spec(
            "visionos",
            "VISIONOS",
            "1.02",
            101,
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 15_7_3) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",
            json!({ "deviceMake": "Apple", "deviceModel": "RealityDevice17,1", "osName": "visionOS", "osVersion": "26.5.23O471" }),
        ),
        // H.264 and AAC up to 1080p.
        spec(
            "ios_producer",
            "IOS_PRODUCER",
            "0.147.945",
            92,
            "com.google.ios.youtubeproducer/0.147.945 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)",
            json!({ "deviceMake": "Apple", "deviceModel": "iPhone16,2", "osName": "iPhone", "osVersion": "18.3.2.22D82" }),
        ),
        // Every format; YouTube has been turning it away now and then since 2026.08.
        spec(
            "android_vr",
            "ANDROID_VR",
            "1.65.10",
            28,
            "com.google.android.apps.youtube.vr.oculus/1.65.10 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip",
            json!({ "deviceMake": "Oculus", "deviceModel": "Quest 3", "androidSdkVersion": 32, "osName": "Android", "osVersion": "12L" }),
        ),
    ]
}

/// Clients whose addresses YouTube refused while a video played: (video, client key).
static REFUSED: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

/// YouTube refused what `key` handed out for `video`: the other clients are asked first from now on.
pub fn refused(video: &str, key: &str) {
    if let Ok(mut r) = REFUSED.lock() {
        r.retain(|(v, k)| !(v == video && k == key));
        r.push((video.to_string(), key.to_string()));
        if r.len() > 50 {
            r.remove(0);
        }
    }
}

/// [players] for one video: the clients refused for it last, the longest ago first among them.
/// `key`'s addresses for `video` were refused while playing.
pub fn was_refused(video: &str, key: &str) -> bool {
    REFUSED.lock().map(|r| r.iter().any(|(v, k)| v == video && k == key)).unwrap_or(false)
}

pub fn players_for(video: &str) -> Vec<ClientSpec> {
    let refused: Vec<String> = REFUSED.lock().map(|r| r.iter().filter(|(v, _)| v == video).map(|(_, k)| k.clone()).collect()).unwrap_or_default();
    let mut list = players();
    list.sort_by_key(|c| refused.iter().position(|k| *k == c.key).map_or(0, |i| i + 1));
    list
}

static LAST_GOOD: Mutex<Option<String>> = Mutex::new(None);

/// The player clients to try, in order: the one that worked last first, then the rest. The
/// setting "Player client" (or TUBECTRL_PLAYER_CLIENTS=visionos,android_vr) pins the order.
pub fn players() -> Vec<ClientSpec> {
    let mut list = overrides().player_clients;
    if list.is_empty() {
        list = builtin_players();
    }
    let pinned: Vec<String> = crate::hook!("TUBECTRL_PLAYER_CLIENTS")
        .ok()
        .or_else(|| Some(crate::data::prefs::read_fresh().player_client).filter(|s| !s.is_empty() && s != "auto"))
        .map(|s| s.split(',').map(|x| x.trim().to_string()).collect())
        .unwrap_or_default();
    if !pinned.is_empty() {
        let mut out: Vec<ClientSpec> = pinned.iter().filter_map(|k| list.iter().find(|c| &c.key == k).cloned()).collect();
        for c in list {
            if !out.iter().any(|o| o.key == c.key) {
                out.push(c);
            }
        }
        return out;
    }
    if let Some(good) = LAST_GOOD.lock().ok().and_then(|g| g.clone()) {
        if let Some(i) = list.iter().position(|c| c.key == good) {
            let c = list.remove(i);
            list.insert(0, c);
        }
    }
    list
}

/// The keys of the built-in player clients (for the setting).
pub fn player_keys() -> Vec<String> {
    let o = overrides().player_clients;
    if o.is_empty() { builtin_players().into_iter().map(|c| c.key).collect() } else { o.into_iter().map(|c| c.key).collect() }
}

pub fn worked(key: &str) {
    if let Ok(mut g) = LAST_GOOD.lock() {
        *g = Some(key.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_client_is_asked_last_for_that_video() {
        let first = players()[0].key.clone();
        refused("testvideo01", &first);
        let order: Vec<String> = players_for("testvideo01").into_iter().map(|c| c.key).collect();
        assert_eq!(order.last(), Some(&first));
        assert_eq!(order.len(), players().len());
        // Refused next: the first one comes before it again.
        refused("testvideo01", &order[0]);
        assert_eq!(players_for("testvideo01").last().map(|c| c.key.clone()), Some(order[0].clone()));
        assert_eq!(players_for("othervideo1")[0].key, players()[0].key);
    }
}
