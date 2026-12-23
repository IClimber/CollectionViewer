//! Люди в колекції: вікна «People» й «People in photo», «This is…», фото людини.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use cv_app::widgets::entry::PersonTile;
use cv_app::widgets::{Choice, FacePhoto, Picture, StatusBar, TextField};
use cv_collection::collection::{Collection, Computed, FileStamp};
use cv_collection::people::{Person, Regroup};
use cv_core::cancel::Cancel;
use cv_fixtures::faces::{Vector, face, like};
use cv_media::faces::{Bounds, Face};
use gtk::prelude::*;
use gtk::{gdk, glib};
use rusqlite::Connection;

use crate::screen::{
    all, button, caption, choose, descendants, dialog_of, find, key, menu_item, menu_items,
    open_menu, pause, popovers, says, settle, text_of, wait_until, with_class, with_tooltip,
};
use crate::shown::{Shown, create};

/// Одноколірне зображення: аватарка чи фото.
fn picture(width: i32, height: i32) -> Vec<u8> {
    let bytes = usize::try_from(width * height * 3).unwrap();
    let pixels = glib::Bytes::from_owned(vec![160_u8; bytes]);
    let stride = usize::try_from(width * 3).unwrap();
    gdk::MemoryTexture::new(width, height, gdk::MemoryFormat::R8g8b8, &pixels, stride)
        .save_to_png_bytes()
        .to_vec()
}

fn found(x: f32, vector: &Vector) -> Face {
    Face {
        bounds: Bounds {
            x,
            y: 0.1,
            width: 0.2,
            height: 0.2,
        },
        landmarks: [[0.0; 2]; 5],
        score: 0.9,
        size: 120,
        vector: *vector,
        avatar: picture(16, 16),
    }
}

/// Головне вікно з колекцією `photos`, у якій знайдено обличчя, і вікна про людей.
struct People(Shown);

impl People {
    fn new() -> Self {
        let shown = Shown::new(&["photos/notes.txt"]);
        shown.open_collection("photos");
        Self(shown)
    }

    fn collection(&self) -> Arc<Collection> {
        self.0.window.collection().unwrap()
    }

    /// Звіряє колекцію з диском, доки в ній не з'явиться цей файл.
    fn sync(&self, name: &str) {
        self.0.command("sync");
        let (path, collection) = (self.0.path(&format!("photos/{name}")), self.collection());
        assert!(wait_until(|| collection.find(&path).unwrap().is_some()));
        assert!(wait_until(|| self.0.is_enabled("sync")));
    }

    fn commit(&self, name: &str, faces: Vec<Face>) {
        let path = self.0.path(&format!("photos/{name}"));
        let computed = Computed {
            faces: Some(faces),
            ..Computed::default()
        };
        let stamp = FileStamp::of(Path::new(&path)).unwrap();
        let collection = self.collection();
        assert!(collection.commit_media(&path, stamp, computed).unwrap());
        collection.flush_scan_results();
    }

    /// Стільки фото `prefix0.jpg`, `prefix1.jpg`…, на кожному одне обличчя; повертає обличчя.
    fn photos(&self, prefix: &str, count: u64, vector: impl Fn(u64) -> Vector) -> Vec<i64> {
        let names: Vec<_> = (0..count).map(|n| format!("{prefix}{n}.jpg")).collect();
        for name in &names {
            create(self.0.folder.path(), &format!("photos/{name}"));
        }
        self.sync(names.last().unwrap());
        for (name, number) in names.iter().zip(0..) {
            self.commit(name, vec![found(0.1, &vector(number))]);
        }
        names.iter().map(|name| self.face_on(name)).collect()
    }

    /// Фото людини номер `person`.
    fn photos_of(&self, prefix: &str, person: u64, count: u64) -> Vec<i64> {
        self.photos(prefix, count, |n| face(person, 100 + n, 0.05))
    }

    fn face_on(&self, name: &str) -> i64 {
        let path = self.0.path(&format!("photos/{name}"));
        self.collection().photo_faces(&path).unwrap()[0].face
    }

    fn group(&self) {
        self.collection()
            .group_faces(Regroup::All, &Cancel::new(), &|_| ())
            .unwrap();
    }

    /// Хто в колекції: `ім'я:фото`.
    fn stored(&self) -> Vec<String> {
        let mut persons = self.collection().persons().unwrap();
        persons.sort_by_key(|person| person.id);
        let texts = persons.iter().map(|person| {
            let name = person.name.as_deref().unwrap_or("?");
            format!("{name}:{}", person.photos)
        });
        texts.collect()
    }

    fn first(&self) -> Person {
        let persons = self.collection().persons().unwrap();
        persons.into_iter().min_by_key(|person| person.id).unwrap()
    }

    fn first_unnamed(&self) -> i64 {
        let persons = self.collection().persons().unwrap();
        let unnamed = persons.iter().find(|person| person.name.is_none());
        unnamed.unwrap().id
    }

    fn name_first(&self, name: &str) -> i64 {
        let person = self.first();
        self.collection().rename_person(person.id, name).unwrap();
        person.id
    }

    // ---- Вікно «People» ----

    /// Каже, хто на виділених фото; `answer` — що на це відповідають.
    fn assign(&self, name: &str, answer: &str) {
        let shown = &self.0;
        shown.command("assign-person");
        let dialog = shown.dialog();
        assert_eq!(dialog.title().unwrap(), "This is");
        assert!(!button(&dialog, "Continue").is_sensitive());
        shown.screen.type_text(name);
        settle(&dialog);
        shown.screen.press(key::ENTER);
        assert!(wait_until(|| shown.find_dialog().as_ref() != Some(&dialog)));
        assert_eq!(shown.dialog_text(), answer);
        shown.answer("OK");
    }

    fn open(&self) -> Opened<'_> {
        self.0.command("people");
        let window = self.0.dialog();
        assert_eq!(window.title().unwrap(), "People");
        settle(&window);
        Opened {
            people: self,
            window,
        }
    }
}

struct Opened<'a> {
    people: &'a People,
    window: gtk::Window,
}

/// Відкриті повідомлення над вікном.
fn messages(owner: &gtk::Window) -> Vec<gtk::Window> {
    let windows = gtk::Window::list_toplevels().into_iter();
    windows
        .filter_map(|window| window.downcast::<gtk::Window>().ok())
        .filter(|window| window.is_mapped() && window.transient_for().as_ref() == Some(owner))
        .collect()
}

fn have_avatars(widgets: &[gtk::Widget]) -> bool {
    let mut avatars = widgets.iter().map(find::<Picture>);
    !widgets.is_empty() && avatars.all(|avatar| avatar.paintable().is_some())
}

