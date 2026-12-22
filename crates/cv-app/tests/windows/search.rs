//! Вікно пошуку: зразок, обличчя на ньому, поле людей і те, що вікно запам'ятовує.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use cv_app::dialogs::search::{Known, Samples, SearchOptions, SearchWindow};
use cv_app::files::search::{Like, Person, Query};
use cv_app::widgets::{Choice, FacePhoto, SliderField, TagField, TextField, label};
use cv_collection::error::Error;
use cv_collection::media::{FaceSample, Sample};
use cv_collection::search::Similar;
use cv_media::faces::{Bounds, Face, VECTOR_LENGTH, Vector};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};

use crate::screen::{
    Screen, all, button, drawn, find, key, settle, wait_until, with_class, with_tooltip,
};

const HASH: i64 = 0x0123_4567_89AB_CDEF;

/// Зразки без жодного файла: обличчя стоять на фото 200×100 зліва направо.
#[derive(Debug)]
struct Ready {
    image: Vec<u8>,
    faces: usize,
    /// Обличчя не готові, доки тест не дозволить.
    gate: Option<Mutex<Receiver<()>>>,
    asked: Mutex<Vec<String>>,
}

impl Ready {
    fn with_faces(faces: usize) -> Self {
        let pixels = glib::Bytes::from_owned(vec![128_u8; 200 * 100 * 3]);
        let image = gdk::MemoryTexture::new(200, 100, gdk::MemoryFormat::R8g8b8, &pixels, 600);
        Self {
            image: image.save_to_png_bytes().to_vec(),
            faces,
            gate: None,
            asked: Mutex::default(),
        }
    }

    fn gated(faces: usize) -> (Self, Sender<()>) {
        let (open, gate) = channel();
        let ready = Self {
            gate: Some(Mutex::new(gate)),
            ..Self::with_faces(faces)
        };
        (ready, open)
    }
}

impl Samples for Ready {
    fn picture(&self, path: &str) -> Result<Sample, Error> {
        self.asked.lock().unwrap().push(path.to_owned());
        Ok(Sample {
            thumbnail: self.image.clone(),
            p_hash: HASH,
        })
    }

    fn faces(&self, _: &str) -> Result<FaceSample, Error> {
        if let Some(gate) = &self.gate {
            gate.lock().unwrap().recv().unwrap();
        }
        Ok(FaceSample {
            preview: self.image.clone(),
            faces: (0..self.faces).map(|number| self.face(number)).collect(),
        })
    }
}

