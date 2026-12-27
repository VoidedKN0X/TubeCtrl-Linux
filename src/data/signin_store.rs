// SPDX-License-Identifier: GPL-3.0-only
//! The YouTube sign-in as the keyring has it (account.rs says when), in one of two items:
//!
//! - `youtube-account`: as it is, while the app lock is off (the keyring itself is encrypted);
//! - `youtube-account-locked`, while the lock is on: `L1:<account key>:<sign-in>`. A random account
//!   key seals the sign-in, and the lock's vault key seals the account key (AES-256-GCM, a new nonce
//!   every time, both bound to this item and version). So without the PIN or a fingerprint it can't
//!   be read, and a renewed token can still be saved while the app is locked again: the account key
//!   stays in memory exactly as long as the sign-in itself does.
//!
//! One is only deleted after the other was written and read back. [counts] says which one counts
//! when both are there (the app ended in between).

use aes_gcm::aead::{Aead, KeyInit, Payload};
use rand::RngCore;

use super::{guard, keys};

const LOCKED: &str = "youtube-account-locked";
const FORMAT: &str = "L1:";
const FOR_KEY: &[u8] = b"youtube-account-locked L1 key";
const FOR_TEXT: &[u8] = b"youtube-account-locked L1 sign-in";

/// What one of the two items turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Missing,
    Good,
    /// There, but it doesn't open or isn't a sign-in.
    Damaged,
    /// The keyring didn't answer.
    Silent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Counts {
    Plain,
    Locked,
    /// Not signed in.
    Nobody,
    /// There is one, and it can't be opened: kept until you sign in again or out.
    Damaged,
    /// Not known now.
    Unknown,
}

/// Which item counts. With the lock on (and open) that is the locked one, unless it doesn't open and
/// the plain one is good: then the locked one is from an earlier lock. With the lock off its key is gone.
pub fn counts(lock_on: bool, plain: Item, locked: Item) -> Counts {
    use Item::*;
    match (lock_on, plain, locked) {
        (true, _, Good) => Counts::Locked,
        (true, _, Silent) | (_, Silent, _) => Counts::Unknown,
        (_, Good, _) => Counts::Plain,
        (_, Missing, Missing) => Counts::Nobody,
        (_, Missing, Silent) => Counts::Unknown,
        _ => Counts::Damaged,
    }
}

fn seal(key: &[u8; 32], what: &[u8], plain: &[u8]) -> String {
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).expect("key length");
    let mut iv = [0u8; 12];
    rand::thread_rng().fill_bytes(&mut iv);
    let mut out = iv.to_vec();
    out.extend(cipher.encrypt(&aes_gcm::Nonce::from(iv), Payload { msg: plain, aad: what }).expect("encrypt"));
    keys::b64(&out)
}

fn open(key: &[u8; 32], what: &[u8], sealed: &str) -> Option<Vec<u8>> {
    let data = keys::unb64(sealed).filter(|d| d.len() >= 12 + 16)?;
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(&aes_gcm::Nonce::from(<[u8; 12]>::try_from(&data[..12]).ok()?), Payload { msg: &data[12..], aad: what }).ok()
}

/// The account key, and how it is stored: sealed with the vault key.
pub struct Key {
    key: [u8; 32],
    sealed: String,
}

impl Drop for Key {
    fn drop(&mut self) {
        guard::wipe(&mut self.key);
    }
}

impl Key {
    pub fn new(vault: &[u8; 32]) -> Self {
        let mut key = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut key);
        Self { sealed: seal(vault, FOR_KEY, &key), key }
    }

    fn lock(&self, text: &str) -> String {
        format!("{FORMAT}{}:{}", self.sealed, seal(&self.key, FOR_TEXT, text.as_bytes()))
    }

    fn unlock(vault: &[u8; 32], stored: &str) -> Option<(String, Self)> {
        let (sealed, text) = stored.strip_prefix(FORMAT)?.split_once(':')?;
        let mut k = open(vault, FOR_KEY, sealed)?;
        let key = <[u8; 32]>::try_from(&k[..]).ok();
        guard::wipe(&mut k);
        let key = Self { key: key?, sealed: sealed.to_string() };
        let text = String::from_utf8(open(&key.key, FOR_TEXT, text)?).ok()?;
        Some((text, key))
    }
}

