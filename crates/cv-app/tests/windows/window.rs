//! Головне вікно як файловий менеджер: справжня тека, миша й клавіатура.

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;
use std::rc::Rc;
use std::task::{Context, Waker};
use std::time::Duration;

use cv_app::widgets::entry::{FileRow, FileTile};
use cv_app::widgets::{Choice, Picture, RenameField, SearchChip, StatusBar};
use cv_core::settings::{DisplayMode, IconSize, Settings, SortBy, Theme};
use gtk::gio::prelude::*;
use gtk::prelude::*;
use gtk::{gio, glib};

use crate::collection::paint;
use crate::screen::{
    all, button, choose, descendants, drawn, drawn_lines, find, has_tooltip, key, menu_item,
    menu_items, open_menu, pause, popovers, says, settle, wait_until, with_class, with_tooltip,
};
use crate::shown::{Field, Shown, create, settings};

#[gtk::test]
fn folders_open_by_double_click_and_history_goes_both_ways() {
    let shown = Shown::new(&["a.txt", "dir/inner.txt", "dir/sub/"]);
    assert_eq!(shown.names(), "dir a.txt");

    shown.open("dir");
    shown.wait_folder("dir");
    assert_eq!(shown.names(), "sub inner.txt");
    assert_eq!(shown.selected(), "");
    assert!(shown.path_text().ends_with(" / dir"));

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
fn the_window_asks_for_the_middle_of_the_screen() {
    let shown = Shown::new(&[]);
    let requests = shown
        .screen
        .requests_during(&shown.window, "_NET_MOVERESIZE_WINDOW", || {
            shown.window.present_in_center();
        });
    // Екран 1920x1080, вікно 1200x800. Перше число — прапорці: місце за серединою вікна, є `x`
    // і `y`, просить сама програма.
    assert_eq!(requests, [[0x1305, 360, 140, 0, 0]]);
}

#[gtk::test]
fn a_window_as_large_as_the_screen_leaves_its_place_to_the_window_manager() {
    let shown = Shown::new(&[]);
    shown.window.set_default_size(1920, 1080);
    let requests = shown
        .screen
        .requests_during(&shown.window, "_NET_MOVERESIZE_WINDOW", || {
            shown.window.present_in_center();
        });
    assert!(requests.is_empty(), "{requests:?}");
}

#[gtk::test]
fn a_double_click_on_empty_space_opens_nothing() {
    let shown = Shown::new(&["dir/"]);
    shown.click(&[], "dir");
    let view = shown.view();
    for _ in 0..2 {
        let (x, y) = (view.width() / 2, view.height() - 20);
        shown.screen.click_into(1, &view, x, y);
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

    // Набране лишилося, щоб його виправити.
    let path = shown.path_bar();
    assert!(path.is_editing());
    assert_eq!(path.field().text(), "/no/such/place");
    path.field().set_text(&shown.path(""));
    shown.screen.press(key::ENTER);
    shown.wait_folder("");
    assert!(!path.is_editing());
    assert!(shown.has_keyboard_in_files());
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
    shown.edit_path();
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
    assert!(wait_until(|| shown.find_popover().is_some()));
    assert_eq!(path.text(), "typed", "меню поля");
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| shown.find_popover().is_none()));

    shown.click(&[], "a.txt");
    assert!(!shown.path_bar().is_editing());
    // Наступного разу набирати починають зі шляху теки.
    shown.edit_path();
    assert_eq!(path.text(), shown.path(""));
}

#[gtk::test]
fn a_new_name_stays_while_its_menu_is_open() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    let name = shown.name_field();
    shown.screen.click_with(&[], 3, &name);
    assert!(wait_until(|| shown.find_popover().is_some()));
    assert!(name.is_mapped());
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| shown.find_popover().is_none()));
    // Не на той самий файл: два швидкі натискання відкрили б його.
    shown.click(&[], "b.txt");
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
fn a_folder_that_cannot_be_read_does_not_block_the_way_back() {
    let shown = Shown::new(&["a/", "b/"]);
    for name in ["a", "b"] {
        shown.type_into(Field::Path, &shown.path(name));
        shown.wait_folder(name);
    }
    let access = |mode| {
        fs::set_permissions(shown.path("a"), fs::Permissions::from_mode(mode)).unwrap();
    };
    access(0o000);
    shown.command("go-back");
    shown.dialog();
    shown.answer("OK");
    access(0o755);
    assert_eq!(shown.window.directory(), shown.path("b"));
    shown.command("go-back");
    shown.wait_folder("");
}

#[gtk::test]
fn a_step_back_selects_the_shown_folder_while_another_one_opens() {
    let shown = Shown::new(&["a/b/c/"]);
    for name in ["a", "a/b"] {
        shown.type_into(Field::Path, &shown.path(name));
        shown.wait_folder(name);
    }
    let opening = gtk::glib::spawn_future_local({
        let (window, next) = (shown.window.clone(), shown.path("a/b/c"));
        async move { window.open_directory(&next).await }
    });
    // Відкриття вже почалося, але ще не скінчилося.
    gtk::glib::MainContext::default().iteration(false);
    assert_eq!(shown.window.directory(), shown.path("a/b"));
    shown
        .window
        .lookup_action("go-back")
        .unwrap()
        .activate(None);
    shown.wait_folder("a");
    shown.wait_selected("b");
    drop(opening);
}

#[gtk::test]
fn quick_steps_through_the_history_add_up() {
    let shown = Shown::new(&["a/b/c/"]);
    for name in ["a", "a/b", "a/b/c"] {
        shown.type_into(Field::Path, &shown.path(name));
        shown.wait_folder(name);
    }
    // Кожен наступний крок — доки тека попереднього ще не відкрилася.
    let press = |names: &[&str]| {
        settle(&shown.window);
        for name in names {
            let action = shown.window.lookup_action(name).unwrap();
            assert!(action.is_enabled(), "{name}");
            action.activate(None);
            // Команда починається з наступним обертом циклу.
            gtk::glib::MainContext::default().iteration(false);
        }
    };
    press(&["go-back", "go-back"]);
    shown.wait_folder("a");
    shown.wait_selected("b");
    press(&["go-forward", "go-forward"]);
    shown.wait_folder("a/b/c");
    press(&["go-back", "go-back", "go-forward"]);
    shown.wait_folder("a/b");
    press(&["go-back", "go-forward"]);
    pause(Duration::from_millis(200));
    shown.wait_folder("a/b");

    // Далі нема куди вже тоді, коли перша тека ще відкривається.
    press(&["go-back", "go-back"]);
    assert!(!shown.window.lookup_action("go-back").unwrap().is_enabled());
    shown.wait_folder("");
    press(&["go-forward", "go-forward", "go-forward"]);
    shown.wait_folder("a/b/c");
    assert!(!shown.is_enabled("go-forward"));

    press(&["go-up", "go-up"]);
    shown.wait_folder("a");
    shown.wait_selected("b");
    press(&["go-back", "go-up"]);
    shown.wait_folder("a/b");
}