/// Імена в списку діалогу.
fn names_in(dialog: &gtk::Window) -> String {
    let list: gtk::ListView = find(dialog);
    let labels = all::<gtk::Label>(&list);
    let names = labels.iter().map(|label| label.label().to_string());
    names.collect::<Vec<_>>().join(" ")
}

fn people_window() -> Option<gtk::Window> {
    let windows = gtk::Window::list_toplevels().into_iter();
    let mut windows = windows.filter_map(|window| window.downcast::<gtk::Window>().ok());
    windows.find(|window| window.title().is_some_and(|title| title == "People"))
}

impl Opened<'_> {
    fn tiles(&self) -> Vec<PersonTile> {
        let mut tiles = all::<PersonTile>(&self.window);
        tiles.retain(PersonTile::is_mapped);
        tiles
    }

    /// Показані люди: «Ann 3 photos».
    fn persons(&self) -> Vec<String> {
        let tiles = self.tiles();
        let texts = tiles.iter().map(|tile| {
            let tile = tile.upcast_ref();
            format!("{} {}", text_of(tile, "name"), text_of(tile, "count"))
        });
        texts.collect()
    }

    #[track_caller]
    fn wait_persons(&self, persons: &[&str]) {
        assert!(
            wait_until(|| self.persons() == persons),
            "очікувалося {persons:?}, а є {:?}",
            self.persons()
        );
        settle(&self.window);
    }

    #[track_caller]
    fn click(&self, held: &[u32], index: usize) {
        settle(&self.window);
        let tile = self.tiles()[index].clone();
        self.people.0.screen.click_with(held, 1, &tile);
        settle(&self.window);
    }

    /// Хто з показаних виділений.
    fn selected(&self) -> Vec<String> {
        let tiles = self.tiles();
        let selected = tiles.iter().filter(|tile| {
            let child = tile.parent().unwrap();
            child.state_flags().contains(gtk::StateFlags::SELECTED)
        });
        selected
            .map(|tile| text_of(tile.upcast_ref(), "name"))
            .collect()
    }

    fn faces(&self) -> Vec<gtk::Widget> {
        let widgets = descendants(self.window.upcast_ref());
        let faces = widgets
            .into_iter()
            .filter(|widget| widget.has_css_class("face") && widget.is_mapped());
        faces.collect()
    }

    /// З яких фото показані обличчя, за підказками.
    fn face_photos(&self) -> String {
        let faces = self.faces();
        let photos = faces.iter().map(|face| {
            let tip = face.tooltip_text().unwrap();
            tip.lines().next().unwrap().to_owned()
        });
        photos.collect::<Vec<_>>().join(" ")
    }

    #[track_caller]
    fn wait_faces(&self, photos: &str) {
        assert!(
            wait_until(|| self.face_photos() == photos),
            "очікувалося {photos}, а є {}",
            self.face_photos()
        );
        settle(&self.window);
    }

    #[track_caller]
    fn wait_face_count(&self, count: usize) {
        assert!(
            wait_until(|| self.faces().len() == count),
            "очікувалося {count}, а є {}",
            self.faces().len()
        );
        settle(&self.window);
    }

    fn selected_faces(&self) -> Vec<String> {
        let faces = self.faces();
        let selected = faces.iter().filter(|face| {
            let child = face.parent().unwrap();
            child.state_flags().contains(gtk::StateFlags::SELECTED)
        });
        selected
            .map(|face| {
                let tip = face.tooltip_text().unwrap();
                tip.lines().next().unwrap().to_owned()
            })
            .collect()
    }

    /// Перемикач вкладок правої панелі.
    fn tabs(&self) -> Choice {
        find(&self.window)
    }

    fn tab_names(&self) -> Vec<String> {
        let buttons = self.tabs().buttons();
        buttons
            .iter()
            .map(|button| find::<gtk::Label>(button).label().into())
            .collect()
    }

    #[track_caller]
    fn wait_tabs(&self, names: [&str; 2]) {
        assert!(
            wait_until(|| self.tab_names() == names),
            "очікувалося {names:?}, а є {:?}",
            self.tab_names()
        );
        settle(&self.window);
    }

    fn rows(&self) -> Vec<gtk::Widget> {
        rows(&self.window)
    }

    fn name_field(&self) -> TextField {
        all::<TextField>(&self.window).swap_remove(1)
    }

    /// Перша підказка під полем імені, якщо їх видно.
    fn suggested_name(&self) -> Option<String> {
        let popovers = all::<gtk::Popover>(&self.name_field());
        let shown = popovers.iter().find(|popover| popover.is_mapped());
        shown.map(|popover| find::<gtk::Label>(popover).label().into())
    }

    fn click_photo(&self, held: &[u32], photo: &str) {
        let faces = self.faces();
        let face = faces.iter().find(|face| {
            let tip = face.tooltip_text().unwrap();
            tip.lines().next() == Some(photo)
        });
        self.people.0.screen.click_with(held, 1, face.unwrap());
    }

    fn status(&self) -> String {
        settle(&self.window);
        let bar: StatusBar = find(&self.window);
        let labels = all::<gtk::Label>(&bar);
        let texts = labels
            .iter()
            .filter(|label| label.is_mapped() && !label.label().is_empty())
            .filter(|label| label.parent().as_ref() == Some(bar.upcast_ref()));
        texts
            .map(|label| label.label().to_string())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    #[track_caller]
    fn wait_status(&self, status: &str) {
        assert!(
            wait_until(|| self.status() == status),
            "очікувалося «{status}», а є «{}»",
            self.status()
        );
    }

    /// Питання, яке поставлено над вікном.
    fn question(&self) -> String {
        question(&self.window)
    }

    fn answer(&self, text: &str) {
        answer(self.people, &self.window, text);
    }

    fn press_button(&self, text: &str) {
        settle(&self.window);
        let mut buttons = all::<gtk::Button>(&self.window);
        buttons.retain(|button| button.is_mapped() && caption(button).as_deref() == Some(text));
        self.people.0.screen.click(&buttons[0]);
    }

    /// Відкриває меню правою кнопкою й повертає його пункти.
    fn menu(&self, widget: &gtk::Widget) -> Vec<String> {
        self.people.0.screen.click_with(&[], 3, widget);
        menu_items(&open_menu(&self.window))
    }

    fn choose(&self, item: &str) {
        choose(&self.people.0.screen, &self.window, item);
    }
}

fn rows(window: &gtk::Window) -> Vec<gtk::Widget> {
    let widgets = descendants(window.upcast_ref());
    let rows = widgets
        .into_iter()
        .filter(|widget| widget.has_css_class("avatar-row") && widget.is_mapped());
    rows.collect()
}

