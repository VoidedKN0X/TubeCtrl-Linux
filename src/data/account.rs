// SPDX-License-Identifier: GPL-3.0-only
//! Signing in with your Google account, optional. Two ways, as other third-party YouTube apps do:
//! - **in a browser view** (Grayjay, LibreTube): Google's own sign-in page in an embedded WebKit
//!   view; once it lands on youtube.com, the YouTube session cookies are taken from that view and
//!   InnerTube requests are made with them plus the SAPISIDHASH Authorization header, exactly as
//!   youtube.com does in a browser (and as yt-dlp does with exported cookies);
//! - **with a code on another device**: the YouTube TV app's device sign-in (OAuth device flow):
//!   you enter a code at google.com/device; requests then carry the TV app's access token.
//!
//! The cookies or tokens are kept only in the keyring (signin_store.rs), in memory while TubeCtrl runs,
//! and are deleted by Sign out. With the app lock on they are sealed there, and read after the first
//! unlock; until then nobody is taken for signed in or out. TubeCtrl never asks for your password itself (Google's page
//! does), never sees it, and never requests ads: signed-in requests are the same browse, next,
//! like, subscription and playlist calls youtube.com makes; streams still come without ads.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::lock;
use super::signin_store::{self as store, Counts, Key};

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

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

// ---------- What the keyring has ----------

/// The account as this run knows it. "No account" is only ever what the keyring (or you) said: as
/// long as it hasn't answered, `known` is false, and nothing is shown as signed out, written or
/// deleted because of that.
struct Kept {
    account: Option<Account>,
    known: bool,
    /// The keyring is being asked since then.
    since: Option<Instant>,
    /// It didn't answer; asked again by [again].
    failed: bool,
    /// Somebody had to go on without knowing: they hear of it when the answer comes.
    missed: bool,
    /// Counts the changes made here, and up to which one the keyring has them.
    changes: u64,
    saved: u64,
    /// Counts sign-ins and sign-outs: an answer to a request of one before changes nothing.
    nr: u64,
    /// With the lock on: what seals the sign-in in the keyring.
    key: Option<Arc<Key>>,
    /// The item that doesn't count (signin_store.rs) is there too, or may be; deleted by [save].
    rest: bool,
    /// A sign-in is saved that can't be opened.
    damaged: bool,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { account: None, known: false, since: None, failed: false, missed: false, changes: 0, saved: 0, nr: 0, key: None, rest: false, damaged: false });
static ANSWERED: Condvar = Condvar::new();
/// One at a time reads, writes or deletes the sign-in in the keyring, each with the newest and as the lock is then.
static SAVING: Mutex<()> = Mutex::new(());

fn one_at_a_time() -> MutexGuard<'static, ()> {
    SAVING.lock().unwrap_or_else(|e| e.into_inner())
}

/// (Unit tests have no lock.)
fn lock_on() -> bool {
    !cfg!(test) && lock::enabled()
}

/// Locked, and not opened yet: the sign-in can't be read, and nothing is asked.
fn behind_lock() -> bool {
    lock_on() && !lock::is_open()
}

/// Test hook: TUBECTRL_TEST_DIE=<at> ends the app there, as if it was killed.
fn die(_at: &str) {
    #[cfg(feature = "testhooks")]
    if crate::test_mode() && crate::hook!("TUBECTRL_TEST_DIE").is_ok_and(|v| v == _at) {
        eprintln!("TEST dies: {_at}");
        std::process::exit(9);
    }
}

/// Nobody waits longer than this for the keyring (it may be asking for its password).
const PATIENCE: Duration = Duration::from_secs(2);

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Says what was last known of the sign-in, for the time the keyring doesn't answer: "in" or, when
/// signing out hasn't reached the keyring yet, "out". Never who.
fn note_path() -> std::path::PathBuf {
    super::library::data_dir().join("sign-in")
}

fn note(what: Option<&str>) {
    let p = note_path();
    if cfg!(test) || std::fs::read_to_string(&p).ok().as_deref() == what {
        return;
    }
    let _ = match what {
        Some(w) => super::guard::write_private(&p, w.as_bytes()),
        None => std::fs::remove_file(&p),
    };
}

fn noted(what: &str) -> bool {
    !cfg!(test) && std::fs::read_to_string(note_path()).is_ok_and(|n| n == what)
}

