//! Повзунок з підписом (Slider у дизайн-системі).

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::show_text;

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, pango};

    use crate::widgets::{line, stack};

    #[derive(Debug, glib::Properties)]
    #[properties(wrapper_type = super::SliderField)]
    pub struct SliderField {
        /// Вибране число.
        #[property(name = "value", type = i32, get = Self::value, set = Self::set_value, explicit_notify)]
        pub(super) scale: gtk::Scale,
        pub(super) name: gtk::Label,
        shown_value: gtk::Label,
        pub(super) start: gtk::Label,
        pub(super) end: gtk::Label,
    }

    impl Default for SliderField {
        fn default() -> Self {
            Self {
                scale: gtk::Scale::new(gtk::Orientation::Horizontal, None::<&gtk::Adjustment>),
                name: line("", pango::EllipsizeMode::End, &["name"]),
                shown_value: gtk::Label::builder().css_classes(["value"]).build(),
                start: gtk::Label::builder().css_classes(["end"]).build(),
                end: gtk::Label::builder().css_classes(["end"]).build(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SliderField {
        const NAME: &'static str = "CvSliderField";
        type Type = super::SliderField;
        type ParentType = gtk::Box;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("slider-field");
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for SliderField {
        fn constructed(&self) {
            self.parent_constructed();
            let field = self.obj();
            field.set_orientation(gtk::Orientation::Vertical);
            field.set_hexpand(false);

            let head = stack(gtk::Orientation::Horizontal, &["gap-2"]);
            self.name.set_hexpand(true);
            head.append(&self.name);
            head.append(&self.shown_value);
            field.append(&head);

            let track = stack(gtk::Orientation::Horizontal, &["gap-3"]);
            self.scale.set_hexpand(true);
            self.scale.set_draw_value(false);
            track.append(&self.start);
            track.append(&self.scale);
            track.append(&self.end);
            field.append(&track);

            // Значення ціле, а за мишею повзунок іде плавно й дає дробові.
            self.scale.set_round_digits(0);
            self.scale.connect_value_changed(glib::clone!(
                #[weak]
                field,
                move |_| {
                    field.imp().show_value();
                    field.notify_value();
                }
            ));
        }
    }

    impl WidgetImpl for SliderField {
        fn grab_focus(&self) -> bool {
            self.scale.grab_focus()
        }
    }
    impl BoxImpl for SliderField {}

    impl SliderField {
        #[allow(clippy::cast_possible_truncation)] // Шкали програми — десятки.
        fn value(&self) -> i32 {
            self.scale.value().round() as i32
        }

        fn set_value(&self, value: i32) {
            self.scale.set_value(f64::from(value));
        }

        pub(super) fn show_value(&self) {
            self.shown_value.set_label(&self.value().to_string());
        }
    }
}

glib::wrapper! {
    /// Ціле число на шкалі: над нею назва й саме число, обабіч — що означають краї.
    pub struct SliderField(ObjectSubclass<imp::SliderField>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl SliderField {
    /// Шкала від `min` до `max`; вибрано найменше.
    #[must_use]
    pub fn new(name: &str, min: i32, max: i32) -> Self {
        let field: Self = glib::Object::new();
        let imp = field.imp();
        imp.name.set_label(name);
        imp.scale.set_range(f64::from(min), f64::from(max));
        imp.scale.set_increments(1.0, 1.0);
        imp.scale
            .update_property(&[gtk::accessible::Property::Label(name)]);
        field.set_ends("", "");
        imp.show_value();
        field
    }

    /// Що означають найменше й найбільше значення; порожнє не показується.
    pub fn set_ends(&self, start: &str, end: &str) {
        show_text(&self.imp().start, start);
        show_text(&self.imp().end, end);
    }
}
