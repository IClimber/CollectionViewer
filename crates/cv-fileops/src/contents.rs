//! Порівняння копії з оригіналом за назвами, розмірами й часом зміни: самих файлів воно не
//! читає.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::Duration;

use cv_core::cancel::Cancel;

use crate::disk::remove_if_empty;

/// На скільки час копії може відставати від часу оригіналу: FAT тримає його з точністю до двох
/// секунд, інші томи — точніше, і всі відкидають зайве.
const TIME_PRECISION: Duration = Duration::from_secs(2);

/// Чи все, що лежить у копії, досі є і в оригіналі. Скасоване порівняння каже «ні».
///
/// Копіювання розкриває посилання, тож і оригінал тут — те, до чого вони ведуть.
pub(crate) fn is_whole_in(copy: &Path, original: &Path, cancel: &Cancel) -> bool {
    let (Ok(data), Ok(source)) = (copy.symlink_metadata(), original.metadata()) else {
        return false;
    };
    if cancel.is_cancelled() || !is_copy(&data, &source) {
        return false;
    }
    if !data.is_dir() {
        return true;
    }
    fs::read_dir(copy).is_ok_and(|mut entries| {
        entries.all(|entry| {
            entry.is_ok_and(|entry| {
                is_whole_in(&entry.path(), &original.join(entry.file_name()), cancel)
            })
        })
    })
}

/// Чи схожий елемент на копію `source`, вмісту теки не рахуючи. Сам `source` — не копія: на
/// місці оригіналу може лежати посилання на неї.
fn is_copy(data: &Metadata, source: &Metadata) -> bool {
    let is_itself = (data.dev(), data.ino()) == (source.dev(), source.ino());
    if is_itself || data.file_type() != source.file_type() {
        return false;
    }
    if data.is_dir() || (data.len() == 0 && source.len() == 0) {
        return true;
    }
    let is_same_time = || {
        let lag = source
            .modified()
            .ok()?
            .duration_since(data.modified().ok()?);
        Some(lag.ok()? < TIME_PRECISION)
    };
    data.len() == source.len() && is_same_time().unwrap_or(false)
}

/// Елементи, які вже скопійовано, — такими, якими їх застало копіювання.
#[derive(Debug, Default)]
pub struct Copied(HashSet<u64>);

impl Copied {
    /// Запам'ятовує елемент за цим шляхом.
    pub(crate) fn add(&mut self, path: &Path, data: &Metadata) {
        self.0.insert(mark(path, data));
    }

    /// Видаляє оригінал копії, крім того, що відтоді в ньому з'явилося чи змінилося. Каже, чи
    /// видалилося все.
    pub(crate) fn delete_original(&self, path: &Path) -> io::Result<bool> {
        let data = match path.symlink_metadata() {
            Ok(data) => data,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
            Err(error) => return Err(error),
        };
        if !self.0.contains(&mark(path, &data)) {
            return Ok(false);
        }
        if !data.is_dir() {
            return fs::remove_file(path).map(|()| true);
        }
        let mut is_empty = true;
        for entry in fs::read_dir(path)? {
            is_empty &= self.delete_original(&entry?.path())?;
        }
        Ok(is_empty && remove_if_empty(path)?)
    }
}

/// Відбиток самого елемента, без вмісту теки. Час важить лише там, де є що втратити: не в теки й
/// не в порожнього файла.
fn mark(path: &Path, data: &Metadata) -> u64 {
    let mut hasher = DefaultHasher::new();
    (path, data.file_type()).hash(&mut hasher);
    if !data.is_dir() && data.len() > 0 {
        (data.len(), data.modified().ok()).hash(&mut hasher);
    }
    hasher.finish()
}
