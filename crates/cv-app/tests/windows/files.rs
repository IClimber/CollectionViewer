//! Список файлів під мишею й клавіатурою.

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;

use cv_app::files::{Entry, FileModel, FileView, Pictures};
use cv_app::widgets::entry::{FileRow, FileTile};
use cv_collection::host::Host;
use cv_core::settings::DisplayMode;
use gtk::prelude::*;

use crate::screen::{Screen, descendants, key, settle, wait_until};
use crate::shown::create;

/// Вікно зі списком файлів тимчасової теки.
struct Shown {
    screen: Rc<Screen>,
    window: gtk::Window,
    view: FileView,
    model: FileModel,
    folder: tempfile::TempDir,
}

impl Shown {
    fn new(names: &[&str]) -> Self {
        let folder = tempfile::tempdir().unwrap();
        for name in names {
            create(folder.path(), name);
        }
        let screen = Screen::get();
        let pictures = Rc::new(Pictures::new(Arc::new(Host::new())).unwrap());
        let view = FileView::new(&pictures);
        let model = FileModel::default();
        view.set_model(&model);
        let window = screen.show(&view);
        let shown = Self {
            screen,
            window,
            view,
            model,
            folder,
        };
        shown.model.replace(shown.entries(names));
        shown.view.grab_focus();
        settle(&shown.window);
        shown
    }

    /// Стільки файлів, що всі на екран не стають.
    fn many() -> Self {
        let names: Vec<_> = (0..500).map(|index| format!("{index:03}.txt")).collect();
        Self::new(&names.iter().map(String::as_str).collect::<Vec<_>>())
    }

    fn entries(&self, names: &[&str]) -> Vec<Entry> {
        names
            .iter()
            .map(|name| Entry::at(self.folder.path().join(name).to_str().unwrap()).unwrap())
            .collect()
    }

    /// Віджет файла.
    fn cell(&self, position: u32) -> gtk::Widget {
        settle(&self.window);
        let name = self.model.entry(position).unwrap().name().to_owned();
        self.cells()
            .into_iter()
            .find(|cell| cell.tooltip_text().is_some_and(|tip| tip == name))
            .unwrap()
    }

    fn cells(&self) -> Vec<gtk::Widget> {
        let mut cells = descendants(self.view.upcast_ref());
        cells.retain(|widget| widget.is::<FileRow>() || widget.is::<FileTile>());
        cells
    }

    /// Номери виділених: `0 2 3`.
    fn selected(&self) -> String {
        let selected = self.model.selected_positions();
        let mut text = String::new();
        for position in (0..self.model.n_items()).filter(|&position| selected.contains(position)) {
            write!(text, "{position} ").unwrap();
        }
        text.trim_end().to_owned()
    }

    fn click(&self, held: &[u32], position: u32) {
        self.screen.click_with(held, 1, &self.cell(position));
    }
}

#[gtk::test]
fn a_press_on_an_unselected_file_selects_it_at_once() {
    let shown = Shown::new(&["a", "b", "c", "d"]);
    shown.screen.point_at(&shown.cell(1));
    shown.screen.button_down(1);
    assert_eq!(shown.selected(), "1");
    shown.screen.button_up(1);
    assert_eq!(shown.selected(), "1");
    assert_eq!(shown.view.focused_position(), Some(1));
}

#[gtk::test]
fn a_press_on_a_selected_file_keeps_the_selection_until_release() {
    let shown = Shown::new(&["a", "b", "c", "d"]);
    shown.model.select_all();
    shown.screen.point_at(&shown.cell(2));
    shown.screen.button_down(1);
    assert_eq!(shown.selected(), "0 1 2 3");
    shown.screen.button_up(1);
    assert_eq!(shown.selected(), "2");
}

