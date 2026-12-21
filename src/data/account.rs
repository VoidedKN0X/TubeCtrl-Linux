// SPDX-License-Identifier: GPL-3.0-only
//! Signing in with your Google account, optional. Two ways, as other third-party YouTube apps do:
//! - **in a browser view** (Grayjay, LibreTube): Google's own sign-in page in an embedded WebKit
//!   view; once it lands on youtube.com, the YouTube session cookies are taken from that view and
//!   InnerTube requests are made with them plus the SAPISIDHASH Authorization header, exactly as
//!   youtube.com does in a browser (and as yt-dlp does with exported cookies);
//! - **with a code on another device**: the YouTube TV app's device sign-in (OAuth device flow):
//!   you enter a code at google.com/device; requests then carry the TV app's access token.
//!
//! The cookies or tokens are kept only in the keyring (keys.rs), in memory while TubeCtrl runs,
//! and are deleted by Sign out. TubeCtrl never asks for your password itself (Google's page
//! does), never sees it, and never requests ads: signed-in requests are the same browse, next,
//! like, subscription and playlist calls youtube.com makes; streams still come without ads.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::keys;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Account {
    /// "cookies" (browser sign-in) or "oauth" (TV code sign-in).
    pub kind: String,
    pub name: String,
    pub handle: String,
    pub avatar: Option<String>,
    /// The youtube.com cookies as name → value (browser sign-in).
    pub cookies: Vec<(String, String)>,
    /// The session ID part of DATASYNC_ID ("delegated||user"), for the hash's "u" part.
    pub user_session_id: String,
    // TV code sign-in.
    pub access_token: String,
    pub refresh_token: String,
    /// When the access token runs out (Unix seconds).
    pub expires_at: i64,
}

static CURRENT: Mutex<Option<Account>> = Mutex::new(None);
static LOADED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// The signed-in account (read from the keyring the first time).
pub fn current() -> Option<Account> {
    // Test builds only: TUBECTRL_TEST_ACCOUNT="NAME=value; …" signs a made-up account in (for a
    // local stand-in of YouTube), without the keyring. Release builds have no such hook.
    #[cfg(feature = "testhooks")]
    if crate::test_mode() && !LOADED.load(std::sync::atomic::Ordering::SeqCst) {
        if let Ok(c) = crate::hook!("TUBECTRL_TEST_ACCOUNT") {
            let cookies = c.split(';').filter_map(|p| p.trim().split_once('=').map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))).collect();
            LOADED.store(true, std::sync::atomic::Ordering::SeqCst);
            if let Ok(mut cur) = CURRENT.lock() {
                *cur = Some(Account { kind: "cookies".into(), name: "Test account".into(), handle: "@test".into(), cookies, ..Default::default() });
            }
        }
    }
    // (Unit tests never touch the keyring.)
    if !cfg!(test) && !LOADED.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let a = keys::get_text(keys::ACCOUNT).and_then(|t| serde_json::from_str::<Account>(&t).ok()).filter(|a| a.is_valid());
        if let Ok(mut c) = CURRENT.lock() {
            *c = a;
        }
    }
    CURRENT.lock().ok().and_then(|c| c.clone())
}

pub fn signed_in() -> bool {
    current().is_some()
}

/// Saves `a` in the keyring and uses it from now on.
pub fn set(a: Account) -> bool {
    let ok = cfg!(test) || keys::put_text(keys::ACCOUNT, serde_json::to_string(&a).unwrap_or_default());
    LOADED.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut c) = CURRENT.lock() {
        *c = Some(a);
    }
    ok
}

/// Updates the account in memory and in the keyring (rotated cookies, a new token, the name).
pub fn update(f: impl FnOnce(&mut Account)) {
    let Some(mut a) = current() else { return };
    f(&mut a);
    set(a);
}

/// Signs out: forgets the cookies or tokens here and in the keyring (and asks Google to revoke a
/// TV token).
pub fn sign_out() {
    let a = current();
    keys::delete(keys::ACCOUNT);
    if let Ok(mut c) = CURRENT.lock() {
        *c = None;
    }
    if let Some(a) = a.filter(|a| a.kind == "oauth" && !a.refresh_token.is_empty()) {
        crate::rt::rt().spawn(async move {
            let _ = crate::yt::http().post("https://oauth2.googleapis.com/revoke").form(&[("token", a.refresh_token.as_str())]).send().await;
        });
    }
}

