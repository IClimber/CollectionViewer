//! Записи, що не вдаються: зовні такого не влаштувати, тож база відмовляє за лічильником.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::AtomicI64;

use rusqlite::functions::FunctionFlags;
use tempfile::TempDir;

use super::*;
use crate::error::Error;
use crate::host::Host;
use crate::operation::{Change, Operation, Outcome, StepPlan};

struct Broken {
    root: TempDir,
    host: Host,
    collection: Arc<Collection>,
    failures: Arc<AtomicI64>,
}

impl Broken {
    fn new(files: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            let path = root.path().join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x").unwrap();
        }
        let host = Host::new();
        let collection = host
            .open(
                root.path().to_str().unwrap(),
                false,
                &Cancel::new(),
                &mut |_| (),
            )
            .unwrap();

        // Стільки наступних транзакцій зламається.
        let failures = Arc::new(AtomicI64::new(0));
        let counter = Arc::clone(&failures);
        collection
            .read(|connection| {
                connection.create_scalar_function(
                    "is_broken",
                    0,
                    FunctionFlags::SQLITE_UTF8,
                    move |_| Ok(counter.fetch_sub(1, Ordering::Relaxed) > 0),
                )?;
                for (name, event) in [
                    ("insert_element", "INSERT ON main.elements"),
                    ("update_element", "UPDATE ON main.elements"),
                    ("delete_element", "DELETE ON main.elements"),
                    ("insert_pending", "INSERT ON main.pending_changes"),
                ] {
                    connection.execute_batch(&format!(
                        "CREATE TEMP TRIGGER {name} BEFORE {event} WHEN is_broken()
                         BEGIN SELECT RAISE(ABORT, 'broken'); END;"
                    ))?;
                }
                Ok(())
            })
            .unwrap();
        Self {
            root,
            host,
            collection,
            failures,
        }
    }

    fn path(&self, relative: &str) -> String {
        self.root.path().join(relative).to_str().unwrap().to_owned()
    }

    fn fail_next(&self, count: i64) {
        self.failures.store(count, Ordering::Relaxed);
    }

    /// Усі призначені невдачі справді сталися.
    fn assert_failed(&self) {
        assert!(self.failures.load(Ordering::Relaxed) <= 0);
    }

    fn element(&self, relative: &str) -> Option<Element> {
        self.collection.find(&self.path(relative)).unwrap()
    }

    fn paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .collection
            .search(&Search::default())
            .unwrap()
            .into_iter()
            .map(|element| element.path)
            .collect();
        paths.sort();
        paths
    }

    /// Закриває колекцію й відкриває її знову, вже зі справною базою.
    fn reopen(&self) -> Arc<Collection> {
        self.host.close().unwrap();
        let root = self.root.path().to_str().unwrap();
        self.host
            .open(root, false, &Cancel::new(), &mut |_| ())
            .unwrap()
    }

    /// Перейменовує, а стільки транзакцій після цього ламається.
    fn rename(&self, from: &str, to: &str, failures: i64) {
        let (old, new) = (self.path(from), self.path(to));
        let plan = StepPlan {
            change: Change::Moved {
                from: old.clone(),
                to: new.clone(),
                replaces: false,
            },
            partly: false,
        };
        Operation::run(&self.host, plan, &mut |_| (), &Cancel::new(), || {
            fs::rename(&old, &new)?;
            self.fail_next(failures);
            Ok::<_, Error>(Outcome::Done)
        })
        .unwrap();
        self.assert_failed();
    }
}

#[test]
fn a_move_that_was_not_written_is_written_later_with_the_same_records() {
    let broken = Broken::new(&["a/1.jpg", "a/sub/2.jpg"]);
    let id = broken.element("a/sub/2.jpg").unwrap().id;

    broken.rename("a", "b", 1);
    assert_eq!(broken.paths(), ["b", "b/1.jpg", "b/sub", "b/sub/2.jpg"]);
    assert_eq!(broken.element("b/sub/2.jpg").unwrap().id, id);

    // Не вдалося й звірці: перенесення лишається в журналі до наступного відкриття.
    broken.rename("b", "c", 2);
    assert_eq!(broken.paths(), ["b", "b/1.jpg", "b/sub", "b/sub/2.jpg"]);
    let reopened = broken.reopen();
    let moved = reopened.find(&broken.path("c/sub/2.jpg")).unwrap();
    assert_eq!(moved.unwrap().id, id);
    assert!(reopened.find(&broken.path("b")).unwrap().is_none());
}

