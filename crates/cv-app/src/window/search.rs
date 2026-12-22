//! Пошук: знайдене показується на місці теки й лишається під кнопкою, доки його не забудуть.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::fmt::Write;
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use cv_collection::duplicates::Options;
use cv_core::cancel::Cancel;
use cv_core::path;
use cv_core::progress::Progress;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::MainWindow;
use super::navigation::Direction;
use super::work::{Follower, Moves, Place};
use crate::dialogs;
use crate::dialogs::search::{CollectionSamples, Known, Samples, SearchOptions, SearchWindow};
use crate::files::search::{self, Finding, Person, Query, Request};
use crate::files::{Entry, FileModel};
use crate::widgets::has_keyboard;

const NOTHING_FOUND: &str = "No items match your query";

/// Більше рядків дублікатів не показується: решту варто шукати з меншою відстанню.
const MAX_DUPLICATE_ROWS: usize = 100_000;

/// Як часто знайдене додається у список.
const PORTION: Duration = Duration::from_millis(50);
/// Як часто змінюються крапки після слова «Searching».
const DOTS: Duration = Duration::from_millis(500);

/// Пошук і те, що він знайшов.
#[derive(Debug)]
pub(super) struct Results {
    request: Arc<Request>,
    pub(super) files: FileModel,
    /// Що написано в полі шляху.
    pub(super) status: RefCell<String>,
    is_finished: Cell<bool>,
    cancel: Arc<Cancel>,
    /// Де була прокрутка, коли від результатів пішли.
    offset: Cell<f64>,
}

impl Results {
    /// Людина, чиї фото шукали, якщо вона в запиті одна.
    pub(super) fn person(&self) -> Option<&Person> {
        match &*self.request {
            Request::Query(query) => match &query.persons[..] {
                [person] => Some(person),
                _ => None,
            },
            Request::Duplicates { .. } => None,
        }
    }
}

impl MainWindow {
    /// Чи на екрані результати пошуку, а не тека.
    #[must_use]
    pub fn is_searching(&self) -> bool {
        self.imp().is_searching.get()
    }

    /// Результати, якщо вони на екрані.
    pub(super) fn results_on_screen(&self) -> Option<Rc<Results>> {
        self.is_searching()
            .then(|| self.imp().results.borrow().clone())
            .flatten()
    }

    /// Шукає за назвою в поточній теці та її підтеках.
    pub fn search_name(&self, name: &str) {
        self.search(Request::Query(Query {
            directory: self.directory(),
            name: name.to_owned(),
            ..Query::default()
        }));
    }

    /// Корінь колекції або показана тека.
    fn search_directory(&self, whole_collection: bool) -> String {
        match self.collection() {
            Some(collection) if whole_collection => collection.place().root().to_owned(),
            _ => self.directory(),
        }
    }

    /// Питає, що вважати дублікатами, і шукає їх у колекції.
    pub(super) async fn find_duplicates(&self) {
        let remembered = &self.imp().duplicate_search;
        let is_wanted = dialogs::duplicates(self.upcast_ref(), remembered).await;
        if !is_wanted {
            return;
        }
        let search = remembered.get();
        self.search(Request::Duplicates {
            directory: self.search_directory(search.whole_collection),
            options: Options {
                max_distance: search.max_distance,
                grouping: search.grouping,
                max_rows: MAX_DUPLICATE_ROWS,
            },
        });
    }

    /// Відкриває вікно пошуку в колекції; `sample` стає зразком, на який шукати схожі в усій
    /// колекції. Відкрите вікно лишається з усім, що в ньому введено, хіба що зразок новий.
    pub(super) async fn open_search(&self, sample: Option<String>) {
        let Some(collection) = self.collection() else {
            return;
        };
        let read = dialogs::read(self.upcast_ref(), &collection, |collection| {
            Ok((
                collection.used_tags()?,
                collection.named_persons()?,
                collection.grouping_settings()?,
            ))
        });
        let Some((tags, persons, grouping)) = read.await else {
            return;
        };
        let persons = persons.into_iter().map(|(id, name)| Person {
            id,
            name: Some(name),
        });
        let known = Known {
            tags,
            persons: persons.collect(),
        };

        let opened = self.imp().search_window.borrow().clone();
        let samples = match opened {
            Some(opened) if sample.is_none() => {
                opened.update(known);
                opened.window().present();
                return;
            }
            Some(opened) => {
                opened.window().destroy();
                opened.samples()
            }
            None => Arc::new(CollectionSamples::new(collection)),
        };
        let mut options = self.imp().search_options.get().unwrap_or(SearchOptions {
            by_face: false,
            max_distance: 0,
            strictness: grouping.strictness,
            whole_collection: false,
        });
        if sample.is_some() {
            options.by_face = false;
            options.whole_collection = true;
        }
        self.show_search_window(known, options, samples, sample);
    }

