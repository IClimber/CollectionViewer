//! Кнопки: з написом і зі значком.

use gtk::prelude::*;

use super::Glyph;

/// Розмір кнопки зі значком.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// У полях, чипах і тегах.
    Small,
    /// На панелі навігації.
    Normal,
    /// На панелі інструментів.
    Large,
}

/// Звичайна кнопка.
#[must_use]
pub fn button(text: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(text)
        .valign(gtk::Align::Center)
        .css_classes(["btn"])
        .build()
}

/// Кнопка, що підтверджує діалог: одна на вікно, остання в ряду.
#[must_use]
pub fn primary_button(text: &str) -> gtk::Button {
    let primary = button(text);
    primary.add_css_class("primary");
    primary
}

/// Кнопка з написом на панелі інструментів: без рамки, доки під вказівником.
#[must_use]
pub fn ghost_button(icon: &str, text: &str) -> gtk::Button {
    let content = super::stack(gtk::Orientation::Horizontal, &["gap-2"]);
    content.append(&Glyph::small(icon));
    content.append(&gtk::Label::new(Some(text)));
    gtk::Button::builder()
        .child(&content)
        .valign(gtk::Align::Center)
        .css_classes(["btn", "ghost", "lg"])
        .build()
}

/// Кнопка зі значком; `tip` — і підказка, і назва для тих, хто не бачить екрана.
#[must_use]
pub fn icon_button(icon: &str, size: Size, tip: &str) -> gtk::Button {
    let button = gtk::Button::builder()
        .child(&Glyph::new(icon))
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["icon-btn"])
        .build();
    match size {
        Size::Small => button.add_css_class("sm"),
        Size::Normal => {}
        Size::Large => button.add_css_class("lg"),
    }
    describe(&button, tip);
    button
}

/// Підказка й назва кнопки зі значком.
pub fn describe(button: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>), tip: &str) {
    button.set_tooltip_text(Some(tip));
    button.update_property(&[gtk::accessible::Property::Label(tip)]);
}

/// Прапорець.
#[must_use]
pub fn check_button(text: &str) -> gtk::CheckButton {
    gtk::CheckButton::builder()
        .label(text)
        .halign(gtk::Align::Start)
        .build()
}