#[gtk::test]
fn a_file_rewritten_in_place_shows_its_new_size_and_moves_by_it() {
    for (sorting_mode, names) in [
        (SortBy::Name, "a.txt bb.txt cccc.txt"),
        (SortBy::Size, "bb.txt a.txt cccc.txt"),
    ] {
        let shown = Shown::with(
            &["a.txt", "bb.txt", "cccc.txt"],
            Settings {
                display_mode: DisplayMode::ListView,
                sorting_mode,
                automatic_refresh: true,
                automatic_refresh_interval: 100,
                ..settings()
            },
        );
        // Уміст кожного — його назва.
        shown.wait_names("a.txt bb.txt cccc.txt");
        let has = |text: &str| {
            let texts = all::<gtk::Inscription>(&shown.cell("a.txt"));
            texts
                .iter()
                .any(|it| it.text().is_some_and(|it| it == text))
        };
        assert!(wait_until(|| has("5 B")));
        shown.select("a.txt");
        fs::write(shown.path("a.txt"), "7 bytes").unwrap();
        assert!(wait_until(|| has("7 B")), "{sorting_mode:?}");
        shown.wait_names(names);
        assert_eq!(shown.selected(), "a.txt");
    }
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
    let selection: gtk::Label = all(&bar).swap_remove(1);
    let updates = Rc::new(Cell::new(0));
    selection.connect_label_notify({
        let updates = Rc::clone(&updates);
        move |_| updates.set(updates.get() + 1)
    });
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.wait_status("4 items | 4 items selected");
    assert_eq!(updates.get(), 1);

    shown
        .screen
        .press_with(&[key::CTRL, key::SHIFT], u32::from('i'));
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
fn ctrl_and_the_wheel_change_the_size_of_tiles_and_it_is_remembered() {
    let names: Vec<_> = (0..200).map(|index| format!("{index:03}.txt")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let shown = Shown::with(
        &names,
        Settings {
            display_mode: DisplayMode::IconView,
            icon_size: IconSize::ExtraLarge,
            ..settings()
        },
    );
    let area = shown.view().area();
    let side = || {
        let tile = shown.cell("000.txt").downcast::<FileTile>().unwrap();
        tile.picture().width()
    };
    assert_eq!(side(), 175);

    // Далі за найбільший і найменший розмір немає нічого, і список не прокручується.
    for (notches, expected, size) in [
        (-3, 200, IconSize::Largest),
        (1, 175, IconSize::ExtraLarge),
        (6, 75, IconSize::ExtraSmall),
        (-1, 100, IconSize::Small),
    ] {
        shown.screen.turn_wheel(&[key::CTRL], &area, notches);
        assert_eq!(side(), expected);
        assert_eq!(shown.saved_settings().icon_size, size);
        assert!(shown.view().scroll_offset() <= 0.0);
    }

    // Доки правлять назву, розмір той самий.
    shown.select("000.txt");
    shown.command("rename");
    shown.screen.turn_wheel(&[key::CTRL], &area, 1);
    assert!(shown.name_field().is_visible());
    assert_eq!(side(), 100);
}

#[gtk::test]
fn a_name_goes_to_the_next_line_without_a_hyphen() {
    let name = "WWWWWWWWWWWWWWWW";
    let shown = Shown::with(
        &[name],
        Settings {
            display_mode: DisplayMode::IconView,
            icon_size: IconSize::ExtraSmall,
            ..settings()
        },
    );
    let check = |widget: &gtk::Widget| {
        let lines = drawn_lines(widget);
        assert!(lines.len() > 1, "{lines:?}");
        assert_eq!(lines.concat(), name);
    };
    check(&shown.cell(name));

    shown.select(name);
    shown.command("rename");
    // Виділене малюється двічі.
    shown.screen.press(key::END);
    check(shown.name_field().upcast_ref());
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
fn the_sort_menu_marks_the_order_and_shows_its_direction() {
    let shown = Shown::new(&["a.txt", "b.jpg", "c.txt"]);
    let button = with_tooltip(&shown.window, "Sort by");
    let choose_type = || {
        shown.screen.click(&button);
        open_menu(&shown.window);
        choose(&shown.screen, &shown.window, "Type");
        assert!(wait_until(|| popovers(&shown.window).is_empty()));
    };
    let arrow_of_type = || {
        shown.screen.click(&button);
        let menu = open_menu(&shown.window);
        let mut marks = descendants(menu.upcast_ref());
        marks.retain(|widget| widget.css_name() == "radio");
        let chosen: Vec<_> = marks.iter().map(is_checked).collect();
        assert_eq!(chosen, [false, false, true, false]);
        let arrow = drawn(&marks[2]);
        menu.popdown();
        assert!(wait_until(|| popovers(&shown.window).is_empty()));
        arrow
    };

    choose_type();
    shown.wait_names("b.jpg a.txt c.txt");
    let ascending = arrow_of_type();
    choose_type();
    shown.wait_names("c.txt a.txt b.jpg");
    assert_ne!(arrow_of_type(), ascending);
}

/// Кнопка панелі: її підказка каже ще й клавіші.
fn new_file_button(shown: &Shown) -> gtk::Widget {
    let widgets = descendants(shown.window.upcast_ref());
    let button = widgets.into_iter().find(|widget| {
        widget
            .tooltip_text()
            .is_some_and(|tip| tip.starts_with("New file"))
    });
    button.unwrap()
}

#[gtk::test]
fn letters_find_a_file_wherever_the_keyboard_is() {
    let shown = Shown::new(&["alpha.txt", "beta one.txt", "beta two.txt"]);
    // На кнопці: пробіл серед назви її не натискає.
    new_file_button(&shown).grab_focus();
    shown.screen.type_text("beta t");
    assert_eq!(shown.selected(), "beta two.txt");
    pause(Duration::from_millis(1100));
    shown.screen.type_text("a");
    assert_eq!(shown.selected(), "alpha.txt");

    // У полі літери — це текст.
    shown.edit_path();
    shown.screen.type_text("b");
    assert_eq!(shown.selected(), "alpha.txt");
    assert!(shown.find_dialog().is_none());
}

#[gtk::test]
fn typed_letters_are_shown_at_the_bottom_right() {
    let shown = Shown::new(&["alpha.txt"]);
    shown.screen.type_text("al");
    settle(&shown.window);
    let hint = with_class(&shown.window, "type-ahead");
    assert!(hint.is_mapped());
    let area = shown.view().area();
    let hint = hint.compute_bounds(&area).unwrap().bottom_right();
    let area = area.compute_bounds(&area).unwrap().bottom_right();
    assert_eq!((area.x() - hint.x(), area.y() - hint.y()), (24.0, 12.0));
}

#[gtk::test]
fn an_opened_folder_has_the_keyboard_but_no_file_does() {
    let shown = Shown::new(&["dir/empty/", "dir/file.txt"]);
    shown.click(&[], "dir");
    shown.screen.press(key::ENTER);
    shown.wait_folder("dir");
    assert!(shown.has_keyboard_in_files());
    assert_eq!(shown.view().focused_position(), None);
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "empty");

    shown.screen.press(key::ENTER);
    shown.wait_folder("dir/empty");
    shown.screen.press(key::DOWN);
    assert!(shown.has_keyboard_in_files());
    shown.screen.press(key::BACKSPACE);
    shown.wait_folder("dir");
    assert!(wait_until(|| shown.selected() == "empty"));
    assert_eq!(shown.view().focused_position(), Some(0));

    // Escape знімає виділення разом із рамкою, але місце не забувається.
    shown.click(&[], "file.txt");
    shown.screen.press(key::ESCAPE);
    assert_eq!(shown.view().focused_position(), None);
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "file.txt");
}

#[gtk::test]
fn the_first_arrow_in_an_opened_folder_selects_its_first_file() {
    let mut names: Vec<String> = (100..160).map(|number| format!("{number}/")).collect();
    names.extend((100..160).map(|number| format!("150/{number}.txt")));
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    shown.view().reveal(50, false);
    shown.click(&[], "150");
    shown.screen.press(key::ENTER);
    shown.wait_folder("150");
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "100.txt");
}

#[gtk::test]
fn a_ring_reached_with_ctrl_does_not_follow_into_another_folder() {
    let shown = Shown::new(&["a/one.txt", "a/two.txt", "b/", "c/"]);
    shown.click(&[], "a");
    shown.screen.press_with(&[key::CTRL], key::DOWN);
    assert_eq!(shown.view().focused_position(), Some(1));
    shown.command("open");
    shown.wait_folder("a");
    assert!(shown.has_keyboard_in_files());
    assert_eq!(shown.view().focused_position(), None);
}

/// Програма, якою система відкриває файли цих типів; записує, що їй передали.
struct Viewer {
    description: PathBuf,
    types: PathBuf,
    opened: PathBuf,
}

