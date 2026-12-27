//! Відкрита колекція в головному вікні: індекс, теги, мініатюри, дублікати, пошук.

use std::fs;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use cv_app::dialogs::SHOW_DELAY;
use cv_app::widgets::icon::Icon;
use cv_app::widgets::{Choice, SearchChip, SliderField, TagField, icon};
use cv_collection::error::Error;
use cv_collection::operation::{Change, Operation, Outcome, StepPlan, WAITING_MESSAGE};
use cv_core::cancel::Cancel;
use cv_core::settings::Settings;
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;

use crate::screen::{all, button, find, has_tooltip, key, pause, settle, wait_until, with_tooltip};
use crate::shown::{Field, Shown, create, settings};

/// Зображення, на якому кожен стовпчик має свою яскравість: різні візерунки — різні хеші.
pub(crate) fn paint(path: &str, pattern: impl Fn(usize, usize) -> u8) {
    const SIDE: usize = 64;
    let pixels: Vec<_> = (0..SIDE * SIDE)
        .flat_map(|index| [pattern(index % SIDE, index / SIDE); 3])
        .collect();
    let side = i32::try_from(SIDE).unwrap();
    let pixels = glib::Bytes::from_owned(pixels);
    gdk::MemoryTexture::new(side, side, gdk::MemoryFormat::R8g8b8, &pixels, SIDE * 3)
        .save_to_png(path)
        .unwrap();
}

/// Двоє однакових, одне інше й текст.
fn with_pictures() -> Shown {
    let shown = Shown::new(&["photos/notes.txt", "other/"]);
    let slope = |x: usize, _: usize| u8::try_from(x * 4).unwrap();
    paint(&shown.path("photos/a.png"), slope);
    paint(&shown.path("photos/b.png"), slope);
    paint(&shown.path("photos/c.png"), |x, y| {
        if (x / 8 + y / 16) % 2 == 0 { 230 } else { 20 }
    });
    shown.open_collection("photos");
    shown
}

/// Чекає, доки скінчиться створення мініатюр.
fn scan(shown: &Shown) {
    shown.command("generate");
    settle(&shown.window);
    assert!(wait_until(|| shown.is_enabled("generate")));
}

/// Діалог із таким заголовком.
fn dialog(shown: &Shown, title: &str) -> gtk::Window {
    let is_open = || {
        let dialog = shown.find_dialog();
        dialog.is_some_and(|dialog| dialog.title().is_some_and(|shown| shown == title))
    };
    assert!(wait_until(is_open), "вікна {title} немає");
    let dialog = shown.dialog();
    settle(&dialog);
    dialog
}

/// Знайдені назви за абеткою: схожі однаково йдуть як завгодно.
fn found(shown: &Shown) -> Vec<String> {
    let names = shown.names();
    let mut names: Vec<_> = names.split(' ').map(ToOwned::to_owned).collect();
    names.sort();
    names
}

fn chip(shown: &Shown) -> String {
    let chip: SearchChip = find(&shown.window);
    find::<gtk::Label>(&chip).label().into()
}

#[gtk::test]
fn an_open_collection_takes_the_whole_window_until_it_is_closed() {
    let shown = Shown::new(&["photos/sub/a.txt", "photos/b {#sea}.txt"]);
    let has_tool = |tip: &str| has_tooltip(&shown.window, tip);
    let has_icon = |icon: Icon| {
        let icons = all::<gtk::Image>(&shown.window);
        icons
            .iter()
            .any(|image| image.is_mapped() && image.icon_name().as_deref() == Some(icon.name()))
    };
    assert!(!has_tool("Show tags in names"));
    assert!(has_icon(icon::OPEN_COLLECTION) && !has_icon(icon::CLOSE_COLLECTION));
    assert!(!shown.is_enabled("close-collection"));
    shown.screen.click_with(&[], 3, &shown.cell("photos"));
    assert!(!shown.menu().contains("Add tags"));

    shown.open_collection("photos");
    assert!(has_tool("Show tags in names"));
    assert!(has_icon(icon::CLOSE_COLLECTION) && !has_icon(icon::OPEN_COLLECTION));
    assert!(has_tool(
        "Generate thumbnails and hashes (current folder and subfolders)"
    ));
    assert!(!has_tool("Quick Access"));
    assert!(!shown.is_enabled("open-collection"));
    // Минуле лишилося за межами колекції, і вийти з неї нікуди.
    assert!(!shown.is_enabled("go-back"));
    shown.type_into(Field::Path, &shown.path(""));
    assert!(
        shown
            .dialog_text()
            .contains("is outside the open collection")
    );
    shown.answer("OK");
    shown.screen.click_with(&[], 3, &shown.cell("sub"));
    assert!(
        shown
            .menu()
            .contains("Rename, Add tags, This is…, Properties")
    );

    shown.open("sub");
    shown.wait_folder("photos/sub");
    shown.screen.press_with(&[key::ALT], u32::from('q'));
    assert!(wait_until(|| shown.window.collection().is_none()));
    assert!(wait_until(|| shown.is_enabled("open-collection")));
    assert_eq!(shown.names(), "a.txt");
    assert!(!has_tool("Show tags in names"));
    shown.type_into(Field::Path, &shown.path(""));
    shown.wait_folder("");
}

