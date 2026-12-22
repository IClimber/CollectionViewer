//! Головне вікно як файловий менеджер: справжня тека, миша й клавіатура.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use cv_app::files::FileView;
use cv_app::widgets::entry::{FileRow, FileTile};
use cv_app::widgets::{Choice, Picture, SearchChip, StatusBar, TextField};
use cv_app::window::{MainWindow, Startup};
use cv_core::settings::{DisplayMode, PlatformDefaults, Settings, SortBy};
use gtk::gio::prelude::*;
use gtk::prelude::*;

use crate::screen::{
    Screen, button, descendants, dialog_of, find, has_tooltip, key, pause, settle, wait_until,
    with_class, with_tooltip,
};

/// Вікно, відкрите в тимчасовій теці.
struct Shown {
    screen: Rc<Screen>,
    window: MainWindow,
    folder: tempfile::TempDir,
    /// Тека з файлом налаштувань.
    own: tempfile::TempDir,
}

/// Поле вводу вікна за порядком згори вниз.
#[derive(Clone, Copy)]
enum Field {
    Path = 0,
    Search = 1,
    NewName = 2,
}

fn settings() -> Settings {
    let platform = PlatformDefaults {
        new_directory_name: "New Folder".to_owned(),
        notepad_app: String::new(),
        notepad_app_args: String::new(),
        terminal: String::new(),
        terminal_args: String::new(),
    };
    Settings {
        // Оновлює лише те, про що каже тест.
        automatic_refresh: false,
        show_special_folders: false,
        ..Settings::defaults(&platform)
    }
}

impl Shown {
    /// Назви з `/` у кінці — теки.
    fn new(names: &[&str]) -> Self {
        Self::with(names, settings())
    }