impl Account {
    fn cookie(&self, name: &str) -> Option<&str> {
        self.cookies.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn is_valid(&self) -> bool {
        match self.kind.as_str() {
            "cookies" => self.cookie("LOGIN_INFO").is_some() && (self.cookie("SAPISID").is_some() || self.cookie("__Secure-3PAPISID").is_some() || self.cookie("__Secure-1PAPISID").is_some()),
            "oauth" => !self.refresh_token.is_empty(),
            _ => false,
        }
    }

    /// The Cookie header for youtube.com.
    pub fn cookie_header(&self) -> String {
        self.cookies.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; ")
    }

    /// The Authorization header for youtube.com's InnerTube (cookie sign-in), as youtube.com and
    /// yt-dlp make it: one hash per SAPISID cookie (SAPISIDHASH, SAPISID1PHASH, SAPISID3PHASH).
    pub fn sapisid_authorization(&self, origin: &str, timestamp: i64) -> Option<String> {
        let sapisid = self.cookie("SAPISID").or(self.cookie("__Secure-3PAPISID"));
        let p1 = self.cookie("__Secure-1PAPISID");
        let p3 = self.cookie("__Secure-3PAPISID");
        let parts: Vec<String> = [("SAPISIDHASH", sapisid), ("SAPISID1PHASH", p1), ("SAPISID3PHASH", p3)]
            .into_iter()
            .filter_map(|(scheme, sid)| sid.map(|sid| make_sid_authorization(scheme, sid, origin, &self.user_session_id, timestamp)))
            .collect();
        if parts.is_empty() { None } else { Some(parts.join(" ")) }
    }
}

/// One "SCHEME timestamp_sha1(...)[_u]" part (yt-dlp's _make_sid_authorization).
pub fn make_sid_authorization(scheme: &str, sid: &str, origin: &str, user_session_id: &str, timestamp: i64) -> String {
    use sha1::Digest;
    let mut hash_parts: Vec<String> = vec![];
    if !user_session_id.is_empty() {
        hash_parts.push(user_session_id.to_string());
    }
    hash_parts.push(timestamp.to_string());
    hash_parts.push(sid.to_string());
    hash_parts.push(origin.to_string());
    let hash = hex::encode(sha1::Sha1::digest(hash_parts.join(" ").as_bytes()));
    let mut parts = vec![timestamp.to_string(), hash];
    if !user_session_id.is_empty() {
        parts.push("u".to_string());
    }
    format!("{scheme} {}", parts.join("_"))
}

/// Headers that sign an InnerTube request in, for the client `client_key` ("web" with cookies,
/// "tv" with a token). Empty when not signed in, or when that client can't carry this sign-in.
pub async fn auth_headers(client_key: &str) -> Vec<(String, String)> {
    let Some(a) = current() else { return vec![] };
    match a.kind.as_str() {
        // The TV client that fetches videos with your account lives on www.youtube.com too: the same cookies and hash.
        "cookies" if client_key == "web" || client_key == "tv_downgraded" => {
            let mut h = vec![("Cookie".to_string(), format!("SOCS=CAI; {}", a.cookie_header()))];
            if let Some(auth) = a.sapisid_authorization("https://www.youtube.com", now()) {
                h.push(("Authorization".into(), auth));
                h.push(("X-Origin".into(), "https://www.youtube.com".into()));
                h.push(("X-Goog-AuthUser".into(), "0".into()));
                h.push(("X-Youtube-Bootstrap-Logged-In".into(), "true".into()));
            }
            h
        }
        "oauth" if client_key == "tv" || client_key == "tv_downgraded" => match access_token().await {
            Some(t) => vec![("Authorization".into(), format!("Bearer {t}"))],
            None => vec![],
        },
        _ => vec![],
    }
}

/// The InnerTube client signed-in requests use: the web client with cookies, the TV client with
/// a TV token.
pub fn client_key() -> &'static str {
    match current().map(|a| a.kind) {
        Some(k) if k == "oauth" => "tv",
        _ => "web",
    }
}

/// Keeps cookies YouTube rotated (Set-Cookie on a signed-in answer).
pub fn rotated(set_cookies: &[String]) {
    if set_cookies.is_empty() {
        return;
    }
    update(|a| {
        if a.kind != "cookies" {
            return;
        }
        for sc in set_cookies {
            let first = sc.split(';').next().unwrap_or("");
            if let Some((n, v)) = first.split_once('=') {
                let (n, v) = (n.trim().to_string(), v.trim().to_string());
                if v.is_empty() || sc.to_lowercase().contains("max-age=0") || sc.contains("1970") {
                    continue;
                }
                match a.cookies.iter_mut().find(|(x, _)| *x == n) {
                    Some(c) => c.1 = v,
                    None => a.cookies.push((n, v)),
                }
            }
        }
    });
}

/// Remembers the session ID from a signed-in answer's DATASYNC_ID ("delegated||user").
pub fn saw_datasync(id: &str) {
    let user = id.split("||").nth(1).unwrap_or("").to_string();
    if user.is_empty() {
        return;
    }
    if current().is_some_and(|a| a.kind == "cookies" && a.user_session_id != user) {
        update(|a| a.user_session_id = user);
    }
}

// ---------------------------------------------------------------- TV code sign-in (OAuth device flow)

/// The YouTube TV app's client (as yt-dlp used it until Google started refusing it for some
/// accounts in late 2024; it still hands out codes).
pub const TV_CLIENT_ID: &str = "861556708454-d6dlm3lh05idd8npek18k6be8ba3oc68.apps.googleusercontent.com";
const TV_CLIENT_SECRET: &str = "SboVhoG9s0rNafixCSGGKXAT";
const TV_SCOPE: &str = "http://gdata.youtube.com https://www.googleapis.com/auth/youtube";

