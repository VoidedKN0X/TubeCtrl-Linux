// SPDX-License-Identifier: GPL-3.0-only
//! New-video notifications for the channels you rang the bell for: every 30 minutes their RSS
//! feeds are checked and each new upload becomes a notification (tap it to watch). TubeCtrl
//! starts itself at login without a window for this (an XDG autostart entry with --background,
//! only there while at least one bell is on) and keeps running in the background.

use std::collections::HashMap;

use gtk::gio;
use gtk::prelude::*;

use super::library;

const EVERY_SECS: u32 = 30 * 60;

fn state_path() -> std::path::PathBuf {
    library::data_dir().join("notifier.json")
}

thread_local! {
    /// Counts [forget]: a check that was still running then writes nothing any more.
    static FORGOTTEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Which channels had a bell and what was seen of them (Forgot PIN); the login entry goes too.
pub fn forget() {
    FORGOTTEN.set(FORGOTTEN.get() + 1);
    let _ = std::fs::remove_file(state_path());
    sync_autostart();
}

/// Any channel has its bell on.
pub fn wanted() -> bool {
    // (A library that can't be opened yet says nothing: the login entry knows there was a bell.)
    crate::data::prefs::load().run_in_background && (library::with(|l| l.subscriptions.iter().any(|s| s.notify)) || (library::locked() && autostart_path().exists()))
}

fn autostart_path() -> std::path::PathBuf {
    gtk::glib::user_config_dir().join("autostart").join(format!("{}.desktop", crate::APP_ID))
}

/// Puts the autostart entry in place while a bell is on, and takes it away when none is.
/// A test instance never touches it.
pub fn sync_autostart() {
    if crate::test_mode() {
        return;
    }
    let p = autostart_path();
    if wanted() {
        let exe = crate::exe_path();
        let body = format!("[Desktop Entry]\nType=Application\nName=TubeCtrl\nComment=New videos from channels you ring the bell for\nExec={exe} --background\nIcon={}\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n", crate::APP_ID);
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = std::fs::write(&p, body);
    } else {
        let _ = std::fs::remove_file(&p);
    }
    start();
}

thread_local! {
    static RUNNING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Checks now and every 30 minutes while a bell is on.
pub fn start() {
    if !wanted() || RUNNING.with(|r| r.replace(true)) {
        return;
    }
    gtk::glib::timeout_add_seconds_local_once(60, check);
    gtk::glib::timeout_add_seconds_local(EVERY_SECS, || {
        if !wanted() {
            RUNNING.with(|r| r.set(false));
            return gtk::glib::ControlFlow::Break;
        }
        check();
        gtk::glib::ControlFlow::Continue
    });
}

fn check() {
    library::try_again();
    let subs: Vec<(String, String)> = library::with(|l| l.subscriptions.iter().filter(|s| s.notify).map(|s| (s.id.clone(), s.name.clone())).collect());
    if subs.is_empty() {
        return;
    }
    let run = FORGOTTEN.get();
    crate::rt::spawn_local(async move {
        let mut seen: HashMap<String, i64> = std::fs::read(state_path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let ids: Vec<String> = subs.iter().map(|s| s.0.clone()).collect();
        let feeds = crate::rt::run(async move {
            let mut out = vec![];
            for id in ids {
                if let Ok(v) = crate::yt::feed::channel(&id).await {
                    out.push((id, v));
                }
            }
            out
        })
        .await;
        if run != FORGOTTEN.get() {
            return;
        }
        let app = gio::Application::default();
        for (id, videos) in feeds {
            let newest = videos.iter().filter_map(|v| v.published_at).max().unwrap_or(0);
            let since = seen.get(&id).copied();
            if let Some(since) = since {
                for v in videos.iter().filter(|v| v.published_at.unwrap_or(0) > since).take(3) {
                    if let Some(app) = &app {
                        let n = gio::Notification::new(&v.channel);
                        n.set_body(Some(&v.title));
                        n.set_default_action_and_target_value("app.open", Some(&format!("watch/{}", v.id).to_variant()));
                        app.send_notification(Some(&format!("new-{}", v.id)), &n);
                    }
                }
            }
            if newest > 0 {
                seen.insert(id, newest.max(since.unwrap_or(0)));
            }
        }
        // Only channels whose bell is still on: the library may have been erased meanwhile.
        seen.retain(|id, _| library::with(|l| l.subscriptions.iter().any(|s| s.notify && s.id == *id)));
        if seen.is_empty() {
            forget();
        } else if let Ok(j) = serde_json::to_vec(&seen) {
            let _ = std::fs::write(state_path(), j);
        }
    });
}
