# TubeCtrl for Linux phones

[![Tests](https://github.com/VoidedKN0X/TubeCtrl-Linux/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/VoidedKN0X/TubeCtrl-Linux/actions/workflows/ci.yml) [![Latest release](https://img.shields.io/github/v/release/VoidedKN0X/TubeCtrl-Linux?label=release)](https://github.com/VoidedKN0X/TubeCtrl-Linux/releases/latest) [![License: GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-blue)](LICENSE)

YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow built in, as a native
GTK4/libadwaita app for Linux phones (postmarketOS / Alpine, aarch64, Phosh), in English, Dutch,
French and German. A member of the VKNXWorks Ctrl series (Ctrl Tonal look, seed colour #F87171).

TubeCtrl talks to YouTube's own InnerTube API, the way NewPipe, yt-dlp and rustypipe do, and plays
the video's own streams with GStreamer. It never requests or plays an advert: the ad parts of
YouTube's answers are never read. No Google account is needed; signing in is optional.

## Screenshots

<p><img src="data/screenshots/1-search.png" width="200" alt="Search results"> <img src="data/screenshots/2-watch.png" width="200" alt="Watching a video"> <img src="data/screenshots/3-channel.png" width="200" alt="A channel"></p>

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
  tap to pause, like and dislike, the description, comments, share, subscribe; if you like, the next
  one comes by itself: "Auto-scroll Shorts"). Opening TubeCtrl again, or coming back
  to Shorts after half an hour, starts with new ones; those you saw don't come first again.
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

**Return YouTube Dislike** counts, and **DeArrow** titles and thumbnails (both off until you turn them on;
looked up by the same hash prefix, but the thumbnails' picture server gets the video's ID).

**Browsing**
- Tabs Home, Shorts, Subscriptions, Library on the floating Ctrl tab bar (icons only, the names as
  tooltips and for screen readers, so it fits a 360 px phone in every language), frosted like
  Android's: the page under the bar and the mini player is blurred (GTK has no backdrop-filter, so
  TubeCtrl draws that part of the page blurred itself, src/ui/blurbar.rs; the solid bar with
  Reduce transparency or the cairo renderer, or if frames ever get slow); You page; search button.
- Home: continue watching, your recommendations (signed in), new from your subscriptions, "Because
  you watched …" (related videos of the last one you watched) and Explore (YouTube's Music, Gaming,
  News, Sports and Live topic channels, in your region), with topic chips.
  Under them the page goes on as you scroll: signed in with YouTube's own Home feed for as long as
  it has more; signed out with more like what you watched, more from your subscriptions and more of
  Explore, and it says where those end. Tapping the tab you're on goes back to the top.
- Search with suggestions, your recent searches, and YouTube's filters (type, upload date, length,
  live/HD/4K/subtitles/Creative Commons, sort order); a pasted link opens directly.
- Channels: banner, picture, handle, subscribers, about, Subscribe, and the Videos, Shorts, Live and
  Playlists tabs; playlists with Play all and Save to your library; comments (top/newest, replies,
  pinned and creator hearts), read-only.
- Endless lists everywhere (the next page loads as you scroll). Pull a list down for new content:
  Home, Subscriptions, channel tabs, search results, playlists, and Shorts on the first one.

**Your library** (on this phone, ~/.local/share/tubectrl): subscriptions (feed from the channels'
RSS feeds, newest first), watch history with resume positions, your own playlists (rename, reorder,
delete), Watch later, saved YouTube playlists, searches. Import from YouTube Takeout
(subscriptions.csv, watch-history.json, playlist CSVs), NewPipe (subscriptions export), FreeTube,
LibreTube, or a TubeCtrl library file; export and restore the library. Notifications of new videos
for channels you ring the bell for (checked every 30 minutes, also with the window closed: an XDG
autostart entry with `--background`, only there while a bell is on). The library, and which Shorts
were shown (the last 500, only while Watch history is on), are encrypted (AES-256-GCM) with a key
kept in gnome-keyring; without a keyring they are ordinary files that only your user can read.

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
and Watch later act on your account. Two switches in Settings, both off unless you turn them on:
**Fetch videos with my account** (YouTube connection: videos are asked for as you, which gets around
YouTube's "Sign in to confirm you're not a bot" on VPNs; YouTube then sees which videos you play, as
in its own app) and **Sync watch history with YouTube** (both ways: what you watch here goes into
your YouTube history with how far you got, through the playback-tracking calls youtube.com and
yt-dlp's `--mark-watched` use, and what you watched on other devices shows in History here, with its
position; removing an entry, clearing or pausing the history asks whether to do the same on
YouTube). With both off, a video's streams and its watch page are asked for without the sign-in.
Ads stay off.