#[gtk::test]
fn a_selection_put_off_until_release_is_dropped_when_dragging_starts() {
    let shown = Shown::new(&["a", "b", "c", "d"]);
    shown.model.select_all();
    let cell = shown.cell(2);
    shown.screen.point_at(&cell);
    shown.screen.button_down(1);
    let (x, y) = (cell.width() / 2, cell.height() / 2);
    for step in 1..=4 {
        shown.screen.point_into(&cell, x + 10 * step, y);
        settle(&shown.window);
    }
    shown.screen.button_up(1);
    settle(&shown.window);
    assert_eq!(shown.selected(), "0 1 2 3");
}

#[gtk::test]
fn ctrl_adds_files_and_removes_them_on_release() {
    let shown = Shown::new(&["a", "b", "c", "d"]);
    shown.click(&[], 0);
    shown.click(&[key::CTRL], 2);
    assert_eq!(shown.selected(), "0 2");
    shown.click(&[key::CTRL], 0);
    assert_eq!(shown.selected(), "2");
}

#[gtk::test]
fn shift_selects_a_range_from_the_last_click() {
    let shown = Shown::new(&["a", "b", "c", "d", "e"]);
    shown.click(&[], 3);
    shown.click(&[key::SHIFT], 1);
    assert_eq!(shown.selected(), "1 2 3");
    // І від виділеного теж, одразу.
    shown.click(&[key::SHIFT], 4);
    assert_eq!(shown.selected(), "3 4");
}

#[gtk::test]
fn a_right_click_asks_for_the_menu_of_the_selection_or_of_the_file_under_it() {
    let shown = Shown::new(&["a", "b", "c", "d"]);
    let menus = Rc::new(Cell::new(0));
    shown.view.connect_show_menu({
        let menus = Rc::clone(&menus);
        move |_, _| menus.set(menus.get() + 1)
    });
    shown.click(&[], 0);
    shown.click(&[key::SHIFT], 1);

    shown.screen.click_with(&[], 3, &shown.cell(1));
    assert_eq!(shown.selected(), "0 1");
    shown.screen.click_with(&[], 3, &shown.cell(3));
    assert_eq!(shown.selected(), "3");
    assert_eq!(menus.get(), 2);
}

#[gtk::test]
fn a_double_click_opens_a_file_but_nothing_on_empty_space() {
    let shown = Shown::new(&["a", "b"]);
    let opened = Rc::new(Cell::new(0));
    shown.view.connect_open_entry({
        let opened = Rc::clone(&opened);
        move |_| opened.set(opened.get() + 1)
    });
    shown.screen.click_times(&shown.cell(1), 2);
    assert_eq!((opened.get(), shown.selected().as_str()), (1, "1"));

    // Два рядки займають лише верх списку.
    shown.screen.click_times(&shown.view, 2);
    assert_eq!((opened.get(), shown.selected().as_str()), (1, ""));
}

#[gtk::test]
fn arrows_count_from_the_clicked_file() {
    let shown = Shown::new(&["a", "b", "c", "d", "e"]);
    shown.click(&[], 1);
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "2");
    shown.screen.press_with(&[key::SHIFT], key::DOWN);
    assert_eq!(shown.selected(), "2 3");
    shown.screen.press_with(&[key::CTRL], key::DOWN);
    assert_eq!(shown.selected(), "2 3");
    assert_eq!(shown.view.focused_position(), Some(4));
}

#[gtk::test]
fn an_arrow_after_the_selection_was_dropped_selects_the_file_it_was_on() {
    let shown = Shown::new(&["a", "b", "c"]);
    shown.click(&[], 2);
    shown.model.unselect_all();
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "2");
    // На останньому далі нікуди.
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "2");
}

#[gtk::test]
fn only_visible_files_have_widgets() {
    let shown = Shown::many();
    assert!(wait_until(|| !shown.cells().is_empty()));
    assert!(shown.cells().len() < 250, "{}", shown.cells().len());
    shown.view.set_mode(DisplayMode::IconView);
    settle(&shown.window);
    let tiles = shown.cells();
    assert!(!tiles.is_empty() && tiles.len() < 250, "{}", tiles.len());
    assert!(tiles.iter().all(ObjectExt::is::<FileTile>));
}

