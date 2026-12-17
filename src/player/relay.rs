// SPDX-License-Identifier: GPL-3.0-only
//! A small HTTP relay on 127.0.0.1 between GStreamer and googlevideo.com (from JellyCtrl's).
//!
//! YouTube's stream addresses are bound to the address that asked for them (their "ip=" part).
//! On a phone with both IPv4 and IPv6 (or Wi-Fi and mobile data) GStreamer's own HTTP stack may
//! take another route than the one that asked, and YouTube then answers with errors after the
//! first pieces ("Server did not respect our range request" in testing). Through the relay every
//! piece goes over the same connection pool (and route) as the request that got the addresses,
//! with the player client's user agent. The relay only answers under a random secret path and only
//! for addresses TubeCtrl registered, so other programs on the phone can't use it.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use futures_util::StreamExt;
use rand::RngCore;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

struct Relay {
    port: u16,
    secret: String,
}

static RELAY: OnceLock<Option<Relay>> = OnceLock::new();
/// Registered addresses: number → (address, user agent).
static URLS: Mutex<Option<HashMap<u32, (String, String)>>> = Mutex::new(None);

/// How many requests YouTube refused (403) so far. GStreamer doesn't report a refusal of the first
/// request of a stream, so the player looks here.
static REFUSALS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn refusals() -> u32 {
    REFUSALS.load(std::sync::atomic::Ordering::SeqCst)
}

/// No data for this long while GStreamer wants more: the connection is dead.
const UPSTREAM_STALL: std::time::Duration = std::time::Duration::from_secs(8);

fn relay() -> Option<&'static Relay> {
    RELAY
        .get_or_init(|| {
            let std_listener = std::net::TcpListener::bind("127.0.0.1:0").ok()?;
            std_listener.set_nonblocking(true).ok()?;
            let port = std_listener.local_addr().ok()?.port();
            let mut b = [0u8; 16];
            rand::thread_rng().fill_bytes(&mut b);
            let secret = hex::encode(b);
            let s2 = secret.clone();
            crate::rt::rt().spawn(async move {
                let Ok(listener) = TcpListener::from_std(std_listener) else { return };
                loop {
                    let Ok((sock, _)) = listener.accept().await else { continue };
                    let s = s2.clone();
                    tokio::spawn(async move {
                        let _ = serve(sock, &s).await;
                    });
                }
            });
            Some(Relay { port, secret })
        })
        .as_ref()
}

/// The address GStreamer opens for `url` (through the relay; unchanged when it can't start).
pub fn local_url(url: &str, user_agent: &str) -> String {
    let Some(r) = relay() else { return url.to_string() };
    let Ok(mut g) = URLS.lock() else { return url.to_string() };
    let m = g.get_or_insert_with(HashMap::new);
    // The list only grows with what was played this session; old entries go after 400.
    if m.len() > 400 {
        m.clear();
    }
    let n = m.iter().find(|(_, (u, _))| u == url).map(|(n, _)| *n).unwrap_or_else(|| {
        let n = rand::random::<u32>();
        m.insert(n, (url.to_string(), user_agent.to_string()));
        n
    });
    format!("http://127.0.0.1:{}/{}/{n}", r.port, r.secret)
}

async fn serve(mut sock: TcpStream, secret: &str) -> anyhow::Result<()> {
    let mut buf = Vec::with_capacity(2048);
    let mut tmp = [0u8; 2048];
    let head_end = loop {
        let n = sock.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break p;
        }
        if buf.len() > 32 * 1024 {
            return Ok(());
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let first = lines.next().unwrap_or("");
    let mut parts = first.split(' ');
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let found = target.strip_prefix(&format!("/{secret}/")).and_then(|n| n.split('?').next()?.parse::<u32>().ok()).and_then(|n| URLS.lock().ok()?.as_ref()?.get(&n).cloned());
    let (Some((url, ua)), true) = (found, method == "GET" || method == "HEAD") else {
        sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
        return Ok(());
    };
    let mut req = crate::yt::http().request(if method == "HEAD" { reqwest::Method::HEAD } else { reqwest::Method::GET }, &url).header("Accept-Encoding", "identity").timeout(std::time::Duration::from_secs(3600));
    if !ua.is_empty() {
        req = req.header("User-Agent", ua);
    }
    for l in lines {
        if let Some((k, v)) = l.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                req = req.header("Range", v.trim());
            }
        }
    }
    // For checking on a device: TUBECTRL_TEST_REFUSE=15 answers 403 for the first client's addresses
    // from 15 s after the first request on, as YouTube does now and then.
    if let Some(after) = crate::hook!("TUBECTRL_TEST_REFUSE").ok().and_then(|v| v.parse::<u64>().ok()).filter(|_| crate::test_mode()) {
        static FIRST: OnceLock<std::time::Instant> = OnceLock::new();
        if FIRST.get_or_init(std::time::Instant::now).elapsed().as_secs() >= after && url.contains("c=VISIONOS") {
            super::diag::log("relay", "test: refused");
            REFUSALS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            sock.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
            return Ok(());
        }
    }
    let resp = match req.send().await {
        Ok(r) => r,
        Err(_) => {
            sock.write_all(b"HTTP/1.1 502 Bad Gateway\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await?;
            return Ok(());
        }
    };
    let status = resp.status();
    if status.as_u16() == 403 {
        REFUSALS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
    if !status.is_success() {
        super::diag::log("relay", &format!("status={}", status.as_u16()));
    }
    let mut out = format!("HTTP/1.1 {} {}\r\nConnection: close\r\n", status.as_u16(), status.canonical_reason().unwrap_or(""));
    for name in ["content-type", "content-length", "content-range", "accept-ranges", "last-modified"] {
        if let Some(v) = resp.headers().get(name).and_then(|v| v.to_str().ok()) {
            out.push_str(&format!("{name}: {v}\r\n"));
        }
    }
    out.push_str("\r\n");
    sock.write_all(out.as_bytes()).await?;
    if method == "HEAD" {
        return Ok(());
    }
    let mut body = resp.bytes_stream();
    loop {
        let chunk = match tokio::time::timeout(UPSTREAM_STALL, body.next()).await {
            Ok(Some(c)) => c?,
            Ok(None) => break,
            Err(_) => {
                super::diag::log("relay", "upstream stalled, reconnecting");
                return Ok(());
            }
        };
        sock.write_all(&chunk).await?;
    }
    sock.flush().await?;
    Ok(())
}