pub struct Found {
    pub counts: Counts,
    /// The sign-in of the item that counts.
    pub text: Option<String>,
    /// The account key of a locked one.
    pub key: Option<Key>,
    /// The other item is there too, or may be.
    pub rest: bool,
}

/// Reads both items. `vault`: the lock is on and this is its key. `good`: this text is a sign-in.
pub fn read(vault: Option<&[u8; 32]>, good: impl Fn(&str) -> bool) -> Found {
    let get = |kind| keys::get_text(kind).map(|t| t.filter(|t| !t.trim().is_empty()));
    let state = |r: &Result<Option<String>, ()>, ok: bool| match r {
        Err(()) => Item::Silent,
        Ok(None) => Item::Missing,
        Ok(Some(_)) if ok => Item::Good,
        Ok(Some(_)) => Item::Damaged,
    };
    let locked = get(LOCKED);
    let opened = vault.zip(locked.as_ref().ok().and_then(|t| t.as_deref())).and_then(|(v, t)| Key::unlock(v, t)).filter(|(t, _)| good(t));
    let plain = get(keys::ACCOUNT);
    let l = state(&locked, opened.is_some());
    let p = state(&plain, plain.as_ref().ok().and_then(|t| t.as_deref()).is_some_and(&good));
    let counts = counts(vault.is_some(), p, l);
    match counts {
        Counts::Locked => {
            let (text, key) = opened.unzip();
            Found { counts, text, key, rest: p != Item::Missing }
        }
        Counts::Plain => Found { counts, text: plain.ok().flatten(), key: None, rest: l != Item::Missing },
        _ => Found { counts, text: None, key: None, rest: false },
    }
}

/// Saves a changed sign-in in the locked item.
pub fn put_locked(text: &str, key: &Key) -> bool {
    keys::put_text(LOCKED, key.lock(text))
}

/// The first time with this key: true only when it was read back and opens with `vault`.
pub fn put_locked_checked(text: &str, key: &Key, vault: &[u8; 32]) -> bool {
    put_locked(text, key) && keys::get_text(LOCKED).ok().flatten().and_then(|s| Key::unlock(vault, &s)).is_some_and(|(t, _)| t == text)
}

pub fn put_plain(text: &str) -> bool {
    keys::put_text(keys::ACCOUNT, text.to_string())
}

pub fn put_plain_checked(text: &str) -> bool {
    put_plain(text) && keys::get_text(keys::ACCOUNT).ok().flatten().as_deref() == Some(text)
}

/// The keyring said that there is no locked item.
pub fn no_locked() -> bool {
    keys::get_text(LOCKED) == Ok(None)
}

pub fn delete_locked() -> bool {
    keys::delete_text(LOCKED)
}

pub fn delete_plain() -> bool {
    keys::delete_text(keys::ACCOUNT)
}