#[gtk::test]
fn an_icon_takes_the_whole_picture_box_of_a_tile() {
    let shown = Shown::new(&["folder/", "a.txt"]);
    shown.view.set_mode(DisplayMode::IconView);
    for position in 0..2 {
        let tile = shown.cell(position).downcast::<FileTile>().unwrap();
        let icon = tile.picture().paintable().unwrap();
        assert_eq!(icon.intrinsic_width(), tile.picture().width());
    }
}

#[gtk::test]
fn tiles_move_by_their_columns_and_by_pages() {
    let shown = Shown::many();
    shown.view.set_mode(DisplayMode::IconView);
    settle(&shown.window);
    // У 640 пікселів стає дві плитки.
    shown.click(&[], 0);
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "2");
    shown.screen.press_with(&[key::SHIFT], key::PAGE_DOWN);
    let last = shown.view.focused_position().unwrap();
    assert!(last > 2);
    assert_eq!(shown.model.selected_count(), u64::from(last) - 1);
    shown.screen.press(key::END);
    assert_eq!(shown.selected(), "499");
}

#[gtk::test]
fn whole_tiles_of_the_design_size_stand_from_the_left_edge() {
    let shown = Shown::many();
    shown.view.set_mode(DisplayMode::IconView);
    settle(&shown.window);
    // Виділення не зсуває сітку вбік.
    shown.view.select_only(1);
    let places: Vec<_> = (0..2)
        .map(|position| shown.cell(position).compute_bounds(&shown.view).unwrap())
        .map(|bounds| (bounds.x(), bounds.width()))
        .collect();
    assert_eq!(places, [(12.0, 216.0), (12.0 + 216.0 + 8.0, 216.0)]);
}

#[gtk::test]
fn an_update_keeps_the_focus_and_the_place() {
    let shown = Shown::many();
    shown.view.select_only(300);
    settle(&shown.window);
    let offset = shown.view.scroll_offset();
    assert!(offset > 0.0);

    shown.model.remove(|entry| entry.name() == "010.txt");
    settle(&shown.window);
    assert_eq!(shown.view.focused_position(), Some(299));
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "300");
    assert!((shown.view.scroll_offset() - offset).abs() < 50.0);
}

#[gtk::test]
fn details_are_read_only_for_what_is_shown() {
    let shown = Shown::many();
    // `Entry::at` читає все одразу, а тека — лише назви.
    let filter = cv_app::files::listing::Filter::default();
    let order = cv_app::files::listing::Order {
        by: cv_core::settings::SortBy::Name,
        is_reversed: false,
    };
    let entries = cv_app::files::listing::read_sorted(
        shown.folder.path().to_str().unwrap(),
        &filter,
        order,
        &cv_core::cancel::Cancel::new(),
    )
    .unwrap();
    shown.model.replace(entries);
    let known = || {
        let entries = shown.model.entries();
        entries
            .iter()
            .filter(|entry| entry.known_details().is_some())
            .count()
    };
    // Читаються паралельно, тож перший не конче приходить першим.
    assert!(wait_until(|| {
        let first = shown.model.entry(0).unwrap();
        known() > 10 && first.known_details().is_some()
    }));
    assert!(known() < 250, "{}", known());
}

#[gtk::test]
fn tags_are_hidden_from_names_without_reading_the_folder_again() {
    let shown = Shown::new(&["photo {#sea}.jpg"]);
    let text = |shown: &Shown| {
        crate::screen::with_class(&shown.cell(0), "name")
            .downcast::<gtk::Inscription>()
            .unwrap()
            .text()
            .unwrap()
    };
    assert_eq!(text(&shown), "photo {#sea}.jpg");
    shown.view.set_with_tags(false);
    assert_eq!(text(&shown), "photo.jpg");
}