impl Ready {
    #[allow(clippy::cast_precision_loss)]
    fn face(&self, number: usize) -> Face {
        Face {
            bounds: Bounds {
                x: 0.1 + 0.3 * number as f32,
                y: 0.2,
                width: 0.1,
                height: 0.3,
            },
            landmarks: Default::default(),
            score: 1.0,
            size: 40,
            vector: vector(number),
            avatar: self.image.clone(),
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn vector(number: usize) -> Vector {
    [number as f32; VECTOR_LENGTH]
}

fn by_face() -> SearchOptions {
    SearchOptions {
        by_face: true,
        ..options()
    }
}

fn options() -> SearchOptions {
    SearchOptions {
        by_face: false,
        max_distance: 0,
        strictness: 6,
        whole_collection: false,
    }
}

fn person(id: i64, name: &str) -> Person {
    Person {
        id,
        name: Some(name.to_owned()),
    }
}

fn known(persons: &[Person]) -> Known {
    Known {
        tags: vec!["sea".to_owned()],
        persons: persons.to_vec(),
    }
}

struct Opened {
    screen: Rc<Screen>,
    owner: gtk::Window,
    search: Rc<SearchWindow>,
    samples: Arc<Ready>,
    remembered: Rc<RefCell<Vec<SearchOptions>>>,
    queries: Rc<RefCell<Vec<(Query, bool)>>>,
}

impl Opened {
    fn new(options: SearchOptions, persons: &[Person], samples: Ready) -> Self {
        let screen = Screen::get();
        let owner = screen.show(&label("Owner", &[]));
        let samples = Arc::new(samples);
        let (remembered, queries) = (Rc::default(), Rc::<RefCell<Vec<_>>>::default());
        let search = SearchWindow::open(
            &owner,
            known(persons),
            options,
            Arc::clone(&samples) as _,
            {
                let remembered: Rc<RefCell<Vec<_>>> = Rc::clone(&remembered);
                move |options| remembered.borrow_mut().push(options)
            },
            {
                let queries = Rc::clone(&queries);
                move |query, whole| queries.borrow_mut().push((query, whole))
            },
        );
        let opened = Self {
            screen,
            owner,
            search,
            samples,
            remembered,
            queries,
        };
        opened.screen.focus(opened.window());
        opened
    }

    /// Вікно вже зі зразком.
    fn sampled(options: SearchOptions, faces: usize) -> Self {
        let opened = Self::new(options, &[], Ready::with_faces(faces));
        opened.search.set_sample("/photos/crew.jpg");
        assert!(wait_until(|| opened.is_ready()));
        settle(opened.window());
        opened
    }

    fn is_ready(&self) -> bool {
        let is_found = |faces: &str| faces != "Finding faces…";
        self.status() == "crew.jpg" && is_found(&self.hint()) && self.start().is_sensitive()
    }

    fn window(&self) -> &gtk::Window {
        self.search.window()
    }

    fn all<T: IsA<gtk::Widget>>(&self) -> Vec<T> {
        all(self.window())
    }

    fn mode(&self, by_face: usize) -> gtk::ToggleButton {
        self.all::<Choice>()[0].buttons()[by_face].clone()
    }

    fn scope(&self, whole: usize) -> gtk::ToggleButton {
        self.all::<Choice>()[1].buttons()[whole].clone()
    }

    fn distance(&self) -> SliderField {
        self.all::<SliderField>()[0].clone()
    }

    fn strictness(&self) -> SliderField {
        self.all::<SliderField>()[1].clone()
    }

    fn people(&self) -> TagField {
        self.all::<TagField>()[1].clone()
    }

    fn photo(&self) -> FacePhoto {
        find(self.window())
    }

    fn start(&self) -> gtk::Button {
        button(self.window(), "Search")
    }

    fn clear(&self) -> gtk::Widget {
        let buttons = self.all::<gtk::Button>();
        let clear = buttons.into_iter().find(|button| {
            button
                .tooltip_text()
                .is_some_and(|tip| tip == "Remove image")
        });
        clear.unwrap().upcast()
    }

    fn status(&self) -> String {
        let row = self.clear().parent().unwrap();
        if row.is_visible() {
            find::<gtk::Label>(&row).label().into()
        } else {
            String::new()
        }
    }

    /// Напис над обличчями.
    fn hint(&self) -> String {
        let stacks = self.all::<gtk::Stack>();
        let page = stacks.iter().find_map(|stack| stack.child_by_name("face"));
        find::<gtk::Label>(&page.unwrap()).label().into()
    }

    /// Обличчя під фото, які справді можна натиснути.
    fn avatars(&self) -> Vec<gtk::ToggleButton> {
        settle(self.window());
        let toggles = self.all::<gtk::ToggleButton>().into_iter();
        toggles
            .filter(|toggle| toggle.has_css_class("face-avatar"))
            .filter(|toggle| toggle.is_mapped() && toggle.is_sensitive())
            .collect()
    }

    fn boxes(&self) -> Vec<gtk::ToggleButton> {
        settle(self.window());
        self.photo().boxes()
    }

    /// Enter шукає, а вікно лишається.
    fn search(&self) -> (Query, bool) {
        let before = self.queries.borrow().len();
        settle(self.window());
        self.screen.press(key::ENTER);
        assert!(wait_until(|| self.queries.borrow().len() == before + 1));
        assert!(self.window().is_mapped());
        self.queries.borrow().last().cloned().unwrap()
    }

    fn last_remembered(&self) -> SearchOptions {
        *self.remembered.borrow().last().unwrap()
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        self.owner.destroy();
    }
}

fn active(faces: &[gtk::ToggleButton]) -> Vec<bool> {
    faces.iter().map(ToggleButtonExt::is_active).collect()
}

#[allow(clippy::unnecessary_wraps)]
fn picture(max_distance: u32) -> Option<Like> {
    Some(Like::Picture(Similar {
        p_hash: HASH,
        max_distance,
    }))
}

#[gtk::test]
fn a_window_without_a_sample_searches_by_what_is_typed() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    assert!(!opened.distance().is_sensitive());
    assert_eq!(opened.status(), "");
    assert!(!opened.people().is_mapped());

    opened.screen.type_text("cat");
    let (query, whole) = opened.search();
    assert_eq!(
        query,
        Query {
            name: "cat".to_owned(),
            ..Query::default()
        }
    );
    assert!(!whole);

    opened.screen.click(&opened.scope(1));
    assert!(opened.search().1);
    opened.screen.click(&opened.scope(0));
    assert!(!opened.search().1);

    opened.screen.press(key::ESCAPE);
    assert!(wait_until(|| !opened.window().is_mapped()));
}

#[gtk::test]
fn the_window_opens_as_it_was_left_and_tells_every_change() {
    let given = SearchOptions {
        by_face: true,
        max_distance: 5,
        strictness: 9,
        whole_collection: true,
    };
    let opened = Opened::new(given, &[], Ready::with_faces(0));
    assert!(opened.mode(1).is_active());
    assert_eq!(opened.distance().value(), 5);
    assert_eq!(opened.strictness().value(), 9);
    assert!(opened.scope(1).is_active());
    // Те, з чим вікно відкрилося, — не вибір користувача.
    assert!(opened.remembered.borrow().is_empty());

    opened.strictness().set_value(11);
    let mut expected = SearchOptions {
        strictness: 11,
        ..given
    };
    assert_eq!(opened.last_remembered(), expected);
    opened.screen.click(&opened.scope(0));
    expected.whole_collection = false;
    assert!(wait_until(|| opened.last_remembered() == expected));
    opened.screen.click(&opened.mode(0));
    expected.by_face = false;
    assert!(wait_until(|| opened.last_remembered() == expected));
    opened.distance().set_value(3);
    expected.max_distance = 3;
    assert_eq!(opened.last_remembered(), expected);
}

#[gtk::test]
fn people_are_asked_only_when_someone_has_a_name() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    settle(opened.window());
    let (height, photo) = (opened.window().height(), opened.photo().height());

    let ann = person(3, "Ann");
    opened.search.update(known(std::slice::from_ref(&ann)));
    settle(opened.window());
    assert!(opened.people().is_mapped());
    assert!(wait_until(|| opened.window().height() > height));
    settle(opened.window());
    assert_eq!(opened.photo().height(), photo);

    // Ім'я, якого в колекції немає, не знаходить нічого, а не пропускається.
    let nobody = || Person::unknown("Nobody");
    opened
        .people()
        .set_chosen(vec!["ann".to_owned(), "Nobody".to_owned()]);
    assert_eq!(opened.search().0.persons, [ann.clone(), nobody()]);
    // Кнопку натискають і тоді, коли ім'я ще не підтверджено.
    opened.people().set_chosen(vec!["Nobody".to_owned()]);
    opened.screen.click(opened.people().input());
    opened.screen.type_text("Ann");
    opened.screen.click(&opened.start());
    assert!(wait_until(|| opened.queries.borrow().len() == 2));
    let persons = opened.queries.borrow()[1].0.persons.clone();
    assert_eq!(persons, [nobody(), ann]);
    opened
        .people()
        .set_chosen(vec!["ann".to_owned(), "Nobody".to_owned()]);

    // Нікого з іменем не лишилося, але вибраних видно: тому нічого й не знайдеться.
    opened.search.update(known(&[]));
    assert!(opened.people().is_mapped());
    assert_eq!(
        opened.search().0.persons,
        [Person::unknown("ann"), nobody()]
    );
    opened.people().set_chosen(Vec::new());
    opened.search.update(known(&[]));
    assert!(wait_until(|| opened.window().height() == height));
    assert!(!opened.people().is_mapped());
    assert_eq!(opened.search().0.persons, []);
}

#[gtk::test]
fn a_tag_that_cannot_exist_finds_nothing() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    let tags = opened.all::<TagField>()[0].clone();
    tags.set_chosen(vec![" #Sea ".to_owned(), "New York".to_owned()]);
    assert_eq!(opened.search().0.tags, ["sea", "New York"]);
}

