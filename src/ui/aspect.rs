// SPDX-License-Identifier: GPL-3.0-only
//! A box that is always `ratio` wide-to-tall (16:9 thumbnails, 9:16 Shorts): its height follows the
//! width it gets (height-for-width), so a thumbnail stays 16:9 at any window width or rotation,
//! instead of a fixed height worked out once when the card was made.

use std::cell::Cell;

use adw::prelude::*;
use gtk::glib;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;

    #[derive(Default)]
    pub struct Aspect {
        pub ratio: Cell<f64>,
        /// A fixed width (rows), or 0: as wide as the parent gives.
        pub width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Aspect {
        const NAME: &'static str = "TubeAspect";
        type Type = super::Aspect;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Aspect {
        fn dispose(&self) {
            while let Some(c) = self.obj().first_child() {
                c.unparent();
            }
        }
    }

    impl WidgetImpl for Aspect {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let ratio = self.ratio.get().max(0.1);
            let fixed = self.width.get();
            match orientation {
                // Never asks for width of its own: the picture fills what the list gives.
                gtk::Orientation::Horizontal => {
                    if fixed > 0 {
                        (fixed, fixed, -1, -1)
                    } else {
                        (0, 0, -1, -1)
                    }
                }
                _ => {
                    let w = if fixed > 0 { fixed } else if for_size > 0 { for_size } else { 0 };
                    let h = (w as f64 / ratio).round() as i32;
                    (h, h, -1, -1)
                }
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let mut c = self.obj().first_child();
            while let Some(ch) = c {
                ch.allocate(width, height, baseline, None);
                c = ch.next_sibling();
            }
        }
    }
}

glib::wrapper! {
    pub struct Aspect(ObjectSubclass<imp::Aspect>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Aspect {
    /// `ratio` = width / height (16/9, 9/16); `width` > 0 fixes the width.
    pub fn new(child: &impl IsA<gtk::Widget>, ratio: f64, width: i32) -> Self {
        let a: Self = glib::Object::new();
        a.imp().ratio.set(ratio);
        a.imp().width.set(width);
        a.set_overflow(gtk::Overflow::Hidden);
        child.set_parent(&a);
        a
    }
}
