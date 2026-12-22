//! Картка зразка: файл, на який схоже те, що шукають, або обличчя на ньому.

use std::cell::{OnceCell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};

use cv_collection::collection::Collection;
use cv_collection::error::Error;
use cv_collection::media::{self, FaceSample, Sample};
use cv_collection::people::GroupingSettings;
use cv_collection::search::Similar;
use cv_core::cancel::Cancel;
use cv_core::path;
use cv_media::faces::{FaceFinder, Vector};
use cv_media::kind::MediaKind;
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene, pango};

use super::SearchOptions;
use crate::dialogs::fields::{distance, distance_field};
use crate::files::pictures::decode;
use crate::files::search::Like;
use crate::files::{copied_files, has_files, has_image};
use crate::widgets::face_photo::{Selecting, face_avatar};
use crate::widgets::form::card;
use crate::widgets::{Choice, FacePhoto, Size, SliderField, icon, icon_button, label, line, stack};

const DROP_HINT: &str = "Drop a photo or video here or paste it (Ctrl+V)";
const PROCESSING: &str = "Processing…";
const UNSUPPORTED: &str = "Not an image or video";
const UNREADABLE: &str = "Could not read the image";
const CLIPBOARD_IMAGE: &str = "Image from clipboard";
const FINDING_FACES: &str = "Finding faces…";
const FACES_FAILED: &str = "Could not find faces in this photo";
const NO_FACES: &str = "No faces found in this photo";
const CHOOSE_FACES: &str = "Click the faces to search by";
const ONE_FACE: &str = "Photos with this face";

/// Більша відстань — це вже зовсім інша картинка.
const MAX_DISTANCE: i32 = 16;
const STRICTNESS_WIDTH: i32 = 150;
const MIN_PHOTO_HEIGHT: i32 = 160;

/// Що вікно пошуку дізнається про зразок; кличеться не з головного потоку.
pub trait Samples: std::fmt::Debug + Send + Sync {
    /// Мініатюра й перцептивний хеш.
    ///
    /// # Errors
    ///
    /// Файл не прочитати.
    fn picture(&self, path: &str) -> Result<Sample, Error>;

    /// Обличчя зліва направо й фото, на якому їх показати.
    ///
    /// # Errors
    ///
    /// Файл не прочитати або не завантажилися моделі.
    fn faces(&self, path: &str) -> Result<FaceSample, Error>;
}

/// Зразки для пошуку у відкритій колекції.
#[derive(Debug)]
pub struct CollectionSamples {
    collection: Arc<Collection>,
    /// Моделі довго завантажуються, тож лишаються, доки відкрите вікно.
    finder: Mutex<Option<Arc<FaceFinder>>>,
}

impl CollectionSamples {
    /// Зразки для цієї колекції.
    #[must_use]
    pub fn new(collection: Arc<Collection>) -> Self {
        Self {
            collection,
            finder: Mutex::default(),
        }
    }
}

impl Samples for CollectionSamples {
    fn picture(&self, path: &str) -> Result<Sample, Error> {
        media::sample(&self.collection, path)
    }

    fn faces(&self, path: &str) -> Result<FaceSample, Error> {
        let mut loaded = self.finder.lock().unwrap_or_else(PoisonError::into_inner);
        let finder = if let Some(finder) = &*loaded {
            Arc::clone(finder)
        } else {
            Arc::clone(loaded.insert(Arc::new(FaceFinder::load()?)))
        };
        drop(loaded);
        media::face_sample(&finder, path)
    }
}

/// Одна з двох частин зразка, які рахуються окремо.
#[derive(Debug, Default)]
enum Part<T> {
    #[default]
    None,
    Working,
    Failed,
    Ready(T),
}

impl<T> Part<T> {
    fn of(result: Option<T>) -> Self {
        result.map_or(Self::Failed, Self::Ready)
    }

    fn is_working(&self) -> bool {
        matches!(self, Self::Working)
    }

    fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(part) => Some(part),
            _ => None,
        }
    }
}

#[derive(Debug)]
struct Picture {
    thumbnail: Option<gdk::Texture>,
    p_hash: i64,
}

#[derive(Debug)]
struct Faces {
    photo: Option<gdk::Texture>,
    /// Місця облич у частках від розмірів фото.
    places: Vec<graphene::Rect>,
    vectors: Vec<Vector>,
}

