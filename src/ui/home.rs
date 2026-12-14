// SPDX-License-Identifier: GPL-3.0-only
//! Home, Shorts, Subscriptions and Library on the floating tab bar, the mini player above it, and
//! the top bar with search and your profile (You).

use adw::prelude::*;

use crate::i18n::t;
use crate::ui::window::Window;

/// Your profile (a plain picture: there's no account), top right on every main screen; opens You.
pub fn avatar_button(win: &Window) -> gtk::Widget {
    let b = gtk::Button::builder().icon_name("avatar-default-symbolic").tooltip_text(t("You")).css_classes(["square-button", "avatar-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    b.connect_clicked(move |_| crate::ui::you::open(&w));
    b.upcast()
}

/// A header with the TubeCtrl wordmark, search and You.
pub fn top_bar(win: &Window) -> adw::HeaderBar {
    let h = adw::HeaderBar::builder().css_classes(["tab-top"]).build();
    h.set_show_title(false);
    let mark = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    mark.set_margin_start(4);
    mark.append(&gtk::Image::builder().icon_name("tube-logo-symbolic").pixel_size(22).css_classes(["wordmark-logo"]).build());
    mark.append(&gtk::Label::builder().label("TubeCtrl").css_classes(["ctrl-wordmark"]).build());
    h.pack_start(&mark);
    h.pack_end(&avatar_button(win));
    let search = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(t("Search")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    let w = win.clone();
    search.connect_clicked(move |_| crate::ui::search::open(&w, None));
    h.pack_end(&search);
    h
}

/// The floating tab bar (CtrlBottomBar): a pill only as wide as its tabs, centred, in the see-through
/// bar tone over a blur of the page (blurbar.rs) with a thin edge and a soft shadow. Icons only (the
/// names are tooltips and accessible labels, so the bar fits a 360 px phone in every language); the
/// selected tab is a soft pill of a deeper accent tone. A light tick on change.
fn tab_bar(stack: &adw::ViewStack, tabs: &[(&'static str, &'static str, &'static str)]) -> gtk::Box {
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    bar.add_css_class("ctrl-tabbar");
    bar.set_halign(gtk::Align::Center);
    let mut parts: Vec<(&'static str, gtk::Button)> = vec![];
    for (name, title, icon_name) in tabs {
        let img = gtk::Image::builder().icon_name(*icon_name).pixel_size(22).build();
        let b = gtk::Button::builder().child(&img).css_classes(["ctrl-tab"]).tooltip_text(*title).build();
        b.update_property(&[gtk::accessible::Property::Label(title)]);
        let (st, n) = (stack.clone(), *name);
        b.connect_clicked(move |_| {
            if st.visible_child_name().as_deref() != Some(n) {
                crate::ui::widgets::haptic("button-pressed");
            }
            st.set_visible_child_name(n);
        });
        bar.append(&b);
        parts.push((name, b));
    }
    let update = move |st: &adw::ViewStack| {
        let cur = st.visible_child_name();
        for (name, b) in &parts {
            let sel = cur.as_deref() == Some(*name);
            if sel {
                b.add_css_class("selected");
                b.update_state(&[gtk::accessible::State::Selected(Some(true))]);
            } else {
                b.remove_css_class("selected");
                b.update_state(&[gtk::accessible::State::Selected(Some(false))]);
            }
        }
    };
    update(stack);
    stack.connect_visible_child_name_notify(update);
    bar
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let stack = adw::ViewStack::new();
    let tabs: [(&'static str, &'static str, &'static str); 4] = [
        ("home", t("Home"), "go-home-symbolic"),
        ("shorts", t("Shorts"), "tube-shorts-symbolic"),
        ("subscriptions", t("Subscriptions"), "tube-subscriptions-symbolic"),
        ("library", t("Library"), "folder-videos-symbolic"),
    ];
    let mut headers = vec![];
    for (name, title, icon) in tabs.iter().copied() {
        let h = top_bar(win);
        let content: gtk::Widget = match name {
            "home" => crate::ui::feed::tab(win),
            "shorts" => crate::ui::shorts::tab(win),
            "subscriptions" => crate::ui::subs::tab(win),
            _ => crate::ui::library::tab(win),
        };
        let tv = adw::ToolbarView::new();
        // The Shorts tab is all picture: no header there.
        if name != "shorts" {
            tv.add_top_bar(&h);
        }
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let bar = tab_bar(&stack, &tabs);
    // The mini player sits just above the tab bar (it moves to the bottom of pushed screens).
    let bottom = gtk::Box::new(gtk::Orientation::Vertical, 10);
    bottom.set_valign(gtk::Align::End);
    let mini_slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    mini_slot.add_css_class("mini-slot-home");
    // Both float over the page with the page blurred behind them (blurbar.rs).
    bottom.append(&crate::ui::blurbar::BlurBar::new(&mini_slot, &stack, 22.0, true));
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    bottom.append(&bar_blur);
    let overlay = gtk::Overlay::new();
    overlay.set_child(Some(&stack));
    overlay.add_overlay(&bottom);
    // Tablets and foldables: the tabs move to the header, the floating bar goes.
    let wide = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MinWidth, 700.0, adw::LengthUnit::Sp));
    wide.add_setter(&bar_blur, "visible", Some(&false.to_value()));
    for h in &headers {
        let top = adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).visible(false).build();
        h.set_title_widget(Some(&top));
        h.set_show_title(true);
        wide.add_setter(&top, "visible", Some(&true.to_value()));
    }
    win.widget().add_breakpoint(wide);
    win.set_tabs(Some(stack.clone()));
    win.set_home_mini_slot(&mini_slot);
    // The mini player moves away on the Shorts tab; Shorts pause when you leave their tab.
    let w = win.clone();
    stack.connect_visible_child_name_notify(move |st| {
        w.place_mini_player();
        crate::ui::shorts::tab_visible(st.visible_child_name().as_deref() == Some("shorts"));
    });
    // For checking screens on a device: TUBECTRL_TAB=shorts, TUBECTRL_PAGE=you|settings|watch/<id>|…
    if let Ok(t) = std::env::var("TUBECTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    // TUBECTRL_TEST_BACK=10: back from the page after 10 s (the mini player); TUBECTRL_TEST_CLOSE=20:
    // closes the window after 20 s (background playback).
    if crate::test_mode() {
        if let Some(secs) = std::env::var("TUBECTRL_TEST_BACK").ok().and_then(|v| v.parse::<u32>().ok()) {
            let w = win.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || w.pop());
        }
        // TUBECTRL_TEST_FRAMES=12: after 12 s, scrolls the visible tab's list for 4 s, one step a
        // frame (as a fling does), and prints the frame times (with or without blur: CTRL_BLUR=0).
        if let Some(secs) = std::env::var("TUBECTRL_TEST_FRAMES").ok().and_then(|v| v.parse::<u32>().ok()) {
            let st = stack.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || frame_test(&st));
        }
        if let Some(secs) = std::env::var("TUBECTRL_TEST_CLOSE").ok().and_then(|v| v.parse::<u32>().ok()) {
            let w = win.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || w.widget().close());
        }
    }
    if let Ok(p) = std::env::var("TUBECTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || crate::ui::open_target(&w, &p));
    }
    adw::NavigationPage::builder().title("TubeCtrl").tag("home").child(&overlay).build()
}

/// Scrolls the visible tab's list for 4 s and prints the frame times (TUBECTRL_TEST_FRAMES).
fn frame_test(stack: &adw::ViewStack) {
    fn find(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
        if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let a = sw.vadjustment();
            if sw.is_mapped() && !sw.has_css_class("hrail") && a.upper() > a.page_size() + 10.0 {
                return Some(sw.clone());
            }
        }
        let mut c = w.first_child();
        while let Some(ch) = c {
            if let Some(s) = find(&ch) {
                return Some(s);
            }
            c = ch.next_sibling();
        }
        None
    }
    let Some(sw) = stack.visible_child().and_then(|c| find(&c)) else {
        eprintln!("TEST frames: no list to scroll");
        return;
    };
    let Some(clock) = sw.frame_clock() else { return };
    let times = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
    let start = clock.frame_time();
    let t2 = times.clone();
    let handler = clock.connect_after_paint(move |c| t2.borrow_mut().push(c.frame_time()));
    let handler = std::rc::Rc::new(std::cell::RefCell::new(Some(handler)));
    let c2 = clock.clone();
    sw.add_tick_callback(move |sw, c| {
        let a = sw.vadjustment();
        let elapsed = (c.frame_time() - start) as f64 / 1_000_000.0;
        // Down and back up at about 1500 px/s (a brisk fling).
        let span = (a.upper() - a.page_size()).max(1.0);
        let pos = (elapsed * 1500.0) % (2.0 * span);
        a.set_value(if pos > span { 2.0 * span - pos } else { pos });
        if elapsed < 4.0 {
            return gtk::glib::ControlFlow::Continue;
        }
        if let Some(h) = handler.borrow_mut().take() {
            c2.disconnect(h);
        }
        let t = times.borrow();
        let mut d: Vec<f64> = t.windows(2).map(|w| (w[1] - w[0]) as f64 / 1000.0).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if d.is_empty() {
            eprintln!("TEST frames: none");
        } else {
            let n = d.len();
            let mean = d.iter().sum::<f64>() / n as f64;
            eprintln!(
                "TEST frames: blur={} frames={} mean={:.1}ms median={:.1}ms p95={:.1}ms max={:.1}ms fps={:.1} over16.7ms={} over33ms={}",
                crate::ui::blurbar::enabled(),
                n + 1,
                mean,
                d[n / 2],
                d[(n * 95 / 100).min(n - 1)],
                d[n - 1],
                1000.0 / mean,
                d.iter().filter(|x| **x > 17.5).count(),
                d.iter().filter(|x| **x > 34.0).count()
            );
        }
        gtk::glib::ControlFlow::Break
    });
}