fn question(window: &gtk::Window) -> String {
    assert!(wait_until(|| dialog_of(window).is_some()), "питання немає");
    let dialog = dialog_of(window).unwrap();
    settle(&dialog);
    find::<gtk::Label>(&dialog).label().into()
}

fn answer(people: &People, window: &gtk::Window, text: &str) {
    let dialog = dialog_of(window).unwrap();
    people.0.screen.focus(&dialog);
    people.0.screen.click(&button(&dialog, text));
    assert!(wait_until(|| dialog_of(window).is_none()));
    people.0.screen.focus(window);
}

#[gtk::test]
fn groups_and_faces_of_the_selected_person_are_shown_with_avatars() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 4);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 4 photos", "Unnamed 3 photos"]);
    assert!(says(&opened.window, "Select a person to see their faces"));
    assert!(wait_until(|| {
        let tiles = opened.tiles();
        tiles.iter().all(|tile| tile.avatar().paintable().is_some())
    }));

    opened.click(&[], 0);
    opened.wait_tabs(["Faces · 4", "Suggestions · 0"]);
    opened.wait_face_count(4);
    assert!(says(&opened.window, "4 photos"));
    assert!(wait_until(|| {
        let faces = opened.faces();
        let mut avatars = faces.iter().map(find::<Picture>);
        avatars.all(|avatar| avatar.paintable().is_some())
    }));

    opened.click(&[key::CTRL], 1);
    assert!(says(&opened.window, "2 people selected"));
    assert_eq!(opened.faces().len(), 0);
    assert_eq!(opened.status(), "2 people · 2 selected");
}

#[gtk::test]
fn names_go_in_the_alphabetical_order_of_the_system_language() {
    let people = People::new();
    let names = ["Друг", "Вова", "Діма", "Віка"];
    for (name, person) in names.into_iter().zip(1..) {
        let faces = people.photos_of(&format!("p{person}-"), person, 3);
        let collection = people.collection();
        collection.assign_faces_to_name(&faces, name).unwrap();
    }
    let persons = people.collection().persons().unwrap();
    let shown: Vec<_> = persons
        .into_iter()
        .filter_map(|person| person.name)
        .collect();
    assert_eq!(shown, ["Віка", "Вова", "Діма", "Друг"]);
    let named = people.collection().named_persons().unwrap();
    let named: Vec<_> = named.into_iter().map(|(_, name)| name).collect();
    assert_eq!(named, shown);
}

#[gtk::test]
fn avatars_stay_after_switching_between_faces_and_suggestions() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    people.name_first("Ann");
    people.photos_of("late", 1, 3);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos", "Unnamed 3 photos"]);
    opened.click(&[], 0);
    opened.wait_tabs(["Faces · 3", "Suggestions · 1"]);
    for _ in 0..2 {
        assert!(wait_until(|| have_avatars(&opened.faces())));
        opened.press_button("Suggestions · 1");
        assert!(wait_until(|| have_avatars(&opened.rows())));
        opened.press_button("Faces · 3");
    }
}

#[gtk::test]
fn a_person_is_selected_even_while_people_keep_changing() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 3);
    people.group();
    let ann = people.name_first("Ann");
    let bob = people.first_unnamed();
    let collection = people.collection();
    let is_done = AtomicBool::new(false);
    thread::scope(|scope| {
        scope.spawn(|| {
            for number in 0.. {
                if is_done.load(Ordering::Relaxed) {
                    break;
                }
                collection
                    .rename_person(ann, &format!("Ann {number}"))
                    .unwrap();
            }
        });
        people.0.window.open_people(Some(bob));
        let opened = Opened {
            people: &people,
            window: people_window().unwrap(),
        };
        let is_selected = wait_until(|| opened.selected() == ["Unnamed"]);
        is_done.store(true, Ordering::Relaxed);
        assert!(is_selected);
    });
}

#[gtk::test]
fn every_message_about_unreadable_faces_can_be_closed() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    let ann = people.name_first("Ann");
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos"]);
    let database = Connection::open(people.0.path("photos/.collection/collection.db")).unwrap();
    database
        .execute_batch("ALTER TABLE faces RENAME COLUMN vector TO lost")
        .unwrap();
    opened.click(&[], 0);
    assert!(wait_until(|| messages(&opened.window).len() == 1));
    // Людей перечитано, і про нових теж є що сказати.
    people.collection().rename_person(ann, "Anna").unwrap();
    people.0.screen.focus(&opened.window);
    assert!(wait_until(|| messages(&opened.window).len() == 2));
    for message in messages(&opened.window) {
        button(&message, "OK").emit_clicked();
    }
    assert!(wait_until(|| messages(&opened.window).is_empty()));
}

#[gtk::test]
fn people_are_read_again_only_after_they_changed() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 3 photos"]);

    // Змінене повз вікно видно, щойно до нього повернулися.
    let (screen, main) = (&people.0.screen, &people.0.window);
    screen.focus(main.upcast_ref());
    people.name_first("Ann");
    pause(Duration::from_millis(100));
    assert_eq!(opened.persons(), ["Unnamed 3 photos"]);
    screen.focus(&opened.window);
    opened.wait_persons(&["Ann 3 photos"]);

    // Повторне відкриття — те саме вікно.
    people.0.command("people");
    settle(main);
    let windows = gtk::Window::list_toplevels();
    let titles = windows
        .into_iter()
        .filter_map(|window| window.downcast::<gtk::Window>().ok()?.title());
    assert_eq!(titles.filter(|title| title == "People").count(), 1);
}

#[gtk::test]
fn the_status_bar_shows_where_the_selected_photos_are() {
    let people = People::new();
    create(people.0.folder.path(), "photos/trip/");
    people.photos_of("trip/ann", 1, 2);
    people.photos("ann", 2, |n| face(1, 200 + n, 0.05));
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 4 photos"]);
    assert_eq!(opened.status(), "1 person");
    opened.click(&[], 0);
    opened.wait_face_count(4);
    assert_eq!(opened.status(), "1 person · 1 selected");

    opened.click_photo(&[], "trip/ann0.jpg");
    opened.wait_status("1 person · 1 selected | trip/ann0.jpg");
    opened.click_photo(&[key::CTRL], "trip/ann1.jpg");
    opened.wait_status("1 person · 1 selected | trip");
    opened.click_photo(&[key::CTRL], "ann0.jpg");
    opened.wait_status("1 person · 1 selected");
    opened.click_photo(&[], "ann1.jpg");
    opened.wait_status("1 person · 1 selected | ann1.jpg");
    opened.click_photo(&[key::CTRL], "ann0.jpg");
    opened.wait_status("1 person · 1 selected | photos");
    // На іншій вкладці виділених облич не видно.
    opened.press_button("Suggestions · 0");
    opened.wait_status("1 person · 1 selected");
}