#[gtk::test]
fn a_folder_that_cannot_be_a_collection_is_explained() {
    let shown = Shown::new(&["a.txt"]);
    let opening = glib::spawn_future_local({
        let (window, root) = (shown.window.clone(), shown.path("missing"));
        async move { window.open_collection(&root).await }
    });
    assert_eq!(shown.dialog_text(), "The collection folder cannot be read.");
    shown.answer("OK");
    assert!(!glib::MainContext::default().block_on(opening).unwrap());
    assert!(shown.window.collection().is_none());
    assert_eq!(shown.window.directory(), shown.path(""));
}

#[gtk::test]
fn search_by_name_looks_into_the_index() {
    let shown = Shown::new(&["photos/deep/cat.txt", "photos/dog.txt"]);
    shown.open_collection("photos");
    create(shown.folder.path(), "photos/late/cat 2.txt");
    fs::remove_file(shown.path("photos/dog.txt")).unwrap();

    // Нового в індексі ще немає, а видаленого на диску вже немає.
    shown.search("cat");
    assert_eq!(shown.names(), "cat.txt");
    shown.window.shown_files().select_all();
    shown.wait_status("1 item | 1 item selected · 19 B | deep/cat.txt");
    shown.search("dog");
    assert_eq!(shown.names(), "");
    shown.command("close-search");
    shown.wait_folder("photos");

    shown.screen.press_with(&[key::CTRL], u32::from('r'));
    shown.wait_names("deep late");
    shown.search("cat");
    assert_eq!(shown.names(), "cat.txt cat 2.txt");
}

#[gtk::test]
fn search_in_a_link_leading_outside_walks_the_disk() {
    let shown = Shown::new(&["outside/cat.txt", "photos/inside/cat.txt"]);
    let link = shown.path("photos/link");
    std::os::unix::fs::symlink(shown.path("outside"), &link).unwrap();
    std::os::unix::fs::symlink(shown.path("photos/inside"), shown.path("photos/same")).unwrap();
    shown.open_collection("photos");
    for folder in ["link", "same"] {
        shown.open(folder);
        shown.wait_folder(&format!("photos/{folder}"));
        shown.search("cat");
        let files = shown.window.shown_files();
        let found: Vec<_> = (0..files.n_items())
            .filter_map(|position| files.entry(position))
            .map(|entry| entry.path())
            .collect();
        assert_eq!(found, [shown.path(&format!("photos/{folder}/cat.txt"))]);
        shown.command("close-search");
        shown.wait_folder(&format!("photos/{folder}"));
        shown.command("go-up");
        shown.wait_folder("photos");
    }
}

#[gtk::test]
fn closing_a_collection_leaves_its_search_results() {
    let shown = Shown::new(&["photos/a.txt", "photos/sub/a.txt"]);
    shown.open_collection("photos");
    shown.command("new-file");
    shown.dialog();
    shown.screen.press(key::ENTER);
    shown.wait_names("sub a.txt New File");
    shown.search("a.txt");
    shown.window.shown_files().select_all();
    settle(&shown.window);
    shown.command("close-collection");
    shown.wait_folder("photos");
    shown.wait_names(".collection sub a.txt New File");
    assert_eq!(shown.selected(), "");
    // Без колекції це вже не оновило б її індексу.
    shown.command("undo");
    pause(Duration::from_millis(200));
    assert!(shown.exists("photos/New File"));
}

