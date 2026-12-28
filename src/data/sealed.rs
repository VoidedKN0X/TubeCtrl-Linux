// SPDX-License-Identifier: GPL-3.0-only
//! Encryption at rest, the series' way (as DocCtrl's sealed.rs): the library (watch history,
//! subscriptions, playlists), the Shorts shown lately and the subscriptions' cached videos are
//! sealed with AES-256-GCM under the app's data key, 32 random bytes kept in the keyring:
//!
//!     "TUBECTRL-REST1" | IV (12) | ciphertext + tag (16)
//!
//! - A file that doesn't start with that marker is an ordinary file from before (or from a time
//!   without a keyring): it still reads, and is sealed as soon as the keyring answers. The sealed
//!   copy is written next to it, read back and compared, and only then takes its place.
//! - Without a keyring, the library is written as before (private to you, mode 0600), and sealed as soon
//!   as the key is there, or when TubeCtrl quits ([seal_now]). What can be made again (the Shorts shown,
//!   the cached videos) isn't written at all then ([write_sealed]).
//! - A sealed file is never written over while it can't be opened: when the keyring can't be
//!   reached, [read] says [Read::Locked] and [write] refuses; when the keyring answers but its key
//!   doesn't open the file (the key is gone, or the file is damaged), it is kept under a dated name
//!   first (intact.rs) and a new one starts.
//! - Every write goes through intact.rs (a temporary file, a sync and a rename).

use std::path::{Path, PathBuf};

use aes_gcm::aead::{Aead, KeyInit, Payload};
use rand::RngCore;

use crate::intact;

pub const MAGIC: &[u8] = b"TUBECTRL-REST1";
const IV: usize = 12;
const TAG: usize = 16;

/// What [read] found.
#[derive(Debug, PartialEq)]
pub enum Read {
    /// No file (or one that couldn't be opened, now moved aside).
    Missing,
    Data(Vec<u8>),
    /// Sealed, and the keyring can't be reached right now: nothing may be written in its place.
    Locked,
}

pub fn is_sealed(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC)
}

pub fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; IV];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = MAGIC.to_vec();
    out.extend(iv);
    out.extend(cipher.encrypt(&aes_gcm::Nonce::from(iv), Payload { msg: plain, aad: MAGIC }).expect("encrypt"));
    out
}

/// None for a wrong key or a damaged file.
pub fn open(key: &[u8; 32], sealed: &[u8]) -> Option<Vec<u8>> {
    let body = sealed.strip_prefix(MAGIC)?;
    if body.len() < IV + TAG {
        return None;
    }
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(&aes_gcm::Nonce::from(<[u8; IV]>::try_from(&body[..IV]).ok()?), Payload { msg: &body[IV..], aad: MAGIC }).ok()
}

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    path.with_file_name(format!("{}{suffix}", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")))
}

/// Reads [path]. An ordinary file is sealed in place when the keyring answers (the move from
/// earlier versions); see the rules at the top for a sealed file that can't be opened.
pub fn read(path: &Path) -> Read {
    let bytes = match intact::bytes(path) {
        Ok(Some(b)) => b,
        Ok(None) => return Read::Missing,
        // (It is there, but can't be read now.)
        Err(_) => return Read::Locked,
    };
    if !is_sealed(&bytes) {
        if !bytes.is_empty() {
            if let Some(k) = key() {
                // Only a copy that opens again takes the ordinary file's place.
                let sealed = seal(&k, &bytes);
                if open(&k, &sealed).as_deref() == Some(&bytes[..]) {
                    match intact::write(path, &sealed) {
                        // (What an earlier version left halfway.)
                        Ok(()) => drop(std::fs::remove_file(sibling(path, ".tmp"))),
                        Err(e) => tracing::warn!("sealing {}: {e}", path.display()),
                    }
                }
            }
        }
        return Read::Data(bytes);
    }
    // A key means the keyring was reached: a file it can't open is lost (the key was replaced, or
    // the file is damaged).
    let Some(k) = key() else { return Read::Locked };
    match open(&k, &bytes) {
        Some(plain) => Read::Data(plain),
        // A copy is kept first; without one it stays as it is.
        None => match intact::damaged(path) {
            intact::State::Damaged => Read::Missing,
            _ => Read::Locked,
        },
    }
}

/// Replaces [path] with [plain], sealed (as it is without a keyring; never over a sealed file then).
pub fn write(path: &Path, plain: &[u8]) -> std::io::Result<()> {
    match key() {
        Some(k) => intact::write(path, &seal(&k, plain)),
        None if starts_sealed(path) => Err(std::io::Error::other("sealed, and the keyring can't be reached")),
        None => intact::write(path, plain),
    }
}

/// Replaces [path] with [plain], sealed; without a key nothing is written at all (for what can be made again).
pub fn write_sealed(path: &Path, plain: &[u8]) -> std::io::Result<()> {
    let k = key().ok_or_else(|| std::io::Error::other("the keyring can't be reached"))?;
    intact::write(path, &seal(&k, plain))
}

/// [path] is there, and not sealed.
pub fn ordinary(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() > 0) && !starts_sealed(path)
}