#[gtk::test]
fn naming_sorts_people_and_the_same_name_offers_to_merge() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 4);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 4 photos", "Unnamed 3 photos"]);
    let screen = &people.0.screen;

    // Названа переходить нагору й лишається виділеною разом зі своїми обличчями.
    opened.click(&[], 1);
    opened.wait_face_count(3);
    screen.press(key::F2);
    screen.type_text("Bob");
    screen.press(key::ENTER);
    opened.wait_persons(&["Bob 3 photos", "Unnamed 4 photos"]);
    assert_eq!(opened.selected(), ["Bob"]);
    opened.wait_face_count(3);

    opened.click(&[], 1);
    opened.wait_face_count(4);
    screen.press(key::F2);
    screen.type_text("bob");
    screen.press(key::ENTER);
    assert!(
        opened
            .question()
            .starts_with("“Bob” is already in the collection.")
    );
    opened.answer("No");
    assert!(wait_until(|| opened.name_field().text().is_empty()));

    screen.press(key::F2);
    screen.type_text("bob");
    screen.press(key::ENTER);
    opened.question();
    opened.answer("Yes");
    opened.wait_persons(&["Bob 7 photos"]);
    assert!(wait_until(|| opened.selected() == ["Bob"]));
    opened.wait_face_count(7);
}

#[gtk::test]
fn the_name_is_saved_once_and_the_keyboard_goes_back_to_the_person() {
    let people = People::new();
    for person in 1..=40 {
        people.photos_of(&format!("p{person}-"), person, 3);
    }
    people.group();
    let opened = people.open();
    assert!(wait_until(|| opened.status() == "40 people"));
    opened.click(&[], 0);
    opened.wait_face_count(3);
    let screen = &people.0.screen;
    let version = people.collection().people_version();

    // Escape забуває набране.
    screen.click(&opened.name_field());
    screen.type_text("Nobody");
    screen.press(key::ESCAPE);
    assert!(wait_until(|| opened.name_field().text().is_empty()));
    assert_eq!(people.collection().people_version(), version);

    screen.click(&opened.name_field());
    screen.type_text("Ann");
    // Людини тим часом не видно.
    let scrolled: gtk::ScrolledWindow = find(&opened.window);
    let adjustment = scrolled.vadjustment();
    adjustment.set_value(adjustment.upper());
    settle(&opened.window);
    screen.press(key::ENTER);
    assert!(wait_until(
        || people.first().name.is_some() || people.stored().contains(&"Ann:3".to_owned())
    ));
    assert!(wait_until(|| opened.selected() == ["Ann"]));
    let focus = gtk::prelude::RootExt::focus(&opened.window).unwrap();
    assert!(
        focus
            .first_child()
            .is_some_and(|tile| tile.is::<PersonTile>()),
        "клавіатура в {focus:?}"
    );
    // Ім'я записано раз: поле, втративши клавіатуру, його вдруге не зберегло.
    pause(Duration::from_millis(100));
    assert_eq!(people.collection().people_version(), version + 1);
}

#[gtk::test]
fn known_names_are_suggested_for_a_group() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    people.name_first("Ann Smith");
    people.photos_of("bob", 2, 4);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Ann Smith 3 photos", "Unnamed 4 photos"]);
    opened.click(&[], 1);
    let screen = &people.0.screen;
    screen.press(key::F2);
    screen.type_text("an");
    assert!(wait_until(|| opened.suggested_name().is_some()));
    settle(&opened.window);
    assert_eq!(opened.suggested_name().unwrap(), "Ann Smith");
    screen.press(key::DOWN);
    screen.press(key::ENTER);
    assert!(opened.question().starts_with("“Ann Smith” is already"));
    opened.answer("No");
    // Набране зберігається й тоді, коли з поля просто пішли.
    screen.press(key::F2);
    screen.type_text("Bob");
    opened.click(&[], 0);
    opened.wait_persons(&["Ann Smith 3 photos", "Bob 4 photos"]);
}

#[gtk::test]
fn a_person_dragged_onto_another_joins_them() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 4);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 4 photos", "Unnamed 3 photos"]);
    let tiles = opened.tiles();
    let (from, to) = (tiles[1].upcast_ref(), tiles[0].upcast_ref());
    // Escape лишає людей окремими.
    people.0.drag_and_escape(from, to);
    assert!(dialog_of(&opened.window).is_none());
    assert!(opened.window.is_visible());

    people.0.drag(&[], from, to);
    assert_eq!(
        opened.question(),
        "Merge “Unnamed” into “Unnamed”? They will be one person."
    );
    opened.answer("Yes");
    opened.wait_persons(&["Unnamed 7 photos"]);
    assert!(wait_until(|| opened.selected() == ["Unnamed"]));
    assert!(!opened.tiles()[0].has_css_class("drop-target"));
}

#[gtk::test]
fn several_people_are_merged_and_hidden_together() {
    let people = People::new();
    people.photos_of("ann", 1, 5);
    people.photos_of("bob", 2, 4);
    people.photos_of("cid", 3, 3);
    people.group();
    people.name_first("Ann");
    let opened = people.open();
    opened.wait_persons(&["Ann 5 photos", "Unnamed 4 photos", "Unnamed 3 photos"]);
    opened.click(&[], 1);
    opened.click(&[key::CTRL], 2);
    let tile = opened.tiles()[2].clone().upcast();
    assert_eq!(opened.menu(&tile), ["Merge", "Hide"]);
    opened.choose("Hide");
    opened.wait_persons(&["Ann 5 photos"]);
    assert_eq!(opened.selected().len(), 0);

    // Приховані лише напівпрозорі, якщо їх показувати.
    people
        .0
        .screen
        .click(&find::<gtk::CheckButton>(&opened.window));
    opened.wait_persons(&["Ann 5 photos", "Unnamed 4 photos", "Unnamed 3 photos"]);
    assert!(opened.tiles()[1].has_css_class("hidden-item"));
    opened.click(&[], 1);
    opened.click(&[key::CTRL], 0);
    opened.press_button("Merge");
    // Лишається та, у кого є ім'я.
    assert_eq!(
        opened.question(),
        "Merge “Unnamed” into “Ann”? They will be one person."
    );
    opened.answer("Yes");
    opened.wait_persons(&["Ann 9 photos", "Unnamed 3 photos"]);
    opened.click(&[], 1);
    opened.press_button("Unhide");
    assert!(wait_until(
        || !opened.tiles()[1].has_css_class("hidden-item")
    ));
}

