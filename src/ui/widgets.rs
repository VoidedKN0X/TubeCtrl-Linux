// SPDX-License-Identifier: GPL-3.0-only
//! Ctrl building blocks shared by every screen (Ui.kt, Ctrl.kt, Cards.kt): pages with a header,
//! groups of rows with a label and footer, switches, choices, confirmations, empty and error states,
//! chips, progress bars and the server chips.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::rt;
use crate::ui::window::Window;

thread_local! {
    static WAITING: std::cell::RefCell<Vec<std::rc::Weak<dyn Fn()>>> = const { std::cell::RefCell::new(vec![]) };
    /// The lists that don't follow the focus until a key is pressed ([stay]).
    static STILL: RefCell<Vec<glib::WeakRef<gtk::Viewport>>> = const { RefCell::new(vec![]) };
    static PRESSED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

/// Sees when a finger or a mouse button goes down on the window and up again, and takes nothing.
pub fn watch_press(win: &impl IsA<gtk::Widget>) {
    use gtk::gdk::EventType::*;
    let c = gtk::EventControllerLegacy::new();
    c.set_propagation_phase(gtk::PropagationPhase::Capture);
    c.connect_event(|_, e| {
        match e.event_type() {
            ButtonPress | TouchBegin => PRESSED.set(Some(std::time::Instant::now())),
            ButtonRelease | TouchEnd | TouchCancel => {
                PRESSED.set(None);
                draw_waiting();
            }
            // With a keyboard the lists follow the focus again, before the key moves it.
            KeyPress => {
                for v in STILL.with(|l| l.take()).iter().filter_map(|v| v.upgrade()) {
                    v.set_scroll_to_focus(true);
                }
            }
            _ => {}
        }
        glib::Propagation::Proceed
    });
    win.add_controller(c);
}

/// What waited for the finger, once the click itself is dealt with. That takes a moment: a switch slides over
/// first and only then says that it was tapped, and one that is gone by then says nothing. 300 ms are enough for that.
fn draw_waiting() {
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), || {
        for draw in WAITING.with(|l| l.take()) {
            if let Some(draw) = draw.upgrade() {
                after_press(&draw);
            }
        }
    });
}

/// `draw`, which makes what is in `inside` anew, as [after_press] runs it; the list stays where it is.
pub fn gently(inside: &impl IsA<gtk::Widget>, draw: Rc<dyn Fn()>) -> Rc<dyn Fn()> {
    let inside = inside.upcast_ref::<gtk::Widget>().downgrade();
    let draw: Rc<dyn Fn()> = Rc::new(move || {
        if let Some(w) = inside.upgrade() {
            stay(&w);
        }
        draw();
    });
    Rc::new(move || after_press(&draw))
}

/// Call this before the rows in `inside` are made anew. The row you tapped goes, the focus moves to the first row,
/// and the list would follow it to the top. (Until a key is pressed.)
pub fn stay(inside: &impl IsA<gtk::Widget>) {
    if let Some(v) = inside.ancestor(gtk::Viewport::static_type()).and_downcast::<gtk::Viewport>() {
        if v.is_scroll_to_focus() {
            v.set_scroll_to_focus(false);
            STILL.with(|l| l.borrow_mut().push(v.downgrade()));
        }
    }
}

/// A finger is on the window. (One that never went up, as far as the window saw, counts for 15 s.)
fn pressed() -> bool {
    PRESSED.get().is_some_and(|t| t.elapsed().as_secs() < 15)
}

/// Runs `draw`, which makes a page's cards anew: now, or as soon as no finger is down. (The button under the finger would go
/// with its card, and that tap did nothing.)
fn after_press(draw: &Rc<dyn Fn()>) {
    if !pressed() {
        return draw();
    }
    let draw = Rc::downgrade(draw);
    WAITING.with(|l| {
        let mut l = l.borrow_mut();
        if !l.iter().any(|d| d.ptr_eq(&draw)) {
            l.push(draw);
        }
    });
}

/// Space under a tab's content for the floating tab bar.
pub const BOTTOM_CLEARANCE: i32 = 88;

// ---------------------------------------------------------------- pages

/// A pushed screen: Android's sub top bar (square back button, the title on the left), `content`
/// below (put it in [scroll] yourself when it should scroll). Returns the page and its header (for
/// actions: pack_end).
pub fn page(title: &str, content: &impl IsA<gtk::Widget>) -> (adw::NavigationPage, adw::HeaderBar) {
    let header = back_bar(title);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&header);
    tv.set_content(Some(content));
    (adw::NavigationPage::builder().title(if title.is_empty() { "TubeCtrl" } else { title }).child(&tv).build(), header)
}

