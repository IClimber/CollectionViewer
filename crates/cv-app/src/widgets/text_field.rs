//! Поле вводу: одне на всі види тексту.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::Glyph;

mod imp {
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    #[derive(Debug, Default)]
    pub struct TextField {
        pub(super) text: gtk::Text,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TextField {
        const NAME: &'static str = "CvTextField";
        type Type = super::TextField;
        type ParentType = gtk::Box;

        fn class_init(class: &mut Self::Class) {
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for TextField {
        fn constructed(&self) {
            self.parent_constructed();
            let field = self.obj();
            field.add_css_class("field");
            // Текст заповнює поле, але саме поле ширшати через це не просить.
            field.set_hexpand(false);
            self.text.set_hexpand(true);
            field.append(&self.text);
            focus_on_click(&*field, &self.text);
        }
    }

    impl WidgetImpl for TextField {
        fn grab_focus(&self) -> bool {
            self.text.grab_focus()
        }
    }

    impl BoxImpl for TextField {}

    /// Рамка й відступи належать полю, а не тексту: клік по них теж ставить курсор у текст.
    pub(crate) fn focus_on_click(field: &impl IsA<gtk::Widget>, text: &gtk::Text) {
        let click = gtk::GestureClick::new();
        click.connect_pressed(glib::clone!(
            #[weak]
            text,
            move |_, _, _, _| {
                if !text.has_focus() {
                    text.grab_focus_without_selecting();
                }
            }
        ));
        field.add_controller(click);
    }
}

pub(crate) use imp::focus_on_click;

glib::wrapper! {
    /// Поле вводу з рамкою, у яку можна додати значок на початку й кнопку в кінці.
    pub struct TextField(ObjectSubclass<imp::TextField>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for TextField {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl TextField {
    /// Порожнє поле; `placeholder` підказує, що сюди писати.
    #[must_use]
    pub fn new(placeholder: &str) -> Self {
        let field = Self::default();
        field.input().set_placeholder_text(Some(placeholder));
        field
    }

    /// Сам текст: курсор, виділення, сигнали змін.
    #[must_use]
    pub fn input(&self) -> &gtk::Text {
        &self.imp().text
    }

    /// Те, що набрано.
    #[must_use]
    pub fn text(&self) -> String {
        self.input().text().into()
    }

    /// Ставить інший текст.
    pub fn set_text(&self, text: &str) {
        self.input().set_text(text);
    }

    /// Значок перед текстом.
    pub fn set_leading_icon(&self, icon: &str) {
        Glyph::small(icon).insert_before(self, Some(self.input()));
    }

    /// Кнопка після тексту.
    pub fn add_button(&self, button: &gtk::Button) {
        self.append(button);
    }
}

/// Поле цілого числа з кнопками «−» і «+».
#[must_use]
pub fn number_field(min: i32, max: i32) -> gtk::SpinButton {
    let field = gtk::SpinButton::with_range(f64::from(min), f64::from(max), 1.0);
    field.add_css_class("field");
    field.add_css_class("number");
    field.set_numeric(true);
    field
}
