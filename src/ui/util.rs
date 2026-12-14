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
        return if a.message.is_empty() { t("YouTube sent an error").into() } else { a.message.clone() };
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
    if s.is_empty() { t("Something went wrong").into() } else { s }
}
