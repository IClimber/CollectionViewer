//! Перемикачі одним блоком (`ChoiceButtons` у дизайн-системі).

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::{Glyph, label};

/// Номер вибраного серед варіантів, перелічених у тому самому порядку.
pub(crate) fn index_in<T: PartialEq>(options: &[T], chosen: &T) -> u32 {
    let index = options.iter().position(|option| option == chosen);
    index
        .and_then(|index| u32::try_from(index).ok())
        .unwrap_or(0)
}

/// Навпаки: варіант із цим номером.
pub(crate) fn chosen_in<T: Copy>(options: &[T], index: u32) -> Option<T> {
    options.get(index as usize).copied()
}

/// Перемикач із написом.
fn segment(text: &str) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::new();
    set_text(&button, text);
    button
}

/// Напис перемикача: у вибраного жирніший.
///
/// `Stack` бере місця на найширшу зі сторінок, тож від вибору перемикач не ширшає.
fn set_text(button: &gtk::ToggleButton, text: &str) {
    let pages = gtk::Stack::new();
    pages.add_named(&gtk::Label::new(Some(text)), Some("other"));
    pages.add_named(&label(text, &["text-strong"]), Some("chosen"));
    button
        .bind_property("active", &pages, "visible-child-name")
        .transform_to(|_, is_active: bool| Some(if is_active { "chosen" } else { "other" }))
        .sync_create()
        .build();
    button.set_child(Some(&pages));
    button.update_property(&[gtk::accessible::Property::Label(text)]);
}

mod imp {
    use std::cell::RefCell;

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib};

    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::Choice)]
    pub struct Choice {
        /// Який перемикач вибрано, від нуля.
        #[property(name = "selected", type = u32, get = Self::selected, set = Self::select, explicit_notify)]
        pub(super) buttons: RefCell<Vec<gtk::ToggleButton>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Choice {
        const NAME: &'static str = "CvChoice";
        type Type = super::Choice;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("choice");
            class.set_layout_manager_type::<gtk::BoxLayout>();
            class.set_accessible_role(gtk::AccessibleRole::RadioGroup);
            for (key, step) in [
                (gdk::Key::Left, -1),
                (gdk::Key::KP_Left, -1),
                (gdk::Key::Right, 1),
                (gdk::Key::KP_Right, 1),
            ] {
                class.add_binding(key, gdk::ModifierType::empty(), move |choice| {
                    choice.imp().step(step)
                });
            }
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Choice {
        fn constructed(&self) {
            self.parent_constructed();
            let choice = self.obj();
            choice.set_focusable(true);
            // Перемикачі заповнюють рамку й обрізаються по її заокруглених кутах.
            choice.set_overflow(gtk::Overflow::Hidden);
        }

        fn dispose(&self) {
            for button in self.buttons.take() {
                button.unparent();
            }
        }
    }

    impl WidgetImpl for Choice {}

    impl Choice {
        fn select(&self, index: u32) {
            let button = self.buttons.borrow().get(index as usize).cloned();
            if let Some(button) = button {
                button.set_active(true);
            }
        }

        fn selected(&self) -> u32 {
            let buttons = self.buttons.borrow();
            (0..)
                .zip(&*buttons)
                .find_map(|(index, button)| button.is_active().then_some(index))
                .unwrap_or(0)
        }

        /// На краю вибір лишається, а стрілка все одно оброблена: фокус не тікає.
        fn step(&self, step: i32) -> glib::Propagation {
            if let Some(index) = self.selected().checked_add_signed(step) {
                self.select(index);
            }
            glib::Propagation::Stop
        }
    }
}

glib::wrapper! {
    /// Два чи три варіанти поруч, з яких вибраний рівно один: клік по вибраному його не знімає.
    ///
    /// Фокус бере весь блок, а не окремі перемикачі: ← і → змінюють вибір, а Enter діє у вікні
    /// (шукає, зберігає), а не перемикає.
    pub struct Choice(ObjectSubclass<imp::Choice>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Choice {
    /// Варіанти зліва направо; спершу вибрано перший.
    #[must_use]
    pub fn new(options: &[&str]) -> Self {
        Self::of(options.iter().map(|text| segment(text)))
    }

    /// Варіанти з підказками: напис і його підказка.
    #[must_use]
    pub fn with_tips(options: &[(&str, &str)]) -> Self {
        Self::of(options.iter().map(|(text, tip)| {
            let button = segment(text);
            button.set_tooltip_text(Some(tip));
            button
        }))
    }

    /// Малі варіанти-значки: значок і його підказка.
    #[must_use]
    pub fn small(options: &[(&str, &str)]) -> Self {
        let choice = Self::of(options.iter().map(|(icon, tip)| {
            let button = gtk::ToggleButton::builder()
                .child(&Glyph::small(icon))
                .build();
            super::button::describe(&button, tip);
            button
        }));
        choice.add_css_class("sm");
        choice
    }

    fn of(buttons: impl Iterator<Item = gtk::ToggleButton>) -> Self {
        let choice: Self = glib::Object::builder()
            .property("halign", gtk::Align::Start)
            .property("valign", gtk::Align::Center)
            .build();
        let buttons: Vec<_> = buttons.collect();
        for (index, button) in buttons.iter().enumerate() {
            button.set_focusable(false);
            if index == 0 {
                button.set_active(true);
            } else {
                button.set_group(buttons.first());
            }
            button.set_parent(&choice);
            button.connect_clicked(glib::clone!(
                #[weak]
                choice,
                move |_| {
                    choice.grab_focus();
                }
            ));
            button.connect_toggled(glib::clone!(
                #[weak]
                choice,
                move |button| {
                    if button.is_active() {
                        choice.notify_selected();
                    }
                }
            ));
        }
        choice.imp().buttons.replace(buttons);
        choice
    }

    /// Нові написи тих самих варіантів.
    pub fn set_texts(&self, texts: &[String]) {
        for (button, text) in self.imp().buttons.borrow().iter().zip(texts) {
            set_text(button, text);
        }
    }

    /// Перемикачі зліва направо; написи міняє `set_texts`.
    #[must_use]
    pub fn buttons(&self) -> Vec<gtk::ToggleButton> {
        self.imp().buttons.borrow().clone()
    }
}
