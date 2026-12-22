//! Спільне для тестів файлових операцій: програма з відкритою колекцією, поруч із якою є ще
//! теки, зокрема на іншому томі, і несправжній кошик.

#![allow(
    clippy::unwrap_used,
    dead_code,
    missing_debug_implementations,
    unreachable_pub
)]

#[path = "../../../cv-collection/tests/common/mod.rs"]
pub mod collection;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::fs;
use std::path::Path;

use cv_core::cancel::Cancel;
use cv_fileops::error::{Error, Result};
use cv_fileops::operation::{Context, FileOperation};
use cv_fileops::transfer::{Conflict, Transfer};
use cv_fileops::trash::{Trash, TrashContents};
use tempfile::TempDir;

use collection::app::App;

/// Кошик, що просто перейменовує в свою теку.
pub struct FakeTrash {
    directory: TempDir,
    items: RefCell<HashMap<String, Vec<String>>>,
    count: Cell<u32>,
}

impl FakeTrash {
    pub fn new() -> Self {
        Self {
            directory: tempfile::tempdir().unwrap(),
            items: RefCell::default(),
            count: Cell::new(0),
        }
    }
}

impl Trash for FakeTrash {
    fn put(&self, path: &str) -> Result<()> {
        self.count.set(self.count.get() + 1);
        let place = self.directory.path().join(self.count.get().to_string());
        fs::rename(path, &place).map_err(|error| Error::Trash(path.into(), error.to_string()))?;
        let place = place.into_os_string().into_string().unwrap();
        let mut items = self.items.borrow_mut();
        items.entry(path.to_owned()).or_default().push(place);
        Ok(())
    }

    fn open(&self) -> Box<dyn TrashContents + '_> {
        Box::new(self)
    }
}

impl TrashContents for &FakeTrash {
    fn restore(&mut self, path: &str) -> Result<()> {
        let item = self.items.borrow_mut().get_mut(path).and_then(Vec::pop);
        let place = item.ok_or_else(|| Error::NotInTrash(path.into()))?;
        fs::rename(place, path).map_err(|error| Error::Trash(path.into(), error.to_string()))
    }
}

/// Колекція, у якій працюють операції, і тека на іншому томі.
pub struct Desk {
    pub app: App,
    pub trash: FakeTrash,
    /// Том у пам'яті, окремий від `/tmp`.
    pub other: TempDir,
    pub cancel: Cancel,
}

impl Desk {
    /// Файли `шлях=вміст` (без вмісту — `x`) і порожні теки `шлях/`.
    pub fn of(files: &[&str]) -> Self {
        let desk = Self::closed(files);
        desk.app.open();
        desk
    }

    /// Те саме, але колекцію не відкрито.
    pub fn closed(files: &[&str]) -> Self {
        let desk = Self {
            app: App::closed(&[]),
            trash: FakeTrash::new(),
            other: tempfile::tempdir_in("/dev/shm").unwrap(),
            cancel: Cancel::new(),
        };
        for file in files {
            desk.write(file);
        }
        desk
    }

    pub fn write(&self, file: &str) {
        if file.ends_with('/') {
            fs::create_dir_all(self.path(file)).unwrap();
            return;
        }
        let (path, text) = file.split_once('=').unwrap_or((file, "x"));
        self.app.write(path);
        fs::write(self.path(path), text).unwrap();
    }

    /// Диск змінили поза програмою.
    pub fn sync(&self) {
        let root = self.path("");
        let host = &self.app.host;
        host.sync(&root, &Cancel::new(), &mut |_| ()).unwrap();
    }

    pub fn path(&self, relative: &str) -> String {
        self.app.path(relative)
    }

    pub fn paths(&self, relative: &[&str]) -> Vec<String> {
        relative.iter().map(|path| self.path(path)).collect()
    }

    pub fn other(&self, relative: &str) -> String {
        let path = self.other.path().join(relative);
        path.into_os_string().into_string().unwrap()
    }

    pub fn context(&self) -> Context<'_> {
        Context {
            host: &self.app.host,
            trash: &self.trash,
            cancel: &self.cancel,
            report: &|_, _| (),
            gone: &|_, _| (),
            size_unit_limit: 4096,
        }
    }

    /// Робить `work` і просить зупинитися після звіту поступу з цим номером. Каже ще й, чи до
    /// нього дійшло.
    pub fn cancelled_after<T>(
        &self,
        reports: u32,
        work: impl FnOnce(&Context<'_>) -> T,
    ) -> (T, bool) {
        let cancel = Cancel::new();
        let left = Cell::new(reports);
        let context = Context {
            cancel: &cancel,
            report: &|_, _| {
                left.set(left.get().saturating_sub(1));
                if left.get() == 0 {
                    cancel.cancel();
                }
            },
            ..self.context()
        };
        (work(&context), cancel.is_cancelled())
    }

    /// Виконує операцію й перевіряє, що вона вдалася.
    pub fn run(&self, mut operation: FileOperation) -> FileOperation {
        assert_ok(&operation.run(&self.context()));
        self.check();
        operation
    }

    pub fn undo(&self, operation: &mut FileOperation) {
        assert_ok(&operation.undo(&self.context()));
        self.check();
        assert!(!operation.can_undo());
    }

    pub fn redo(&self, operation: &mut FileOperation) {
        assert_ok(&operation.run(&self.context()));
        self.check();
    }

    pub fn transfer(&self, moves: bool, sources: &[&str], directory: &str) -> Transfer {
        Transfer {
            sources: self.paths(sources),
            directory: self.path(directory),
            moves,
        }
    }

    pub fn copy(&self, sources: &[&str], directory: &str, conflict: Conflict) -> FileOperation {
        let transfer = self.transfer(false, sources, directory);
        self.run(transfer.plan(conflict, &self.cancel).unwrap())
    }

    pub fn move_(&self, sources: &[&str], directory: &str, conflict: Conflict) -> FileOperation {
        let transfer = self.transfer(true, sources, directory);
        self.run(transfer.plan(conflict, &self.cancel).unwrap())
    }

    /// Відкрита колекція знає рівно те, що є на диску.
    pub fn check(&self) {
        if self.app.host.collection().is_some() {
            self.app.assert_matches_disk();
        }
    }

    /// Файли теки з їхнім вмістом і порожні теки, за абеткою.
    pub fn tree(&self, relative: &str) -> Vec<String> {
        tree(&self.path(relative))
    }
}

pub fn tree(root: &str) -> Vec<String> {
    let mut found = Vec::new();
    list(Path::new(root), "", &mut found);
    found.sort();
    found
}

fn list(directory: &Path, prefix: &str, found: &mut Vec<String>) {
    let mut is_empty = true;
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name == ".collection" {
            continue;
        }
        is_empty = false;
        let path = format!("{prefix}{name}");
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            list(&entry.path(), &format!("{path}/"), found);
        } else if kind.is_symlink() {
            let target = fs::read_link(entry.path()).unwrap();
            found.push(format!("{path} -> {}", target.display()));
        } else {
            let text = fs::read_to_string(entry.path()).unwrap();
            found.push(format!("{path}={text}"));
        }
    }
    if is_empty && !prefix.is_empty() {
        found.push(prefix.to_owned());
    }
}

pub fn assert_ok(errors: &[Error]) {
    assert!(errors.is_empty(), "{errors:?}");
}