#[gtk::test]
fn faces_are_removed_moved_to_a_new_person_and_become_the_cover() {
    let people = People::new();
    let ann = people.photos_of("ann", 1, 4);
    people.group();
    people.name_first("Ann");
    let opened = people.open();
    opened.wait_persons(&["Ann 4 photos"]);
    opened.click(&[], 0);
    opened.wait_face_count(4);

    let face = opened.faces()[1].clone();
    assert_eq!(
        opened.menu(&face),
        ["Not Ann", "Move to", "Set as cover", "Show in folder"]
    );
    opened.choose("Set as cover");
    assert!(wait_until(|| {
        let tip = opened.faces()[1].tooltip_text().unwrap();
        tip.ends_with("\nCover")
    }));
    assert!(with_class(&opened.faces()[1], "cover").is_mapped());
    assert!(!with_class(&opened.faces()[0], "cover").is_mapped());

    let face = opened.faces()[0].clone();
    opened.menu(&face);
    opened.choose("Move to");
    assert!(wait_until(|| popovers(&opened.window).len() == 2));
    settle(&opened.window);
    opened.choose("New person…");
    assert_eq!(opened.question(), "Name of the person in this face:");
    people.0.screen.focus(&dialog_of(&opened.window).unwrap());
    people.0.screen.type_text("Cid");
    opened.answer("Continue");
    opened.wait_persons(&["Ann 3 photos", "Cid 1 photo"]);
    opened.wait_face_count(3);

    let face = opened.faces()[0].clone();
    opened.menu(&face);
    opened.choose("Not Ann");
    opened.wait_persons(&["Ann 2 photos", "Cid 1 photo", "Not in any group 1 photo"]);
    assert_eq!(ann.len(), 4);
}

#[gtk::test]
fn a_press_outside_closes_the_menu_even_after_its_submenu() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    people.name_first("Ann");
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos"]);
    opened.click(&[], 0);
    opened.wait_face_count(3);
    let screen = &people.0.screen;
    for button in [1, 3] {
        let face = opened.faces()[0].clone();
        opened.menu(&face);
        screen.point_at(&menu_item(&opened.window, "Move to"));
        assert!(wait_until(|| popovers(&opened.window).len() == 2));
        screen.point_at(&menu_item(&opened.window, "Show in folder"));
        assert!(wait_until(|| popovers(&opened.window).len() == 1));

        screen.click_with(&[], button, &opened.name_field());
        assert!(wait_until(|| popovers(&opened.window).is_empty()));
        // Вікно знову слухає миші.
        let photos = opened.face_photos();
        let last = photos.split(' ').next_back().unwrap();
        settle(&opened.window);
        screen.click(&opened.faces()[2]);
        assert!(wait_until(|| opened.selected_faces() == [last]));
    }
}

#[gtk::test]
fn delete_moves_the_keyboard_to_the_next_face_or_the_previous_one() {
    let people = People::new();
    people.photos_of("ann", 1, 5);
    people.group();
    people.name_first("Ann");
    let opened = people.open();
    opened.wait_persons(&["Ann 5 photos"]);
    opened.click(&[], 0);
    opened.wait_face_count(5);
    let photos: Vec<_> = opened.face_photos().split(' ').map(String::from).collect();
    let screen = &people.0.screen;

    screen.click(&opened.faces()[1]);
    screen.click_with(&[key::SHIFT], 1, &opened.faces()[2]);
    screen.press(key::DELETE);
    opened.wait_faces(&format!("{} {} {}", photos[0], photos[3], photos[4]));
    assert!(wait_until(|| opened.selected_faces() == [photos[3].clone()]));
    let focus = gtk::prelude::RootExt::focus(&opened.window).unwrap();
    assert_eq!(focus.first_child().as_ref(), Some(&opened.faces()[1]));

    screen.press(key::RIGHT);
    settle(&opened.window);
    assert_eq!(opened.selected_faces(), [photos[4].clone()]);
    screen.press(key::DELETE);
    opened.wait_faces(&format!("{} {}", photos[0], photos[3]));
    assert!(wait_until(|| opened.selected_faces() == [photos[3].clone()]));
}

#[gtk::test]
fn faces_of_nobody_come_last_and_go_back_to_people() {
    let people = People::new();
    let ann = people.photos_of("ann", 1, 5);
    people.photos_of("bob", 2, 1);
    people.group();
    let id = people.name_first("Ann");
    let collection = people.collection();
    collection.reject_faces(&ann[..1], id).unwrap();
    collection.reject_faces(&ann[2..3], id).unwrap();
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos", "Not in any group 3 photos"]);

    opened.click(&[], 1);
    opened.wait_faces("ann2.jpg ann0.jpg bob0.jpg");
    assert!(says(&opened.window, "Faces · 3"));
    assert!(!opened.tabs().is_mapped());
    assert!(!opened.name_field().is_mapped());
    assert!(says(&opened.window, "Not in any group"));
    // Delete їх нікуди не дініть: вони й так нічиї.
    people.0.screen.click(&opened.faces()[0]);
    people.0.screen.press(key::DELETE);
    let face = opened.faces()[0].clone();
    assert_eq!(opened.menu(&face), ["This is", "Show in folder"]);
    opened.choose("This is");
    assert!(wait_until(|| popovers(&opened.window).len() == 2));
    settle(&opened.window);
    opened.choose("Ann");
    opened.wait_faces("ann0.jpg bob0.jpg");
    opened.wait_persons(&["Ann 4 photos", "Not in any group 2 photos"]);

    let (from, to) = (opened.faces()[0].clone(), opened.tiles()[0].clone());
    people.0.drag(&[], &from, to.upcast_ref());
    opened.wait_persons(&["Ann 5 photos", "Not in any group 1 photo"]);

    // Ні людину, ні обличчя сюди не кладуть, а фільтр за ім'ям їх ховає.
    let tiles = opened.tiles();
    people
        .0
        .drag(&[], tiles[0].upcast_ref(), tiles[1].upcast_ref());
    pause(Duration::from_millis(100));
    assert!(dialog_of(&opened.window).is_none());
    let filter: TextField = find(&opened.window);
    filter.set_text(" aN");
    opened.wait_persons(&["Ann 5 photos"]);
}

