//! Закритий перелік варіантів.

use gtk::prelude::*;

use super::label;

/// Поле, що відкриває перелік `options`; спершу вибрано перший.
#[must_use]
pub fn select(options: &[&str]) -> gtk::DropDown {
    let select = gtk::DropDown::from_strings(options);
    // Вибраний варіант виділено кольором, тож позначка, яку GTK ставить біля нього, зайва.
    select.set_list_factory(Some(&text_rows()));
    select
}

/// Рядки списку, у яких є лише текст.
pub(crate) fn text_rows() -> gtk::SignalListItemFactory {
    let rows = gtk::SignalListItemFactory::new();
    rows.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label("", &[])));
        }
    });
    rows.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let Some(text) = item.item().and_downcast::<gtk::StringObject>()
            && let Some(label) = item.child().and_downcast::<gtk::Label>()
        {
            label.set_label(&text.string());
        }
    });
    rows
}
