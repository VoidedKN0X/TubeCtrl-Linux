// SPDX-License-Identifier: GPL-3.0-only
//! Signing in through your own web browser: you sign in to Google there (Google lets a normal
//! browser in; it refuses embedded views with "This browser or app may not be secure"), then
//! TubeCtrl copies the youtube.com session cookies from that browser's profile, the way yt-dlp's
//! `--cookies-from-browser` does:
//! - **Firefox family** (Firefox, Firefox ESR, LibreWolf, Floorp, Waterfox, Zen): profiles.ini (the
//!   [Install…] section's default profile first), then cookies.sqlite and its write-ahead log
//!   (cookies.sqlite-wal: the newest cookies are only there while the browser runs);
//! - **Chromium family** (Chromium, Chrome, Brave, Vivaldi, Edge): the profile's "Cookies" database;
//!   values are AES-128-CBC encrypted ("v10" with the fixed key Chromium uses without a keyring,
//!   "v11" with the "… Safe Storage" password from the Secret Service, gnome-keyring), and since
//!   Chromium 130 start with a SHA-256 of the host, which is dropped.
//!
//! The database files are copied into a private temporary folder (the browser keeps them locked),
//! read there and deleted at once; only rows for youtube.com hosts are read, not partitioned
//! (third-party) ones; nothing else in the profile is opened. Some browsers (LibreWolf) delete
//! cookies when they close, so this runs while the browser is open: the sign-in screen checks every
//! 2 s. TubeCtrl keeps its own copy in the keyring afterwards (account.rs) and follows YouTube's
//! cookie rotation itself.

use std::path::{Path, PathBuf};

use gtk::gio;
use gtk::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Family {
    Firefox,
    Chromium,
}

/// A browser TubeCtrl can take the sign-in from.
#[derive(Clone, Debug)]
pub struct Browser {
    /// Its desktop entry ("librewolf.desktop").
    pub id: String,
    /// Its name as the desktop entry says it.
    pub name: String,
    pub family: Family,
    /// Firefox: folders with profiles.ini. Chromium: user-data folders (with Default/, Profile 1/…).
    pub dirs: Vec<PathBuf>,
    /// Chromium: the keyring item's label is "<this> Safe Storage" (yt-dlp's names on Linux).
    pub keyring_name: &'static str,
}

/// What a desktop entry ID is, as a supported browser: (family, folders, keyring name).
fn known(id: &str) -> Option<(Family, Vec<PathBuf>, &'static str)> {
    let home = gtk::glib::home_dir();
    let config = gtk::glib::user_config_dir();
    let flat = |app: &str, rest: &str| home.join(".var/app").join(app).join(rest);
    let id = id.trim_end_matches(".desktop").to_lowercase();
    let ff = |v: Vec<PathBuf>| Some((Family::Firefox, v, ""));
    let cr = |v: Vec<PathBuf>, k: &'static str| Some((Family::Chromium, v, k));
    match id.as_str() {
        "firefox" | "firefox-esr" | "org.mozilla.firefox" | "firefox_firefox" => ff(vec![config.join("mozilla/firefox"), home.join(".mozilla/firefox"), flat("org.mozilla.firefox", ".mozilla/firefox"), flat("org.mozilla.firefox", "config/mozilla/firefox"), home.join("snap/firefox/common/.mozilla/firefox")]),
        "librewolf" | "io.gitlab.librewolf-community" => ff(vec![config.join("librewolf/librewolf"), home.join(".librewolf"), flat("io.gitlab.librewolf-community", ".librewolf"), flat("io.gitlab.librewolf-community", "config/librewolf/librewolf")]),
        "floorp" | "one.ablaze.floorp" => ff(vec![config.join("floorp"), home.join(".floorp"), flat("one.ablaze.floorp", ".floorp")]),
        "waterfox" | "net.waterfox.waterfox" => ff(vec![config.join("waterfox"), home.join(".waterfox"), flat("net.waterfox.waterfox", ".waterfox")]),
        "zen" | "zen-browser" | "app.zen_browser.zen" => ff(vec![config.join("zen"), home.join(".zen"), flat("app.zen_browser.zen", ".zen")]),
        "chromium" | "chromium-browser" | "org.chromium.chromium" => cr(vec![config.join("chromium"), flat("org.chromium.Chromium", "config/chromium")], "Chromium"),
        "google-chrome" | "google-chrome-stable" | "com.google.chrome" => cr(vec![config.join("google-chrome"), flat("com.google.Chrome", "config/google-chrome")], "Chrome"),
        "brave-browser" | "brave" | "com.brave.browser" => cr(vec![config.join("BraveSoftware/Brave-Browser"), flat("com.brave.Browser", "config/BraveSoftware/Brave-Browser")], "Brave"),
        "vivaldi" | "vivaldi-stable" | "com.vivaldi.vivaldi" => cr(vec![config.join("vivaldi"), flat("com.vivaldi.Vivaldi", "config/vivaldi")], "Chrome"),
        "microsoft-edge" | "microsoft-edge-stable" | "com.microsoft.edge" => cr(vec![config.join("microsoft-edge"), flat("com.microsoft.Edge", "config/microsoft-edge")], "Chromium"),
        _ => None,
    }
}

