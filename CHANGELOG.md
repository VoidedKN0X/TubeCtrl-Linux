# Changelog

What changed in each release of TubeCtrl for Linux, newest first. Every release on the [Releases page](https://github.com/VoidedKN0X/TubeCtrl-Linux/releases) has the same notes, with the download and its SHA-256.

This file follows the release list in the app's AppStream metadata (`data/com.vknxworks.TubeCtrl.metainfo.xml`), which is what GNOME Software shows.

## v1.1.24 (2027-01-02)

**Improved:** With the phone on its side and the keyboard open, a long title takes one line instead of two, and the field you type in stays in sight in a few more cases.

**Under the hood:** the libraries for the connection to the keyring are up to date. When YouTube sends TubeCtrl on to another address, that address is no longer told where it came from. A file that is being saved for the first time at the very moment it is read is no longer taken for a damaged one.

## v1.1.23 (2026-12-31)

**Fixed: videos that stayed black after a jump.** On the Fairphone 6, the video chip can fail with some videos after a jump. TubeCtrl then asked YouTube for the video again, got the same one, and the picture stayed black. Now the same video goes on in the processor from the place you jumped to, with your speed, sound track and subtitles, playing or paused as it was. The next video starts in the video chip again.

**Screen readers no longer end the app.** When a text with a link in it, such as a description, was changed or closed while a screen reader was on, TubeCtrl could end by itself a moment later. Nothing changes when no screen reader is used.

**Fixed: a rare crash.** TubeCtrl could, rarely, close by itself while a window to save a file closed.

The switch to the processor was seen on a Fairphone 6 with an earlier build of this change and a real error of the video chip: about 3 seconds black, then the picture was back, also after the next two jumps. With this version it was seen on a PC with the phone's system and an error made for the test: with another speed and sound track, with subtitles, paused, during a jump, while closing, with another video opened, and in Shorts with auto-scroll. Also on the PC: a description opened and closed eight times while a test program read it the way a screen reader does, a settings file saved, cancelled and replaced, and every page in German and French on a screen of 360 points. On a Fairphone 6 with this version: the update from 1.1.22 with a PIN, a wrong and the right PIN, three fresh starts, and two made-up videos with three jumps each, which stayed in the video chip. Not tried: videos from the real YouTube, a real screen reader on the phone, and a reader whose very first question to the app is what's under the finger, on a link; that may still go wrong.

## v1.1.22 (2026-12-31)

**Fixed:** **The small player over a page** is solid now. It let a little of what lies under it show through.

**The dislike button** showed "…" for as long as Return YouTube Dislike gave no answer, and for good when it had none. Now nothing stands there until there is a number, and the place for it is kept free, so nothing moves when it comes.

Tested on a PC with the phone's system and made-up data: the small player, light and dark, in normal and double text size; the dislike button without an answer, with a video the service doesn't know and with a number after six seconds; the pages in a window 360 px wide in larger text, in German and French; the player left alone for 30 seconds while playing. On a Fairphone 6: the small player with a video, the update from 1.1.21 with a PIN, a wrong and the right PIN. Not tried: Return YouTube Dislike's own server.

## v1.1.21 (2026-12-30)

**"Forgot PIN?"** now asks this phone's keyring first. When the keyring was shut and its question was closed or not answered, the library, the sign-in to YouTube and the cached pictures were deleted, and only then it turned out that the lock couldn't go. Now nothing is deleted until the keyring is open. (Found in tests on a PC with the phone's system.)

Tested on a PC with the phone's system and made-up data: "Forgot PIN?" refused at the phone's question, with the keyring's question closed, not answered for two minutes and answered after 25 seconds, and a PIN typed meanwhile, with the app's files compared before and after; the PIN page; the pages in a window 360 px wide, in normal and larger text, in German and French; the first pages left alone for 30 seconds. On a Fairphone 6: the update from 1.1.20 with a PIN, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the phone's own password prompt and fingerprint reader.

## v1.1.20 (2026-12-30)

**Very large text:** titles of videos get up to four lines, and the "Subscribe" button stands under a channel's name instead of squeezing it to a few letters a line. The hints in empty fields get smaller letters instead of being cut off, and of tabs and filters the chosen one is always in view.

**Screen readers:** the search field and the other fields are read out with their name.

**One line in About** ("ad-free, telemetry-free") was in English in every language; it's translated now.

Tested on a PC with the phone's system and a made-up YouTube: 41 pages, menus and small windows, light and dark, in normal and in very large text, in English, German and French, upright and on its side; the keyring shut, refused, asked again, and opened later, with a filled library and with a PIN, and with the newer keyring service oo7, new and moved over; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, without YouTube: the update from 1.1.19 with a PIN and a filled library, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the real YouTube, a real sign-in, the phone's own password prompt and fingerprint reader.

## v1.1.19 (2026-12-30)

**Links:** a link like `youtube:ID` opens its video now; the system handed such links to TubeCtrl, but it said it didn't know them.

**The phone's keyring still shut** (for example after a start unlocked by finger): a subscription, a saved video or a playlist added meanwhile is kept and written as soon as the keyring answers, and TubeCtrl says so. A PIN typed meanwhile waits for the answer and says that too, instead of failing after a few seconds; the keyring's password can be typed at leisure.

**Very large text:** titles of pages and of the sheets from the bottom, section names and the autoplay switch wrap instead of being cut off, and the name of the page in the tab bar fits.

Tested on a PC with the phone's system and a made-up YouTube: 41 pages, menus and small windows, light and dark, in normal and in very large text, in English, German and French, upright and on its side; the keyring shut, refused, and opened later, with and without a PIN: a channel and a playlist added meanwhile were there after the next start; the PIN page with a keyboard and by touch, "Forgot PIN?" refused and agreed to; 400 starts, half of them locked. On a Fairphone 6, without YouTube: the update from 1.1.18 with a PIN and a filled library, a wrong and the right PIN, "Forgot PIN?" refused, five starts while locked. Not tried: the real YouTube, a real sign-in, the phone's own password prompt and fingerprint reader.

## v1.1.18 (2026-12-30)

**Fixed:** a damaged thumbnail or channel picture could keep the phone busy for as long as TubeCtrl was open. TubeCtrl now leaves such a picture out. For the same reason it never shows JPEG XL pictures or drawings (SVG).

**Fixed:** with the phone on its side, "Wrong PIN" was out of sight when you had scrolled down to the last digits. The page now goes back to its top after a wrong PIN.

**Better:** long page titles, such as a playlist's name, may take three lines before they are cut.

Checked on a PC with the phone's system and made-up data: 17 pages in German and French with large text and with long names; damaged pictures in the subscriptions, in the search results and beside a video, with ordinary ones between them; the lock page on its side; 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated over 1.1.17 with an app PIN, and "Forgot PIN?" refused and confirmed with a stand-in for the phone's question. Not tried: YouTube itself, damaged pictures on the phone itself, the phone's own password question with a real password, and a real finger on the screen.

## v1.1.17 (2026-12-30)

**Changed:** "Forgot PIN?" on the lock screen asks for your phone's password before it erases anything. A wrong password, or closing the question, erases nothing.

**Fixed:** opened without a connection, Home says that it couldn't load and has "Retry". Before, it said "Nothing here yet" when your library was empty.

**Fixed:** a playlist with a long name shows the name beside the menu button. Before, it lay under the button and ran off the screen.

**Fixed:** with a keyboard, Enter on the PIN page always gives the PIN. With large text, titles and headings go over two lines.

**Texts:** Settings says that DeArrow's picture server gets the video's ID when you switch on DeArrow thumbnails.

Checked on a PC with the phone's system and a made-up stand-in for YouTube: Home without a connection with an empty library, with subscriptions and with a made-up account, "Retry" when the connection is back, and pulling down without a connection; playlists with long names at normal and large text; all pages at large text in German and French; "Forgot PIN?" with a wrong and a closed question, with a fingerprint during the question, and with two taps at once (nothing was erased each time), and confirmed (the library was gone); 400 starts one after another, half of them with the app lock on and half on one processor core. On a Fairphone 6: updated over 1.1.16 with an app PIN, "Forgot PIN?" refused and confirmed with a stand-in for the phone's question, Home without a connection, and a playlist with a long name. Not tried: YouTube itself, the phone's own password question with a real password, and a real finger on the screen.

## v1.1.16 (2026-12-29)

Swiping to the right over a video looks for a later moment, also with a quick swipe. Before, a quick swipe closed the video. Swiping from the edge of the screen still goes back.

Comments scroll when your finger starts on their text, and a description scrolls when it starts on a link. Before, the finger marked the text or held on to the link. With a mouse you still mark and copy text.

The strips beside the tab bar and the small player no longer swallow taps: what you see there opens, and the list scrolls from there.

Checked on a PC with the phone's system, a made-up YouTube and a stand-in for the touch screen: looking for a moment slowly and quickly in both directions, swiping back from the edge, scrolling comments and the description from their text and links, taps on a time and a #tag, the strips beside the tab bar, marking and copying text with the mouse, typing in low windows at normal and twice the text size, and 100 starts in a row. Checked on a Fairphone 6, also with a made-up YouTube: the update from 1.1.14 with an app PIN, a wrong PIN, a video, its description and its comments. Not tried: a real finger, and the real YouTube with an account.

## v1.1.15 (2026-12-29)

Swiping to the right over a video looks for a later moment, also with a quick swipe. Before, a quick swipe closed the video. Swiping from the edge of the screen still goes back.

Comments scroll when your finger starts on their text, and a description scrolls when it starts on a link. Before, the finger marked the text or held on to the link. With a mouse you still mark and copy text.

The strips beside the tab bar and the small player no longer swallow taps: what you see there opens, and the list scrolls from there.

Checked on a PC with the phone's system, a made-up YouTube and a stand-in for the touch screen: looking for a moment slowly and quickly in both directions, swiping back from the edge, scrolling comments and the description from their text and links, taps on a time and a #tag, the strips beside the tab bar, marking and copying text with the mouse, typing in low windows at normal and twice the text size, and 100 starts in a row. Checked on a Fairphone 6, also with a made-up YouTube: the update from 1.1.14 with an app PIN, a wrong PIN, a video, its description and its comments. Not tried: a real finger, and the real YouTube with an account.

## v1.1.14 (2026-12-29)

**New:** Shorts can be liked and disliked. Your own rating shows, the number goes along, another tap takes it back, and when YouTube refuses it the button goes back with YouTube's reason. A tap on the title or on "...more" opens the description, with the channel, the views, the date and the links.

**New:** "Auto-scroll Shorts", off at first: when a Short ends, the next one comes by itself. Switch it with the "Auto" button beside a Short or in Settings; where there is no room for the button it is in the "More" menu. It waits while a description, a menu or the lock is open, while you hold the Short, while it is paused and while another app is in front. Without a connection, and at the end of the list, the Short repeats.

**Better:** In the lists, a tap on a channel's picture opens that channel; before, it opened the video. Signed out, a tap on like or dislike says that you need to sign in; before, on a Short nothing happened. The description of a video opens at its beginning. A long press on a Short no longer pauses it. Holding a video that is only half in sight, at the edge of a list, opens its menu; before, it could open the video.

Checked on a PC with the phone's system and a made-up YouTube: likes and dislikes with slow, refused and missing answers and while swiping on, the description and the buttons at normal and twice the text size, upright, on the side and in low windows, auto-scroll with the lock, another app in front, no connection, a Short that can't be played and the end of the list, 70 Shorts in a row without the memory growing, and 100 starts in a row. Checked on a Fairphone 6, also with a made-up YouTube: the update from 1.1.13 with an app PIN, changing the PIN, likes, the description, a channel's picture and auto-scroll. Not tried: the real YouTube with an account, and turning the phone itself.

## v1.1.13 (2026-12-29)

**Better:** Typing with the phone on its side: when the keyboard leaves only a low strip of the window, the search keeps its field and the cursor in sight; the tab bar and the small player step aside meanwhile. A question you type in keeps the cursor when the keyboard opens.

With large text, long answers, a channel's line, Subscriptions, Library and empty pages are shown whole. The results of your last search leave the phone's memory when a new search starts.

The PIN of the app lock and your sign-in are kept more carefully: when the phone's storage is full or its keyring doesn't take a new PIN, TubeCtrl says so and your old PIN keeps working. Both also stay when the phone's keyring service, gnome-keyring, is replaced by its successor oo7. A rare case in which the app wouldn't have opened is gone; it was found by reading the code and never seen in TubeCtrl.

Found by testing on a PC with the phone's system, and checked there with made-up videos: typing in windows as low as the keyboard leaves, at normal and twice the text size, all pages upright and sideways, and 100 starts in a row. Checked on a Fairphone 6, also with made-up videos: the update from 1.1.12 with an app PIN and a stand-in for the fingerprint reader, a wrong PIN, and changing the PIN. Not tried: a real finger, and turning the phone itself.

## v1.1.12 (2026-12-27)

Subscribe on a channel in the search results subscribes; it opened the channel instead.
- **Fixed:** The history, Watch later and playlists loaded up to 300 pictures at once. They come as you scroll now.
- **Fixed:** The queue under a video no longer moves down when the comments button arrives.
- **Changed:** Manage, above your subscriptions, stays in view beside the channels. With large text it was cut off.

## v1.1.11 (2026-12-27)

When the app lock comes on while your PIN is being checked or while "Turn off app lock" is still at work, the lock now stays on and the PIN is asked again; before, the lock could go off anyway (found by reading the code). Unlocking with your fingerprint: the app asks for your finger on every lock while it is in front, stops asking when you leave it, and tries once more when another program has the reader. Before, the reader could stay busy after you left, so that nothing else could use it. When the app locks while you are changing your PIN and a finger opens it again, the current PIN is asked first once more; before, a new PIN could be set without it. When you turn on "Unlock with fingerprint" and leave Settings before you touch the reader, the question for your finger ends; before, it went on, and a later touch still turned it on. A setting you change now counts everywhere in the app at once. A picture that was only half saved, for example because the phone's storage was full, is no longer shown like that for days. With the app lock on, your YouTube sign-in is now locked with your PIN as well, from the first unlock after this update; with the lock off nothing changes. If the saved sign-in is damaged, the app says so and you can sign in again. When Google has ended a sign-in made with a code, it is asked for only once instead of at every request, and the app says once that you need to sign in again. The delete key of the PIN page has a name for screen readers. Short messages at the bottom are no longer broken inside a word, and long ones stay inside their frame. A list stays where it was after you do something with one of its videos. The next video of the queue starts with its title in view. A long press on a video in a sideways row only opens its menu; in 1.1.10 it could open the video too. With very large text, pages are no longer wider than the screen: long words go on a second line.

Checked on a PC with the phone's system and a made-up server: the pages at three text sizes in four languages, a sign-in that was ended and a new one after it, the lock coming on while the PIN is checked or changed, and the fingerprint with a stand-in reader, a damaged or deleted lock file, and the sign-in locked with the PIN. Checked on a Fairphone 6, without internet: the update keeps your PIN; a wrong PIN, changing the PIN, and the lock page in large text. Not tried: a real finger (so also not swiping a sideways row), a screen reader, "Like", and the buttons that open another app. No real account was used.

## v1.1.10 (2026-12-26)

**Fixed:** TubeCtrl now says so when something can't be saved, for example because the phone's storage is full, and tries again with the next change to your library. The PIN pages opened from Settings have a back button, and turning on fingerprint unlock asks for your PIN first. A page or video that another program asks for while TubeCtrl is locked waits until you unlock it, and only the last one asked for opens. Tried on the phone with made-up data and a stand-in for YouTube: a setting and a video for Watch later that couldn't be saved, saving the same video afterwards (still there after a restart), the PIN pages, and the update from 1.1.9 with a PIN. The fingerprint part was tried with a stand-in reader, not with a real finger.

## v1.1.9 (2026-12-26)

**Fixed:** After dragging the bar, a video goes to where you let go. It used to go on from an earlier place along the drag, while the time shown was the one you had chosen: seen on a phone with 1.1.8, for example 0:52 instead of 1:04, and right in this version, forward and back. With a proxy set on the phone (http_proxy), videos didn't play ("Playback got stuck"): the app hands the video to its player through an address on the phone itself, and that went to the proxy too. Seen on a phone with 1.1.8; they play now. Tried with stand-in videos on the phone, not with YouTube itself.

## v1.1.8 (2026-12-25)

**Fixed:** when the phone's keyring didn't answer, exporting your library could save a file without it, and restoring could report success although nothing was kept. Now neither happens in that state, and the app says why. A library you start while the keyring is silent is encrypted by itself once it answers; before, it could stay unencrypted. A damaged settings, library or lock file is kept under another name and you are told once; the app lock stays on. The keys of the PIN page no longer move when a message appears.

**New:** haptic feedback in the same places as the Android version. It follows the phone's own feedback setting.

Tested on a Fairphone 6 with a made-up library and stand-in answers: silent keyring, damaged lock files, closing while the keyring is silent, and updating from 1.1.7 with a PIN set. A damaged library and settings file were only tried in automatic tests. Not tested: real YouTube, signing in, playing a video. The haptics were checked without anyone feeling them on the phone.

## v1.1.7 (2026-12-24)

The three dots on a video open its menu again; they opened the video instead. A stream that can't be played says so in plain words. With the app lock on "As soon as you leave", opening a menu or a list no longer counts as leaving. Long explanations in the settings show whole, and the line under a video's title isn't bold any more.

## v1.1.6 (2026-12-24)

"Forgot PIN?" says exactly what is erased and asks twice, after your phone's password. After wrong PINs, a wait that is over no longer starts again when you open TubeCtrl again.

## v1.1.5 (2026-12-24)

When the phone's keyring doesn't answer at the start, TubeCtrl no longer treats you as signed out: it says so, tries again by itself, and your account and library come back when the keyring answers. Renewed sign-in cookies are all kept. A PIN that couldn't be checked is no longer called wrong and doesn't count.

## v1.1.4 (2026-12-23)

**New:** Shorts start with new ones when you open TubeCtrl again or come back after half an hour, and the ones you saw do not come first again. Before, closing the window could leave the old list in place. Swipe down on the first Short for new ones, or tap the open Shorts tab. Home, Subscriptions, channel tabs, search results and playlists refresh when you pull them down; the old list stays until the new one is there. Your library (watch history, subscriptions and playlists) is now encrypted with a key from the keyring; what you had is taken over at the first start. An older version cannot read it after that.

## v1.1.3 (2026-12-23)

The app lock's settings now say correctly that your phone checks the fingerprint. "Forgot PIN?" deletes the saved pictures before it takes the lock off.

## v1.1.2 (2026-12-23)

Error messages from the player code are in Dutch, French and German. The code for signing in on another device fits the screen (it ran off it), and the French lock title wraps.

## v1.1.1 (2026-12-22)

Home no longer stops after a few dozen videos: it was a fixed page (at most 24 recommendations, 6 from subscriptions, 8 related and 4 per Explore topic) and now goes on as you scroll. Signed in, YouTube's own Home feed continues under the page for as long as YouTube has more; signed out, where YouTube has no Home feed, it continues with more like the videos you watched last, the rest of your subscriptions' new videos and the rest of Explore, and says where that ends. Search results, channels, playlists, your account's lists and comments no longer end silently when a page fails or comes back empty: there is a Retry row, empty pages are skipped, and "That's all for now" only shows at the real end; related videos have Show more; Subscriptions (signed out) shows all the channel feeds give instead of 150. Long lists stay light: only the rows near the screen are kept (on the phone 15 to 40 rows whatever the length, memory level over 400 videos, a page arriving causes no stutter). Tapping the tab you are on goes back to the top. Tested on the phone with a local stand-in for YouTube and, signed out, with the real YouTube; not with a real account.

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
