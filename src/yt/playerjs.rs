// SPDX-License-Identifier: GPL-3.0-only
//! YouTube's player JavaScript, for the one case that needs it: videos fetched with your account.
//! The clients that accept an account hand out stream addresses with a scrambled `n` parameter
//! (and sometimes a scrambled signature), and only the player's own code unscrambles them. As
//! yt-dlp does, the player file is downloaded (it is public, no account involved) and yt-dlp's
//! small solver (yt-dlp/ejs, public domain) finds the two functions in it and runs them on the
//! scrambled values, in [`super::sandbox`]. The player (and the solver's prepared copy of it) is
//! kept by its version id, so a video costs one short sandbox run.

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use super::fail;

/// The variant yt-dlp uses with the TV client that takes an account.
pub const VARIANT: &str = "player_ias_tcl.vflset/en_US/base.js";
const SOLVER_LIB: &str = include_str!("../../data/solver/yt.solver.lib.min.js");
const SOLVER_CORE: &str = include_str!("../../data/solver/yt.solver.core.min.js");
/// The solver's licence (public domain) and its header naming the two libraries inside it.
pub const SOLVER_LICENCE: &str = include_str!("../../data/solver/LICENSE");
/// The solver's own header comment: the libraries bundled in it and their licence texts.
pub fn solver_header() -> String {
    SOLVER_LIB.split("*/").next().unwrap_or("").lines().map(|l| l.trim_start_matches("/*!").trim_start_matches(" * ").trim_start_matches(" *")).collect::<Vec<_>>().join("\n").trim().to_string()
}

const MAX_PLAYER: usize = 16 * 1024 * 1024;

/// A player version: its id ("e03ac44d"), the timestamp the player answer must be asked with, and its code.
#[derive(Clone)]
pub struct Player {
    pub id: String,
    pub sts: u32,
    pub code: Arc<String>,
}

/// What the solver found: scrambled `n` to plain, and per signature length the order its characters go in.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Solved {
    pub n: HashMap<String, String>,
    pub sig: HashMap<usize, Vec<usize>>,
}

#[derive(Default)]
struct State {
    current: Option<(String, std::time::Instant)>,
    loaded: Option<Player>,
    n: HashMap<String, String>,
    sig: HashMap<usize, Vec<usize>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// One sandbox run at a time (two videos opened at once wait for each other).
static SOLVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn with_state<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

fn base() -> String {
    crate::hook!("TUBECTRL_INNERTUBE_BASE").ok().filter(|_| crate::test_mode() || cfg!(test)).unwrap_or_else(|| "https://www.youtube.com".into())
}

fn dir() -> PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join(format!("tubectrl-playerjs-test-{}", std::process::id()))
    }
    #[cfg(not(test))]
    {
        gtk::glib::user_cache_dir().join(if crate::test_mode() { "tubectrl-test" } else { "tubectrl" }).join("player")
    }
}

/// The player id in a page or address ("/s/player/<id>/", also with escaped slashes).
pub fn id_in(text: &str) -> Option<String> {
    let t = text.replace("\\/", "/");
    let rest = &t[t.find("/s/player/")? + 10..];
    let id: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
    (id.len() >= 8 && rest[id.len()..].starts_with('/')).then_some(id)
}

/// The signature timestamp in the player code ("signatureTimestamp:20802001" or "sts:20802").
pub fn sts_in(code: &str) -> Option<u32> {
    for key in ["signatureTimestamp", "sts"] {
        let mut from = 0;
        while let Some(i) = code[from..].find(key) {
            let after = code[from + i + key.len()..].trim_start();
            if let Some(rest) = after.strip_prefix(':') {
                let digits: String = rest.trim_start().chars().take_while(|c| c.is_ascii_digit()).collect();
                if (5..=8).contains(&digits.len()) {
                    return digits.parse().ok();
                }
            }
            from += i + key.len();
        }
    }
    None
}

/// The id of the player YouTube serves now (asked at most every six hours).
pub async fn current_id() -> anyhow::Result<String> {
    if let Some(id) = with_state(|s| s.current.as_ref().filter(|(_, at)| at.elapsed().as_secs() < 6 * 3600).map(|(id, _)| id.clone())) {
        return Ok(id);
    }
    let b = base();
    let mut id = None;
    if let Ok(r) = super::http().get(format!("{b}/iframe_api")).send().await {
        if r.status().is_success() {
            id = r.text().await.ok().and_then(|t| id_in(&t));
        }
    }
    if id.is_none() {
        let r = super::http().get(format!("{b}/embed/")).header("Cookie", "SOCS=CAI").send().await?;
        id = r.text().await.ok().and_then(|t| id_in(&t));
    }
    let Some(id) = id else { return fail("YouTube's player version wasn't found") };
    with_state(|s| s.current = Some((id.clone(), std::time::Instant::now())));
    Ok(id)
}

