// SPDX-License-Identifier: GPL-3.0-only
//! Thumbnails and channel pictures (from i.ytimg.com, yt3.ggpht.com and DeArrow's thumbnail
//! server), kept in memory and in ~/.cache/tubectrl/images (named by a hash, not by title).

use std::cell::RefCell;
use std::collections::HashMap;

use adw::prelude::*;
use gtk::{gdk, glib};
use sha2::Digest;

use crate::rt;

thread_local! {
    static MEMORY: RefCell<HashMap<String, gdk::Texture>> = RefCell::new(HashMap::new());
    static ORDER: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Addresses that answered 404 this session (hq720 is missing for some videos).
    static MISSING: RefCell<std::collections::HashSet<String>> = RefCell::new(std::collections::HashSet::new());
}

fn cache_dir() -> std::path::PathBuf {
    glib::user_cache_dir().join(if crate::test_mode() { "tubectrl-test" } else { "tubectrl" }).join("images")
}

fn cache_file(url: &str) -> std::path::PathBuf {
    cache_dir().join(hex::encode(sha2::Sha256::digest(url.as_bytes())))
}

/// Whole or not at all: a picture that was cut off (a full phone, or the app ended) would be shown like that for days.
fn keep(file: &std::path::Path, bytes: &[u8]) {
    static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let beside = file.with_extension(format!("part{}", NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    if std::fs::write(&beside, bytes).and_then(|()| std::fs::rename(&beside, file)).is_err() {
        let _ = std::fs::remove_file(&beside);
    }
}

/// Decoded pictures kept in memory, in bytes (a 1280×720 thumbnail is 3.7 MB decoded).
const MEMORY_BUDGET: usize = 64 * 1024 * 1024;

thread_local! {
    static MEMORY_USED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn bytes_of(t: &gdk::Texture) -> usize {
    (t.width().max(0) as usize) * (t.height().max(0) as usize) * 4
}

fn remember(url: &str, tex: &gdk::Texture) {
    if MEMORY.with(|m| m.borrow_mut().insert(url.to_string(), tex.clone())).is_some() {
        return;
    }
    MEMORY_USED.with(|u| u.set(u.get() + bytes_of(tex)));
    ORDER.with(|o| {
        let mut o = o.borrow_mut();
        o.push(url.to_string());
        while MEMORY_USED.with(|u| u.get()) > MEMORY_BUDGET && o.len() > 1 {
            let old = o.remove(0);
            if let Some(t) = MEMORY.with(|m| m.borrow_mut().remove(&old)) {
                MEMORY_USED.with(|u| u.set(u.get().saturating_sub(bytes_of(&t))));
            }
        }
    });
}

/// The picture at `url`, from memory, the disk cache or the internet.
pub async fn texture(url: String) -> Option<gdk::Texture> {
    if let Some(t) = MEMORY.with(|m| m.borrow().get(&url).cloned()) {
        return Some(t);
    }
    let file = cache_file(&url);
    let u2 = url.clone();
    let bytes = rt::run(async move {
        // A week at most (live thumbnails and channel pictures change).
        if let Ok(meta) = std::fs::metadata(&file) {
            if meta.modified().ok().and_then(|m| m.elapsed().ok()).is_some_and(|age| age.as_secs() < 7 * 86_400) {
                if let Ok(b) = std::fs::read(&file) {
                    return Some(b);
                }
            }
        }
        // A few pictures at a time (a long feed doesn't open dozens of connections at once).
        static SLOTS: std::sync::OnceLock<tokio::sync::Semaphore> = std::sync::OnceLock::new();
        let _slot = SLOTS.get_or_init(|| tokio::sync::Semaphore::new(6)).acquire().await.ok()?;
        let r = crate::yt::http().get(&u2).send().await.ok()?;
        if !r.status().is_success() {
            return Some(vec![]);
        }
        let b = r.bytes().await.ok()?.to_vec();
        let _ = std::fs::create_dir_all(cache_dir());
        keep(&file, &b);
        Some(b)
    })
    .await?;
    if bytes.is_empty() {
        MISSING.with(|m| m.borrow_mut().insert(url.clone()));
        return None;
    }
    if !crate::picsize::sent_opens(&bytes) {
        MISSING.with(|m| m.borrow_mut().insert(url.clone()));
        return None;
    }
    // Decoded beside the main loop (a JPEG takes 10 to 30 ms on a phone: a dropped frame or three
    // for every picture that scrolls in, when done here).
    let tex = rt::rt().spawn_blocking(move || gdk::Texture::from_bytes(&glib::Bytes::from_owned(bytes)).ok()).await.ok()??;
    remember(&url, &tex);
    Some(tex)
}

/// Loads `url` into `pic` (keeps whatever is there when it can't be loaded). A picture reused for
/// another item before this one arrives isn't overwritten.
pub fn load(pic: &gtk::Picture, url: &str) {
    unsafe { pic.set_data("tubectrl-url", url.to_string()) };
    if let Some(t) = MEMORY.with(|m| m.borrow().get(url).cloned()) {
        pic.set_paintable(Some(&t));
        return;
    }
    let weak = pic.downgrade();
    let url = url.to_string();
    rt::spawn_local(async move {
        let Some(tex) = texture(url.clone()).await else {
            if let Some(p) = weak.upgrade() {
                p.add_css_class("art-failed");
            }
            return;
        };
        if let Some(p) = weak.upgrade() {
            let current = unsafe { p.data::<String>("tubectrl-url").map(|u| u.as_ref().clone()) };
            if current.as_deref() == Some(url.as_str()) {
                p.set_paintable(Some(&tex));
            }
        }
    });
}

/// Loads the first of `urls` that exists into `pic` (best first: see Video::thumb_chain). Shows
/// what's in memory at once; while a better one loads, keeps that.
pub fn load_chain(pic: &gtk::Picture, urls: Vec<String>) {
    let Some(first) = urls.first().cloned() else { return };
    unsafe { pic.set_data("tubectrl-url", first.clone()) };
    let urls: Vec<String> = urls.into_iter().filter(|u| !MISSING.with(|m| m.borrow().contains(u))).collect();
    if let Some(t) = urls.first().and_then(|u| MEMORY.with(|m| m.borrow().get(u).cloned())) {
        pic.set_paintable(Some(&t));
        return;
    }
    let weak = pic.downgrade();
    rt::spawn_local(async move {
        for u in urls {
            if let Some(tex) = texture(u).await {
                if let Some(p) = weak.upgrade() {
                    let current = unsafe { p.data::<String>("tubectrl-url").map(|u| u.as_ref().clone()) };
                    if current.as_deref() == Some(first.as_str()) {
                        p.set_paintable(Some(&tex));
                    }
                }
                return;
            }
        }
        if let Some(p) = weak.upgrade() {
            p.add_css_class("art-failed");
        }
    });
}

/// A channel picture's address at `px` device pixels (yt3.ggpht.com takes the size in the address:
/// "=s88-c-k…"), so avatars aren't upscaled.
fn sized_avatar(url: &str, px: i32) -> String {
    if let Some(i) = url.rfind("=s") {
        let rest = &url[i + 2..];
        let digits = rest.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits > 0 && (url.contains("ggpht.com") || url.contains("googleusercontent.com")) {
            return format!("{}=s{}{}", &url[..i], px, &rest[digits..]);
        }
    }
    url.to_string()
}

/// Artwork of a fixed size: the picture over a plain placeholder with the item's name (ArtImage).
pub fn art(url: Option<&str>, width: i32, height: i32, placeholder: Option<&str>, css: &str) -> gtk::Overlay {
    let o = gtk::Overlay::builder().css_classes(["art", css]).overflow(gtk::Overflow::Hidden).build();
    if width > 0 || height > 0 {
        o.set_size_request(width, height);
    }
    let ph = gtk::Box::builder().css_classes(["art-placeholder"]).hexpand(true).vexpand(true).build();
    match placeholder {
        Some(text) if !text.is_empty() => {
            let l = gtk::Label::builder().label(text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["art-placeholder-text"]).hexpand(true).valign(gtk::Align::Center).build();
            l.set_max_width_chars(12);
            ph.append(&l);
        }
        _ => {
            let i = gtk::Image::builder().icon_name("video-x-generic-symbolic").pixel_size(24).css_classes(["dim-label"]).hexpand(true).valign(gtk::Align::Center).build();
            ph.append(&i);
        }
    }
    o.set_child(Some(&ph));
    if let Some(u) = url {
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).hexpand(true).vexpand(true).build();
        load(&pic, u);
        o.add_overlay(&pic);
    }
    o
}

/// A round profile picture with initials while it loads (or when there is none).
pub fn avatar(url: Option<&str>, name: &str, size: i32) -> adw::Avatar {
    let a = adw::Avatar::new(size, Some(name), true);
    if let Some(u) = url {
        let a2 = a.downgrade();
        let u = sized_avatar(u, (size * 3).max(88));
        rt::spawn_local(async move {
            if let (Some(t), Some(a)) = (texture(u).await, a2.upgrade()) {
                a.set_custom_image(Some(&t));
            }
        });
    }
    a
}

/// Clears the disk and memory cache (Forgot PIN, Delete all data).
pub fn clear_cache() {
    let _ = std::fs::remove_dir_all(cache_dir());
    let _ = MEMORY.try_with(|m| m.borrow_mut().clear());
    let _ = ORDER.try_with(|o| o.borrow_mut().clear());
    let _ = MEMORY_USED.try_with(|u| u.set(0));
}
