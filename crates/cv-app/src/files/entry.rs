//! Файл чи тека у списку.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::fs::{DirEntry, Metadata};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

use cv_core::name::tags::remove_tags;
use cv_core::path;
use cv_desktop::hidden::is_hidden;

/// Те, що дізнаються з диска окремо для кожного файла: доки цього не показано й за цим не
/// впорядковано, воно не читається.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Details {
    /// Час зміни.
    pub modified: SystemTime,
    /// Розмір файла; у теки — нуль.
    pub size: u64,
}

impl Default for Details {
    fn default() -> Self {
        Self {
            modified: SystemTime::UNIX_EPOCH,
            size: 0,
        }
    }
}

impl Details {
    /// Дані того, на що веде шлях; побите посилання показує власні.
    #[must_use]
    pub fn read(path: &str) -> Self {
        let path = Path::new(path);
        path.metadata()
            .or_else(|_| path.symlink_metadata())
            .map_or_else(|_| Self::default(), |data| Self::from(&data))
    }
}

impl From<&Metadata> for Details {
    fn from(data: &Metadata) -> Self {
        Self {
            modified: data.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            size: if data.is_dir() { 0 } else { data.len() },
        }
    }
}

/// Файл чи тека. У списку їх бувають мільйони, тож тека, у якій вони лежать, — одна на всіх.
#[derive(Debug, Clone)]
pub struct Entry {
    directory: Arc<str>,
    name: Box<str>,
    is_directory: bool,
    is_link: bool,
    is_hidden: bool,
    details: OnceLock<Details>,
}

impl Entry {
    /// Елемент теки `directory` так, як його віддала система. Посилання на теку — теж тека.
    #[must_use]
    pub fn listed(directory: &Arc<str>, entry: &DirEntry) -> Self {
        let kind = entry.file_type().ok();
        let is_link = kind.is_some_and(|kind| kind.is_symlink());
        let is_directory = if is_link {
            entry.path().is_dir()
        } else {
            kind.is_some_and(|kind| kind.is_dir())
        };
        Self {
            directory: Arc::clone(directory),
            name: entry.file_name().to_string_lossy().into(),
            is_directory,
            is_link,
            is_hidden: is_hidden(&entry.path(), is_directory),
            details: OnceLock::new(),
        }
    }

    /// Елемент за повним шляхом; `None` — такого немає.
    #[must_use]
    pub fn at(entry_path: &str) -> Option<Self> {
        Self::inside(
            &path::parent(entry_path).into(),
            path::file_name(entry_path),
        )
    }

    /// Елемент із цією назвою в теці `directory`; `None` — такого немає.
    #[must_use]
    pub fn inside(directory: &Arc<str>, name: &str) -> Option<Self> {
        let path = Path::new(directory.as_ref()).join(name);
        let own = path.symlink_metadata().ok()?;
        let is_link = own.is_symlink();
        let target = if is_link {
            path.metadata().unwrap_or(own)
        } else {
            own
        };
        Some(Self {
            directory: Arc::clone(directory),
            name: name.into(),
            is_directory: target.is_dir(),
            is_link,
            is_hidden: is_hidden(&path, target.is_dir()),
            details: OnceLock::from(Details::from(&target)),
        })
    }

    /// Той самий елемент, але вже за цим шляхом: його перейменували чи перенесли.
    #[must_use]
    pub fn moved_to(&self, new_path: &str) -> Self {
        Self {
            directory: path::parent(new_path).into(),
            name: path::file_name(new_path).into(),
            is_hidden: is_hidden(Path::new(new_path), self.is_directory),
            ..self.clone()
        }
    }

    /// Тека, у якій він лежить.
    #[must_use]
    pub fn directory(&self) -> &str {
        &self.directory
    }

    /// Назва.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Повний шлях.
    #[must_use]
    pub fn path(&self) -> String {
        path::combine(&self.directory, &self.name)
    }

    /// Чи тека (або посилання на неї).
    #[must_use]
    pub fn is_directory(&self) -> bool {
        self.is_directory
    }

    /// Чи посилання.
    #[must_use]
    pub fn is_link(&self) -> bool {
        self.is_link
    }

    /// Чи прихований.
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }

    /// Час зміни й розмір, якщо їх уже прочитано.
    #[must_use]
    pub fn known_details(&self) -> Option<Details> {
        self.details.get().copied()
    }

    /// Час зміни й розмір; ще не відомі читаються з диска.
    pub fn details(&self) -> Details {
        *self.details.get_or_init(|| Details::read(&self.path()))
    }

    /// Запам'ятовує час зміни й розмір, які прочитали деінде.
    pub fn set_details(&self, details: Details) {
        let _ = self.details.set(details);
    }

    /// Назва без блоку тегів; якщо, крім нього, нічого немає, — уся.
    #[must_use]
    pub fn name_without_tags(&self) -> String {
        let short = remove_tags(&self.name);
        if short.trim().is_empty() {
            self.name.to_string()
        } else {
            short
        }
    }

    /// Назва так, як її видно: з тегами чи без них.
    pub(super) fn shown_name(&self, with_tags: bool) -> Cow<'_, str> {
        if with_tags {
            self.name().into()
        } else {
            self.name_without_tags().into()
        }
    }

    /// Тип словами: «Directory», «JPG File» чи просто «File».
    #[must_use]
    pub fn kind(&self) -> String {
        self.kind_letters().collect()
    }

    /// Порядок за типом. Порівнюється мільйони разів, тож сам текст типу не складається.
    #[must_use]
    pub fn compare_kind(&self, other: &Self) -> Ordering {
        self.kind_letters().cmp(other.kind_letters())
    }

    fn kind_letters(&self) -> impl Iterator<Item = char> {
        let (extension, rest) = if self.is_directory {
            ("", "Directory")
        } else {
            match path::extension(&self.name).strip_prefix('.') {
                Some(extension) => (extension, " File"),
                None => ("", "File"),
            }
        };
        extension
            .chars()
            .flat_map(char::to_uppercase)
            .chain(rest.chars())
    }

    /// Чи це той самий елемент у тій самій теці.
    #[must_use]
    pub fn is_at_same_path(&self, other: &Self) -> bool {
        self.name == other.name && self.directory == other.directory
    }
}

/// Тека, у якій лежать вони всі; `None` — у різних.
pub(crate) fn common_directory<'a>(
    mut entries: impl Iterator<Item = &'a Entry>,
) -> Option<&'a str> {
    let first = entries.next()?.directory();
    entries
        .all(|entry| entry.directory() == first)
        .then_some(first)
}