#[gtk::test]
fn a_file_becomes_a_sample_until_it_is_removed() {
    let opened = Opened::sampled(options(), 0);
    assert_eq!(*opened.samples.asked.lock().unwrap(), ["/photos/crew.jpg"]);
    assert!(opened.distance().is_sensitive());

    opened.distance().set_value(5);
    assert_eq!(opened.search().0.like, picture(5));
    // Більша відстань — уже інші картинки.
    opened.distance().set_value(32);
    assert_eq!(opened.search().0.like, picture(16));

    opened.screen.click(&opened.clear());
    assert!(wait_until(|| opened.status().is_empty()));
    assert!(!opened.distance().is_sensitive());
    assert_eq!(opened.search().0.like, None);
}

#[gtk::test]
fn the_window_shows_that_it_takes_a_dragged_photo() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    let window = opened.search.window();
    let before = drawn(window.upcast_ref());
    window.set_state_flags(gtk::StateFlags::DROP_ACTIVE, false);
    settle(window);
    assert!(drawn(window.upcast_ref()) != before);
}

#[gtk::test]
fn what_is_pasted_becomes_a_sample_or_text() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    let clipboard = opened.window().clipboard();
    let paste = || opened.screen.press_with(&[key::CTRL], u32::from('v'));
    let name = opened.all::<TextField>()[0].clone();

    let file = |path: &str| gdk::FileList::from_array(&[gio::File::for_path(path)]);
    clipboard.set(&file("/pictures/cat {#pet}.JPG"));
    paste();
    assert!(wait_until(|| opened.status() == "cat {#pet}.JPG"));
    assert_eq!(
        *opened.samples.asked.lock().unwrap(),
        ["/pictures/cat {#pet}.JPG"]
    );
    assert_eq!(name.text(), "");

    clipboard.set(&file("/docs/notes.txt"));
    paste();
    assert!(wait_until(|| opened.status() == "Not an image or video"));
    assert_eq!(opened.samples.asked.lock().unwrap().len(), 1);
    assert_eq!(opened.search().0.like, None);

    clipboard.set_text("beach");
    paste();
    assert!(wait_until(|| name.text() == "beach"));
    assert_eq!(opened.samples.asked.lock().unwrap().len(), 1);

    // Зображення без файла стає ним, доки з нього рахується зразок.
    let image = gdk::Texture::from_bytes(&glib::Bytes::from(&opened.samples.image)).unwrap();
    clipboard.set_texture(&image);
    paste();
    assert!(wait_until(|| opened.status() == "Image from clipboard"));
    let saved = opened.samples.asked.lock().unwrap()[1].clone();
    assert!(wait_until(|| !std::path::Path::new(&saved).exists()));
    assert_eq!(opened.search().0.like, picture(0));
    assert_eq!(name.text(), "beach");
}

