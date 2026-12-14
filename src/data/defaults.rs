// SPDX-License-Identifier: GPL-3.0-only
//! TubeCtrl as the phone's app for YouTube links, through the same defaults GNOME Settings uses
//! (the user's mimeapps.list):
//! - vnd.youtube: and youtube: links (what apps and web pages use to open "the YouTube app");
//! - optionally web links too. Linux picks one app for all https:// links, not per site, so
//!   TubeCtrl then takes every web link, opens youtube.com, youtu.be and m.youtube.com ones
//!   itself and hands all others straight to the browser that had them before.

use gtk::gio;
use gtk::prelude::*;

const APP_SCHEMES: [&str; 2] = ["x-scheme-handler/vnd.youtube", "x-scheme-handler/youtube"];
const WEB_SCHEMES: [&str; 2] = ["x-scheme-handler/https", "x-scheme-handler/http"];

fn my_id() -> String {
    format!("{}.desktop", crate::APP_ID)
}

fn me() -> Option<gio::AppInfo> {
    let id = my_id();
    gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id))
}

fn default_id(ty: &str) -> Option<String> {
    gio::AppInfo::default_for_type(ty, false).and_then(|a| a.id()).map(|s| s.to_string())
}

/// TubeCtrl opens vnd.youtube: links now.
pub fn is_default() -> bool {
    default_id(APP_SCHEMES[0]).is_some_and(|x| x == my_id())
}

/// TubeCtrl takes web links now (and passes the others on).
pub fn takes_web_links() -> bool {
    default_id(WEB_SCHEMES[0]).is_some_and(|x| x == my_id())
}

/// Makes TubeCtrl the app for YouTube app links. False when its desktop entry isn't installed.
pub fn make_default() -> bool {
    let Some(app) = me() else { return false };
    APP_SCHEMES.iter().all(|t| app.set_as_default_for_type(t).is_ok())
}

/// Web links: on remembers the browser that had them and takes them; off gives them back.
pub fn set_web_links(on: bool) -> bool {
    if on {
        let Some(app) = me() else { return false };
        if let Some(prev) = default_id(WEB_SCHEMES[0]).filter(|p| *p != my_id()) {
            crate::data::prefs::update(|p| p.browser_id = prev);
        }
        WEB_SCHEMES.iter().all(|t| app.set_as_default_for_type(t).is_ok())
    } else {
        let id = crate::data::prefs::load().browser_id;
        let browser = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id.as_str()));
        match browser {
            Some(b) => WEB_SCHEMES.iter().all(|t| b.set_as_default_for_type(t).is_ok()),
            None => {
                // No browser remembered: just stop being the default.
                if let Some(app) = me() {
                    for t in WEB_SCHEMES {
                        let _ = app.remove_supports_type(t);
                        let _ = gio::AppInfo::reset_type_associations(t);
                    }
                }
                true
            }
        }
    }
}

/// Opens a link that isn't YouTube's in the browser (the one that had web links before TubeCtrl
/// took them, else whatever else handles them).
pub fn forward_to_browser(uri: &str) -> bool {
    let id = crate::data::prefs::load().browser_id;
    let mine = my_id();
    let browser = gio::AppInfo::all().into_iter().find(|a| a.id().is_some_and(|x| x == id.as_str() && x != mine)).or_else(|| {
        gio::AppInfo::all_for_type(WEB_SCHEMES[0]).into_iter().find(|a| a.id().is_some_and(|x| x != mine))
    });
    match browser {
        Some(b) => b.launch_uris(&[uri], None::<&gio::AppLaunchContext>).is_ok(),
        None => false,
    }
}
