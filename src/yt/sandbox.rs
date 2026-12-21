// SPDX-License-Identifier: GPL-3.0-only
//! Where YouTube's player code runs for "Fetch videos with my account": a child process of
//! TubeCtrl's own program that does nothing but read one script, run it in a bare JavaScript
//! engine (JavaScriptCore, the one the system's WebKitGTK ships) and print the result.
//!
//! The engine context has the language itself and nothing else: no network, no files, no page,
//! no cookies. The child gets an empty environment and, where the system has bubblewrap (WebKitGTK
//! needs it for its own sandbox), runs in its own namespaces without any network and with a
//! read-only view of the system. It is stopped after a time limit or when it uses too much
//! memory. What goes in is the solver, the player code and the scrambled values; never anything
//! about your account.

#![cfg_attr(test, allow(dead_code))]

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The hidden first argument that makes the program a sandbox child.
pub const CHILD_ARG: &str = "--js-sandbox";

const TIME_LIMIT: Duration = Duration::from_secs(45);
/// Preparing a new player version takes about 200 MB; a prepared one under 50 MB.
const MEMORY_LIMIT_KB: u64 = 700 * 1024;
const MAX_OUTPUT: u64 = 32 * 1024 * 1024;

/// Whether this build can run the player code at all (it needs the system's JavaScriptCore).
pub fn supported() -> bool {
    cfg!(feature = "webview")
}

/// The child's side: reads the script from standard input, prints the value of its last
/// expression. Never returns.
pub fn child_main() -> ! {
    let mut script = String::new();
    let code = match std::io::stdin().lock().take(MAX_OUTPUT).read_to_string(&mut script) {
        Ok(_) => match evaluate(&script) {
            Ok(out) => {
                let _ = std::io::stdout().lock().write_all(out.as_bytes());
                0
            }
            Err(e) => {
                let _ = std::io::stderr().lock().write_all(e.as_bytes());
                2
            }
        },
        Err(_) => 3,
    };
    let _ = std::io::stdout().flush();
    std::process::exit(code)
}

#[cfg(feature = "webview")]
fn evaluate(script: &str) -> Result<String, String> {
    use webkit6::javascriptcore as jsc;
    let ctx = jsc::Context::new();
    let value = ctx.evaluate(script);
    if let Some(e) = ctx.exception() {
        return Err(e.message().map(|m| m.to_string()).unwrap_or_else(|| "exception".into()));
    }
    match value {
        Some(v) if v.is_string() => Ok(v.to_str().to_string()),
        _ => Err("no text result".into()),
    }
}

#[cfg(all(test, feature = "webview"))]
pub fn evaluate_for_tests(script: &str) -> Result<String, String> {
    evaluate(script)
}

#[cfg(not(feature = "webview"))]
fn evaluate(_script: &str) -> Result<String, String> {
    Err("built without a JavaScript engine".into())
}

fn bwrap() -> Option<&'static str> {
    ["/usr/bin/bwrap", "/usr/sbin/bwrap", "/bin/bwrap"].into_iter().find(|p| std::path::Path::new(p).exists())
}

fn command(exe: &std::path::Path, isolate: bool) -> Command {
    let mut c = match bwrap().filter(|_| isolate) {
        Some(b) => {
            let mut c = Command::new(b);
            // Own namespaces (no network), a read-only system, nothing of your home folder, gone with TubeCtrl.
            c.args(["--unshare-all", "--die-with-parent", "--new-session", "--cap-drop", "ALL"]);
            for dir in ["/usr", "/lib", "/lib64", "/bin", "/sbin", "/etc/ld.so.cache", "/etc/alternatives"] {
                if std::path::Path::new(dir).exists() {
                    c.args(["--ro-bind", dir, dir]);
                }
            }
            c.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
            c.arg("--ro-bind").arg(exe).arg("/tubectrl").arg("--").arg("/tubectrl");
            c
        }
        None => Command::new(exe),
    };
    // An empty environment (GLib only wants to know some home folder).
    c.arg(CHILD_ARG).env_clear().env("HOME", "/tmp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

/// The memory in use by `pid` and everything it started (the engine is bubblewrap's child).
fn rss_kb(pid: u32) -> u64 {
    let own = std::fs::read_to_string(format!("/proc/{pid}/statm")).ok().and_then(|s| s.split(' ').nth(1).and_then(|p| p.parse::<u64>().ok())).map(|pages| pages * 4).unwrap_or(0);
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    own + children.split_whitespace().filter_map(|c| c.parse::<u32>().ok()).map(rss_kb).sum::<u64>()
}

/// Runs `script` in the sandbox child and gives back the text of its last expression. Blocks:
/// call it off the main thread.
pub fn run(script: &str) -> anyhow::Result<String> {
    if !supported() {
        anyhow::bail!("This build can't run YouTube's player code");
    }
    let exe = std::env::current_exe()?;
    let exe = std::path::PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)").to_string());
    let started = Instant::now();
    match run_with(&exe, script, true) {
        Ok(out) => {
            tracing::info!("sandbox: ran in {} ms ({})", started.elapsed().as_millis(), if bwrap().is_some() { "bubblewrap, no network" } else { "bare engine" });
            Ok(out)
        }
        // Where namespaces aren't allowed (some containers), the child still runs with nothing but the bare engine.
        Err(e) if bwrap().is_some() && e.to_string().starts_with("sandbox:") => run_with(&exe, script, false),
        Err(e) => Err(e),
    }
}

fn run_with(exe: &std::path::Path, script: &str, isolate: bool) -> anyhow::Result<String> {
    let mut child = command(exe, isolate).spawn()?;
    let pid = child.id();
    let mut stdin = child.stdin.take().expect("stdin");
    let input = script.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let mut stdout = child.stdout.take().expect("stdout");
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT).read_to_end(&mut out);
        out
    });
    let mut stderr = child.stderr.take().expect("stderr");
    let errors = std::thread::spawn(move || {
        let mut out = String::new();
        let _ = (&mut stderr).take(4096).read_to_string(&mut out);
        out
    });
    let started = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break s;
        }
        let over_time = started.elapsed() > TIME_LIMIT;
        if over_time || rss_kb(pid) > MEMORY_LIMIT_KB {
            let _ = child.kill();
            let _ = child.wait();
            anyhow::bail!(if over_time { "The player code took too long" } else { "The player code used too much memory" });
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let err = errors.join().unwrap_or_default();
    if !status.success() {
        // bwrap's own failures (no user namespaces) are told apart from the script's.
        if isolate && bwrap().is_some() && (err.contains("bwrap:") || status.code() == Some(1)) {
            anyhow::bail!("sandbox: {}", err.trim());
        }
        anyhow::bail!("The player code failed: {}", err.trim().chars().take(120).collect::<String>());
    }
    Ok(String::from_utf8(out)?)
}

#[cfg(all(test, feature = "webview"))]
mod tests {
    /// The engine context is bare: the language, and none of a browser's or a runtime's doors.
    #[test]
    fn the_engine_has_no_doors() {
        let probe = r#"JSON.stringify(["fetch","XMLHttpRequest","WebSocket","require","process","Deno","document","window","navigator","localStorage","importScripts","load","read","readFile","print","os","std"].filter(function(n){return typeof globalThis[n]!=="undefined"}))"#;
        assert_eq!(super::evaluate(probe).unwrap(), "[]");
        assert_eq!(super::evaluate("'a'+1").unwrap(), "a1");
        assert!(super::evaluate("throw new Error('x')").is_err());
        assert!(super::evaluate("1+1").is_err());
    }
}
