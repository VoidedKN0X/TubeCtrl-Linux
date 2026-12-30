// SPDX-License-Identifier: GPL-3.0-only
//! Search: suggestions as you type, your recent searches (on this phone only), YouTube's filters
//! (type, upload date, length, features, sort order) and endless results. A pasted YouTube link
//! opens straight away.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;

use crate::data::library;
use crate::i18n::{f, t};
use crate::ui::cards::Endless;
use crate::ui::widgets;
use crate::ui::window::Window;
use crate::yt::search::Filters;

fn filter_sheet(win: &Window, current: Filters, on: impl Fn(Filters) + 'static) {
    let d = adw::Dialog::builder().title(t("Search filters")).content_width(420).build();
    let state = Rc::new(Cell::new(current));
    let body = gtk::Box::new(gtk::Orientation::Vertical, 6);
    body.set_margin_start(12);
    body.set_margin_end(12);
    body.set_margin_bottom(18);
    let group = |title: &str, opts: Vec<(u8, &'static str)>, get: fn(&Filters) -> u8, set: fn(&mut Filters, u8)| {
        body.append(&widgets::label(title));
        let st = state.clone();
        let chips = widgets::chips(opts.into_iter().map(|(v, l)| (v, t(l).to_string())).collect(), Some(get(&current)), move |v| {
            let mut x = st.get();
            set(&mut x, v);
            st.set(x);
        });
        chips.set_margin_bottom(6);
        body.append(&chips);
    };
    group(t("Type"), vec![(0, "All"), (1, "Videos"), (2, "Channels"), (3, "Playlists"), (4, "Films")], |f| f.kind, |f, v| f.kind = v);
    group(t("Upload date"), vec![(0, "Any time"), (1, "Last hour"), (2, "Today"), (3, "This week"), (4, "This month"), (5, "This year")], |f| f.date, |f, v| f.date = v);
    group(t("Length"), vec![(0, "Any"), (1, "Under 4 minutes"), (3, "4-20 minutes"), (2, "Over 20 minutes")], |f| f.length, |f, v| f.length = v);
    group(t("Sort by"), vec![(0, "Relevance"), (2, "Upload date"), (3, "View count"), (1, "Rating")], |f| f.sort, |f, v| f.sort = v);
    body.append(&widgets::label(t("Features")));
    let feats = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
    let toggles: [(&str, fn(&Filters) -> bool, fn(&mut Filters, bool)); 5] = [
        ("Live", |f| f.live, |f, v| f.live = v),
        ("HD", |f| f.hd, |f, v| f.hd = v),
        ("4K", |f| f.uhd, |f, v| f.uhd = v),
        ("Subtitles/CC", |f| f.subtitles, |f, v| f.subtitles = v),
        ("Creative Commons", |f| f.creative_commons, |f, v| f.creative_commons = v),
    ];
    for (name, get, set) in toggles {
        let st = state.clone();
        feats.append(&widgets::switch_row(t(name), None, None, get(&current), move |on| {
            let mut x = st.get();
            set(&mut x, on);
            st.set(x);
        }));
    }
    body.append(&feats);
    let apply = widgets::cta(t("Apply"), None, {
        let (d, st) = (d.clone(), state.clone());
        let on = Rc::new(on);
        move |_| {
            d.close();
            on(st.get());
        }
    });
    apply.set_margin_top(12);
    body.append(&apply);
    let reset = gtk::Button::builder().label(t("Reset")).css_classes(["flat"]).halign(gtk::Align::Center).build();
    {
        let d = d.clone();
        let st = state.clone();
        reset.connect_clicked(move |_| {
            st.set(Filters::default());
            d.close();
        });
    }
    let sc = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).max_content_height(640).child(&body).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&widgets::sheet_bar(t("Search filters")));
    tv.set_content(Some(&sc));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}

