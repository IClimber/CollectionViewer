//! Ctrl із коліщатком міняє розмір плиток.

use cv_core::settings::DisplayMode;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::FileView;

/// Скільки пікселів на тачпаді важить стільки ж, скільки одна поділка коліщатка: так рахує й GTK.
const NOTCH: f64 = 10.0;

/// Додає до прокрученого наступну частину поділки: ними рахують точне коліщатко й тачпад.
/// Поворот назад починає лік наново.
fn add_turn(turned: f64, down: f64) -> f64 {
    if turned * down < 0.0 {
        down
    } else {
        turned + down
    }
}

impl FileView {
    /// Ctrl із коліщатком міняє розмір плиток, а доки правлять назву, коліщатко не робить нічого.
    pub(super) fn connect_wheel(&self) {
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |wheel, _, down| {
                let with_ctrl = wheel
                    .current_event_state()
                    .contains(gdk::ModifierType::CONTROL_MASK);
                if view.renamed_position().is_some() {
                    glib::Propagation::Stop
                } else if with_ctrl && view.imp().mode.get() == DisplayMode::IconView {
                    view.turn(match wheel.unit() {
                        gdk::ScrollUnit::Surface => down / NOTCH,
                        _ => down,
                    });
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        self.imp().scroller.add_controller(wheel);
    }

    /// Просить інший розмір, щойно набереться ціла поділка.
    fn turn(&self, down: f64) {
        let turned = &self.imp().turned;
        turned.set(add_turn(turned.get(), down));
        if turned.get().abs() >= 1.0 {
            let is_in = turned.take() < 0.0;
            self.emit_by_name::<()>("zoom", &[&is_in]);
        }
    }

    /// Просять більші плитки (`true`) чи менші.
    pub fn connect_zoom(&self, handler: impl Fn(&Self, bool) + 'static) {
        self.connect_closure(
            "zoom",
            false,
            glib::closure_local!(move |view: &Self, is_in: bool| handler(view, is_in)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::add_turn;

    #[test]
    fn parts_of_a_notch_add_up_until_the_wheel_turns_back() {
        let turned = [0.5, 0.25, 0.25].into_iter().fold(0.0, add_turn);
        assert!(turned >= 1.0);
        assert!(add_turn(0.75, -1.0) <= -1.0);
    }
}