/// The title of a top bar: up to three lines at large text, two else, then "…". A word that alone is wider than the room
/// the buttons leave gets smaller letters first, and breaks only when they'd be too small. `bar`: what stands in the bar.
fn title_fits(title: &gtk::Label, bar: &adw::HeaderBar) {
    fn fit(l: &gtk::Label, room: i32) {
        use gtk::pango::{AttrFloat, AttrList, EllipsizeMode, WrapMode};
        l.set_attributes(None);
        if room <= 0 {
            return;
        }
        l.set_lines(if gtk::Settings::default().is_some_and(|s| s.gtk_xft_dpi() > 98304) { 3 } else { 2 });
        l.set_ellipsize(EllipsizeMode::None);
        l.set_wrap_mode(WrapMode::Word);
        let mut scale = 1.0;
        for _ in 0..3 {
            let word = l.measure(gtk::Orientation::Horizontal, -1).0;
            if word <= room {
                break;
            }
            scale = f64::max(scale * room as f64 / word as f64 * 0.98, 0.65);
            let small = AttrList::new();
            small.insert(AttrFloat::new_scale(scale));
            l.set_attributes(Some(&small));
        }
        l.set_wrap_mode(WrapMode::WordChar);
        l.set_ellipsize(EllipsizeMode::End);
    }
    // (The bar's own padding, and the gaps between what stands in it.)
    fn beside(l: &gtk::Label, bar: &adw::HeaderBar) -> i32 {
        fn walk(w: &gtk::Widget, title: &gtk::Widget) -> i32 {
            if w == title || !w.is_visible() {
                return 0;
            }
            if w.is::<gtk::Button>() || w.is::<gtk::MenuButton>() {
                return w.measure(gtk::Orientation::Horizontal, -1).1 + 7;
            }
            let (mut sum, mut c) = (0, w.first_child());
            while let Some(x) = c {
                sum += walk(&x, title);
                c = x.next_sibling();
            }
            sum
        }
        walk(bar.upcast_ref(), l.upcast_ref()) + 40
    }
    let b = bar.downgrade();
    let again = move |l: &gtk::Label, width: i32| {
        if let Some(b) = b.upgrade().filter(|_| width > 0) {
            fit(l, width - beside(l, &b));
        }
    };
    let b2 = again.clone();
    crate::ui::fit::when_sized(title, move |l, width| again(l, width));
    title.connect_label_notify(move |l| {
        if l.is_mapped() {
            b2(l, l.root().map_or(0, |r| r.width()));
        }
    });
}

/// The top bar of a pushed screen (CtrlSubTopBar): a 44 square back button with a thin edge, then
/// the title in bold on the left; actions go on the right (pack_end). The back button hides on the
/// first page (nothing to go back to).
pub fn back_bar(title: &str) -> adw::HeaderBar {
    let hb = adw::HeaderBar::builder().show_back_button(false).show_start_title_buttons(false).show_end_title_buttons(false).css_classes(["ctrl-backbar"]).build();
    hb.set_title_widget(Some(&gtk::Box::new(gtk::Orientation::Horizontal, 0)));
    let back = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(t("Back")).css_classes(["square-button"]).valign(gtk::Align::Center).action_name("navigation.pop").build();
    hb.pack_start(&back);
    if !title.is_empty() {
        let tl = gtk::Label::builder().label(title).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["back-title"]).valign(gtk::Align::Center).build();
        // (Beside the buttons at the other end, not under them.)
        hb.pack_start(&super::title_slot::Slot::around(&tl));
        title_fits(&tl, &hb);
    }
    hb.connect_map(move |hb| {
        let page = hb.ancestor(adw::NavigationPage::static_type()).and_downcast::<adw::NavigationPage>();
        let nav = hb.ancestor(adw::NavigationView::static_type()).and_downcast::<adw::NavigationView>();
        let can = match (page, nav) {
            (Some(p), Some(n)) => n.previous_page(&p).is_some(),
            _ => true,
        };
        back.set_visible(can);
    });
    hb
}

/// A light tick through feedbackd, like Android's haptic feedback (switches, the tab bar).
pub fn haptic(event: &'static str) {
    crate::haptic::haptic(crate::app_id(), event);
}

/// A vertical box in a scrolled, width-clamped column (the usual screen body).
pub fn scroll(body: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder().maximum_size(720).tightening_threshold(560).child(body).build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&clamp).build()
}

