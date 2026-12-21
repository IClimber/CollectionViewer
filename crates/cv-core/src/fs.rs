//! Те, що ядру треба знати про файлову систему.
//!
//! Ядро не звертається до диска напряму: воно питає [`EntryLookup`]. Так вибір вільної назви
//! й перевірка введення перевіряються без справжніх файлів, а програма підставляє
//! [`LocalEntryLookup`].

use std::fs;
use std::path::{Path, PathBuf};

use crate::cancel::{Cancel, Cancelled};

/// Чи є щось за цим шляхом і що саме.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Existence {
    /// За шляхом є файл.
    pub as_file: bool,
    /// За шляхом є тека.
    pub as_directory: bool,
}

impl Existence {
    /// Нічого немає.
    pub const NOTHING: Self = Self {
        as_file: false,
        as_directory: false,
    };

    /// Є файл.
    pub const FILE: Self = Self {
        as_file: true,
        as_directory: false,
    };

    /// Є тека.
    pub const DIRECTORY: Self = Self {
        as_file: false,
        as_directory: true,
    };

    /// Чи зайнятий шлях хоч чимось.
    #[must_use]
    pub const fn is_taken(self) -> bool {
        self.as_file || self.as_directory
    }
}

/// Чи зайнятий шлях у файловій системі.
pub trait EntryLookup {
    /// Що лежить за цим шляхом.
    fn existence(&self, path: &Path) -> Existence;
}

/// Справжня файлова система.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalEntryLookup;

impl EntryLookup for LocalEntryLookup {
    fn existence(&self, path: &Path) -> Existence {
        // Питаємо про ціль символьного посилання. Тому посилання на теку — тека, посилання на
        // файл — файл, а бите посилання — «нічого», хоча створити щось на тому місці все одно
        // не вийде.
        match path.metadata() {
            Ok(metadata) if metadata.is_dir() => Existence::DIRECTORY,
            Ok(_) => Existence::FILE,
            Err(_) => Existence::NOTHING,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_taken_by_default() {
        assert!(!Existence::default().is_taken());
        assert!(Existence::FILE.is_taken());
        assert!(Existence::DIRECTORY.is_taken());
    }
}

/// Скільки всього лежить у теці.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirectorySize {
    /// Сума розмірів усіх файлів усередині.
    pub bytes: u64,
    /// Скільки файлів усередині, на будь-якій глибині.
    pub files: u64,
    /// Скільки тек усередині, на будь-якій глибині (сама тека не рахується).
    pub directories: u64,
}

/// Рахує, що лежить у цих теках, і додає до `start`.
///
/// `report` викликається після кожного запису; як часто з цього оновлювати діалог,
/// вирішує той, хто кличе ([`crate::progress`]), — годинника тут немає.
///
/// Символьні посилання рахуються як запис, але не розкриваються й розміру не мають: так
/// ніщо не рахується двічі, а коло з посилань не рахується вічно. Приховані файли
/// рахуються теж, а теки без доступу пропускаються — як це роблять і провідники систем.
///
/// # Errors
///
/// [`Cancelled`], якщо попросили зупинитися.
pub fn directory_size(
    roots: &[PathBuf],
    start: DirectorySize,
    report: &mut dyn FnMut(DirectorySize),
    cancel: &Cancel,
) -> Result<DirectorySize, Cancelled> {
    let mut total = start;
    let mut pending: Vec<PathBuf> = roots.to_vec();

    while let Some(directory) = pending.pop() {
        // Теку могли видалити чи забрати до неї доступ просто під час підрахунку:
        // рахуємо решту.
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };

        for entry in entries {
            cancel.check()?;
            let Ok(entry) = entry else {
                continue;
            };

            let path = entry.path();
            let is_link = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            // Посилання на теку рахується текою, на файл — файлом, а бите — файлом:
            // тип береться за ціллю.
            let target = path.metadata();
            if target.as_ref().is_ok_and(std::fs::Metadata::is_dir) {
                total.directories += 1;
                if !is_link {
                    pending.push(path);
                }
            } else {
                total.files += 1;
                if !is_link && let Ok(data) = &target {
                    total.bytes += data.len();
                }
            }

            report(total);
        }
    }

    Ok(total)
}
