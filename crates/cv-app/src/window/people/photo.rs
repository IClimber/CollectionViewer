//! Вікно «People in photo»: фото, обличчя на ньому й чиї вони.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use cv_collection::media;
use cv_collection::people::PhotoFace;
use cv_core::path;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};

use super::avatars::Avatars;
use super::fresh::Fresh;
use super::menus::{Run, actions, move_menu, reject_label};
use super::rows::face_name;
use crate::dialogs::{self, frame::close_with};
use crate::files::pictures::decode;
use crate::widgets::face_photo::Selecting;
use crate::widgets::{Clamp, FacePhoto, button, message, show_text, stack};
use crate::window::MainWindow;
use crate::window::menus::popup;
use crate::window::work::{Kind, Moves, Place};

const WIDTH: i32 = 440;
const HEIGHT: i32 = 600;
const MIN_WIDTH: i32 = 340;
const MIN_HEIGHT: i32 = 420;
const MESSAGE_WIDTH: i32 = 360;

#[derive(Debug)]
pub(in crate::window) struct PhotoPeopleWindow {
    pub(super) window: gtk::Window,
    main: MainWindow,
    collection: Arc<Collection>,
    path: RefCell<String>,
    photo: FacePhoto,
    faces: Rc<Avatars<PhotoFace>>,
    message: gtk::Label,
    find_faces: gtk::Button,
    fresh: Fresh,
}

/// Обличчя на фото й чи їх там шукали.
fn read_faces(collection: &Collection, path: &str) -> Result<(Vec<PhotoFace>, bool)> {
    Ok((
        collection.photo_faces(path)?,
        collection.has_scanned_faces(path)?,
    ))
}

fn title(path: &str) -> String {
    format!("People in “{}”", path::file_name(path))
}