/// A vertical box for a screen body, with the usual bottom padding.
pub fn column() -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Vertical, 0);
    b.set_margin_bottom(24);
    b
}

/// Mono, upper-case section label in the muted colour.
pub fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text.to_uppercase()).xalign(0.0).css_classes(["ctrl-label"]).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).build()
}

// ---------------------------------------------------------------- groups and rows

/// A group of rows: optional label above, a rounded list, optional footer below.
#[derive(Clone)]
pub struct Group {
    pub root: gtk::Box,
    pub list: gtk::ListBox,
    footer: gtk::Label,
}

impl Group {
    pub fn new(title: Option<&str>) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let title_l = label(title.unwrap_or(""));
        title_l.add_css_class("group-title");
        title_l.set_visible(title.is_some());
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        list.add_css_class("group-body");
        let footer = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["group-footer"]).visible(false).build();
        root.append(&title_l);
        root.append(&list);
        root.append(&footer);
        root.set_margin_top(if title.is_some() { 0 } else { 14 });
        Self { root, list, footer }
    }
    pub fn with_footer(self, text: &str) -> Self {
        self.set_footer(Some(text));
        self
    }
    pub fn set_footer(&self, text: Option<&str>) {
        self.footer.set_label(text.unwrap_or(""));
        self.footer.set_visible(text.is_some_and(|t| !t.is_empty()));
    }
    /// Adds a row (any widget).
    pub fn add(&self, w: &impl IsA<gtk::Widget>) {
        self.list.append(w);
    }
}

/// A row's icon in its small rounded tile (GroupRow: 36, corners 12, the raised tone, icon 18).
pub fn row_tile(name: &str) -> gtk::Image {
    let i = gtk::Image::from_icon_name(name);
    i.add_css_class("row-tile");
    i.set_valign(gtk::Align::Center);
    i
}

fn prefix_icon(row: &adw::ActionRow, icon: Option<&str>) {
    if let Some(i) = icon {
        row.add_prefix(&row_tile(i));
    }
}

/// A row with a title and optional subtitle and icon. Not tappable.
pub fn row(title: &str, subtitle: Option<&str>, icon: Option<&str>) -> adw::ActionRow {
    let r = adw::ActionRow::builder().title(glib::markup_escape_text(title)).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    r.set_subtitle_lines(0);
    prefix_icon(&r, icon);
    r
}

/// A tappable row with a chevron.
pub fn nav_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A tappable row without a chevron.
pub fn button_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, on: impl Fn() + 'static) -> adw::ActionRow {
    let r = row(title, subtitle, icon);
    r.set_activatable(true);
    r.connect_activated(move |_| on());
    r
}

/// A switch row; `on` gets the new value when you flip it.
pub fn switch_row(title: &str, subtitle: Option<&str>, icon: Option<&str>, active: bool, on: impl Fn(bool) + 'static) -> adw::SwitchRow {
    let r = adw::SwitchRow::builder().title(glib::markup_escape_text(title)).active(active).build();
    if let Some(s) = subtitle.filter(|s| !s.is_empty()) {
        r.set_subtitle(&glib::markup_escape_text(s));
    }
    if let Some(i) = icon {
        r.add_prefix(&row_tile(i));
    }
    r.connect_active_notify(move |r| {
        // A light tick when flipped, like the system switches (islandToggle).
        haptic(if r.is_active() { crate::haptic::ON } else { crate::haptic::OFF });
        on(r.is_active())
    });
    r
}

/// A row showing the current choice; tapping it opens [choose].
pub fn choice_row<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon: Option<&str>, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, l)| l.clone()).unwrap_or_default();
    let r = row(title, Some(&current), icon);
    r.add_suffix(&gtk::Image::from_icon_name("pan-down-symbolic"));
    r.set_activatable(true);
    let state = Rc::new(RefCell::new(selected));
    let on = Rc::new(on);
    let (w, t2) = (win.clone(), title.to_string());
    r.connect_activated(move |row| {
        let (row, state, on, options) = (row.clone(), state.clone(), on.clone(), options.clone());
        let sel = state.borrow().clone();
        choose(&w, &t2, None, options.clone(), Some(sel), move |v| {
            row.set_subtitle(&glib::markup_escape_text(&options.iter().find(|(x, _)| *x == v).map(|(_, l)| l.clone()).unwrap_or_default()));
            state.replace(v.clone());
            on(v);
        });
    });
    r
}

// ---------------------------------------------------------------- dialogs

