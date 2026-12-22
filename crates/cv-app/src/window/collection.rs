//! Відкрита колекція: відкриття, закриття, звірка з диском, мініатюри, теги.

use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Error;
use cv_collection::media::{self, FindFaces};
use cv_collection::people::Regroup;
use cv_core::name::retag::{TagChange, tags_of};
use cv_core::name::tags::InvalidTag;
use cv_core::path;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::work::{Job, Kind};
use super::{FAILED_UNEXPECTEDLY, MainWindow};
use crate::dialogs;
use crate::files::Entry;
use crate::text::counted;

const JOURNAL_FAILED: &str = "Could not note an operation in the collection's database. If the \
     app closes before the operation finishes, press Ctrl+R in the collection's root folder to \
     bring the collection up to date.";

/// Пояснює, чому набране тегами бути не може.
fn invalid_tags(typed: &[String]) -> String {
    let typed: Vec<_> = typed.iter().map(|typed| format!("\"{typed}\"")).collect();
    format!(
        "Invalid tags: {}. A tag cannot contain spaces or any of these characters: \
         # {{ }} \\ / : * ? \" < > |",
        typed.join(", ")
    )
}

/// Створює мініатюри й шукає обличчя, а знайдене групує.
fn scan(
    collection: &Arc<Collection>,
    directory: &str,
    find_faces: FindFaces,
    job: &Job,
) -> Result<(), Error> {
    let progress = &job.progress;
    progress.report(None, "Collecting files...");
    media::scan(
        collection,
        directory,
        find_faces,
        &job.cancel,
        &|done, all| {
            #[allow(clippy::cast_precision_loss)]
            let fraction = done as f64 / all as f64;
            progress.report(Some(fraction), &format!("Processed {done} of {all}"));
        },
    )?;
    if find_faces != FindFaces::Nowhere && collection.is_grouping_pending()? {
        collection.group_faces(Regroup::New, &job.cancel, &|fraction| {
            progress.report(Some(fraction), "Grouping faces...");
        })?;
    }
    Ok(())
}

impl MainWindow {
    /// Відкрита колекція.
    #[must_use]
    pub fn collection(&self) -> Option<Arc<Collection>> {
        self.host().collection()
    }

    /// Питає теку й відкриває в ній колекцію.
    pub(super) async fn choose_collection(&self) {
        let dialog = gtk::FileDialog::builder()
            .title("Open collection")
            .accept_label("Open")
            .initial_folder(&gio::File::for_path(self.directory()))
            .build();
        match dialog.select_folder_future(Some(self)).await {
            Ok(folder) => {
                if let Some(folder) = folder.path() {
                    self.open_collection(&folder.to_string_lossy()).await;
                }
            }
            Err(error) if error.matches(gtk::DialogError::Dismissed) => {}
            Err(error) => self.show_error(error.message()).await,
        }
    }

    /// Відкриває колекцію в цій теці; нову спершу індексує. `false` — не відкрилася, і чому, вже
    /// сказано.
    pub async fn open_collection(&self, root: &str) -> bool {
        let (root, with_hidden) = (root.to_owned(), self.settings().sync_hidden_files);
        let opened = self
            .run_as(Kind::Exclusive, "Opening collection", move |job| {
                job.progress.report(None, "Opening...");
                job.host
                    .open(&root, with_hidden, &job.cancel, &mut |count| {
                        let done = format!("Indexed {}", counted(count, "item"));
                        job.progress.report(None, &done);
                    })
            })
            .await;
        let Some(collection) = self.accept(opened).await else {
            return false;
        };
        // Туди, де були досі, з колекції вже не вийти.
        self.imp().history.take();
        self.forget_search();
        self.apply_settings();
        // Мініатюри відтепер беруться з колекції.
        self.layout().files.refresh();
        self.open_directory(collection.place().root()).await
    }

    /// Закриває колекцію; показана тека лишається.
    pub async fn close_collection(&self) {
        if self.collection().is_none() {
            return;
        }
        self.forget_search();
        self.close_collection_windows();
        self.cancel_running(Kind::Scan);
        let host = Arc::clone(self.host());
        let closed = gio::spawn_blocking(move || host.close()).await;
        // Закриття могло чекати на копіювання, а користувач тим часом — відкрити ще одне.
        self.close_collection_windows();
        // Скасування операції вже не оновило б індексу.
        self.forget_operations();
        self.apply_settings();
        self.reload_fully();
        if let Ok(Err(error)) = closed {
            self.show_error(&error.to_string()).await;
        }
    }