#[derive(Debug, Default)]
struct State {
    /// Назва зразка; `None` — його немає.
    name: Option<String>,
    /// Чому його немає, коли файл не підійшов.
    problem: &'static str,
    picture: Part<Picture>,
    faces: Part<Faces>,
}

/// Звідки береться зразок. Тимчасовий файл живе, доки його читають.
#[derive(Debug, Clone)]
enum Source {
    File(String),
    Pasted(Arc<tempfile::TempPath>),
}

impl Source {
    fn path(&self) -> String {
        match self {
            Self::File(path) => path.clone(),
            Self::Pasted(file) => file.to_string_lossy().into_owned(),
        }
    }
}

type Handler<T> = OnceCell<Box<dyn Fn(T)>>;

/// Картка зразка.
pub(super) struct SampleCard {
    samples: Arc<dyn Samples>,
    state: RefCell<State>,
    /// Скасовується, щойно зразок змінився: порахованого для попереднього вже ніхто не чекає.
    current: RefCell<Arc<Cancel>>,

    card: gtk::Box,
    mode: Choice,
    status_row: gtk::Box,
    status: gtk::Label,
    clear: gtk::Button,
    photo: FacePhoto,
    controls: gtk::Stack,
    distance: SliderField,
    hint: gtk::Label,
    avatars: gtk::Box,
    /// Перемикачі під фото; вибрані обличчя — це вибрані вони.
    faces: RefCell<Vec<gtk::ToggleButton>>,
    strictness: SliderField,

    options_changed: Handler<()>,
    ready_changed: Handler<bool>,
}

impl std::fmt::Debug for SampleCard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SampleCard")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

/// Сторінки з повзунками.
const PICTURE_PAGE: &str = "picture";
const FACE_PAGE: &str = "face";

impl SampleCard {
    pub(super) fn new(samples: Arc<dyn Samples>, options: SearchOptions) -> Rc<Self> {
        let mode = Choice::with_tips(&[
            ("Similar picture", "Pictures that look like this one"),
            ("Face", "Photos with the faces chosen on this one"),
        ]);
        mode.set_selected(u32::from(options.by_face));

        let status = line("", pango::EllipsizeMode::End, &["text-small"]);
        status.set_hexpand(true);
        let clear = icon_button(icon::CLOSE, Size::Small, "Remove image");
        let photo = FacePhoto::default();
        photo.set_vexpand(true);
        photo.set_size_request(-1, MIN_PHOTO_HEIGHT);

        let distance = distance_field(MAX_DISTANCE, options.max_distance);
        distance.set_valign(gtk::Align::Start);
        let strictness =
            SliderField::new("Strictness", 0, i32::from(GroupingSettings::MAX_STRICTNESS));
        strictness.set_tooltip_text(Some(
            "How similar the faces must be: the same scale as grouping in People. \
             Higher is stricter.",
        ));
        strictness.set_valign(gtk::Align::Center);
        strictness.set_size_request(STRICTNESS_WIDTH, -1);
        strictness.set_value(i32::from(options.strictness));

        let sample = Rc::new(Self {
            samples,
            state: RefCell::default(),
            current: RefCell::default(),
            card: card(None),
            mode,
            status_row: stack(gtk::Orientation::Horizontal, &["gap-2"]),
            status,
            clear,
            photo,
            controls: gtk::Stack::new(),
            distance,
            hint: line("", pango::EllipsizeMode::End, &["label-above"]),
            avatars: stack(gtk::Orientation::Horizontal, &["gap-2"]),
            faces: RefCell::default(),
            strictness,
            options_changed: OnceCell::new(),
            ready_changed: OnceCell::new(),
        });
        sample.lay_out();
        sample.connect();
        sample.show();
        sample
    }

