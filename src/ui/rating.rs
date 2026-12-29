// SPDX-License-Identifier: GPL-3.0-only
//! Like and dislike, on the watch page and in Shorts: your own rating is shown, again takes it back, one takes the other's
//! place, and the number goes along at once. Kept per video, so an answer that comes when you are elsewhere already
//! touches nothing else. One request at a time per video; of several quick taps the last one counts. When YouTube
//! refuses, or can't be reached, it goes back to what it was, with a message. Signed out, a tap says that it takes a sign-in.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;

use crate::i18n::t;
use crate::ui::{fmt, widgets, window::Window};

pub const NONE: &str = "none";

#[derive(Debug)]
struct Mine {
    /// What YouTube last said or took.
    known: String,
    /// What the page of the video said: counted in its numbers.
    counted: String,
    /// What you want now (and what shows).
    wish: String,
    busy: bool,
    taps: u32,
    /// When YouTube last took one: its answers can still give the old one for a while.
    took: Option<Instant>,
}

const SETTLES: Duration = Duration::from_secs(60);

impl Default for Mine {
    fn default() -> Mine {
        Mine { known: NONE.into(), counted: NONE.into(), wish: NONE.into(), busy: false, taps: 0, took: None }
    }
}

impl Mine {
    /// A tap on "like" or "dislike"; what to send, if nothing is on its way.
    fn tap(&mut self, kind: &str) -> Option<String> {
        self.wish = if self.wish == kind { NONE } else { kind }.to_string();
        self.taps += 1;
        (!std::mem::replace(&mut self.busy, true)).then(|| self.wish.clone())
    }

    /// YouTube took `sent`, or not: what to send next, and whether the buttons went back.
    fn answered(&mut self, sent: &str, ok: bool) -> (Option<String>, bool) {
        if ok {
            self.known = sent.to_string();
            self.took = Some(Instant::now());
        }
        if self.wish != sent {
            return (Some(self.wish.clone()), false);
        }
        self.busy = false;
        if !ok {
            self.wish = self.known.clone();
        }
        (None, !ok)
    }

    /// The video's page says `rating`; it was asked after `taps` taps (a tap since then counts more).
    fn learn(&mut self, rating: &str, taps: u32) {
        self.counted = rating.to_string();
        if self.taps == taps && !self.busy && self.took.is_none_or(|t| t.elapsed() >= SETTLES) {
            self.known = rating.to_string();
            self.wish = rating.to_string();
        }
    }

    fn more(&self, kind: &str) -> i64 {
        (self.wish == kind) as i64 - (self.counted == kind) as i64
    }
}

type Shown = (glib::WeakRef<gtk::Widget>, String, Rc<dyn Fn()>);

thread_local! {
    /// Of this sign-in (its number).
    static MINE: RefCell<(u64, HashMap<String, Mine>)> = RefCell::default();
    static SHOWN: RefCell<Vec<Shown>> = const { RefCell::new(Vec::new()) };
}

fn with<R>(id: &str, f: impl FnOnce(&mut Mine) -> R) -> R {
    let nr = crate::data::account::sign_in_nr();
    MINE.with(|m| {
        let mut m = m.borrow_mut();
        if m.0 != nr {
            *m = (nr, HashMap::new());
        }
        f(m.1.entry(id.to_string()).or_default())
    })
}

fn repaint(id: &str) {
    let list: Vec<_> = SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|(w, _, _)| w.upgrade().is_some());
        s.iter().filter(|(_, i, _)| i == id).map(|(_, _, f)| f.clone()).collect()
    });
    for f in list {
        f();
    }
}

/// How often you tapped at this video so far: goes with a question for its page, and comes back in [learn].
pub fn taps(id: &str) -> (u64, u32) {
    (crate::data::account::sign_in_nr(), with(id, |m| m.taps))
}

/// Your rating as the video's page says it, asked with your account at [taps].
pub fn learn(id: &str, rating: &str, (nr, taps): (u64, u32)) {
    if nr == crate::data::account::sign_in_nr() {
        with(id, |m| m.learn(rating, taps));
        repaint(id);
    }
}

fn send(win: &Window, id: String, rating: String) {
    let (win, nr) = (win.clone(), crate::data::account::sign_in_nr());
    crate::rt::spawn_local(async move {
        let mut now = rating;
        loop {
            let (i, r) = (id.clone(), now.clone());
            let answer = crate::rt::run(async move { crate::yt::me::rate(&i, &r).await }).await;
            // (Signed out or another account meanwhile: nothing more goes out.)
            if crate::data::account::sign_in_nr() != nr {
                return;
            }
            let (next, back) = with(&id, |m| m.answered(&now, answer.is_ok()));
            match next {
                Some(n) => now = n,
                None => {
                    if let (true, Err(e)) = (back, &answer) {
                        repaint(&id);
                        win.toast(&crate::ui::util::humanize(e));
                    }
                    return;
                }
            }
        }
    });
}

/// The numbers beside the buttons, without your own tap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counts {
    pub likes: Option<u64>,
    pub dislikes: Option<u64>,
    /// What stands there without a number.
    pub no_likes: String,
    pub no_dislikes: String,
}

/// YouTube's own number of likes: exact when it is one ("812"), else its words ("1.2K").
pub fn exact(text: &str) -> Option<u64> {
    text.parse().ok()
}

pub struct Buttons {
    pub like: gtk::Button,
    pub likes: gtk::Label,
    pub dislike: gtk::Button,
    pub dislikes: gtk::Label,
}

