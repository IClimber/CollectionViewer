//! Спільне для тестів колекції.

#![allow(
    clippy::unwrap_used,
    dead_code,
    missing_debug_implementations,
    unreachable_pub
)]

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;

use cv_collection::verify::index_problems;
use rusqlite::Connection;

/// Сигнал, від якого процес гине на місці.
const SIGKILL: i32 = 9;

pub fn write(root: &Path, relative: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x").unwrap();
}

pub fn strings(connection: &Connection, query: &str) -> Vec<String> {
    connection
        .prepare(query)
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(rusqlite::Result::unwrap)
        .collect()
}

/// Теги елемента за абеткою.
pub fn tags_of(connection: &Connection, element: i64) -> Vec<String> {
    strings(
        connection,
        &format!(
            "SELECT t.name FROM tags t JOIN elements_tags et ON et.tag_id = t.id
             WHERE et.element_id = {element} ORDER BY t.name"
        ),
    )
}

/// Індекс назв відповідає таблиці: з rank = 1 перевірка звіряє його з нею й повертає помилку,
/// якщо він розійшовся.
pub fn assert_name_index_matches(connection: &Connection) {
    connection
        .execute_batch("INSERT INTO elements_fts(elements_fts, rank) VALUES('integrity-check', 1)")
        .unwrap();
}

/// Індекс — точна копія диска, а тригери, які його ведуть, на місці.
pub fn assert_matches_disk(connection: &Connection, root: &Path) {
    let problems = index_problems(connection, root, false).unwrap();
    assert_eq!(problems, [""; 0]);
    let trigger = "SELECT name FROM sqlite_master WHERE name = 'elements_ai'";
    assert_eq!(strings(connection, trigger), ["elements_ai"]);
}

