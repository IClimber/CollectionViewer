//! Список файлів під мишею й клавіатурою.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::Arc;

use cv_app::files::{Entry, FileModel, FileView, Pictures};
use cv_app::widgets::entry::FileTile;
use cv_app::widgets::has_keyboard;
use cv_collection::host::Host;
use cv_core::settings::{DisplayMode, IconSize};
use gtk::prelude::*;

use crate::screen::{Screen, drawn, key, settle, text_of, wait_until};
use crate::shown::{create, file_cell, file_cells};

/// Вікно зі списком файлів тимчасової теки.
struct Shown {
    screen: Rc<Screen>,
    window: gtk::Window,
    pictures: Rc<Pictures>,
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
            pictures,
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
        file_cell(&self.view, self.model.entry(position).unwrap().name())
    }

    fn cells(&self) -> Vec<gtk::Widget> {
        file_cells(&self.view)
    }

    /// Чи є в списку рамка клавіатури.
    fn has_ring(&self) -> bool {
        let area = self.view.area();
        self.window.set_focus_visible(true);
        settle(&self.window);
        let with_ring = drawn(&area);
        self.window.set_focus_visible(false);
        settle(&self.window);
        with_ring != drawn(&area)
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
fn the_first_arrow_selects_the_file_the_keyboard_is_on() {
    for mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::new(&["a", "b", "c"]);
        shown.view.set_mode(mode);
        shown.view.grab_focus();
        shown.screen.press(key::DOWN);
        assert_eq!(shown.selected(), "0");
        shown.screen.press(key::END);
        assert_eq!(shown.selected(), "2");
    }
}

#[gtk::test]
fn an_unselected_file_has_a_ring_only_when_reached_with_ctrl() {
    for mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::new(&["a", "b", "c", "d"]);
        shown.view.set_mode(mode);
        shown.view.grab_focus();
        assert!(!shown.has_ring());

        shown.screen.press(key::DOWN);
        shown.screen.press_with(&[key::CTRL], key::END);
        assert_eq!(shown.selected(), "0");
        assert_eq!(shown.view.focused_position(), Some(3));
        assert!(shown.has_ring());

        shown.model.replace(shown.entries(&["a", "b"]));
        shown.view.grab_focus();
        assert!(!shown.has_ring());
        shown.screen.press_with(&[key::CTRL], key::END);
        assert_eq!(shown.selected(), "");
        assert!(shown.has_ring());

        // Клацання по порожньому місцю.
        let area = shown.view.area();
        let (x, y) = (area.width() - 20, area.height() - 20);
        shown.screen.click_into(1, &area, x, y);
        assert!(!shown.has_ring());
    }
}

#[gtk::test]
fn the_keyboard_comes_to_the_list_without_scrolling_it() {
    for mode in [DisplayMode::IconView, DisplayMode::ListView] {
        let shown = Shown::many();
        // Клавіатура деінде: вигляд перемкнули кнопкою.
        gtk::prelude::GtkWindowExt::set_focus(&shown.window, None::<&gtk::Widget>);
        shown.view.set_mode(DisplayMode::IconView);
        shown.view.set_mode(mode);
        settle(&shown.window);
        // Один ряд плиток тут видно цілком.
        shown.view.restore_scroll(1960.0);
        assert!(wait_until(|| shown.view.scroll_offset() > 1959.0));
        settle(&shown.window);

        shown.view.grab_focus();
        settle(&shown.window);
        assert!(has_keyboard(&shown.view));
        assert!((shown.view.scroll_offset() - 1960.0).abs() < 1.0);
    }
}

#[gtk::test]
fn an_empty_list_keeps_the_keyboard() {
    let shown = Shown::new(&["a", "b"]);
    let files = shown.entries(&["a", "b"]);
    // Перша кнопка вікна: їй GTK віддає клавіатуру, яку нікому тримати.
    let button = gtk::Button::with_label("Back");
    shown.window.set_child(None::<&gtk::Widget>);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
    content.append(&button);
    content.append(&shown.view);
    shown.window.set_child(Some(&content));
    shown.view.grab_focus();
    // Порожня модель на місці іншої: так починається пошук.
    let results = FileModel::default();
    shown.view.set_model(&results);
    settle(&shown.window);
    for pressed in [key::DOWN, key::RIGHT, key::END] {
        shown.screen.press(pressed);
        assert!(has_keyboard(&shown.view));
    }

    // Знайдене з'являється вже після того, як список дістав клавіатуру.
    results.append(files);
    assert!(!shown.has_ring());
    shown.screen.press(key::DOWN);
    assert_eq!(results.selected_positions().minimum(), 0);

    results.remove(|_| true);
    shown.view.grab_focus();
    shown.screen.press(key::TAB);
    assert!(button.has_focus());
}

#[gtk::test]
fn the_keyboard_comes_back_to_the_selected_file() {
    let shown = Shown::new(&["a", "b", "c"]);
    shown.model.select_item(1, true);
    let results = FileModel::default();
    shown.view.set_model(&results);
    shown.view.set_model(&shown.model);
    settle(&shown.window);
    assert_eq!(shown.view.focused_position(), Some(1));
}

