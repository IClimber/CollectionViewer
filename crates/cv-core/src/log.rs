//! Журнал програми у файлі.
//!
//! Пишуться лише помилки, тож рядків мало, а губитися їм не можна: кожен одразу йде на диск.
//! Якщо файл не відкрився, журналу просто немає — запуск це не спиняє.
//!
//! Чому у файл, а не в системний журнал: туди потрапляли б повні шляхи до файлів
//! користувача.

use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use jiff::ZonedDateTime;

/// Після цього розміру файл під час запуску стає `*.old.log`.
pub const MAX_SIZE: u64 = 1024 * 1024;

/// Відкритий журнал. Записи з різних потоків не перемішуються.
#[derive(Debug)]
pub struct Log {
    file: Mutex<File>,
}

impl Log {
    /// Відкриває журнал, попередньо відсунувши надто великий файл у `*.old.log`.
    ///
    /// # Errors
    ///
    /// Якщо теку не створити або файл не відкрити на дозапис.
    pub fn open(path: &Path) -> std::io::Result<Self> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }

        if path.metadata().is_ok_and(|data| data.len() > MAX_SIZE) {
            // Попередній `*.old.log` заміняється: двох поколінь журналу не тримаємо.
            let _ = fs::rename(path, old_path(path));
        }

        let file = OpenOptions::new().create(true).append(true).open(path)?;
        Ok(Self {
            file: Mutex::new(file),
        })
    }

    /// Пише рядок із часом і рівнем. Невдалий запис мовчки пропускається: програма через
    /// журнал не спиняється, а доповісти про його поломку все одно нікуди.
    pub fn write(&self, level: Level, message: &str) {
        self.write_at(&ZonedDateTime::now(), level, message);
    }

    /// Те саме, але з наперед відомим часом.
    pub fn write_at(&self, now: &ZonedDateTime, level: Level, message: &str) {
        let mut line = String::with_capacity(message.len() + 40);
        // Час: «2026-12-21 16:53:07.482».
        let _ = write!(line, "{} {level}: ", now.strftime("%Y-%m-%d %H:%M:%S%.3f"));
        // Повідомлення libvips закінчуються переносом рядка, а свій перенос тут уже є.
        line.push_str(message.trim_end());
        line.push('\n');

        if let Ok(mut file) = self.file.lock() {
            let _ = file.write_all(line.as_bytes());
            let _ = file.flush();
        }
    }
}

/// Рівень запису.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Помилка.
    Error,
    /// Попередження.
    Warning,
    /// Повідомлення.
    Information,
}

impl std::fmt::Display for Level {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Error => "Error",
            Self::Warning => "Warning",
            Self::Information => "Information",
        })
    }
}

/// Назва відсунутого файла: `CollectionViewer.log` стає `CollectionViewer.old.log`.
fn old_path(path: &Path) -> PathBuf {
    path.with_extension("old.log")
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_line_carries_the_time_and_the_level() {
        let directory = tempfile::tempdir().expect("тимчасова тека");
        let path = directory.path().join("sub").join("CollectionViewer.log");
        let log = Log::open(&path).expect("журнал");
        let now: ZonedDateTime = "2026-12-21T16:53:07.482+02:00[Europe/Kyiv]"
            .parse()
            .expect("час");

        log.write_at(&now, Level::Error, "щось пішло не так\n");
        log.write_at(&now, Level::Warning, "обережно");

        let text = fs::read_to_string(&path).expect("читання");
        assert_eq!(
            text,
            "2026-12-21 16:53:07.482 Error: щось пішло не так\n\
             2026-12-21 16:53:07.482 Warning: обережно\n"
        );
    }

    #[test]
    fn a_large_log_becomes_the_old_one_at_start() {
        let directory = tempfile::tempdir().expect("тимчасова тека");
        let path = directory.path().join("CollectionViewer.log");
        fs::write(
            &path,
            vec![b'x'; usize::try_from(MAX_SIZE).unwrap_or(0) + 1],
        )
        .expect("великий файл");

        let log = Log::open(&path).expect("журнал");
        log.write(Level::Error, "після відсування");

        assert_eq!(
            fs::metadata(old_path(&path)).expect("старий файл").len(),
            MAX_SIZE + 1
        );
        let text = fs::read_to_string(&path).expect("читання");
        assert!(text.ends_with(" Error: після відсування\n"), "{text:?}");
    }

    #[test]
    fn a_small_log_is_appended_to() {
        let directory = tempfile::tempdir().expect("тимчасова тека");
        let path = directory.path().join("CollectionViewer.log");
        fs::write(&path, "перший рядок\n").expect("файл");

        Log::open(&path)
            .expect("журнал")
            .write(Level::Information, "другий");

        let text = fs::read_to_string(&path).expect("читання");
        assert!(text.starts_with("перший рядок\n"));
        assert!(!fs::exists(old_path(&path)).unwrap_or(true));
    }
}
