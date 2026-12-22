# TubeCtrl for Linux phones: development

Notes for building and testing TubeCtrl. For what the app does and how to install it, see README.md.

## Build

Cross-compiled on a PC, never on the phone: `scripts/build-phone.sh --release` (target
aarch64-unknown-linux-musl, the Alpine sysroot from `scripts/make-sysroot.sh`),
`scripts/install-phone.sh`, `scripts/make-release.sh`. Host checks without WebKitGTK:
`cargo test --no-default-features` (unit tests, and mock tests of the signed-in calls);
`cargo test --no-default-features -- --ignored` runs read-only checks against the real YouTube,
SponsorBlock and Return YouTube Dislike. Translations: `python3 -I scripts/i18n.py`. App icon:
`python3 -I scripts/make-icon.py data/icons/com.vknxworks.TubeCtrl.png`.

Test hooks exist only in builds with the `testhooks` feature (`scripts/build-phone.sh --release --features testhooks`); release builds never have them. Test hooks (with `TUBECTRL_TEST=1`: own app ID, keyring items and MPRIS name): `TUBECTRL_TAB`,
`TUBECTRL_PAGE` (watch/<id>[/<s>], channel/<id>, playlist/<id>, search/<q>, settings,
sponsorblock, signin, signin-browser-cookies, signin-browser, signin-code, …), `TUBECTRL_THEME`, `TUBECTRL_HW_DECODE=0`,
`TUBECTRL_PLAYER_CLIENTS`, `TUBECTRL_TEST_SEEKS`, `TUBECTRL_TEST_HANG`, `TUBECTRL_TEST_BACK`,
`TUBECTRL_TEST_CLOSE`, `TUBECTRL_TEST_SHORTS_NEXT`, `TUBECTRL_TEST_TAB_LATER=<s>:<tab>`, `TUBECTRL_TEST_PAUSE=<s>[,<s>…]`, `TUBECTRL_TEST_ACCOUNT="NAME=value; …"` (a made-up cookie sign-in without the keyring, for a local stand-in of YouTube with `TUBECTRL_INNERTUBE_BASE`), `TUBECTRL_SIGNIN_UA`, `TUBECTRL_WIDTHS=<s>`
(prints widgets that stick out past the window's edge), `TUBECTRL_TEST_SCROLL=<s>` (scrolls the
watch page to the end, prints how far and which gestures could take a swipe), `TUBECTRL_TEST_DESC=<s>`
(description sheet), `TUBECTRL_TEST_FRAMES=<s>` (scrolls the tab's list for 4 s and prints frame
times), `TUBECTRL_TEST_FLING=<s>:<secs>[:<px/s>]` (scrolls the tab's list down for that long while an endless
list loads under it, prints frame times and `TEST list` lines per page, then goes back to the top), `TUBECTRL_TEST_TAIL=1` (presses a list's "Try again"/"Load more" row by itself), `TUBECTRL_TEST_WEBLINKS=on|off`, `TUBECTRL_TEST_PROFILES=1` (lists the browsers and cookie
stores sign-in would read, without reading them), `TUBECTRL_BROWSER_DIRS`, `TUBECTRL_TEST_NO_BROWSER=1`; `CTRL_BLUR=0` (no blur), `CTRL_BLUR_RADIUS`.

Blur (blurbar.rs, shared by every Ctrl app) in test builds: `TUBECTRL_TEST_FRAMES=<s>[,<s>]` scrolls the biggest list under the floating bar and prints frame times; `CTRL_BLUR=0` (no blur), `CTRL_BLUR_RADIUS=<dp>`, `CTRL_BLUR_DOWNSCALE=<n>`.

### Long runs and large text (test builds)

`TUBECTRL_TEST_SOAK=5` goes back to the first screen and opens the next tab or screen every 5 s, round and round
(`TUBECTRL_TEST_SOAK_ONLY=a,b` only those steps; `blank` is a plain page to compare with), to watch memory,
threads and file descriptors over 10 minutes. `TUBECTRL_TEST_FONT=1.25` or `CTRL_FONT_SCALE=1.25` scales text
like the system's text size and prints `TEST overflow` lines for anything wider than the window.
`CTRL_TEST_RELEASE=1` reports whether closed screens are freed (release.rs; `=0` keeps their handlers).
`CTRL_BLUR_TRACK=0` makes a bar blur again on every change (blurbar.rs v5 trackers off).
Run these in a private headless phoc (WLR_BACKENDS=headless, temp HOME/XDG, private D-Bus, throwaway keyring).

## Releases

Releases are built by GitHub Actions, not on the PC (`.github/workflows/ci.yml`): bump `version` in
`Cargo.toml`, write the release note as the commit message's body, push to main. The tests run first;
then `scripts/make-release.sh` builds the tarball natively on aarch64 in Alpine edge, and the release is
published with the tarball, its SHA-256 and a build attestation.

## Fetching videos with an account (the player code)

`src/yt/playerjs.rs` downloads YouTube's player JavaScript (cached by version id under `~/.cache/tubectrl/player`), builds the script for yt-dlp's solver (`data/solver`, yt-dlp/ejs 0.9.0, the files yt-dlp's vendor list names by hash) and rewrites the stream addresses; `src/yt/sandbox.rs` runs that script in a child process (`tubectrl --js-sandbox`: a bare JavaScriptCore context, inside bubblewrap when it is installed). YouTube's player code is never committed. `cargo test` runs the real solver on a real player when `TUBECTRL_PLAYER_JS` points at the pinned file whose id and SHA-256 are in `tests/solver-vectors.json`, and skips that test otherwise.
