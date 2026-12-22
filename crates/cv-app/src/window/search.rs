//! Пошук: знайдене показується на місці теки й лишається під кнопкою, доки його не забудуть.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use cv_core::cancel::Cancel;
use cv_core::path;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::MainWindow;
use super::navigation::Direction;
use super::work::{Follower, Moves, Place};
use crate::files::FileModel;
use crate::files::search::{self, Finding};

const NOTHING_FOUND: &str = "No items match your query";

/// Як часто знайдене додається у список.
const PORTION: Duration = Duration::from_millis(50);
/// Як часто змінюються крапки після слова «Searching».
const DOTS: Duration = Duration::from_millis(500);

/// Пошук і те, що він знайшов.
#[derive(Debug)]
pub(super) struct Results {
    /// Запит словами — для кнопки результатів.
    title: String,
    /// Тека, у якій шукають.
    directory: String,
    pub(super) files: FileModel,
    /// Що написано в полі шляху.
    pub(super) status: RefCell<String>,
    is_finished: Cell<bool>,
    cancel: Arc<Cancel>,
    /// Де була прокрутка, коли від результатів пішли.
    offset: Cell<f64>,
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
        let directory = self.directory();
        let (collection, filter) = (self.host().collection(), self.filter());
        let name = name.to_owned();
        self.start_search(format!("\"{name}\""), directory.clone(), move |finding| {
            search::by_name(collection.as_deref(), &directory, &name, &filter, finding)
        });
    }

    /// Новий пошук замінює попередній разом із його результатами. Шукає `find` у своєму потоці;
    /// `title` — запит словами.
    pub(super) fn start_search(
        &self,
        title: String,
        directory: String,
        find: impl FnOnce(&Finding) -> Result<(), String> + Send + 'static,
    ) {
        self.cancel_loading();
        self.stop_search();
        let results = Rc::new(Results {
            title,
            directory,
            files: FileModel::default(),
            status: RefCell::default(),
            is_finished: Cell::new(false),
            cancel: Arc::new(Cancel::new()),
            offset: Cell::new(0.0),
        });
        self.watch_model(&results.files);
        self.imp().results.replace(Some(Rc::clone(&results)));
        self.show_search();
        self.spawn(async move |window| window.collect(&results, find).await);
    }

    /// Показує знайдене в міру того, як воно знаходиться.
    async fn collect(
        &self,
        results: &Rc<Results>,
        find: impl FnOnce(&Finding) -> Result<(), String> + Send + 'static,
    ) {
        let (sender, found) = mpsc::channel();
        let finding = Finding {
            found: sender,
            cancel: Arc::clone(&results.cancel),
        };
        let mut searching = std::pin::pin!(gio::spawn_blocking(move || find(&finding)));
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
            self.set_search_status(results, &format!("Searching{}", &"..."[..dots as usize]));
        };

        results.is_finished.set(true);
        self.set_search_status(results, "Searching finished");
        self.show_message();
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => self.show_error(&error).await,
            Err(_) => self.show_error("The search failed unexpectedly.").await,
        }
    }

    fn set_search_status(&self, results: &Rc<Results>, status: &str) {
        results.status.replace(status.to_owned());
        if self.is_on_screen(results) && !self.is_focus_in(&self.layout().path) {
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
        imp.is_searching.set(true);
        let layout = self.layout();
        layout.files.set_model(&results.files);
        if results.offset.get() > 0.0 {
            layout.files.restore_scroll(results.offset.get());
        }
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
            let title = &results.title;
            chip.set_search(title, found, self.is_searching());
            // Довгий запит у самій кнопці обрізано.
            let place = path::file_name(&results.directory);
            chip.set_tooltip_text(Some(&format!(
                "{title}\nReturn to search results in \"{place}\""
            )));
        }
    }

    /// Прибирає з результатів видалене й показує перенесене на новому місці, навіть якщо
    /// результати зараз не на екрані.
    pub(super) fn follow_moves(&self, moves: &Moves) {
        let results = self.imp().results.borrow().clone();
        let Some(results) = results.filter(|_| !moves.is_empty()) else {
            return;
        };
        let mut follower = Follower::new(moves);
        results
            .files
            .remove(|entry| follower.place_of(entry) == Place::Gone);
        results
            .files
            .replace_where(|entry| match follower.place_of(entry) {
                Place::At(path) => Some(entry.moved_to(&path)),
                Place::Same | Place::Gone => None,
            });
        self.show_chip();
        self.show_message();
    }

    /// Ctrl+F: у поле пошуку.
    pub(super) fn focus_search(&self) {
        self.layout().search.input().grab_focus();
    }

    /// Escape у списку: результати пошуку закриваються, виділення знімається.
    pub(super) fn escape(&self) {
        if self.is_searching() {
            self.spawn(async |window| window.close_search().await);
        }
        self.shown_files().unselect_all();
    }
}