fn browser_for(app: &gio::AppInfo) -> Option<Browser> {
    let id = app.id()?.to_string();
    let (family, dirs, keyring_name) = known(&id)?;
    // Tests: TUBECTRL_BROWSER_DIRS=dir1:dir2 instead (synthetic profiles).
    let dirs = match crate::hook!("TUBECTRL_BROWSER_DIRS") {
        Ok(v) => v.split(':').filter(|s| !s.is_empty()).map(PathBuf::from).collect(),
        Err(_) => dirs,
    };
    Some(Browser { id, name: app.display_name().to_string(), family, dirs, keyring_name })
}

/// The default web browser (what opens https links), as the desktop entry. When TubeCtrl itself
/// takes web links ("Web links too"), the browser that had them before.
pub fn default_app() -> Option<gio::AppInfo> {
    let app = gio::AppInfo::default_for_type("x-scheme-handler/https", false)?;
    let id = app.id().map(|s| s.to_string()).unwrap_or_default();
    if id.starts_with(crate::APP_ID) {
        let prev = crate::data::prefs::load().browser_id;
        return gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == prev.as_str()));
    }
    Some(app)
}

/// The default browser, when TubeCtrl can take the sign-in from it.
pub fn default_browser() -> Option<Browser> {
    default_app().as_ref().and_then(browser_for)
}

/// Every installed browser TubeCtrl can take the sign-in from.
pub fn installed() -> Vec<Browser> {
    let mut out: Vec<Browser> = vec![];
    for a in gio::AppInfo::all() {
        if let Some(b) = browser_for(&a) {
            if !out.iter().any(|x| x.name == b.name) {
                out.push(b);
            }
        }
    }
    out
}

/// Opens Google's sign-in page (back to YouTube afterwards) in `b`.
pub fn open_signin(b: &Browser) -> bool {
    const URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https://www.youtube.com/";
    // Tests: TUBECTRL_TEST_NO_BROWSER=1 doesn't start it.
    if crate::test_mode() && crate::hook!("TUBECTRL_TEST_NO_BROWSER").is_ok() {
        return true;
    }
    match gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == b.id.as_str())) {
        Some(app) => app.launch_uris(&[URL], None::<&gio::AppLaunchContext>).is_ok(),
        None => false,
    }
}

// ---------------------------------------------------------------- Firefox family

