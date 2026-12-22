//! Пошук у списку за першими літерами назви: їх набирають просто з клавіатури, де б у вікні
//! вона не була, крім полів вводу.

use gtk::prelude::*;
use gtk::{gdk, glib};

use super::MainWindow;

impl MainWindow {
    pub(super) fn connect_typing(&self) {
        let keys = gtk::EventControllerKey::new();
        // Раніше за кнопку, на якій могла лишитися клавіатура: пробіл серед назви її б натиснув.
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, held| window.type_key(key, held)
        ));
        self.add_controller(keys);

        let click = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |click, _, x, y| {
                window.layout().files.forget_typed();
                window.leave_name_field(click, x, y);
                // Бічні кнопки миші — назад і вперед.
                let action = match click.current_button() {
                    8 => "win.go-back",
                    9 => "win.go-forward",
                    _ => return,
                };
                let _ = WidgetExt::activate_action(&window, action, None);
            }
        ));
        self.add_controller(click);

        self.connect_is_active_notify(|window| {
            if window.is_active() {
                if gtk::prelude::GtkWindowExt::focus(window).is_none() {
                    window.layout().files.grab_focus();
                }
            } else {
                window.layout().files.forget_typed();
            }
        });
    }

    /// Клацнули повз поле нової назви — воно закривається, навіть якщо там клавіатури ніхто не бере.
    fn leave_name_field(&self, click: &gtk::GestureClick, x: f64, y: f64) {
        let files = &self.layout().files;
        let field = files.name_field();
        // Меню самого поля — окрема поверхня.
        let is_in_window =
            click.current_event().and_then(|event| event.surface()) == self.surface();
        let is_beside = self
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .is_none_or(|picked| &picked != field && !picked.is_ancestor(field));
        if field.is_visible() && is_in_window && is_beside {
            files.grab_focus();
        }
    }

    /// Чи клавіатура в полі вводу.
    pub(super) fn is_typing_in_field(&self) -> bool {
        gtk::prelude::GtkWindowExt::focus(self)
            .is_some_and(|focus| focus.is::<gtk::Text>() || focus.is::<gtk::TextView>())
    }

    fn type_key(&self, key: gdk::Key, held: gdk::ModifierType) -> glib::Propagation {
        let is_command = held.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::ALT_MASK
                | gdk::ModifierType::SUPER_MASK,
        );
        // У полях літери — це текст, а у відкритому меню — його пункти.
        let is_elsewhere = self.is_typing_in_field()
            || gtk::prelude::GtkWindowExt::focus(self)
                .and_then(|focus| focus.native())
                .is_some_and(|native| &native != self);
        let letter = key.to_unicode().filter(|letter| !letter.is_control());
        let files = &self.layout().files;
        match letter {
            // `*` на цифровій клавіатурі обертає виділення, а пробіл лише продовжує слово.
            Some(letter)
                if !(is_command
                    || is_elsewhere
                    || key == gdk::Key::KP_Multiply
                    || letter == ' ' && !files.is_typing()) =>
            {
                files.type_letter(letter);
                glib::Propagation::Stop
            }
            // Сам Shift слова не перериває.
            None if key.name().is_some_and(|name| name.starts_with("Shift")) => {
                glib::Propagation::Proceed
            }
            _ => {
                files.forget_typed();
                glib::Propagation::Proceed
            }
        }
    }
}
