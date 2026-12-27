//! Компоненти дизайн-системи.
//!
//! Компонент тут один на всю програму: вікна складаються з них і власних кольорів, розмірів
//! чи відступів не мають. Вигляд описано в `resources/style/components.css`.

pub mod button;
pub mod choice;
pub mod clamp;
pub mod entry;
pub mod face_photo;
pub mod form;
pub mod icon;
pub(crate) mod name_field;
pub mod path_bar;
pub mod picture;
pub mod rename_field;
pub mod search_chip;
pub mod select;
pub mod slider_field;
pub mod status_bar;
pub(crate) mod suggestions;
pub mod tag_field;
pub mod text_field;

pub use button::{Size, button, check_button, ghost_button, icon_button, primary_button};
pub use choice::Choice;
pub use clamp::Clamp;
pub use face_photo::FacePhoto;
pub use path_bar::PathBar;
pub use picture::Picture;
pub use rename_field::RenameField;
pub use search_chip::SearchChip;
pub use select::select;
pub use slider_field::SliderField;
pub use status_bar::StatusBar;
pub use tag_field::TagField;
pub use text_field::{TextField, number_field};

use gtk::prelude::*;
use gtk::{gdk, glib};

/// Горизонтальний чи вертикальний ряд; проміжки й відступи дають класи стилів.
#[must_use]
pub fn stack(orientation: gtk::Orientation, classes: &[&str]) -> gtk::Box {
    gtk::Box::builder()
        .orientation(orientation)
        .css_classes(classes.to_vec())
        .build()
}

/// Напис від лівого краю.
#[must_use]
pub fn label(text: &str, classes: &[&str]) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(classes.to_vec())
        .build()
}

/// Напис в один рядок, який обрізається, коли бракує місця.
#[must_use]
pub fn line(text: &str, cut: gtk::pango::EllipsizeMode, classes: &[&str]) -> gtk::Label {
    let line = label(text, classes);
    line.set_ellipsize(cut);
    line.set_single_line_mode(true);
    line
}

/// Без дефіса на місці переносу: у назві файла він здавався б її частиною.
pub(crate) fn without_hyphens() -> gtk::pango::AttrList {
    let attributes = gtk::pango::AttrList::new();
    attributes.insert(gtk::pango::AttrInt::new_insert_hyphens(false));
    attributes
}

/// Напис у кілька рядків.
#[must_use]
pub fn message(text: &str, classes: &[&str]) -> gtk::Label {
    let message = label(text, classes);
    message.set_wrap(true);
    message.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    message.set_attributes(Some(&without_hyphens()));
    message
}

/// Пише текст; порожній напис не показується.
pub(crate) fn show_text(label: &gtk::Label, text: &str) {
    label.set_label(text);
    label.set_visible(!text.is_empty());
}

/// Точка, яку події дають дробовими числами.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn point(x: f64, y: f64) -> gtk::graphene::Point {
    gtk::graphene::Point::new(x as f32, y as f32)
}

/// Місце в один піксель: біля нього відкривається меню.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn spot(x: f64, y: f64) -> gtk::gdk::Rectangle {
    gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)
}

/// Ставить чи знімає клас стилю.
pub(crate) fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, set: bool) {
    if set {
        widget.add_css_class(class);
    } else {
        widget.remove_css_class(class);
    }
}

/// Чи клавіатура в цьому віджеті або в чомусь усередині, як-от у його меню.
#[must_use]
pub fn has_keyboard(widget: &impl IsA<gtk::Widget>) -> bool {
    let focus = widget.root().and_then(|root| root.focus());
    focus.is_some_and(|focus| &focus == widget.upcast_ref() || focus.is_ancestor(widget))
}

/// Клавіші, що роблять дію, доки клавіатура у віджеті.
pub(crate) fn add_shortcut(widget: &impl IsA<gtk::Widget>, keys: &str, action: &str) {
    let shortcuts = gtk::ShortcutController::new();
    shortcuts.add_shortcut(gtk::Shortcut::new(
        gtk::ShortcutTrigger::parse_string(keys),
        Some(gtk::NamedAction::new(action)),
    ));
    widget.add_controller(shortcuts);
}

/// Escape скасовує перетягування, почате цим джерелом. На Wayland це робить система, а на X11 клавіш
/// під час перетягування GTK не слухає: їх дістає вікно, з якого тягнуть.
pub(crate) fn cancel_drag_with_escape(source: &gtk::DragSource) {
    let keys = gtk::EventControllerKey::new();
    // Раніше за інші дії Escape у вікні.
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        source,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| match source.drag() {
            Some(drag) if key == gdk::Key::Escape => {
                // Не `source.drag_cancel()`: воно не відпускає миші, і відпущена кнопка однаково
                // кинула б файли.
                drag.emit_by_name::<()>("cancel", &[&gdk::DragCancelReason::UserCancelled]);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    ));
    source.connect_drag_begin(glib::clone!(
        #[strong]
        keys,
        move |source, _| {
            if let Some(window) = source.widget().and_then(|widget| widget.root()) {
                window.add_controller(keys.clone());
            }
        }
    ));
    source.connect_drag_end(move |_, _, _| {
        if let Some(window) = keys.widget() {
            window.remove_controller(&keys);
        }
    });
}

/// Доки це меню відкрите, вміст вікна під ним не бачить миші: на X11 GTK показував би підказки
/// звідти поверх меню.
pub(crate) fn hide_hints_behind(menu: &gtk::Popover) {
    menu.connect_map(|menu| set_content_reachable(menu, false));
    menu.connect_unmap(|menu| set_content_reachable(menu, true));
}

fn set_content_reachable(menu: &gtk::Popover, is_reachable: bool) {
    let window = menu.root().and_downcast::<gtk::Window>();
    if let Some(content) = window.and_then(|window| window.child()) {
        content.set_can_target(is_reachable);
    }
}

/// Лінія між групами кнопок на панелі.
#[must_use]
pub fn bar_separator() -> gtk::Separator {
    gtk::Separator::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .build()
}

/// Поле з підписом над ним.
#[must_use]
pub fn labelled(text: &str, field: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>)) -> gtk::Box {
    let group = stack(gtk::Orientation::Vertical, &[]);
    let above = label(text, &["label-above"]);
    above.set_mnemonic_widget(Some(field));
    field.update_relation(&[gtk::accessible::Relation::LabelledBy(&[above.upcast_ref()])]);
    group.append(&above);
    group.append(field);
    group
}

/// Підказка поверх вмісту: що станеться, якщо відпустити кнопку миші, чи набрані літери.
#[must_use]
pub fn floating_hint(text: &str, place: gtk::Align) -> gtk::Label {
    let hint = line(text, gtk::pango::EllipsizeMode::End, &["hint"]);
    hint.set_halign(place);
    hint.set_valign(place);
    hint.set_can_target(false);
    hint
}
