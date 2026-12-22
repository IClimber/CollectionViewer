//! Картка з формою: підписи ліворуч, поля праворуч.

use std::cell::Cell;

use gtk::prelude::*;

use super::{label, message, stack};

/// Картка із заголовком.
#[must_use]
pub fn card(title: Option<&str>) -> gtk::Box {
    let card = stack(gtk::Orientation::Vertical, &["card", "gap-3"]);
    if let Some(title) = title {
        card.append(&label(title, &["text-heading"]));
    }
    card
}

/// Рядки «підпис — поле»; рядок без підпису починається там само, де поля.
#[derive(Debug, Default)]
pub struct Form {
    grid: gtk::Grid,
    rows: Cell<i32>,
}

impl Form {
    /// Порожня форма налаштувань.
    #[must_use]
    pub fn new() -> Self {
        let form = Self::default();
        form.grid.add_css_class("form");
        form
    }

    /// Порожня форма, що лише показує: підписи вужчі, а значення — текст.
    #[must_use]
    pub fn facts() -> Self {
        let form = Self::new();
        form.grid.add_css_class("facts");
        form
    }

    /// Сам віджет.
    #[must_use]
    pub fn widget(&self) -> &gtk::Grid {
        &self.grid
    }

    /// Додає рядок; порожній підпис лишає місце порожнім.
    pub fn add(&self, name: &str, field: &impl IsA<gtk::Widget>) {
        let row = self.rows.replace(self.rows.get() + 1);
        // Порожній підпис теж потрібен: він тримає ширину першого стовпця.
        let name = label(name, &["form-label"]);
        name.set_yalign(if self.grid.has_css_class("facts") {
            0.0
        } else {
            0.5
        });
        self.grid.attach(&name, 0, row, 1, 1);
        self.grid.attach(field, 1, row, 1, 1);
        field.set_hexpand(true);
    }

    /// Додає рядок із текстом, який можна виділити й скопіювати.
    pub fn add_fact(&self, name: &str, value: &str) -> gtk::Label {
        let value = message(value, &[]);
        self.add(name, &value);
        value
    }

    /// Додає пояснення до попереднього рядка.
    pub fn describe(&self, text: &str) {
        self.add("", &message(text, &["text-small", "muted"]));
    }
}