/// Asks the keyring for the account, on a thread, unless it is known, on its way or refused.
fn ask() -> MutexGuard<'static, Kept> {
    let mut k = kept();
    // (Unit tests never touch the keyring.)
    if cfg!(test) {
        k.known = true;
    }
    // Test builds only: TUBECTRL_TEST_ACCOUNT="NAME=value; …" signs a made-up account in (for a
    // local stand-in of YouTube), without the keyring. Release builds have no such hook.
    #[cfg(feature = "testhooks")]
    if crate::test_mode() && !k.known {
        if let Ok(c) = crate::hook!("TUBECTRL_TEST_ACCOUNT") {
            let cookies = c.split(';').filter_map(|p| p.trim().split_once('=').map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))).collect();
            k.account = Some(Account { kind: "cookies".into(), name: "Test account".into(), handle: "@test".into(), cookies, ..Default::default() });
            k.known = true;
        }
    }
    if !k.known && k.since.is_none() && !k.failed && !behind_lock() {
        k.since = Some(Instant::now());
        std::thread::spawn(fetch);
    }
    k
}

fn fetch() {
    let one = one_at_a_time();
    // Signed out in a run that couldn't reach the keyring any more: that still counts.
    let out = noted("out");
    let on = lock_on();
    let mut vault = lock::with_key(|k| *k);
    if on && vault.is_none() {
        // Locked again meanwhile: read after the unlock.
        kept().since = None;
        ANSWERED.notify_all();
        return;
    }
    let found = if out { None } else { Some(store::read(vault.as_ref().filter(|_| on), |t| parse(t).is_some())) };
    if let Some(v) = vault.as_mut() {
        super::guard::wipe(v);
    }
    let mut k = kept();
    k.since = None;
    if !k.known {
        match found {
            None => {
                k.known = true;
                k.changes += 1;
            }
            Some(f) if f.counts == Counts::Unknown => k.failed = true,
            Some(f) => {
                k.account = f.text.as_deref().and_then(parse);
                k.known = true;
                k.key = f.key.map(Arc::new);
                k.rest = f.rest;
                k.damaged = f.counts == Counts::Damaged;
                // From before the lock sealed it, or from before the lock: sealed below.
                if on && f.counts == Counts::Plain {
                    k.changes += 1;
                    k.rest = true;
                }
                if !k.damaged {
                    note(k.account.is_some().then_some("in"));
                }
            }
        }
    }
    let unsaved = k.known && (k.changes != k.saved || k.rest);
    let (late, account, known) = (k.missed, k.account.is_some(), k.known);
    // (Still unknown: whoever missed it keeps waiting.)
    k.missed = late && !known;
    drop(k);
    ANSWERED.notify_all();
    drop(one);
    if unsaved {
        save();
    }
    if late || !known {
        gtk::glib::MainContext::default().invoke(move || {
            if known && account {
                if let Some(w) = crate::ui::window::Window::current() {
                    w.account_arrived();
                }
            }
            super::library::tell();
            if !known {
                retry_later();
            }
        });
    }
}

/// Asks the keyring ahead of time (the start of the app), without waiting; after no answer, again.
pub fn again() {
    if cfg!(test) {
        return;
    }
    kept().failed = false;
    let k = ask();
    // A change the keyring didn't take before.
    if k.known && (k.saved != k.changes || k.rest) {
        std::thread::spawn(save);
    }
}