/// The search screen, with `query` already searched when given.
pub fn open(win: &Window, query: Option<&str>) {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    bar.set_margin_start(20);
    bar.set_margin_end(20);
    bar.set_margin_top(4);
    bar.set_margin_bottom(8);
    let entry = gtk::SearchEntry::builder().placeholder_text(t("Search YouTube")).hexpand(true).css_classes(["search-field"]).build();
    crate::ui::hint::fits(&entry);
    crate::ui::widgets::said_as(&entry, t("Search YouTube"));
    bar.append(&entry);
    let filters = Rc::new(Cell::new(Filters::default()));
    let filter_btn = gtk::Button::builder().icon_name("funnel-symbolic").tooltip_text(t("Search filters")).css_classes(["square-button"]).valign(gtk::Align::Center).build();
    bar.append(&filter_btn);
    root.append(&bar);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.set_vexpand(true);
    // The suggestions come back with the next letter; whatever else leaves the page is gone for good.
    let suggestions: Rc<gtk::glib::WeakRef<gtk::Widget>> = Rc::default();
    let set_content = {
        let (content, suggestions) = (content.clone(), suggestions.clone());
        Rc::new(move |w: &gtk::Widget| {
            while let Some(c) = content.first_child() {
                content.remove(&c);
                if suggestions.upgrade().as_ref() != Some(&c) {
                    crate::ui::release::removed(&c);
                }
            }
            content.append(w);
        })
    };
    let area = crate::ui::pull::Refresh::new(&content);
    // Which search the answer on its way belongs to (a newer one, or typing, makes it late).
    let turn = Rc::new(Cell::new(0u64));
    root.append(&area.root);
    let results: Rc<RefCell<Option<Rc<Endless>>>> = Rc::new(RefCell::new(None));
    let current_q = Rc::new(RefCell::new(String::new()));
    // Asks YouTube for the words in `current_q`; `again`: pulled down, the old results stay meanwhile.
    type Ask = Rc<dyn Fn(bool)>;
    let ask: Rc<RefCell<Option<Ask>>> = Rc::new(RefCell::new(None));
    {
        let (w, set_content, filters, results, current_q, area, turn, ask2) = (win.clone(), set_content.clone(), filters.clone(), results.clone(), current_q.clone(), area.clone(), turn.clone(), Rc::downgrade(&ask));
        ask.replace(Some(Rc::new(move |again: bool| {
            if again {
                if !area.begin(true) {
                    return;
                }
            } else {
                // Another search: whatever was on its way no longer counts.
                area.end();
                area.begin(false);
                set_content(&widgets::loading());
            }
            let me = turn.get() + 1;
            turn.set(me);
            let (w, set_content, results, area, turn, ask2, fl) = (w.clone(), set_content.clone(), results.clone(), area.clone(), turn.clone(), ask2.clone(), filters.get());
            let q = current_q.borrow().clone();
            crate::rt::spawn_local(async move {
                let r = crate::rt::run(async move { crate::yt::search::search(&q, fl).await }).await;
                if turn.get() != me {
                    return;
                }
                area.end();
                match r {
                    Ok((page, corrected)) => {
                        let header: Option<gtk::Widget> = corrected.map(|c| gtk::Label::builder().label(f("Showing results for {a0}", &[("a0", &c)])).xalign(0.0).margin_start(20).margin_bottom(8).css_classes(["dim-label"]).build().upcast());
                        if page.items.is_empty() {
                            set_content(&widgets::empty("system-search-symbolic", t("No results"), Some(t("Try other words or fewer filters."))).upcast());
                            return;
                        }
                        let e = Endless::new(&w, header.as_ref(), page, false, |tok| async move { crate::yt::search::more(&tok).await });
                        e.set_inset(20);
                        let list = e.widget();
                        crate::ui::pull::on_pull(&list, move || {
                            let f = ask2.upgrade().and_then(|a| a.borrow().clone());
                            if let Some(f) = f {
                                f(true);
                            }
                        });
                        set_content(list.upcast_ref());
                        results.replace(Some(e));
                    }
                    Err(e) if again => crate::ui::pull::failed(&e),
                    Err(e) => set_content(&widgets::empty("dialog-warning-symbolic", t("Couldn't search"), Some(&crate::ui::util::humanize(&e))).upcast()),
                }
            });
        })));
    }
    // The page keeps it (a pull has only a weak one: no cycle).
    unsafe { root.set_data("tubectrl-ask", ask.clone()) };
    let run: Rc<dyn Fn(String)> = {
        let (w, current_q, entry, ask) = (win.clone(), current_q.clone(), entry.clone(), Rc::downgrade(&ask));
        Rc::new(move |q: String| {
            let q = q.trim().to_string();
            if q.is_empty() {
                return;
            }
            // A link: open it instead of searching for it.
            if crate::yt::links::parse(&q).is_some() && (q.contains('/') || q.contains(':')) {
                crate::ui::open_link(&w, &q);
                return;
            }
            current_q.replace(q.clone());
            if entry.text() != q {
                entry.set_text(&q);
            }
            library::add_search(&q);
            let f = ask.upgrade().and_then(|a| a.borrow().clone());
            if let Some(f) = f {
                f(false);
            }
        })
    };
    // Suggestions and recent searches while typing.
    let suggest_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).margin_start(20).margin_end(20).build();
    let show_suggestions = {
        let (suggest_list, run) = (suggest_list.clone(), run.clone());
        Rc::new(move |items: Vec<(String, bool)>| {
            while let Some(c) = suggest_list.first_child() {
                suggest_list.remove(&c);
                crate::ui::release::removed(&c);
            }
            for (s, recent) in items {
                let r = adw::ActionRow::builder().title(gtk::glib::markup_escape_text(&s)).activatable(true).build();
                r.add_prefix(&gtk::Image::from_icon_name(if recent { "document-open-recent-symbolic" } else { "system-search-symbolic" }));
                if recent {
                    let x = gtk::Button::builder().icon_name("window-close-symbolic").css_classes(["flat", "circular"]).valign(gtk::Align::Center).tooltip_text(t("Remove")).build();
                    // Weak: the row holds this button (a strong one kept the row, and through
                    // its handlers the whole search screen, alive after it closed).
                    let (s2, r2) = (s.clone(), r.downgrade());
                    x.connect_clicked(move |_| {
                        library::remove_search(&s2);
                        if let Some(r2) = r2.upgrade() {
                            r2.set_visible(false);
                        }
                    });
                    r.add_suffix(&x);
                }
                let (run, s2) = (run.clone(), s.clone());
                r.connect_activated(move |_| run(s2.clone()));
                suggest_list.append(&r);
            }
            suggest_list.set_visible(suggest_list.first_child().is_some());
        })
    };
    let suggest_box = widgets::column();
    suggest_box.append(&suggest_list);
    let suggest_scroll = widgets::scroll(&suggest_box);
    suggestions.set(Some(suggest_scroll.upcast_ref()));
    let recent = || library::with(|l| l.searches.iter().take(12).map(|s| (s.clone(), true)).collect::<Vec<_>>());
    show_suggestions(recent());
    if query.is_none() {
        set_content(suggest_scroll.upcast_ref());
    }
    let typing_gen = Rc::new(Cell::new(0u64));
    {
        let (set_content, suggest_scroll, show_suggestions, current_q, typing_gen, area, turn) = (set_content.clone(), suggest_scroll.clone(), show_suggestions.clone(), current_q.clone(), typing_gen.clone(), area.clone(), turn.clone());
        entry.connect_search_changed(move |e| {
            let text = e.text().to_string();
            if text == *current_q.borrow() {
                return;
            }
            // (An answer still on its way would replace the suggestions.)
            turn.set(turn.get() + 1);
            area.end();
            set_content(suggest_scroll.upcast_ref());
            let g = typing_gen.get() + 1;
            typing_gen.set(g);
            if text.trim().is_empty() {
                show_suggestions(recent());
                return;
            }
            let mut items: Vec<(String, bool)> = library::with(|l| l.searches.iter().filter(|s| s.to_lowercase().starts_with(&text.to_lowercase())).take(3).map(|s| (s.clone(), true)).collect());
            show_suggestions(items.clone());
            let (show, tg) = (show_suggestions.clone(), typing_gen.clone());
            crate::rt::spawn_local(async move {
                let q = text.clone();
                let r = crate::rt::run(async move { crate::yt::search::suggestions(&q).await }).await;
                if tg.get() != g {
                    return;
                }
                if let Ok(list) = r {
                    for s in list {
                        if !items.iter().any(|(x, _)| x.eq_ignore_ascii_case(&s)) {
                            items.push((s, false));
                        }
                    }
                    show(items);
                }
            });
        });
    }
    {
        let run = run.clone();
        entry.connect_activate(move |e| run(e.text().to_string()));
    }
    {
        let (w, filters, run, current_q) = (win.clone(), filters.clone(), run.clone(), current_q.clone());
        let fb = filter_btn.clone();
        filter_btn.connect_clicked(move |_| {
            let (filters, run, current_q, fb) = (filters.clone(), run.clone(), current_q.clone(), fb.clone());
            filter_sheet(&w, filters.get(), move |nf| {
                filters.set(nf);
                if nf.is_default() { fb.remove_css_class("active") } else { fb.add_css_class("active") }
                let q = current_q.borrow().clone();
                if !q.is_empty() {
                    current_q.replace(String::new());
                    run(q);
                }
            });
        });
    }
    // Once the screen is closed for good (release.rs): let go of the results (each closed search kept
    // its whole list of cards, about 2.5 MB, through closures still holding the screen).
    {
        let (results, content) = (results.clone(), content.downgrade());
        crate::ui::release::on_close(&bar, move || {
            drop(results.take());
            if let Some(c) = content.upgrade() {
                while let Some(ch) = c.first_child() {
                    c.remove(&ch);
                }
            }
        });
    }
    let (page, _) = widgets::page(t("Search"), &root);
    win.push(&page);
    match query {
        Some(q) => run(q.to_string()),
        None => {
            let e = entry.clone();
            gtk::glib::idle_add_local_once(move || {
                e.grab_focus();
            });
        }
    }
}