    fn with(names: &[&str], settings: Settings) -> Self {
        let (folder, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in names {
            create(folder.path(), name);
        }
        let screen = Screen::get();
        let window = MainWindow::new(Startup {
            settings,
            settings_file: Some(own.path().join("settings.json")),
        })
        .unwrap();
        let shown = Self {
            screen,
            window,
            folder,
            own,
        };
        shown.window.start(&shown.path(""));
        shown.screen.present(shown.window.upcast_ref());
        shown.wait_folder("");
        shown
    }

    /// Шлях у теці тесту; порожня назва — сама тека.
    fn path(&self, name: &str) -> String {
        let root = self.folder.path().to_str().unwrap();
        if name.is_empty() {
            root.to_owned()
        } else {
            format!("{root}/{name}")
        }
    }

    fn exists(&self, name: &str) -> bool {
        Path::new(&self.path(name)).exists()
    }

    /// Чекає, доки вікно покаже цю теку.
    fn wait_folder(&self, name: &str) {
        let path = self.path(name);
        assert!(
            wait_until(|| self.window.directory() == path && !self.window.is_searching()),
            "тека не відкрилася: {path}, а відкрито {}",
            self.window.directory()
        );
        settle(&self.window);
    }

    /// Назви на екрані через пробіл.
    fn names(&self) -> String {
        let files = self.window.shown_files();
        (0..files.n_items())
            .filter_map(|position| files.entry(position))
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn wait_names(&self, names: &str) {
        assert!(
            wait_until(|| self.names() == names),
            "очікувалося «{names}», а є «{}»",
            self.names()
        );
        settle(&self.window);
    }

    fn selected(&self) -> String {
        self.window
            .shown_files()
            .selected_entries()
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn wait_selected(&self, names: &str) {
        assert!(
            wait_until(|| self.selected() == names),
            "очікувалося виділеним «{names}», а є «{}»",
            self.selected()
        );
        settle(&self.window);
    }

    fn view(&self) -> FileView {
        find(&self.window)
    }

    fn cell(&self, name: &str) -> gtk::Widget {
        settle(&self.window);
        descendants(self.view().upcast_ref())
            .into_iter()
            .filter(|widget| widget.is::<FileRow>() || widget.is::<FileTile>())
            .find(|cell| cell.tooltip_text().is_some_and(|tip| tip == name))
            .unwrap()
    }

    fn click(&self, held: &[u32], name: &str) {
        self.screen.click_with(held, 1, &self.cell(name));
    }

    fn open(&self, name: &str) {
        self.screen.click_times(&self.cell(name), 2);
    }

    fn field(&self, field: Field) -> TextField {
        descendants(self.window.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast().ok())
            .nth(field as usize)
            .unwrap()
    }

    fn type_into(&self, field: Field, text: &str) {
        let field = self.field(field);
        self.screen.click(&field);
        field.set_text(text);
        self.screen.press(key::ENTER);
    }

    fn search(&self, text: &str) {
        self.type_into(Field::Search, text);
        assert!(wait_until(
            || self.field(Field::Path).text() == "Searching finished"
        ));
        settle(&self.window);
    }

    /// Написи рядка стану: скільки, що виділено, де.
    fn status(&self) -> String {
        settle(&self.window);
        let bar: StatusBar = find(&self.window);
        descendants(bar.upcast_ref())
            .into_iter()
            .filter(|widget| widget.parent().as_ref() == Some(bar.upcast_ref()))
            .filter_map(|widget| widget.downcast::<gtk::Label>().ok())
            .filter(gtk::Label::is_visible)
            .map(|label| label.label().to_string())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    fn wait_status(&self, text: &str) {
        assert!(
            wait_until(|| self.status() == text),
            "очікувалося «{text}», а є «{}»",
            self.status()
        );
    }

    fn command(&self, name: &str) {
        settle(&self.window);
        let action = self.window.lookup_action(name).unwrap();
        assert!(action.is_enabled(), "команда {name} недоступна");
        action.activate(None);
    }

    fn is_enabled(&self, name: &str) -> bool {
        settle(&self.window);
        self.window.lookup_action(name).unwrap().is_enabled()
    }

    /// Відкритий діалог.
    fn dialog(&self) -> gtk::Window {
        assert!(wait_until(|| self.find_dialog().is_some()), "діалогу немає");
        let dialog = self.find_dialog().unwrap();
        self.screen.focus(&dialog);
        dialog
    }

    fn find_dialog(&self) -> Option<gtk::Window> {
        dialog_of(&self.window)
    }

    /// Натискає кнопку діалогу й чекає, доки він закриється.
    fn answer(&self, text: &str) {
        self.screen.click(&button(&self.dialog(), text));
        assert!(wait_until(|| self.find_dialog().is_none()));
        self.screen.focus(self.window.upcast_ref());
    }

    fn dialog_text(&self) -> String {
        let label: gtk::Label = find(&self.dialog());
        label.label().into()
    }

    /// Скільки разів змінюються рядки списку, доки йде `action` і ще трохи після.
    fn changes_during(&self, action: impl FnOnce()) -> u32 {
        let changes = Rc::new(Cell::new(0));
        let files = self.window.shown_files();
        let handler = files.connect_items_changed({
            let changes = Rc::clone(&changes);
            move |_, _, _, _| changes.set(changes.get() + 1)
        });
        action();
        pause(Duration::from_millis(200));
        files.disconnect(handler);
        changes.get()
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.window.close();
    }
}

fn create(root: &Path, name: &str) {
    let path = root.join(name);
    if name.ends_with('/') {
        fs::create_dir_all(path).unwrap();
    } else {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
}

#[gtk::test]
fn folders_open_by_double_click_and_history_goes_both_ways() {
    let shown = Shown::new(&["a.txt", "dir/inner.txt", "dir/sub/"]);
    assert_eq!(shown.names(), "dir a.txt");

    shown.open("dir");
    shown.wait_folder("dir");
    assert_eq!(shown.names(), "sub inner.txt");
    assert_eq!(shown.selected(), "");
    assert_eq!(shown.field(Field::Path).text(), shown.path("dir"));

    // Назад — до теки, у якій виділено ту, звідки прийшли.
    shown.screen.press_with(&[key::ALT], key::LEFT);
    shown.wait_folder("");
    shown.wait_selected("dir");
    shown.screen.press_with(&[key::ALT], key::RIGHT);
    shown.wait_folder("dir");
    shown.screen.press(key::BACKSPACE);
    shown.wait_folder("");
    shown.wait_selected("dir");
}

#[gtk::test]
fn a_double_click_on_empty_space_opens_nothing() {
    let shown = Shown::new(&["dir/"]);
    shown.click(&[], "dir");
    let view = shown.view();
    for _ in 0..2 {
        shown
            .screen
            .point_into(&view, view.width() / 2, view.height() - 20);
        shown.screen.button_down(1);
        shown.screen.button_up(1);
    }
    pause(Duration::from_millis(100));
    assert_eq!(shown.window.directory(), shown.path(""));
    assert_eq!(shown.selected(), "");
}

#[gtk::test]
fn another_folder_opens_without_the_names_selected_in_the_previous_one() {
    let shown = Shown::new(&["same.txt", "dir/same.txt"]);
    shown.window.shown_files().select_all();
    shown.type_into(Field::Path, &shown.path("dir"));
    shown.wait_folder("dir");
    assert_eq!(shown.selected(), "");
}

#[gtk::test]
fn a_typed_path_is_opened_and_a_wrong_one_is_explained() {
    let shown = Shown::new(&["dir/"]);
    shown.type_into(Field::Path, "dir/");
    shown.wait_folder("dir");

    shown.type_into(Field::Path, "/no/such/place");
    assert_eq!(
        shown.dialog_text(),
        "Location \"/no/such/place\" does not exist."
    );
    shown.answer("OK");
    assert_eq!(shown.window.directory(), shown.path("dir"));

    // Недописане зникає, коли клавіатура йде деінде.
    shown.screen.click(&shown.field(Field::Path));
    shown.screen.type_text("abc");
    shown.screen.press(key::ESCAPE);
    assert_eq!(shown.field(Field::Path).text(), shown.path("dir"));
}

#[gtk::test]
fn a_path_being_typed_stays_until_the_keyboard_leaves_it() {
    let shown = Shown::with(
        &["a.txt"],
        Settings {
            automatic_refresh: true,
            automatic_refresh_interval: 100,
            ..settings()
        },
    );
    let path = shown.field(Field::Path);
    shown.screen.click(&path);
    path.set_text("typed");
    create(shown.folder.path(), "b.txt");
    shown.wait_names("a.txt b.txt");
    assert_eq!(path.text(), "typed", "оновлення теки");

    let other = gtk::Window::new();
    other.present();
    shown.screen.focus(&other);
    shown.screen.focus(shown.window.upcast_ref());
    assert_eq!(path.text(), "typed", "інше вікно");
    other.destroy();

    shown.screen.click_with(&[], 3, &path);
    assert!(wait_until(|| find_popover(&shown.window).is_some()));
    assert_eq!(path.text(), "typed", "меню поля");
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| find_popover(&shown.window).is_none()));

    shown.click(&[], "a.txt");
    assert_eq!(path.text(), shown.path(""));
}

#[gtk::test]
fn a_new_name_stays_while_its_menu_is_open() {
    let shown = Shown::new(&["a.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    let name = shown.field(Field::NewName);
    shown.screen.click_with(&[], 3, &name);
    assert!(wait_until(|| find_popover(&shown.window).is_some()));
    assert!(name.is_mapped());
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| find_popover(&shown.window).is_none()));
    shown.click(&[], "a.txt");
    assert!(!name.is_mapped());
}

#[gtk::test]
fn a_finished_operation_does_not_stop_opening_another_folder() {
    let shown = Shown::new(&["a.txt", "big/"]);
    for index in 0..50_000 {
        fs::File::create(shown.path(&format!("big/{index}"))).unwrap();
    }
    shown.click(&[], "a.txt");
    settle(&shown.window);
    shown.window.sort_by(SortBy::Size);
    shown.wait_names("big a.txt");
    let opening = gtk::glib::spawn_future_local({
        let (window, big) = (shown.window.clone(), shown.path("big"));
        async move { window.open_directory(&big).await }
    });
    let shortcut = shown.window.lookup_action("create-shortcut").unwrap();
    shortcut.activate(None);
    let is_opened = gtk::glib::MainContext::default().block_on(opening);
    assert!(is_opened.unwrap());
    shown.wait_folder("big");
    assert!(shown.exists("a - link.txt"));
}

#[gtk::test]
fn removed_folders_leave_the_history() {
    let shown = Shown::new(&["a/", "b/"]);
    for name in ["a", "b"] {
        shown.type_into(Field::Path, &shown.path(name));
        shown.wait_folder(name);
    }
    fs::remove_dir(shown.path("a")).unwrap();
    shown.command("go-back");
    shown.wait_folder("");
    assert!(!shown.is_enabled("go-back"));
    shown.command("go-forward");
    shown.wait_folder("b");
}

#[gtk::test]
fn reloading_changes_only_what_changed_and_keeps_the_selection() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.txt"]);
    shown.click(&[], "b.txt");
    create(shown.folder.path(), "aa.txt");
    let changes = shown.changes_during(|| shown.screen.press(key::F5));
    assert_eq!(shown.names(), "a.txt aa.txt b.txt c.txt");
    assert_eq!(changes, 1);
    assert_eq!(shown.selected(), "b.txt");
}

#[gtk::test]
fn selecting_everything_updates_the_status_bar_once() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.txt", "dir/"]);
    shown.wait_status("4 items");
    let bar: StatusBar = find(&shown.window);
    let selection: gtk::Label = descendants(bar.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast().ok())
        .nth(1)
        .unwrap();
    let updates = Rc::new(Cell::new(0));
    selection.connect_label_notify({
        let updates = Rc::clone(&updates);
        move |_| updates.set(updates.get() + 1)
    });
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.wait_status("4 items | 4 items selected");
    assert_eq!(updates.get(), 1);

    shown.command("invert-selection");
    shown.wait_status("4 items");
    shown.click(&[], "a.txt");
    shown.click(&[key::CTRL], "b.txt");
    shown.wait_status("4 items | 2 items selected · 10 B");
    shown.command("invert-selection");
    assert_eq!(shown.selected(), "dir c.txt");
}

#[gtk::test]
fn the_view_switch_shows_the_setting_and_changes_it() {
    let shown = Shown::with(
        &["a.txt"],
        Settings {
            display_mode: DisplayMode::IconView,
            ..settings()
        },
    );
    let switch: Choice = find(&shown.window);
    assert_eq!(switch.selected(), 1);
    assert!(shown.cell("a.txt").is::<FileTile>());

    shown.screen.click(&switch.buttons()[0]);
    assert!(shown.cell("a.txt").is::<FileRow>());
    assert_eq!(shown.window.settings().display_mode, DisplayMode::ListView);
}

#[gtk::test]
fn choosing_the_same_order_again_reverses_it() {
    let shown = Shown::new(&["a.txt", "b.jpg", "c.txt"]);
    shown.window.sort_by(SortBy::Name);
    shown.wait_names("c.txt b.jpg a.txt");
    shown.window.sort_by(SortBy::Type);
    shown.wait_names("b.jpg a.txt c.txt");
    assert!(!shown.window.settings().sort_reversed);
}

#[gtk::test]
fn letters_find_a_file_wherever_the_keyboard_is() {
    let shown = Shown::new(&["alpha.txt", "beta one.txt", "beta two.txt"]);
    let path = shown.field(Field::Path);
    // На кнопці: пробіл серед назви її не натискає.
    let reload = descendants(shown.window.upcast_ref())
        .into_iter()
        .find(|widget| {
            widget
                .tooltip_text()
                .is_some_and(|tip| tip.starts_with("New file"))
        })
        .unwrap();
    reload.grab_focus();
    shown.screen.type_text("beta t");
    assert_eq!(shown.selected(), "beta two.txt");
    pause(Duration::from_millis(1100));
    shown.screen.type_text("a");
    assert_eq!(shown.selected(), "alpha.txt");

    // У полі літери — це текст.
    shown.screen.click(&path);
    shown.screen.type_text("b");
    assert_eq!(shown.selected(), "alpha.txt");
    assert!(shown.find_dialog().is_none());
}

#[gtk::test]
fn search_shows_what_it_found_until_it_is_forgotten() {
    let shown = Shown::new(&["same.txt", "dir/same.txt", "dir/other.txt"]);
    shown.search("SAME");
    assert_eq!(shown.names(), "same.txt same.txt");
    shown.wait_status("2 items");
    let chip: SearchChip = find(&shown.window);
    assert!(chip.is_visible());

    // Де лежить знайдене: один файл, кілька з різних тек.
    shown.screen.press(key::END);
    shown.wait_status(&format!(
        "2 items | 1 item selected · 12 B | {}",
        shown.path("dir/same.txt")
    ));
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.wait_status("2 items | 2 items selected · 20 B");

    // У теці під результатами однойменний файл не виділено.
    shown.screen.press(key::ESCAPE);
    shown.wait_folder("");
    assert_eq!(shown.selected(), "");
    assert_eq!(shown.names(), "dir same.txt");
    assert!(chip.is_visible());

    // Кнопка повертає знайдене з виділенням, а хрестик забуває.
    let results: gtk::Button = find(&chip);
    shown.screen.click(&results);
    assert!(wait_until(|| shown.window.is_searching()));
    assert_eq!(shown.names(), "same.txt same.txt");
    assert!(!shown.is_enabled("new-file"));
    shown.screen.press_with(&[key::ALT], key::LEFT);
    shown.wait_folder("");
    let forget = chip.last_child().unwrap();
    shown.screen.click(&forget);
    assert!(!chip.is_visible());
}

#[gtk::test]
fn found_folders_are_left_when_one_is_opened() {
    let shown = Shown::new(&["a/target/file.txt"]);
    shown.search("target");
    shown.open("target");
    shown.wait_folder("a/target");
    shown.command("go-back");
    shown.wait_folder("");

    shown.window.show_search();
    settle(&shown.window);
    shown.click(&[], "target");
    shown.command("open-location");
    shown.wait_folder("a");
    shown.wait_selected("target");
}

#[gtk::test]
fn nothing_found_and_an_empty_folder_are_told() {
    let shown = Shown::new(&["dir/"]);
    let message = || {
        descendants(shown.view().upcast_ref())
            .into_iter()
            .find(|widget| widget.has_css_class("info"))
            .filter(gtk::prelude::WidgetExt::is_visible)
            .and_downcast::<gtk::Label>()
            .map(|label| label.label().to_string())
    };
    assert_eq!(message(), None);
    shown.search("absent");
    assert_eq!(message().as_deref(), Some("No items match your query"));
    shown.screen.press(key::ESCAPE);
    shown.wait_folder("");
    assert_eq!(message(), None);
    shown.open("dir");
    shown.wait_folder("dir");
    assert_eq!(message().as_deref(), Some("This directory is empty."));
}

#[gtk::test]
fn the_search_chip_moves_nothing_and_leaves_room_for_the_buttons() {
    let shown = Shown::new(&["a.txt"]);
    let place = |widget: &gtk::Widget| {
        let bounds = widget.compute_bounds(&shown.window).unwrap();
        (bounds.x(), bounds.y(), bounds.width())
    };
    let before = place(shown.view().upcast_ref());
    shown.search(&"a very long query ".repeat(20));
    let chip: SearchChip = find(&shown.window);
    assert_eq!(place(shown.view().upcast_ref()), before);
    let more = with_tooltip(&shown.window, "More");
    let (left, _, width) = place(&more);
    #[allow(clippy::cast_precision_loss)]
    let window_width = shown.window.width() as f32;
    assert!(left + width <= window_width);
    let (chip_left, _, chip_width) = place(chip.upcast_ref());
    assert!(chip_left > 0.0 && chip_left + chip_width < left);
}

#[gtk::test]
fn new_entries_are_named_first_and_selected_after() {
    let shown = Shown::new(&["New Folder/"]);
    shown
        .screen
        .press_with(&[key::CTRL, key::SHIFT], u32::from('n'));
    let input: gtk::Text = find(&shown.dialog());
    assert_eq!(input.text(), "New Folder (1)");
    shown.screen.type_text("Photos");
    shown.answer("Create");
    shown.wait_names("New Folder Photos");
    shown.wait_selected("Photos");

    shown.command("new-file");
    shown.dialog();
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| shown.find_dialog().is_none()));
    assert!(!shown.exists("New File"));

    shown.screen.focus(shown.window.upcast_ref());
    shown.command("undo");
    shown.wait_names("New Folder");
    shown.command("redo");
    shown.wait_names("New Folder Photos");
}