#[gtk::test]
fn nothing_changes_files_while_a_collection_closes() {
    let shown = Shown::new(&["photos/a.txt"]);
    shown.open_collection("photos");
    shown.command("new-file");
    shown.dialog();
    shown.screen.press(key::ENTER);
    shown.wait_names("a.txt New File");

    // Крок, на який закриття чекає.
    let host = Arc::clone(shown.window.host());
    let plan = StepPlan {
        change: Change::Created(shown.path("photos/slow.txt")),
        partly: false,
    };
    let (started, has_started) = mpsc::channel();
    let (finish, may_finish) = mpsc::channel::<()>();
    let slow = thread::spawn(move || {
        Operation::run(&host, plan, &mut |_| (), &Cancel::new(), || {
            started.send(()).unwrap();
            may_finish.recv().unwrap();
            Ok::<_, Error>(Outcome::Done)
        })
        .unwrap();
    });
    has_started.recv().unwrap();

    let close_and_undo = || {
        shown.command("close-collection");
        shown.command("undo");
        assert!(!shown.is_enabled("close-collection"));
        assert!(
            shown
                .status()
                .contains("Wait until the collection is closed.")
        );
        assert!(!shown.is_enabled("generate"));
        assert!(shown.dialog().is_modal());
        assert_eq!(shown.dialog_text(), WAITING_MESSAGE);
    };
    // Скасоване закриття лишає все, як було, і знайдене теж.
    shown.search("a.txt");
    close_and_undo();
    shown.answer("Cancel");
    assert!(wait_until(|| shown.is_enabled("close-collection")));
    assert!(shown.window.collection().is_some());
    assert!(!shown.status().contains("Wait"));
    assert!(shown.is_enabled("close-search"));

    close_and_undo();
    finish.send(()).unwrap();
    slow.join().unwrap();
    assert!(wait_until(|| shown.window.collection().is_none()));
    assert!(wait_until(|| shown.find_dialog().is_none()));
    shown.command("undo");
    pause(Duration::from_millis(200));
    assert!(shown.exists("photos/New File"));
    assert!(!shown.status().contains("Wait"));
}

#[gtk::test]
fn what_goes_on_while_a_collection_closes_does_not_outlive_it() {
    const COUNT: usize = 3000;
    let shown = Shown::new(&["photos/sub/"]);
    for index in 0..COUNT {
        fs::write(shown.path(&format!("photos/sub/{index}.txt")), "").unwrap();
    }
    shown.open_collection("photos");
    shown.open("sub");
    shown.wait_folder("photos/sub");
    shown.window.shown_files().select_all();
    shown.command("copy");
    shown.command("go-up");
    shown.wait_folder("photos");
    shown.command("paste");
    // Закриття чекає на крок копіювання, і вікно пошуку ще встигає відкритися.
    settle(&shown.window);
    for command in ["close-collection", "focus-search", "focus-search"] {
        shown.window.lookup_action(command).unwrap().activate(None);
    }
    let copied = || fs::read_dir(shown.path("photos")).unwrap().count() - 2;
    assert!(wait_until(|| shown.window.collection().is_none()));
    assert!(wait_until(|| copied() == COUNT));
    assert!(wait_until(|| shown.find_dialog().is_none()));

    // Копіювання скінчилося вже без колекції, але скасувати його не можна: файли, скопійовані до
    // закриття, лишилися б в індексі.
    pause(Duration::from_millis(200));
    shown.command("undo");
    pause(Duration::from_millis(500));
    assert_eq!(copied(), COUNT);
}

#[gtk::test]
fn tags_are_written_into_names() {
    let shown = Shown::new(&["photos/a {#sea #sun}.txt", "photos/b.txt", "photos/c.txt"]);
    shown.open_collection("photos");
    shown.click(&[], "a.txt");
    shown.click(&[key::CTRL], "b.txt");
    shown.screen.press_with(&[key::CTRL], u32::from('t'));
    let tags: TagField = find(&dialog(&shown, "Select tags"));
    assert_eq!(tags.chosen(), ["sea", "sun"]);
    tags.set_chosen(vec!["sun".to_owned(), "Winter".to_owned()]);
    shown.answer("Continue");
    shown.wait_names("a {#sun #winter}.txt b {#winter}.txt c.txt");
    shown.wait_selected("a {#sun #winter}.txt b {#winter}.txt");
    let collection = shown.window.collection().unwrap();
    assert!(wait_until(|| collection.all_tags().unwrap()[0] == "winter"));

    // Усе — одним кроком.
    shown.command("undo");
    shown.wait_names("a {#sea #sun}.txt b.txt c.txt");

    // Кнопку натискають і тоді, коли тег ще не підтверджено.
    shown.click(&[], "b.txt");
    shown.command("edit-tags");
    dialog(&shown, "Select tags");
    shown.screen.type_text("new");
    shown.answer("Continue");
    shown.wait_names("a {#sea #sun}.txt b {#new}.txt c.txt");
}