/// The top bar of a sheet. A title that doesn't fit on one line (large text, a long name) wraps instead of being cut off.
pub fn sheet_bar(title: &str) -> adw::HeaderBar {
    let l = gtk::Label::builder().label(title).max_width_chars(40).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).natural_wrap_mode(gtk::NaturalWrapMode::None).lines(3).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["title"]).valign(gtk::Align::Center).build();
    adw::HeaderBar::builder().title_widget(&super::title_slot::Slot::around(&l)).build()
}

/// A bottom sheet / dialog listing `options`; the chosen one goes to `on` (ChoiceSheet).
pub fn choose<T: Clone + PartialEq + 'static>(win: &Window, title: &str, body: Option<&str>, options: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) {
    let d = adw::Dialog::builder().title(title).content_width(420).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let on = Rc::new(on);
    let mut group: Option<gtk::CheckButton> = None;
    for (v, l) in options {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&l)).activatable(true).build();
        let check = gtk::CheckButton::new();
        if let Some(g) = &group {
            check.set_group(Some(g));
        } else {
            group = Some(check.clone());
        }
        check.set_active(selected.as_ref() == Some(&v));
        check.set_can_target(false);
        r.add_prefix(&check);
        let (d, on) = (d.clone(), on.clone());
        r.connect_activated(move |_| {
            d.close();
            on(v.clone());
        });
        list.append(&r);
    }
    let body_box = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body_box.set_margin_start(12);
    body_box.set_margin_end(12);
    body_box.set_margin_bottom(18);
    if let Some(b) = body {
        body_box.append(&gtk::Label::builder().label(b).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).css_classes(["dim-label"]).build());
    }
    body_box.append(&list);
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(560).child(&body_box).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&sheet_bar(title));
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

/// The buttons of a question show their whole text, on two lines when it's long in large text.
pub fn whole_buttons(w: &gtk::Widget) {
    if let Some(l) = w.downcast_ref::<gtk::Button>().and_then(|b| b.child()).and_downcast::<gtk::Label>() {
        l.set_ellipsize(gtk::pango::EllipsizeMode::None);
        l.set_wrap(true);
        l.set_justify(gtk::Justification::Center);
        // (The dialog counts with one line: the room for a second one is asked for when its width is known.)
        l.add_tick_callback(|l, _| {
            if l.width() == 0 {
                return gtk::glib::ControlFlow::Continue;
            }
            l.set_height_request(-1); // (what was asked for a longer text)
            l.set_height_request(l.measure(gtk::Orientation::Vertical, l.width()).1);
            gtk::glib::ControlFlow::Break
        });
        return;
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        whole_buttons(&ch);
        c = ch.next_sibling();
    }
}

/// Asks before doing something. `destructive` paints the confirm button red.
pub fn confirm(win: &Window, title: &str, body: Option<&str>, confirm_label: &str, destructive: bool, on: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", if destructive { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
    d.set_default_response(Some("cancel"));
    d.set_close_response("cancel");
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on();
        }
    });
    d.present(Some(win.widget()));
}

/// Asks whether something done to the history here should be done in your YouTube account too.
/// Nothing changes on YouTube unless "On YouTube too" is chosen; Cancel does nothing at all
/// (without `cancel`, closing the dialog means "Only here").
pub fn youtube_too(win: &Window, title: &str, body: &str, cancel: bool, only_here: impl Fn() + 'static, also_youtube: impl Fn() + 'static) {
    let d = adw::AlertDialog::new(Some(title), Some(body));
    d.connect_map(|d| whole_buttons(d.upcast_ref()));
    if cancel {
        d.add_responses(&[("cancel", t("Cancel"))]);
    }
    d.add_responses(&[("here", t("Only here")), ("youtube", t("On YouTube too"))]);
    d.set_response_appearance("youtube", adw::ResponseAppearance::Destructive);
    d.set_default_response(Some(if cancel { "cancel" } else { "here" }));
    d.set_close_response(if cancel { "cancel" } else { "here" });
    d.connect_response(None, move |_, r| match r {
        "here" => only_here(),
        "youtube" => also_youtube(),
        _ => {}
    });
    d.present(Some(win.widget()));
}

/// Runs `work` (a change in your YouTube account you asked for) and says whether YouTube did it.
pub fn on_youtube<F: std::future::Future<Output = bool> + 'static>(win: &Window, work: F) {
    let w = win.clone();
    crate::rt::spawn_local(async move {
        let ok = work.await;
        w.toast(if ok { t("Done on YouTube too") } else { t("YouTube didn't do it: nothing changed there") });
    });
}

