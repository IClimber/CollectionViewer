//! Що з диска потрапляє в індекс.

use std::fs::{self, DirEntry};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use cv_core::path;

use crate::element::ElementKind;

/// Службова тека в корені колекції.
pub const SERVICE_DIRECTORY: &str = ".collection";

/// Файли колекції на диску й правило, які з них індексуються: символьні посилання й
/// службова тека — ніколи, приховані — лише якщо це ввімкнено.
///
/// Шляхи — від кореня колекції; порожній — сам корінь.
#[derive(Debug, Clone)]
pub struct Disk {
    root: PathBuf,
    with_hidden: bool,
}

/// Що лежить за шляхом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum State {
    /// Файл чи тека, які індексуються.
    Indexed(ElementKind),
    /// Нічого немає або воно не індексується.
    Absent,
    /// Не вдалося дізнатися; це не те саме, що «немає».
    Unknown,
}

/// Вміст теки, прочитаний повністю.
pub(super) type Entries = Vec<(String, ElementKind)>;

impl Disk {
    /// `with_hidden` — чи індексувати файли, назва яких починається з крапки.
    pub fn new(root: impl Into<PathBuf>, with_hidden: bool) -> Self {
        Self {
            root: root.into(),
            with_hidden,
        }
    }

    fn absolute(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    fn is_skipped(&self, relative: &str) -> bool {
        relative == SERVICE_DIRECTORY
            || !self.with_hidden && path::file_name(relative).starts_with('.')
    }

    /// Чи означає помилка, що файла справді немає. Якщо зник сам корінь (теку перейменували,
    /// диск від'єднали), то про файли в ньому нічого не відомо.
    fn is_gone(&self, error: &io::Error) -> bool {
        is_missing(error) && self.root.is_dir()
    }

    /// Стан шляху з урахуванням усіх тек над ним.
    pub(super) fn state(&self, relative: &str) -> State {
        let mut found = ElementKind::Directory;
        let mut current = relative;
        while !current.is_empty() {
            if self.is_skipped(current) {
                return State::Absent;
            }
            match kind_of(&self.absolute(current)) {
                Ok(Some(kind)) if current == relative => found = kind,
                Ok(Some(ElementKind::Directory)) => {}
                Ok(_) => return State::Absent,
                Err(error) if self.is_gone(&error) => return State::Absent,
                Err(_) => return State::Unknown,
            }
            current = path::parent(current);
        }
        State::Indexed(found)
    }

    /// Вміст теки, що індексується. `None` — прочитати до кінця не вдалося: вміст невідомий,
    /// а не порожній.
    pub(super) fn list(&self, directory: &str) -> Option<Entries> {
        let entries = match fs::read_dir(self.absolute(directory)) {
            Ok(entries) => entries,
            // Теки вже немає, тож і вмісту.
            Err(error) if error.kind() == ErrorKind::NotFound && self.is_gone(&error) => {
                return Some(Entries::new());
            }
            Err(_) => return None,
        };

        let mut listed = Entries::new();
        let mut has_broken_names = false;
        for entry in entries {
            let entry = entry.ok()?;
            let kind = match entry_kind(&entry) {
                Ok(Some(kind)) => kind,
                Ok(None) => continue,
                // Файл зник, поки читалася тека.
                Err(error) if self.is_gone(&error) => continue,
                Err(_) => return None,
            };
            let name = entry.file_name();
            has_broken_names |= name.to_str().is_none();
            let name = name.to_string_lossy();
            let relative = if directory.is_empty() {
                name.into_owned()
            } else {
                path::combine(directory, &name)
            };
            if !self.is_skipped(&relative) {
                listed.push((relative, kind));
            }
        }
        if has_broken_names {
            // Різні назви не в UTF-8 можуть стати однаковими, а шляхи в базі не повторюються.
            listed.sort_by(|left, right| left.0.cmp(&right.0));
            listed.dedup_by(|left, right| left.0 == right.0);
        }
        Some(listed)
    }
}

fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}

/// `None` — символьне посилання.
fn kind_of(path: &Path) -> io::Result<Option<ElementKind>> {
    path.symlink_metadata().map(|data| kind(data.file_type()))
}

/// Тип береться із запису теки, без звертання до самого файла: на холодному диску це окреме
/// читання на кожен.
fn entry_kind(entry: &DirEntry) -> io::Result<Option<ElementKind>> {
    entry.file_type().map(kind)
}

fn kind(kind: fs::FileType) -> Option<ElementKind> {
    if kind.is_symlink() {
        None
    } else if kind.is_dir() {
        Some(ElementKind::Directory)
    } else {
        Some(ElementKind::File)
    }
}