/// The player in use turned out stale (addresses refused): ask YouTube for the current id again next time.
pub fn forget_current() {
    with_state(|s| s.current = None);
}

/// The player `id`: from memory, from the cache folder, or downloaded.
pub async fn load(id: &str) -> anyhow::Result<Player> {
    if let Some(p) = with_state(|s| s.loaded.clone().filter(|p| p.id == id)) {
        return Ok(p);
    }
    let file = dir().join(format!("{id}.js"));
    let mut code = std::fs::read_to_string(&file).ok().filter(|c| sts_in(c).is_some());
    if code.is_none() {
        let r = super::http().get(format!("{}/s/player/{id}/{VARIANT}", base())).send().await?;
        if !r.status().is_success() {
            return fail(format!("YouTube's player code didn't download (HTTP {})", r.status().as_u16()));
        }
        let text = r.text().await?;
        if text.len() > MAX_PLAYER {
            return fail("YouTube's player code is too large");
        }
        // Older versions go: one player (and its prepared copy) is all that's kept.
        let _ = std::fs::create_dir_all(dir());
        if let Ok(rd) = std::fs::read_dir(dir()) {
            for e in rd.flatten() {
                if !e.file_name().to_string_lossy().starts_with(&format!("{id}.")) {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        let _ = std::fs::write(&file, &text);
        code = Some(text);
    }
    let code = code.unwrap_or_default();
    let Some(sts) = sts_in(&code) else { return fail("YouTube's player code has no timestamp") };
    let p = Player { id: id.to_string(), sts, code: Arc::new(code) };
    with_state(|s| {
        s.loaded = Some(p.clone());
        s.n.clear();
        s.sig.clear();
    });
    Ok(p)
}

pub async fn current() -> anyhow::Result<Player> {
    load(&current_id().await?).await
}

/// Gets the current player ready ahead of the first video: downloads it and lets the solver
/// prepare it, which takes a few seconds once per player version. Does nothing when that's done.
pub async fn warm_up() -> anyhow::Result<()> {
    let p = current().await?;
    if !dir().join(format!("{}.pre.js", p.id)).exists() {
        let _ = solve(&p, &BTreeSet::from(["0123456789abcdef".to_string()]), &BTreeSet::new()).await;
    }
    Ok(())
}

/// The string of `len` characters whose scrambling shows the order a signature's characters go in (yt-dlp's trick).
pub fn probe(len: usize) -> String {
    (0..len as u32).filter_map(char::from_u32).collect()
}

/// The script for the sandbox: the solver's library, its `require`, the solver, and one call with `input`.
pub fn script(input: &Value) -> String {
    let mut s = String::with_capacity(SOLVER_LIB.len() + SOLVER_CORE.len() + 512);
    s.push_str(SOLVER_LIB);
    s.push_str("\nfunction require(name){const r=(lib?.lib??lib)[name];if(!r){throw `Missing library: ${name}`;}return r;}\n");
    s.push_str("if(typeof structuredClone!==\"function\"){globalThis.structuredClone=function(x){return JSON.parse(JSON.stringify(x));};}\n");
    s.push_str(SOLVER_CORE);
    s.push_str("\nJSON.stringify(jsc.default(");
    s.push_str(&input.to_string());
    s.push_str("));\n");
    s
}

async fn run_script(script: String) -> anyhow::Result<String> {
    #[cfg(test)]
    {
        tests::run(script)
    }
    #[cfg(not(test))]
    {
        tokio::task::spawn_blocking(move || super::sandbox::run(&script)).await?
    }
}

fn all_results(out: &Value) -> bool {
    out.get("type").and_then(Value::as_str) == Some("result") && out.get("responses").and_then(Value::as_array).is_some_and(|a| a.iter().all(|r| r.get("type").and_then(Value::as_str) == Some("result")))
}

/// Unscrambles `ns` and finds the order for signatures of `sig_lens` characters, with `player`'s own code.
pub async fn solve(player: &Player, ns: &BTreeSet<String>, sig_lens: &BTreeSet<usize>) -> anyhow::Result<Solved> {
    let _one = SOLVING.lock().await;
    let (need_n, need_sig): (Vec<String>, Vec<usize>) = with_state(|s| (ns.iter().filter(|n| !s.n.contains_key(*n)).cloned().collect(), sig_lens.iter().filter(|l| !s.sig.contains_key(*l)).copied().collect()));
    if !need_n.is_empty() || !need_sig.is_empty() {
        let mut requests = vec![];
        if !need_n.is_empty() {
            requests.push(json!({ "type": "n", "challenges": need_n }));
        }
        if !need_sig.is_empty() {
            requests.push(json!({ "type": "sig", "challenges": need_sig.iter().map(|l| probe(*l)).collect::<Vec<_>>() }));
        }
        let pre = dir().join(format!("{}.pre.js", player.id));
        let prepared = std::fs::read_to_string(&pre).ok();
        let from_player = || json!({ "type": "player", "player": player.code.as_str(), "requests": requests, "output_preprocessed": true });
        let input = match &prepared {
            Some(p) => json!({ "type": "preprocessed", "preprocessed_player": p, "requests": requests }),
            None => from_player(),
        };
        let mut out: Value = serde_json::from_str(&run_script(script(&input)).await?)?;
        // A prepared copy that no longer works (a newer solver): once more from the player itself.
        if prepared.is_some() && !all_results(&out) {
            let _ = std::fs::remove_file(&pre);
            out = serde_json::from_str(&run_script(script(&from_player())).await?)?;
        }
        if out.get("type").and_then(Value::as_str) != Some("result") {
            return fail(format!("The player code couldn't be solved: {}", out.get("error").and_then(Value::as_str).unwrap_or("no answer")));
        }
        if let Some(p) = out.get("preprocessed_player").and_then(Value::as_str) {
            let _ = std::fs::create_dir_all(dir());
            let _ = std::fs::write(&pre, p);
        }
        for resp in out.get("responses").and_then(Value::as_array).into_iter().flatten() {
            if resp.get("type").and_then(Value::as_str) != Some("result") {
                return fail(format!("The player code couldn't be solved: {}", resp.get("error").and_then(Value::as_str).unwrap_or("no answer")));
            }
            for (challenge, result) in resp.get("data").and_then(Value::as_object).into_iter().flatten() {
                let Some(res) = result.as_str() else { continue };
                let len = challenge.chars().count();
                with_state(|s| {
                    if need_n.contains(challenge) {
                        if s.n.len() > 200 {
                            s.n.clear();
                        }
                        s.n.insert(challenge.clone(), res.to_string());
                    } else if *challenge == probe(len) && res.chars().all(|c| (c as usize) < len) {
                        s.sig.insert(len, res.chars().map(|c| c as usize).collect());
                    }
                });
            }
        }
    }
    with_state(|s| {
        let mut out = Solved::default();
        for n in ns {
            out.n.insert(n.clone(), s.n.get(n).cloned().ok_or_else(|| anyhow::anyhow!("The player code gave no answer for an address"))?);
        }
        for l in sig_lens {
            out.sig.insert(*l, s.sig.get(l).cloned().ok_or_else(|| anyhow::anyhow!("The player code gave no answer for a signature"))?);
        }
        Ok(out)
    })
}

// ---------------------------------------------------------------- addresses

/// The parts of a `signatureCipher` value ("s=…&sp=sig&url=…"): the address, the scrambled signature, its parameter name.
pub fn cipher_parts(cipher: &str) -> Option<(String, String, String)> {
    let q: HashMap<String, String> = url::form_urlencoded::parse(cipher.as_bytes()).into_owned().collect();
    // https only (a test stand-in's own address excepted: that base only exists in test builds).
    let url = q.get("url").filter(|u| u.starts_with("https://") || (crate::test_mode_mocked() && u.starts_with(&format!("{}/", base()))))?.clone();
    Some((url, q.get("s")?.clone(), q.get("sp").cloned().unwrap_or_else(|| "signature".into())))
}

/// The value of query parameter `name` in `url` (decoded), or None.
pub fn query_param(url: &str, name: &str) -> Option<String> {
    let q = url.split_once('?')?.1.split('#').next()?;
    url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == name).map(|(_, v)| v.into_owned())
}

pub fn set_query_param(url: &str, name: &str, value: &str) -> String {
    let (head, q) = url.split_once('?').unwrap_or((url, ""));
    let prefix = format!("{name}=");
    let mut parts: Vec<String> = q.split('&').filter(|p| !p.is_empty() && !p.starts_with(&prefix)).map(str::to_string).collect();
    parts.push(format!("{name}={}", url::form_urlencoded::byte_serialize(value.as_bytes()).collect::<String>()));
    format!("{head}?{}", parts.join("&"))
}

/// What one format of a player answer needs solved: (scrambled n, signature length).
pub fn needs(format: &Value) -> (Option<String>, Option<usize>) {
    if let Some(u) = format.get("url").and_then(Value::as_str) {
        return (query_param(u, "n"), None);
    }
    match format.get("signatureCipher").and_then(Value::as_str).and_then(cipher_parts) {
        Some((url, s, _)) => (query_param(&url, "n"), Some(s.chars().count())),
        None => (None, None),
    }
}

/// The playable address of one format, or None when it has none (YouTube's newer streaming format only).
pub fn address(format: &Value, solved: &Solved) -> Option<String> {
    let mut url = format.get("url").and_then(Value::as_str).map(str::to_string);
    if url.is_none() {
        let (u, s, sp) = format.get("signatureCipher").and_then(Value::as_str).and_then(cipher_parts)?;
        let chars: Vec<char> = s.chars().collect();
        let order = solved.sig.get(&chars.len())?;
        let sig: String = order.iter().filter_map(|i| chars.get(*i)).collect();
        url = Some(set_query_param(&u, &sp, &sig));
    }
    let url = url?;
    match query_param(&url, "n") {
        Some(n) => Some(set_query_param(&url, "n", solved.n.get(&n)?)),
        None => Some(url),
    }
}

/// The scrambled `n` of a manifest address ("…/n/<scrambled>/…").
pub fn manifest_n(url: &str) -> Option<String> {
    let path = url.split('?').next()?;
    let rest = &path[path.find("/n/")? + 3..];
    Some(rest.split('/').next()?.to_string()).filter(|n| !n.is_empty())
}

pub fn manifest_address(url: &str, solved: &Solved) -> Option<String> {
    match manifest_n(url) {
        Some(n) => Some(url.replacen(&format!("/n/{n}/"), &format!("/n/{}/", solved.n.get(&n)?), 1)),
        None => Some(url.to_string()),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// In tests the script runs in this process's engine (the app runs it in the sandbox child).
    pub fn run(script: String) -> anyhow::Result<String> {
        RUNS.lock().unwrap().push(script.len());
        #[cfg(feature = "webview")]
        {
            // JavaScriptCore wants a big stack for a three-megabyte program.
            std::thread::Builder::new().stack_size(64 * 1024 * 1024).spawn(move || crate::yt::sandbox::evaluate_for_tests(&script)).unwrap().join().unwrap().map_err(|e| anyhow::anyhow!(e))
        }
        #[cfg(not(feature = "webview"))]
        {
            let _ = script;
            anyhow::bail!("no engine")
        }
    }
    pub static RUNS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

    pub fn vectors() -> Value {
        serde_json::from_str(include_str!("../../tests/solver-vectors.json")).unwrap()
    }

    fn solved_from_vectors() -> Solved {
        let v = vectors();
        Solved {
            n: v["n"].as_object().unwrap().iter().map(|(k, x)| (k.clone(), x.as_str().unwrap().to_string())).collect(),
            sig: v["sig_orders"].as_object().unwrap().iter().map(|(k, x)| (k.parse().unwrap(), x.as_array().unwrap().iter().map(|i| i.as_u64().unwrap() as usize).collect())).collect(),
        }
    }

    #[test]
    fn finds_the_player_version_and_timestamp() {
        assert_eq!(id_in(r#"<script src="\/s\/player\/e03ac44d\/www-widgetapi.vflset\/www-widgetapi.js">"#).as_deref(), Some("e03ac44d"));
        assert_eq!(id_in("https://www.youtube.com/s/player/0004de42/player_ias.vflset/en_US/base.js").as_deref(), Some("0004de42"));
        assert_eq!(id_in("no player here"), None);
        assert_eq!(id_in("/s/player/abc/x"), None);
        assert_eq!(sts_in("a={signatureTimestamp:20802001,b:1}"), Some(20802001));
        assert_eq!(sts_in("x.sts : 20802 ,"), Some(20802));
        assert_eq!(sts_in("sts:12"), None);
        assert_eq!(sts_in("costs:1,sts:20802"), Some(20802));
    }

    #[test]
    fn takes_addresses_apart() {
        let (url, s, sp) = cipher_parts("s=AOq0%3DQJ8&sp=sig&url=https%3A%2F%2Frr1.example%2Fvideoplayback%3Fa%3D1%26n%3Dabc").unwrap();
        assert_eq!(url, "https://rr1.example/videoplayback?a=1&n=abc");
        assert_eq!(s, "AOq0=QJ8");
        assert_eq!(sp, "sig");
        // Only https addresses, and never without a signature.
        assert!(cipher_parts("s=abc&url=http%3A%2F%2Fx").is_none());
        assert!(cipher_parts("url=https%3A%2F%2Fx").is_none());
        assert_eq!(query_param("https://x/y?a=1&n=abc&b=2", "n").as_deref(), Some("abc"));
        assert_eq!(query_param("https://x/y?an=1", "n"), None);
        assert_eq!(set_query_param("https://x/y?a=1&n=abc&b=2", "n", "q/r"), "https://x/y?a=1&b=2&n=q%2Fr");
        assert_eq!(manifest_n("https://manifest.example/api/manifest/hls_variant/expire/1/n/abcd/itag/0/index.m3u8").as_deref(), Some("abcd"));
    }

    #[test]
    fn unscrambles_with_recorded_vectors() {
        let v = vectors();
        let solved = solved_from_vectors();
        let (sig, sig_solved) = (v["sig_example"]["s"].as_str().unwrap(), v["sig_example"]["solved"].as_str().unwrap());
        // A plain address: only n changes.
        assert_eq!(address(&json!({ "url": "https://rr1.example/videoplayback?itag=140&n=Nu7WlSl0lS0fQsKQ&x=1" }), &solved).as_deref(), Some("https://rr1.example/videoplayback?itag=140&x=1&n=oTT_GIw9S6XMCg"));
        // A scrambled signature: put in order as the player's own code does, under its parameter name.
        let cipher: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("s", sig).append_pair("sp", "sig").append_pair("url", "https://rr1.example/videoplayback?itag=137&n=kEyfYufdwoS_gQUQ").finish();
        let b = address(&json!({ "signatureCipher": cipher }), &solved).unwrap();
        assert_eq!(query_param(&b, "sig").as_deref(), Some(sig_solved));
        assert_eq!(query_param(&b, "n").as_deref(), Some("MizIvTQT2xX_BQ"));
        // Nothing to go on, or an n nobody solved: no address, never a wrong one.
        assert_eq!(address(&json!({ "itag": 299 }), &solved), None);
        assert_eq!(address(&json!({ "url": "https://x/y?n=unknown" }), &solved), None);
        assert_eq!(needs(&json!({ "signatureCipher": cipher })), (Some("kEyfYufdwoS_gQUQ".to_string()), Some(sig.chars().count())));
    }

    /// The real solver on the real (pinned) player in the real engine gives the recorded answers.
    /// YouTube's player code isn't in this repository (it isn't ours to publish): the test runs
    /// where TUBECTRL_PLAYER_JS points at the pinned file (tests/solver-vectors.json has its id and
    /// SHA-256) and is skipped elsewhere.
    #[cfg(feature = "webview")]
    #[test]
    fn real_solver_on_the_pinned_player() {
        use sha2::Digest;
        let Some(path) = std::env::var_os("TUBECTRL_PLAYER_JS") else {
            eprintln!("skipped: no pinned player file");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let v = vectors();
        assert_eq!(hex::encode(sha2::Sha256::digest(&bytes)), v["player_sha256"].as_str().unwrap());
        let code = String::from_utf8(bytes).unwrap();
        let player = Player { id: v["player_id"].as_str().unwrap().to_string(), sts: sts_in(&code).unwrap(), code: Arc::new(code) };
        assert_eq!(player.sts as u64, v["sts"].as_u64().unwrap());
        let want = solved_from_vectors();
        let _ = std::fs::remove_dir_all(dir());
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let ns: BTreeSet<String> = want.n.keys().cloned().collect();
            let lens: BTreeSet<usize> = want.sig.keys().copied().collect();
            let t = std::time::Instant::now();
            let got = solve(&player, &ns, &lens).await.unwrap();
            eprintln!("first run (prepares the player): {:?}", t.elapsed());
            assert_eq!(got, want);
            assert!(std::fs::metadata(dir().join(format!("{}.pre.js", player.id))).unwrap().len() > 100_000);
            // Asked again: from memory, the engine isn't started.
            let runs = RUNS.lock().unwrap().len();
            assert_eq!(solve(&player, &ns, &lens).await.unwrap(), want);
            assert_eq!(RUNS.lock().unwrap().len(), runs);
            // Forgotten (a restart): one run with the prepared copy gives the same.
            with_state(|s| {
                s.n.clear();
                s.sig.clear();
            });
            let t = std::time::Instant::now();
            assert_eq!(solve(&player, &ns, &lens).await.unwrap(), want);
            eprintln!("with the prepared copy: {:?}", t.elapsed());
            assert_eq!(RUNS.lock().unwrap().len(), runs + 1);
        });
        let _ = std::fs::remove_dir_all(dir());
    }
}