/// A keyring that didn't answer is asked again by itself: after 5 seconds, then ever less often, up
/// to every minute (and no further when nobody was signed in). It isn't made to ask for its
/// password each time: guard.rs.
pub(super) fn retry_later() {
    thread_local! {
        static WAIT: std::cell::Cell<u32> = const { std::cell::Cell::new(5) };
        static SET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    // Tests of "Try again" by hand: TUBECTRL_TEST_NO_RETRY=1.
    if crate::hook!("TUBECTRL_TEST_NO_RETRY").is_ok() {
        return;
    }
    let wait = WAIT.get();
    if SET.get() || (wait >= 60 && !noted("in") && !super::library::needs_key()) {
        return;
    }
    SET.set(true);
    WAIT.set((wait * 2).min(60));
    gtk::glib::timeout_add_seconds_local_once(wait, || {
        SET.set(false);
        super::library::try_again();
        again();
    });
}

/// Whether the keyring has yet to say who is signed in (you may well be).
pub fn unknown() -> bool {
    !ask().known
}

/// [unknown], and you were signed in the last time it did say.
pub fn waiting() -> bool {
    unknown() && !behind_lock() && noted("in")
}

/// A sign-in is saved, and it can't be opened (damaged): kept until you sign in again or out.
pub fn damaged() -> bool {
    ask().damaged
}

/// The signed-in account. None: not signed in, or [unknown].
pub fn current() -> Option<Account> {
    let mut k = ask();
    loop {
        if k.known {
            return k.account.clone();
        }
        if behind_lock() {
            return None;
        }
        let left = k.since.and_then(|s| PATIENCE.checked_sub(s.elapsed())).filter(|l| !l.is_zero());
        let Some(left) = left else {
            k.missed = true;
            return None;
        };
        k = ANSWERED.wait_timeout(k, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

pub fn signed_in() -> bool {
    current().is_some()
}

fn parse(text: &str) -> Option<Account> {
    serde_json::from_str::<Account>(text).ok().filter(|a| a.is_valid())
}

fn text_of(a: &Account) -> String {
    serde_json::to_string(a).unwrap_or_default()
}

/// Brings the keyring in line with what is known here (nothing, when nothing is). Blocks. False:
/// not done; [again] tries it once more (with the lock on also after the next unlock).
fn save() -> bool {
    let _one = one_at_a_time();
    save_now()
}

/// The same for whoever is the one at a time.
fn save_now() -> bool {
    let (account, n, nr, key, rest, written) = {
        let k = kept();
        if !k.known {
            return false;
        }
        (k.account.clone(), k.changes, k.nr, k.key.clone(), k.rest, k.saved == k.changes)
    };
    let Some(a) = account else {
        // (A damaged one stays: that is no change made here.)
        if written {
            return true;
        }
        let gone = store::delete_both();
        note((!gone).then_some("out"));
        if gone {
            let mut k = kept();
            k.saved = n;
            k.rest &= k.changes != n;
        }
        return gone;
    };
    // (Asked only now: the lock may have come on or gone off while others were saving.)
    let on = lock_on();
    // (With the lock on, only what was sealed is saved: before that the plain one is all there is.)
    let written = written && (!on || key.is_some());
    if !written {
        // (First: a new sign-in must never be taken for the one you signed out of.)
        note(Some("in"));
        let text = text_of(&a);
        match key {
            _ if !on => {
                if !store::put_plain(&text) {
                    return false;
                }
            }
            Some(k) => {
                if !store::put_locked(&text, &k) {
                    return false;
                }
            }
            None => {
                let new = lock::with_key(|v| {
                    let k = Key::new(v);
                    store::put_locked_checked(&text, &k, v).then_some(k)
                });
                // (None: locked now, so at the next unlock.)
                let Some(new) = new.flatten() else { return false };
                let mut k = kept();
                // (Never for another sign-in than the one it was made for.)
                if k.nr == nr {
                    k.key = Some(Arc::new(new));
                }
            }
        }
        kept().saved = n;
        die("sealed");
    }
    // What counts is saved: the other one goes.
    if (rest || !written) && kept().rest && (if on { store::delete_plain() } else { store::delete_locked() }) {
        let mut k = kept();
        k.rest &= k.changes != n;
    }
    true
}

/// Which sign-in this is, for [update_of].
pub fn sign_in_nr() -> u64 {
    kept().nr
}

/// Saves `a` in the keyring and uses it from now on.
pub fn set(a: Account) -> bool {
    {
        let mut k = kept();
        k.account = Some(a);
        k.known = true;
        k.changes += 1;
        k.nr += 1;
        // (A new sign-in gets a new key.)
        k.key = None;
        k.rest = true;
        k.damaged = false;
    }
    super::guard::ask_again();
    save()
}

/// Updates the account in memory and in the keyring (the name).
pub fn update(f: impl FnOnce(&mut Account)) {
    update_of(sign_in_nr(), f);
}

/// The same for the answer to a request made with sign-in `nr` (rotated cookies, a new token): nothing
/// when that one was signed out meanwhile.
fn update_of(nr: u64, f: impl FnOnce(&mut Account)) {
    {
        let mut k = ask();
        if k.nr != nr {
            return;
        }
        // On the newest, and all of it under one lock: two answers at once each keep their cookies.
        let Some(a) = k.account.as_mut() else { return };
        let before = a.clone();
        f(a);
        if *a == before {
            return;
        }
        k.changes += 1;
    }
    save();
}

/// The keyring has said who is signed in (waits a moment for it).
fn known_now() -> bool {
    current().is_some() || !unknown()
}

/// Turns the app lock on with `pin`, and locks the sign-in with it. False: the lock is off as before. Slow; blocks.
pub fn turn_on(pin: &str) -> bool {
    if !known_now() {
        return false;
    }
    let _one = one_at_a_time();
    let signed_in = kept().account.is_some();
    // One left from an earlier lock (its key is gone).
    if signed_in && !store::delete_locked() {
        return false;
    }
    if !lock::set_up(pin) {
        return false;
    }
    die("on");
    let at = lock::locks();
    {
        let mut k = kept();
        k.key = None;
        // (Locked already: sealed at the unlock.)
        if k.account.is_none() || behind_lock() {
            k.changes += k.account.is_some() as u64;
            k.rest |= k.account.is_some();
            return true;
        }
        k.changes += 1;
        k.rest = true;
    }
    // Couldn't be sealed: the lock goes again, unless the keyring may hold the sign-in sealed with it.
    // Then it stays, with this PIN, and [again] goes on with it. So it does when the app locked meanwhile.
    save_now() || !(store::no_locked() && lock::disable_since(at))
}

/// Turns the app lock off when the app was locked `at` times, and puts the sign-in back as it was without
/// a lock. False: the lock is still on, and the sign-in is locked. Blocks.
pub fn turn_off(at: u32) -> bool {
    if !known_now() {
        return false;
    }
    let _one = one_at_a_time();
    let (account, n, sealed) = {
        let k = kept();
        (k.account.clone(), k.changes, k.key.is_some())
    };
    let ready = account.as_ref().is_none_or(|a| store::put_plain_checked(&text_of(a)));
    die("opened");
    if !ready || !lock::disable_since(at) {
        if account.is_some() {
            // (Never the only one: without a key there is no locked one yet.)
            kept().rest = !(sealed && store::delete_plain());
        }
        return false;
    }
    die("off");
    let mut k = kept();
    k.key = None;
    if account.is_some() {
        k.saved = n;
        k.rest = true;
        drop(k);
        if store::delete_locked() {
            kept().rest = false;
        }
    }
    true
}

/// Signs out: forgets the cookies or tokens here and in the keyring (and asks Google to revoke a
/// TV token). When the keyring doesn't answer now, it's deleted there as soon as it does.
pub fn sign_out() {
    let a = {
        let mut k = kept();
        k.known = true;
        k.changes += 1;
        k.nr += 1;
        k.key = None;
        k.damaged = false;
        k.account.take()
    };
    note(Some("out"));
    super::guard::ask_again();
    if cfg!(test) {
        save();
    } else {
        std::thread::spawn(save);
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
pub fn rotated(nr: u64, set_cookies: &[String]) {
    if set_cookies.is_empty() {
        return;
    }
    update_of(nr, |a| {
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
pub fn saw_datasync(nr: u64, id: &str) {
    let user = id.split("||").nth(1).unwrap_or("").to_string();
    if user.is_empty() {
        return;
    }
    if current().is_some_and(|a| a.kind == "cookies" && a.user_session_id != user) {
        update_of(nr, |a| a.user_session_id = user);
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

/// The refresh token Google said is over ("invalid_grant"): it never works again, so it isn't sent again.
static OVER: tokio::sync::Mutex<String> = tokio::sync::Mutex::const_new(String::new());

/// Google ended the sign-in made with a code, as far as was found out. It stays saved until you sign in or out.
pub async fn ended() -> bool {
    let over = OVER.lock().await;
    !over.is_empty() && current().is_some_and(|a| a.kind == "oauth" && a.refresh_token == *over)
}

/// A valid TV access token (refreshed when it ran out).
pub async fn access_token() -> Option<String> {
    let good = |a: &Account| !a.access_token.is_empty() && now() < a.expires_at;
    let a = current().filter(|a| a.kind == "oauth")?;
    if good(&a) {
        return Some(a.access_token);
    }
    // (Several requests at once: one asks for a new token, the others wait for it.)
    let mut over = OVER.lock().await;
    let nr = sign_in_nr();
    let a = current().filter(|a| a.kind == "oauth")?;
    if good(&a) {
        return Some(a.access_token);
    }
    if a.refresh_token.is_empty() || *over == a.refresh_token {
        return None;
    }
    let r = crate::yt::http()
        .post(format!("{}/token", oauth_base()))
        .form(&[("client_id", TV_CLIENT_ID), ("client_secret", TV_CLIENT_SECRET), ("refresh_token", a.refresh_token.as_str()), ("grant_type", "refresh_token")])
        .send()
        .await
        .ok()?;
    let v: serde_json::Value = r.json().await.ok()?;
    if v.get("error").and_then(|x| x.as_str()) == Some("invalid_grant") {
        *over = a.refresh_token;
        return None;
    }
    let token = v.get("access_token").and_then(|x| x.as_str())?.to_string();
    let exp = now() + v.get("expires_in").and_then(|x| x.as_i64()).unwrap_or(3600) - 60;
    let t2 = token.clone();
    // Saved from the main thread side too: the keyring call blocks, so off the async thread.
    let _ = tokio::task::spawn_blocking(move || update_of(nr, |a| {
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