#[gtk::test]
fn a_tag_no_file_has_any_more_is_still_suggested() {
    let shown = Shown::new(&["photos/a {#winter}.txt", "photos/b.txt"]);
    shown.open_collection("photos");
    shown.click(&[], "a.txt");
    shown.command("edit-tags");
    let tags: TagField = find(&dialog(&shown, "Select tags"));
    tags.set_chosen(Vec::new());
    shown.answer("Continue");
    shown.wait_names("a.txt b.txt");

    shown.click(&[], "b.txt");
    shown.command("edit-tags");
    let tags: TagField = find(&dialog(&shown, "Select tags"));
    shown.screen.type_text("wint");
    shown.screen.press(key::DOWN);
    shown.screen.press(key::ENTER);
    assert!(wait_until(|| tags.chosen() == ["winter"]));
    shown.answer("Cancel");

    // Перший раз — у пошук теки, другий — у вікно пошуку.
    shown.command("focus-search");
    shown.command("focus-search");
    let tags: TagField = find(&dialog(&shown, "Search"));
    shown.screen.click(&tags);
    shown.screen.type_text("wint");
    shown.screen.press(key::DOWN);
    shown.screen.press(key::ENTER);
    assert!(wait_until(|| tags.chosen() == ["winter"]));
}

#[gtk::test]
fn tags_in_names_are_hidden_until_asked_for() {
    let shown = Shown::with(
        &["photos/a {#sea}.txt"],
        Settings {
            show_tags_in_names: false,
            ..settings()
        },
    );
    let texts = || {
        settle(&shown.window);
        let labels = all::<gtk::Inscription>(&shown.view());
        labels
            .into_iter()
            .filter_map(|text| text.text())
            .collect::<Vec<_>>()
    };
    let has = |text: &str| texts().iter().any(|shown| shown == text);
    // Поза колекцією тег — просто частина назви.
    shown.open("photos");
    shown.wait_folder("photos");
    assert!(has("a {#sea}.txt"));

    shown.open_collection("photos");
    assert!(wait_until(|| has("a.txt")));
    shown.command("show-tags");
    assert!(wait_until(|| has("a {#sea}.txt")));
    assert!(shown.window.settings().show_tags_in_names);
}

#[gtk::test]
fn thumbnails_appear_and_duplicates_are_found() {
    let shown = with_pictures();
    let service = shown.path("photos/.collection/thubmnails");
    scan(&shown);
    assert_eq!(fs::read_dir(&service).unwrap().count(), 3);
    assert!(shown.find_dialog().is_none());

    shown.command("find-duplicates");
    let options = dialog(&shown, "Find duplicates");
    assert!(all::<Choice>(&options)[1].buttons()[0].is_active());
    shown.answer("Search");
    shown.wait_found("Searching finished");
    assert_eq!(found(&shown), ["a.png", "b.png"]);
    assert_eq!(chip(&shown), "[duplicates ≤0] · 2");

    // Чого ще не рахували, те й не порівняти. Показане рахується саме, тож новий файл — у теці.
    shown.command("close-search");
    shown.wait_folder("photos");
    fs::create_dir(shown.path("photos/sub")).unwrap();
    paint(&shown.path("photos/sub/d.png"), |_, y| {
        u8::try_from(y * 4).unwrap()
    });
    shown.command("sync");
    shown.wait_names("sub a.png b.png c.png notes.txt");
    shown.command("find-duplicates");
    dialog(&shown, "Find duplicates");
    shown.answer("Search");
    shown.wait_found("Searching finished, 1 images and videos without hash were skipped");
}

#[gtk::test]
fn the_duplicates_window_opens_as_it_was_left() {
    let shown = with_pictures();
    shown.command("find-duplicates");
    let options = dialog(&shown, "Find duplicates");
    all::<SliderField>(&options)[0].set_value(4);
    shown.screen.click(&all::<Choice>(&options)[0].buttons()[1]);
    shown.answer("Cancel");
    assert_eq!(shown.window.directory(), shown.path("photos"));

    shown.command("find-duplicates");
    let options = dialog(&shown, "Find duplicates");
    assert_eq!(all::<SliderField>(&options)[0].value(), 4);
    let choices = all::<Choice>(&options);
    assert_eq!((choices[0].selected(), choices[1].selected()), (1, 0));
    // Без миші: від повзунка Tab веде до груп, далі — до того, де шукати.
    shown.screen.press(key::TAB);
    shown.screen.press(key::LEFT);
    shown.screen.press(key::TAB);
    shown.screen.press(key::RIGHT);
    assert!(wait_until(
        || choices[0].selected() == 0 && choices[1].selected() == 1
    ));
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| shown.find_dialog().is_none()));
}