With "Fetch videos with my account", TubeCtrl runs YouTube's player JavaScript, as yt-dlp does: the
clients that accept an account scramble their stream addresses, and only that code unscrambles
them. The public player file is downloaded and run with yt-dlp's solver
([yt-dlp/ejs](https://github.com/yt-dlp/ejs), public domain) in a sandbox: a separate process with
the bare JavaScript engine of the system's WebKitGTK (no network, no files, no page, no cookies),
inside bubblewrap namespaces where available, with a memory and a time limit. It gets the player
code and the scrambled values, never anything of your account. No captcha is solved and no device
attestation is faked. The cookies or
tokens are kept only in the keyring (gnome-keyring), follow YouTube's cookie rotation, and are
deleted by Sign out (a TV token is also revoked). With the app lock on they are also encrypted
with a key that only your PIN or fingerprint opens, and are read after the first unlock. TubeCtrl never sees your password.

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

**Short vibrations** when you switch tabs, flip a switch, rate a video, subscribe or type your PIN;
a firmer one when you hold a video and after a wrong PIN. They follow the phone's own feedback
setting (feedbackd): on silent nothing vibrates. The app has no switch of its own for them.

**When YouTube changes something** (it changes InnerTube often): every answer is parsed by walking
it for the item shapes TubeCtrl knows (lockupViewModel, videoRenderer, shortsLockupViewModel,
tileRenderer, …) wherever they sit, so moved shelves and new wrappers don't break screens; the
streams come from several player clients tried in turn (visionos, ios_producer, android_vr, as in
yt-dlp 2026.12), each checked with one small range request, and the one that worked is tried first
next time; a bot check gets a new visitor ID and one more try; a newer client list can be dropped in
`~/.config/tubectrl/innertube.json` without a new build (see src/yt/clients.rs); and an optional
Piped or Invidious instance (Settings → YouTube connection) is asked when every client fails. With
Settings → Save playback diagnostics on (off by default), the playback log (Settings → Copy the
playback log) says which client was used.

## Install (on the phone)

**With apk (recommended).** Add the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk) to the phone once (three commands, in its README), then:

```sh
sudo apk add tubectrl
```

It installs in `/usr` with everything it needs, and updates with the rest of the system (`sudo apk upgrade`, or GNOME Software's updates).

**Or by hand, from a release:**

```sh
sudo apk add gtk4.0 libadwaita gnome-keyring webkit2gtk-6.0 gst-plugins-good gst-plugins-bad gst-libav gst-plugins-rs-gtk4 gst-plugins-rs-dav1d sqlite-libs
tar xzf TubeCtrl-Linux-*-aarch64-alpine.tar.gz && cd TubeCtrl-Linux-*-aarch64-alpine
sh install.sh
```

All of these are already on a Phosh install with the other Ctrl apps (webkit2gtk-6.0 is needed for
the Google sign-in page).

## Built by GitHub

**Built by GitHub, not on a personal computer.** Releases are built by [GitHub Actions](.github/workflows/ci.yml)
from the code in this repository, natively on aarch64 in Alpine edge, after the tests pass; the job that
builds has no secrets and the job that publishes runs none of the app's code.

**Check a download.** Compare `sha256sum TubeCtrl-Linux-<version>-aarch64-alpine.tar.gz` with the SHA-256 in
the release notes, and check where it was built with the [GitHub CLI](https://cli.github.com/):
`gh attestation verify TubeCtrl-Linux-<version>-aarch64-alpine.tar.gz -R VoidedKN0X/TubeCtrl-Linux --signer-workflow VoidedKN0X/ctrl-apk/.github/workflows/app-release.yml`
(the release workflow is shared by all Ctrl apps and lives in the Ctrl apk repository).

## Privacy

TubeCtrl has no server of its own and no analytics. It only talks to:

- **YouTube** and Google's sign-in (only if you sign in), and YouTube's picture and search-suggestion
  servers
- **SponsorBlock** (sponsor.ajay.app, or the mirror you enter), when it is on: the first four characters
  of a hash of the video's ID
- **DeArrow**, off until you turn its titles or thumbnails on: the same four characters, and with the
  thumbnails on, its picture server gets the video's ID
- **Return YouTube Dislike**, when it is on: the video's ID

The links on the You page and the links you tap open in your browser.

## Security

Found a security problem? Please don't open a public issue: [report it privately](https://github.com/VoidedKN0X/TubeCtrl-Linux/security/advisories/new). [SECURITY.md](SECURITY.md) says what counts, which versions get fixes and how releases are built and protected.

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
vectors). Signing in, liking, account-based fetching and history sync were built and tested with
made-up answers, against a local stand-in for YouTube (with YouTube's real player code). That a
liked Short reaches YouTube has been seen with TubeCtrl for Android, on a phone with a real account;
the rest is for you to check with yours. In rare cases YouTube restricts an account
used by an unofficial app; "Fetch videos with my account" makes that more likely than signing in alone. YouTube can break the anonymous streams too; see "When YouTube changes something".

Building from source and testing: see [DEVELOPMENT.md](DEVELOPMENT.md).

## Support the project

TubeCtrl is free and open source. If it's useful to you, you can support development on [GitHub Sponsors](https://github.com/sponsors/VoidedKN0X). Bugs and ideas are welcome in the [issue tracker](https://github.com/VoidedKN0X/TubeCtrl-Linux/issues). Starring the repo helps too.

## The Ctrl series

Native apps for self-hosted services and everyday tools, all with the same design. Most of them exist for Android and for Linux phones (postmarketOS / Phosh). The Android apps install from their Releases page or the [CtrlF-Droid](https://github.com/VoidedKN0X/CtrlF-Droid) F-Droid repo, the Linux apps with apk from the [Ctrl apk repository](https://github.com/VoidedKN0X/ctrl-apk).

| App | What it's for | Android | Linux |
| --- | --- | --- | --- |
| AdCtrl | Control your AdGuard Home DNS server | [AdCtrl](https://github.com/VoidedKN0X/AdCtrl) | [AdCtrl-Linux](https://github.com/VoidedKN0X/AdCtrl-Linux) |
| ArrCtrl | Radarr, Sonarr, Prowlarr, Bazarr, qBittorrent, autobrr and Cleanuparr in one app | [ArrCtrl](https://github.com/VoidedKN0X/ArrCtrl) | [ArrCtrl-Linux](https://github.com/VoidedKN0X/ArrCtrl-Linux) |
| AskCtrl | Chat with Claude, OpenAI and your own AI servers, with your own keys | [AskCtrl](https://github.com/VoidedKN0X/AskCtrl) | [AskCtrl-Linux](https://github.com/VoidedKN0X/AskCtrl-Linux) |
| AuthCtrl | Offline two-factor authenticator with an encrypted vault | [AuthCtrl](https://github.com/VoidedKN0X/AuthCtrl) | [AuthCtrl-Linux](https://github.com/VoidedKN0X/AuthCtrl-Linux) |
| BeamCtrl | TV remote for phones with an IR blaster | [BeamCtrl](https://github.com/VoidedKN0X/BeamCtrl) | – |
| BinCtrl | Waste collection calendar for Belgium, with reminders | [BinCtrl](https://github.com/VoidedKN0X/BinCtrl) | [BinCtrl-Linux](https://github.com/VoidedKN0X/BinCtrl-Linux) |
| CallCtrl | Phone app: dialer, call history and in-call screen | [CallCtrl](https://github.com/VoidedKN0X/CallCtrl) | – |
| CameraCtrl | Private camera with RAW (DNG) on every lens | [CameraCtrl](https://github.com/VoidedKN0X/CameraCtrl) | [CameraCtrl-Linux](https://github.com/VoidedKN0X/CameraCtrl-Linux) |
| ChatCtrl | Matrix chat client for matrix.org and self-hosted Synapse | [ChatCtrl](https://github.com/VoidedKN0X/ChatCtrl) | [ChatCtrl-Linux](https://github.com/VoidedKN0X/ChatCtrl-Linux) |
| ClockCtrl | Alarms, timers, stopwatch and world clock | [ClockCtrl](https://github.com/VoidedKN0X/ClockCtrl) | [ClockCtrl-Linux](https://github.com/VoidedKN0X/ClockCtrl-Linux) |
| ContactCtrl | Contacts: browse, edit, import and export | [ContactCtrl](https://github.com/VoidedKN0X/ContactCtrl) | – |
| CordCtrl | Unofficial, native Discord client | [CordCtrl](https://github.com/VoidedKN0X/CordCtrl) | [CordCtrl-Linux](https://github.com/VoidedKN0X/CordCtrl-Linux) |
| CraftyCtrl | Manage Minecraft servers on Crafty Controller | [CraftyCtrl](https://github.com/VoidedKN0X/CraftyCtrl) | [CraftyCtrl-Linux](https://github.com/VoidedKN0X/CraftyCtrl-Linux) |
| DateCtrl | Calendar for the calendars on your phone and your accounts | [DateCtrl](https://github.com/VoidedKN0X/DateCtrl) | [DateCtrl-Linux](https://github.com/VoidedKN0X/DateCtrl-Linux) |
| DiagCtrl | Offline phone tests and reports | [DiagCtrl](https://github.com/VoidedKN0X/DiagCtrl) | – |
| DocCtrl | Private, offline viewer for PDFs, e-books and comics | [DocCtrl](https://github.com/VoidedKN0X/DocCtrl) | [DocCtrl-Linux](https://github.com/VoidedKN0X/DocCtrl-Linux) |
| FilesCtrl | File manager with NFS, SMB, SFTP, FTP and WebDAV | [FilesCtrl](https://github.com/VoidedKN0X/FilesCtrl) | [FilesCtrl-Linux](https://github.com/VoidedKN0X/FilesCtrl-Linux) |
| FluxCtrl | Native Fluxer chat client with voice and video calls | [FluxCtrl](https://github.com/VoidedKN0X/FluxCtrl) | [FluxCtrl-Linux](https://github.com/VoidedKN0X/FluxCtrl-Linux) |
| FrigateCtrl | Watch and review your Frigate NVR cameras | [FrigateCtrl](https://github.com/VoidedKN0X/FrigateCtrl) | [FrigateCtrl-Linux](https://github.com/VoidedKN0X/FrigateCtrl-Linux) |
| GalleryCtrl | Private, offline gallery with an encrypted vault | [GalleryCtrl](https://github.com/VoidedKN0X/GalleryCtrl) | [GalleryCtrl-Linux](https://github.com/VoidedKN0X/GalleryCtrl-Linux) |
| HomeCtrl | Native app for your Home Assistant | [HomeCtrl](https://github.com/VoidedKN0X/HomeCtrl) | [HomeCtrl-Linux](https://github.com/VoidedKN0X/HomeCtrl-Linux) |
| ImmichCtrl | Photos and backup for your Immich server | [ImmichCtrl](https://github.com/VoidedKN0X/ImmichCtrl) | [ImmichCtrl-Linux](https://github.com/VoidedKN0X/ImmichCtrl-Linux) |
| JellyCtrl | Movies, shows, music and Live TV from Jellyfin | [JellyCtrl](https://github.com/VoidedKN0X/JellyCtrl) | [JellyCtrl-Linux](https://github.com/VoidedKN0X/JellyCtrl-Linux) |
| LijnCtrl | Live De Lijn bus and tram departures | [LijnCtrl](https://github.com/VoidedKN0X/LijnCtrl) | [LijnCtrl-Linux](https://github.com/VoidedKN0X/LijnCtrl-Linux) |
| LinkCtrl | Connect your phone and computer (KDE Connect) | [LinkCtrl](https://github.com/VoidedKN0X/LinkCtrl) | [LinkCtrl-Linux](https://github.com/VoidedKN0X/LinkCtrl-Linux) |
| LumenCtrl | Private, offline photo and video editor | [LumenCtrl](https://github.com/VoidedKN0X/LumenCtrl) | [LumenCtrl-Linux](https://github.com/VoidedKN0X/LumenCtrl-Linux) |
| MailCtrl | Email for Gmail and Proton Mail | [MailCtrl](https://github.com/VoidedKN0X/MailCtrl) | [MailCtrl-Linux](https://github.com/VoidedKN0X/MailCtrl-Linux) |
| MapsCtrl | Private, offline maps and navigation | [MapsCtrl](https://github.com/VoidedKN0X/MapsCtrl) | [MapsCtrl-Linux](https://github.com/VoidedKN0X/MapsCtrl-Linux) |
| MemoCtrl | Notes on your Memos server | [MemoCtrl](https://github.com/VoidedKN0X/MemoCtrl) | [MemoCtrl-Linux](https://github.com/VoidedKN0X/MemoCtrl-Linux) |
| NaviCtrl | Music player for Navidrome servers | [NaviCtrl](https://github.com/VoidedKN0X/NaviCtrl) | [NaviCtrl-Linux](https://github.com/VoidedKN0X/NaviCtrl-Linux) |
| NtfyCtrl | Shared ntfy push service for the Ctrl apps, with topics and history | – | [NtfyCtrl-Linux](https://github.com/VoidedKN0X/NtfyCtrl-Linux) |
| PaperCtrl | Scan and browse documents on Paperless-ngx | [PaperCtrl](https://github.com/VoidedKN0X/PaperCtrl) | [PaperCtrl-Linux](https://github.com/VoidedKN0X/PaperCtrl-Linux) |
| PrintCtrl | Bambu Lab printers through Bambuddy, and Spoolman spools | [PrintCtrl](https://github.com/VoidedKN0X/PrintCtrl) | [PrintCtrl-Linux](https://github.com/VoidedKN0X/PrintCtrl-Linux) |
| ProxCtrl | Manage your Proxmox VE server | [ProxCtrl](https://github.com/VoidedKN0X/ProxCtrl) | [ProxCtrl-Linux](https://github.com/VoidedKN0X/ProxCtrl-Linux) |
| RecorderCtrl | Private, offline voice recorder | [RecorderCtrl](https://github.com/VoidedKN0X/RecorderCtrl) | [RecorderCtrl-Linux](https://github.com/VoidedKN0X/RecorderCtrl-Linux) |
| ReelCtrl | Video and music player for the files on your phone and network streams | [ReelCtrl](https://github.com/VoidedKN0X/ReelCtrl) | [ReelCtrl-Linux](https://github.com/VoidedKN0X/ReelCtrl-Linux) |
| RideCtrl | Offline maintenance, fuel and mod log for your vehicles | [RideCtrl](https://github.com/VoidedKN0X/RideCtrl) | [RideCtrl-Linux](https://github.com/VoidedKN0X/RideCtrl-Linux) |
| SeerrCtrl | Request movies and shows on Seerr / Jellyseerr | [SeerrCtrl](https://github.com/VoidedKN0X/SeerrCtrl) | [SeerrCtrl-Linux](https://github.com/VoidedKN0X/SeerrCtrl-Linux) |
| SendCtrl | Send files and text to nearby devices with LocalSend | [SendCtrl](https://github.com/VoidedKN0X/SendCtrl) | [SendCtrl-Linux](https://github.com/VoidedKN0X/SendCtrl-Linux) |
| ShutterCtrl | Remote control and photo transfer for Canon cameras | [ShutterCtrl](https://github.com/VoidedKN0X/ShutterCtrl) | – |
| SkyCtrl | Weather, air quality, pollen and warnings for your places | [SkyCtrl](https://github.com/VoidedKN0X/SkyCtrl) | [SkyCtrl-Linux](https://github.com/VoidedKN0X/SkyCtrl-Linux) |
| SoundCtrl | JBL headphones and speakers, without the account | [SoundCtrl](https://github.com/VoidedKN0X/SoundCtrl) | – |
| SumCtrl | Offline calculator, unit converter and work tools | [SumCtrl](https://github.com/VoidedKN0X/SumCtrl) | [SumCtrl-Linux](https://github.com/VoidedKN0X/SumCtrl-Linux) |
| SynapseCtrl | Administer your Matrix Synapse server | [SynapseCtrl](https://github.com/VoidedKN0X/SynapseCtrl) | [SynapseCtrl-Linux](https://github.com/VoidedKN0X/SynapseCtrl-Linux) |
| TalkCtrl | Cardo intercom settings, radio and updates | [TalkCtrl](https://github.com/VoidedKN0X/TalkCtrl) | – |
| TapoCtrl | Tapo plugs, bulbs and cameras on your home network | [TapoCtrl](https://github.com/VoidedKN0X/TapoCtrl) | [TapoCtrl-Linux](https://github.com/VoidedKN0X/TapoCtrl-Linux) |
| TextCtrl | Private SMS and MMS messaging | [TextCtrl](https://github.com/VoidedKN0X/TextCtrl) | – |
| TrueCtrl | Monitor and manage your TrueNAS server | [TrueCtrl](https://github.com/VoidedKN0X/TrueCtrl) | [TrueCtrl-Linux](https://github.com/VoidedKN0X/TrueCtrl-Linux) |
| **TubeCtrl** (this app) | YouTube without ads, with SponsorBlock, Return YouTube Dislike and DeArrow | [TubeCtrl](https://github.com/VoidedKN0X/TubeCtrl) | [TubeCtrl-Linux](https://github.com/VoidedKN0X/TubeCtrl-Linux) |
| VaultCtrl | Bitwarden and Vaultwarden password manager | [VaultCtrl](https://github.com/VoidedKN0X/VaultCtrl) | [VaultCtrl-Linux](https://github.com/VoidedKN0X/VaultCtrl-Linux) |
| WakeCtrl | Keep the screen awake, per app or while charging | [WakeCtrl](https://github.com/VoidedKN0X/WakeCtrl) | – |
| WrtCtrl | Manage your OpenWrt router | [WrtCtrl](https://github.com/VoidedKN0X/WrtCtrl) | [WrtCtrl-Linux](https://github.com/VoidedKN0X/WrtCtrl-Linux) |

## License

GPL-3.0-only. The like, dislike, subscriptions, bell and shield glyphs are Material Icons
(Apache 2.0). Not affiliated with YouTube or Google.