#[gtk::test]
fn moving_starts_with_a_new_person_and_long_lists_are_scrolled() {
    let people = People::new();
    for person in 1..=25 {
        people.photos_of(&format!("p{person}-"), person, 3);
    }
    people.group();
    let collection = people.collection();
    for person in collection.persons().unwrap() {
        let name = format!("Person_{:02}", person.id);
        collection.rename_person(person.id, &name).unwrap();
    }
    let opened = people.open();
    assert!(wait_until(|| opened.status() == "25 people"));
    opened.click(&[], 0);
    opened.wait_face_count(3);
    let face = opened.faces()[0].clone();
    // Підкреслення в імені лишається підкресленням.
    assert_eq!(opened.menu(&face)[0], "Not Person_01");
    opened.choose("Move to");
    assert!(wait_until(|| popovers(&opened.window).len() == 2));
    settle(&opened.window);
    let submenu = popovers(&opened.window).swap_remove(1);
    let items = menu_items(&submenu);
    assert_eq!(items[..2], ["New person…", "Person_02"]);
    assert_eq!(items.len(), 25);
    let scrolled: gtk::ScrolledWindow = find(&submenu);
    assert!(
        scrolled.height() <= 480,
        "підменю заввишки {}",
        scrolled.height()
    );
    let adjustment = scrolled.vadjustment();
    assert!(adjustment.upper() > adjustment.page_size());
}

#[gtk::test]
fn faces_are_suggested_to_people_with_a_name() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    // Ще одне обличчя Ann, якого групування не бачило.
    people.photos_of("late", 1, 1);
    let opened = people.open();
    opened.wait_persons(&["Unnamed 3 photos", "Not in any group 1 photo"]);
    opened.click(&[], 0);
    people.0.screen.press(key::F2);
    people.0.screen.type_text("Ann");
    people.0.screen.press(key::ENTER);
    opened.wait_tabs(["Faces · 3", "Suggestions · 1"]);
    assert!(says(&opened.window, "3 photos · 1 suggestion"));
    opened.press_button("Suggestions · 1");
    settle(&opened.window);
    assert!(says(&opened.window, "Is this also Ann?"));
    people.0.screen.click(&opened.rows()[0]);
    opened.wait_status("2 people · 1 selected | late0.jpg");

    people
        .0
        .screen
        .click(&with_tooltip(&opened.window, "Yes, add to this person"));
    opened.wait_persons(&["Ann 4 photos"]);
    opened.wait_tabs(["Faces · 4", "Suggestions · 0"]);
    assert!(says(&opened.window, "No suggestions for Ann."));
}

#[gtk::test]
fn a_double_click_on_a_suggested_group_opens_it() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    people.name_first("Ann");
    // Нові фото Ann групування збирає в групу без імені й пропонує їй цілою.
    people.photos_of("late", 1, 3);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos", "Unnamed 3 photos"]);
    // Групу ховає фільтр.
    let filter: TextField = find(&opened.window);
    filter.set_text("Ann");
    opened.wait_persons(&["Ann 3 photos"]);
    opened.click(&[], 0);
    opened.wait_tabs(["Faces · 3", "Suggestions · 1"]);
    opened.press_button("Suggestions · 1");
    settle(&opened.window);
    assert_eq!(
        all::<gtk::Label>(&opened.rows()[0])[0].label(),
        "Unnamed group · 3 faces"
    );
    people.0.screen.click_times(&opened.rows()[0], 2);
    opened.wait_persons(&["Ann 3 photos", "Unnamed 3 photos"]);
    assert!(wait_until(|| opened.selected() == ["Unnamed"]));
    assert_eq!(filter.text(), "");
    assert_eq!(opened.tabs().selected(), 0);
    opened.wait_face_count(3);
    assert!(!opened.face_photos().contains("ann"));
}

#[gtk::test]
fn a_group_without_a_name_is_told_who_it_may_be() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    people.name_first("Ann");
    people.photos_of("late", 1, 3);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Ann 3 photos", "Unnamed 3 photos"]);
    opened.click(&[], 1);
    opened.wait_tabs(["Faces · 3", "Suggestions · 1"]);
    opened.press_button("Suggestions · 1");
    settle(&opened.window);
    assert!(says(&opened.window, "Who is this?"));
    assert!(says(&opened.window, "Ann · 3 photos"));

    people
        .0
        .screen
        .click(&with_tooltip(&opened.window, "Yes, add to this person"));
    opened.wait_persons(&["Ann 6 photos"]);
    assert!(wait_until(|| opened.selected() == ["Ann"]));
    assert_eq!(opened.tabs().selected(), 1);

    // «Ні» більше не пропонується.
    people.photos_of("more", 1, 3);
    people.group();
    people.0.screen.focus(people.0.window.upcast_ref());
    people.0.screen.focus(&opened.window);
    opened.wait_tabs(["Faces · 6", "Suggestions · 1"]);
    people
        .0
        .screen
        .click(&with_tooltip(&opened.window, "No, it is someone else"));
    opened.wait_tabs(["Faces · 6", "Suggestions · 0"]);
    opened.wait_persons(&["Ann 6 photos", "Unnamed 3 photos"]);
}

#[gtk::test]
fn the_selection_survives_when_most_of_the_list_changes() {
    let people = People::new();
    people.photos_of("ann", 1, 4);
    people.group();
    let id = people.name_first("Mia");
    let opened = people.open();
    opened.wait_persons(&["Mia 4 photos"]);
    opened.click(&[], 0);
    opened.wait_face_count(4);
    people.0.screen.click(&opened.faces()[2]);
    let selected = opened.selected_faces();
    let photos = opened.face_photos();

    for person in 2..=30 {
        people.photos_of(&format!("p{person}-"), person, 3);
    }
    people.group();
    let collection = people.collection();
    for person in collection.persons().unwrap() {
        if person.id != id && person.id % 2 == 0 {
            let name = format!("Bob {}", person.id);
            collection.rename_person(person.id, &name).unwrap();
        }
    }
    people.0.screen.focus(people.0.window.upcast_ref());
    people.0.screen.focus(&opened.window);
    opened.wait_status(&format!("30 people · 1 selected | {}", selected[0]));
    assert_eq!(opened.name_field().text(), "Mia");
    assert_eq!(opened.face_photos(), photos);
    assert_eq!(opened.selected_faces(), selected);
}

#[gtk::test]
fn groups_are_made_again_with_other_settings() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 5);
    people.group();
    let opened = people.open();
    opened.wait_persons(&["Unnamed 5 photos", "Unnamed 3 photos"]);
    let size: gtk::SpinButton = find(&opened.window);
    assert!(wait_until(|| size.value_as_int() == 3));
    size.set_value(4.0);
    opened.press_button("Regroup");
    opened.wait_persons(&["Unnamed 5 photos", "Not in any group 3 photos"]);
    let settings = people.collection().grouping_settings().unwrap();
    assert_eq!((settings.strictness, settings.min_group_size), (6, 4));
}