#[derive(Clone, Debug, Default)]
pub struct DeviceCode {
    pub device_code: String,
    pub user_code: String,
    pub verification_url: String,
    pub interval: u64,
    pub expires_in: i64,
}

fn oauth_base() -> String {
    crate::hook!("TUBECTRL_OAUTH_BASE").ok().filter(|_| crate::test_mode() || cfg!(test)).unwrap_or_else(|| "https://oauth2.googleapis.com".into())
}

/// Asks Google for a sign-in code to enter on another device.
pub async fn device_code() -> anyhow::Result<DeviceCode> {
    let id = format!("{:032x}", rand::random::<u128>());
    let v: serde_json::Value = crate::yt::http()
        .post(format!("{}/device/code", oauth_base()))
        .form(&[("client_id", TV_CLIENT_ID), ("scope", TV_SCOPE), ("device_id", id.as_str()), ("device_model", "ytlr::")])
        .send()
        .await?
        .json()
        .await?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    if s("device_code").is_empty() {
        anyhow::bail!("{}", v.get("error_description").and_then(|x| x.as_str()).unwrap_or("Google gave no sign-in code"));
    }
    Ok(DeviceCode { device_code: s("device_code"), user_code: s("user_code"), verification_url: s("verification_url"), interval: v.get("interval").and_then(|x| x.as_u64()).unwrap_or(5), expires_in: v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(1800) })
}

/// Ok(Some) once you've entered the code and allowed it, Ok(None) while still waiting.
pub async fn poll_device(code: &DeviceCode) -> anyhow::Result<Option<Account>> {
    let v: serde_json::Value = crate::yt::http()
        .post(format!("{}/token", oauth_base()))
        .form(&[("client_id", TV_CLIENT_ID), ("client_secret", TV_CLIENT_SECRET), ("code", code.device_code.as_str()), ("grant_type", "http://oauth.net/grant_type/device/1.0")])
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = v.get("error").and_then(|x| x.as_str()) {
        return match e {
            "authorization_pending" | "slow_down" => Ok(None),
            "expired_token" => anyhow::bail!("{}", crate::i18n::t("The code expired. Start again.")),
            "access_denied" => anyhow::bail!("{}", crate::i18n::t("Sign-in was refused")),
            other => anyhow::bail!("{other}"),
        };
    }
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Ok(Some(Account { kind: "oauth".into(), access_token: s("access_token"), refresh_token: s("refresh_token"), expires_at: now() + v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(3600) - 60, ..Default::default() }))
}

/// A valid TV access token (refreshed when it ran out).
pub async fn access_token() -> Option<String> {
    let a = current()?;
    if a.kind != "oauth" {
        return None;
    }
    if !a.access_token.is_empty() && now() < a.expires_at {
        return Some(a.access_token);
    }
    let r = crate::yt::http()
        .post(format!("{}/token", oauth_base()))
        .form(&[("client_id", TV_CLIENT_ID), ("client_secret", TV_CLIENT_SECRET), ("refresh_token", a.refresh_token.as_str()), ("grant_type", "refresh_token")])
        .send()
        .await
        .ok()?;
    let v: serde_json::Value = r.json().await.ok()?;
    let token = v.get("access_token").and_then(|x| x.as_str())?.to_string();
    let exp = now() + v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(3600) - 60;
    let t2 = token.clone();
    // Saved from the main thread side too: the keyring call blocks, so off the async thread.
    let _ = tokio::task::spawn_blocking(move || update(|a| {
        a.access_token = t2;
        a.expires_at = exp;
    }))
    .await;
    Some(token)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sapisid_hash_matches_yt_dlp() {
        // Reference values from yt-dlp's _make_sid_authorization (hashlib.sha1 of the same parts).
        assert_eq!(make_sid_authorization("SAPISIDHASH", "abc123", "https://www.youtube.com", "", 1700000000), "SAPISIDHASH 1700000000_9e5071f149fc514366f78b22d1a169786d40ed32");
        assert_eq!(make_sid_authorization("SAPISIDHASH", "abc123", "https://www.youtube.com", "uid42", 1700000000), "SAPISIDHASH 1700000000_9b2356ebe5e5e19a1846c0641ebf9a239f99de2b_u");
        let a = Account { kind: "cookies".into(), cookies: vec![("LOGIN_INFO".into(), "x".into()), ("SAPISID".into(), "abc123".into()), ("__Secure-3PAPISID".into(), "abc123".into())], ..Default::default() };
        assert!(a.is_valid());
        let h = a.sapisid_authorization("https://www.youtube.com", 1700000000).unwrap();
        assert_eq!(h, "SAPISIDHASH 1700000000_9e5071f149fc514366f78b22d1a169786d40ed32 SAPISID3PHASH 1700000000_9e5071f149fc514366f78b22d1a169786d40ed32");
        assert_eq!(a.cookie_header(), "LOGIN_INFO=x; SAPISID=abc123; __Secure-3PAPISID=abc123");
        // Without LOGIN_INFO it isn't a sign-in (yt-dlp's _has_auth_cookies).
        let b = Account { kind: "cookies".into(), cookies: vec![("SAPISID".into(), "abc".into())], ..Default::default() };
        assert!(!b.is_valid());
    }
}