#[gtk::test]
fn one_file_is_renamed_by_its_whole_name_and_several_by_a_pattern() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.jpg", "dir/"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    let input = shown.field(Field::NewName).input().clone();
    assert_eq!(input.text(), "a.txt");
    assert_eq!(input.selection_bounds(), Some((0, 1)));
    shown.screen.type_text("z");
    shown.screen.press(key::ENTER);
    shown.wait_names("dir b.txt c.jpg z.txt");
    shown.wait_selected("z.txt");

    shown.click(&[key::CTRL], "b.txt");
    shown.screen.press(key::F2);
    shown.screen.type_text("same");
    shown.screen.press(key::ENTER);
    assert!(wait_until(|| shown.selected().matches("same").count() == 2));
    assert!(shown.exists("c.jpg"));

    // Теку й файл разом не перейменувати.
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.screen.press(key::F2);
    shown.screen.press(key::ENTER);
    assert_eq!(
        shown.dialog_text(),
        "Selected entries are not of the same type."
    );
    shown.answer("OK");

    // Escape лишає все, як було.
    shown.click(&[], "c.jpg");
    shown.screen.press(key::F2);
    shown.screen.type_text("other");
    shown.screen.press(key::ESCAPE);
    assert!(!shown.field(Field::NewName).is_visible() || !shown.field(Field::NewName).is_mapped());
    assert!(shown.exists("c.jpg"));
}