#[gtk::test]
fn photos_of_a_person_are_shown_in_the_main_window_and_removed_from_them() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.photos_of("bob", 2, 3);
    people.group();
    people.name_first("Ann_1");
    let opened = people.open();
    opened.wait_persons(&["Ann_1 3 photos", "Unnamed 3 photos"]);
    people.0.screen.click_times(&opened.tiles()[0], 2);
    let shown = &people.0;
    shown.wait_found("Searching finished");
    let mut names: Vec<_> = shown.names().split(' ').map(String::from).collect();
    names.sort();
    assert_eq!(names, ["ann0.jpg", "ann1.jpg", "ann2.jpg"]);

    // Вікно людей лежить поверх головного.
    opened.window.close();
    shown.screen.focus(shown.window.upcast_ref());
    shown.click(&[], "ann1.jpg");
    shown.screen.click_with(&[], 3, &shown.cell("ann1.jpg"));
    assert!(shown.menu().contains(
        "Add tags, Find duplicates, People in photo…, This is…, Remove from “Ann__1”, Properties"
    ));
    shown.command("remove-from-person");
    assert!(wait_until(|| !shown.names().contains("ann1.jpg")));
    assert_eq!(people.stored(), ["Ann_1:2", "?:3"]);
    shown.window.shown_files().select_all();
    shown.command("remove-from-person");
    shown.wait_names("");
    assert!(says(&shown.view(), "No items match your query"));
}

#[gtk::test]
fn selected_photos_are_told_who_is_on_them() {
    let people = People::new();
    people.photos_of("ann", 1, 2);
    people.photos_of("bob", 2, 1);
    create(people.0.folder.path(), "photos/both.jpg");
    people.sync("both.jpg");
    let both = vec![found(0.1, &face(1, 0, 0.0)), found(0.6, &face(2, 0, 0.0))];
    people.commit("both.jpg", both);
    let shown = &people.0;
    shown.command("reload");
    shown.wait_names("ann0.jpg ann1.jpg bob0.jpg both.jpg notes.txt");

    shown.click(&[], "ann0.jpg");
    people.assign("Ann", "“Ann” is now on 1 photo.");
    shown.window.shown_files().select_all();
    people.assign(
        " ann ",
        "“ann” is now on 3 photos (1 already were). Skipped 1 with several faces.",
    );
    assert_eq!(people.stored(), ["Ann:3"]);
    shown.click(&[], "both.jpg");
    people.assign(
        "Bob",
        "No photos with exactly one face found. Faces are found by the scan “Thumbnails, hashes \
         and faces”. Skipped 1 with several faces.",
    );
}

#[gtk::test]
fn enter_on_a_suggested_name_continues_with_it() {
    let people = People::new();
    people.photos_of("ann", 1, 1);
    people.photos_of("bob", 2, 1);
    people.photos_of("new", 3, 1);
    let collection = people.collection();
    for (photo, name) in [("ann0.jpg", "Hanna"), ("bob0.jpg", "Anna")] {
        collection
            .assign_faces_to_name(&[people.face_on(photo)], name)
            .unwrap();
    }
    let shown = &people.0;
    shown.command("reload");
    shown.wait_names("ann0.jpg bob0.jpg new0.jpg notes.txt");
    shown.click(&[], "new0.jpg");
    shown.command("assign-person");
    let dialog = shown.dialog();
    assert_eq!(names_in(&dialog), "Anna Hanna");
    shown.screen.type_text("han");
    assert!(wait_until(|| names_in(&dialog) == "Hanna"));
    // Вибране зі списку потрапляє в поле, а продовжує вже воно.
    let list: gtk::ListView = find(&dialog);
    settle(&dialog);
    shown.screen.click(&all::<gtk::Label>(&list)[0]);
    let field: TextField = find(&dialog);
    assert!(wait_until(|| field.text() == "Hanna"));
    shown.screen.press(key::ENTER);
    assert!(wait_until(|| shown.find_dialog().as_ref() != Some(&dialog)));
    assert_eq!(shown.dialog_text(), "“Hanna” is now on 1 photo.");
    shown.answer("OK");
}

/// Фото на двох і вікно про нього.
fn photo_of_two(people: &People) -> gtk::Window {
    let path = people.0.path("photos/photo.png");
    fs::write(&path, picture(400, 200)).unwrap();
    people.photos_of("ann", 1, 3);
    let both = vec![found(0.1, &face(1, 0, 0.0)), found(0.6, &face(2, 0, 0.0))];
    people.commit("photo.png", both);
    people.group();
    people.name_first("Ann");
    open_photo(people, "photo.png")
}

fn open_photo(people: &People, name: &str) -> gtk::Window {
    let shown = &people.0;
    shown.command("reload");
    assert!(wait_until(|| shown.names().contains(name)));
    shown.click(&[], name);
    shown.command("people-in-photo");
    let window = shown.dialog();
    assert_eq!(window.title().unwrap(), format!("People in “{name}”"));
    window
}

fn chosen(window: &gtk::Window) -> Vec<bool> {
    let boxes = find::<FacePhoto>(window).boxes();
    boxes.iter().map(ToggleButtonExt::is_active).collect()
}

#[gtk::test]
fn the_window_of_a_photo_follows_it() {
    let people = People::new();
    let window = photo_of_two(&people);
    let shown = &people.0;
    assert!(wait_until(|| rows(&window).len() == 2));
    let has_title =
        |name: &str| wait_until(|| window.title().unwrap() == format!("People in “{name}”"));
    // Не мишею: вікно фото лежить над списком.
    let select = |name: &str| {
        let files = shown.window.shown_files();
        files.select_where(|entry| entry.name() == name);
    };

    select("photo.png");
    shown.command("rename");
    shown.set_new_name("new.png");
    shown.name_field().emit_by_name::<()>("activate", &[]);
    assert!(has_title("new.png"));
    // Людей змінили — вікно читає обличчя вже з нового місця.
    let collection = people.collection();
    collection.rename_person(people.first().id, "Anna").unwrap();
    shown.screen.focus(shown.window.upcast_ref());
    shown.screen.focus(&window);
    let photo: FacePhoto = find(&window);
    assert!(wait_until(|| {
        let boxes = photo.boxes();
        boxes.len() == 2 && boxes[0].tooltip_text().is_some_and(|tip| tip == "Anna")
    }));

    shown.command("undo");
    assert!(has_title("photo.png"));
    assert!(wait_until(|| shown.names().contains("photo.png")));
    select("photo.png");
    shown.command("delete");
    let asked = || {
        let windows = gtk::Window::list_toplevels().into_iter();
        let mut windows = windows.filter_map(|window| window.downcast::<gtk::Window>().ok());
        windows.find(|window| window.is_mapped() && window.title().is_some_and(|it| it == "Delete"))
    };
    assert!(wait_until(|| asked().is_some()));
    button(&asked().unwrap(), "Yes").emit_clicked();
    assert!(wait_until(|| !window.is_visible()));
}