/// The profile folders listed in `base`/profiles.ini, the default one first (what yt-dlp and
/// Firefox itself pick: the [Install…] section's Default, then Default=1, then the rest).
fn firefox_profiles_in(base: &Path) -> Vec<PathBuf> {
    let Ok(ini) = std::fs::read_to_string(base.join("profiles.ini")) else { return vec![] };
    let mut sections: Vec<(String, Vec<(String, String)>)> = vec![];
    for line in ini.lines() {
        let line = line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            sections.push((line[1..line.len() - 1].to_string(), vec![]));
        } else if let (Some((k, v)), Some(s)) = (line.split_once('='), sections.last_mut()) {
            s.1.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    let get = |keys: &[(String, String)], k: &str| keys.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let (mut install, mut defaults, mut others) = (vec![], vec![], vec![]);
    for (name, keys) in &sections {
        if name.starts_with("Install") {
            if let Some(p) = get(keys, "Default") {
                install.push(base.join(p));
            }
        } else if name.starts_with("Profile") {
            let Some(p) = get(keys, "Path") else { continue };
            let path = if get(keys, "IsRelative").as_deref() == Some("0") { PathBuf::from(p) } else { base.join(p) };
            if get(keys, "Default").as_deref() == Some("1") { defaults.push(path) } else { others.push(path) }
        }
    }
    let mut out: Vec<PathBuf> = vec![];
    for p in install.into_iter().chain(defaults).chain(others) {
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// The browser's cookie databases, the most likely first.
pub fn cookie_files(b: &Browser) -> Vec<PathBuf> {
    match b.family {
        Family::Firefox => b.dirs.iter().flat_map(|d| firefox_profiles_in(d)).map(|p| p.join("cookies.sqlite")).filter(|p| p.is_file()).collect(),
        Family::Chromium => {
            let mut out = vec![];
            for d in &b.dirs {
                let mut profiles = vec![d.join("Default")];
                if let Ok(rd) = std::fs::read_dir(d) {
                    let mut more: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Profile "))).collect();
                    more.sort();
                    profiles.extend(more);
                }
                for p in profiles {
                    for f in [p.join("Network/Cookies"), p.join("Cookies")] {
                        if f.is_file() {
                            out.push(f);
                            break;
                        }
                    }
                }
            }
            out
        }
    }
}

/// Whether the browser has a profile folder at all (it has been started once).
pub fn has_profile(b: &Browser) -> bool {
    b.dirs.iter().any(|d| match b.family {
        Family::Firefox => d.join("profiles.ini").is_file(),
        Family::Chromium => d.join("Local State").is_file() || d.join("Default").is_dir(),
    })
}

// ---------------------------------------------------------------- reading

/// A private temporary folder, deleted when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> std::io::Result<Self> {
        use std::os::unix::fs::DirBuilderExt;
        let base = gtk::glib::user_runtime_dir();
        let base = if base.is_dir() { base } else { std::env::temp_dir() };
        for _ in 0..10 {
            let p = base.join(format!("tubectrl-cookies-{}-{:x}", std::process::id(), rand::random::<u64>()));
            if std::fs::DirBuilder::new().mode(0o700).create(&p).is_ok() {
                return Ok(Self(p));
            }
        }
        Err(std::io::Error::other("no temporary folder"))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the database `file` (with its -wal / -journal) into `tmp` and opens the copy.
fn open_copy(file: &Path, tmp: &TempDir) -> anyhow::Result<rusqlite::Connection> {
    let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "cookies".into());
    let db = tmp.0.join(&name);
    std::fs::copy(file, &db)?;
    for ext in ["-wal", "-journal"] {
        let side = PathBuf::from(format!("{}{ext}", file.display()));
        if side.is_file() {
            std::fs::copy(&side, tmp.0.join(format!("{name}{ext}")))?;
        }
    }
    // Read-write on the private copy: SQLite applies the write-ahead log when it opens it.
    Ok(rusqlite::Connection::open_with_flags(&db, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)?)
}

/// Keeps one value per name, .youtube.com's before www.youtube.com's.
fn dedup(mut list: Vec<(String, String, String)>) -> Vec<(String, String)> {
    list.sort_by_key(|(_, _, h)| if h == ".youtube.com" { 0 } else { 1 });
    let mut out: Vec<(String, String)> = vec![];
    for (n, v, _) in list {
        if !out.iter().any(|(x, _)| *x == n) {
            out.push((n, v));
        }
    }
    out
}

const HOSTS: &str = "(host_key = 'youtube.com' OR host_key LIKE '%.youtube.com')";

fn firefox_cookies(file: &Path) -> anyhow::Result<Vec<(String, String)>> {
    let tmp = TempDir::new()?;
    let conn = open_copy(file, &tmp)?;
    let mut st = conn.prepare(&format!("SELECT name, value, host, originAttributes FROM moz_cookies WHERE {}", HOSTS.replace("host_key", "host")))?;
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3).unwrap_or_default())))?;
    let (mut plain, mut containers) = (vec![], vec![]);
    for row in rows {
        let (name, value, host, attrs) = row?;
        // Third-party copies (Total Cookie Protection) and private windows aren't the session.
        if attrs.contains("partitionKey") || attrs.contains("privateBrowsingId=1") {
            continue;
        }
        if attrs.is_empty() { plain.push((name, value, host)) } else { containers.push((name, value, host)) }
    }
    // The default container's cookies; a container's only when the default has no session.
    let list = if plain.iter().any(|(n, _, _)| n == "LOGIN_INFO") || containers.is_empty() { plain } else { containers };
    Ok(dedup(list))
}