#[gtk::test]
fn a_failed_rename_keeps_the_selection() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    shown.field(Field::NewName).set_text("b.txt");
    shown.screen.press(key::ENTER);
    shown.dialog();
    shown.answer("OK");
    assert_eq!(shown.selected(), "a.txt");
}

#[gtk::test]
fn deleting_asks_first_and_cleans_the_search_results() {
    let shown = Shown::new(&["one.txt", "dir/one.txt", "keep.txt"]);
    shown.search("one");
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.screen.press_with(&[key::SHIFT], key::DELETE);
    assert_eq!(
        shown.dialog_text(),
        "Are you sure you want to permanently delete 2 items?"
    );
    shown.answer("No");
    assert!(shown.exists("one.txt"));

    shown.screen.press_with(&[key::SHIFT], key::DELETE);
    shown.answer("Yes");
    shown.wait_names("");
    assert!(!shown.exists("one.txt") && !shown.exists("dir/one.txt"));
    shown.command("close-search");
    shown.wait_folder("");
    shown.wait_names("dir keep.txt");
}

#[gtk::test]
fn copied_and_cut_files_are_pasted() {
    let shown = Shown::new(&["a.txt", "dir/a.txt", "dir/old.txt", "empty/"]);
    shown.click(&[], "a.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('c'));
    shown.type_into(Field::Path, &shown.path("dir"));
    shown.wait_folder("dir");
    assert!(shown.is_enabled("paste-as-link"));
    shown.screen.press_with(&[key::CTRL], u32::from('v'));
    assert_eq!(shown.dialog_text(), "“a.txt” already exists in “dir”.");
    shown.answer("Keep both");
    assert!(wait_until(|| shown.names().split(' ').count() > 2));
    assert_eq!(
        fs::read_to_string(shown.path("dir/a.txt")).unwrap(),
        "dir/a.txt"
    );

    shown.click(&[], "old.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('x'));
    pause(Duration::from_millis(100));
    assert!(!shown.is_enabled("paste-as-link"));
    shown.type_into(Field::Path, &shown.path("empty"));
    shown.wait_folder("empty");
    shown.screen.press_with(&[key::CTRL], u32::from('v'));
    shown.wait_names("old.txt");
    assert!(!shown.exists("dir/old.txt"));

    // Вирізане вставляється один раз.
    shown.screen.press_with(&[key::CTRL], u32::from('v'));
    assert_eq!(shown.dialog_text(), "Clipboard is empty.");
    shown.answer("OK");
}

#[gtk::test]
fn what_was_copied_during_a_paste_stays_in_the_clipboard() {
    let shown = Shown::new(&["a.txt", "dir/a.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('x'));
    shown.open("dir");
    shown.wait_folder("dir");
    shown.screen.press_with(&[key::CTRL], u32::from('v'));
    shown.dialog();
    shown.window.clipboard().set_text("later");
    shown.answer("Keep both");
    assert!(wait_until(|| !shown.exists("a.txt")));
    settle(&shown.window);
    let text = shown.window.clipboard().read_text_future();
    let text = gtk::glib::MainContext::default().block_on(text);
    assert_eq!(text.unwrap().as_deref(), Some("later"));
}

#[gtk::test]
fn closing_the_window_leaves_no_unfinished_copy() {
    const SIZE: u64 = 512 << 20;
    let shown = Shown::new(&["dir/"]);
    let source = fs::File::create(shown.path("a.bin")).unwrap();
    source.set_len(SIZE).unwrap();
    shown.wait_names("dir");
    shown.command("reload");
    shown.wait_names("dir a.bin");
    shown.click(&[], "a.bin");
    shown.screen.press_with(&[key::CTRL], u32::from('c'));
    shown.open("dir");
    shown.wait_folder("dir");
    shown.command("paste");
    while !shown.exists("dir/a.bin") {
        pause(Duration::from_millis(1));
    }
    shown.window.close();
    assert!(!shown.exists("dir/a.bin"));
}

#[gtk::test]
fn pasted_text_becomes_a_file_and_copied_files_become_links() {
    let shown = Shown::new(&["a.txt", "dir/"]);
    shown.window.clipboard().set_text("hello");
    shown.command("paste");
    assert!(wait_until(|| shown.names().contains("New Text File")));
    assert_eq!(
        fs::read_to_string(shown.path("New Text File.txt")).unwrap(),
        "hello"
    );

    shown.click(&[], "a.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('c'));
    shown.open("dir");
    shown.wait_folder("dir");
    shown
        .screen
        .press_with(&[key::CTRL, key::SHIFT], u32::from('v'));
    shown.wait_names("a.txt");
    assert_eq!(
        fs::read_link(shown.path("dir/a.txt")).unwrap().to_str(),
        Some(shown.path("a.txt").as_str())
    );
}

#[gtk::test]
fn replacing_a_file_shows_the_new_one() {
    let shown = Shown::new(&["a.txt", "dir/a.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('c'));
    shown.open("dir");
    shown.wait_folder("dir");
    let bound = shown.cell("a.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('v'));
    shown.answer("Replace");
    assert!(wait_until(|| fs::read_to_string(shown.path("dir/a.txt"))
        .unwrap()
        == "a.txt"));
    shown.wait_names("a.txt");
    drop(bound);
}

#[gtk::test]
fn archives_are_packed_and_unpacked_here() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.command("archive");
    shown.wait_names("a.txt Archive.zip b.txt");
    fs::remove_file(shown.path("a.txt")).unwrap();

    shown.click(&[], "Archive.zip");
    shown.command("extract");
    assert!(wait_until(|| shown.names().starts_with("Archive ")));
    assert!(shown.exists("Archive/a.txt"));
    shown.click(&[], "b.txt");
    assert!(!shown.is_enabled("extract"));
}

#[gtk::test]
fn the_folder_refreshes_itself() {
    let shown = Shown::with(
        &["a.txt"],
        Settings {
            automatic_refresh: true,
            automatic_refresh_interval: 100,
            ..settings()
        },
    );
    create(shown.folder.path(), "b.txt");
    shown.wait_names("a.txt b.txt");
    fs::remove_file(shown.path("a.txt")).unwrap();
    shown.wait_names("b.txt");
}

#[gtk::test]
fn a_folder_that_became_unreadable_refreshes_without_a_word() {
    let shown = Shown::with(
        &["dir/a.txt"],
        Settings {
            automatic_refresh: true,
            automatic_refresh_interval: 100,
            ..settings()
        },
    );
    shown.open("dir");
    shown.wait_folder("dir");
    create(&shown.folder.path().join("dir"), "b.txt");
    let directory = shown.path("dir");
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o300)).unwrap();
    pause(Duration::from_millis(500));
    let is_silent = shown.find_dialog().is_none();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(is_silent);
    create(&shown.folder.path().join("dir"), "c.txt");
    shown.wait_names("a.txt b.txt c.txt");
}

#[gtk::test]
fn pinned_folders_open_move_and_are_saved() {
    let shown = Shown::new(&["one/", "two/file.txt"]);
    for name in ["one", "two"] {
        shown.click(&[], name);
        shown.command("add-to-quick-access");
    }
    let pinned = || shown.window.settings().quick_access.clone();
    assert_eq!(pinned(), [shown.path("one"), shown.path("two")]);
    let two = shown.path("two");
    assert!(wait_until(|| has_tooltip(&shown.window, &two)));
    shown.screen.click(&with_tooltip(&shown.window, &two));
    shown.wait_folder("two");
    assert!(
        with_tooltip(&shown.window, &two)
            .state_flags()
            .contains(gtk::StateFlags::SELECTED)
    );

    let action = shown.window.lookup_action("place-up").unwrap();
    action.activate(Some(&1_u32.to_variant()));
    assert_eq!(pinned(), [shown.path("two"), shown.path("one")]);
    let action = shown.window.lookup_action("place-remove").unwrap();
    action.activate(Some(&0_u32.to_variant()));
    assert_eq!(pinned(), [shown.path("one")]);

    shown.window.close();
    let file = shown.own.path().join("settings.json");
    assert!(fs::read_to_string(file).unwrap().contains("/one"));
}

#[gtk::test]
fn commands_follow_the_selection() {
    let shown = Shown::new(&["a.txt"]);
    for command in ["copy", "cut", "rename", "trash", "delete", "archive"] {
        assert!(!shown.is_enabled(command), "{command}");
    }
    shown.click(&[], "a.txt");
    settle(&shown.window);
    for command in ["copy", "cut", "rename", "trash", "delete", "archive"] {
        assert!(shown.is_enabled(command), "{command}");
    }
    assert!(!shown.is_enabled("close-search"));
    assert!(!shown.is_enabled("open-location"));
}

#[gtk::test]
fn a_context_menu_offers_what_suits_the_place() {
    let shown = Shown::new(&["a.txt", "photos.zip"]);
    let menu = || {
        assert!(wait_until(|| find_popover(&shown.window).is_some()));
        let popover = find_popover(&shown.window).unwrap();
        settle(&shown.window);
        let texts: Vec<_> = descendants(popover.upcast_ref())
            .into_iter()
            .filter(|widget| widget.css_name() == "modelbutton")
            .filter_map(|button| {
                descendants(&button)
                    .into_iter()
                    .find_map(|widget| widget.downcast::<gtk::Label>().ok())
            })
            .map(|label| label.label().to_string())
            .collect();
        popover.popdown();
        assert!(wait_until(|| find_popover(&shown.window).is_none()));
        texts.join(", ")
    };
    shown.screen.click_with(&[], 3, &shown.cell("photos.zip"));
    let texts = menu();
    assert!(
        texts.starts_with("Open, Open in Notepad, Add to quick access, Archive, Extract archive")
    );
    assert!(texts.ends_with("Properties"));

    let view = shown.view();
    shown
        .screen
        .point_into(&view, view.width() / 2, view.height() - 20);
    shown.screen.button_down(3);
    shown.screen.button_up(3);
    assert_eq!(
        menu(),
        "Add to quick access, Copy path, Paste here, Paste as link"
    );
}

fn find_popover(window: &MainWindow) -> Option<gtk::Popover> {
    descendants(window.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Popover>().ok())
        .find(gtk::Popover::is_visible)
}

/// Тягне лівою кнопкою файл на віджет.
fn drag(shown: &Shown, held: &[u32], from: &gtk::Widget, to: &gtk::Widget) {
    drag_with(shown, 1, held, from, || shown.screen.point_at(to));
}

/// Тягне файл цією кнопкою туди, куди веде `point`.
fn drag_with(shown: &Shown, button: u8, held: &[u32], from: &gtk::Widget, point: impl Fn()) {
    shown.screen.point_at(from);
    shown.screen.button_down(button);
    shown.screen.key_down(held);
    // Перетягування починається, коли вказівник відійшов.
    shown
        .screen
        .point_into(from, from.width() / 2 + 30, from.height() / 2 + 5);
    for _ in 0..4 {
        point();
        pause(Duration::from_millis(50));
    }
    shown.screen.button_up(button);
    shown.screen.key_up(held);
}

#[gtk::test]
fn dragged_files_move_and_with_ctrl_are_copied() {
    let shown = Shown::new(&["a.txt", "b.txt", "dir/"]);
    drag(&shown, &[], &shown.cell("a.txt"), &shown.cell("dir"));
    shown.wait_names("dir b.txt");
    assert!(shown.exists("dir/a.txt"));

    drag(
        &shown,
        &[key::CTRL],
        &shown.cell("b.txt"),
        &shown.cell("dir"),
    );
    assert!(wait_until(|| shown.exists("dir/b.txt")));
    assert!(shown.exists("b.txt"));
}

#[gtk::test]
fn the_right_button_offers_a_copy_even_in_the_same_folder() {
    let shown = Shown::new(&["a.txt"]);
    let view = shown.view();
    drag_with(&shown, 3, &[], &shown.cell("a.txt"), || {
        shown
            .screen
            .point_into(&view, view.width() / 2, view.height() - 20);
    });
    assert!(wait_until(|| find_popover(&shown.window).is_some()));
    let copy = descendants(find_popover(&shown.window).unwrap().upcast_ref())
        .into_iter()
        .find(|widget| widget.css_name() == "modelbutton")
        .unwrap();
    shown.screen.click(&copy);
    assert!(wait_until(|| shown.window.shown_files().n_items() == 2));
}

/// Заголовок закріплених: панель щоразу заповнюється наново.
fn quick_access(shown: &Shown) -> gtk::Widget {
    descendants(shown.window.upcast_ref())
        .into_iter()
        .find(|widget| {
            widget
                .downcast_ref::<gtk::Label>()
                .is_some_and(|label| label.label() == "Quick Access")
        })
        .unwrap()
}

#[gtk::test]
fn a_file_dropped_on_the_heading_is_pinned() {
    let shown = Shown::new(&["dir/", "other/found/"]);
    drag(&shown, &[], &shown.cell("dir"), &quick_access(&shown));
    assert!(wait_until(|| {
        shown.window.settings().quick_access == [shown.path("dir")]
    }));

    // Те, що знайшли, закріплюється так само.
    shown.search("found");
    drag(&shown, &[], &shown.cell("found"), &quick_access(&shown));
    assert!(wait_until(|| {
        shown.window.settings().quick_access == [shown.path("dir"), shown.path("other/found")]
    }));
}

#[gtk::test]
fn folders_keep_their_icon_when_their_details_are_read() {
    let mut settings = settings();
    settings.quick_access = vec!["/".to_owned()];
    let shown = Shown::with(&["dir/"], settings);
    let entry = shown.window.shown_files().entry(0).unwrap();
    assert!(wait_until(|| entry.known_details().is_some()));
    settle(&shown.window);
    // Той самий значок, що й у теки на бічній панелі.
    let row: FileRow = find(&shown.window);
    let sidebar = with_class(&shown.window, "place");
    let place: Picture = find(&sidebar);
    assert_eq!(row.picture().paintable(), place.paintable());
}

#[gtk::test]
fn sorting_and_more_stand_at_the_right_edge() {
    let shown = Shown::new(&["a.txt"]);
    let buttons: Vec<gtk::MenuButton> = descendants(shown.window.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast().ok())
        .collect();
    let more = buttons.last().unwrap();
    let bounds = more.compute_bounds(&shown.window).unwrap();
    #[allow(clippy::cast_precision_loss)]
    let width = shown.window.width() as f32;
    assert_eq!(bounds.x() + bounds.width(), width - 12.0);
}