impl Viewer {
    fn new(shown: &Shown, name: &str, types: &[&str]) -> Self {
        let own = shown.own.path();
        // Щойно записаний файл сам може й не запуститися, а посилання на готову програму — завжди.
        let program = own.join(name);
        symlink("/bin/sh", &program).unwrap();
        let script = own.join("viewer.sh");
        let opened = own.join("opened");
        let written = own.join("written");
        fs::write(
            &script,
            format!(
                "printf '%s\\n' \"$@\" > '{0}' && mv '{0}' '{1}'",
                written.display(),
                opened.display()
            ),
        )
        .unwrap();

        let programs = glib::user_data_dir().join("applications");
        fs::create_dir_all(&programs).unwrap();
        let viewer = Self {
            description: programs.join("cv-test-viewer.desktop"),
            types: programs.join("mimeinfo.cache"),
            opened,
        };
        let (program, script) = (program.display(), script.display());
        fs::write(
            &viewer.description,
            format!(
                "[Desktop Entry]\nType=Application\nName=Viewer\nMimeType={};\n\
                 Exec={program} {script} %U\n",
                types.join(";")
            ),
        )
        .unwrap();
        let mut known = "[MIME Cache]".to_owned();
        for own in types {
            known.extend(["\n", own, "=cv-test-viewer.desktop;"]);
        }
        fs::write(&viewer.types, known).unwrap();
        assert!(wait_until(|| {
            gio::AppInfo::default_for_type(types[0], false)
                .and_then(|app| app.executable())
                .is_some_and(|path| path.ends_with(name))
        }));
        viewer
    }

    /// Чекає, доки програму запустять, і каже, що їй передали.
    fn opened(&self) -> Vec<String> {
        assert!(wait_until(|| self.opened.exists()));
        let opened = fs::read_to_string(&self.opened).unwrap();
        fs::remove_file(&self.opened).unwrap();
        opened.lines().map(str::to_owned).collect()
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.description);
        let _ = fs::remove_file(&self.types);
    }
}

#[gtk::test]
fn a_file_opens_in_its_usual_program() {
    let shown = Shown::new(&["1.jpg", "2.jpg", "note.txt"]);
    let viewer = Viewer::new(&shown, "viewer", &["text/plain", "image/jpeg"]);
    for name in ["note.txt", "2.jpg"] {
        shown.open(name);
        assert_eq!(viewer.opened(), [shown.path(name)]);
    }
}

#[gtk::test]
fn xviewer_gets_all_the_images_of_the_folder_of_the_opened_one() {
    let shown = Shown::new(&[
        "1.jpg",
        "2.png",
        "3.txt",
        "4.jpg",
        ".5.jpg",
        "trip/1.jpg",
        "trip/2 {#a b}.jpg",
        "trip/3.jpg",
        "trip/other.jpg",
    ]);
    let viewer = Viewer::new(&shown, "xviewer", &["image/jpeg", "image/png"]);
    let paths = |names: &[&str]| -> Vec<_> { names.iter().map(|name| shown.path(name)).collect() };
    shown.open("2.png");
    assert_eq!(viewer.opened(), paths(&["2.png", "4.jpg", "1.jpg"]));

    // Клавіатурою — так само, і порядок той, що у вікні.
    shown.window.sort_by(SortBy::Name);
    shown.wait_names("trip .5.jpg 4.jpg 3.txt 2.png 1.jpg");
    shown.click(&[], "2.png");
    shown.screen.press(key::ENTER);
    assert_eq!(viewer.opened(), paths(&["2.png", "1.jpg", "4.jpg"]));

    // Зі знайденого — вся тека файла, а не те, що знайшлося.
    shown.search("2");
    shown.open("2 {#a b}.jpg");
    let folder = [
        "trip/2 {#a b}.jpg",
        "trip/1.jpg",
        "trip/other.jpg",
        "trip/3.jpg",
    ];
    assert_eq!(viewer.opened(), paths(&folder));
}

/// Межа стека цього процесу: від неї залежить, яку довгу команду дасть запустити система.
struct StackLimit(String);

impl StackLimit {
    fn set(limit: &str) -> Self {
        let own = |arguments: &[&str]| {
            let id = std::process::id().to_string();
            let output = Command::new("prlimit")
                .args(["--pid", &id])
                .args(arguments)
                .output();
            let output = output.unwrap();
            assert!(output.status.success());
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let before = own(&["--stack", "--raw", "--noheadings", "--output=SOFT"]);
        own(&[&format!("--stack={limit}:")]);
        Self(before)
    }
}

impl Drop for StackLimit {
    fn drop(&mut self) {
        let id = std::process::id().to_string();
        let limit = format!("--stack={}:", self.0);
        let _ = Command::new("prlimit")
            .args(["--pid", &id, &limit])
            .status();
    }
}

#[gtk::test]
fn an_image_opens_alone_when_the_list_is_too_long_for_the_system() {
    let names: Vec<_> = (0..1500)
        .map(|number| format!("{number:0200}.jpg"))
        .collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    let viewer = Viewer::new(&shown, "xviewer", &["image/jpeg"]);
    shown.click(&[], names[0]);
    // Команді система дає чверть стека, тут — 256 КіБ.
    let _limit = StackLimit::set("1048576");
    shown.screen.press(key::ENTER);
    assert_eq!(viewer.opened(), [shown.path(names[0])]);
}

#[gtk::test]
fn coming_back_to_a_folder_finds_it_scrolled_as_it_was() {
    let names: Vec<String> = (100..200).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::with(
            &names,
            Settings {
                display_mode,
                ..settings()
            },
        );
        let view = shown.view();
        // Тека посередині екрана, а не з краю.
        view.reveal(50, false);
        settle(&shown.window);
        let scroller = view.area().downcast::<gtk::ScrolledWindow>().unwrap();
        let place = scroller.vadjustment().value() + 100.0;
        scroller.vadjustment().set_value(place);
        shown.click(&[], "150");
        let place = view.scroll_offset();
        assert!(place > 0.0);

        for (held, back) in [(&[][..], key::BACKSPACE), (&[key::ALT], key::LEFT)] {
            shown.screen.press(key::ENTER);
            shown.wait_folder("150");
            assert!(view.scroll_offset() <= 0.0);
            shown.screen.press_with(held, back);
            shown.wait_folder("");
            assert_eq!(shown.selected(), "150");
            assert!((view.scroll_offset() - place).abs() < 1.0);
        }

        // І з результатів пошуку, закритих чи забутих.
        let chip: SearchChip = find(&shown.window);
        for is_forgotten in [false, true] {
            shown.search("150");
            assert!(view.scroll_offset() <= 0.0);
            shown.screen.click(&if is_forgotten {
                chip.last_child().unwrap()
            } else {
                with_tooltip(&shown.window, "Close search results")
            });
            shown.wait_folder("");
            assert!(wait_until(|| (view.scroll_offset() - place).abs() < 1.0));
        }
        shown.click(&[], "150");

        // Тим часом файлів поменшало: тека, з якої вийшли, однаково на екрані.
        shown.screen.press(key::ENTER);
        shown.wait_folder("150");
        for number in 100..145 {
            fs::remove_dir(shown.path(&number.to_string())).unwrap();
        }
        shown.screen.press(key::BACKSPACE);
        shown.wait_folder("");
        assert_eq!(shown.selected(), "150");
        let area = scroller.compute_bounds(&scroller).unwrap();
        let bounds = shown.cell("150").compute_bounds(&scroller).unwrap();
        assert!(area.contains_rect(&bounds));
    }
}