    fn lay_out(&self) {
        let heading = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        let title = label("Picture", &["text-heading"]);
        title.set_hexpand(true);
        heading.append(&title);
        heading.append(&self.mode);
        self.status_row.append(&self.status);
        self.status_row.append(&self.clear);

        // Невидиме обличчя тримає висоту ряду, доки справжніх іще немає.
        let faces = gtk::Overlay::new();
        let placeholder = face_avatar(None);
        placeholder.set_opacity(0.0);
        placeholder.set_sensitive(false);
        placeholder.set_can_target(false);
        faces.set_child(Some(&placeholder));
        faces.add_overlay(
            &gtk::ScrolledWindow::builder()
                .vscrollbar_policy(gtk::PolicyType::Never)
                .child(&self.avatars)
                .build(),
        );
        faces.set_hexpand(true);
        let face_controls = stack(gtk::Orientation::Horizontal, &["gap-3"]);
        face_controls.append(&faces);
        face_controls.append(&self.strictness);
        let face_page = stack(gtk::Orientation::Vertical, &[]);
        face_page.append(&self.hint);
        face_page.append(&face_controls);

        // Обидві сторінки однакові на зріст: фото не змінює розміру ні від режиму, ні від того,
        // знайшлися обличчя чи ще ні.
        self.controls.add_named(&self.distance, Some(PICTURE_PAGE));
        self.controls.add_named(&face_page, Some(FACE_PAGE));

        self.card.set_vexpand(true);
        self.card.append(&heading);
        self.card.append(&self.status_row);
        self.card.append(&self.photo);
        self.card.append(&self.controls);
    }

    fn connect(self: &Rc<Self>) {
        self.clear.connect_clicked(glib::clone!(
            #[weak(rename_to = sample)]
            self,
            move |_| sample.drop_sample("")
        ));
        self.mode.connect_selected_notify(glib::clone!(
            #[weak(rename_to = sample)]
            self,
            move |_| {
                sample.show();
                sample.tell_options();
            }
        ));
        for slider in [&self.distance, &self.strictness] {
            slider.connect_value_notify(glib::clone!(
                #[weak(rename_to = sample)]
                self,
                move |_| sample.tell_options()
            ));
        }
    }

    pub(super) fn samples(&self) -> Arc<dyn Samples> {
        Arc::clone(&self.samples)
    }

    pub(super) fn widget(&self) -> &gtk::Box {
        &self.card
    }

    /// Кличе `handler`, коли користувач щось перемкнув або посунув.
    pub(super) fn connect_options_changed(&self, handler: impl Fn() + 'static) {
        let _ = self.options_changed.set(Box::new(move |()| handler()));
    }

    /// Каже, чи можна вже шукати: доки зразок рахується, нема за чим.
    pub(super) fn connect_ready_changed(&self, handler: impl Fn(bool) + 'static) {
        let _ = self.ready_changed.set(Box::new(handler));
    }

    fn tell_options(&self) {
        if let Some(handler) = self.options_changed.get() {
            handler(());
        }
    }

    fn is_by_face(&self) -> bool {
        self.mode.selected() == 1
    }

    pub(super) fn options(&self) -> SearchOptions {
        SearchOptions {
            by_face: self.is_by_face(),
            max_distance: distance(&self.distance),
            strictness: u8::try_from(self.strictness.value()).unwrap_or(0),
            whole_collection: false,
        }
    }

    /// На що має бути схоже знайдене; `None` — байдуже.
    pub(super) fn like(&self) -> Option<Like> {
        let (state, options) = (self.state.borrow(), self.options());
        if !options.by_face {
            return state.picture.ready().map(|picture| {
                Like::Picture(Similar {
                    p_hash: picture.p_hash,
                    max_distance: options.max_distance,
                })
            });
        }
        let vectors: Vec<_> = state
            .faces
            .ready()?
            .vectors
            .iter()
            .zip(&*self.faces.borrow())
            .filter(|(_, face)| face.is_active())
            .map(|(vector, _)| *vector)
            .collect();
        (!vectors.is_empty()).then_some(Like::Faces {
            vectors,
            strictness: options.strictness,
        })
    }

    // ---- Новий зразок ----

    /// Файл або зображення з буфера обміну стає зразком; решту вставляє саме поле вводу.
    pub(super) fn paste(self: &Rc<Self>, clipboard: &gdk::Clipboard) -> glib::Propagation {
        let formats = clipboard.formats();
        let (with_files, with_image) = (has_files(&formats), has_image(&formats));
        if !with_files && !with_image {
            return glib::Propagation::Proceed;
        }
        glib::spawn_future_local(glib::clone!(
            #[strong(rename_to = sample)]
            self,
            #[strong]
            clipboard,
            async move {
                if with_files {
                    let paths = copied_files(&clipboard).await;
                    if !paths.is_empty() || !with_image {
                        sample.take_files(&paths);
                        return;
                    }
                }
                match clipboard.read_texture_future().await {
                    Ok(Some(image)) => sample.take_image(image).await,
                    _ => sample.drop_sample(UNREADABLE),
                }
            }
        ));
        glib::Propagation::Stop
    }