/// Chromium's key for "v10"/"v11" values: PBKDF2-SHA1 of the password, salt "saltysalt", 1 round.
pub fn chromium_key(password: &[u8]) -> [u8; 16] {
    let mut k = [0u8; 16];
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, b"saltysalt", 1, &mut k);
    k
}

/// AES-128-CBC with an IV of 16 spaces and PKCS#7 padding (Chromium on Linux).
fn cbc_decrypt(key: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    use aes::cipher::{BlockDecrypt, KeyInit, generic_array::GenericArray};
    if data.is_empty() || data.len() % 16 != 0 {
        return None;
    }
    let cipher = aes::Aes128::new(GenericArray::from_slice(key));
    let mut prev = [b' '; 16];
    let mut out = Vec::with_capacity(data.len());
    for block in data.chunks(16) {
        let mut b = GenericArray::clone_from_slice(block);
        cipher.decrypt_block(&mut b);
        for i in 0..16 {
            out.push(b[i] ^ prev[i]);
        }
        prev.copy_from_slice(block);
    }
    let pad = *out.last()? as usize;
    if pad == 0 || pad > 16 || out.len() < pad || !out[out.len() - pad..].iter().all(|&x| x as usize == pad) {
        return None;
    }
    out.truncate(out.len() - pad);
    Some(out)
}

/// One encrypted value: tries each key; drops the SHA-256 of the host newer Chromium puts in front.
pub fn chromium_decrypt(enc: &[u8], keys: &[[u8; 16]], meta_version: i64) -> Option<String> {
    let (prefix, body) = enc.split_at(3.min(enc.len()));
    if prefix != b"v10" && prefix != b"v11" {
        return None;
    }
    for k in keys {
        if let Some(mut plain) = cbc_decrypt(k, body) {
            if meta_version >= 24 {
                if plain.len() < 32 {
                    continue;
                }
                plain.drain(..32);
            }
            if let Ok(s) = String::from_utf8(plain) {
                return Some(s);
            }
        }
    }
    None
}

/// The "<name> Safe Storage" password from the Secret Service (gnome-keyring), as Chromium keeps it.
fn safe_storage_password(keyring_name: &str) -> Option<Vec<u8>> {
    // Tests: TUBECTRL_TEST_SAFE_STORAGE=<password> instead of the keyring.
    if let Ok(p) = crate::hook!("TUBECTRL_TEST_SAFE_STORAGE") {
        return Some(p.into_bytes());
    }
    let label = format!("{keyring_name} Safe Storage");
    let run = async move {
        let kr = oo7::Keyring::new().await.ok()?;
        let _ = kr.unlock().await;
        for item in kr.items().await.ok()? {
            if item.label().await.ok().as_deref() == Some(label.as_str()) {
                return item.secret().await.ok().map(|s| s.to_vec());
            }
        }
        None
    };
    // A keyring that never answers (locked, prompting) gives up after 15 s instead of hanging.
    let run = async move { tokio::time::timeout(std::time::Duration::from_secs(15), run).await.ok().flatten() };
    std::thread::spawn(move || tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?.block_on(run)).join().ok().flatten()
}