#[gtk::test]
fn search_leaves_the_keyboard_in_the_files() {
    let shown = Shown::new(&["one.txt", "dir/one.txt"]);
    let chip: SearchChip = find(&shown.window);
    shown.click(&[], "one.txt");
    shown.window.search_name("one");
    shown.wait_found("Searching finished");
    assert!(shown.has_keyboard_in_files());
    shown
        .screen
        .click(&with_tooltip(&shown.window, "Close search results"));
    shown.wait_folder("");
    assert!(shown.has_keyboard_in_files());

    shown.screen.press_with(&[key::CTRL], u32::from('f'));
    assert!(!shown.has_keyboard_in_files());
    shown.screen.type_text("one");
    shown.screen.press(key::ENTER);
    shown.wait_found("Searching finished");
    assert!(shown.has_keyboard_in_files());
    shown.screen.press(key::DOWN);
    assert_eq!(shown.selected(), "one.txt");

    shown.screen.click(&chip.last_child().unwrap());
    shown.wait_folder("");
    assert!(shown.has_keyboard_in_files());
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
fn undo_asks_before_it_deletes_what_is_already_in_a_new_folder() {
    let shown = Shown::new(&[]);
    shown.command("new-folder");
    shown.dialog();
    shown.screen.press(key::ENTER);
    shown.wait_names("New Folder");
    fs::write(shown.path("New Folder/cat.jpg"), "cat").unwrap();

    shown.command("undo");
    assert_eq!(
        shown.dialog_text(),
        "Are you sure you want to permanently delete \"New Folder\"?"
    );
    shown.answer("No");
    assert!(shown.exists("New Folder/cat.jpg"));
    // Відмова нічого не забирає: скасувати можна й потім.
    shown.command("undo");
    shown.answer("Yes");
    shown.wait_names("");
    assert!(!shown.exists("New Folder"));
}

#[gtk::test]
fn redo_asks_before_it_replaces_a_file_that_came_later() {
    let shown = Shown::new(&["a.txt", "dst/"]);
    shown.click(&[], "a.txt");
    shown.command("copy");
    shown.open("dst");
    shown.wait_folder("dst");
    shown.command("paste");
    shown.wait_names("a.txt");
    shown.command("undo");
    shown.wait_names("");
    let text = || fs::read_to_string(shown.path("dst/a.txt")).unwrap();
    fs::write(shown.path("dst/a.txt"), "came later").unwrap();

    shown.command("redo");
    assert_eq!(
        shown.dialog_text(),
        "“a.txt” already exists in “dst”. Do you want to replace it?"
    );
    shown.answer("No");
    assert_eq!(text(), "came later");
    shown.command("redo");
    shown.answer("Yes");
    assert!(wait_until(|| text() == "a.txt"));
}

#[gtk::test]
fn a_cancelled_operation_is_told_in_the_status_bar() {
    let shown = Shown::new(&["dir/", "zeros"]);
    // Місця на диску не займає, а архівується довго.
    let zeros = fs::File::create(shown.path("zeros")).unwrap();
    zeros.set_len(1 << 40).unwrap();
    shown.click(&[], "zeros");
    shown.command("archive");
    shown.answer("Cancel");
    assert!(wait_until(|| {
        shown.status().ends_with(" | Operation was cancelled.")
    }));
    assert!(shown.find_dialog().is_none());
    assert!(!shown.exists("zeros.zip"));

    shown.open("dir");
    shown.wait_status("0 items");
}

/// Виділене в полі нової назви.
fn selected_in(field: &RenameField) -> String {
    let buffer = field.input().buffer();
    let Some((start, end)) = buffer.selection_bounds() else {
        return String::new();
    };
    buffer.text(&start, &end, true).into()
}

#[gtk::test]
fn one_file_is_renamed_by_its_whole_name_and_several_by_a_pattern() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.jpg", "dir/"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    assert_eq!(shown.name_field().text(), "a.txt");
    assert_eq!(selected_in(&shown.name_field()), "a");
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
    assert!(!shown.name_field().is_mapped());
    assert!(shown.exists("c.jpg"));
}

#[gtk::test]
fn the_file_under_the_name_field_is_renamed_whatever_is_selected() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.txt", "d.txt"]);
    shown.click(&[], "b.txt");
    shown.screen.press(key::F2);
    shown.set_new_name("x.txt");
    shown.select("a.txt");
    shown.screen.press(key::ENTER);
    shown.wait_names("a.txt c.txt d.txt x.txt");
    shown.wait_selected("x.txt");

    // Не «c»: воно тепер там, де щойно клацнули, і це був би подвійний клік.
    shown.click(&[], "d.txt");
    shown.click(&[key::CTRL], "c.txt");
    shown.screen.press(key::F2);
    shown.set_new_name("y");
    shown.select("a.txt");
    fs::remove_file(shown.path("d.txt")).unwrap();
    shown.command("reload");
    shown.wait_names("a.txt c.txt x.txt");
    assert!(shown.name_field().is_mapped());
    shown.screen.press(key::ENTER);
    shown.wait_names("a.txt x.txt y (1).txt");
}

#[gtk::test]
fn a_file_chosen_while_another_is_renamed_stays_chosen() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    shown.set_new_name("z.txt");
    shown.name_field().emit_by_name::<()>("activate", &[]);
    // Перейменування вже йде, а вікно ще не дізналося, чим воно скінчилося.
    while !shown.exists("z.txt") {
        gtk::glib::MainContext::default().iteration(false);
    }
    assert_eq!(shown.names(), "a.txt b.txt");
    shown.select("b.txt");
    shown.wait_names("b.txt z.txt");
    assert_eq!(shown.selected(), "b.txt");
}

#[gtk::test]
fn the_old_name_is_selected_each_time_the_name_is_asked() {
    let shown = Shown::new(&["a.txt"]);
    shown.click(&[], "a.txt");
    // Виділення губиться, лише коли його зміни збіглися в одній мілісекунді, тож спроб кілька.
    for _ in 0..10 {
        shown.screen.press(key::F2);
        // Звістка про втрату буфера виділеного приходить від X-сервера згодом.
        pause(Duration::from_millis(50));
        assert_eq!(selected_in(&shown.name_field()), "a");
        shown.screen.press(key::ESCAPE);
    }
}

#[gtk::test]
fn a_renamed_file_stays_where_it_was_on_the_screen() {
    let names: Vec<String> = (100..400).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        for from_top in [0.1, 0.5, 0.7] {
            let shown = Shown::with(
                &names,
                Settings {
                    display_mode,
                    ..settings()
                },
            );
            let view = shown.view();
            view.reveal(150, false);
            settle(&shown.window);
            let area = view.area();
            let top = f64::from(shown.cell("250").compute_bounds(&area).unwrap().y());
            view.restore_scroll(view.scroll_offset() + top - f64::from(area.height()) * from_top);
            settle(&shown.window);

            // Файл лишається між тими самими сусідами, а тоді переходить на кілька рядків далі.
            shown.click(&[], "250");
            for new in ["250b", "252b"] {
                settle(&shown.window);
                let context = format!("{display_mode:?}, {from_top}, {new}");
                let offset = view.scroll_offset();
                shown.screen.press(key::F2);
                settle(&shown.window);
                assert!((view.scroll_offset() - offset).abs() <= 1.0, "{context}");

                shown.set_new_name(new);
                shown.screen.press(key::ENTER);
                shown.wait_selected(new);
                let moved = view.scroll_offset() - offset;
                // Серед плиток новий сусід може бути вже в нижньому ряду, якого майже не видно.
                let is_still_shown = new == "250b" || from_top < 0.2;
                assert!(!is_still_shown || moved.abs() <= 1.0, "{context}: {moved}");
                let frame = area.compute_bounds(&area).unwrap();
                let cell = shown.cell(new).compute_bounds(&area).unwrap();
                assert!(frame.contains_rect(&cell), "{context}: {cell:?}");
                let selected = view.model().unwrap().selected_positions().minimum();
                assert_eq!(view.focused_position(), Some(selected), "{context}");
            }
        }
    }
}

#[gtk::test]
fn a_file_cut_by_the_edge_is_shown_whole_when_clicked_past_the_name_field() {
    let names: Vec<String> = (100..200).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    let view = shown.view();
    shown.click(&[], "105");
    settle(&shown.window);
    let area = view.area();
    let row = shown.cell("101").parent().unwrap();
    // Від «101» видно лише нижню половину.
    let bounds = row.compute_bounds(&area).unwrap();
    view.restore_scroll(f64::from(bounds.y() + bounds.height() / 2.0 - 2.0));
    settle(&shown.window);
    shown.screen.press(key::F2);
    settle(&shown.window);

    shown.click(&[], "101");
    settle(&shown.window);
    assert_eq!(shown.selected(), "101");
    let bounds = shown.cell("101").compute_bounds(&area).unwrap();
    assert!(bounds.y() >= 0.0, "{bounds:?}");
}

#[gtk::test]
fn a_file_renamed_among_the_results_stays_in_its_place() {
    let names: Vec<String> = (100..300).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::with(
            &names,
            Settings {
                display_mode,
                ..settings()
            },
        );
        shown.search("1");
        let view = shown.view();
        let place = view.model().unwrap().position_of(&shown.path("150"));
        view.reveal(place.unwrap(), false);
        settle(&shown.window);
        shown.click(&[], "150");
        settle(&shown.window);
        shown.screen.press(key::F2);
        settle(&shown.window);
        let offset = view.scroll_offset();
        assert!(offset > 0.0);

        shown.set_new_name("150b");
        shown.screen.press(key::ENTER);
        shown.wait_selected("150b");
        let moved = view.scroll_offset() - offset;
        assert!(moved.abs() <= 1.0, "{display_mode:?}: {moved}");
        assert_eq!(view.focused_position(), place, "{display_mode:?}");
    }
}