/// Seals an ordinary file when the key is there. False: it's still an ordinary one.
pub fn seal_now(path: &Path) -> bool {
    if ordinary(path) {
        // (Reading seals it.)
        let _ = read(path);
    }
    !ordinary(path)
}

fn starts_sealed(path: &Path) -> bool {
    use std::io::Read as _;
    let mut b = [0u8; MAGIC.len()];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b == MAGIC
}

/// Removes [path] and what was set aside next to it (Clear, Forgot PIN).
pub fn delete(path: &Path) {
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_file(sibling(path, ".tmp"));
    let Some(name) = path.file_name().and_then(|n| n.to_str()).map(|n| format!("{n}.unreadable")) else { return };
    for e in path.parent().and_then(|d| std::fs::read_dir(d).ok()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(&name) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---------- The data key ----------

#[cfg(test)]
thread_local! {
    /// The data key of the test that runs on this thread (None: no keyring). Unit tests never
    /// touch a real keyring.
    pub static TEST_KEY: std::cell::Cell<Option<[u8; 32]>> = const { std::cell::Cell::new(Some([7u8; 32])) };
}

#[cfg(test)]
fn key() -> Option<[u8; 32]> {
    TEST_KEY.with(|k| k.get())
}

/// Nobody waits longer than this for the keyring (it may be asking for its password).
#[cfg(not(test))]
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

#[cfg(not(test))]
struct Asked {
    key: Option<[u8; 32]>,
    /// The keyring is being asked since then.
    since: Option<std::time::Instant>,
    /// It didn't answer; not asked again until [again].
    failed: bool,
}

#[cfg(not(test))]
static ASKED: std::sync::Mutex<Asked> = std::sync::Mutex::new(Asked { key: None, since: None, failed: false });
#[cfg(not(test))]
static ANSWERED: std::sync::Condvar = std::sync::Condvar::new();

/// The data key, made the first time it's needed. None when the keyring can't be reached, or is
/// still busy after [PATIENCE]: then the library hears of it when the key does come.
#[cfg(not(test))]
fn key() -> Option<[u8; 32]> {
    let mut s = ask();
    loop {
        if s.key.is_some() {
            return s.key;
        }
        let left = PATIENCE.checked_sub(s.since?.elapsed())?;
        s = ANSWERED.wait_timeout(s, left).unwrap_or_else(|e| e.into_inner()).0;
    }
}

/// Asks the keyring for the key, on a thread, unless it is there, on its way or refused.
#[cfg(not(test))]
fn ask() -> std::sync::MutexGuard<'static, Asked> {
    let mut s = ASKED.lock().unwrap_or_else(|e| e.into_inner());
    if s.key.is_none() && s.since.is_none() && !s.failed {
        s.since = Some(std::time::Instant::now());
        std::thread::spawn(|| {
            let k = fetch_key();
            let mut s = ASKED.lock().unwrap_or_else(|e| e.into_inner());
            (s.key, s.since, s.failed) = (k, None, k.is_none());
            drop(s);
            ANSWERED.notify_all();
            gtk::glib::MainContext::default().invoke(move || {
                if k.is_some() {
                    super::library::unlocked();
                } else {
                    super::library::tell();
                    super::account::retry_later();
                }
            });
        });
    }
    s
}

/// Asks for the key ahead of time (the start of the app), without waiting; after a refusal, once more.
#[cfg(not(test))]
pub fn again() {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).failed = false;
    drop(ask());
}

