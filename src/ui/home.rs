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
                crate::ui::widgets::haptic(crate::haptic::TOUCH);
            } else if n == "shorts" {
                // The first Short, and from there a new list.
                crate::ui::shorts::tapped_again();
            } else {
                // The tab you're on: back to the top of its page.
                if let Some(page) = st.visible_child() {
                    to_top(&page);
                }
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

/// The library or the sign-in can't be read right now: nothing may be concluded from them being empty.
pub fn keyring_silent() -> bool {
    crate::data::library::locked() || crate::data::account::waiting()
}

/// Shown while the keyring doesn't answer: what is missing below isn't gone.
fn keyring_banner() -> adw::Banner {
    let b = adw::Banner::builder().title(t("This phone's keyring isn't answering. Your sign-in and library are safe and come back when it does.")).button_label(t("Try again")).build();
    let show = {
        let b = b.downgrade();
        move || {
            if let Some(b) = b.upgrade() {
                b.set_revealed(keyring_silent());
            }
        }
    };
    show();
    crate::data::library::watch(&b, show);
    b.connect_button_clicked(|_| try_keyring());
    b
}

/// "Try again": also shows the keyring's password prompt again, if it's locked.
pub fn try_keyring() {
    crate::data::guard::ask_again();
    crate::data::library::try_again();
    crate::data::account::again();
}

pub fn page(win: &Window) -> adw::NavigationPage {
    // (A page that is not shown says nothing about how wide the shown one is.)
    let stack = adw::ViewStack::builder().hhomogeneous(false).vhomogeneous(false).build();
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
            tv.add_top_bar(&keyring_banner());
        }
        tv.set_content(Some(&content));
        stack.add_titled_with_icon(&tv, Some(name), title, icon);
        headers.push(h);
    }
    let bar = tab_bar(&stack, &tabs);
    // The mini player sits just above the tab bar (it moves to the bottom of pushed screens).
    let bottom = crate::ui::through::vertical(10);
    bottom.set_valign(gtk::Align::End);
    let mini_slot = crate::ui::through::vertical(0);
    mini_slot.add_css_class("mini-slot-home");
    // The mini player floats over the page as the series' glass card (92%, unblurred, as the
    // Ctrl apps' MiniPlayer on Android); the tab bar blurs the page behind it (blurbar.rs).
    bottom.append(&mini_slot);
    let bar_blur = crate::ui::blurbar::BlurBar::new(&bar, &stack, 999.0, false);
    // The open tab's list scrolls under the bar: the bar follows it with the blur it has and blurs
    // again when it stops (blurbar v5 tracker), instead of a GPU round trip every frame.
    track_tab_list(&bar_blur, &stack);
    bottom.append(&bar_blur);
    crate::ui::room::bar(win.widget(), &bar_blur);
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
    if let Ok(t) = crate::hook!("TUBECTRL_TAB") {
        stack.set_visible_child_name(&t);
    }
    // TUBECTRL_TEST_BACK=10: back from the page after 10 s (the mini player); TUBECTRL_TEST_CLOSE=20:
    // closes the window after 20 s (background playback).
    if crate::test_mode() {
        if let Some(secs) = crate::hook!("TUBECTRL_TEST_BACK").ok().and_then(|v| v.parse::<u32>().ok()) {
            let w = win.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || w.pop());
        }
        // TUBECTRL_TEST_FRAMES=12: after 12 s, scrolls the visible tab's list for 4 s, one step a
        // frame (as a fling does), and prints the frame times (with or without blur: CTRL_BLUR=0).
        #[cfg(feature = "testhooks")]
        crate::ui::frametest::schedule(&stack, "TUBECTRL_TEST_FRAMES");
        // TUBECTRL_TEST_FLING=10:60:3000 scrolls the list on screen down for 60 s at 3000 px/s from 10 s on
        // (an endless feed keeps loading under it), prints frame times, then goes back to the top.
        #[cfg(feature = "testhooks")]
        crate::ui::frametest::schedule_fling(win.widget(), "TUBECTRL_TEST_FLING");
        // TUBECTRL_TEST_TAB_LATER=20:home switches to that tab after 20 s (leaving Shorts pauses them);
        // TUBECTRL_TEST_PAUSE=15,25 pauses (or plays) the player after 15 s and 25 s (the screen-on
        // inhibit follows).
        if let Some((secs, tab)) = crate::hook!("TUBECTRL_TEST_TAB_LATER").ok().and_then(|v| v.split_once(':').and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.to_string())))) {
            let st = stack.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || st.set_visible_child_name(&tab));
        }
        for secs in crate::hook!("TUBECTRL_TEST_PAUSE").unwrap_or_default().split(',').filter_map(|v| v.trim().parse::<u32>().ok()) {
            gtk::glib::timeout_add_seconds_local_once(secs, || {
                if let Some(p) = crate::player::active() {
                    p.toggle_play();
                }
            });
        }
        if let Some(secs) = crate::hook!("TUBECTRL_TEST_CLOSE").ok().and_then(|v| v.parse::<u32>().ok()) {
            let w = win.clone();
            gtk::glib::timeout_add_seconds_local_once(secs, move || w.widget().close());
        }
    }
    if let Ok(p) = crate::hook!("TUBECTRL_PAGE") {
        let w = win.clone();
        gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || crate::ui::open_target(&w, &p));
    }
    // TUBECTRL_TEST_SOAK=<secs> (test builds): every few seconds the next tab or screen, for long runs.
    #[cfg(feature = "testhooks")]
    if crate::test_mode() {
        use crate::ui::soak::Step;
        use std::rc::Rc;
        let mut steps: Vec<Step> = vec![];
        for tab in ["home", "subscriptions", "library"] {
            let s = stack.clone();
            steps.push((tab, Rc::new(move || s.set_visible_child_name(tab))));
        }
        for p in ["search/linux phone", "you", "settings", "channel/@YouTube", "watch/jNQXAC9IVRw", "sponsorblock", "history", "comments/jNQXAC9IVRw", "watch-later", "search/gtk", "playlist/PLtest1", "local-playlist/local1", "signin", "signin-code"] {
            let (w, s) = (win.clone(), stack.clone());
            steps.push((p, Rc::new(move || {
                s.set_visible_child_name("home");
                crate::ui::open_target(&w, p);
            })));
        }
        crate::ui::soak::start(win.widget(), "TUBECTRL_TEST_SOAK", "TUBECTRL_TEST_FONT", steps);
    }
    adw::NavigationPage::builder().title("TubeCtrl").tag("home").child(&overlay).build()
}