#[gtk::test]
fn a_file_has_no_hint() {
    let shown = Shown::new(&["a", "folder/"]);
    for mode in [DisplayMode::ListView, DisplayMode::IconView] {
        shown.view.set_mode(mode);
        settle(&shown.window);
        assert!(shown.cells().iter().all(|cell| !cell.has_tooltip()));
    }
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
    // Виділення не зсуває сітку вбік.
    shown.view.select_only(1);
    for (size, picture) in IconSize::ALL.into_iter().zip([75, 100, 125, 150, 175, 200]) {
        shown.view.set_icon_size(size);
        settle(&shown.window);
        #[allow(clippy::cast_precision_loss)]
        let tile = (picture + 16) as f32;
        let places: Vec<_> = (0..2)
            .map(|position| shown.cell(position).compute_bounds(&shown.view).unwrap())
            .map(|bounds| (bounds.x(), bounds.width()))
            .collect();
        assert_eq!(places, [(12.0, tile), (12.0 + tile + 8.0, tile)]);
        for cell in shown.cells().into_iter().filter(WidgetExt::is_mapped) {
            let tile = cell.downcast::<FileTile>().unwrap();
            assert_eq!(tile.picture().width(), picture);
            let icon = tile.picture().paintable().unwrap();
            assert_eq!(icon.intrinsic_width(), picture);
        }
    }
}

#[gtk::test]
fn another_size_keeps_the_thumbnail_and_the_icon_found_by_the_contents() {
    let shown = Shown::new(&["photo.jpg", "notes"]);
    shown.view.set_mode(DisplayMode::IconView);
    settle(&shown.window);
    let picture = |position| {
        let tile = shown.cell(position).downcast::<FileTile>().unwrap();
        tile.picture().clone()
    };
    let looks_unknown = || {
        let picture = picture(1);
        picture.paintable() == Some(shown.pictures.named("cv-file", picture.side()))
    };
    // Усередині не зображення, тож замість мініатюри прийде значок.
    assert!(wait_until(
        || !looks_unknown() && picture(0).paintable().is_some()
    ));
    let thumbnail = gtk::gdk::MemoryTexture::new(
        2,
        1,
        gtk::gdk::MemoryFormat::R8g8b8,
        &gtk::glib::Bytes::from_static(&[0; 6]),
        6,
    );
    picture(0).set_paintable(Some(thumbnail.clone().upcast()));

    shown.view.set_icon_size(IconSize::ExtraSmall);
    assert_eq!(picture(0).paintable(), Some(thumbnail.upcast()));
    assert!(!looks_unknown());
}

/// Файли, яких видно хоча б частину.
fn on_screen(shown: &Shown) -> BTreeSet<u32> {
    let area = shown.view.area();
    let frame = area.compute_bounds(&area).unwrap();
    let cells = shown.cells().into_iter().filter(WidgetExt::is_mapped);
    cells
        .filter(|cell| {
            let bounds = cell.compute_bounds(&area).unwrap();
            frame.intersection(&bounds).is_some()
        })
        .map(|cell| {
            let name = text_of(&cell, "name");
            name.strip_suffix(".txt").unwrap().parse().unwrap()
        })
        .collect()
}

#[gtk::test]
fn another_size_keeps_the_place_and_the_selection() {
    // Виділений файл на екрані й далеко від нього.
    for (selected, scroll) in [(301, None), (0, Some(30_000.0))] {
        let shown = Shown::many();
        shown.view.set_mode(DisplayMode::IconView);
        shown.view.select_only(selected);
        settle(&shown.window);
        if let Some(scroll) = scroll {
            shown.view.restore_scroll(scroll);
            assert!(wait_until(|| shown.view.scroll_offset() >= scroll));
            settle(&shown.window);
        }
        for size in [
            IconSize::ExtraLarge,
            IconSize::Small,
            IconSize::ExtraSmall,
            IconSize::Largest,
        ] {
            let before = on_screen(&shown);
            shown.view.set_icon_size(size);
            settle(&shown.window);
            let after = on_screen(&shown);
            // Ряди стали іншої довжини, тож скраю файли трохи не ті.
            let kept = after.intersection(&before).count();
            assert!(
                2 * kept > before.len().min(after.len()),
                "{size:?}: було {before:?}, стало {after:?}"
            );
            assert_eq!(shown.selected(), selected.to_string());
        }
    }
}

#[gtk::test]
fn only_the_wheel_with_ctrl_over_tiles_asks_for_another_size() {
    let shown = Shown::many();
    let asked = Rc::new(RefCell::new(Vec::new()));
    shown.view.connect_zoom({
        let asked = Rc::clone(&asked);
        move |_, is_in| asked.borrow_mut().push(is_in)
    });
    let area = shown.view.area();
    // Рядки мають один розмір: їх Ctrl лише прокручує.
    shown.screen.turn_wheel(&[key::CTRL], &area, 1);
    assert!(wait_until(|| shown.view.scroll_offset() > 0.0));

    shown.view.set_mode(DisplayMode::IconView);
    settle(&shown.window);
    shown.screen.turn_wheel(&[key::CTRL], &area, 2);
    shown.screen.turn_wheel(&[key::CTRL], &area, -1);
    assert!(shown.view.scroll_offset() <= 0.0);

    shown.screen.turn_wheel(&[], &area, 1);
    assert!(wait_until(|| shown.view.scroll_offset() > 0.0));
    assert_eq!(asked.take(), [false, false, true]);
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
    let cell = shown.cell(0);
    assert_eq!(text_of(&cell, "name"), "photo {#sea}.jpg");
    shown.view.set_with_tags(false);
    assert_eq!(text_of(&cell, "name"), "photo.jpg");
}
