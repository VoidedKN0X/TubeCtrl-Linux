// SPDX-License-Identifier: GPL-3.0-only
//! Backups and imports:
//! - the settings as a small JSON file ("tubectrl-settings"): never the app lock or its PIN;
//! - your library (subscriptions, history, playlists, Watch later) as a JSON file, to move it to
//!   another phone or keep it safe;
//! - importing a library from YouTube Takeout, NewPipe, FreeTube, LibreTube or such a file.

use adw::prelude::*;
use serde_json::{Value, json};

use crate::data::{import, library, prefs::{self, Prefs}};
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

pub const FORMAT: &str = "tubectrl-settings";
pub const VERSION: i64 = 1;
pub const MAX_BYTES: u64 = 128 * 1024;
const LIBRARY_MAX_BYTES: u64 = 64 * 1024 * 1024;

/// The settings file's text (without the app lock's timeout and the remembered browser).
pub fn write(p: &Prefs, created_at: &str) -> String {
    let mut v = serde_json::to_value(p).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("lock_timeout");
        o.remove("browser_id");
    }
    serde_json::to_string_pretty(&json!({"format": FORMAT, "version": VERSION, "appVersion": env!("CARGO_PKG_VERSION"), "createdAt": created_at, "settings": v})).unwrap_or_default()
}

#[derive(Debug, PartialEq)]
pub enum ReadError {
    NotValid,
    TooNew,
}

/// `current` with the file's settings (unknown or odd values are left as they are).
pub fn read(text: &str, current: &Prefs) -> Result<Prefs, ReadError> {
    let root: Value = serde_json::from_str(text).map_err(|_| ReadError::NotValid)?;
    if root.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(ReadError::NotValid);
    }
    match root.get("version").and_then(Value::as_i64) {
        Some(v) if v > VERSION => return Err(ReadError::TooNew),
        Some(v) if v >= 1 => {}
        _ => return Err(ReadError::NotValid),
    }
    let Some(settings) = root.get("settings").and_then(Value::as_object) else { return Err(ReadError::NotValid) };
    let mut merged = serde_json::to_value(current).map_err(|_| ReadError::NotValid)?;
    for (k, v) in settings {
        if k == "lock_timeout" || k == "browser_id" {
            continue;
        }
        if let Some(cur) = merged.get(k) {
            // Only values of the same kind (a number stays a number).
            let same = std::mem::discriminant(cur) == std::mem::discriminant(v);
            if same {
                merged[k] = v.clone();
            }
        }
    }
    let mut p: Prefs = serde_json::from_value(merged).map_err(|_| ReadError::NotValid)?;
    // Values the screens don't offer go back to what they were.
    if !prefs::QUALITIES.contains(&p.quality_wifi) {
        p.quality_wifi = current.quality_wifi;
    }
    if !prefs::QUALITIES.contains(&p.quality_mobile) {
        p.quality_mobile = current.quality_mobile;
    }
    if !prefs::SPEEDS.iter().any(|s| (s - p.default_speed).abs() < 0.001) {
        p.default_speed = current.default_speed;
    }
    if !["h264", "av1", "any"].contains(&p.codec.as_str()) {
        p.codec = current.codec.clone();
    }
    if !p.fallback_instance.is_empty() && !p.fallback_instance.starts_with("https://") {
        p.fallback_instance = current.fallback_instance.clone();
    }
    if !p.sb_server.is_empty() && !p.sb_server.starts_with("https://") {
        p.sb_server = current.sb_server.clone();
    }
    p.lock_timeout = current.lock_timeout.clone();
    p.browser_id = current.browser_id.clone();
    Ok(p)
}

fn now_iso() -> String {
    gtk::glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn today() -> String {
    gtk::glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default()
}

fn save_file(win: &Window, title: &str, name: &str, text: String, done: &'static str) {
    let d = gtk::FileDialog::builder().title(title).modal(true).build();
    d.set_initial_name(Some(name));
    crate::ui::lock::expect_return();
    let w = win.clone();
    d.save(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let ok = file.path().is_some_and(|path| crate::data::save_as::write(&path, text.as_bytes()).is_ok());
        w.toast(if ok { done } else { t("Couldn't save the file") });
    });
}