/// The bar's blur follows the list of the open tab while it scrolls (blurbar v5 tracker).
fn track_tab_list(bar: &crate::ui::blurbar::BlurBar, stack: &adw::ViewStack) {
    let st = stack.downgrade();
    let cache: std::cell::RefCell<Option<(String, gtk::glib::WeakRef<gtk::ScrolledWindow>)>> = Default::default();
    bar.set_tracker(move || {
        let st = st.upgrade()?;
        let name = st.visible_child_name()?.to_string();
        let known = cache.borrow().as_ref().filter(|(n, _)| *n == name).and_then(|(_, w)| w.upgrade()).filter(|sw| sw.is_mapped());
        let sw = match known {
            Some(sw) => sw,
            None => {
                let sw = vertical_scroller(&st.visible_child()?)?;
                cache.replace(Some((name.clone(), sw.downgrade())));
                sw
            }
        };
        let key = name.bytes().fold(0u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
        Some((0.0, -sw.vadjustment().value(), key))
    });
}

/// Scrolls the tab's main list back to its top (a tap on the tab that is already open): the first
/// scrolled list on screen under `page` that isn't at its top. Animated over a quarter of a second;
/// at once when animations are off or the way is long. At the top already: nothing happens.
/// (The series' function; here "long" is three screens instead of twenty: far down an endless feed
/// the rows on the way aren't built, and building them for a quarter-second glide would stutter.)
pub(crate) fn to_top(page: &gtk::Widget) {
    let mut queue = std::collections::VecDeque::from([page.clone()]);
    while let Some(w) = queue.pop_front() {
        if !w.is_mapped() {
            continue;
        }
        if let Some(sc) = w.downcast_ref::<gtk::ScrolledWindow>() {
            let adj = sc.vadjustment();
            let from = adj.value();
            if from > adj.lower() {
                let animate = gtk::Settings::default().is_none_or(|s| s.is_gtk_enable_animations()) && from - adj.lower() < 3.0 * adj.page_size().max(1.0);
                if animate {
                    let (a2, to) = (adj.clone(), adj.lower());
                    let target = adw::CallbackAnimationTarget::new(move |v| a2.set_value(v));
                    adw::TimedAnimation::builder().widget(sc).value_from(from).value_to(to).duration(250).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
                } else {
                    adj.set_value(adj.lower());
                }
                return;
            }
        }
        let mut c = w.first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            queue.push_back(x);
        }
    }
}

/// The first list on screen that scrolls up and down in `w`.
fn vertical_scroller(w: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
        if sw.is_mapped() && sw.vscrollbar_policy() != gtk::PolicyType::Never {
            return Some(sw.clone());
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if ch.is_mapped() {
            if let Some(sw) = vertical_scroller(&ch) {
                return Some(sw);
            }
        }
        c = ch.next_sibling();
    }
    None
}
