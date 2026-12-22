//! Робота з диском у фоні: операції, їхній поступ і скасування.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc};
use std::time::Instant;

use cv_collection::host::Host;
use cv_core::cancel::Cancel;
use cv_core::path;
use cv_core::progress::Progress;
use cv_desktop::trash::SystemTrash;
use cv_fileops::error::Error;
use cv_fileops::operation::{Context, FileOperation};
use cv_fileops::undo::UndoHistory;
use gtk::gio;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::{FAILED_UNEXPECTEDLY, MainWindow};
use crate::dialogs;
use crate::files::Entry;

/// Те, що має робота у своєму потоці.
#[derive(Debug, Clone)]
pub(super) struct Job {
    pub(super) host: Arc<Host>,
    pub(super) cancel: Arc<Cancel>,
    pub(super) progress: Arc<Progress>,
    undo: Arc<Mutex<UndoHistory>>,
    moves: Arc<Mutex<Moves>>,
    size_unit_limit: u64,
}

/// Робота, яка зараз іде.
#[derive(Debug)]
pub(super) struct Working {
    cancel: Arc<Cancel>,
    /// Закривається, коли робота скінчилася.
    finished: mpsc::Receiver<()>,
}

/// Що робота перенесла й видалила.
#[derive(Debug, Default)]
pub(super) struct Moves {
    /// За старим шляхом: якою за рахунком була зміна й куди перенесено; `None` — видалено.
    changes: HashMap<String, Vec<(usize, Option<String>)>>,
    count: usize,
}

impl Moves {
    fn add(&mut self, from: &str, to: Option<&str>) {
        self.count += 1;
        let changes = self.changes.entry(from.to_owned()).or_default();
        changes.push((self.count, to.map(ToOwned::to_owned)));
    }

    pub(super) fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    /// Де тепер те, що лежало за цим шляхом: його могли переносити кілька разів, і самого, і
    /// разом із текою над ним.
    fn place_of(&self, path: &str) -> Place {
        let (mut current, mut passed) = (path.to_owned(), 0);
        while let Some((time, above, to)) = self.next_change(&current, passed) {
            let Some(to) = to else {
                return Place::Gone;
            };
            current = format!("{to}{}", &current[above..]);
            passed = time;
        }
        if passed == 0 {
            Place::Same
        } else {
            Place::At(current)
        }
    }

    /// Перша після `passed` зміна, що зачепила цей шлях: її номер, довжина перенесеної частини
    /// шляху й куди її перенесено.
    fn next_change(&self, path: &str, passed: usize) -> Option<(usize, usize, Option<&str>)> {
        path::ancestors(path)
            .filter_map(|above| {
                let changes = self.changes.get(above)?;
                let (time, to) = changes.iter().find(|(time, _)| *time > passed)?;
                Some((*time, above.len(), to.as_deref()))
            })
            .min_by_key(|(time, ..)| *time)
    }
}

/// Шукає, де тепер файли. Здебільшого вони там само, і теки в них ті самі, тож про кожну теку
/// це з'ясовується раз.
#[derive(Debug)]
pub(super) struct Follower<'a> {
    moves: &'a Moves,
    /// Чи зачепило щось теку.
    directories: HashMap<String, bool>,
}

impl<'a> Follower<'a> {
    pub(super) fn new(moves: &'a Moves) -> Self {
        Self {
            moves,
            directories: HashMap::new(),
        }
    }

    pub(super) fn place_of(&mut self, entry: &Entry) -> Place {
        let (directory, path) = (entry.directory(), entry.path());
        let is_affected = self.directories.get(directory).copied();
        let is_affected = is_affected.unwrap_or_else(|| {
            let is_affected = self.moves.next_change(directory, 0).is_some();
            self.directories.insert(directory.to_owned(), is_affected);
            is_affected
        });
        if is_affected || self.moves.changes.contains_key(&path) {
            self.moves.place_of(&path)
        } else {
            Place::Same
        }
    }
}

/// Де тепер елемент.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// Там само.
    Same,
    /// Його видалено.
    Gone,
    /// За цим шляхом.
    At(String),
}

