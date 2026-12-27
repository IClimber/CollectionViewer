//! Рядок шляху: перехід на теку клацом і набір шляху.

use cv_app::tokens::SPACE_2;
use cv_app::widgets::{PathBar, StatusBar, button, icon, stack};
use cv_desktop::places::Place;
use gtk::prelude::*;

use crate::screen::{
    self, Screen, all, find, key, pause, settle, wait_until, with_class, with_tooltip,
};
use crate::shown::{Field, Shown};

fn show_folder(bar: &PathBar, directory: &str) {
    let start = Place {
        path: "/a".to_owned(),
        name: "Start".to_owned(),
    };
    bar.show_folder(directory, &[(start, icon::DRIVE)]);
}

/// Рядок такої ширини зі шляхом від `/a`; клавіатура — на кнопці під ним.
fn show_path(directory: &str, width: i32) -> (PathBar, gtk::Window) {
    let bar = PathBar::default();
    show_folder(&bar, directory);
    bar.set_size_request(width, -1);
    bar.set_halign(gtk::Align::Start);
    let page = stack(gtk::Orientation::Vertical, &[]);
    let below = button("Below");
    page.append(&bar);
    page.append(&below);
    let window = Screen::get().show(&page);
    below.grab_focus();
    settle(&window);
    (bar, window)
}

/// Чи поточна тека вся на екрані, біля правого краю.
fn is_at_end(bar: &PathBar) -> bool {
    settle(bar);
    let current = with_class(bar, "current").compute_bounds(bar).unwrap();
    let left = f64::from(bar.width()) - f64::from(current.x() + current.width());
    (0.0..f64::from(SPACE_2)).contains(&left)
}

fn folder(shown: &Shown, name: &str) -> gtk::Button {
    screen::button(&shown.path_bar(), name)
}

#[gtk::test]
fn a_click_on_a_folder_of_the_path_opens_it() {
    let shown = Shown::new(&["a/b/c/", "a/other/"]);
    shown.type_into(Field::Path, &shown.path("a/b/c"));
    shown.wait_folder("a/b/c");
    assert_eq!(shown.path_text(), "b / c");

    // Виділено теку, через яку сюди піднялися.
    shown.screen.click(&folder(&shown, "a"));
    shown.wait_folder("a");
    shown.wait_selected("b");
    assert!(shown.path_text().ends_with(" / a"));
    assert!(shown.has_keyboard_in_files());

    shown.command("go-back");
    shown.wait_folder("a/b/c");
}

#[gtk::test]
fn a_click_beside_the_folders_or_on_the_current_one_starts_typing() {
    let shown = Shown::new(&["dir/"]);
    shown.open("dir");
    shown.wait_folder("dir");
    assert!(shown.has_keyboard_in_files());
    let bar = shown.path_bar();
    let size = (bar.width(), bar.height());
    let starts: [(&str, &dyn Fn()); 3] = [
        ("порожнє місце", &|| shown.edit_path()),
        ("поточна тека", &|| {
            shown.screen.click(&folder(&shown, "dir"));
        }),
        ("Ctrl+L", &|| {
            shown.screen.press_with(&[key::CTRL], u32::from('l'));
        }),
    ];
    for (name, start) in starts {
        start();
        assert!(bar.is_editing(), "{name}");
        settle(&shown.window);
        assert_eq!((bar.width(), bar.height()), size, "{name}");
        let input = bar.field().input();
        assert_eq!(input.text(), shown.path("dir"), "{name}");
        assert_eq!(input.selection_bounds(), None, "{name}");
        // Курсор у кінці.
        shown.screen.type_text("x");
        assert_eq!(input.text(), format!("{}x", shown.path("dir")), "{name}");
        shown.screen.press(key::ESCAPE);
        assert!(!bar.is_editing(), "{name}");
        assert!(shown.has_keyboard_in_files(), "{name}");
        assert!(shown.path_text().ends_with(" / dir"), "{name}");
    }
    assert_eq!(shown.window.directory(), shown.path("dir"));
}

#[gtk::test]
fn cancel_and_a_click_where_nobody_takes_the_keyboard_bring_the_folders_back() {
    let shown = Shown::new(&["a.txt"]);
    let bar = shown.path_bar();
    shown.edit_path();
    shown.screen.click(&with_tooltip(&bar, "Cancel"));
    assert!(wait_until(|| !bar.is_editing()));
    assert!(shown.has_keyboard_in_files());

    shown.edit_path();
    shown.screen.click(&find::<StatusBar>(&shown.window));
    assert!(!bar.is_editing());
    assert!(shown.has_keyboard_in_files());

    // У порожній теці клавіатурі теж є куди піти.
    let empty = Shown::new(&[]);
    empty.edit_path();
    empty.screen.press(key::ESCAPE);
    assert!(!empty.path_bar().is_editing());
}

#[gtk::test]
fn the_folders_stay_when_the_same_folder_is_read_again() {
    let shown = Shown::new(&["a.txt"]);
    let before = shown.path_folders();
    shown.command("reload");
    pause(std::time::Duration::from_millis(100));
    assert_eq!(shown.path_folders(), before);
}

