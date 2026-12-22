//! Рядок стану головного вікна.

use gtk::glib;
use gtk::subclass::prelude::*;

use super::show_text;

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, pango};

    use crate::widgets::{Choice, icon, line};

    #[derive(Debug)]
    pub struct StatusBar {
        pub(super) items: gtk::Label,
        pub(super) selection: gtk::Label,
        pub(super) path: gtk::Label,
        pub(super) notice: gtk::Label,
        pub(super) view: Choice,
    }

    impl Default for StatusBar {
        fn default() -> Self {
            Self {
                items: line("", pango::EllipsizeMode::End, &[]),
                selection: line("", pango::EllipsizeMode::End, &[]),
                path: line("", pango::EllipsizeMode::Start, &["path"]),
                notice: line("", pango::EllipsizeMode::End, &[]),
                view: Choice::small(&[(icon::LIST_VIEW, "List"), (icon::ICON_VIEW, "Icons")]),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for StatusBar {
        const NAME: &'static str = "CvStatusBar";
        type Type = super::StatusBar;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for StatusBar {
        fn constructed(&self) {
            self.parent_constructed();
            let bar = self.obj();
            bar.add_css_class("status");
            for label in [&self.items, &self.selection, &self.path, &self.notice] {
                label.set_valign(gtk::Align::Center);
                bar.append(label);
            }
            // Перемикач вигляду — біля правого краю.
            self.view.set_hexpand(true);
            self.view.set_halign(gtk::Align::End);
            bar.append(&self.view);
        }
    }

    impl WidgetImpl for StatusBar {}
    impl BoxImpl for StatusBar {}
}

glib::wrapper! {
    /// Скільки елементів, що виділено, де лежить знайдене — і перемикач вигляду.
    pub struct StatusBar(ObjectSubclass<imp::StatusBar>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for StatusBar {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl StatusBar {
    /// Скільки елементів.
    pub fn set_items(&self, items: &str) {
        show_text(&self.imp().items, items);
    }

    /// Що виділено й де воно лежить; порожнє не показується.
    pub fn set_selection(&self, selection: &str, path: &str) {
        let imp = self.imp();
        show_text(&imp.selection, selection);
        show_text(&imp.path, path);
    }

    /// Чим скінчилося зроблене, якщо про це треба сказати; порожнє не показується.
    pub fn set_notice(&self, notice: &str) {
        show_text(&self.imp().notice, notice);
    }

    /// Перемикач вигляду: 0 — список, 1 — значки.
    #[must_use]
    pub fn view(&self) -> &super::Choice {
        &self.imp().view
    }
}