    /// Звіряє показану теку з диском на всю глибину.
    pub(super) async fn sync(&self) {
        let directory = self.directory();
        let synced = self
            .run_as(Kind::Exclusive, "Synchronizing collection", move |job| {
                let name = path::file_name(&directory);
                job.progress
                    .report(None, &format!("Synchronizing \"{name}\""));
                job.host.sync(&directory, &job.cancel, &mut |count| {
                    let done = format!("Checked {}", counted(count, "item"));
                    job.progress.report(None, &done);
                })
            })
            .await;
        self.reload_now().await;
        if let Some(unreadable) = self.accept(synced).await
            && !unreadable.is_empty()
        {
            let unreadable = unreadable
                .iter()
                .map(|directory| format!("Could not read \"{directory}\"."));
            self.show_lines(unreadable).await;
        }
    }

    /// Прив'язує вікно до відкритої колекції: разом із нею воно й закриється.
    pub(super) fn bind_to_collection(&self, bound: &gtk::Window) {
        self.imp()
            .collection_windows
            .borrow_mut()
            .push(bound.clone());
        bound.connect_unmap(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |closed| {
                let mut windows = window.imp().collection_windows.borrow_mut();
                windows.retain(|window| window != closed);
            }
        ));
    }

    fn close_collection_windows(&self) {
        let windows = self.imp().collection_windows.take();
        for window in windows {
            window.destroy();
        }
    }

    /// Результат дії з колекцією; чому його немає, каже повідомлення. Про те, що сам скасував
    /// дію чи закрив колекцію, користувач знає.
    pub(super) async fn accept<T>(&self, result: Option<Result<T, Error>>) -> Option<T> {
        match result? {
            Ok(value) => Some(value),
            Err(Error::Cancelled | Error::Closed) => None,
            Err(error) => {
                self.show_error(&error.to_string()).await;
                None
            }
        }
    }

    /// Каже, якщо операцію не вдалося записати в журнал: сама вона йде далі.
    pub(super) async fn check_journal(&self) {
        let collection = self.collection();
        if collection.is_some_and(|collection| collection.take_journal_failure()) {
            dialogs::info(self.upcast_ref(), "Collection", JOURNAL_FAILED).await;
        }
    }

    // ---- Мініатюри й обличчя ----

    /// Створює мініатюри, яких бракує в показаній теці та її підтеках, і шукає там обличчя.
    pub(super) async fn scan(&self, find_faces: FindFaces) {
        let Some(collection) = self.collection() else {
            return;
        };
        let directory = self.directory();
        let name = path::file_name(&directory);
        let title = match find_faces {
            FindFaces::Nowhere => format!("Generating thumbnails in \"{name}\""),
            FindFaces::WhereMissing => {
                format!("Generating thumbnails and finding faces in \"{name}\"")
            }
            FindFaces::Everywhere => format!("Finding faces again in \"{name}\""),
        };
        let scanned = self
            .run_as(Kind::Scan, &title, move |job| {
                scan(&collection, &directory, find_faces, job)
            })
            .await;
        self.accept(scanned).await;
    }

    // ---- Теги ----

    /// Показує чи ховає теги в назвах файлів.
    pub(super) fn toggle_tags(&self) {
        self.change_settings(|settings| {
            settings.show_tags_in_names = !settings.show_tags_in_names;
        });
        self.apply_settings();
    }

    /// Питає теги для виділених файлів і пише їх у назви.
    pub(super) async fn edit_tags(&self) {
        let entries = self.shown_files().selected_entries();
        let Some(collection) = self.collection().filter(|_| !entries.is_empty()) else {
            return;
        };
        let read = gio::spawn_blocking({
            let collection = Arc::clone(&collection);
            move || {
                let old = tags_of(entries.iter().map(Entry::name));
                Ok((collection.used_tags()?, old, entries))
            }
        });
        let Some((options, old, entries)) = self.accept(read.await.ok()).await else {
            return;
        };
        let Some(typed) = dialogs::tags(self.upcast_ref(), &options, old.clone()).await else {
            return;
        };
        let change = match TagChange::between(&old, &typed) {
            Ok(change) => Arc::new(change),
            Err(invalid) => return self.show_error(&invalid_tags(&invalid)).await,
        };
        let names = gio::spawn_blocking({
            let change = Arc::clone(&change);
            move || {
                let names = entries.iter().map(|entry| {
                    let name = change.apply(entry.name(), entry.is_directory())?;
                    Ok((entry.path(), name))
                });
                names.collect::<Result<Vec<_>, InvalidTag>>()
            }
        });
        match names.await {
            Ok(Ok(names)) => {
                self.rename("Updating tags", names).await;
            }
            Ok(Err(error)) => return self.show_error(&error.to_string()).await,
            Err(_) => return self.show_error(FAILED_UNEXPECTEDLY).await,
        }
        // Навіть якщо вдалося не все: теги вибрано, і частина файлів їх отримала.
        if !change.added().is_empty() {
            let marked = gio::spawn_blocking(move || {
                let added: Vec<_> = change.added().iter().map(String::as_str).collect();
                collection.mark_tags_used(&added)
            });
            if let Ok(Err(error)) = marked.await {
                log::error!("Failed to note the used tags: {error}");
            }
        }
    }
}