    /// Робить зразком перший із файлів.
    pub(super) fn take_files(self: &Rc<Self>, paths: &[String]) {
        match paths.first() {
            Some(path) if MediaKind::of(path).is_some() => {
                let name = path::file_name(path).to_owned();
                let current = self.begin(name);
                self.process(Source::File(path.clone()), &current);
            }
            _ => self.drop_sample(UNSUPPORTED),
        }
    }

    /// Зображення проходить той самий шлях, що й файли, тож спершу стає файлом.
    async fn take_image(self: &Rc<Self>, image: gdk::Texture) {
        let current = self.begin(CLIPBOARD_IMAGE.to_owned());
        let saved = gio::spawn_blocking(move || {
            let file = tempfile::Builder::new().suffix(".png").tempfile()?;
            std::fs::write(file.path(), image.save_to_png_bytes())?;
            Ok::<_, std::io::Error>(file.into_temp_path())
        })
        .await;
        if current.is_cancelled() {
            return;
        }
        if let Ok(Ok(file)) = saved {
            self.process(Source::Pasted(Arc::new(file)), &current);
        } else {
            log::error!("Failed to save the image from the clipboard: {saved:?}");
            self.drop_sample(UNREADABLE);
        }
    }

    /// Забуває попередній зразок; новий ще рахується.
    fn begin(self: &Rc<Self>, name: String) -> Arc<Cancel> {
        self.replace(State {
            name: Some(name),
            problem: "",
            picture: Part::Working,
            faces: Part::Working,
        })
    }

    /// Прибирає зразок; `problem` пояснює, чому, а порожнє — так захотів користувач.
    fn drop_sample(self: &Rc<Self>, problem: &'static str) {
        self.replace(State {
            problem,
            ..State::default()
        });
    }

    fn replace(self: &Rc<Self>, state: State) -> Arc<Cancel> {
        self.state.replace(state);
        self.show_avatars(&[]);
        self.show();
        let current = Arc::new(Cancel::new());
        self.current.replace(Arc::clone(&current)).cancel();
        current
    }

    /// Мініатюра й обличчя рахуються окремо: схожу картинку можна шукати, не чекаючи на обличчя.
    fn process(self: &Rc<Self>, source: Source, current: &Arc<Cancel>) {
        let samples = Arc::clone(&self.samples);
        self.collect(
            source.clone(),
            current,
            move |path| {
                let sample = samples.picture(path)?;
                Ok(Picture {
                    thumbnail: decode(sample.thumbnail),
                    p_hash: sample.p_hash,
                })
            },
            |sample, picture| sample.state.borrow_mut().picture = Part::of(picture),
        );
        let samples = Arc::clone(&self.samples);
        self.collect(
            source,
            current,
            move |path| {
                let sample = samples.faces(path)?;
                let places = sample.faces.iter().map(|face| {
                    let bounds = face.bounds;
                    graphene::Rect::new(bounds.x, bounds.y, bounds.width, bounds.height)
                });
                let places = places.collect();
                let (vectors, avatars): (Vec<_>, Vec<_>) = sample
                    .faces
                    .into_iter()
                    .map(|face| (face.vector, decode(face.avatar)))
                    .unzip();
                let faces = Faces {
                    photo: decode(sample.preview),
                    places,
                    vectors,
                };
                Ok((faces, avatars))
            },
            |sample, found| {
                let (faces, avatars) = found.unzip();
                sample.state.borrow_mut().faces = Part::of(faces);
                sample.show_avatars(&avatars.unwrap_or_default());
            },
        );
    }

