//! Поле імені людини, що підказує наявні імена.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, RefCell};
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib};

    use crate::widgets::TextField;
    use crate::widgets::suggestions::Suggestions;

    #[derive(Debug, Default)]
    pub struct NameField {
        pub(super) field: TextField,
        pub(super) suggestions: Suggestions,
        pub(super) options: RefCell<Vec<String>>,
        /// Збережене ім'я: набране, що від нього не відрізняється, зберігати не треба.
        pub(super) saved: RefCell<String>,
        has_focus: Cell<bool>,
        /// Стеження за фокусом вікна, у якому поле.
        watching: RefCell<Option<(gtk::Window, glib::SignalHandlerId)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for NameField {
        const NAME: &'static str = "CvNameField";
        type Type = super::NameField;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for NameField {
        fn constructed(&self) {
            self.parent_constructed();
            let name = self.obj();
            self.field.set_hexpand(true);
            name.append(&self.field);
            self.suggestions.attach(
                &self.field,
                glib::clone!(
                    #[weak]
                    name,
                    move |option| name.imp().accept(option)
                ),
            );
            self.field.input().connect_changed(glib::clone!(
                #[weak]
                name,
                move |_| name.imp().suggest()
            ));
            let keys = gtk::EventControllerKey::new();
            // Раніше за сам текст: він забирає собі Enter і стрілки.
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                name,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| name.imp().key_pressed(key)
            ));
            self.field.input().add_controller(keys);
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("name-changed")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("done").build(),
                ]
            })
        }

        fn dispose(&self) {
            self.suggestions.detach();
        }
    }

    impl WidgetImpl for NameField {
        fn grab_focus(&self) -> bool {
            self.field.grab_focus()
        }

        /// Втрату фокуса видно лише з вікна: перехід в інше вікно чи меню самого тексту — це ще
        /// не вихід із поля.
        fn root(&self) {
            self.parent_root();
            let Some(window) = self.obj().root().and_downcast::<gtk::Window>() else {
                return;
            };
            let watching = window.connect_focus_widget_notify(glib::clone!(
                #[weak(rename_to = name)]
                self,
                move |window| name.focus_moved(window)
            ));
            self.watching.replace(Some((window, watching)));
        }

        fn unroot(&self) {
            if let Some((window, watching)) = self.watching.take() {
                window.disconnect(watching);
            }
            self.parent_unroot();
        }
    }

    impl BoxImpl for NameField {}

    impl NameField {
        fn focus_moved(&self, window: &gtk::Window) {
            let has_focus = gtk::prelude::RootExt::focus(window)
                .is_some_and(|focus| focus.is_ancestor(&*self.obj()));
            if self.has_focus.replace(has_focus) && !has_focus && window.is_mapped() {
                self.suggestions.hide();
                self.save(&self.field.text());
            }
        }

        fn suggest(&self) {
            // Підказки — тому, хто набирає, а не тоді, коли текст поставила програма.
            if !self.has_focus.get() {
                return;
            }
            let typed = self.field.text().trim().to_lowercase();
            let options = self.options.borrow();
            let suggested: Vec<_> = options
                .iter()
                .filter(|option| !typed.is_empty() && option.to_lowercase().starts_with(&typed))
                .map(String::as_str)
                .collect();
            self.suggestions.show(&suggested);
        }

        fn key_pressed(&self, key: gdk::Key) -> glib::Propagation {
            match key {
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => {
                    let chosen = self.suggestions.highlighted();
                    self.accept(&chosen.unwrap_or_else(|| self.field.input().text()));
                }
                gdk::Key::Escape => {
                    if !self.suggestions.hide() {
                        self.reset();
                        self.obj().emit_by_name::<()>("done", &[]);
                    }
                }
                _ if self.suggestions.key_pressed(key) => {}
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        }

        fn accept(&self, name: &str) {
            self.field.set_text(name);
            self.suggestions.hide();
            self.save(name);
            self.obj().emit_by_name::<()>("done", &[]);
        }

        /// Повертає збережене ім'я.
        fn reset(&self) {
            let saved = self.saved.borrow().clone();
            self.obj().set_name(&saved);
        }

        /// Віддає набране, якщо воно нове. Порожнє — не «прибрати ім'я»: повертається те, що було.
        fn save(&self, typed: &str) {
            let typed = typed.trim();
            if typed.is_empty() {
                self.reset();
            } else if *self.saved.borrow() != typed {
                // Від цієї миті набране вважається збереженим: удруге, коли поле втратить фокус,
                // його вже не віддати.
                self.obj().set_name(typed);
                self.obj().emit_by_name::<()>("name-changed", &[&typed]);
            }
        }
    }
}

glib::wrapper! {
    /// Поле, яке зберігає набране, коли натиснуто Enter чи з поля пішли.
    ///
    /// Сигнали: `name-changed(ім'я)` — набрано інше ім'я; `done` — натиснуто Enter чи Escape, тож
    /// поле більше не потрібне.
    pub struct NameField(ObjectSubclass<imp::NameField>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl NameField {
    /// Порожнє поле; `placeholder` підказує, що сюди писати.
    pub(crate) fn new(placeholder: &str) -> Self {
        let name: Self = glib::Object::new();
        let input = name.imp().field.input();
        input.set_placeholder_text(Some(placeholder));
        name
    }

    /// Імена для підказок у тому порядку, у якому їх показувати.
    pub(crate) fn set_options(&self, options: Vec<String>) {
        self.imp().options.replace(options);
    }

    /// Показує збережене ім'я.
    pub(crate) fn set_name(&self, name: &str) {
        let imp = self.imp();
        imp.saved.replace(name.to_owned());
        imp.field.set_text(name);
        imp.suggestions.hide();
    }

    /// Дає полю клавіатуру й виділяє ім'я, щоб набране його замінило.
    pub(crate) fn edit(&self) {
        let input = self.imp().field.input();
        input.grab_focus();
        input.select_region(0, -1);
    }

    /// Чи набрано щось незбережене.
    pub(crate) fn is_edited(&self) -> bool {
        let imp = self.imp();
        imp.field.text().trim() != *imp.saved.borrow()
    }
}