    fn show_search_window(
        &self,
        known: Known,
        options: SearchOptions,
        samples: Arc<dyn Samples>,
        sample: Option<String>,
    ) {
        let opened = SearchWindow::open(
            self.upcast_ref(),
            known,
            options,
            samples,
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |options| window.imp().search_options.set(Some(options))
            ),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |mut query, whole_collection| {
                    query.directory = window.search_directory(whole_collection);
                    window.search(Request::Query(query));
                }
            ),
        );
        opened.window().connect_unmap(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.imp().search_window.take();
                // Крім поля, у якому тим часом щось набирають.
                if !window.is_typing_in_field() {
                    window.layout().files.grab_focus();
                }
            }
        ));
        self.bind_to_collection(opened.window());
        if let Some(sample) = sample {
            opened.set_sample(&sample);
        }
        self.imp().search_window.replace(Some(opened));
    }

    /// Новий пошук замінює попередній разом із його результатами.
    pub fn search(&self, request: Request) {
        self.cancel_loading();
        self.stop_search();
        let results = Rc::new(Results {
            request: Arc::new(request),
            files: FileModel::default(),
            status: RefCell::default(),
            is_finished: Cell::new(false),
            cancel: Arc::new(Cancel::new()),
            offset: Cell::new(0.0),
        });
        self.watch_model(&results.files);
        self.imp().results.replace(Some(Rc::clone(&results)));
        self.show_search();
        self.spawn(async move |window| window.collect(&results).await);
    }

    /// Показує знайдене в міру того, як воно знаходиться.
    async fn collect(&self, results: &Rc<Results>) {
        let (sender, found) = mpsc::channel();
        let progress = Arc::new(Progress::new());
        let finding = Finding {
            found: sender,
            progress: Arc::clone(&progress),
            cancel: Arc::clone(&results.cancel),
        };
        let request = Arc::clone(&results.request);
        let (collection, filter) = (self.collection(), self.filter());
        let mut searching = std::pin::pin!(gio::spawn_blocking(move || {
            request.run(collection.as_deref(), &filter, &finding)
        }));
        let started = Instant::now();
        let outcome = loop {
            let outcome = glib::future_with_timeout(PORTION, searching.as_mut()).await;
            // Скасований пошук більше нікому не потрібен.
            if results.cancel.is_cancelled() {
                return;
            }
            let portion: Vec<_> = found.try_iter().flatten().collect();
            if !portion.is_empty() {
                results.files.append(portion);
                self.show_chip();
            }
            if let Ok(outcome) = outcome {
                break outcome;
            }
            let dots = started.elapsed().as_millis() / DOTS.as_millis() % 4;
            let mut status = format!("Searching{}", &"..."[..dots as usize]);
            if let Some(done) = progress.latest().fraction {
                let _ = write!(status, " {:.0}%", (done * 100.0).floor());
            }
            self.set_search_status(results, &status);
        };

        results.is_finished.set(true);
        let summary = match &outcome {
            Ok(Ok(summary)) => summary,
            _ => search::FINISHED,
        };
        self.set_search_status(results, summary);
        self.show_message();
        match outcome {
            Ok(Ok(_)) => {}
            Ok(Err(error)) => self.show_error(&error).await,
            Err(_) => self.show_error("The search failed unexpectedly.").await,
        }
    }

    fn set_search_status(&self, results: &Rc<Results>, status: &str) {
        results.status.replace(status.to_owned());
        if self.is_on_screen(results) && !has_keyboard(&self.layout().path) {
            self.layout().path.set_text(status);
        }
    }

    fn is_on_screen(&self, results: &Rc<Results>) -> bool {
        self.results_on_screen()
            .is_some_and(|shown| Rc::ptr_eq(&shown, results))
    }

    /// Показує знайдене останнім пошуком: виділення й прокрутка — ті, з якими від нього пішли.
    pub fn show_search(&self) {
        let imp = self.imp();
        let Some(results) = imp.results.borrow().clone() else {
            return;
        };
        self.cancel_loading();
        self.remember_scroll();
        imp.is_searching.set(true);
        let files = &self.layout().files;
        files.set_model(&results.files);
        files.restore_scroll(results.offset.get());
        files.grab_focus();
        self.show_state();
    }

    /// Прибирає результати з екрана; вони лишаються під кнопкою.
    pub(super) fn leave_search(&self) {
        let Some(results) = self.results_on_screen() else {
            return;
        };
        let layout = self.layout();
        results.offset.set(layout.files.scroll_offset());
        self.imp().is_searching.set(false);
        // Повернулися до теки: у ній нічого не виділено, які б назви не збіглися.
        self.imp().folder.unselect_all();
        layout.files.set_model(&self.imp().folder);
    }

    /// Знову показує теку під результатами.
    pub async fn close_search(&self) {
        if !self.is_searching() {
            return;
        }
        let directory = self.directory();
        self.leave_search();
        self.return_to_scroll(&directory);
        self.layout().files.grab_focus();
        self.show_state();
        // За час пошуку тека могла змінитися чи зникнути.
        self.reload_now().await;
        if self.directory() == directory && !std::path::Path::new(&directory).is_dir() {
            self.travel(1, Direction::Back).await;
        }
    }

    /// Забуває результати й спиняє пошук.
    pub(super) fn forget_search(&self) {
        self.stop_search();
        let was_on_screen = self.is_searching();
        self.leave_search();
        self.imp().results.replace(None);
        self.layout().search.set_text("");
        self.show_state();
        if was_on_screen {
            self.return_to_scroll(&self.directory());
            self.reload();
        }
    }

    fn stop_search(&self) {
        if let Some(results) = &*self.imp().results.borrow() {
            results.cancel.cancel();
        }
    }

    /// Що написати замість порожнього списку знайденого.
    pub(super) fn nothing_found(results: &Results) -> &'static str {
        if results.is_finished.get() && results.files.n_items() == 0 {
            NOTHING_FOUND
        } else {
            ""
        }
    }

    /// Кнопка на панелі: що шукали, скільки знайшли, чи це зараз на екрані.
    pub(super) fn show_chip(&self) {
        let chip = &self.layout().chip;
        let results = self.imp().results.borrow();
        chip.set_visible(results.is_some());
        if let Some(results) = &*results {
            let found = results.files.n_items() as usize;
            let title = results.request.title();
            chip.set_search(&title, found, self.is_searching());
            // Довгий запит у самій кнопці обрізано.
            let place = path::file_name(results.request.directory());
            chip.set_tooltip_text(Some(&format!(
                "{title}\nReturn to search results in \"{place}\""
            )));
        }
    }

    /// Прибирає з результатів те, що запиту більше не відповідає.
    pub(super) fn drop_results(&self, results: &Results, entries: &[Entry]) {
        let gone: HashSet<_> = entries
            .iter()
            .map(|entry| (entry.directory(), entry.name()))
            .collect();
        self.layout().files.keep_keyboard(|| {
            results
                .files
                .remove(|entry| gone.contains(&(entry.directory(), entry.name())));
        });
        self.show_chip();
        self.show_message();
    }

    /// Прибирає з результатів видалене й показує перенесене на новому місці, навіть якщо
    /// результати зараз не на екрані.
    pub(super) fn follow_moves(&self, moves: &Moves) {
        let results = self.imp().results.borrow().clone();
        let Some(results) = results.filter(|_| !moves.is_empty()) else {
            return;
        };
        let mut follower = Follower::new(moves);
        let files = &self.layout().files;
        if self.is_on_screen(&results) {
            files.keep_scroll();
        }
        files.keep_keyboard(|| {
            results
                .files
                .remove(|entry| follower.place_of(entry) == Place::Gone);
            results
                .files
                .replace_where(|entry| match follower.place_of(entry) {
                    Place::At(path) => Some(entry.moved_to(&path)),
                    Place::Same | Place::Gone => None,
                });
        });
        self.show_chip();
        self.show_message();
    }

    /// Ctrl+F: у поле пошуку, а з нього — у вікно пошуку в колекції.
    pub(super) fn focus_search(&self) {
        let search = self.layout().search.input();
        if has_keyboard(search) && self.collection().is_some() {
            self.layout().files.grab_focus();
            self.spawn(async |window| window.open_search(None).await);
        } else {
            search.grab_focus();
        }
    }

    /// Escape у списку: результати пошуку закриваються, виділення знімається.
    pub(super) fn escape(&self) {
        if self.is_searching() {
            self.spawn(async |window| window.close_search().await);
        }
        self.layout().files.unselect();
    }
}