fn open_file(win: &Window, title: &str, json_only: bool, max: u64, then: impl Fn(String, String) + 'static) {
    let d = gtk::FileDialog::builder().title(title).modal(true).build();
    if json_only {
        let filter = gtk::FileFilter::new();
        filter.add_mime_type("application/json");
        filter.add_pattern("*.json");
        filter.set_name(Some("JSON"));
        let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        d.set_filters(Some(&filters));
    }
    crate::ui::lock::expect_return();
    let w = win.clone();
    d.open(Some(win.widget()), gtk::gio::Cancellable::NONE, move |r| {
        let Ok(file) = r else { return };
        let Some(path) = file.path() else { return };
        if std::fs::metadata(&path).map(|m| m.len() > max).unwrap_or(true) {
            w.toast(t("That file is too big"));
            return;
        }
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match std::fs::read_to_string(&path) {
            Ok(text) => then(name, text),
            Err(_) => w.toast(t("Couldn't read that file")),
        }
    });
}

pub fn save(win: &Window) {
    save_file(win, t("Save settings to a file"), &format!("tubectrl-settings-{}.json", today()), write(&prefs::load(), &now_iso()), t("Settings saved"));
}

pub fn restore(win: &Window) {
    let w = win.clone();
    open_file(win, t("Restore settings from a file"), true, MAX_BYTES, move |_, text| match read(&text, &prefs::load()) {
        Err(e) => w.toast(if e == ReadError::TooNew { t("That settings file was made by a newer TubeCtrl. Update the app first.") } else { t("That isn't a TubeCtrl settings file") }),
        Ok(p) => {
            if p == prefs::load() {
                w.toast(t("Your settings are already the same as in that file"));
                return;
            }
            let w2 = w.clone();
            widgets::confirm(&w, t("Replace your settings?"), Some(t("Your settings will be replaced by the ones in the file. Your library and the app lock stay as they are.")), t("Replace"), true, move || {
                let ok = prefs::change(|x| *x = p.clone()).1;
                crate::theme::apply(&p.theme);
                crate::theme::set_options(p.wallpaper_colour, p.reduce_transparency);
                crate::ui::blurbar::set_enabled(!p.reduce_transparency);
                if ok {
                    w2.toast(t("Settings restored"));
                }
                w2.pop();
                crate::ui::settings::open(&w2);
            });
        }
    });
}

/// While the library can't be opened: a file made now would miss it, and a restored one would be mixed with it.
fn library_silent(win: &Window) -> bool {
    let silent = library::locked();
    if silent {
        let d = adw::AlertDialog::new(Some(t("Your library can't be read now")), Some(t("This phone's keyring isn't answering, so nothing was exported or restored. Try again in a moment; if this keeps happening, restart the phone.")));
        d.add_response("ok", t("OK"));
        d.present(Some(win.widget()));
    }
    silent
}

/// Saves the whole library as TubeCtrl's own JSON.
pub fn export_library(win: &Window) {
    if library_silent(win) {
        return;
    }
    let lib = library::get();
    let text = serde_json::to_string(&library::Library { tubectrl_library: 1, ..lib }).unwrap_or_default();
    save_file(win, t("Export your library"), &format!("tubectrl-library-{}.json", today()), text, t("Library exported"));
}

/// Imports subscriptions, history and playlists from another app's export.
pub fn import(win: &Window) {
    let w = win.clone();
    open_file(win, t("Import subscriptions, history or playlists"), false, LIBRARY_MAX_BYTES, move |name, text| match import::parse(&name, &text) {
        Err(e) => w.toast(&e.to_string()),
        Ok(lib) => {
            let (s, h, p) = (lib.subscriptions.len(), lib.history.len(), lib.playlists.len());
            let body = f("{a0} subscriptions, {a1} watched videos and {a2} playlists will be added to your library.", &[("a0", &s), ("a1", &h), ("a2", &p)]);
            let w2 = w.clone();
            widgets::confirm(&w, t("Import?"), Some(&body), t("Import"), false, move || {
                let (a, b, c) = library::merge(lib.clone(), false);
                let w3 = w2.clone();
                library::when_saved(move || w3.toast(&f("Imported {a0} subscriptions, {a1} videos, {a2} playlists", &[("a0", &a), ("a1", &b), ("a2", &c)])));
                // Imported channels have IDs only: their names and pictures are looked up.
                fill_channel_names(&w2);
            });
        }
    });
}