/// A dialog with a longer text to read (scrolls), and Close.
pub fn text_dialog(win: &Window, title: &str, body: &str) {
    let d = adw::AlertDialog::new(Some(title), None);
    let l = gtk::Label::builder().label(body).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).selectable(false).build();
    let sc = gtk::ScrolledWindow::builder().child(&l).hscrollbar_policy(gtk::PolicyType::Never).max_content_height(420).propagate_natural_height(true).build();
    d.set_extra_child(Some(&sc));
    d.add_responses(&[("close", t("Close"))]);
    d.set_close_response("close");
    d.present(Some(win.widget()));
}

/// "Clear watch history?": here, and (only when you say so, with history sync on) in your YouTube account too.
pub fn clear_history(win: &Window) {
    use crate::data::{history_sync, library};
    if history_sync::on() {
        let w = win.clone();
        youtube_too(
            win,
            t("Clear watch history?"),
            t("Removes every video and resume position from the history on this phone.\n\n\"On YouTube too\" also clears the watch history of your YouTube account, on all your devices. That can't be undone."),
            true,
            library::clear_history,
            move || {
                library::clear_history();
                on_youtube(&w, history_sync::clear_remote());
            },
        );
    } else {
        confirm(win, t("Clear watch history?"), Some(t("Removes every video and resume position from the history on this phone.")), t("Clear"), true, library::clear_history);
    }
}

/// Asks for a line of text.
pub fn prompt(win: &Window, title: &str, body: Option<&str>, initial: &str, placeholder: &str, confirm_label: &str, purpose: gtk::InputPurpose, on: impl Fn(String) + 'static) {
    let d = adw::AlertDialog::new(Some(title), body);
    let e = gtk::Entry::builder().text(initial).placeholder_text(placeholder).input_purpose(purpose).activates_default(true).build();
    crate::ui::hint::fits(&e);
    crate::ui::widgets::said_as(&e, title);
    d.set_extra_child(Some(&e));
    d.add_responses(&[("cancel", t("Cancel")), ("ok", confirm_label)]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("ok"));
    d.set_close_response("cancel");
    let e2 = e.clone();
    d.connect_response(None, move |_, r| {
        if r == "ok" {
            on(e2.text().to_string());
        }
    });
    d.present(Some(win.widget()));
    e.grab_focus();
}

// ---------------------------------------------------------------- states

/// A centred message with an icon and optional button (MessageView).
pub fn empty(icon: &str, title: &str, body: Option<&str>) -> adw::StatusPage {
    let s = adw::StatusPage::builder().icon_name(icon).title(title).build();
    if let Some(b) = body {
        s.set_description(Some(&glib::markup_escape_text(b)));
    }
    s.add_css_class("compact");
    // As tall as its text in a page that scrolls: it scrolls by itself, so there it would shrink to its icon when there is
    // little height.
    s.connect_realize(|s| {
        let page = s.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
        if let (Some(p), Some(inner)) = (page, s.first_child().and_downcast::<gtk::ScrolledWindow>()) {
            if p.vscrollbar_policy() != gtk::PolicyType::Never {
                inner.set_vscrollbar_policy(gtk::PolicyType::Never);
            }
        } else if s.ancestor(adw::ViewStack::static_type()).is_some() {
            // On a tab: with little height its last line or button would stay behind the floating tab bar.
            match s.child() {
                Some(c) => c.set_margin_bottom(BOTTOM_CLEARANCE),
                None => s.set_child(Some(&gtk::Box::builder().height_request(BOTTOM_CLEARANCE).build())),
            }
        }
    });
    s
}

pub fn empty_with_button(icon: &str, title: &str, body: Option<&str>, button: &str, on: impl Fn() + 'static) -> adw::StatusPage {
    let s = empty(icon, title, body);
    let b = gtk::Button::builder().label(button).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    crate::ui::fit::button(&b);
    b.connect_clicked(move |_| on());
    s.set_child(Some(&b));
    s
}

pub fn loading() -> gtk::Widget {
    let s = adw::Spinner::new();
    s.set_size_request(40, 40);
    s.set_halign(gtk::Align::Center);
    s.set_valign(gtk::Align::Center);
    s.set_vexpand(true);
    s.set_margin_top(40);
    s.set_margin_bottom(40);
    s.upcast()
}

/// "Couldn't load this" with the reason and a Retry button.
pub fn error_view(err: &anyhow::Error, retry: impl Fn() + 'static) -> adw::StatusPage {
    empty_with_button("dialog-warning-symbolic", t("Couldn't load this"), Some(&crate::ui::util::humanize(err)), t("Retry"), retry)
}

