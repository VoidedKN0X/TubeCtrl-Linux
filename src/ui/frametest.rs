// SPDX-License-Identifier: GPL-3.0-only
//! Test runs only: measures scrolling under the floating bar. `<APP>_TEST_FRAMES=12` scrolls the
//! largest visible list for 4 s after 12 s, one step a frame (about a brisk fling, 1500 px/s, down and
//! back up), and prints the frame times (with blur, or without: CTRL_BLUR=0). `=8,16` measures twice.

use adw::prelude::*;

/// Runs the measurement `secs` seconds from now (the value of `var`, when set) on the list under `root`.
/// "8,16" measures twice (the first pass loads what the list shows, the second is the warm one).
pub fn schedule(root: &impl IsA<gtk::Widget>, var: &str) {
    let Ok(v) = std::env::var(var) else { return };
    for secs in v.split(',').filter_map(|s| s.trim().parse::<u32>().ok()) {
        let root = root.as_ref().downgrade();
        gtk::glib::timeout_add_seconds_local_once(secs, move || {
            if let Some(r) = root.upgrade() {
                run(&r);
            }
        });
    }
}

/// The mapped, scrollable list with the most to scroll.
fn find(w: &gtk::Widget, best: &mut Option<(f64, gtk::ScrolledWindow)>) {
    if let Some(sw) = w.downcast_ref::<gtk::ScrolledWindow>() {
        let a = sw.vadjustment();
        let span = a.upper() - a.page_size();
        if sw.is_mapped() && span > 10.0 && best.as_ref().is_none_or(|(s, _)| span > *s) {
            *best = Some((span, sw.clone()));
        }
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        find(&ch, best);
        c = ch.next_sibling();
    }
}

