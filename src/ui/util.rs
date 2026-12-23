// SPDX-License-Identifier: GPL-3.0-only
//! Errors in plain words, the same everywhere. Stream addresses never show up in them.

use crate::i18n::{f, t};
use crate::yt::YtError;

/// Cuts addresses out of an error text (they're long and carry signatures).
fn redact(s: &str) -> String {
    s.split_whitespace().map(|w| if w.contains("://") { "…" } else { w }).collect::<Vec<_>>().join(" ")
}

/// The app is locked, so the sign-in can't be read.
#[derive(Debug)]
pub struct Locked;
impl std::fmt::Display for Locked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(t("Unlock TubeCtrl first"))
    }
}
impl std::error::Error for Locked {}

/// An error whose text is already meant for people (shown as is).
#[derive(Debug)]
pub struct Message(pub String);
impl std::fmt::Display for Message {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Message {}

/// The failure `err` in plain words.
pub fn humanize(err: &anyhow::Error) -> String {
    redact(&raw(err))
}

fn raw(err: &anyhow::Error) -> String {
    if let Some(a) = err.downcast_ref::<YtError>() {
        return if a.message.is_empty() { t("YouTube sent an error").into() } else { player_words(&a.message) };
    }
    if err.downcast_ref::<Locked>().is_some() || err.downcast_ref::<Message>().is_some() {
        return err.to_string();
    }
    for cause in err.chain() {
        if let Some(r) = cause.downcast_ref::<reqwest::Error>() {
            let text = format!("{r:?}").to_lowercase();
            if text.contains("dns") || text.contains("failed to lookup") || text.contains("name or service") {
                return t("Can't reach YouTube - check your connection").into();
            }
            if text.contains("connection refused") {
                return t("The connection was refused").into();
            }
            if r.is_timeout() {
                return t("YouTube took too long to answer").into();
            }
            if text.contains("certificate") || text.contains("tls") || text.contains("handshake") {
                return f("Secure connection failed: {a0}", &[("a0", &t("certificate problem"))]);
            }
            if r.is_connect() || r.is_request() {
                return t("Can't reach YouTube - check your connection").into();
            }
            if r.is_decode() {
                return t("YouTube sent something unexpected").into();
            }
            return t("Network error").into();
        }
        if cause.downcast_ref::<serde_json::Error>().is_some() {
            return t("YouTube sent something unexpected").into();
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            return if io.kind() == std::io::ErrorKind::TimedOut { t("YouTube took too long to answer").into() } else { t("Network error").into() };
        }
    }
    let s = err.to_string();
    if s.is_empty() { t("Something went wrong").into() } else { player_words(&s) }
}

/// What the player code (yt/playerjs.rs, yt/sandbox.rs) says went wrong, in the phone's language.
/// Any other text stays as it is.
fn player_words(s: &str) -> String {
    const WHOLE: [&str; 9] = [
        "YouTube's player version wasn't found",
        "YouTube's player code is too large",
        "YouTube's player code has no timestamp",
        "The player code gave no answer for an address",
        "The player code gave no answer for a signature",
        "This build can't run YouTube's player code",
        "The player code took too long",
        "The player code used too much memory",
        "The player code couldn't be solved: no answer",
    ];
    // With a reason or a number that isn't looked up.
    const WITH: [&str; 3] = ["YouTube's player code didn't download (HTTP {a0})", "The player code couldn't be solved: {a0}", "The player code failed: {a0}"];
    if let Some(w) = WHOLE.into_iter().find(|w| *w == s) {
        return t(w).into();
    }
    for w in WITH {
        let (before, after) = w.split_once("{a0}").unwrap_or((w, ""));
        if let Some(a0) = s.strip_prefix(before).and_then(|r| r.strip_suffix(after)) {
            return f(w, &[("a0", &a0)]);
        }
    }
    s.to_string()
}

#[cfg(test)]
mod player_words_tests {
    /// Every sentence of the player code is known here (it is written there without t()).
    #[test]
    fn sentences_are_translated() {
        let nl: std::collections::HashMap<String, String> = serde_json::from_str(include_str!("../../data/i18n/nl.json")).unwrap();
        for (file, src) in [("playerjs", include_str!("../yt/playerjs.rs")), ("sandbox", include_str!("../yt/sandbox.rs"))] {
            let src = src.split("#[cfg(test)]").next().unwrap();
            for q in src.split('"').skip(1).step_by(2).filter(|q| q.contains("player code") || q.contains("player version")) {
                let key = nl.keys().any(|k| *k == *q || k.split_once("{a0}").is_some_and(|(b, _)| !b.is_empty() && q.starts_with(b)));
                assert!(key, "{file}: no translation for {q:?}");
            }
        }
    }

    #[test]
    fn a_reason_stays_and_others_pass() {
        assert_eq!(super::player_words("The player code failed: x is not a function"), "The player code failed: x is not a function");
        assert_eq!(super::player_words("YouTube's player code didn't download (HTTP 404)"), "YouTube's player code didn't download (HTTP 404)");
        assert_eq!(super::player_words("Video unavailable"), "Video unavailable");
    }
}
