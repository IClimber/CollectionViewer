//! Проба: тести віджетів у сесії без екрана.
//!
//! Справжні віджети з виміряними межами й діалог уведення. Перевіряється те, що показано у
//! вікні, а не те, що лежить у моделі. Запуск: `cargo test`, на окремому екрані (див.
//! `.cargo/config.toml`).

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{Box as GtkBox, Button, Entry, Label, Orientation, Window};
use lists::tiles::{GAP, TILE, TileArea, columns};
use lists::{
    Row, RowModel, children, open_window, require_headless, row_factory, sample_rows, settle,
    show_folder, shown, wait_until,
};

/// Вікно із сіткою плиток, у яку потім прочитано стільки рядків, скільки просять.
fn grid_window(rows: usize) -> (Window, gtk::GridView, RowModel) {
    let model = RowModel::default();
    let grid = gtk::GridView::new(Some(model.clone()), Some(row_factory(Some(TILE))));
    let window = open_window(&TileArea::new(&grid));
    show_folder(&grid, &model, sample_rows(rows));
    settle(&window);
    (window, grid, model)
}

/// Назва рядка моделі.
fn name_at(model: &RowModel, position: u32) -> String {
    let row = model.item(position).and_downcast::<Row>();
    row.expect("такий рядок є").name()
}

/// Назви, які видно, по порядку.
fn names(grid: &gtk::GridView) -> Vec<String> {
    shown(grid).into_iter().map(|tile| tile.name).collect()
}

/// Назви рядків моделі від `first`: стільки, скільки просять.
fn model_names(model: &RowModel, first: u32, count: usize) -> Vec<String> {
    (first..)
        .take(count)
        .map(|row| name_at(model, row))
        .collect()
}

#[gtk::test]
fn only_visible_rows_become_widgets() {
    let (window, grid, _) = grid_window(100_000);

    let visible = shown(&grid).len();
    let created = children(&grid).count();
    assert!(visible >= 15, "видно лише {visible}");
    assert!(created < 1_000, "створено віджетів: {created}");

    window.destroy();
}

#[gtk::test]
fn rows_off_the_screen_are_never_loaded() {
    let (window, grid, model) = grid_window(1_000_000);
    // Тут програма починала б читати файл: коли рядок дістає віджет.
    let loaded = Rc::new(Cell::new(0));
    let factory = grid.factory().and_downcast::<gtk::SignalListItemFactory>();
    factory.expect("фабрика своя").connect_bind({
        let loaded = Rc::clone(&loaded);
        move |_, _| loaded.set(loaded.get() + 1)
    });

    model.select_all();
    settle(&window);
    grid.scroll_to(700_000, gtk::ListScrollFlags::NONE, None);
    settle(&window);
    model.replace(sample_rows(1_000_000));
    settle(&window);

    assert!((1..1_000).contains(&loaded.get()), "рядків: {loaded:?}");
    window.destroy();
}

#[gtk::test]
fn dragging_the_scrollbar_far_shows_rows_in_every_folder() {
    let (window, grid, model) = grid_window(1_000_000);
    let scrollbar = grid.vadjustment().expect("сітка прокручується");

    for folder in [500_000, 300, 0, 50_000] {
        for part in [0.5, 0.9, 0.1, 1.0, 0.5] {
            scrollbar.set_value((scrollbar.upper() - scrollbar.page_size()) * part);
            settle(&window);
            let visible = shown(&grid).len();
            assert!(visible >= 15 || model.n_items() == 0, "{part}: {visible}");
        }

        show_folder(&grid, &model, sample_rows(folder));
        settle(&window);
        assert_eq!(scrollbar.value(), 0.0, "тека на {folder} не з початку");
        let visible = shown(&grid).len();
        assert_eq!(names(&grid), model_names(&model, 0, visible));
    }
    window.destroy();
}

#[gtk::test]
fn a_new_file_moves_neither_the_view_nor_the_selection() {
    let (window, grid, model) = grid_window(50_000);
    grid.scroll_to(25_000, gtk::ListScrollFlags::NONE, None);
    model.select_item(25_000, true);
    settle(&window);
    let chosen = name_at(&model, 25_000);
    assert!(names(&grid).contains(&chosen), "прокрутка не дійшла");

    // По кількості колонок, щоб плитки не змінили свого місця в рядку.
    model.splice(10, 0, sample_rows(columns(window.width()) as usize));
    settle(&window);

    let selection = model.selection();
    assert_eq!(selection.size(), 1);
    assert_eq!(name_at(&model, selection.minimum()), chosen);
    assert!(names(&grid).contains(&chosen), "вигляд зсунувся");
    window.destroy();
}