/// A screen area that is loading, failed, or shows content. `load` runs on Tokio (it is told
/// whether this is a refresh that was asked for: then past every cache); `show` builds the content
/// on the main loop. A list in it can be pulled down to refresh: the old content stays until the
/// new is there, and stays with a message when that fails.
pub struct Loader<T: Send + 'static> {
    pub root: gtk::Overlay,
    stack: gtk::Stack,
    pull: Rc<crate::ui::pull::Refresh>,
    pullable: bool,
    load: LoadFn<T>,
    show: Rc<dyn Fn(T) -> gtk::Widget>,
}

type LoadFn<T> = Rc<dyn Fn(bool) -> std::pin::Pin<Box<dyn Future<Output = anyhow::Result<T>> + Send>>>;

impl<T: Send + 'static> Loader<T> {
    pub fn new<F, Fut, S>(load: F, show: S) -> Rc<Self>
    where
        F: Fn(bool) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
        S: Fn(T) -> gtk::Widget + 'static,
    {
        Self::make(load, show, true)
    }

    /// Without pull to refresh (comments), or for content that brings its own (a channel).
    pub fn fixed<F, Fut, S>(load: F, show: S) -> Rc<Self>
    where
        F: Fn(bool) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
        S: Fn(T) -> gtk::Widget + 'static,
    {
        Self::make(load, show, false)
    }

    fn make<F, Fut, S>(load: F, show: S, pullable: bool) -> Rc<Self>
    where
        F: Fn(bool) -> Fut + 'static,
        Fut: Future<Output = anyhow::Result<T>> + Send + 'static,
        S: Fn(T) -> gtk::Widget + 'static,
    {
        let stack = gtk::Stack::builder().vexpand(true).transition_type(gtk::StackTransitionType::Crossfade).build();
        stack.add_named(&loading(), Some("loading"));
        let pull = crate::ui::pull::Refresh::new(&stack);
        let me = Rc::new(Self { root: pull.root.clone(), stack, pull, pullable, load: Rc::new(move |asked| Box::pin(load(asked))), show: Rc::new(show) });
        me.run(false);
        me
    }

    /// Asks again, past the caches; what is on screen stays until the answer is there.
    pub fn refresh(self: &Rc<Self>) {
        self.run(true);
    }

    /// Puts `w` on screen (the same data shown another way).
    pub fn set(self: &Rc<Self>, w: &gtk::Widget) {
        if let Some(old) = self.stack.child_by_name("content") {
            self.stack.remove(&old);
            crate::ui::release::removed(&old);
        }
        if self.pullable {
            if let Some(list) = crate::ui::pull::list_in(w) {
                // (Let go with the content, release.rs.)
                let me = self.clone();
                crate::ui::pull::on_pull(&list, move || me.refresh());
            }
        }
        self.stack.add_named(w, Some("content"));
        self.stack.set_visible_child_name("content");
    }

    fn run(self: &Rc<Self>, asked: bool) {
        let shown = self.stack.child_by_name("content").is_some();
        if !self.pull.begin(shown) {
            return;
        }
        if !shown {
            self.stack.set_visible_child_name("loading");
        }
        let fut = (self.load)(asked);
        let me = self.clone();
        rt::spawn_local(async move {
            let r = rt::run(fut).await;
            me.pull.end();
            match r {
                Ok(v) => me.set(&(me.show)(v)),
                Err(e) if shown => crate::ui::pull::failed(&e),
                Err(e) => {
                    if let Some(old) = me.stack.child_by_name("error") {
                        me.stack.remove(&old);
                        crate::ui::release::removed(&old);
                    }
                    let m2 = me.clone();
                    let v = error_view(&e, move || m2.run(asked));
                    me.stack.add_named(&v, Some("error"));
                    me.stack.set_visible_child_name("error");
                }
            }
        });
    }
}

// ---------------------------------------------------------------- small pieces

/// A wrapped body text label.
pub fn text(s: &str, css: &[&str]) -> gtk::Label {
    let l = gtk::Label::builder().label(s).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).xalign(0.0).build();
    for c in css {
        l.add_css_class(c);
    }
    l
}

