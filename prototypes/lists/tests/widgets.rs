//! Проба: тести віджетів у сесії без екрана.
//!
//! Справжні віджети з виміряними межами й діалог уведення. Запуск: `xvfb-run -a cargo test`.

use gtk::prelude::*;
use gtk::{Box as GtkBox, Button, Entry, Label, Orientation, SignalListItemFactory, Window};
use lists::{RowModel, realized_children, sample_rows, settle};

/// Вікно з сіткою на стільки рядків, скільки просять.
fn grid_window(rows: usize) -> (Window, gtk::GridView, RowModel) {
    let model = RowModel::new();
    model.replace(sample_rows(rows));

    let factory = SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = Label::new(None);
        label.set_width_request(216);
        label.set_height_request(216);
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let Some(row) = item.item().and_downcast::<lists::Row>() else {
            return;
        };
        if let Some(label) = item.child().and_downcast::<Label>() {
            label.set_label(&row.name());
        }
    });

    let selection = gtk::MultiSelection::new(Some(model.clone()));
    let grid = gtk::GridView::new(Some(selection), Some(factory));
    let scrolled = gtk::ScrolledWindow::builder().child(&grid).build();

    let window = Window::builder()
        .default_width(1120)
        .default_height(720)
        .child(&scrolled)
        .build();
    window.present();
    settle();

    (window, grid, model)
}

#[gtk::test]
fn only_visible_rows_are_realized() {
    let (window, grid, model) = grid_window(100_000);

    let realized = realized_children(&grid);
    assert_eq!(model.len(), 100_000);
    // Віджети створюються лише на видиме з запасом, а не на всі сто тисяч рядків.
    assert!(
        realized > 0 && realized < 1_000,
        "створено віджетів: {realized}"
    );

    window.close();
}

#[gtk::test]
fn replacing_the_whole_list_keeps_the_view_alive() {
    let (window, grid, model) = grid_window(50_000);
    let before = realized_children(&grid);

    model.replace(sample_rows(120));
    settle();

    assert_eq!(model.len(), 120);
    let after = realized_children(&grid);
    assert!(after > 0, "після заміни не лишилось жодного віджета");
    assert!(
        before > 0 && after <= before.max(120),
        "було {before}, стало {after}"
    );

    window.close();
}

#[gtk::test]
fn sorting_reorders_what_the_view_shows() {
    let (window, _grid, model) = grid_window(5_000);

    model.sort(true);
    settle();
    let first = model.name_at(0).unwrap_or_default();
    let second = model.name_at(1).unwrap_or_default();
    assert!(!first.is_empty() && !second.is_empty());

    model.sort(false);
    settle();
    let names: Vec<String> = (0..5).filter_map(|index| model.name_at(index)).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "після сортування за назвою порядок не той");

    window.close();
}

#[gtk::test]
fn an_input_dialog_takes_what_was_typed() {
    let entry = Entry::new();
    let message = Label::new(Some(""));
    let accept = Button::with_label("Перейменувати");

    // Порожня назва: кнопка недоступна.
    accept.set_sensitive(false);
    message.set_label("Назва порожня.");

    let content = GtkBox::new(Orientation::Vertical, 8);
    content.append(&entry);
    content.append(&message);
    content.append(&accept);

    let window = Window::builder()
        .default_width(440)
        .default_height(200)
        .child(&content)
        .build();
    window.present();
    settle();

    let message_for_entry = message.clone();
    let accept_for_entry = accept.clone();
    entry.connect_changed(move |entry| {
        let text = entry.text();
        let taken = text.trim().is_empty();
        accept_for_entry.set_sensitive(!taken);
        message_for_entry.set_label(if taken {
            "Назва порожня."
        } else {
            ""
        });
    });
    assert!(!accept.is_sensitive());
    assert_eq!(message.label(), "Назва порожня.");

    entry.set_text("нова назва.jpg");
    settle();
    assert!(accept.is_sensitive());
    assert_eq!(message.label(), "");

    // Самі пробіли — те саме, що порожньо.
    entry.set_text("   ");
    settle();
    assert!(!accept.is_sensitive());
    assert_eq!(message.label(), "Назва порожня.");

    entry.set_text("нова назва.jpg");
    settle();

    let pressed = std::rc::Rc::new(std::cell::Cell::new(false));
    let pressed_for_button = std::rc::Rc::clone(&pressed);
    accept.connect_clicked(move |_| pressed_for_button.set(true));
    accept.emit_clicked();
    settle();

    assert!(pressed.get(), "натискання не дійшло");
    assert_eq!(entry.text(), "нова назва.jpg");

    window.close();
}