fn chromium_cookies(file: &Path, keyring_name: &str) -> anyhow::Result<Vec<(String, String)>> {
    let tmp = TempDir::new()?;
    let conn = open_copy(file, &tmp)?;
    let meta_version: i64 = conn.query_row("SELECT value FROM meta WHERE key = 'version'", [], |r| r.get::<_, String>(0)).ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let has_partition = conn.prepare("SELECT top_frame_site_key FROM cookies LIMIT 0").is_ok();
    let sql = format!("SELECT name, value, encrypted_value, host_key{} FROM cookies WHERE {HOSTS}", if has_partition { ", top_frame_site_key" } else { ", ''" });
    let mut st = conn.prepare(&sql)?;
    let rows: Vec<(String, String, Vec<u8>, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, Vec<u8>>(2).unwrap_or_default(), r.get(3)?, r.get::<_, String>(4).unwrap_or_default())))?.collect::<Result<_, _>>()?;
    // v10: the fixed key; v11: the keyring's password (or an empty one, as yt-dlp also tries).
    let mut keys = vec![chromium_key(b"peanuts")];
    if rows.iter().any(|r| r.2.starts_with(b"v11")) {
        if let Some(p) = safe_storage_password(keyring_name) {
            keys.insert(0, chromium_key(&p));
        }
        keys.push(chromium_key(b""));
    }
    let mut list = vec![];
    for (name, value, enc, host, partition) in rows {
        if !partition.is_empty() {
            continue;
        }
        let v = if !value.is_empty() { Some(value) } else { chromium_decrypt(&enc, &keys, meta_version) };
        match v {
            Some(v) => list.push((name, v, host)),
            None => tracing::warn!("sign-in: couldn't decrypt the browser's cookie {name}"),
        }
    }
    Ok(dedup(list))
}

/// The youtube.com cookies of one cookie database of `b` (name, value), read from a private copy.
pub fn youtube_cookies(b: &Browser, file: &Path) -> anyhow::Result<Vec<(String, String)>> {
    match b.family {
        Family::Firefox => firefox_cookies(file),
        Family::Chromium => chromium_cookies(file, b.keyring_name),
    }
}

