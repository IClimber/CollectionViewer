//! Обмеження ширини.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, OnceCell};

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct Clamp {
        pub(super) child: OnceCell<gtk::Widget>,
        pub(super) max_width: Cell<i32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Clamp {
        const NAME: &'static str = "CvClamp";
        type Type = super::Clamp;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Clamp {
        fn dispose(&self) {
            if let Some(child) = self.child.get() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for Clamp {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            self.child.get().map_or(
                gtk::SizeRequestMode::ConstantSize,
                gtk::prelude::WidgetExt::request_mode,
            )
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.child.get() else {
                return (0, 0, -1, -1);
            };
            let (min, natural, min_baseline, natural_baseline) =
                child.measure(orientation, for_size);
            if orientation == gtk::Orientation::Horizontal {
                (min, natural.min(self.max_width.get()).max(min), -1, -1)
            } else {
                (min, natural, min_baseline, natural_baseline)
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.child.get() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    /// Не дає вмісту просити більше місця, ніж дозволено; довший текст обрізається.
    pub struct Clamp(ObjectSubclass<imp::Clamp>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Clamp {
    /// `child`, не ширший за `max_width`, доки місця стільки, скільки він просить.
    #[must_use]
    pub fn new(child: &impl IsA<gtk::Widget>, max_width: i32) -> Self {
        let clamp: Self = glib::Object::new();
        clamp.imp().max_width.set(max_width);
        child.set_parent(&clamp);
        let _ = clamp.imp().child.set(child.clone().upcast());
        clamp
    }
}
