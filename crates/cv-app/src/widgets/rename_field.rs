//! Поле нової назви: стоїть у списку просто над назвою файла.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::set_class;

/// Те, що Pango вважає кінцем абзацу, крім пари `\r\n`.
const LINE_BREAKS: [char; 3] = ['\n', '\r', '\u{2029}'];

mod imp {
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib};

    #[derive(Debug, Default)]
    pub struct RenameField {
        /// `gtk::Text` довгої назви не переносить.
        pub(super) text: gtk::TextView,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for RenameField {
        const NAME: &'static str = "CvRenameField";
        type Type = super::RenameField;
        type ParentType = gtk::Box;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for RenameField {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("activate").build()])
        }

        fn constructed(&self) {
            self.parent_constructed();
            let field = self.obj();
            field.add_css_class("field");
            field.add_css_class("rename");
            // Tab — це перехід далі, а не знак у назві.
            self.text.set_accepts_tab(false);
            self.text
                .update_property(&[gtk::accessible::Property::Label("New name")]);
            // Висота — за текстом; що не вмістилося, прокручується без смуг.
            let scroller = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::External)
                .vscrollbar_policy(gtk::PolicyType::External)
                .propagate_natural_height(true)
                .hexpand(true)
                .valign(gtk::Align::Center)
                .child(&self.text)
                .build();
            field.append(&scroller);

            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                field,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |keys, key, _, _| field.imp().press(keys, key)
            ));
            self.text.add_controller(keys);
        }
    }

    impl WidgetImpl for RenameField {
        fn grab_focus(&self) -> bool {
            self.text.grab_focus()
        }
    }

    impl BoxImpl for RenameField {}

    impl RenameField {
        /// Enter — це «готово», якщо тільки ним не вибирають слово в методі введення.
        fn press(&self, keys: &gtk::EventControllerKey, key: gdk::Key) -> glib::Propagation {
            if !matches!(
                key,
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter
            ) {
                return glib::Propagation::Proceed;
            }
            let is_for_method = keys
                .current_event()
                .is_some_and(|event| self.text.im_context_filter_keypress(&event));
            if !is_for_method {
                self.obj().emit_by_name::<()>("activate", &[]);
            }
            glib::Propagation::Stop
        }
    }
}

glib::wrapper! {
    /// Поле з назвою файла в стилі самої назви.
    ///
    /// Сигнал `activate` — натиснули Enter.
    pub struct RenameField(ObjectSubclass<imp::RenameField>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for RenameField {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl RenameField {
    /// Сам текст: курсор і виділення.
    #[must_use]
    pub fn input(&self) -> &gtk::TextView {
        &self.imp().text
    }

    /// Те, що набрано.
    #[must_use]
    pub fn text(&self) -> String {
        let buffer = self.input().buffer();
        let (start, end) = buffer.bounds();
        buffer.text(&start, &end, true).into()
    }

    /// Ставить назву, у якій виділено перші `selected` літер.
    ///
    /// Буфер щоразу новий: і скасування починається наново, і буфер виділеного на X11 не
    /// віддається й не забирається вдруге в ту саму мить, від чого виділення губилося б.
    pub fn set_name(&self, name: &str, selected: i32) {
        let buffer = gtk::TextBuffer::new(None);
        // Те саме, що `without_hyphens` для написів.
        let whole = gtk::TextTag::builder().insert_hyphens(false).build();
        buffer.tag_table().add(&whole);
        buffer.connect_changed(move |buffer| {
            let (start, end) = buffer.bounds();
            buffer.apply_tag(&whole, &start, &end);
        });
        buffer.set_text(name);
        buffer.select_range(&buffer.iter_at_offset(selected), &buffer.start_iter());
        // Назва — один рядок, тож розриви вставленого тексту стають пробілами.
        buffer.connect_insert_text(|buffer, place, text| {
            if text.contains(LINE_BREAKS) {
                let line = text.replace("\r\n", " ").replace(LINE_BREAKS, " ");
                buffer.stop_signal_emission_by_name("insert-text");
                buffer.insert(place, &line);
            }
        });
        self.input().set_buffer(Some(&buffer));
    }

    /// На плитці назва стоїть посередині й переноситься, у рядку — ні.
    pub fn set_on_tile(&self, is_on_tile: bool) {
        let (wrap_mode, justification) = if is_on_tile {
            (gtk::WrapMode::WordChar, gtk::Justification::Center)
        } else {
            (gtk::WrapMode::None, gtk::Justification::Left)
        };
        self.input().set_wrap_mode(wrap_mode);
        self.input().set_justification(justification);
        set_class(self, "on-tile", is_on_tile);
    }

    /// Натиснули Enter.
    pub fn connect_activate(&self, handler: impl Fn(&Self) + 'static) {
        self.connect_closure(
            "activate",
            false,
            glib::closure_local!(move |field: &Self| handler(field)),
        );
    }
}
