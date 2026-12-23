//! Відбиток вмісту: за ним видно, чи змінилося щось у файлі або теці.

use std::fs::{self, Metadata};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::path::Path;

use cv_core::cancel::Cancel;

use crate::error::Result;

/// Відбиток назв, розмірів і часу зміни всього, що є за шляхом. Вмісту файлів він не читає.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Contents(u64);

impl Contents {
    /// `None` — щось не прочиталося.
    ///
    /// # Errors
    ///
    /// Попросили зупинитися.
    pub(crate) fn of(path: &Path, cancel: &Cancel) -> Result<Option<Self>> {
        let mut contents = Self(0);
        let is_read = contents.add(path, Path::new(""), cancel);
        cancel.check()?;
        Ok(is_read.is_ok().then_some(contents))
    }

    /// Додає елемент `path`, який у тому, з чого береться відбиток, лежить за шляхом
    /// `relative`.
    fn add(&mut self, path: &Path, relative: &Path, cancel: &Cancel) -> io::Result<()> {
        let data = path.symlink_metadata()?;
        // Порядок, у якому система перелічує теку, буває різний, а сума від нього не залежить.
        self.0 = self.0.wrapping_add(mark(relative, &data));
        if data.is_dir() && !cancel.is_cancelled() {
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                self.add(&entry.path(), &relative.join(entry.file_name()), cancel)?;
            }
        }
        Ok(())
    }
}

/// Відбиток самого елемента, без вмісту теки. Час важить лише там, де є що втратити: не в теки й
/// не в порожнього файла.
fn mark(relative: &Path, data: &Metadata) -> u64 {
    let mut hasher = DefaultHasher::new();
    (relative, data.file_type()).hash(&mut hasher);
    if !data.is_dir() && data.len() > 0 {
        (data.len(), data.modified().ok()).hash(&mut hasher);
    }
    hasher.finish()
}