/// Колекція з одним файлом із тегом.
fn tagged(with_tags: bool) -> Shown {
    let shown = Shown::with(
        &["root/a {#sea}.txt"],
        Settings {
            show_tags_in_names: with_tags,
            ..settings()
        },
    );
    shown.open_collection("root");
    shown
}

#[gtk::test]
fn hidden_tags_are_not_in_the_field_and_stay_in_the_name() {
    let shown = tagged(false);
    for (typed, new) in [
        ("b", "b {#sea}.txt"),
        ("c {#sun}", "c {#sea #sun}.txt"),
        // Нічого не змінили — нічого й не перейменовано.
        ("c", "c {#sea #sun}.txt"),
    ] {
        shown.screen.press_with(&[key::CTRL], u32::from('a'));
        shown.screen.press(key::F2);
        assert!(!shown.name_field().text().contains('{'), "{typed}");
        shown.set_new_name(&format!("{typed}.txt"));
        shown.screen.press(key::ENTER);
        shown.wait_names(new);
        assert!(shown.exists(&format!("root/{new}")));
    }
}

#[gtk::test]
fn shown_tags_removed_in_the_field_do_not_come_back() {
    let shown = tagged(true);
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    shown.screen.press(key::F2);
    assert_eq!(shown.name_field().text(), "a {#sea}.txt");
    assert_eq!(selected_in(&shown.name_field()), "a");
    shown.set_new_name("a.txt");
    shown.screen.press(key::ENTER);
    shown.wait_names("a.txt");
    assert!(shown.exists("root/a.txt"));
}

#[gtk::test]
fn the_field_stands_over_the_name_and_grows_only_down() {
    let long =
        "a name so long that the tile has to break it into lines, three or even more of them.txt";
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::with(
            &["b.txt", "c.txt"],
            Settings {
                display_mode,
                ..settings()
            },
        );
        let view = shown.view();
        let field = shown.name_field();
        shown.click(&[], "b.txt");
        shown.screen.press(key::F2);
        settle(&shown.window);
        let cell = shown.cell("b.txt").compute_bounds(&view).unwrap();
        let name = with_class(&shown.cell("b.txt"), "name");
        let name = name.compute_bounds(&view).unwrap();
        let short = field.compute_bounds(&view).unwrap();
        let text = field.input().compute_bounds(&view).unwrap();
        assert!(short.height() < 33.0, "{short:?}");
        assert!((text.x() - name.x()).abs() < 1.0, "{text:?}, {name:?}");

        shown.set_new_name(long);
        settle(&shown.window);
        let whole = field.compute_bounds(&view).unwrap();
        assert_eq!(
            (whole.x(), whole.y(), whole.width()),
            (short.x(), short.y(), short.width())
        );
        if display_mode == DisplayMode::IconView {
            assert!((text.y() - name.y()).abs() < 1.0, "{text:?}, {name:?}");
            assert_eq!((whole.x(), whole.width()), (cell.x(), cell.width()));
            assert!(whole.height() >= short.height() + 32.0, "{whole:?}");
        } else {
            assert_eq!(whole.height(), short.height());
            assert!((whole.center().y() - cell.center().y()).abs() < 1.0);
        }

        // Далі краю списку поле не йде.
        shown.set_new_name(&long.repeat(20));
        settle(&shown.window);
        let bottom = field.compute_bounds(&view).unwrap();
        let bottom = bottom.y() + bottom.height();
        assert!(f64::from(bottom) <= f64::from(view.height()), "{bottom}");
    }
}

#[gtk::test]
fn a_name_wider_than_its_column_scrolls_inside_the_field() {
    let name = format!("{}.txt", "long ".repeat(45));
    let shown = Shown::new(&[&name]);
    shown.click(&[], &name);
    shown.screen.press(key::F2);
    settle(&shown.window);
    let scrolled = shown.name_field().input().hadjustment().unwrap();
    let width = shown.name_field().width();
    assert!(scrolled.upper() > scrolled.page_size());
    // До курсора GTK прокручує плавно.
    shown.screen.press(key::END);
    assert!(wait_until(
        || scrolled.value() + scrolled.page_size() >= scrolled.upper()
    ));
    shown.screen.press(key::HOME);
    assert!(wait_until(|| scrolled.value() <= 0.0));
    assert_eq!(shown.name_field().width(), width);
}

#[gtk::test]
fn the_wheel_does_not_move_the_list_under_the_field() {
    let names: Vec<String> = (100..200).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    let view = shown.view();
    shown.click(&[], "103");
    shown.screen.press(key::F2);
    shown.screen.turn_wheel(&[], &shown.cell("105"), 1);
    pause(Duration::from_millis(100));
    assert_eq!(view.scroll_offset(), 0.0);
    assert!(shown.name_field().is_mapped());
    shown.screen.press(key::ESCAPE);
    shown.screen.turn_wheel(&[], &shown.cell("105"), 1);
    assert!(wait_until(|| view.scroll_offset() > 0.0));
}

#[gtk::test]
fn a_file_out_of_sight_is_shown_whole_with_the_field_over_it() {
    let names: Vec<String> = (100..200).map(|number| format!("{number}/")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::with(
            &names,
            Settings {
                display_mode,
                ..settings()
            },
        );
        let view = shown.view();
        shown.click(&[], "100");
        view.restore_scroll(2000.0);
        settle(&shown.window);
        shown.screen.press(key::F2);
        settle(&shown.window);
        let area = view.area();
        let frame = area.compute_bounds(&area).unwrap();
        let cell = shown.cell("100").compute_bounds(&area).unwrap();
        let field = shown.name_field().compute_bounds(&area).unwrap();
        assert!(frame.contains_rect(&cell), "{display_mode:?}: {cell:?}");
        assert!(
            cell.contains_point(&field.center()),
            "{display_mode:?}: {field:?}"
        );
    }
}

#[gtk::test]
fn the_field_stays_over_its_file_while_the_list_changes() {
    for display_mode in [DisplayMode::ListView, DisplayMode::IconView] {
        let shown = Shown::with(
            &["b.txt", "c.txt"],
            Settings {
                display_mode,
                ..settings()
            },
        );
        shown.click(&[], "c.txt");
        shown.screen.press(key::F2);
        shown.screen.type_text("new");
        create(shown.folder.path(), "a.txt");
        shown.command("reload");
        shown.wait_names("a.txt b.txt c.txt");
        let field = shown.name_field();
        assert!(field.is_mapped());
        assert_eq!(field.text(), "new.txt");
        let view = shown.view();
        let cell = shown.cell("c.txt").compute_bounds(&view).unwrap();
        let place = field.compute_bounds(&view).unwrap();
        assert!(cell.contains_point(&place.center()), "{place:?}, {cell:?}");
        // Рядка з колишнім номером уже немає, а файл є.
        fs::remove_file(shown.path("a.txt")).unwrap();
        shown.command("reload");
        shown.wait_names("b.txt c.txt");
        assert!(field.is_mapped());
        create(shown.folder.path(), "a.txt");
        shown.screen.press(key::ENTER);
        shown.wait_names("a.txt b.txt new.txt");

        shown.screen.press(key::F2);
        fs::remove_file(shown.path("new.txt")).unwrap();
        shown.command("reload");
        shown.wait_names("a.txt b.txt");
        assert!(!field.is_mapped());
        assert!(shown.has_keyboard_in_files());
    }
}