fn run(root: &gtk::Widget) {
    let mut best = None;
    find(root, &mut best);
    let Some((span, sw)) = best else {
        eprintln!("TEST frames: no list to scroll");
        return;
    };
    let Some(clock) = sw.frame_clock() else {
        eprintln!("TEST frames: no frame clock");
        return;
    };
    let times = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
    let start = clock.frame_time();
    let t2 = times.clone();
    let handler = clock.connect_after_paint(move |c| t2.borrow_mut().push(c.frame_time()));
    let handler = std::rc::Rc::new(std::cell::RefCell::new(Some(handler)));
    let c2 = clock.clone();
    // No frames at all (window hidden, screen off): say so instead of waiting for ever.
    let t3 = times.clone();
    gtk::glib::timeout_add_seconds_local_once(8, move || {
        if t3.borrow().len() < 2 {
            eprintln!("TEST frames: the window got {} frames in 8 s", t3.borrow().len());
        }
    });
    sw.add_tick_callback(move |sw, c| {
        let a = sw.vadjustment();
        let elapsed = (c.frame_time() - start) as f64 / 1_000_000.0;
        let max = (a.upper() - a.page_size()).max(1.0);
        let pos = (elapsed * 1500.0) % (2.0 * max);
        a.set_value(if pos > max { 2.0 * max - pos } else { pos });
        if elapsed < 4.0 {
            return gtk::glib::ControlFlow::Continue;
        }
        if let Some(h) = handler.borrow_mut().take() {
            c2.disconnect(h);
        }
        let t = times.borrow();
        let mut d: Vec<f64> = t.windows(2).map(|w| (w[1] - w[0]) as f64 / 1000.0).collect();
        d.sort_by(|a, b| a.total_cmp(b));
        if d.is_empty() {
            eprintln!("TEST frames: none");
        } else {
            let n = d.len();
            let mean = d.iter().sum::<f64>() / n as f64;
            eprintln!(
                "TEST frames: blur={} radius={} span={span:.0}px frames={} mean={:.1}ms median={:.1}ms p95={:.1}ms max={:.1}ms fps={:.1} over17.5ms={} over34ms={}",
                crate::ui::blurbar::enabled(),
                crate::ui::blurbar::radius(),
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

/// `<APP>_TEST_FLING=<after>:<secs>[:<px per s>]`: scrolls the largest visible list down without
/// turning back for `secs` seconds (an endless list keeps loading under it), prints the frame times
/// and how far it got, then goes back to the top the way a tap on the open tab does.
pub fn schedule_fling(root: &impl IsA<gtk::Widget>, var: &str) {
    let Ok(v) = std::env::var(var) else { return };
    for one in v.split(',') {
        fling(root.as_ref(), one);
    }
}

thread_local! {
    /// Test runs: what the main loop was doing (row builds, page appends), with when, to tell which frames they cost.
    pub static WORK: std::cell::RefCell<Vec<(i64, &'static str, f64)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Notes `ms` of main-loop work of `kind` that just ended.
pub fn note(kind: &'static str, ms: f64) {
    WORK.with(|w| w.borrow_mut().push((gtk::glib::monotonic_time(), kind, ms)));
}

fn fling(root: &gtk::Widget, spec: &str) {
    let mut p = spec.split(':').filter_map(|s| s.trim().parse::<f64>().ok());
    let (Some(after), Some(secs)) = (p.next(), p.next()) else { return };
    let speed = p.next().unwrap_or(3000.0);
    let root = root.downgrade();
    gtk::glib::timeout_add_seconds_local_once(after as u32, move || {
        WORK.with(|w| w.borrow_mut().clear());
        let Some(r) = root.upgrade() else { return };
        let mut best = None;
        find(&r, &mut best);
        let Some((_, sw)) = best else {
            eprintln!("TEST fling: no list to scroll");
            return;
        };
        let Some(clock) = sw.frame_clock() else { return };
        let times = std::rc::Rc::new(std::cell::RefCell::new(Vec::<i64>::new()));
        let t2 = times.clone();
        let handler = std::rc::Rc::new(std::cell::RefCell::new(Some(clock.connect_after_paint(move |c| t2.borrow_mut().push(c.frame_time())))));
        let start = clock.frame_time();
        let last = std::cell::Cell::new(start);
        let c2 = clock.clone();
        sw.add_tick_callback(move |sw, c| {
            let a = sw.vadjustment();
            let now = c.frame_time();
            let dt = (now - last.replace(now)) as f64 / 1_000_000.0;
            let max = (a.upper() - a.page_size()).max(0.0);
            a.set_value((a.value() + speed * dt.min(0.1)).min(max));
            if ((now - start) as f64 / 1_000_000.0) < secs {
                return gtk::glib::ControlFlow::Continue;
            }
            if let Some(h) = handler.borrow_mut().take() {
                c2.disconnect(h);
            }
            let t = times.borrow();
            let mut d: Vec<f64> = t.windows(2).map(|w| (w[1] - w[0]) as f64 / 1000.0).collect();
            d.sort_by(|a, b| a.total_cmp(b));
            let n = d.len().max(1);
            if !d.is_empty() {
                eprintln!(
                    "TEST fling: {secs:.0}s at {speed:.0}px/s reached {:.0}px of {:.0}px frames={} mean={:.1}ms median={:.1}ms p95={:.1}ms p99={:.1}ms max={:.1}ms over17.5ms={} over34ms={} over100ms={}",
                    a.value(),
                    a.upper(),
                    n + 1,
                    d.iter().sum::<f64>() / n as f64,
                    d[n / 2],
                    d[(n * 95 / 100).min(n - 1)],
                    d[(n * 99 / 100).min(n - 1)],
                    d[n - 1],
                    d.iter().filter(|x| **x > 17.5).count(),
                    d.iter().filter(|x| **x > 34.0).count(),
                    d.iter().filter(|x| **x > 100.0).count()
                );
            }
            // The long frames, and what the main loop did in each (row builds, page appends).
            let work = WORK.with(|w| w.borrow().clone());
            let mut kinds: std::collections::BTreeMap<&str, (usize, f64, f64)> = Default::default();
            for (_, k, ms) in &work {
                let e = kinds.entry(k).or_default();
                *e = (e.0 + 1, e.1 + ms, e.2.max(*ms));
            }
            eprintln!("TEST fling work: {}", kinds.iter().map(|(k, (n, sum, max))| format!("{k}: {n}x mean {:.1}ms max {max:.1}ms", sum / *n as f64)).collect::<Vec<_>>().join("; "));
            let mut long: Vec<(f64, i64, i64)> = t.windows(2).map(|w| ((w[1] - w[0]) as f64 / 1000.0, w[0], w[1])).filter(|x| x.0 > 34.0).collect();
            long.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (ms, from, to) in long.iter().take(12) {
                let mut inside: std::collections::BTreeMap<&str, (usize, f64)> = Default::default();
                for (at, k, w) in &work {
                    if *at >= *from - 2000 && *at <= *to + 2000 {
                        let e = inside.entry(k).or_default();
                        *e = (e.0 + 1, e.1 + w);
                    }
                }
                eprintln!("TEST fling long frame: {ms:.0}ms at {:.1}s: {}", (*from - start) as f64 / 1_000_000.0, inside.iter().map(|(k, (n, sum))| format!("{k} {n}x {sum:.0}ms")).collect::<Vec<_>>().join(", "));
            }
            // Back to the top, as a tap on the open tab does.
            let from = a.value();
            crate::ui::home::to_top(sw.upcast_ref());
            let a2 = a.clone();
            gtk::glib::timeout_add_local_once(std::time::Duration::from_millis(700), move || eprintln!("TEST top: from {from:.0}px to {:.0}px", a2.value()));
            gtk::glib::ControlFlow::Break
        });
    });
}
