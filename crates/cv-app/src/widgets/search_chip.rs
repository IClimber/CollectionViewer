//! Чип результатів пошуку.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::set_class;

mod imp {
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, pango};

    use crate::widgets::{Clamp, Glyph, Size, icon, icon_button, line, stack};

    /// Найширший запит; довший обрізається трьома крапками.
    const MAX_TEXT_WIDTH: i32 = 240;

    #[derive(Debug)]
    pub struct SearchChip {
        pub(super) show: gtk::Button,
        pub(super) search: Glyph,
        pub(super) text: gtk::Label,
    }

    impl Default for SearchChip {
        fn default() -> Self {
            Self {
                show: gtk::Button::builder().css_classes(["show"]).build(),
                search: Glyph::small(icon::SEARCH),
                text: line("", pango::EllipsizeMode::End, &[]),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for SearchChip {
        const NAME: &'static str = "CvSearchChip";
        type Type = super::SearchChip;
        type ParentType = gtk::Box;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("search-chip");
        }
    }

    impl ObjectImpl for SearchChip {
        fn constructed(&self) {
            self.parent_constructed();
            let chip = self.obj();
            chip.set_valign(gtk::Align::Center);

            let content = stack(gtk::Orientation::Horizontal, &[]);
            content.append(&self.search);
            content.append(&Clamp::new(&self.text, MAX_TEXT_WIDTH));
            self.show.set_child(Some(&content));
            chip.append(&self.show);

            let forget = icon_button(icon::CLOSE, Size::Small, "Forget this search");
            chip.append(&forget);

            for (button, signal) in [(&self.show, "show-results"), (&forget, "forget")] {
                button.connect_clicked(glib::clone!(
                    #[weak]
                    chip,
                    move |_| chip.emit_by_name::<()>(signal, &[])
                ));
            }
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                ["show-results", "forget"]
                    .map(|name| Signal::builder(name).build())
                    .into()
            })
        }
    }

    impl WidgetImpl for SearchChip {}
    impl BoxImpl for SearchChip {}
}

glib::wrapper! {
    /// Останній пошук: клік показує його результати, хрестик забуває.
    ///
    /// Сигнали `show-results` і `forget`.
    pub struct SearchChip(ObjectSubclass<imp::SearchChip>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for SearchChip {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl SearchChip {
    /// Показує запит `query` і скільки знайдено; `current` — його результати зараз на екрані.
    pub fn set_search(&self, query: &str, found: usize, current: bool) {
        let imp = self.imp();
        let text = format!("{query} · {found}");
        imp.text.set_label(&text);
        imp.show.set_tooltip_text(Some(&text));
        imp.search.set_visible(current);
        set_class(self, "on", current);
    }
}