#[gtk::test]
fn keys_in_the_field_are_about_the_text() {
    let shown = Shown::new(&["dir/a.txt", "dir/b.txt"]);
    shown.open("dir");
    shown.wait_folder("dir");
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    shown.screen.press(key::DELETE);
    assert_eq!(shown.name_field().text(), ".txt");
    shown.screen.type_text("new");
    shown.screen.press(key::BACKSPACE);
    assert_eq!(shown.name_field().text(), "ne.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('a'));
    assert_eq!(selected_in(&shown.name_field()), "ne.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('z'));
    assert!(shown.name_field().is_mapped());
    shown.screen.press(key::ESCAPE);
    assert!(!shown.name_field().is_mapped());
    assert_eq!(shown.window.directory(), shown.path("dir"));
    assert_eq!(shown.names(), "a.txt b.txt");
    assert!(shown.has_keyboard_in_files());
}

#[gtk::test]
fn any_click_beside_the_field_leaves_the_old_name() {
    let shown = Shown::new(&["a.txt"]);
    shown.click(&[], "a.txt");
    let field = shown.name_field();
    let status: StatusBar = find(&shown.window);
    let beside = [status.upcast(), with_class(&shown.window, "file-header")];
    for place in &beside {
        shown.screen.press(key::F2);
        shown.screen.type_text("b");
        shown.screen.click(&field);
        assert!(field.is_mapped());
        shown.screen.click(place);
        assert!(!field.is_mapped(), "{place:?}");
        assert!(shown.has_keyboard_in_files());
        assert_eq!(shown.names(), "a.txt");
        assert_eq!(shown.selected(), "a.txt");
    }
}

#[gtk::test]
fn a_common_name_is_not_the_whole_name_of_the_file_left_alone() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.click(&[], "a.txt");
    shown.click(&[key::CTRL], "b.txt");
    shown.screen.press(key::F2);
    fs::remove_file(shown.path("a.txt")).unwrap();
    shown.command("reload");
    shown.wait_names("b.txt");
    shown.set_new_name("new");
    shown.screen.press(key::ENTER);
    shown.wait_names("new (1).txt");
}

#[gtk::test]
fn the_name_stays_one_line() {
    let shown = Shown::new(&["a.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    let buffer = shown.name_field().input().buffer();
    buffer.insert_at_cursor("b\r\nc\nd ");
    assert_eq!(shown.name_field().text(), "ab c d .txt");
}

#[gtk::test]
fn a_failed_rename_keeps_the_selection() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press(key::F2);
    shown.set_new_name("b.txt");
    shown.screen.press(key::ENTER);
    shown.dialog();
    shown.answer("OK");
    assert_eq!(shown.selected(), "a.txt");
}

#[gtk::test]
fn the_properties_window_is_resizable() {
    let shown = Shown::new(&["a.txt"]);
    shown.click(&[], "a.txt");
    shown.screen.press_with(&[key::ALT], key::ENTER);
    // Незмінний розмір GTK на X11 називає вже після показу: менеджер вікон міняє рамку, і
    // щойно відкрите вікно зсувається.
    assert!(shown.dialog().is_resizable());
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
fn reloading_keeps_the_old_pictures_until_the_new_ones_are_ready() {
    for display_mode in [DisplayMode::IconView, DisplayMode::ListView] {
        let shown = Shown::with(
            &["b.txt", "notes"],
            Settings {
                display_mode,
                ..settings()
            },
        );
        paint(&shown.path("a.png"), |x, _| u8::try_from(x * 4).unwrap());
        shown.command("reload");
        shown.wait_names("a.png b.txt notes");
        let pictures = ["a.png", "b.txt", "notes"].map(|name| find::<Picture>(&shown.cell(name)));
        let paintables = || pictures.each_ref().map(Picture::paintable);
        let has_thumbnail = || {
            let thumbnail = pictures[0].paintable();
            thumbnail.and_downcast::<gtk::gdk::Texture>().is_some()
        };
        assert!(wait_until(has_thumbnail));
        // Що файл без розширення — текст, видно лише з його вмісту.
        assert!(wait_until(
            || pictures[2].paintable() == pictures[1].paintable()
        ));

        settle(&shown.window);
        let old = paintables();
        shown.command("reload");
        assert_eq!(paintables(), old, "{display_mode:?}");
        assert!(wait_until(|| pictures[0].paintable() != old[0]));
        assert!(has_thumbnail());
    }
}

#[gtk::test]
fn a_picture_rewritten_in_place_gets_a_new_thumbnail_by_itself() {
    for display_mode in [DisplayMode::IconView, DisplayMode::ListView] {
        let shown = Shown::with(
            &["b.txt"],
            Settings {
                display_mode,
                automatic_refresh: true,
                automatic_refresh_interval: 100,
                ..settings()
            },
        );
        paint(&shown.path("a.png"), |x, _| u8::try_from(x * 4).unwrap());
        shown.wait_names("a.png b.txt");
        let thumbnail = || {
            let picture: Picture = find(&shown.cell("a.png"));
            let texture = picture.paintable()?.downcast::<gtk::gdk::Texture>().ok()?;
            Some(texture.save_to_png_bytes())
        };
        assert!(wait_until(|| thumbnail().is_some()));
        let old = thumbnail();
        shown.click(&[], "a.png");
        // Час і розмір уже прочитано.
        pause(Duration::from_millis(100));

        // На тому самому місці, а не новим файлом: тека від цього не змінюється.
        let new = shown.own.path().join("new.png");
        paint(new.to_str().unwrap(), |_, y| u8::try_from(y * 4).unwrap());
        fs::write(shown.path("a.png"), fs::read(new).unwrap()).unwrap();
        assert!(
            wait_until(|| thumbnail().is_some_and(|new| Some(new) != old)),
            "{display_mode:?}"
        );
        assert_eq!(shown.selected(), "a.png");
    }
}

#[gtk::test]
fn a_changed_refresh_works_at_once() {
    let shown = Shown::new(&["a.txt"]);
    // Довший проміжок і вимкнення спиняють попередній таймер.
    for (is_on, interval, shows) in [
        (true, 100, true),
        (true, 60_000, false),
        (true, 100, true),
        (false, 100, false),
    ] {
        shown.window.set_settings(Settings {
            automatic_refresh: is_on,
            automatic_refresh_interval: interval,
            ..settings()
        });
        // Нові налаштування й самі перечитують теку.
        pause(Duration::from_millis(300));
        create(shown.folder.path(), "b.txt");
        if shows {
            shown.wait_names("a.txt b.txt");
        } else {
            pause(Duration::from_millis(500));
            assert_eq!(shown.names(), "a.txt");
        }
        fs::remove_file(shown.path("b.txt")).unwrap();
        if shows {
            shown.wait_names("a.txt");
        }
    }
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
    assert_eq!(shown.saved_places(), [shown.path("one"), shown.path("two")]);
    let two = shown.path("two");
    // Таку саму підказку має й тека в рядку шляху.
    let sidebar = with_class(&shown.window, "sidebar");
    assert!(wait_until(|| has_tooltip(&sidebar, &two)));
    shown.screen.click(&with_tooltip(&sidebar, &two));
    shown.wait_folder("two");
    assert!(
        with_tooltip(&sidebar, &two)
            .state_flags()
            .contains(gtk::StateFlags::SELECTED)
    );

    let action = shown.window.lookup_action("place-up").unwrap();
    action.activate(Some(&1_u32.to_variant()));
    assert_eq!(shown.saved_places(), [shown.path("two"), shown.path("one")]);
    let action = shown.window.lookup_action("place-remove").unwrap();
    action.activate(Some(&0_u32.to_variant()));
    assert_eq!(shown.saved_places(), [shown.path("one")]);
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
    shown.screen.click_with(&[], 3, &shown.cell("photos.zip"));
    let texts = shown.menu();
    assert!(texts.starts_with(
        "Open, Open in Notepad, Add to quick access, Archive, Extract archive, \
         Cut, Copy, Create shortcut, "
    ));
    assert!(texts.ends_with("Properties"));

    let view = shown.view();
    let (x, y) = (view.width() / 2, view.height() - 20);
    shown.screen.click_into(3, &view, x, y);
    assert_eq!(
        shown.menu(),
        "Add to quick access, Paste here, Paste as link"
    );
}

#[gtk::test]
fn dragged_files_move_and_with_ctrl_are_copied() {
    let shown = Shown::new(&["a.txt", "b.txt", "dir/"]);
    shown.drag(&[], &shown.cell("a.txt"), &shown.cell("dir"));
    shown.wait_names("dir b.txt");
    assert!(shown.exists("dir/a.txt"));

    shown.drag(&[key::CTRL], &shown.cell("b.txt"), &shown.cell("dir"));
    assert!(wait_until(|| shown.exists("dir/b.txt")));
    assert!(shown.exists("b.txt"));
}

#[gtk::test]
fn the_right_button_offers_a_copy_even_in_the_same_folder() {
    let shown = Shown::new(&["a.txt"]);
    let view = shown.view();
    shown.drag_with(3, &[], &shown.cell("a.txt"), || {
        shown
            .screen
            .point_into(&view, view.width() / 2, view.height() - 20);
    });
    assert!(wait_until(|| shown.find_popover().is_some()));
    let copy = descendants(shown.find_popover().unwrap().upcast_ref())
        .into_iter()
        .find(|widget| widget.css_name() == "modelbutton")
        .unwrap();
    shown.screen.click(&copy);
    assert!(wait_until(|| shown.window.shown_files().n_items() == 2));
}

#[gtk::test]
fn a_menu_opens_with_room_for_all_its_groups() {
    let shown = Shown::new(&["a.txt"]);
    shown.command("show-menu");
    // Меню вже є, але ще не на екрані. Відкрите на Wayland не росте: повна висота потрібна йому вже
    // тоді, коли воно з'являється.
    let menu: gtk::Popover = shown.view().last_child().and_downcast().unwrap();
    let height = Rc::new(Cell::new(0));
    menu.connect_map(glib::clone!(
        #[strong]
        height,
        move |menu| height.set(menu.preferred_size().1.height())
    ));
    open_menu(&shown.window);
    assert_eq!(height.get(), menu.preferred_size().1.height());
}

#[gtk::test]
fn arrows_walk_the_open_menu_and_not_the_files_behind_it() {
    let shown = Shown::new(&["a.txt", "b.txt", "c.txt", "dir/"]);
    shown.screen.click_with(&[], 3, &shown.cell("a.txt"));
    let menu = open_menu(&shown.window);
    shown.screen.press(key::DOWN);
    assert_eq!(focused(&shown), "Open in Notepad");
    menu.popdown();
    assert!(wait_until(|| popovers(&shown.window).is_empty()));

    drop_menu(&shown, "b.txt", "dir");
    shown.screen.press(key::DOWN);
    assert_eq!(focused(&shown), "Move here");
}

/// Напис віджета, у якого клавіатура.
fn focused(shown: &Shown) -> String {
    let focus = gtk::prelude::GtkWindowExt::focus(&shown.window).unwrap();
    find::<gtk::Label>(&focus).text().into()
}

/// Тягне файл правою кнопкою на теку й чекає меню.
fn drop_menu(shown: &Shown, name: &str, directory: &str) -> gtk::PopoverMenu {
    let directory = shown.cell(directory);
    shown.drag_with(3, &[], &shown.cell(name), || {
        shown.screen.point_at(&directory);
    });
    open_menu(&shown.window)
}

#[gtk::test]
fn the_usual_action_of_the_drop_menu_is_bold() {
    let shown = Shown::new(&["a.txt", "dir/"]);
    let menu = drop_menu(&shown, "a.txt", "dir");
    assert_eq!(menu_items(&menu), ["Copy here", "Move here", "Cancel"]);
    let mut bold: Vec<gtk::Label> = all(&menu);
    bold.retain(gtk::Label::uses_markup);
    assert_eq!(bold.len(), 1);
    assert_eq!(bold[0].text(), "Move here");
}

#[gtk::test]
fn the_keyboard_works_after_the_drop_menu() {
    let shown = Shown::new(&["a.txt", "b.txt", "dir/"]);
    drop_menu(&shown, "a.txt", "dir");
    choose(&shown.screen, &shown.window, "Move here");
    shown.wait_names("dir b.txt");

    shown.screen.press_with(&[key::CTRL], u32::from('z'));
    shown.wait_names("dir a.txt b.txt");
}

#[gtk::test]
fn no_picture_covers_the_drop_hint() {
    let shown = Shown::new(&["a.txt", "dir/"]);
    let (source, directory) = (drag_source(&shown), shown.cell("dir"));
    let width = Cell::new(0);
    shown.drag_with(1, &[], &shown.cell("a.txt"), || {
        shown.screen.point_at(&directory);
        let icon = gtk::DragIcon::for_drag(&source.drag().unwrap());
        width.set(icon.child().unwrap().preferred_size().1.width());
    });
    assert_eq!(width.get(), 1);
}

#[gtk::test]
fn the_drop_hint_stays_in_the_middle_of_the_window() {
    let shown = Shown::new(&["a.txt", "dir/"]);
    let root = shown.window.child().unwrap();
    let hint = descendants(&root)
        .into_iter()
        .find(|widget| widget.has_css_class("hint") && !widget.has_css_class("type-ahead"))
        .unwrap();
    let shows = Rc::new(Cell::new(0));
    hint.connect_visible_notify(glib::clone!(
        #[strong]
        shows,
        move |hint| shows.set(shows.get() + u32::from(hint.is_visible()))
    ));
    let directory = shown.cell("dir");
    let middle = root.compute_bounds(&root).unwrap().center();
    let is_seen = Cell::new(false);
    shown.drag_with(1, &[], &shown.cell("a.txt"), || {
        for part in 1..10 {
            shown
                .screen
                .point_into(&directory, directory.width() * part / 10, 10);
            settle(&shown.window);
            if hint.is_visible() {
                is_seen.set(true);
                let place = hint.compute_bounds(&root).unwrap().center();
                assert!((place.x() - middle.x()).abs() <= 1.0, "{}", place.x());
                assert!((place.y() - middle.y()).abs() <= 1.0, "{}", place.y());
            }
        }
    });
    assert!(is_seen.get());
    assert_eq!(shows.get(), 1);
}

fn drag_source(shown: &Shown) -> gtk::DragSource {
    let controllers = shown.view().area().observe_controllers();
    (0..controllers.n_items())
        .find_map(|position| controllers.item(position).and_downcast())
        .unwrap()
}

#[gtk::test]
fn escape_cancels_the_drag() {
    let shown = Shown::new(&["a.txt", "dir/"]);
    let directory = shown.cell("dir");
    shown.drag_and_escape(&shown.cell("a.txt"), &directory);
    assert!(!directory.has_css_class("drop-target"));
    assert!(shown.exists("a.txt") && !shown.exists("dir/a.txt"));
    // Escape скасував лише перетягування.
    assert_eq!(shown.selected(), "a.txt");

    shown.drag(&[], &shown.cell("a.txt"), &directory);
    shown.wait_names("dir");
}

#[gtk::test]
fn buttons_behind_an_open_menu_show_no_hints() {
    let shown = Shown::new(&["a.txt"]);
    let is_asked = Rc::new(Cell::new(false));
    let cell = shown.cell("a.txt");
    let new_file = new_file_button(&shown);
    new_file.connect_query_tooltip(glib::clone!(
        #[strong]
        is_asked,
        move |_, _, _, _, _| {
            is_asked.set(true);
            false
        }
    ));
    let sort: gtk::Widget = with_tooltip(&shown.window, "Sort by");
    for (button, opener) in [(3, &cell), (1, &sort)] {
        shown.screen.click_with(&[], button, opener);
        let menu = open_menu(&shown.window);
        is_asked.set(false);
        shown.screen.point_into(&new_file, 5, 5);
        settle(&shown.window);
        assert!(!is_asked.get());

        menu.popdown();
        shown.screen.point_at(&new_file);
        assert!(wait_until(|| is_asked.get()));
    }
}

#[gtk::test]
fn a_drop_that_changes_nothing_ends_the_drag() {
    let shown = Shown::new(&["a.txt", "b.txt"]);
    let is_ended = Rc::new(Cell::new(false));
    drag_source(&shown).connect_drag_end(glib::clone!(
        #[strong]
        is_ended,
        move |_, _, _| is_ended.set(true)
    ));
    shown.drag(&[], &shown.cell("a.txt"), &shown.cell("b.txt"));
    assert!(wait_until(|| is_ended.get()));
    shown.wait_names("a.txt b.txt");
}

#[gtk::test]
fn the_list_is_not_framed_while_files_are_dragged_over_it() {
    let shown = Shown::new(&["a.txt"]);
    let list = shown.view().area();
    let before = drawn(&list);
    list.set_state_flags(gtk::StateFlags::DROP_ACTIVE, false);
    settle(&shown.window);
    assert!(drawn(&list) == before);
}

#[gtk::test]
fn a_file_that_came_back_does_not_scroll_the_list() {
    let names: Vec<String> = (10..90).map(|number| format!("{number}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    for name in ["10.txt", "12.txt"] {
        shown.click(&[], name);
        fs::remove_file(shown.path(name)).unwrap();
        shown.command("reload");
        assert!(wait_until(|| shown.window.shown_files().n_items() == 79));
        create(shown.folder.path(), name);
        shown.command("reload");
        assert!(wait_until(|| shown.window.shown_files().n_items() == 80));
        settle(&shown.window);
        assert!(shown.view().scroll_offset() <= 0.0, "{name}");
    }

    // Прокручене знайдене на теку не впливає.
    shown.search("txt");
    shown.screen.press(key::END);
    assert!(wait_until(|| shown.view().scroll_offset() > 0.0));
    create(shown.folder.path(), "09.txt");
    shown.type_into(Field::Path, &shown.path(""));
    assert!(wait_until(|| shown.window.shown_files().n_items() == 81));
    settle(&shown.window);
    assert!(shown.view().scroll_offset() <= 0.0);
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
    shown.drag(&[], &shown.cell("dir"), &quick_access(&shown));
    assert!(wait_until(|| {
        shown.window.settings().quick_access == [shown.path("dir")]
    }));

    // Те, що знайшли, закріплюється так само.
    shown.search("found");
    shown.drag(&[], &shown.cell("found"), &quick_access(&shown));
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
    let buttons: Vec<gtk::MenuButton> = all(&shown.window);
    let more = buttons.last().unwrap();
    let bounds = more.compute_bounds(&shown.window).unwrap();
    #[allow(clippy::cast_precision_loss)]
    let width = shown.window.width() as f32;
    assert_eq!(bounds.x() + bounds.width(), width - 12.0);
}

#[gtk::test]
fn the_more_menu_offers_what_has_no_button_of_its_own() {
    let shown = Shown::new(&["a.txt"]);
    shown.screen.click(&with_tooltip(&shown.window, "More"));
    assert_eq!(
        shown.menu(),
        "Undo, Redo, Select all, Invert selection, \
         Show special folders, Show hidden files, Settings"
    );
}

/// Відкриває меню More й каже, чи стоїть у ньому галочка біля цього пункту.
fn is_checked_in_more(shown: &Shown, item: &str) -> bool {
    shown.screen.click(&with_tooltip(&shown.window, "More"));
    open_menu(&shown.window);
    let item = menu_item(&shown.window, item);
    let check = descendants(&item)
        .into_iter()
        .find(|widget| widget.css_name() == "check");
    is_checked(&check.unwrap())
}

fn is_checked(mark: &gtk::Widget) -> bool {
    mark.state_flags().contains(gtk::StateFlags::CHECKED)
}

#[gtk::test]
fn the_more_menu_switches_the_same_settings_as_the_dialog() {
    let shown = Shown::new(&[".hidden", "a.txt"]);
    let has_special = || says(&shown.window, "Special Folders");
    for (is_on, names) in [(true, ".hidden a.txt"), (false, "a.txt")] {
        shown.wait_names(names);
        assert_eq!(is_checked_in_more(&shown, "Show hidden files"), is_on);
        choose(&shown.screen, &shown.window, "Show hidden files");
        assert_eq!(shown.saved_settings().show_hidden_files, !is_on);
    }
    shown.wait_names(".hidden a.txt");

    for is_on in [false, true] {
        assert!(wait_until(|| has_special() == is_on));
        assert_eq!(is_checked_in_more(&shown, "Show special folders"), is_on);
        choose(&shown.screen, &shown.window, "Show special folders");
        assert_eq!(shown.saved_settings().show_special_folders, !is_on);
    }
    assert!(wait_until(|| !has_special()));

    shown.window.set_settings(Settings {
        show_hidden_files: false,
        ..settings()
    });
    assert!(!is_checked_in_more(&shown, "Show hidden files"));
}

#[gtk::test]
fn a_switch_flipped_while_a_folder_opens_works_in_it_too() {
    let shown = Shown::new(&["dir/.hidden", "dir/a.txt"]);
    let mut opening = std::pin::pin!({
        let (window, folder) = (shown.window.clone(), shown.path("dir"));
        async move { window.open_directory(&folder).await }
    });
    // Перший крок лише починає читання: показує прочитане вже наступний.
    let first = opening
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()));
    assert!(first.is_pending());
    let switch = shown.window.lookup_action("show-hidden-files").unwrap();
    switch.activate(None);
    assert!(glib::MainContext::default().block_on(opening));
    shown.wait_names("a.txt");
}

#[gtk::test]
fn a_switch_that_would_change_nothing_on_the_screen_is_disabled() {
    let shown = Shown::new(&["root/a.txt"]);
    let enabled =
        || ["show-special-folders", "show-hidden-files"].map(|name| shown.is_enabled(name));
    assert_eq!(enabled(), [true, true]);
    shown.open_collection("root");
    assert_eq!(enabled(), [false, true]);
    shown.search("a");
    assert_eq!(enabled(), [false, false]);
}

#[gtk::test]
fn special_folders_are_not_in_the_menu_of_an_open_collection() {
    let shown = Shown::new(&["root/a.txt"]);
    let more = || {
        shown.screen.click(&with_tooltip(&shown.window, "More"));
        let items = menu_items(&open_menu(&shown.window));
        shown.screen.press(key::ESCAPE);
        settle(&shown.window);
        items
    };
    let outside = more();
    assert!(outside.iter().any(|item| item == "Show special folders"));
    shown.open_collection("root");
    let inside = more();
    let others = outside
        .iter()
        .filter(|item| *item != "Show special folders");
    assert!(inside.iter().eq(others), "{inside:?}");
}

#[gtk::test]
fn ctrl_alt_s_opens_the_settings() {
    let shown = Shown::new(&["a.txt"]);
    let held = [key::CTRL, key::ALT];
    shown.screen.press_with(&held, u32::from('s'));
    assert_eq!(shown.dialog().title().as_deref(), Some("Settings"));
    shown.answer("Cancel");
}

#[gtk::test]
fn the_theme_changes_right_when_it_is_chosen_and_returns_if_the_choice_is_dropped() {
    let shown = Shown::new(&["a.txt"]);
    let is_dark = || {
        settle(&shown.window);
        shown.window.color().red() > 0.5
    };
    let choose = |name: &str| {
        shown.command("settings");
        shown.screen.click(&button(&shown.dialog(), name));
    };
    assert!(is_dark());

    choose("Light");
    assert!(!is_dark());
    // Вікно тим часом живе далі: наприклад, у ньому довідкривається колекція.
    shown.window.sort_by(SortBy::Size);
    assert!(!is_dark());
    shown.answer("Cancel");
    assert!(is_dark());
    // Шини сеансу в тестах немає, а без неї тема системи — світла.
    for theme in [Theme::Light, Theme::System, Theme::Dark] {
        choose(theme.name());
        assert_eq!(is_dark(), theme == Theme::Dark, "{theme:?}");
        shown.answer("Save");
        assert_eq!(is_dark(), theme == Theme::Dark, "{theme:?}");
        assert_eq!(shown.saved_settings().theme, theme);
    }
}

#[gtk::test]
fn showing_tags_does_not_move_the_list() {
    let names: Vec<_> = (100..200)
        .map(|number| format!("root/{number}.txt"))
        .collect();
    let shown = Shown::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    shown.open_collection("root");
    shown.click(&[], "101.txt");
    let view = shown.view();
    let scroller = view.area().downcast::<gtk::ScrolledWindow>().unwrap();
    for offset in [1000.0, 2000.0] {
        scroller.vadjustment().set_value(offset);
        settle(&shown.window);
        assert_eq!(view.scroll_offset(), offset);
        shown.command("show-tags");
        settle(&shown.window);
        assert_eq!(view.scroll_offset(), offset);
        assert!(shown.has_keyboard_in_files());
    }
}