pub struct Rating {
    counts: RefCell<Counts>,
    signed: Cell<Option<bool>>,
    paint: RefCell<Rc<dyn Fn()>>,
}

impl Rating {
    /// New numbers, or signed in or out meanwhile.
    pub fn counts(&self, c: Counts) {
        if *self.counts.borrow() != c || self.signed.get() != Some(crate::data::account::signed_in()) {
            self.counts.replace(c);
            let paint = self.paint.borrow().clone();
            paint();
        }
    }
}

/// Makes `b` rate the video `id`.
pub fn wire(win: &Window, id: &str, b: Buttons, counts: Counts) -> Rc<Rating> {
    let me = Rc::new(Rating { counts: RefCell::new(counts), signed: Cell::new(None), paint: RefCell::new(Rc::new(|| {})) });
    for (btn, kind) in [(&b.like, "like"), (&b.dislike, "dislike")] {
        // (The buttons keep it alive.)
        let (w, id, _kept) = (win.clone(), id.to_string(), me.clone());
        btn.connect_clicked(move |_| {
            let _ = &_kept;
            if !crate::data::account::signed_in() {
                w.toast(t("Sign in to like or dislike videos"));
                return;
            }
            widgets::haptic(crate::haptic::TOUCH);
            let go = with(&id, |m| m.tap(kind));
            repaint(&id);
            if let Some(r) = go {
                send(&w, id.clone(), r);
            }
        });
    }
    let (root, vid, mw) = (b.like.clone().upcast::<gtk::Widget>().downgrade(), id.to_string(), Rc::downgrade(&me));
    let (like, likes, dislike, dislikes) = (b.like.downgrade(), b.likes.downgrade(), b.dislike.downgrade(), b.dislikes.downgrade());
    let paint: Rc<dyn Fn()> = Rc::new(move || {
        let (Some(me), Some(like), Some(likes), Some(dislike), Some(dislikes)) = (mw.upgrade(), like.upgrade(), likes.upgrade(), dislike.upgrade(), dislikes.upgrade()) else { return };
        let signed = crate::data::account::signed_in();
        me.signed.set(Some(signed));
        let (wish, up, down) = with(&vid, |m| (m.wish.clone(), m.more("like"), m.more("dislike")));
        let c = me.counts.borrow().clone();
        for (b, l, kind, n, more, none) in [(like, likes, "like", c.likes, up, c.no_likes), (dislike, dislikes, "dislike", c.dislikes, down, c.no_dislikes)] {
            let on = signed && wish == kind;
            b.update_state(&[gtk::accessible::State::Pressed(if on { gtk::AccessibleTristate::True } else { gtk::AccessibleTristate::False })]);
            if on {
                b.add_css_class("rated");
            } else {
                b.remove_css_class("rated");
            }
            let n = n.map(|n| fmt::compact(n.saturating_add_signed(if signed { more } else { 0 })));
            // (For a screen reader the number alone says too little.)
            let name = [b.tooltip_text().map(String::from), n.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
            b.update_property(&[gtk::accessible::Property::Label(&name)]);
            l.set_label(&n.unwrap_or(none));
        }
    });
    paint();
    me.paint.replace(paint.clone());
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|(w, _, _)| w.upgrade().is_some());
        s.push((root, id.to_string(), paint));
    });
    me
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_off_and_the_other() {
        let mut m = Mine::default();
        assert_eq!(m.tap("like").as_deref(), Some("like"));
        assert_eq!((m.more("like"), m.more("dislike")), (1, 0));
        assert_eq!(m.answered("like", true), (None, false));
        assert_eq!(m.tap("dislike").as_deref(), Some("dislike"));
        assert_eq!((m.more("like"), m.more("dislike")), (0, 1));
        assert_eq!(m.answered("dislike", true), (None, false));
        assert_eq!(m.tap("dislike").as_deref(), Some("none"));
        assert_eq!((m.more("like"), m.more("dislike")), (0, 0));
    }

    #[test]
    fn the_last_tap_wins() {
        let mut m = Mine::default();
        assert!(m.tap("like").is_some());
        assert!(m.tap("dislike").is_none());
        assert!(m.tap("dislike").is_none());
        assert!(m.tap("dislike").is_none());
        assert_eq!(m.answered("like", true), (Some("dislike".into()), false));
        assert_eq!(m.answered("dislike", true), (None, false));
        assert_eq!((m.known.as_str(), m.busy), ("dislike", false));
    }

    #[test]
    fn refused_goes_back() {
        let mut m = Mine::default();
        m.learn("like", 0);
        assert_eq!((m.wish.as_str(), m.more("like")), ("like", 0));
        assert_eq!(m.tap("like").as_deref(), Some("none"));
        assert_eq!(m.more("like"), -1);
        assert_eq!(m.answered("none", false), (None, true));
        assert_eq!((m.wish.as_str(), m.more("like")), ("like", 0));
    }

    #[test]
    fn an_older_page_does_not_undo_a_tap() {
        let mut m = Mine::default();
        m.tap("like");
        m.learn("none", 0);
        assert_eq!(m.wish, "like");
        m.answered("like", true);
        m.learn("none", 0);
        assert_eq!(m.wish, "like");
        // (Asked right after the tap: it can still be the old one.)
        m.learn("none", 1);
        assert_eq!(m.wish, "like");
        m.took = None;
        m.learn("like", 1);
        assert_eq!((m.wish.as_str(), m.more("like")), ("like", 0));
    }
}