#[cfg(test)]
pub fn again() {}

/// From the keyring, made (and stored) when there is none yet. Never a new key in place of one
/// that exists but can't be read right now.
#[cfg(not(test))]
fn fetch_key() -> Option<[u8; 32]> {
    use super::guard::{keyring, Secret};
    let kind = if crate::test_mode() { "data-key-test" } else { "data-key" };
    let app = crate::app_id().to_string();
    let find = async move {
        // Through the series' one keyring function. A keyring that didn't answer (`?` on the Err)
        // is never taken for "no key yet".
        if let Some(s) = keyring(&app, kind, Secret::GetKey).await.ok()? {
            return <[u8; 32]>::try_from(&s[..]).ok();
        }
        let mut k = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut k);
        keyring(&app, kind, Secret::PutNew { label: "TubeCtrl data key".to_string(), value: k.to_vec() }).await.ok()?;
        // Only used once it's safely in the keyring.
        let back = keyring(&app, kind, Secret::GetKey).await.ok()??;
        (<[u8; 32]>::try_from(&back[..]).ok()? == k).then_some(k)
    };
    // (On a thread of its own, see [ask]; the one keyring function gives up in time.)
    tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?.block_on(find)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tubectrl-sealed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn round_trip() {
        let d = dir("rt");
        let p = d.join("a.json");
        assert_eq!(read(&p), Read::Missing);
        write(&p, b"[\"private\"]").unwrap();
        let disk = std::fs::read(&p).unwrap();
        assert!(is_sealed(&disk));
        assert!(!disk.windows(7).any(|w| w == b"private"));
        assert_eq!(read(&p), Read::Data(b"[\"private\"]".to_vec()));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(!sibling(&p, ".tmp").exists());
        // Never the same bytes twice (a new IV every time), and a changed byte doesn't open.
        assert_ne!(seal(&[1; 32], b"x"), seal(&[1; 32], b"x"));
        let mut bad = seal(&[1; 32], b"hello");
        let n = bad.len();
        bad[n - 1] ^= 1;
        assert_eq!(open(&[1; 32], &bad), None);
        assert_eq!(open(&[2; 32], &seal(&[1; 32], b"hello")), None);
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn ordinary_file_is_sealed_in_place() {
        let d = dir("mig");
        let p = d.join("a.json");
        std::fs::write(&p, b"{\"old\":true}").unwrap();
        // Without a keyring it reads and stays as it is.
        TEST_KEY.with(|k| k.set(None));
        assert_eq!(read(&p), Read::Data(b"{\"old\":true}".to_vec()));
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"old\":true}");
        // And is written as before.
        write(&p, b"{\"old\":false}").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"{\"old\":false}");
        // With one, reading it seals it.
        TEST_KEY.with(|k| k.set(Some([7; 32])));
        assert_eq!(read(&p), Read::Data(b"{\"old\":false}".to_vec()));
        assert!(is_sealed(&std::fs::read(&p).unwrap()));
        assert_eq!(read(&p), Read::Data(b"{\"old\":false}".to_vec()));
        std::fs::remove_dir_all(&d).ok();
    }

    #[test]
    fn unreadable_is_never_written_over() {
        let d = dir("lock");
        let p = d.join("a.json");
        write(&p, b"kept").unwrap();
        let sealed = std::fs::read(&p).unwrap();
        // The keyring can't be reached: locked, and the file stays.
        TEST_KEY.with(|k| k.set(None));
        assert_eq!(read(&p), Read::Locked);
        assert_eq!(std::fs::read(&p).unwrap(), sealed);
        // The keyring answers with another key: set aside, a new file starts.
        TEST_KEY.with(|k| k.set(Some([8; 32])));
        assert_eq!(read(&p), Read::Missing);
        let kept: Vec<_> = std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("a.json.unreadable-")).collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(kept[0].path()).unwrap(), sealed);
        write(&p, b"new").unwrap();
        assert_eq!(read(&p), Read::Data(b"new".to_vec()));
        delete(&p);
        assert!(intact::forget(&d));
        assert!(std::fs::read_dir(&d).unwrap().next().is_none());
        std::fs::remove_dir_all(&d).ok();
    }
}