/// Запускає в окремому процесі тест `child` цього самого файла й каже, чи дійшов він до
/// кінця: інакше він мав убити себе сам.
pub fn run_child(variables: &[(&str, &str)]) -> bool {
    // Убитий процес своїх тимчасових тек не прибирає, тож вони лежать у нашій.
    let temporary = tempfile::tempdir().unwrap();
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--test-threads=1"])
        .envs(variables.iter().copied())
        .env("TMPDIR", temporary.path())
        .output()
        .unwrap();
    assert!(
        output.status.success() || output.status.signal() == Some(SIGKILL),
        "{variables:?}: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    output.status.success()
}

/// Програма з відкритою колекцією в тимчасовій теці.
pub mod app {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use cv_collection::collection::{Collection, Computed, FileStamp};
    use cv_collection::element::Element;
    use cv_collection::error::{Error, Result};
    use cv_collection::host::Host;
    use cv_collection::operation::{Change, Operation, Outcome, StepPlan};
    use cv_core::cancel::Cancel;
    use rusqlite::Connection;
    use tempfile::TempDir;

    pub struct App {
        pub root: TempDir,
        pub host: Host,
    }

    impl App {
        /// Тека з цими файлами; колекцію ще не відкрито.
        pub fn closed(files: &[&str]) -> Self {
            let root = tempfile::tempdir().unwrap();
            for file in files {
                super::write(root.path(), file);
            }
            Self {
                root,
                host: Host::new(),
            }
        }

        pub fn of(files: &[&str]) -> Self {
            let app = Self::closed(files);
            app.open();
            app
        }

        pub fn open(&self) -> Arc<Collection> {
            open(&self.host, &self.path("")).unwrap()
        }

        pub fn collection(&self) -> Arc<Collection> {
            self.host.collection().unwrap()
        }

        /// Повний шлях; порожній `relative` — сам корінь.
        pub fn path(&self, relative: &str) -> String {
            let path = if relative.is_empty() {
                self.root.path().to_owned()
            } else {
                self.root.path().join(relative)
            };
            path.into_os_string().into_string().unwrap()
        }

        /// Кладе за цим шляхом справжній файл із корпусу.
        pub fn put(&self, relative: &str, corpus: &str) {
            let corpus = cv_fixtures::root().join("corpora").join(corpus);
            fs::copy(corpus, self.path(relative)).unwrap();
        }

        pub fn write(&self, relative: &str) {
            super::write(self.root.path(), relative);
        }

        pub fn has(&self, relative: &str) -> bool {
            self.root.path().join(relative).exists()
        }

        /// Окреме з'єднання: бачить лише те, що справді записано.
        pub fn database(&self) -> Connection {
            Connection::open(self.root.path().join(".collection/collection.db")).unwrap()
        }

        pub fn paths(&self) -> Vec<String> {
            self.strings("SELECT full_path FROM elements ORDER BY full_path")
        }

        pub fn journal(&self) -> Vec<String> {
            self.strings("SELECT path FROM pending_changes ORDER BY path")
        }

        pub fn strings(&self, query: &str) -> Vec<String> {
            super::strings(&self.database(), query)
        }

        pub fn element(&self, relative: &str) -> Element {
            Element::find(&self.database(), relative)
                .unwrap()
                .unwrap_or_else(|| panic!("немає в індексі: {relative}"))
        }

        pub fn assert_matches_disk(&self) {
            super::assert_matches_disk(&self.database(), self.root.path());
        }

        pub fn set_mode(&self, relative: &str, mode: u32) {
            fs::set_permissions(self.path(relative), PermissionsExt::from_mode(mode)).unwrap();
        }

        pub fn created(&self, relative: &str) -> StepPlan {
            StepPlan {
                change: Change::Created(self.path(relative)),
                partly: false,
            }
        }

        pub fn deleted(&self, relative: &str) -> StepPlan {
            StepPlan {
                change: Change::Deleted(self.path(relative)),
                partly: true,
            }
        }

        pub fn copied(&self, from: &str, to: &str) -> StepPlan {
            StepPlan {
                change: Change::Copied {
                    from: self.path(from),
                    to: self.path(to),
                    replaces: false,
                },
                partly: true,
            }
        }

        pub fn moved(&self, from: &str, to: &str) -> StepPlan {
            StepPlan {
                change: Change::Moved {
                    from: self.path(from),
                    to: self.path(to),
                    replaces: false,
                },
                partly: false,
            }
        }

        /// Те саме, що [`App::copied`], але на місце наявного файла.
        pub fn copied_over(&self, from: &str, to: &str) -> StepPlan {
            StepPlan {
                change: Change::Copied {
                    from: self.path(from),
                    to: self.path(to),
                    replaces: true,
                },
                partly: true,
            }
        }

        /// Те саме, що [`App::moved`], але на місце наявного файла.
        pub fn moved_over(&self, from: &str, to: &str) -> StepPlan {
            StepPlan {
                change: Change::Moved {
                    from: self.path(from),
                    to: self.path(to),
                    replaces: true,
                },
                partly: false,
            }
        }

        /// Операція з одного кроку, який змінює диск так, як каже `work`.
        pub fn run(&self, plan: StepPlan, work: impl FnOnce() -> Result<()>) -> Result<()> {
            Operation::run(&self.host, plan, &mut |_| (), &Cancel::new(), || {
                work().map(|()| Outcome::Done)
            })
        }

        pub fn create(&self, relative: &str) {
            self.run(self.created(relative), || {
                self.write(relative);
                Ok(())
            })
            .unwrap();
        }

        pub fn rename(&self, from: &str, to: &str) -> Result<()> {
            self.run(self.moved(from, to), || {
                Ok(fs::rename(self.path(from), self.path(to))?)
            })
        }

        pub fn copy(&self, from: &str, to: &str) {
            self.run(self.copied(from, to), || {
                copy(Path::new(&self.path(from)), Path::new(&self.path(to)));
                Ok(())
            })
            .unwrap();
        }

        pub fn delete(&self, relative: &str) -> Result<()> {
            self.run(self.deleted(relative), || {
                delete(Path::new(&self.path(relative)));
                Ok(())
            })
        }

        pub fn stamp(&self, relative: &str) -> FileStamp {
            FileStamp::of(Path::new(&self.path(relative))).unwrap()
        }

        /// Мініатюра з цим текстом і `p_hash`, ніби щойно пораховані.
        pub fn commit(&self, relative: &str, thumbnail: &str, p_hash: i64) {
            assert!(self.commit_as(relative, self.stamp(relative), thumbnail, p_hash));
        }

        pub fn commit_as(
            &self,
            relative: &str,
            stamp: FileStamp,
            thumbnail: &str,
            p_hash: i64,
        ) -> bool {
            let computed = Computed {
                thumbnail: Some(thumbnail.as_bytes()),
                p_hash: Some(p_hash),
                faces: None,
            };
            self.collection()
                .commit_media(&self.path(relative), stamp, computed)
                .unwrap()
        }

        pub fn thumbnail_path(&self, relative: &str) -> PathBuf {
            self.collection().thumbnail(&self.path(relative)).unwrap()
        }

        pub fn thumbnail(&self, relative: &str) -> Option<String> {
            fs::read_to_string(self.thumbnail_path(relative)).ok()
        }
    }

    pub fn open(host: &Host, root: &str) -> Result<Arc<Collection>> {
        host.open(root, false, &Cancel::new(), &mut |_| ())
    }

    /// Копіює, ідучи за посиланнями, як і програма.
    pub fn copy(from: &Path, to: &Path) {
        if !from.is_dir() {
            fs::copy(from, to).unwrap();
            return;
        }
        fs::create_dir(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            copy(&entry.path(), &to.join(entry.file_name()));
        }
    }

    pub fn delete(path: &Path) {
        if fs::symlink_metadata(path).unwrap().is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
    }

    /// Виконує крок операції, який змінює диск так, як каже `work`.
    pub fn step(operation: &mut Operation<'_>, step: usize, work: impl FnOnce()) {
        operation
            .step(step, &mut |_| (), &Cancel::new(), || {
                work();
                Ok::<_, Error>(Outcome::Done)
            })
            .unwrap();
    }

    pub fn broken() -> Error {
        Error::Io(std::io::Error::other("зламалося"))
    }
}