#[gtk::test]
fn tiles_keep_their_size_and_gap_at_any_width() {
    let (window, grid, _) = grid_window(200);

    for width in [1120, 1300, 700] {
        window.set_default_size(width, 720);
        assert!(wait_until(|| window.width() == width), "вікно {width}");
        settle(&window);

        let tiles = shown(&grid);
        let row: Vec<i32> = tiles
            .iter()
            .filter(|tile| tile.y == tiles[0].y)
            .map(|tile| tile.x)
            .collect();
        let expected: Vec<i32> = (0..columns(width))
            .map(|column| column * (TILE + GAP))
            .collect();
        assert_eq!(row, expected, "вікно {width}");
        assert!(tiles.iter().all(|tile| tile.width == TILE), "вікно {width}");
    }

    window.destroy();
}

#[gtk::test]
fn replacing_the_list_after_scrolling_shows_the_new_rows() {
    let (window, grid, model) = grid_window(50_000);
    grid.scroll_to(25_000, gtk::ListScrollFlags::NONE, None);
    settle(&window);
    assert!(names(&grid).contains(&name_at(&model, 25_000)));

    model.replace(sample_rows(4));
    settle(&window);

    assert_eq!(names(&grid), model_names(&model, 0, 4));
    window.destroy();
}

#[gtk::test]
fn selecting_everything_marks_every_tile_on_screen() {
    let (window, grid, model) = grid_window(1_000_000);
    let marked = |grid: &gtk::GridView| {
        children(grid)
            .filter(gtk::Widget::is_child_visible)
            .map(|child| child.state_flags().contains(gtk::StateFlags::SELECTED))
            .collect::<Vec<_>>()
    };
    assert!(marked(&grid).iter().all(|selected| !selected));

    model.select_all();
    assert_eq!(model.selection().size(), 1_000_000);
    assert!(marked(&grid).iter().all(|selected| *selected));

    model.select_item(1, true);
    assert_eq!(model.selection().size(), 1);
    assert_eq!(
        marked(&grid).iter().filter(|selected| **selected).count(),
        1
    );

    model.unselect_all();
    assert!(marked(&grid).iter().all(|selected| !selected));
    window.destroy();
}

#[gtk::test]
fn sorting_reorders_what_the_window_shows() {
    let (window, grid, model) = grid_window(5_000);
    let by_name = names(&grid);
    assert_eq!(by_name, model_names(&model, 0, by_name.len()));

    let mut rows = sample_rows(5_000);
    rows.sort_by_key(|row| std::cmp::Reverse(row.size));
    model.replace(rows);
    grid.scroll_to(0, gtk::ListScrollFlags::NONE, None);
    settle(&window);

    let by_size = names(&grid);
    assert_ne!(by_size, by_name);
    assert_eq!(by_size, model_names(&model, 0, by_size.len()));
    window.destroy();
}

/// Enter у полі: клавішу обробляє не сам `Entry`, а `Text` у ньому.
fn press_enter(entry: &Entry) {
    let text = entry.delegate().and_downcast::<gtk::Text>();
    text.expect("у полі є текст").emit_activate();
}

#[gtk::test]
fn an_input_dialog_accepts_only_a_name() {
    require_headless();
    let entry = Entry::new();
    let message = Label::new(Some("Назва порожня."));
    let accept = Button::with_label("Перейменувати");
    accept.set_sensitive(false);
    entry.connect_changed({
        let (message, accept) = (message.clone(), accept.clone());
        move |entry| {
            let empty = entry.text().trim().is_empty();
            accept.set_sensitive(!empty);
            message.set_label(if empty {
                "Назва порожня."
            } else {
                ""
            });
        }
    });
    let accepted = Rc::new(Cell::new(0));
    accept.connect_clicked({
        let accepted = Rc::clone(&accepted);
        move |_| accepted.set(accepted.get() + 1)
    });

    let content = GtkBox::new(Orientation::Vertical, 8);
    content.append(&entry);
    content.append(&message);
    content.append(&accept);
    let window = Window::builder()
        .default_width(440)
        .default_widget(&accept)
        .child(&content)
        .build();
    entry.set_activates_default(true);
    window.present();
    settle(&window);

    // Enter у полі: з порожньою назвою не діє, з назвою — приймає.
    press_enter(&entry);
    settle(&window);
    assert_eq!(accepted.get(), 0);

    entry.set_text("   ");
    assert!(!accept.is_sensitive());
    assert_eq!(message.label(), "Назва порожня.");

    entry.set_text("нова назва.jpg");
    press_enter(&entry);
    assert!(wait_until(|| accepted.get() == 1), "Enter не прийняв назву");
    assert_eq!(message.label(), "");

    window.destroy();
}
