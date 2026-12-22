//! Меню й дії, спільні для вікон про людей.

use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::window::menus::plain;

/// Те, що робить дія вікна.
pub(super) type Run<W> = fn(&Rc<W>);

/// Дії вікна. Серед них — `move-face` з id людини, якій віддати вибрані обличчя.
pub(super) fn actions<W: 'static>(
    window: &Rc<W>,
    actions: &[(&str, Run<W>)],
    move_faces: fn(&Rc<W>, i64),
) -> gio::SimpleActionGroup {
    let group = gio::SimpleActionGroup::new();
    for &(name, run) in actions {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate(glib::clone!(
            #[weak]
            window,
            move |_, _| run(&window)
        ));
        group.add_action(&action);
    }
    let move_face = gio::SimpleAction::new("move-face", Some(glib::VariantTy::INT64));
    move_face.connect_activate(glib::clone!(
        #[weak]
        window,
        move |_, target| {
            if let Some(target) = target.and_then(glib::Variant::get) {
                move_faces(&window, target);
            }
        }
    ));
    group.add_action(&move_face);
    group
}

/// «Move to» чи «This is»: нова людина, а далі всі з іменем. Дії — `move-face` і
/// `move-face-to-new` у групі `group`.
pub(super) fn move_menu(title: &str, targets: &[(i64, String)], group: &str) -> gio::MenuItem {
    // Довгий список імен прокручується, тож нова людина — першою, щоб не шукати її в кінці.
    let menu = gio::Menu::new();
    let new = gio::Menu::new();
    new.append(
        Some("New person…"),
        Some(&format!("{group}.move-face-to-new")),
    );
    menu.append_section(None, &new);
    let known = gio::Menu::new();
    for (person, name) in targets {
        known.append(
            Some(&plain(name)),
            Some(&format!("{group}.move-face(int64 {person})")),
        );
    }
    menu.append_section(None, &known);
    gio::MenuItem::new_submenu(Some(title), &menu)
}

/// «Not Anna» чи «Not this person».
pub(super) fn reject_label(name: Option<&str>) -> String {
    name.map_or_else(
        || "Not this person".to_owned(),
        |name| format!("Not {}", plain(name)),
    )
}
