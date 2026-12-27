// SPDX-License-Identifier: GPL-3.0-only
//! Signing in with Google (optional): in your web browser (email, password and 2-step verification
//! as usual; TubeCtrl then copies the YouTube session from it, see data/browser_cookies.rs), with a code entered on another device (the YouTube TV app's sign-in),
//! or Google's page in a browser view inside TubeCtrl (Google often refuses that one with "This
//! browser or app may not be secure"). See data/account.rs.

#[cfg(feature = "webview")]
use std::cell::Cell;
#[cfg(feature = "webview")]
use std::rc::Rc;

use adw::prelude::*;
#[cfg(feature = "webview")]
use webkit6::prelude::*;

use crate::data::account::{self, Account};
use crate::i18n::{f, t};
use crate::ui::widgets::{self, Group};
use crate::ui::window::Window;

/// What the browser view says it is: WebKitGTK's own user agent. Tested on the phone (2026-12):
/// with it Google's sign-in goes on to the password step; a made-up Safari or Firefox one got
/// "This browser or app may not be secure" (Google compares the agent with what the engine can do).
#[cfg(feature = "webview")]
pub const BROWSER_UA: &str = "default";

#[cfg(feature = "webview")]
const SIGNIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&uilel=3&passive=true&hl=en&continue=https%3A%2F%2Fwww.youtube.com%2Fsignin%3Faction_handle_signin%3Dtrue%26app%3Ddesktop%26hl%3Den%26next%3Dhttps%253A%252F%252Fwww.youtube.com%252F";

/// The choice of how to sign in.
pub fn open(win: &Window) {
    let body = widgets::column();
    let intro = widgets::text(t("Your subscriptions, history, playlists, Watch later, likes and recommendations then come from your YouTube account. Ads stay off either way."), &["dim-label"]);
    intro.set_margin_start(20);
    intro.set_margin_end(20);
    body.append(&intro);
    let g = Group::new(None).with_footer(t("TubeCtrl never sees your password: you type it on Google's own page. What it gets (the YouTube session cookies, or a TV sign-in token) is kept in this phone's keyring and deleted when you sign out. YouTube's terms don't allow third-party apps, so use this at your own risk."));
    let w = win.clone();
    let def = crate::data::browser_cookies::default_app();
    match crate::data::browser_cookies::default_browser() {
        Some(b) => {
            let sub = f("{a0}, your default browser: email, password and 2-step verification as usual. Recommended", &[("a0", &b.name)]);
            g.add(&widgets::nav_row(t("Sign in with your browser"), Some(&sub), Some("web-browser-symbolic"), move || browser_signin(&w, b.clone())));
        }
        None => {
            let name = def.map(|a| a.display_name().to_string()).unwrap_or_else(|| t("none").to_string());
            let sub = f("TubeCtrl can't take the sign-in from your default browser ({a0}). Pick another installed browser", &[("a0", &name)]);
            g.add(&widgets::nav_row(t("Sign in with your browser"), Some(&sub), Some("web-browser-symbolic"), move || pick_browser(&w)));
        }
    }
    let w = win.clone();
    g.add(&widgets::nav_row(t("Sign in with a code"), Some(t("Enter a code at google.com/device on another phone or computer (the YouTube TV app's sign-in)")), Some("dialog-password-symbolic"), move || code(&w)));
    let w = win.clone();
    g.add(&widgets::nav_row(t("Google's page in TubeCtrl"), Some(t("Google often refuses this one (\"This browser or app may not be secure\")")), Some("dialog-warning-symbolic"), move || browser(&w)));
    body.append(&g.root);
    let (page, _) = widgets::page(t("Sign in"), &widgets::scroll(&body));
    win.push(&page);
}

/// After a sign-in: the account's name and picture, then everything reloads with it.
fn finish(win: &Window, a: Account) {
    let w = win.clone();
    crate::rt::spawn_local(async move {
        let a2 = a.clone();
        let saved = crate::rt::run(async move { tokio::task::spawn_blocking(move || account::set(a2)).await.unwrap_or(false) }).await;
        // (Locked meanwhile: it's saved at the unlock.)
        if !saved && !crate::ui::lock::shut() {
            w.toast(t("Couldn't open the keyring to keep your sign-in safe."));
        }
        match crate::rt::run(crate::yt::me::about()).await {
            Ok((name, handle, avatar)) => {
                let _ = crate::rt::run(async move {
                    tokio::task::spawn_blocking(move || {
                        account::update(|a| {
                            a.name = name;
                            a.handle = handle;
                            a.avatar = avatar;
                        })
                    })
                    .await
                })
                .await;
                w.toast(&f("Signed in as {a0}", &[("a0", &account::current().map(|a| a.name).unwrap_or_default())]));
            }
            Err(e) => w.toast(&f("Signed in, but YouTube said: {a0}", &[("a0", &crate::ui::util::humanize(&e))])),
        }
        w.show_main();
    });
}