#[gtk::test]
fn faces_are_chosen_on_the_photo_and_below_it() {
    let opened = Opened::sampled(
        SearchOptions {
            strictness: 9,
            ..options()
        },
        3,
    );
    assert_eq!(opened.boxes().len(), 0);

    opened.screen.click(&opened.mode(1));
    assert!(wait_until(|| opened.boxes().len() == 3));
    assert_eq!(opened.hint(), "Click the faces to search by");
    assert!(!opened.strictness().is_sensitive());

    // Рамка на фото й обличчя під ним — те саме.
    opened.screen.click(&opened.boxes()[0]);
    opened.screen.click(&opened.avatars()[2]);
    let chosen = [true, false, true];
    assert!(wait_until(|| active(&opened.boxes()) == chosen));
    assert_eq!(active(&opened.avatars()), chosen);
    assert_eq!(opened.hint(), "Photos with all 2 faces");
    assert!(opened.strictness().is_sensitive());

    opened.screen.click(&opened.avatars()[0]);
    assert!(wait_until(|| opened.hint() == "Photos with this face"));
    opened.strictness().set_value(11);
    let faces = Like::Faces {
        vectors: vec![vector(2)],
        strictness: 11,
    };
    opened.all::<TextField>()[0].grab_focus();
    assert_eq!(opened.search().0.like, Some(faces));

    // Схожа картинка про обличчя не питає.
    opened.screen.click(&opened.mode(0));
    assert!(wait_until(|| opened.boxes().is_empty()));
    assert_eq!(opened.search().0.like, picture(0));
}

