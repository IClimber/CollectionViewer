//! Люди в колекції: вікна «People» й «People in photo», «This is…» і фото людини.

mod actions;
mod avatars;
mod details;
mod fresh;
mod menus;
mod photo;
mod rows;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use cv_collection::people::AssignedPhotos;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::MainWindow;
use super::work::{Kind, Moves};
use crate::dialogs::{self, InputRequest};
use crate::files::Entry;
use crate::files::search::{Person, Query, Request};
use crate::text::{counted, grouped};
use photo::PhotoPeopleWindow;
use window::PeopleWindow;

const WHO: &str = "Who is on the selected photos and videos? Every one of them with exactly one \
     face found, in selected folders with subfolders too, gets this person, even if the face was \
     someone else's. Photos with several faces are skipped. A new name creates a new person.";

/// Відкриті вікна про людей.
#[derive(Debug, Default)]
pub(super) struct PeopleWindows {
    people: RefCell<Option<Rc<PeopleWindow>>>,
    photos: RefCell<Vec<Rc<PhotoPeopleWindow>>>,
}

/// Питає ім'я нової людини, якій віддають стільки облич.
async fn ask_new_person(parent: &gtk::Window, faces: usize) -> Option<String> {
    let label = match faces {
        1 => "Name of the person in this face:".to_owned(),
        count => format!(
            "Name of the person in these {} faces:",
            grouped(count as u64)
        ),
    };
    let request = InputRequest {
        title: "New person",
        label: &label,
        text: "",
        selected: None,
        confirm: "Continue",
        check: None,
    };
    dialogs::input(parent, request).await
}

/// Що сказати після «This is…».
fn assigned_message(name: &str, result: AssignedPhotos) -> String {
    let skipped = match result.several_faces {
        0 => String::new(),
        count => format!(" Skipped {} with several faces.", grouped(count as u64)),
    };
    let total = result.assigned + result.already;
    if total == 0 {
        return format!(
            "No photos with exactly one face found. Faces are found by the scan “Thumbnails, \
             hashes and faces”.{skipped}"
        );
    }
    let already = match result.already {
        0 => String::new(),
        count => format!(" ({} already were)", grouped(count as u64)),
    };
    format!(
        "“{name}” is now on {}{already}.{skipped}",
        counted(total as u64, "photo")
    )
}

impl MainWindow {
    fn people_windows(&self) -> &PeopleWindows {
        &self.imp().people_windows
    }

    /// Відкриває вікно людей; `person` — кого в ньому виділити.
    pub fn open_people(&self, person: Option<i64>) {
        let Some(collection) = self.collection() else {
            return;
        };
        let opened = self.people_windows().people.borrow().clone();
        let people = opened.unwrap_or_else(|| {
            let people = PeopleWindow::open(self, collection);
            self.bind_to_collection(&people.window);
            people.window.connect_unmap(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_| {
                    window.people_windows().people.take();
                }
            ));
            self.people_windows()
                .people
                .replace(Some(Rc::clone(&people)));
            people
        });
        people.window.present();
        if let Some(person) = person {
            people.select_person(person);
        }
    }

    /// Показує, хто на виділеному фото чи відео.
    pub(super) fn show_people_in_photo(&self) {
        let Some(collection) = self.collection() else {
            return;
        };
        let opened = PhotoPeopleWindow::open(self, collection, self.main_path());
        self.bind_to_collection(&opened.window);
        opened.window.connect_unmap(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |closed| {
                let mut photos = window.people_windows().photos.borrow_mut();
                photos.retain(|photo| photo.window != *closed);
            }
        ));
        self.people_windows().photos.borrow_mut().push(opened);
    }

    /// Вікна «People in photo» лишаються зі своїми фото.
    pub(super) fn follow_photos(&self, moves: &Moves) {
        let photos = self.people_windows().photos.borrow().clone();
        for photo in photos {
            photo.follow(moves);
        }
    }

    /// Оновлює вікна про людей, якщо люди змінилися.
    pub(super) fn refresh_people(&self) {
        let people = self.people_windows().people.borrow().clone();
        if let Some(people) = people {
            people.reload_if_changed();
        }
        let photos = self.people_windows().photos.borrow().clone();
        for photo in photos {
            photo.reload_if_changed();
        }
    }

    /// Змінює людей у колекції й показує це в усіх вікнах. `None` — не вийшло, і чому, вже
    /// сказано над `owner`.
    async fn change_people<T: Send + 'static>(
        &self,
        owner: &gtk::Window,
        change: impl FnOnce(&Collection) -> Result<T> + Send + 'static,
    ) -> Option<T> {
        let collection = self.collection()?;
        let changed = gio::spawn_blocking(move || change(&collection)).await;
        self.refresh_people();
        dialogs::accept(owner, changed.ok()).await
    }

    /// Показує всі фото й відео людини.
    fn show_photos_of(&self, person: Person) {
        if let Some(collection) = self.collection() {
            self.present();
            self.search(Request::Query(Query {
                directory: collection.place().root().to_owned(),
                persons: vec![person],
                ..Query::default()
            }));
        }
    }

    /// «This is…»: питає, хто на виділених фото, і віддає йому обличчя на них.
    pub(super) async fn assign_person(&self) {
        let entries = self.shown_files().selected_entries();
        let Some(collection) = self.collection().filter(|_| !entries.is_empty()) else {
            return;
        };
        let read = dialogs::read(self.upcast_ref(), &collection, Collection::named_persons);
        let Some(known) = read.await else {
            return;
        };
        let names = known.into_iter().map(|(_, name)| name).collect();
        let Some(name) = dialogs::suggest(self.upcast_ref(), "This is", WHO, names).await else {
            return;
        };
        let assigned = self
            .run_as(Kind::Exclusive, "Assigning person", {
                let name = name.clone();
                move |_| {
                    let paths: Vec<_> = entries.iter().map(Entry::path).collect();
                    let paths: Vec<_> = paths.iter().map(String::as_str).collect();
                    collection.assign_photos(&paths, &name)
                }
            })
            .await;
        if let Some(assigned) = self.accept(assigned).await {
            let message = assigned_message(&name, assigned);
            dialogs::info(self.upcast_ref(), "This is", &message).await;
        }
    }

    /// Прибирає виділене з людини, фото якої на екрані: і з неї, і з результатів.
    pub(super) async fn remove_from_person(&self) {
        let entries = self.shown_files().selected_entries();
        let results = self.results_on_screen();
        let Some((results, person)) =
            results.and_then(|results| Some((Rc::clone(&results), results.person()?.id)))
        else {
            return;
        };
        let paths: Vec<_> = entries.iter().map(Entry::path).collect();
        let removed = self.change_people(self.upcast_ref(), move |collection| {
            let paths: Vec<_> = paths.iter().map(String::as_str).collect();
            collection.remove_photos_from_person(&paths, person)
        });
        if removed.await.is_some() {
            self.drop_results(&results, &entries);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(assigned: usize, already: usize, several_faces: usize) -> String {
        let result = AssignedPhotos {
            assigned,
            already,
            several_faces,
        };
        assigned_message("Ann", result)
    }

    #[test]
    fn the_result_of_assigning_is_told_in_full() {
        assert_eq!(message(2, 0, 0), "“Ann” is now on 2 photos.");
        assert_eq!(
            message(2, 1, 4),
            "“Ann” is now on 3 photos (1 already were). Skipped 4 with several faces."
        );
        assert!(message(0, 0, 0).ends_with("“Thumbnails, hashes and faces”."));
        assert!(message(0, 0, 1).ends_with(" Skipped 1 with several faces."));
    }
}