/// The main call to action: accent fill, 52px tall.
pub fn cta(label: &str, icon: Option<&str>, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().css_classes(["cta"]).build();
    let content = adw::ButtonContent::builder().label(label).build();
    match icon {
        Some(i) => content.set_icon_name(i),
        // Without an icon AdwButtonContent still keeps room for one, and the label sat off-centre.
        None => {
            // The icon sits inside the content's own box.
            let mut w = content.first_child();
            while let Some(c) = w {
                if c.is::<gtk::Image>() {
                    c.set_visible(false);
                    break;
                }
                w = c.first_child();
            }
        }
    }
    b.set_child(Some(&content));
    b.connect_clicked(on);
    b
}

/// A header button with an icon and a tooltip.
pub fn icon_button(icon: &str, tooltip: &str, on: impl Fn(&gtk::Button) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["flat"]).build();
    b.connect_clicked(on);
    b
}

/// The chosen chip is always in view, also one past the edge (large text, a page opened on it).
fn keep_chosen_in_view(sc: &gtk::ScrolledWindow, chips: &gtk::Box) {
    let show = {
        let (sc, chips) = (sc.downgrade(), chips.downgrade());
        Rc::new(move || {
            let (Some(sc), Some(chips)) = (sc.upgrade(), chips.upgrade()) else { return };
            let mut c = chips.first_child();
            while let Some(w) = c {
                if w.downcast_ref::<gtk::ToggleButton>().is_some_and(|b| b.is_active()) {
                    if let Some(r) = w.compute_bounds(&chips) {
                        let room = (chips.margin_start() + chips.margin_end()) as f32;
                        sc.hadjustment().clamp_page(r.x() as f64, (r.x() + r.width() + room) as f64);
                    }
                    return;
                }
                c = w.next_sibling();
            }
        })
    };
    // (Laid out for the first time, or for another width.)
    let s2 = show.clone();
    sc.hadjustment().connect_changed(move |_| {
        let s = s2.clone();
        glib::idle_add_local_once(move || s());
    });
    let mut c = chips.first_child();
    while let Some(w) = c {
        if let Some(b) = w.downcast_ref::<gtk::ToggleButton>() {
            let s = show.clone();
            b.connect_toggled(move |b| {
                if b.is_active() {
                    s();
                }
            });
        }
        c = w.next_sibling();
    }
}

/// A row of toggle chips, one per item, exactly one checked (server chips, filter chips).
pub fn chips<T: Clone + PartialEq + 'static>(items: Vec<(T, String)>, selected: Option<T>, on: impl Fn(T) + 'static) -> gtk::ScrolledWindow {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    b.add_css_class("filter-chips");
    b.set_margin_start(14);
    b.set_margin_end(14);
    b.set_margin_top(4);
    b.set_margin_bottom(6);
    let on = Rc::new(on);
    let mut first: Option<gtk::ToggleButton> = None;
    for (v, l) in items {
        let tb = gtk::ToggleButton::builder().label(l).build();
        if let Some(f) = &first {
            tb.set_group(Some(f));
        } else {
            first = Some(tb.clone());
        }
        tb.set_active(selected.as_ref() == Some(&v));
        let on = on.clone();
        tb.connect_toggled(move |tb| {
            if tb.is_active() {
                on(v.clone());
            }
        });
        b.append(&tb);
    }
    let sc = crate::ui::widgets::hrail(&b);
    keep_chosen_in_view(&sc, &b);
    sc
}

/// A sideways list (rails, chips, the watch page's buttons) that scrolls by touch inside a vertical
/// page: see [install_hswipe].
pub fn hrail(child: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let sw = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(child).build();
    sw.add_css_class("hrail");
    // Its own touch drag would never win against the page's (GTK runs both in the capture phase,
    // the page first); the window's [install_hswipe] scrolls it instead.
    sw.set_kinetic_scrolling(false);
    sw
}

/// A sideways list that is made anew starts where the one before it stood (`place`).
pub fn rail_at(r: &gtk::ScrolledWindow, place: &Rc<Cell<f64>>) {
    let (a, at) = (r.hadjustment(), place.get());
    if at > 0.0 {
        if let Some(c) = r.child().and_then(|v| v.first_child()) {
            stay(&c);
        }
        // Before its first layout, which keeps this place as far as the list reaches.
        a.configure(at, 0.0, at + 1.0, 0.0, 0.0, 1.0);
    }
    let place = place.clone();
    a.connect_value_changed(move |a| place.set(a.value()));
}