#[gtk::test]
fn the_path_of_a_collection_starts_from_its_folder() {
    let shown = Shown::new(&["photos/sub/"]);
    shown.open_collection("photos");
    assert_eq!(shown.path_text(), "photos");
    shown.open("sub");
    shown.wait_folder("photos/sub");
    assert_eq!(shown.path_text(), "photos / sub");
    assert_eq!(shown.path_folders().len(), 2);

    // Клавіатура була на теці, якої в новому шляху вже немає.
    shown.path_folders()[0].grab_focus();
    shown.command("close-collection");
    assert!(wait_until(|| shown.path_folders().len() > 2));
    assert!(shown.has_keyboard_in_files());
}

#[gtk::test]
fn the_path_starts_from_the_home_folder() {
    let shown = Shown::new(&[]);
    let home = gtk::glib::home_dir();
    shown.type_into(Field::Path, home.to_str().unwrap());
    assert!(wait_until(|| shown.path_text() == "Home"));
    assert_eq!(
        shown.path_folders()[0].tooltip_text().as_deref(),
        home.to_str()
    );
}

#[gtk::test]
fn the_state_of_a_search_stands_in_place_of_the_folders() {
    let shown = Shown::new(&["dir/found.txt"]);
    shown.open("dir");
    shown.wait_folder("dir");
    shown.search("found");
    assert_eq!(shown.path_text(), "Searching finished");

    // Набирати починають від теки, у якій шукали.
    shown.edit_path();
    assert_eq!(shown.field(Field::Path).text(), shown.path("dir"));
    shown.screen.press(key::ESCAPE);
    assert_eq!(shown.path_text(), "Searching finished");

    shown.command("go-back");
    shown.wait_folder("dir");
    assert!(shown.path_text().ends_with(" / dir"));
}

#[gtk::test]
fn a_file_dropped_on_a_folder_of_the_path_goes_into_it() {
    let shown = Shown::new(&["a.txt", "dir/b.txt"]);
    shown.open("dir");
    shown.wait_folder("dir");
    let above = shown.path_folders();
    let above = &above[above.len() - 2];
    shown.drag(&[], &shown.cell("b.txt"), above.upcast_ref());
    assert!(wait_until(
        || shown.exists("b.txt") && !shown.exists("dir/b.txt")
    ));
    assert_eq!(shown.window.directory(), shown.path("dir"));
}

#[gtk::test]
fn a_path_that_does_not_fit_shows_its_end_and_scrolls_by_the_wheel() {
    let long = "a rather long name of a folder with many words in it";
    let directory = format!("/a/{long}/{long}/{long}/current");
    let (bar, window) = show_path(&directory, 300);
    assert_eq!(bar.width(), 300);
    assert!(is_at_end(&bar));
    let names: Vec<_> = all::<gtk::Label>(&bar)
        .into_iter()
        .filter(|label| label.label() == long)
        .collect();
    assert!(names.iter().all(|label| label.layout().is_ellipsized()));

    let screen = Screen::get();
    screen.turn_wheel(&[], &bar, -2);
    assert!(!is_at_end(&bar));
    screen.turn_wheel(&[], &bar, 20);
    assert!(is_at_end(&bar));

    // Інша тека — знову кінець її шляху.
    screen.turn_wheel(&[], &bar, -2);
    show_folder(&bar, &format!("{directory}/deeper folder"));
    settle(&window);
    assert!(is_at_end(&bar));
    window.destroy();
}

#[gtk::test]
fn names_are_whole_when_there_is_room() {
    let (bar, window) = show_path("/a/a rather long name of a folder/current", 900);
    for label in all::<gtk::Label>(&bar) {
        assert!(!label.layout().is_ellipsized(), "{}", label.label());
    }
    window.destroy();
}

#[gtk::test]
fn a_click_on_a_file_while_typing_does_not_scroll_the_list() {
    let names: Vec<String> = (100..200).map(|number| format!("{number}.txt")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let shown = Shown::new(&names);
    // Клавіатура лишилася на файлі, з якого виділення зняли.
    shown.click(&[], "100.txt");
    shown.click(&[key::CTRL], "101.txt");
    shown.click(&[key::CTRL], "101.txt");
    shown.screen.turn_wheel(&[], &shown.view(), 10);
    settle(&shown.window);
    let scroll = shown.view().scroll_offset();
    assert!(scroll > 0.0);

    let view = shown.view();
    let (x, y) = (view.width() / 2, view.height() / 2);
    shown.edit_path();
    shown.screen.click_into(1, &view, x, y);
    settle(&shown.window);
    assert!(!shown.path_bar().is_editing());
    assert!(!shown.selected().contains(' '));
    assert!((shown.view().scroll_offset() - scroll).abs() < 1.0);
}

#[gtk::test]
fn a_long_state_of_a_search_shows_its_beginning() {
    let (bar, window) = show_path("/a", 200);
    bar.show_status("Searching finished, 12 images and videos without hash were skipped");
    settle(&window);
    let status = with_class(&bar, "search-status").compute_bounds(&bar);
    assert!(status.unwrap().x() >= 0.0);
    window.destroy();
}