#[gtk::test]
fn faces_on_a_photo_are_framed_and_chosen_together_with_the_list() {
    let people = People::new();
    let window = photo_of_two(&people);
    let screen = &people.0.screen;
    assert!(wait_until(|| rows(&window).len() == 2));
    let photo: FacePhoto = find(&window);
    assert!(wait_until(|| chosen(&window) == [false, false]));
    settle(&window);
    let boxes = photo.boxes();
    let tips: Vec<_> = boxes
        .iter()
        .map(|frame| frame.tooltip_text().unwrap())
        .collect();
    assert_eq!(tips, ["Ann", "Not recognized"]);
    // Фото й список ділять висоту порівну.
    let list: gtk::ScrolledWindow = find(&window);
    assert!((photo.height() - list.height()).abs() <= 1);

    screen.click(&boxes[1]);
    assert!(wait_until(|| chosen(&window) == [false, true]));
    screen.click(&rows(&window)[0]);
    assert!(wait_until(|| chosen(&window) == [true, false]));

    // Перечитане лишає вибраним те саме обличчя.
    let collection = people.collection();
    collection.rename_person(people.first().id, "Anna").unwrap();
    screen.focus(people.0.window.upcast_ref());
    screen.focus(&window);
    assert!(wait_until(|| {
        let boxes = photo.boxes();
        boxes[0].tooltip_text().is_some_and(|tip| tip == "Anna")
    }));
    assert_eq!(chosen(&window), [true, false]);

    settle(&window);
    screen.click_times(&photo.boxes()[0], 2);
    assert!(wait_until(|| people_window().is_some()));
    let opened = Opened {
        people: &people,
        window: people_window().unwrap(),
    };
    assert!(wait_until(|| opened.selected() == ["Anna"]));
}

#[gtk::test]
fn the_menu_of_a_face_on_a_photo_is_about_that_face() {
    let people = People::new();
    let window = photo_of_two(&people);
    let screen = &people.0.screen;
    assert!(wait_until(|| rows(&window).len() == 2));
    settle(&window);

    screen.click_with(&[], 3, &rows(&window)[0]);
    let menu = open_menu(&window);
    assert_eq!(menu_items(&menu), ["Open in People", "Not Ann", "Move to"]);
    menu.popdown();
    assert!(wait_until(|| popovers(&window).is_empty()));

    let more: Vec<_> = descendants(window.upcast_ref())
        .into_iter()
        .filter(|widget| {
            let tip = widget.tooltip_text();
            tip.is_some_and(|tip| tip == "What to do with this face")
        })
        .collect();
    screen.click(&more[1]);
    let menu = open_menu(&window);
    assert_eq!(menu_items(&menu), ["This is"]);
    choose(&people.0.screen, &window, "This is");
    assert!(wait_until(|| popovers(&window).len() == 2));
    settle(&window);
    choose(&people.0.screen, &window, "New person…");
    question(&window);
    screen.focus(&dialog_of(&window).unwrap());
    screen.type_text("Bob");
    answer(&people, &window, "Continue");
    assert!(wait_until(|| people.stored() == ["Ann:4", "Bob:1"]));
    assert!(wait_until(|| {
        let labels = all::<gtk::Label>(&rows(&window)[1]);
        labels[0].label() == "Bob"
    }));

    // З клавіатури — меню вибраного обличчя.
    settle(&window);
    screen.press_with(&[key::SHIFT], key::F10);
    let menu = open_menu(&window);
    assert_eq!(menu_items(&menu), ["Open in People", "Not Bob", "Move to"]);
    choose(&people.0.screen, &window, "Not Bob");
    assert!(wait_until(|| people.stored() == ["Ann:4"]));
    settle(&window);
    screen.press(key::ESCAPE);
    assert!(wait_until(|| !window.is_mapped()));
}

#[gtk::test]
fn a_photo_without_faces_says_why() {
    let people = People::new();
    let path = people.0.path("photos/photo.png");
    fs::write(&path, picture(400, 200)).unwrap();
    create(people.0.folder.path(), "photos/broken.jpg");
    people.sync("photo.png");
    let window = open_photo(&people, "photo.png");
    assert!(wait_until(|| says(
        &window,
        "Faces have not been searched for in this file yet."
    )));
    settle(&window);
    people.0.screen.click(&button(&window, "Find faces"));
    assert!(wait_until(|| says(
        &window,
        "No faces were found in this file."
    )));
    assert!(!button(&window, "Find faces").is_mapped());
    window.close();

    people.0.screen.focus(people.0.window.upcast_ref());
    let window = open_photo(&people, "broken.jpg");
    assert!(wait_until(|| says(&window, "Could not read the file")));
}

#[gtk::test]
fn windows_about_people_close_with_the_collection() {
    let people = People::new();
    people.photos_of("ann", 1, 3);
    people.group();
    let photo = open_photo(&people, "ann0.jpg");
    people.0.screen.focus(people.0.window.upcast_ref());
    people.0.command("people");
    let shown = &people.0;
    shown.command("close-collection");
    assert!(wait_until(|| shown.window.collection().is_none()));
    assert!(wait_until(|| shown.find_dialog().is_none()));
    assert!(!photo.is_mapped());
    settle(&shown.window);
}

#[gtk::test]
fn a_collection_without_people_explains_how_to_find_them() {
    let people = People::new();
    let opened = people.open();
    assert!(wait_until(|| {
        let labels = all::<gtk::Label>(&opened.window);
        let mut shown = labels.iter().filter(|label| label.is_mapped());
        shown.any(|label| label.label().starts_with("No people yet."))
    }));
    assert_eq!(opened.status(), "0 people");
    // Схоже обличчя пропонується, але людей і далі немає — напису вже немає теж.
    people.photos("one", 1, |_| like(0.4, 1, 2, 0));
    people.0.screen.focus(people.0.window.upcast_ref());
    people.0.screen.focus(&opened.window);
    opened.wait_persons(&["Not in any group 1 photo"]);
    assert!(!says(&opened.window, "No people yet."));
}