impl PhotoPeopleWindow {
    pub(super) fn open(main: &MainWindow, collection: Arc<Collection>, path: String) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title(title(&path))
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .transient_for(main)
            .build();
        close_with(&window, main.upcast_ref());
        dialogs::frame::close_on_escape(&window);
        let people = Rc::new(Self {
            window,
            main: main.clone(),
            collection,
            path: RefCell::new(path),
            photo: FacePhoto::default(),
            faces: Avatars::list(&["avatar-rows"], main.pictures()),
            message: message("", &["muted"]),
            find_faces: button("Find faces"),
            fresh: Fresh::default(),
        });
        people.lay_out();
        people.connect();
        people.connect_actions();
        people.spawn(async |people| people.show_photo().await);
        people.reload_if_changed();
        people.window.present();
        people
    }

    fn lay_out(&self) {
        self.message.set_justify(gtk::Justification::Center);
        self.message.set_halign(gtk::Align::Center);
        self.message.set_visible(false);
        self.find_faces.set_halign(gtk::Align::Center);
        self.find_faces.set_visible(false);
        let explanation = stack(gtk::Orientation::Vertical, &["gap-3"]);
        explanation.append(&self.message);
        explanation.append(&self.find_faces);
        let explanation = Clamp::new(&explanation, MESSAGE_WIDTH);
        explanation.set_valign(gtk::Align::Center);
        let list = gtk::Overlay::builder().child(self.faces.widget()).build();
        list.add_overlay(&explanation);

        // Фото й список ділять висоту порівну.
        let halves = stack(gtk::Orientation::Vertical, &["gap-3"]);
        halves.set_homogeneous(true);
        halves.set_vexpand(true);
        halves.append(&self.photo);
        halves.append(&list);
        let content = stack(gtk::Orientation::Vertical, &["pad-4", "gap-3"]);
        content.set_size_request(MIN_WIDTH, MIN_HEIGHT);
        content.append(&halves);
        content.append(&message(
            "Double-click a face to open its person in People.",
            &["text-caption", "muted"],
        ));
        self.window.set_child(Some(&content));
    }

    fn connect(self: &Rc<Self>) {
        self.photo.connect_closure(
            "face-toggled",
            false,
            glib::closure_local!(
                #[weak_allow_none(rename_to = people)]
                self,
                move |_: FacePhoto, position: u32, is_chosen: bool| {
                    if let Some(people) = people
                        && is_chosen
                    {
                        people.faces.select_only(position, false);
                    }
                }
            ),
        );
        self.photo.connect_closure(
            "face-activated",
            false,
            glib::closure_local!(
                #[weak_allow_none(rename_to = people)]
                self,
                move |_: FacePhoto, position: u32| {
                    if let Some(people) = people
                        && let Some(face) = people.faces.at(position)
                    {
                        people.open_person(&face);
                    }
                }
            ),
        );
        self.faces.connect_selection_changed(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move || people.frame_selected()
        ));
        self.faces.connect_activate(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |face| people.open_person(&face)
        ));
        self.faces.connect_menu(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |place| {
                let place = *place;
                let parent = people.faces.view().clone();
                people.open_menu(parent, Some(place));
            }
        ));
        self.faces.connect_cells(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |cell| {
                cell.more.connect_clicked(glib::clone!(
                    #[weak]
                    people,
                    move |more| people.open_actions(more)
                ));
            }
        ));
        self.find_faces.connect_clicked(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |_| people.spawn(async |people| people.find().await)
        ));
        self.window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |window| {
                if window.is_active() {
                    people.reload_if_changed();
                }
            }
        ));
    }

    fn connect_actions(self: &Rc<Self>) {
        const ACTIONS: &[(&str, Run<PhotoPeopleWindow>)] = &[
            ("open-person", |people| {
                if let Some(face) = people.faces.only_selected() {
                    people.open_person(&face);
                }
            }),
            ("reject", PhotoPeopleWindow::reject),
            ("move-face-to-new", |people| {
                people.spawn(async |people| people.move_to_new().await);
            }),
        ];
        let group = actions(self, ACTIONS, |people, target| {
            if let Some(face) = people.faces.only_selected() {
                people
                    .start_change(move |collection| collection.assign_faces(&[face.face], target));
            }
        });
        self.window.insert_action_group("face", Some(&group));
    }

    /// Лишається з фото, де б воно тепер не лежало: обличчя звідти прочитає наступне
    /// [`Self::reload_if_changed`]. Без фото, якого в колекції вже немає, вікно закривається.
    pub(super) fn follow(&self, moves: &Moves) {
        let place = moves.place_of(&self.path.borrow());
        match place {
            Place::Same => {}
            Place::At(path) if self.collection.place().relative(&path).is_some() => {
                self.window.set_title(Some(&title(&path)));
                self.path.replace(path);
                self.fresh.forget();
            }
            Place::At(_) | Place::Gone => self.window.close(),
        }
    }

    fn spawn(self: &Rc<Self>, work: impl AsyncFnOnce(Rc<Self>) + 'static) {
        let people = Rc::clone(self);
        dialogs::spawn(&self.window, async move { work(people).await });
    }

    fn start_change(
        self: &Rc<Self>,
        change: impl FnOnce(&Collection) -> Result<()> + Send + 'static,
    ) {
        self.spawn(async move |people| {
            people.main.change_people(&people.window, change).await;
        });
    }

    /// Дістає фото чи кадр відео, на якому шукали обличчя.
    async fn show_photo(&self) {
        // Кадр відео читається секунди: місце під фото не стоїть порожнім.
        self.photo.set_message("Loading…");
        let path = self.path.borrow().clone();
        let photo = gio::spawn_blocking(move || {
            let photo = media::face_photo(&path);
            photo
                .inspect_err(|error| log::warn!("Failed to read \"{path}\": {error}"))
                .ok()
                .and_then(decode)
        });
        let photo = photo.await.ok().flatten();
        let message = match photo {
            Some(_) => "",
            None => "Could not read the file",
        };
        self.photo.set_message(message);
        self.photo.set_photo(photo.map(Cast::upcast));
    }

    // ---- Обличчя ----

    pub(in crate::window) fn reload_if_changed(self: &Rc<Self>) {
        if !self.fresh.start_loading(&self.collection) {
            return;
        }
        self.spawn(async |people| {
            let path = people.path.borrow().clone();
            let read = path.clone();
            let loading = people.fresh.load(
                &people.main,
                &people.window,
                &people.collection,
                move |collection| read_faces(collection, &read),
                |(faces, is_scanned)| {
                    if *people.path.borrow() == path {
                        people.show_faces(faces, is_scanned);
                    }
                },
            );
            loading.await;
            // Фото перейшло на інше місце посеред читання.
            if *people.path.borrow() != path {
                people.fresh.forget();
                people.reload_if_changed();
            }
        });
    }

    /// Показує прочитане; вибраним лишається те саме обличчя.
    fn show_faces(&self, faces: Vec<PhotoFace>, is_scanned: bool) {
        self.find_faces.set_visible(!is_scanned);
        let message = match (faces.is_empty(), is_scanned) {
            (false, _) => "",
            (true, true) => "No faces were found in this file.",
            (true, false) => "Faces have not been searched for in this file yet.",
        };
        show_text(&self.message, message);

        let bounds: Vec<_> = faces
            .iter()
            .map(|face| {
                let bounds = face.bounds;
                graphene::Rect::new(bounds.x, bounds.y, bounds.width, bounds.height)
            })
            .collect();
        self.photo.set_faces(&bounds, Selecting::One);
        for (frame, face) in self.photo.boxes().iter().zip(&faces) {
            frame.set_tooltip_text(Some(face_name(face)));
        }
        self.faces.set(faces);
        self.frame_selected();
    }

    /// Рамка вибраного обличчя — вибрана.
    fn frame_selected(&self) {
        let selected = self.faces.selected_positions();
        if let Some(frame) = selected
            .first()
            .and_then(|position| self.photo.boxes().get(*position as usize).cloned())
        {
            frame.set_active(true);
        }
    }

    /// Шукає обличчя в самому цьому файлі.
    async fn find(self: &Rc<Self>) {
        const TITLE: &str = "Finding faces";
        if self.main.is_running(Kind::Scan) {
            let text = "Files are being scanned already. Try again when it is done.";
            dialogs::info(&self.window, TITLE, text).await;
            return;
        }
        self.find_faces.set_visible(false);
        show_text(&self.message, "Finding faces...");
        let (collection, path) = (Arc::clone(&self.collection), self.path.borrow().clone());
        let found = self
            .main
            .run_over(&self.window, Kind::Scan, TITLE, move |job| {
                job.progress.report(None, path::file_name(&path));
                media::scan_file(&collection, &path)
            });
        dialogs::accept(&self.window, found.await).await;
        // Навіть якщо нічого не знайшлося, напис уже не той.
        self.fresh.forget();
        self.reload_if_changed();
    }

    fn open_person(&self, face: &PhotoFace) {
        if let Some(person) = &face.person {
            self.main.open_people(Some(person.id));
        }
    }

    fn reject(self: &Rc<Self>) {
        let face = self.faces.only_selected();
        if let Some((face, person)) = face.and_then(|face| Some((face.face, face.person?.id))) {
            self.start_change(move |collection| collection.reject_faces(&[face], person));
        }
    }

    async fn move_to_new(&self) {
        let Some(face) = self.faces.only_selected() else {
            return;
        };
        if let Some(name) = super::ask_new_person(&self.window, 1).await {
            self.main
                .change_people(&self.window, move |collection| {
                    collection.assign_faces_to_name(&[face.face], &name)
                })
                .await;
        }
    }

    // ---- Меню ----

    /// Меню обличчя, у рядку якого натиснули кнопку.
    fn open_actions(self: &Rc<Self>, more: &gtk::Button) {
        let face = self.faces.row_with(more.upcast_ref());
        let position = face.and_then(|face| self.faces.position_of(face.face));
        if let Some(position) = position {
            self.faces.select_only(position, true);
            self.open_menu(more.clone().upcast(), None);
        }
    }

    /// Меню вибраного обличчя. Пункти для нього читаються з бази, тож меню відкривається, коли
    /// вони готові, і лише якщо доти вибраним лишилося те саме обличчя.
    fn open_menu(self: &Rc<Self>, parent: gtk::Widget, place: Option<gdk::Rectangle>) {
        let Some(face) = self.faces.only_selected() else {
            return;
        };
        self.spawn(async move |people| {
            let read = dialogs::read(
                &people.window,
                &people.collection,
                Collection::named_persons,
            );
            let Some(known) = read.await else {
                return;
            };
            // Те саме обличчя тим часом могло стати чиїмось.
            let now = people.faces.only_selected();
            if let Some(now) = now.filter(|now| now.face == face.face)
                && parent.is_mapped()
            {
                popup(&face_menu(&now, known), &parent, place.as_ref());
            }
        });
    }
}

fn face_menu(face: &PhotoFace, mut known: Vec<(i64, String)>) -> gio::Menu {
    let menu = gio::Menu::new();
    let name = face
        .person
        .as_ref()
        .and_then(|person| person.name.as_deref());
    if let Some(person) = &face.person {
        menu.append(Some("Open in People"), Some("face.open-person"));
        menu.append(Some(&reject_label(name)), Some("face.reject"));
        known.retain(|(id, _)| *id != person.id);
    }
    let title = if name.is_some() { "Move to" } else { "This is" };
    menu.append_item(&move_menu(title, &known, "face"));
    menu
}