#[test]
fn a_copy_that_was_not_written_does_not_get_the_data_of_the_file_it_replaced() {
    let broken = Broken::new(&["x.jpg", "src/y.jpg"]);
    let stamp = FileStamp::of(Path::new(&broken.path("x.jpg"))).unwrap();
    assert!(
        broken
            .collection
            .commit_media(&broken.path("x.jpg"), stamp, with_p_hash(42))
            .unwrap()
    );
    assert_eq!(broken.element("x.jpg").unwrap().p_hash, Some(42));

    broken.fail_next(1);
    broken.collection.copied(Some("src/y.jpg"), "x.jpg");
    broken.assert_failed();
    assert_eq!(broken.element("x.jpg").unwrap().p_hash, None);
}

#[test]
fn one_path_that_cannot_be_written_does_not_stop_the_others() {
    let broken = Broken::new(&["a.jpg", "b.jpg", "c.jpg"]);
    let names = ["a.jpg", "b.jpg", "c.jpg"].map(str::to_owned);
    for name in &names {
        fs::remove_file(broken.path(name)).unwrap();
    }
    // Не вдалися: видалення разом, звірка разом і звірка першого.
    broken.fail_next(3);
    broken.collection.deleted(&names);
    broken.assert_failed();
    assert_eq!(broken.paths(), ["a.jpg"]);
}

#[test]
fn a_change_that_was_never_written_is_reconciled_by_the_next_opening() {
    let broken = Broken::new(&["a.jpg", "b.jpg"]);
    let path = broken.path("a.jpg");
    let plan = StepPlan {
        change: Change::Deleted(path.clone()),
        partly: false,
    };
    Operation::run(&broken.host, plan, &mut |_| (), &Cancel::new(), || {
        fs::remove_file(&path)?;
        broken.fail_next(i64::MAX);
        Ok::<_, Error>(Outcome::Done)
    })
    .unwrap();
    broken.fail_next(0);
    assert_eq!(broken.paths(), ["a.jpg", "b.jpg"]);

    assert!(broken.reopen().find(&path).unwrap().is_none());
}

#[test]
fn an_operation_goes_on_without_the_journal_and_says_so_once() {
    let broken = Broken::new(&["a/1.jpg"]);
    broken.fail_next(1);
    let (from, to) = (broken.path("a"), broken.path("b"));
    let plan = StepPlan {
        change: Change::Moved {
            from: from.clone(),
            to: to.clone(),
            replaces: false,
        },
        partly: false,
    };
    Operation::run(&broken.host, plan, &mut |_| (), &Cancel::new(), || {
        fs::rename(&from, &to)?;
        Ok::<_, Error>(Outcome::Done)
    })
    .unwrap();
    broken.assert_failed();
    assert_eq!(broken.paths(), ["b", "b/1.jpg"]);
    assert!(broken.collection.take_journal_failure());
    assert!(!broken.collection.take_journal_failure());
}

#[test]
fn a_p_hash_that_was_not_written_does_not_break_the_change_after_it() {
    let broken = Broken::new(&["a.jpg"]);
    let stamp = FileStamp::of(Path::new(&broken.path("a.jpg"))).unwrap();
    broken
        .collection
        .commit_media(&broken.path("a.jpg"), stamp, with_p_hash(1))
        .unwrap();
    broken.fail_next(1);
    fs::rename(broken.path("a.jpg"), broken.path("b.jpg")).unwrap();
    broken.collection.moved(Some("a.jpg"), Some("b.jpg"));
    broken.assert_failed();
    assert_eq!(broken.element("b.jpg").unwrap().p_hash, None);
    assert!(matches!(
        broken.host.sync("/", &Cancel::new(), &mut |_| ()),
        Err(Error::Outside(_))
    ));
}

fn with_p_hash(p_hash: i64) -> Computed<'static> {
    Computed {
        p_hash: Some(p_hash),
        ..Computed::default()
    }
}