    /// Рахує частину зразка у своєму потоці й кладе її на місце, якщо зразок той самий.
    fn collect<T: Send + 'static>(
        self: &Rc<Self>,
        source: Source,
        current: &Arc<Cancel>,
        compute: impl FnOnce(&str) -> Result<T, Error> + Send + 'static,
        keep: impl FnOnce(&Rc<Self>, Option<T>) + 'static,
    ) {
        let (sample, current) = (Rc::downgrade(self), Arc::clone(current));
        glib::spawn_future_local(async move {
            let is_replaced = Arc::clone(&current);
            let computed = gio::spawn_blocking(move || {
                if is_replaced.is_cancelled() {
                    return None;
                }
                let path = source.path();
                compute(&path)
                    .inspect_err(|error| log::error!("Failed to process \"{path}\": {error}"))
                    .ok()
            })
            .await;
            if let Some(sample) = sample.upgrade()
                && !current.is_cancelled()
            {
                keep(&sample, computed.ok().flatten());
                sample.show();
            }
        });
    }

    // ---- Вигляд ----

    /// Ставить під фото нові обличчя; єдине вибирається саме.
    fn show_avatars(self: &Rc<Self>, avatars: &[Option<gdk::Texture>]) {
        while let Some(old) = self.avatars.first_child() {
            self.avatars.remove(&old);
        }
        let faces: Vec<_> = (1..)
            .zip(avatars)
            .map(|(number, avatar)| {
                let name = format!("Face {number}");
                let face = face_avatar(avatar.clone().map(Cast::upcast));
                crate::widgets::button::describe(&face, &name);
                face.set_active(avatars.len() == 1);
                self.avatars.append(&face);
                face.connect_toggled(glib::clone!(
                    #[weak(rename_to = sample)]
                    self,
                    move |_| sample.show_choice()
                ));
                face
            })
            .collect();
        self.faces.replace(faces);
    }

    /// Показує зразок, рамки облич на ньому й те, що про них треба знати.
    fn show(&self) {
        let state = self.state.borrow();
        let is_by_face = self.is_by_face();
        let (picture, faces) = (state.picture.ready(), state.faces.ready());
        let is_working = state.picture.is_working() || state.faces.is_working();
        let has_sample = picture.is_some() || faces.is_some();

        // Фото облич більше за мініатюру: на ньому видно й дрібні обличчя.
        let photo = faces
            .and_then(|faces| faces.photo.clone())
            .or_else(|| picture.and_then(|picture| picture.thumbnail.clone()));
        let is_empty = photo.is_none() && !is_working;
        self.photo
            .set_message(if is_empty { DROP_HINT } else { "" });
        self.photo.set_photo(photo.map(Cast::upcast));
        let places = faces.filter(|_| is_by_face).map(|faces| &*faces.places);
        self.photo
            .set_faces(places.unwrap_or_default(), Selecting::Many);
        for (on_photo, below) in self.photo.boxes().iter().zip(&*self.faces.borrow()) {
            on_photo.set_tooltip_text(below.tooltip_text().as_deref());
            below
                .bind_property("active", on_photo, "active")
                .bidirectional()
                .sync_create()
                .build();
        }

        let status = match &state.name {
            Some(name) if has_sample => name,
            Some(_) if is_working => PROCESSING,
            Some(_) => UNREADABLE,
            None => state.problem,
        };
        self.status.set_label(status);
        self.status_row.set_visible(!status.is_empty());
        self.clear.set_visible(has_sample);

        let page = if is_by_face { FACE_PAGE } else { PICTURE_PAGE };
        self.controls.set_visible_child_name(page);
        self.distance.set_sensitive(picture.is_some());
        let is_waiting = state.picture.is_working() || (is_by_face && state.faces.is_working());
        drop(state);
        self.show_choice();
        if let Some(handler) = self.ready_changed.get() {
            handler(!is_waiting);
        }
    }

    /// Каже, що означають вибрані обличчя.
    fn show_choice(&self) {
        let faces = self.faces.borrow();
        let chosen = faces.iter().filter(|face| face.is_active()).count();
        let state = self.state.borrow();
        let hint = match &state.faces {
            Part::None => "",
            Part::Working => FINDING_FACES,
            Part::Failed => FACES_FAILED,
            Part::Ready(_) if faces.is_empty() => NO_FACES,
            Part::Ready(_) if chosen == 0 => CHOOSE_FACES,
            Part::Ready(_) if chosen == 1 => ONE_FACE,
            Part::Ready(_) => &format!("Photos with all {chosen} faces"),
        };
        self.hint.set_label(hint);
        self.strictness.set_sensitive(chosen > 0);
    }
}