/// Whether the sign-in view may go to `uri`: https pages of google.com and Google's country sites
/// (the sign-in passes through them), youtube.com, and the hosts they load their own parts from;
/// plus the view's internal pages.
#[cfg_attr(not(feature = "webview"), allow(dead_code))]
fn signin_page_allowed(uri: &str) -> bool {
    if uri.starts_with("about:") || uri.starts_with("blob:") || uri.starts_with("data:") {
        return true;
    }
    let Ok(u) = url::Url::parse(uri) else { return false };
    if u.scheme() != "https" {
        return false;
    }
    let host = u.host_str().unwrap_or("").to_lowercase();
    let under = |d: &str| host == d || host.ends_with(&format!(".{d}"));
    if ["google.com", "youtube.com", "youtube-nocookie.com", "gstatic.com", "googleusercontent.com", "withgoogle.com", "recaptcha.net"].iter().any(|d| under(d)) {
        return true;
    }
    // accounts.google.be, www.google.co.uk, …: "google." then a country code (and maybe co./com.).
    let labels: Vec<&str> = host.split('.').collect();
    labels.iter().position(|l| *l == "google").is_some_and(|i| {
        let rest = &labels[i + 1..];
        match rest {
            [cc] => cc.len() == 2 && cc.chars().all(|c| c.is_ascii_lowercase()),
            [second, cc] => matches!(*second, "co" | "com") && cc.len() == 2 && cc.chars().all(|c| c.is_ascii_lowercase()),
            _ => false,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::signin_page_allowed;

    #[test]
    fn the_sign_in_view_stays_on_google_and_youtube() {
        for u in ["https://accounts.google.com/ServiceLogin?x=1", "https://www.youtube.com/", "https://m.youtube.com/feed", "https://accounts.google.be/accounts/SetSID", "https://accounts.google.co.uk/a", "https://www.google.com.au/x", "https://ssl.gstatic.com/a.js", "about:blank"] {
            assert!(signin_page_allowed(u), "{u}");
        }
        for u in ["http://accounts.google.com/", "https://google.com.evil.example/", "https://evilgoogle.com/", "https://example.org/", "https://accounts.google.evil.co/", "https://youtube.com.example.net/", "file:///etc/passwd", "https://google.zip.example/"] {
            assert!(!signin_page_allowed(u), "{u}");
        }
    }
}

#[cfg(not(feature = "webview"))]
pub fn browser(win: &Window) {
    win.toast(t("This build has no browser view: sign in with a code instead"));
}

/// Google's sign-in page in a WebKit view with its own cookie jar in memory only; once Google
/// sends you back to youtube.com signed in, the youtube.com cookies are taken and the view goes.
#[cfg(feature = "webview")]
pub fn browser(win: &Window) {
    let session = webkit6::NetworkSession::new_ephemeral();
    let settings = webkit6::Settings::new();
    // For trying others on a device: TUBECTRL_SIGNIN_UA ("default" = WebKit's own).
    let ua = crate::hook!("TUBECTRL_SIGNIN_UA").ok().filter(|_| crate::test_mode()).unwrap_or_else(|| BROWSER_UA.to_string());
    if ua != "default" {
        settings.set_user_agent(Some(&ua));
    }
    settings.set_enable_developer_extras(false);
    let view = webkit6::WebView::builder().network_session(&session).settings(&settings).vexpand(true).hexpand(true).build();
    let status = gtk::Label::builder().label(t("Loading Google's sign-in page…")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label", "caption"]).margin_start(20).margin_end(20).margin_bottom(6).build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.append(&status);
    root.append(&view);
    let (page, _) = widgets::page(t("Sign in with Google"), &root);
    // Only Google's and YouTube's own pages open in here: a link out of the sign-in (help pages on
    // other sites, an advert, a redirect somewhere else) is not followed.
    {
        let st = status.clone();
        view.connect_decide_policy(move |_, decision, kind| {
            use webkit6::prelude::*;
            if !matches!(kind, webkit6::PolicyDecisionType::NavigationAction | webkit6::PolicyDecisionType::NewWindowAction) {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else { return false };
            let uri = nav.navigation_action().and_then(|a| a.request()).and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            if signin_page_allowed(&uri) {
                return false;
            }
            tracing::info!("sign-in page: a link to another site was not opened");
            st.set_label(t("Only Google's and YouTube's own pages open here."));
            decision.ignore();
            true
        });
    }
    let done = Rc::new(Cell::new(false));
    let (w, s2, st) = (win.clone(), session.clone(), status.clone());
    view.connect_load_changed(move |v, ev| {
        let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
        if ev == webkit6::LoadEvent::Finished {
            let host = url::Url::parse(&uri).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_default();
            st.set_label(&host);
            tracing::info!("sign-in page: {host}");
            if (host == "www.youtube.com" || host == "m.youtube.com") && !done.get() {
                let Some(cm) = s2.cookie_manager() else { return };
                let (w, done) = (w.clone(), done.clone());
                cm.cookies("https://www.youtube.com/", gtk::gio::Cancellable::NONE, move |r| {
                    let Ok(list) = r else { return };
                    let cookies: Vec<(String, String)> = list
                        .into_iter()
                        .filter_map(|mut c| {
                            let domain = c.domain().map(|d| d.to_string()).unwrap_or_default();
                            if !domain.ends_with("youtube.com") {
                                return None;
                            }
                            Some((c.name()?.to_string(), c.value()?.to_string()))
                        })
                        .collect();
                    let a = Account { kind: "cookies".into(), cookies, ..Default::default() };
                    if a.is_valid() && !done.replace(true) {
                        tracing::info!("sign-in: youtube.com session received");
                        w.pop();
                        finish(&w, a);
                    }
                });
            }
        }
    });
    view.load_uri(SIGNIN_URL);
    win.push(&page);
}

/// The default browser isn't one TubeCtrl can read: the supported ones that are installed.
fn pick_browser(win: &Window) {
    let list = crate::data::browser_cookies::installed();
    if list.is_empty() {
        win.toast(t("No supported browser is installed (Firefox, LibreWolf, Chromium, Brave, …): sign in with a code instead"));
        return;
    }
    let options: Vec<(usize, String)> = list.iter().enumerate().map(|(i, b)| (i, b.name.clone())).collect();
    let w = win.clone();
    widgets::choose(win, t("Sign in with your browser"), Some(t("TubeCtrl can take the sign-in from these browsers.")), options, None, move |i| browser_signin(&w, list[i].clone()));
}

/// Sign in in the browser, then TubeCtrl copies the YouTube session from its profile while it is
/// still open (some browsers delete cookies when they close). Checks every 2 s; Done checks now.
pub fn browser_signin(win: &Window, b: crate::data::browser_cookies::Browser) {
    use crate::data::browser_cookies as bc;
    let body = widgets::column();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 14);
    col.set_margin_start(20);
    col.set_margin_end(20);
    let name = b.name.clone();
    let steps = [
        f("1. Tap Open {a0}. Google's sign-in page opens there.", &[("a0", &name)]),
        f("2. Sign in as usual: email, password and 2-step verification. Wait until YouTube has opened in {a0}.", &[("a0", &name)]),
        f("3. Come back to TubeCtrl, leaving {a0} open. TubeCtrl notices the sign-in by itself (or tap Done).", &[("a0", &name)]),
        f("4. Then you can close {a0}: TubeCtrl keeps its own copy of the sign-in in the keyring. It reads only the browser's youtube.com cookies, nothing else.", &[("a0", &name)]),
    ];
    for s in &steps {
        col.append(&widgets::text(s, &[]));
    }
    let status = widgets::text(&f("Waiting for you to sign in in {a0}…", &[("a0", &name)]), &["dim-label"]);
    let open_b = widgets::cta(&f("Open {a0}", &[("a0", &name)]), Some("web-browser-symbolic"), {
        let (w, b) = (win.clone(), b.clone());
        move |_| {
            crate::ui::lock::expect_return();
            if !bc::open_signin(&b) {
                w.toast(&f("Couldn't start {a0}", &[("a0", &b.name)]));
            }
        }
    });
    col.append(&open_b);
    let done_b = gtk::Button::builder().label(t("Done")).css_classes(["pill"]).halign(gtk::Align::Center).build();
    col.append(&done_b);
    col.append(&status);
    body.append(&col);
    let (page, _) = widgets::page(t("Sign in with your browser"), &widgets::scroll(&body));
    win.push(&page);
    let found = std::rc::Rc::new(std::cell::Cell::new(false));
    let busy = std::rc::Rc::new(std::cell::Cell::new(false));
    // One check: copies the cookies (off the main thread), signs in when they hold a session.
    let check = {
        let (w, status, found, page, b) = (win.clone(), status.clone(), found.clone(), page.clone(), b.clone());
        std::rc::Rc::new(move |by_hand: bool| {
            if busy.replace(true) {
                return;
            }
            let (w, status, found, page, b, busy) = (w.clone(), status.clone(), found.clone(), page.clone(), b.clone(), busy.clone());
            crate::rt::spawn_local(async move {
                let b2 = b.clone();
                let r = crate::rt::run(async move { tokio::task::spawn_blocking(move || bc::find_session(&b2)).await.ok().flatten() }).await;
                busy.set(false);
                if found.get() || page.parent().is_none() {
                    return;
                }
                match r {
                    Some(a) => {
                        found.set(true);
                        tracing::info!("sign-in: youtube.com session copied from {}", b.id);
                        status.set_label(&f("Signed in in {a0}: you can close it now.", &[("a0", &b.name)]));
                        w.pop();
                        finish(&w, a);
                    }
                    None if by_hand => {
                        let msg = if bc::has_profile(&b) { f("No YouTube sign-in in {a0} yet. Sign in there and wait until youtube.com has opened, with {a0} still open.", &[("a0", &b.name)]) } else { f("{a0} hasn't been started on this phone yet: tap Open {a0}.", &[("a0", &b.name)]) };
                        status.set_label(&msg);
                    }
                    None => {}
                }
            });
        })
    };
    let c2 = check.clone();
    done_b.connect_clicked(move |_| c2(true));
    let (page2, found2) = (page.clone(), found.clone());
    gtk::glib::timeout_add_seconds_local(2, move || {
        if found2.get() || page2.parent().is_none() {
            return gtk::glib::ControlFlow::Break;
        }
        if page2.is_mapped() {
            check(false);
        }
        gtk::glib::ControlFlow::Continue
    });
}

/// Opens the browser sign-in for the default browser (TUBECTRL_PAGE=signin-browser-cookies), or
/// the choice of installed ones.
#[cfg(feature = "testhooks")]
pub fn browser_default(win: &Window) {
    match crate::data::browser_cookies::default_browser() {
        Some(b) => browser_signin(win, b),
        None => pick_browser(win),
    }
}

/// The TV app's sign-in: a code to enter at google.com/device elsewhere.
pub fn code(win: &Window) {
    let body = widgets::column();
    let stack = gtk::Box::new(gtk::Orientation::Vertical, 12);
    stack.set_margin_start(20);
    stack.set_margin_end(20);
    stack.append(&widgets::loading());
    body.append(&stack);
    let (page, _) = widgets::page(t("Sign in with a code"), &widgets::scroll(&body));
    win.push(&page);
    let (w, stack, page2) = (win.clone(), stack.clone(), page.clone());
    crate::rt::spawn_local(async move {
        let r = crate::rt::run(account::device_code()).await;
        while let Some(c) = stack.first_child() {
            stack.remove(&c);
        }
        let code = match r {
            Ok(c) => c,
            Err(e) => {
                stack.append(&widgets::empty("dialog-warning-symbolic", t("Couldn't get a code"), Some(&crate::ui::util::humanize(&e))));
                return;
            }
        };
        stack.append(&widgets::text(&f("On another phone or computer, open {a0} and enter this code:", &[("a0", &code.verification_url)]), &[]));
        stack.append(&gtk::Label::builder().label(&code.user_code).selectable(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["device-code", "accent-text"]).build());
        let copy = gtk::Button::builder().label(t("Copy the code")).css_classes(["pill"]).halign(gtk::Align::Center).build();
        let (w2, c2) = (w.clone(), code.user_code.clone());
        copy.connect_clicked(move |_| widgets::copy(&w2, &c2));
        stack.append(&copy);
        let waiting = widgets::text(t("Waiting for you to allow it there…"), &["dim-label"]);
        stack.append(&waiting);
        // Polls until allowed, refused, expired or the page is closed.
        let deadline = crate::data::library::now() + code.expires_in;
        loop {
            tokio_sleep(code.interval.max(5)).await;
            if page2.parent().is_none() || crate::data::library::now() > deadline {
                return;
            }
            let c = code.clone();
            match crate::rt::run(async move { account::poll_device(&c).await }).await {
                Ok(None) => continue,
                Ok(Some(a)) => {
                    w.pop();
                    finish(&w, a);
                    return;
                }
                Err(e) => {
                    waiting.set_label(&crate::ui::util::humanize(&e));
                    waiting.add_css_class("error-text");
                    return;
                }
            }
        }
    });
}

async fn tokio_sleep(secs: u64) {
    let (tx, rx) = async_channel::bounded::<()>(1);
    gtk::glib::timeout_add_seconds_local_once(secs as u32, move || {
        let _ = tx.try_send(());
    });
    let _ = rx.recv().await;
}

/// Sign out: asks first, then forgets the sign-in everywhere.
pub fn sign_out(win: &Window) {
    let w = win.clone();
    widgets::confirm(win, t("Sign out?"), Some(t("TubeCtrl forgets your YouTube sign-in on this phone. Your library on this phone stays.")), t("Sign out"), true, move || {
        account::sign_out();
        w.toast(t("Signed out"));
        w.show_main();
    });
}