#[gtk::test]
#[allow(clippy::cast_precision_loss)]
fn face_boxes_lie_on_the_faces() {
    let opened = Opened::sampled(by_face(), 2);
    let photo = opened.photo();
    // Фото вдвічі ширше за висоту стоїть посередині поля.
    let (width, height) = (photo.width() as f32, photo.height() as f32);
    let scale = (width / 200.0).min(height / 100.0);
    let (left, top) = (
        (width - 200.0 * scale) / 2.0,
        (height - 100.0 * scale) / 2.0,
    );
    for (number, face) in (0_u8..).zip(opened.boxes()) {
        let bounds = face.compute_bounds(&photo).unwrap();
        let place = graphene::Rect::new(
            left + (0.1 + 0.3 * f32::from(number)) * 200.0 * scale,
            top + 20.0 * scale,
            20.0 * scale,
            30.0 * scale,
        );
        for (actual, expected) in [
            (bounds.x(), place.x()),
            (bounds.y(), place.y()),
            (bounds.width(), place.width()),
            (bounds.height(), place.height()),
        ] {
            assert!((actual - expected).abs() < 1.5, "{bounds:?} не {place:?}");
        }
    }

    // Повзунок — поруч з обличчями, а не під ними: так фото вище.
    let window = opened.window();
    let slider = opened.strictness().compute_bounds(window).unwrap();
    let last = opened.avatars()[1].compute_bounds(window).unwrap();
    assert!(slider.x() > last.x() + last.width());
    assert!(slider.y() < last.y() + last.height() && slider.y() + slider.height() > last.y());
}

#[gtk::test]
fn face_search_waits_for_faces_and_the_only_one_is_chosen_by_itself() {
    let (samples, open) = Ready::gated(1);
    let opened = Opened::new(by_face(), &[], samples);
    settle(opened.window());
    let size = |opened: &Opened| {
        settle(opened.window());
        (opened.photo().width(), opened.photo().height())
    };
    let empty = size(&opened);
    opened.search.set_sample("/photos/ann.jpg");
    assert!(wait_until(|| opened.status() == "ann.jpg"));
    assert_eq!(opened.hint(), "Finding faces…");
    assert!(!opened.start().is_sensitive());
    let waiting = size(&opened);
    // Рядок із назвою зразка забирає місце у фото, але решта його не змінює.
    assert!(waiting.1 < empty.1);

    // Схожу картинку можна шукати, не чекаючи на обличчя.
    opened.screen.click(&opened.mode(0));
    assert!(wait_until(|| opened.start().is_sensitive()));
    assert_eq!(size(&opened), waiting);
    opened.screen.click(&opened.mode(1));
    assert!(wait_until(|| !opened.start().is_sensitive()));

    open.send(()).unwrap();
    assert!(wait_until(|| opened.start().is_sensitive()));
    assert_eq!(size(&opened), waiting);
    assert_eq!(active(&opened.boxes()), [true]);
    let like = opened.search().0.like;
    assert!(matches!(like, Some(Like::Faces { vectors, .. }) if vectors == [vector(0)]));
}

#[gtk::test]
fn a_photo_without_faces_says_so_and_a_removed_one_leaves_none() {
    let opened = Opened::sampled(by_face(), 0);
    assert_eq!(opened.hint(), "No faces found in this photo");
    assert_eq!(opened.search().0.like, None);
    drop(opened);

    let opened = Opened::sampled(by_face(), 2);
    opened.screen.click(&opened.boxes()[0]);
    assert!(wait_until(|| opened.hint() == "Photos with this face"));
    opened
        .screen
        .click(&with_tooltip(opened.window(), "Remove image"));
    assert!(wait_until(|| opened.hint().is_empty()));
    assert_eq!(opened.boxes().len(), 0);
    assert_eq!(opened.avatars().len(), 0);
    assert_eq!(opened.search().0.like, None);
}

#[gtk::test]
fn hidden_parts_leave_no_gaps() {
    let opened = Opened::new(options(), &[], Ready::with_faces(0));
    settle(opened.window());
    let window = opened.window();
    let gap = |above: &gtk::Widget, below: &gtk::Widget| {
        let above = above.compute_bounds(window).unwrap();
        let below = below.compute_bounds(window).unwrap();
        below.y() - above.y() - above.height()
    };
    let tags = opened.all::<TagField>()[0].clone().upcast();
    assert!((gap(&tags, &with_class(window, "card")) - 12.0).abs() < 0.6);
    let photo = opened.photo().upcast();
    let heading = opened.mode(0).parent().unwrap().parent().unwrap();
    assert!((gap(&heading, &photo) - 12.0).abs() < 0.6);
    assert!((gap(&photo, opened.distance().upcast_ref()) - 12.0).abs() < 0.6);
}