impl Job {
    /// Кличе файлову операцію з усім, що їй потрібно.
    pub(super) fn with_context<T>(&self, work: impl FnOnce(&Context<'_>) -> T) -> T {
        work(&Context {
            host: &self.host,
            trash: &SystemTrash,
            cancel: &self.cancel,
            report: &|fraction, item| self.progress.report(fraction, item),
            gone: &|from, to| lock(&self.moves).add(from, to),
            size_unit_limit: self.size_unit_limit,
        })
    }

    /// Виконує операцію й запам'ятовує її для Undo.
    pub(super) fn perform(&self, mut operation: FileOperation) -> Vec<Error> {
        let errors = self.with_context(|context| operation.run(context));
        self.history().add(operation);
        errors
    }

    /// Історія операцій.
    pub(super) fn history(&self) -> MutexGuard<'_, UndoHistory> {
        lock(&self.undo)
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl MainWindow {
    fn job(&self) -> Job {
        Job {
            host: Arc::clone(self.host()),
            cancel: Arc::new(Cancel::new()),
            progress: Arc::new(Progress::new()),
            undo: Arc::clone(&self.imp().undo),
            moves: Arc::default(),
            size_unit_limit: self.size_unit_limit(),
        }
    }

    /// Робить роботу у фоні; якщо вона триває довго, показує поступ. Вікном тим часом можна
    /// користуватися. Знайдене пошуком далі показується там, куди робота його перенесла. `None` —
    /// робота впала, і про це вже сказано.
    pub(super) async fn run<T: Send + 'static>(
        &self,
        title: &str,
        work: impl FnOnce(&Job) -> T + Send + 'static,
    ) -> Option<T> {
        let job = self.job();
        let (progress, cancel) = (Arc::clone(&job.progress), Arc::clone(&job.cancel));
        let moves = Arc::clone(&job.moves);
        let (is_working, finished) = mpsc::channel::<()>();
        self.imp().working.borrow_mut().push(Working {
            cancel: Arc::clone(&cancel),
            finished,
        });
        let result = dialogs::with_progress(
            self.upcast_ref(),
            title,
            &progress,
            &cancel,
            gio::spawn_blocking(move || {
                let _is_working = is_working;
                work(&job)
            }),
        )
        .await;
        self.imp()
            .working
            .borrow_mut()
            .retain(|other| !Arc::ptr_eq(&other.cancel, &cancel));
        self.follow_moves(&lock(&moves));
        if result.is_err() {
            self.show_error(FAILED_UNEXPECTEDLY).await;
        }
        result.ok()
    }

    /// Скасовує всю роботу й чекає, доки вона прибере за собою, але не довше, ніж до `deadline`.
    pub(super) fn stop_working(&self, deadline: Instant) {
        let working = self.imp().working.take();
        for work in &working {
            work.cancel.cancel();
        }
        for work in working {
            let left = deadline.saturating_duration_since(Instant::now());
            let _ = work.finished.recv_timeout(left);
        }
    }

    /// Робить роботу, яка змінює файли, а тоді показує нове в теці й помилки. Каже, чи обійшлося
    /// без них.
    pub(super) async fn change_files(
        &self,
        title: &str,
        work: impl FnOnce(&Job) -> Vec<Error> + Send + 'static,
    ) -> bool {
        let errors = self.run(title, work).await;
        self.reload_now().await;
        let Some(errors) = errors else {
            return false;
        };
        self.show_errors(&errors).await;
        errors.is_empty()
    }

    /// Виконує файлову операцію; складає її теж робота у фоні, бо й для цього треба диск.
    pub(super) async fn perform(
        &self,
        title: &str,
        operation: impl FnOnce() -> Result<FileOperation, Error> + Send + 'static,
    ) -> bool {
        self.change_files(title, |job| match operation() {
            Ok(operation) => job.perform(operation),
            Err(error) => vec![error],
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moved_files_are_followed_with_everything_inside() {
        let mut moves = Moves::default();
        moves.add("/a/old", Some("/a/new"));
        moves.add("/a/gone", None);
        // Двоє міняються назвами через третю.
        moves.add("/x", Some("/tmp"));
        moves.add("/y", Some("/x"));
        moves.add("/tmp", Some("/y"));
        // Файл виносять із перейменованої теки, а тоді перейменовують і ту, куди винесли.
        moves.add("/a/new/file", Some("/b/file"));
        moves.add("/b", Some("/c"));

        for (path, place) in [
            ("/a/old", Place::At("/a/new".to_owned())),
            ("/a/old/b/c", Place::At("/a/new/b/c".to_owned())),
            ("/a/old/file", Place::At("/c/file".to_owned())),
            ("/a/old one", Place::Same),
            ("/a/gone/b", Place::Gone),
            ("/x", Place::At("/y".to_owned())),
            ("/y/z", Place::At("/x/z".to_owned())),
            ("/a", Place::Same),
        ] {
            assert_eq!(moves.place_of(path), place, "{path}");
        }
    }
}