/// Signed out: both.
pub fn delete_both() -> bool {
    delete_plain() & delete_locked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::fake_keyring::with;

    const V: [u8; 32] = [7; 32];
    const OTHER: [u8; 32] = [8; 32];
    const A: &str = "{\"cookie\":\"made-up-secret\"}";

    fn good(t: &str) -> bool {
        t.starts_with('{')
    }
    fn stored(kind: &'static str) -> Option<String> {
        keys::get_text(kind).unwrap()
    }
    fn lock_with(v: &[u8; 32], text: &str) {
        assert!(put_locked_checked(text, &Key::new(v), v));
    }

    #[test]
    fn which_item_counts() {
        use Item::*;
        let c = Counts::Plain;
        let (l, n, d, u) = (Counts::Locked, Counts::Nobody, Counts::Damaged, Counts::Unknown);
        // Rows: plain; columns: locked. Both in this order.
        let kinds = [Missing, Good, Damaged, Silent];
        let on = [[n, l, d, u], [c, l, c, u], [d, l, d, u], [u, l, u, u]];
        let off = [[n, d, d, u], [c, c, c, c], [d, d, d, d], [u, u, u, u]];
        for (lock, table) in [(true, on), (false, off)] {
            for (i, p) in kinds.iter().enumerate() {
                for (j, k) in kinds.iter().enumerate() {
                    assert_eq!(counts(lock, *p, *k), table[i][j], "lock {lock}, plain {p:?}, locked {k:?}");
                }
            }
        }
    }

    #[test]
    fn locked_needs_the_vault_key() {
        lock_with(&V, A);
        let s = stored(LOCKED).unwrap();
        assert!(s.starts_with(FORMAT) && !s.contains("made-up"));
        assert_eq!(Key::unlock(&V, &s).unwrap().0, A);
        assert!(Key::unlock(&OTHER, &s).is_none());
        assert!(Key::unlock(&V, A).is_none(), "a plain one isn't taken for a locked one");
        // A changed byte, and the two parts in each other's place.
        let (k, t) = s[FORMAT.len()..].split_once(':').unwrap();
        assert!(Key::unlock(&V, &format!("{FORMAT}{t}:{k}")).is_none());
        let mut b = keys::unb64(t).unwrap();
        b[20] ^= 1;
        assert!(Key::unlock(&V, &format!("{FORMAT}{k}:{}", keys::b64(&b))).is_none());
        // Never the same nonce twice, and a new key every time one is made.
        let key = Key::new(&V);
        assert_ne!(key.lock(A), key.lock(A));
        assert_ne!(Key::new(&V).key, Key::new(&V).key);
    }

    #[test]
    fn saving_again_needs_no_vault_key() {
        lock_with(&V, A);
        let f = read(Some(&V), good);
        assert_eq!((f.counts, f.text.as_deref(), f.rest), (Counts::Locked, Some(A), false));
        assert!(put_locked("{\"new\":1}", &f.key.unwrap()));
        assert_eq!(read(Some(&V), good).text.as_deref(), Some("{\"new\":1}"));
    }

    #[test]
    fn from_an_earlier_lock() {
        // Lock off, ended before the locked one was deleted; lock on again (a new vault key), ended before the new one.
        lock_with(&OTHER, "{\"old\":1}");
        assert!(put_plain_checked(A));
        let f = read(None, good);
        assert_eq!((f.counts, f.text.as_deref(), f.rest), (Counts::Plain, Some(A), true));
        let f = read(Some(&V), good);
        assert_eq!((f.counts, f.text.as_deref(), f.rest), (Counts::Plain, Some(A), true));
        assert!(f.key.is_none());
        lock_with(&V, A);
        let f = read(Some(&V), good);
        assert_eq!((f.counts, f.rest), (Counts::Locked, true));
        assert!(delete_plain() && !read(Some(&V), good).rest);
        // No plain one: kept as it is.
        let before = stored(LOCKED);
        assert_eq!(read(Some(&OTHER), good).counts, Counts::Damaged);
        assert_eq!(read(None, good).counts, Counts::Damaged);
        assert_eq!(stored(LOCKED), before);
        assert!(delete_both() && read(Some(&V), good).counts == Counts::Nobody);
    }

    #[test]
    fn a_keyring_that_drops_out() {
        assert!(put_plain_checked(A));
        // Written, but not read back: not counted as done, and nothing is lost.
        with(|k| k.answers = vec![true, false]);
        assert!(!put_locked_checked(A, &Key::new(&V), &V));
        assert_eq!(stored(keys::ACCOUNT).as_deref(), Some(A));
        with(|k| k.silent = true);
        assert_eq!(read(Some(&V), good).counts, Counts::Unknown);
        assert_eq!(read(None, good).counts, Counts::Unknown);
        assert!(!no_locked() && !delete_both());
        with(|k| k.silent = false);
        assert!(!no_locked());
        assert_eq!(read(Some(&V), good).counts, Counts::Locked);
    }
}
