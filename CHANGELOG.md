# Changelog

What changed in each release of TubeCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/TubeCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.TubeCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.0.9 (2026-12-18)

Signed in to YouTube: what you watch is only sent to your account when you turn on the new switch "Sync watch history with YouTube" in Settings. Until now it was sent whenever Watch history was on, although that says "on this phone only". If you used it to resume on other devices, switch it on once.

## v1.0.8 (2026-12-17)

Fixes TubeCtrl 1.0.7 playing without sound: the app could leave its sound muted in the phone's sound settings, and it stayed that way at every start. The sound comes back by itself with this version, and the app no longer touches that setting.

## v1.0.7 (2026-12-17)

Choosing a video quality, sound only or a dubbed track no longer crashes the app. Swiping between Shorts no longer shows the previous video and a black flash: the next one's picture stays until it plays. Videos at 480p no longer hang when you resume or seek, and when YouTube refuses a video the app tries another way by itself. Home says so when YouTube can't be reached, and messages appear above the tab bar. The app lock is harder to get around: it stays on when its settings file is removed, locks with the phone's screen (not while something plays), and Forgot PIN asks for the phone's password first. The Google sign-in page only opens Google's and YouTube's own pages.

## v1.0.6 (2026-12-16)

Final review on a real phone: layout and text fixes (labels no longer cut off, in all four languages), lower idle CPU use where found, and screenshots for GNOME Software. Details in the commits.

## v1.0.5 (2026-12-15)

The floating tab bar sits lower: 12 px above the bottom edge instead of higher up, with lists, mini player, buttons and toasts moved along.

## v1.0.4 (2026-12-15)

Fixes from a security review and testing on a real phone: the app lock checks one PIN at a time (also for Enter on a keyboard), plus app-specific fixes listed in the commits.

## v1.0.3 (2026-12-15)

Full review: memory leaks fixed, lower idle battery use, smoother scrolling with the Android blur, text grows with the system text size, no keyboard popping up on page open, a "Run in the background" switch where the app can run in the background, translations and dates in your language, and many smaller look and stability fixes.

## v1.0.2 (2026-12-14)

Fixes the crash on every swipe introduced in 1.0.1.

## v1.0.1 (2026-12-14)

Sharp 16:9 thumbnails like the YouTube app (and 9:16 Shorts); the watch page scrolls (description, comments, related videos); icons-only tab bar and a mini player that fit the screen; frosted blur behind the bars; background play is now a setting, off by default (closing the window stops playback); sign in with your email in your default browser (Firefox and Chromium families), the TV code stays as a second option; TubeCtrl no longer claims web links unless you turn that on.

## v1.0.0 (2026-12-14)

First release.