/// Looks up names and pictures of subscriptions that came without them.
fn fill_channel_names(_win: &Window) {
    let missing: Vec<String> = library::with(|l| l.subscriptions.iter().filter(|s| s.name.is_empty() || s.avatar.is_none()).map(|s| s.id.clone()).take(200).collect());
    if missing.is_empty() {
        return;
    }
    crate::rt::spawn_local(async move {
        for id in missing {
            let i2 = id.clone();
            if let Ok(c) = crate::rt::run(async move { crate::yt::channel::about(&i2).await }).await {
                library::update(|l| {
                    if let Some(s) = l.subscriptions.iter_mut().find(|s| s.id == id) {
                        if s.name.is_empty() {
                            s.name = c.name.clone();
                        }
                        if s.avatar.is_none() {
                            s.avatar = c.avatar.clone();
                        }
                    }
                });
            }
        }
    });
}

/// Restores a library export, replacing what's there.
pub fn restore_library(win: &Window) {
    if library_silent(win) {
        return;
    }
    let w = win.clone();
    open_file(win, t("Restore your library"), true, LIBRARY_MAX_BYTES, move |_, text| {
        let lib: Option<library::Library> = serde_json::from_str::<Value>(&text).ok().filter(|v| v.get("tubectrl_library").is_some()).and_then(|v| serde_json::from_value(v).ok());
        match lib {
            None => w.toast(t("That isn't a TubeCtrl library file")),
            Some(lib) => {
                let w2 = w.clone();
                widgets::confirm(&w, t("Replace your library?"), Some(t("Your subscriptions, history, playlists and Watch later on this phone are replaced by the ones in the file.")), t("Replace"), true, move || {
                    library::merge(lib.clone(), true);
                    let w3 = w2.clone();
                    library::when_saved(move || w3.toast(t("Library restored")));
                });
            }
        }
    });
}

/// The "Back up and restore" group on the settings page.
pub fn group(win: &Window) -> gtk::Widget {
    let g = Group::new(Some(t("Back up and restore"))).with_footer(t("A settings file never holds the app lock or its PIN. A library file holds your subscriptions, history, playlists and Watch later."));
    let w = win.clone();
    g.add(&widgets::button_row(t("Save settings to a file"), Some(t("Pick where to keep it, such as a cloud folder")), Some("document-save-symbolic"), move || save(&w)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Restore settings from a file"), Some(t("Asks first")), Some("folder-open-symbolic"), move || restore(&w)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Export your library"), None, Some("document-save-as-symbolic"), move || export_library(&w)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Restore your library"), None, Some("folder-open-symbolic"), move || restore_library(&w)));
    let w = win.clone();
    g.add(&widgets::button_row(t("Import"), Some(t("Subscriptions, history and playlists from YouTube Takeout, NewPipe, FreeTube or LibreTube")), Some("folder-download-symbolic"), move || import(&w)));
    g.root.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_rules() {
        let p = Prefs { quality_wifi: 720, codec: "av1".into(), lock_timeout: "MINUTE_1".into(), ..Default::default() };
        let text = write(&p, "2026-12-13T10:00:00+01:00");
        assert!(!text.contains("lock_timeout"));
        let cur = Prefs { lock_timeout: "HOUR_1".into(), ..Default::default() };
        let after = read(&text, &cur).unwrap();
        assert_eq!(after.quality_wifi, 720);
        assert_eq!(after.codec, "av1");
        assert_eq!(after.lock_timeout, "HOUR_1");
        let bad = read(r#"{"format":"tubectrl-settings","version":1,"settings":{"quality_wifi":777,"codec":"x","fallback_instance":"http://evil"}}"#, &cur).unwrap();
        assert_eq!(bad.quality_wifi, 0);
        assert_eq!(bad.codec, "h264");
        assert!(bad.fallback_instance.is_empty());
        assert_eq!(read(r#"{"format":"tubectrl-settings","version":2,"settings":{}}"#, &cur).err(), Some(ReadError::TooNew));
        assert_eq!(read("{}", &cur).err(), Some(ReadError::NotValid));
    }
}