#[gtk::test]
fn a_file_is_a_sample_for_the_whole_collection() {
    let shown = with_pictures();
    scan(&shown);
    shown.screen.click_with(&[], 3, &shown.cell("notes.txt"));
    let menu = shown.menu();
    assert!(menu.contains("Add tags") && !menu.contains("Find duplicates"));

    shown.click(&[], "a.png");
    shown.command("find-similar");
    let search = dialog(&shown, "Search");
    assert!(all::<Choice>(&search)[1].buttons()[1].is_active());
    let slider = all::<SliderField>(&search)[0].clone();
    assert!(wait_until(|| slider.is_sensitive()));
    shown.screen.press(key::ENTER);
    shown.wait_found("Searching finished");
    assert_eq!(found(&shown), ["a.png", "b.png"]);
    assert_eq!(chip(&shown), "[image] · 2");

    // Вікно лишається. Файл із головного вікна можна кинути й на нього.
    assert!(search.is_mapped());
    shown.command("close-search");
    shown.wait_folder("photos");
    shown.drag(&[], &shown.cell("c.png"), search.upcast_ref());
    let has_sample = || {
        all::<gtk::Label>(&search)
            .iter()
            .any(|label| label.label() == "c.png")
    };
    assert!(wait_until(has_sample));

    shown.command("close-collection");
    assert!(wait_until(|| shown.find_dialog().is_none()));
}

#[gtk::test]
fn the_search_window_opens_from_the_search_field_and_follows_the_folder() {
    let shown = Shown::new(&["photos/cat.txt", "photos/sub/cat 2.txt"]);
    let ask = || shown.screen.press_with(&[key::CTRL], u32::from('f'));
    ask();
    ask();
    pause(Duration::from_millis(100));
    // Поза колекцією такого вікна немає.
    assert!(shown.find_dialog().is_none());
    shown.open_collection("photos");
    ask();
    ask();
    let search = dialog(&shown, "Search");
    let scope = all::<Choice>(&search)[1].clone();
    shown.screen.type_text("cat");
    shown.screen.press(key::ENTER);
    shown.wait_found("Searching finished");
    assert_eq!(shown.names(), "cat.txt cat 2.txt");
    assert!(shown.has_keyboard_in_files());
    shown.screen.focus(shown.window.upcast_ref());
    shown.command("close-search");
    shown.wait_folder("photos");

    // Поточна тека — та, яку видно, коли шукають.
    let opening = glib::spawn_future_local({
        let (window, folder) = (shown.window.clone(), shown.path("photos/sub"));
        async move { window.open_directory(&folder).await }
    });
    assert!(glib::MainContext::default().block_on(opening).unwrap());
    shown.wait_folder("photos/sub");
    shown.screen.click(&button(&shown.dialog(), "Search"));
    shown.wait_found("Searching finished");
    assert_eq!(shown.names(), "cat 2.txt");

    // Повзунки й перемикачі наступного вікна — як у цьому.
    shown.screen.click(&scope.buttons()[1]);
    assert!(wait_until(|| scope.selected() == 1));
    with_tooltip(&shown.window, "Sort by").grab_focus();
    assert!(!shown.has_keyboard_in_files());
    shown.screen.press(key::ESCAPE);
    assert!(wait_until(|| shown.find_dialog().is_none()));
    assert!(shown.has_keyboard_in_files());
    shown.command("close-search");
    shown.wait_folder("photos/sub");
    shown.command("focus-search");
    shown.command("focus-search");
    let search = dialog(&shown, "Search");
    assert_eq!(all::<Choice>(&search)[1].selected(), 1);
}

#[gtk::test]
fn closing_a_collection_stops_making_thumbnails_silently() {
    let shown = with_pictures();
    for index in 0..300 {
        fs::copy(
            shown.path("photos/c.png"),
            shown.path(&format!("photos/{index}.png")),
        )
        .unwrap();
    }
    shown.command("sync");
    assert!(wait_until(|| shown.window.shown_files().n_items() == 304));
    shown.command("generate");
    shown.command("close-collection");
    assert!(wait_until(|| shown.window.collection().is_none()));
    pause(SHOW_DELAY * 2);
    assert!(shown.find_dialog().is_none());

    // Нове сканування починається одразу.
    shown.open_collection("photos");
    assert!(shown.is_enabled("generate"));
}
