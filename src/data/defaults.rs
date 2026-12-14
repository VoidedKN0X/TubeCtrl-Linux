// SPDX-License-Identifier: GPL-3.0-only
//! TubeCtrl as the phone's app for YouTube links, through the same defaults GNOME Settings uses
//! (the user's mimeapps.list):
//! - vnd.youtube: and youtube: links (what apps and web pages use to open "the YouTube app");
//! - optionally web links too. Linux picks one app for all https:// links, not per site, so
//!   TubeCtrl then takes every web link, opens youtube.com, youtu.be and m.youtube.com ones
//!   itself and hands all others straight to the browser that had them before.
//!
//! The installed desktop entry declares only the vnd.youtube: and youtube: schemes, so GIO never
//! picks TubeCtrl as the web browser by itself. "Web links too" writes a second, hidden entry
//! (com.vknxworks.TubeCtrl.WebLinks.desktop in ~/.local/share/applications) that declares http and
//! https, and makes that the default through GIO; turning it off gives the links back to the
//! browser that had them and deletes that entry.

use gtk::gio;
use gtk::prelude::*;

const APP_SCHEMES: [&str; 2] = ["x-scheme-handler/vnd.youtube", "x-scheme-handler/youtube"];
const WEB_SCHEMES: [&str; 2] = ["x-scheme-handler/https", "x-scheme-handler/http"];

fn my_id() -> String {
    format!("{}.desktop", crate::APP_ID)
}

/// The hidden entry that takes web links (only there while "Web links too" is on).
fn web_id() -> String {
    format!("{}.WebLinks.desktop", crate::APP_ID)
}

fn web_file() -> std::path::PathBuf {
    gtk::glib::user_data_dir().join("applications").join(web_id())
}

fn is_mine(id: &str) -> bool {
    id == my_id() || id == web_id()
}

fn find_app(id: &str) -> Option<gio::AppInfo> {
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id))
}

fn me() -> Option<gio::AppInfo> {
    let id = my_id();
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id))
}

fn default_id(ty: &str) -> Option<String> {
    gio::AppInfo::default_for_type(ty, false).and_then(|a| a.id()).map(|s| s.to_string())
}

/// The app that has https links now (tests).
pub fn web_default() -> Option<String> {
    default_id(WEB_SCHEMES[0])
}

/// TubeCtrl opens vnd.youtube: links now.
pub fn is_default() -> bool {
    default_id(APP_SCHEMES[0]).is_some_and(|x| x == my_id())
}

/// TubeCtrl takes web links now (and passes the others on).
pub fn takes_web_links() -> bool {
    default_id(WEB_SCHEMES[0]).is_some_and(|x| is_mine(&x))
}

/// Makes TubeCtrl the app for YouTube app links. False when its desktop entry isn't installed.
pub fn make_default() -> bool {
    let Some(app) = me() else { return false };
    APP_SCHEMES.iter().all(|t| app.set_as_default_for_type(t).is_ok())
}

/// Web links: on remembers the browser that had them, writes the hidden web-links entry and makes
/// it the default (once GIO has seen the new file); off gives them back to that browser and
/// deletes the entry.
pub fn set_web_links(on: bool) -> bool {
    if on {
        if let Some(prev) = default_id(WEB_SCHEMES[0]).filter(|p| !is_mine(p)) {
            crate::data::prefs::update(|p| p.browser_id = prev);
        }
        let exe = crate::exe_path();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=TubeCtrl (web links)\nExec={exe} %U\nIcon={id}\nTerminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/https;x-scheme-handler/http;\n",
            id = crate::APP_ID
        );
        let f = web_file();
        if let Some(d) = f.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        if std::fs::write(&f, entry).is_err() {
            return false;
        }
        // GIO notices new entries through a file monitor: try a few times.
        let tries = std::rc::Rc::new(std::cell::Cell::new(0));
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(300), move || {
            tries.set(tries.get() + 1);
            if let Some(app) = find_app(&web_id()) {
                for t in WEB_SCHEMES {
                    if let Err(e) = app.set_as_default_for_type(t) {
                        tracing::warn!("web links: {e}");
                    }
                }
                return gtk::glib::ControlFlow::Break;
            }
            if tries.get() > 20 {
                tracing::warn!("web links: GIO doesn't see {}", web_id());
                return gtk::glib::ControlFlow::Break;
            }
            gtk::glib::ControlFlow::Continue
        });
        true
    } else {
        let id = crate::data::prefs::load().browser_id;
        let browser = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id.as_str() && !is_mine(&x)));
        let ok = match browser {
            Some(b) => WEB_SCHEMES.iter().all(|t| b.set_as_default_for_type(t).is_ok()),
            None => {
                // No browser remembered: just stop being the default.
                for t in WEB_SCHEMES {
                    for app in [me(), find_app(&web_id())].into_iter().flatten() {
                        let _ = app.remove_supports_type(t);
                    }
                }
                true
            }
        };
        let _ = std::fs::remove_file(web_file());
        ok
    }
}

/// 1.0.0 declared http and https in TubeCtrl's own entry. If you had "Web links too" on then,
/// move them to the hidden entry (nothing changes when another app has them).
pub fn migrate() {
    if default_id(WEB_SCHEMES[0]).is_some_and(|x| x == my_id()) {
        tracing::info!("web links: moving to {}", web_id());
        set_web_links(true);
    } else if std::fs::read_to_string(web_file()).is_ok_and(|s| s.contains(" (deleted)")) {
        set_web_links(true);
    }
}

/// Opens a link that isn't YouTube's in the browser (the one that had web links before TubeCtrl
/// took them, else whatever else handles them).
pub fn forward_to_browser(uri: &str) -> bool {
    let id = crate::data::prefs::load().browser_id;
    let browser = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id.as_str() && !is_mine(&x))).or_else(|| {
        gio::AppInfo::all_for_type(WEB_SCHEMES[0]).into_iter().find(|a| a.id().is_some_and(|x| !is_mine(&x)))
    });
    match browser {
        Some(b) => b.launch_uris(&[uri], None::<&gio::AppLaunchContext>).is_ok(),
        None => false,
    }
}
