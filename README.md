# TubeCtrl for Linux phones

YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow built in, as a native
GTK4/libadwaita app for Linux phones (postmarketOS / Alpine, aarch64, Phosh), in English, Dutch,
French and German. A member of the VKNXWorks Ctrl series (Ctrl Tonal look, seed colour #F87171).

TubeCtrl talks to YouTube's own InnerTube API, the way NewPipe, yt-dlp and rustypipe do, and plays
the video's own streams with GStreamer. It never requests or plays an advert: the ad parts of
YouTube's answers are never read. No Google account is needed; signing in is optional.

## Features

**Watching**
- Watch page, laid out like YouTube's app: the video stays on top; below it one scrolling page
  with the title, views and date ("...more" opens the description sheet with clickable times,
  links and hashtags, and the chapters), likes and (Return YouTube Dislike's) dislikes, share,
  Watch later, save to a playlist, sound only, open on youtube.com, the channel with Subscribe,
  comments, the queue and related videos (Shorts among them in a shelf) with Autoplay.
- Thumbnails as sharp as the screen: 16:9 pictures edge to edge in Home and Subscriptions, the
  small rounded 16:9 picture in rows (search, related, playlists), 9:16 for Shorts; each asks
  i.ytimg.com for a size at least as large as it is shown (hq720 1280×720 for cards, falling back
  to sddefault/hqdefault, whose black bars are cropped away), so nothing is upscaled.
- Quality up to 1080p (H.264, decoded by the phone's hardware) or 4K (AV1, software), separate
  limits on Wi-Fi and mobile data; picture and sound come as separate DASH streams that GStreamer
  plays in sync (TubeCtrl writes the manifest, like NewPipe), so seeking is quick and fetches only
  what it needs. Dubbed audio tracks, playback speed 0.25×-3× (pitch kept), captions (real or
  auto-generated, or YouTube's translation into your language) drawn in the size you set, sleep
  timer (minutes or at the end of the video), resume where you left off.
- Live streams (HLS) and premieres; Shorts in a full-screen vertical player (swipe up for the next,
  tap to pause, likes/dislikes, comments, share, subscribe).
- A mini player inside the app (the video keeps playing small; tap it to go back, × or a swipe
  down stops) above the tab bar and under every screen; sound-only mode. Closing the window stops
  playback and quits TubeCtrl, and locking the screen pauses, like YouTube without Premium.
  Background playback (with the screen off or the window closed, MPRIS controls on Phosh's lock
  screen, in quick settings and on headset buttons) is a setting, off unless you turn it on.
- Gestures: double-tap a side to skip, drag sideways to seek, swipe down to minimise, swipe up for
  full screen (down again to leave it); full screen by button or by turning the phone; keyboard
  (space/k, j/l, arrows, f, Esc).
- The watchdog from JellyCtrl: playback state changes on the engine's own thread, a stuck pipeline
  is restarted (with software decoding when the hardware decoder hung), then with fresh addresses
  from YouTube, and never an endless spinner; expired stream addresses are renewed by themselves.

**SponsorBlock** (sponsor.ajay.app), like Morphe/ReVanced: per category (sponsor, unpaid/self
promotion, interaction reminder, intro, endcards, preview/recap, non-music, filler, highlight,
exclusive access) skip automatically, skip once, show a skip button, only mark it on the seek bar,
or ignore it; mute segments; "Jump to highlight"; whole-video labels; coloured segments and chapter
gaps on the seek bar; a skip notice with Undo; minimum length; optional anonymous skip counting;
your own server/mirror; the time SponsorBlock saved you on the You page. Asked privately: only the
first four characters of the video ID's SHA-256 are sent.

**Return YouTube Dislike** counts, and **DeArrow** titles and thumbnails (optional, same private
hash-prefix lookup).

**Browsing**
- Tabs Home, Shorts, Subscriptions, Library on the floating Ctrl tab bar (icons only, the names as
  tooltips and for screen readers, so it fits a 360 px phone in every language), frosted like
  Android's: the page under the bar and the mini player is blurred (GTK has no backdrop-filter, so
  TubeCtrl draws that part of the page blurred itself, src/ui/blurbar.rs; the solid bar with
  Reduce transparency or the cairo renderer, or if frames ever get slow); You page; search button.
- Home: continue watching, your recommendations (signed in), new from your subscriptions, "Because
  you watched …" (related videos of the last one you watched) and Explore (YouTube's Music, Gaming,
  News and Live topic channels, in your region), with topic chips.
- Search with suggestions, your recent searches, and YouTube's filters (type, upload date, length,
  live/HD/4K/subtitles/Creative Commons, sort order); a pasted link opens directly.
- Channels: banner, picture, handle, subscribers, about, Subscribe, and the Videos, Shorts, Live and
  Playlists tabs; playlists with Play all and Save to your library; comments (top/newest, replies,
  pinned and creator hearts), read-only.
- Endless lists everywhere (the next page loads as you scroll).

**Your library** (on this phone, ~/.local/share/tubectrl): subscriptions (feed from the channels'
RSS feeds, newest first), watch history with resume positions, your own playlists (rename, reorder,
delete), Watch later, saved YouTube playlists, searches. Import from YouTube Takeout
(subscriptions.csv, watch-history.json, playlist CSVs), NewPipe (subscriptions export), FreeTube,
LibreTube, or a TubeCtrl library file; export and restore the library. Notifications of new videos
for channels you ring the bell for (checked every 30 minutes, also with the window closed: an XDG
autostart entry with `--background`, only there while a bell is on).

**Signing in with Google (optional)**: first choice **with your browser**: TubeCtrl opens Google's
sign-in page in your default web browser, you sign in there as usual (email, password, 2-step
verification), and while the browser is still open TubeCtrl copies the youtube.com session
cookies from its profile the way yt-dlp's `--cookies-from-browser` does. Supported: the Firefox
family (Firefox, Firefox ESR, LibreWolf, Floorp, Waterfox, Zen: profiles.ini, the default profile,
cookies.sqlite with its write-ahead log) and the Chromium family (Chromium, Chrome, Brave, Vivaldi,
Edge: the profile's Cookies database, "v10"/"v11" values decrypted with the "… Safe Storage"
password from gnome-keyring or Chromium's fixed fallback key). The database is copied to a
private temporary folder, only the rows for youtube.com are read, and the copy is deleted at once;
it checks every 2 s, or tap Done. Afterwards the browser can be closed (some, like LibreWolf,
delete their cookies on closing; TubeCtrl keeps its own copy). If the default browser isn't one
of these, TubeCtrl says so and offers the supported browsers that are installed. Requests are then
signed with the SAPISIDHASH header, exactly as youtube.com and yt-dlp do. Also possible: a code
entered at google.com/device on another device (the YouTube TV app's device sign-in), or Google's
page in a WebKitGTK view inside TubeCtrl (Google often refuses that one with "This browser or app
may not be secure"). Signed in, Home shows
your recommendations, Subscriptions your account's feed and channels, Library your history, Watch
later, liked videos and playlists; like/dislike, subscribe/unsubscribe, add to (or create) playlists
and Watch later act on your account, and what you watch goes into your YouTube history (the same
playback-tracking call youtube.com and yt-dlp's `--mark-watched` use). Ads stay off. The cookies or
tokens are kept only in the keyring (gnome-keyring), follow YouTube's cookie rotation, and are
deleted by Sign out (a TV token is also revoked). TubeCtrl never sees your password.

**Links**: "Use as default for YouTube links" (vnd.youtube: and youtube: links); optionally "Web
links too" (see the last section); youtube.com, youtu.be, m.youtube.com, music.youtube.com,
/shorts/, /live/, /@handle, /channel/, /playlist links from the command line, other apps or the
clipboard; desktop actions Search, Subscriptions, Shorts and "Open link from clipboard". The
installed desktop entry declares only the vnd.youtube: and youtube: schemes, so TubeCtrl never
becomes the web browser by itself; "Web links too" writes a separate hidden entry
(~/.local/share/applications/com.vknxworks.TubeCtrl.WebLinks.desktop) for http/https and makes it
the default through GIO, and turning it off gives web links back to the browser that had them and
deletes that entry.

**Ctrl series**: Ctrl Tonal look (theme System/Light/Dark/Black, "Colour from wallpaper" on by
default, Reduce transparency), app lock (PIN with PBKDF2 and a keyring pepper, fingerprint through
fprintd), settings backup/restore (JSON), English, Dutch, French and German.

**When YouTube changes something** (it changes InnerTube often): every answer is parsed by walking
it for the item shapes TubeCtrl knows (lockupViewModel, videoRenderer, shortsLockupViewModel,
tileRenderer, …) wherever they sit, so moved shelves and new wrappers don't break screens; the
streams come from several player clients tried in turn (visionos, ios_producer, android_vr, as in
yt-dlp 2026.12), each checked with one small range request, and the one that worked is tried first
next time; a bot check gets a new visitor ID and one more try; a newer client list can be dropped in
`~/.config/tubectrl/innertube.json` without a new build (see src/yt/clients.rs); and an optional
Piped or Invidious instance (Settings → YouTube connection) is asked when every client fails. The
playback log (Settings → Copy the playback log) says which client was used.

## Install (on the phone)

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0 gst-plugins-good gst-plugins-bad gst-libav gst-plugins-rs-gtk4 gst-plugins-rs-dav1d sqlite-libs
tar xzf TubeCtrl-Linux-1.0.0-aarch64-alpine.tar.gz && cd TubeCtrl-Linux-1.0.0-aarch64-alpine
sh install.sh
```

All of these are already on a Phosh install with the other Ctrl apps (webkit2gtk-6.0 is needed for
the Google sign-in page).

## Build

Cross-compiled on a PC, never on the phone: `scripts/build-phone.sh --release` (target
aarch64-unknown-linux-musl, the Alpine sysroot from `scripts/make-sysroot.sh`),
`scripts/install-phone.sh`, `scripts/make-release.sh`. Host checks without WebKitGTK:
`cargo test --no-default-features` (unit tests, and mock tests of the signed-in calls);
`cargo test --no-default-features -- --ignored` runs read-only checks against the real YouTube,
SponsorBlock and Return YouTube Dislike. Translations: `python3 -I scripts/i18n.py`. App icon:
`python3 -I scripts/make-icon.py data/icons/com.vknxworks.TubeCtrl.png`.

Test hooks (with `TUBECTRL_TEST=1`: own app ID, keyring items and MPRIS name): `TUBECTRL_TAB`,
`TUBECTRL_PAGE` (watch/<id>[/<s>], channel/<id>, playlist/<id>, search/<q>, settings,
sponsorblock, signin, signin-browser-cookies, signin-browser, signin-code, …), `TUBECTRL_THEME`, `TUBECTRL_HW_DECODE=0`,
`TUBECTRL_PLAYER_CLIENTS`, `TUBECTRL_TEST_SEEKS`, `TUBECTRL_TEST_HANG`, `TUBECTRL_TEST_BACK`,
`TUBECTRL_TEST_CLOSE`, `TUBECTRL_TEST_SHORTS_NEXT`, `TUBECTRL_SIGNIN_UA`, `TUBECTRL_WIDTHS=<s>`
(prints widgets that stick out past the window's edge), `TUBECTRL_TEST_SCROLL=<s>` (scrolls the
watch page to the end, prints how far and which gestures could take a swipe), `TUBECTRL_TEST_DESC=<s>`
(description sheet), `TUBECTRL_TEST_FRAMES=<s>` (scrolls the tab's list for 4 s and prints frame
times), `TUBECTRL_TEST_WEBLINKS=on|off`, `TUBECTRL_TEST_PROFILES=1` (lists the browsers and cookie
stores sign-in would read, without reading them), `TUBECTRL_BROWSER_DIRS`, `TUBECTRL_TEST_NO_BROWSER=1`; `CTRL_BLUR=0` (no blur), `CTRL_BLUR_RADIUS`.

## Licence

GPL-3.0-only. The like, dislike, subscriptions, bell and shield glyphs are Material Icons
(Apache 2.0). Not affiliated with YouTube or Google.

## Not possible on Phosh (and other limits)

Picture-in-picture doesn't exist on Phosh (no floating windows): TubeCtrl has its own mini player
inside the app instead, and background playback with lock-screen controls. Phosh has no share
sheet: Share copies the link. Linux picks one app for all https:// links, not one per site, so
"Web links too" makes TubeCtrl the handler of every web link and it hands non-YouTube links straight
to the browser that had them (turning it off gives them back). Downloads are intentionally not part
of TubeCtrl (streaming only). Writing comments, live chat, memberships, YouTube Music, and
age-restricted or members-only videos (they need a signed-in web player that YouTube guards with
"proof of origin" tokens) are not supported. Signing in goes through your web browser (or the TV
app's device code, or an embedded browser view that Google often refuses); Google could change what it
allows at any time; YouTube's terms don't allow third-party clients, so signing in is at your own
risk. The cookie import was tested with synthetic Firefox-family (cookies only in the write-ahead
log, as while the browser runs) and Chromium-family profiles (v10/v11 values, yt-dlp's test
vectors) and the signed-in calls against a mock; no real account
was used, so the first real sign-in is for you to check. YouTube can break the anonymous streams too; see "When YouTube changes something".