/// The first profile of `b` with a youtube.com session, as an account to sign in with.
pub fn find_session(b: &Browser) -> Option<crate::data::account::Account> {
    for f in cookie_files(b) {
        match youtube_cookies(b, &f) {
            Ok(cookies) => {
                let a = crate::data::account::Account { kind: "cookies".into(), cookies, ..Default::default() };
                if a.is_valid() {
                    return Some(a);
                }
            }
            Err(e) => tracing::warn!("sign-in: couldn't read the browser's cookies: {e}"),
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tubectrl-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// The tests that check for leftover copies run one at a time (they share the process id).
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn no_leftovers() {
        let n = std::fs::read_dir(gtk::glib::user_runtime_dir()).map(|d| d.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(&format!("tubectrl-cookies-{}-", std::process::id()))).count()).unwrap_or(0);
        assert_eq!(n, 0, "temporary copies left");
    }

    /// A synthetic LibreWolf profile: profiles.ini, cookies.sqlite in WAL mode with the session
    /// cookies only in the log (as while the browser runs).
    #[test]
    fn firefox_session_from_wal() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let base = test_dir("firefox");
        let prof = base.join("abcd1234.default-default");
        std::fs::create_dir_all(&prof).unwrap();
        std::fs::write(base.join("profiles.ini"), "[Install4F96D1932A9F858E]\nDefault=abcd1234.default-default\nLocked=1\n\n[Profile1]\nName=other\nIsRelative=1\nPath=zzzz.other\n\n[Profile0]\nName=default-default\nIsRelative=1\nPath=abcd1234.default-default\nDefault=1\n\n[General]\nStartWithLastProfile=1\nVersion=2\n").unwrap();
        let conn = rusqlite::Connection::open(prof.join("cookies.sqlite")).unwrap();
        conn.pragma_update(None, "journal_mode", "WAL").unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute_batch("CREATE TABLE moz_cookies (id INTEGER PRIMARY KEY, originAttributes TEXT NOT NULL DEFAULT '', name TEXT, value TEXT, host TEXT, path TEXT, expiry INTEGER, lastAccessed INTEGER, creationTime INTEGER, isSecure INTEGER, isHttpOnly INTEGER, inBrowserElement INTEGER DEFAULT 0, sameSite INTEGER DEFAULT 0, rawSameSite INTEGER DEFAULT 0, schemeMap INTEGER DEFAULT 0, isPartitionedAttributeSet INTEGER DEFAULT 0, CONSTRAINT moz_uniqueid UNIQUE (name, host, path, originAttributes));").unwrap();
        let add = |name: &str, value: &str, host: &str, attrs: &str| {
            conn.execute("INSERT INTO moz_cookies (originAttributes, name, value, host, path, expiry, lastAccessed, creationTime, isSecure, isHttpOnly) VALUES (?1, ?2, ?3, ?4, '/', 1900000000, 0, 0, 1, 1)", rusqlite::params![attrs, name, value, host]).unwrap();
        };
        add("SAPISID", "sapisid-value", ".youtube.com", "");
        add("__Secure-3PAPISID", "p3-value", ".youtube.com", "");
        add("LOGIN_INFO", "login-value", ".youtube.com", "");
        add("PREF", "f6=40000000", "www.youtube.com", "");
        add("SAPISID", "google-value", ".google.com", "");
        add("SAPISID", "partitioned", ".youtube.com", "^partitionKey=%28https%2Cexample.com%29");
        assert!(prof.join("cookies.sqlite-wal").metadata().unwrap().len() > 0, "rows only in the log");
        let b = Browser { id: "librewolf.desktop".into(), name: "LibreWolf".into(), family: Family::Firefox, dirs: vec![base.clone()], keyring_name: "" };
        assert_eq!(cookie_files(&b), vec![prof.join("cookies.sqlite")]);
        let c = youtube_cookies(&b, &prof.join("cookies.sqlite")).unwrap();
        assert!(c.contains(&("SAPISID".into(), "sapisid-value".into())));
        assert!(c.contains(&("LOGIN_INFO".into(), "login-value".into())));
        assert!(c.contains(&("PREF".into(), "f6=40000000".into())));
        assert!(!c.iter().any(|(_, v)| v == "google-value" || v == "partitioned"));
        let a = find_session(&b).expect("session");
        assert!(a.sapisid_authorization("https://www.youtube.com", 1).unwrap().starts_with("SAPISIDHASH 1_"));
        no_leftovers();
        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    fn cbc_encrypt(key: &[u8; 16], plain: &[u8]) -> Vec<u8> {
        use aes::cipher::{BlockEncrypt, KeyInit, generic_array::GenericArray};
        let cipher = aes::Aes128::new(GenericArray::from_slice(key));
        let pad = 16 - plain.len() % 16;
        let mut data = plain.to_vec();
        data.extend(std::iter::repeat_n(pad as u8, pad));
        let mut prev = [b' '; 16];
        let mut out = vec![];
        for block in data.chunks(16) {
            let mut b = GenericArray::clone_from_slice(block);
            for i in 0..16 {
                b[i] ^= prev[i];
            }
            cipher.encrypt_block(&mut b);
            prev.copy_from_slice(&b);
            out.extend_from_slice(&b);
        }
        out
    }

    /// yt-dlp's own test vector (test_cookies.py, test_chrome_cookie_decryptor_linux_v10).
    #[test]
    fn chromium_v10_vector() {
        let enc = b"v10\xccW%\xcd\xe6\xe6\x9fM\" \xa7\xb0\xca\xe4\x07\xd6";
        assert_eq!(chromium_decrypt(enc, &[chromium_key(b"peanuts")], 0).as_deref(), Some("USD"));
        // test_chrome_cookie_decryptor_linux_v11 (keyring password empty there).
        let enc = b"v11#\x81\x10>`w\x8f)\xc0\xb2\xc1\r\xf4\x1al\xdd\x93\xfd\xf8\xf8N\xf2\xa9\x83\xf1\xe9o\x0elVQd";
        assert_eq!(chromium_decrypt(enc, &[chromium_key(b"")], 0).as_deref(), Some("tz=Europe.London"));
    }

    /// A synthetic Chromium profile: "Cookies" with v10 and v11 values (meta version 24: the
    /// host's SHA-256 in front), the v11 key from the "Safe Storage" password.
    #[test]
    #[cfg_attr(not(feature = "testhooks"), ignore = "needs the testhooks feature")]
    fn chromium_session() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        use sha2::Digest;
        let base = test_dir("chromium");
        std::fs::create_dir_all(base.join("Default")).unwrap();
        let conn = rusqlite::Connection::open(base.join("Default/Cookies")).unwrap();
        conn.execute_batch("CREATE TABLE meta(key LONGVARCHAR NOT NULL UNIQUE PRIMARY KEY, value LONGVARCHAR); INSERT INTO meta VALUES ('version', '24'); CREATE TABLE cookies(creation_utc INTEGER NOT NULL, host_key TEXT NOT NULL, top_frame_site_key TEXT NOT NULL, name TEXT NOT NULL, value TEXT NOT NULL, encrypted_value BLOB NOT NULL, path TEXT NOT NULL, expires_utc INTEGER NOT NULL, is_secure INTEGER NOT NULL, is_httponly INTEGER NOT NULL);").unwrap();
        let k10 = chromium_key(b"peanuts");
        let k11 = chromium_key(b"keyring-password");
        let add = |name: &str, value: &str, host: &str, key: Option<(&[u8; 16], &str)>, partition: &str| {
            let enc = match key {
                Some((k, v)) => {
                    let mut plain = sha2::Sha256::digest(host.as_bytes()).to_vec();
                    plain.extend_from_slice(value.as_bytes());
                    let mut e = v.as_bytes().to_vec();
                    e.extend(cbc_encrypt(k, &plain));
                    e
                }
                None => vec![],
            };
            let plain_value = if key.is_none() { value } else { "" };
            conn.execute("INSERT INTO cookies VALUES (0, ?1, ?2, ?3, ?4, ?5, '/', 0, 1, 1)", rusqlite::params![host, partition, name, plain_value, enc]).unwrap();
        };
        add("SAPISID", "sapisid-v11", ".youtube.com", Some((&k11, "v11")), "");
        add("LOGIN_INFO", "login-v10", ".youtube.com", Some((&k10, "v10")), "");
        add("PREF", "plain", "www.youtube.com", None, "");
        add("SAPISID", "partitioned", ".youtube.com", Some((&k11, "v11")), "https://example.com");
        add("SID", "google", ".google.com", Some((&k11, "v11")), "");
        unsafe { std::env::set_var("TUBECTRL_TEST_SAFE_STORAGE", "keyring-password") };
        let b = Browser { id: "chromium.desktop".into(), name: "Chromium".into(), family: Family::Chromium, dirs: vec![base.clone()], keyring_name: "Chromium" };
        assert_eq!(cookie_files(&b), vec![base.join("Default/Cookies")]);
        let c = youtube_cookies(&b, &base.join("Default/Cookies")).unwrap();
        assert!(c.contains(&("SAPISID".into(), "sapisid-v11".into())), "{c:?}");
        assert!(c.contains(&("LOGIN_INFO".into(), "login-v10".into())));
        assert!(c.contains(&("PREF".into(), "plain".into())));
        assert!(!c.iter().any(|(_, v)| v == "partitioned" || v == "google"));
        assert!(find_session(&b).is_some());
        no_leftovers();
        drop(conn);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn browser_ids() {
        for id in ["librewolf.desktop", "firefox.desktop", "org.mozilla.firefox.desktop", "chromium.desktop", "brave-browser.desktop", "google-chrome.desktop", "vivaldi-stable.desktop", "microsoft-edge.desktop", "zen.desktop", "floorp.desktop", "waterfox.desktop", "firefox-esr.desktop"] {
            assert!(known(id).is_some(), "{id}");
        }
        assert!(known("org.gnome.Epiphany.desktop").is_none());
        assert_eq!(known("brave-browser.desktop").unwrap().2, "Brave");
    }
}