/// Touch swipes on sideways lists ([hrail]) inside vertically scrolling pages. A GtkScrolledWindow
/// claims every touch drag past the threshold in any direction, and the outer (vertical) one sees
/// it first, so sideways lists couldn't be swiped by finger. This one gesture on the window, before
/// both, takes only drags that start on an hrail and go mostly sideways; anything else it lets go at
/// once, so vertical swipes always scroll the page.
pub fn install_hswipe(win: &impl IsA<gtk::Widget>) {
    let g = gtk::GestureDrag::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
    g.set_touch_only(true);
    struct St {
        rail: Option<gtk::ScrolledWindow>,
        start: f64,
        decided: bool,
        last: (f64, i64),
        velocity: f64,
    }
    let st = Rc::new(RefCell::new(St { rail: None, start: 0.0, decided: false, last: (0.0, 0), velocity: 0.0 }));
    {
        let st = st.clone();
        g.connect_drag_begin(move |g, x, y| {
            let mut s = st.borrow_mut();
            s.rail = None;
            s.decided = false;
            s.velocity = 0.0;
            let w = g.widget();
            let picked = w.as_ref().and_then(|w| w.pick(x, y, gtk::PickFlags::DEFAULT));
            let mut cur = picked;
            while let Some(c) = cur {
                if c.has_css_class("hrail") {
                    if let Ok(sw) = c.clone().downcast::<gtk::ScrolledWindow>() {
                        s.start = sw.hadjustment().value();
                        s.rail = Some(sw);
                    }
                    break;
                }
                cur = c.parent();
            }
            s.last = (0.0, glib::monotonic_time());
            let deny = s.rail.is_none();
            // set_state can emit drag-end at once: never hold the borrow across it
            drop(s);
            if deny {
                g.set_state(gtk::EventSequenceState::Denied);
            }
        });
    }
    {
        let st = st.clone();
        g.connect_drag_update(move |g, dx, dy| {
            let mut s = st.borrow_mut();
            let Some(sw) = s.rail.clone() else { return };
            if !s.decided {
                if dx.abs() < 10.0 && dy.abs() < 10.0 {
                    return;
                }
                if dx.abs() > dy.abs() * 1.2 {
                    s.decided = true;
                    drop(s);
                    g.set_state(gtk::EventSequenceState::Claimed);
                    s = st.borrow_mut();
                } else {
                    s.rail = None;
                    drop(s);
                    g.set_state(gtk::EventSequenceState::Denied);
                    return;
                }
            }
            let a = sw.hadjustment();
            a.set_value((s.start - dx).clamp(a.lower(), (a.upper() - a.page_size()).max(a.lower())));
            let now = glib::monotonic_time();
            let dt = (now - s.last.1).max(1) as f64 / 1_000_000.0;
            s.velocity = 0.7 * ((dx - s.last.0) / dt) + 0.3 * s.velocity;
            s.last = (dx, now);
        });
    }
    g.connect_drag_end(move |_, _, _| {
        let Ok(mut s) = st.try_borrow_mut() else { return };
        let (Some(sw), true) = (s.rail.take(), s.decided) else { return };
        // A flick keeps going a little, slowing down.
        let a = sw.hadjustment();
        let to = (a.value() - s.velocity * 0.35).clamp(a.lower(), (a.upper() - a.page_size()).max(a.lower()));
        if (to - a.value()).abs() > 2.0 {
            let target = adw::PropertyAnimationTarget::new(&a, "value");
            let anim = adw::TimedAnimation::builder().widget(&sw).value_from(a.value()).value_to(to).duration(450).easing(adw::Easing::EaseOutCubic).target(&target).build();
            anim.play();
        }
    });
    win.add_controller(g);
}

/// Copies `text` to the clipboard and says so.
pub fn copy(win: &Window, text: &str) {
    win.widget().clipboard().set_text(text);
    win.toast(t("Copied"));
}

/// Opens a web link in the browser.
pub fn open_url(win: &Window, url: &str) {
    crate::ui::lock::expect_return();
    let launcher = gtk::UriLauncher::new(url);
    launcher.launch(Some(win.widget()), gtk::gio::Cancellable::NONE, |_| {});
}

/// The name of a field for a screen reader, where the field shows it as a hint only.
pub fn said_as(e: &impl IsA<gtk::Editable>, name: &str) {
    let e: &gtk::Editable = e.as_ref();
    // (An entry has the focus itself; in an entry row it is the text in it, named by a label that may be empty.)
    e.update_property(&[gtk::accessible::Property::Label(name)]);
    if let Some(typed) = e.delegate().and_downcast::<gtk::Text>() {
        typed.reset_relation(gtk::AccessibleRelation::LabelledBy);
        typed.update_property(&[gtk::accessible::Property::Label(name)]);
    }
}
