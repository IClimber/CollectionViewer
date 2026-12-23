//! Вміст теки: що в ній є, у якому порядку це показати й що змінилося відтоді.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io;
use std::ops::Range;
use std::sync::Arc;

use cv_core::cancel::{Cancel, Cancelled};
use cv_core::name::sort::compare_natural;
use cv_core::settings::{Settings, SortBy};
use rayon::prelude::*;

use super::Entry;

/// Якщо змін більше, список показується наново: кожна зсуває весь його хвіст.
const MAX_CHANGES: usize = 64;

/// Порядок у списку: теки завжди перед файлами.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Order {
    /// За чим упорядковано.
    pub by: SortBy,
    /// Чи навпаки.
    pub is_reversed: bool,
}

impl Order {
    /// Порядок із налаштувань.
    #[must_use]
    pub fn of(settings: &Settings) -> Self {
        Self {
            by: settings.sorting_mode,
            is_reversed: settings.sort_reversed,
        }
    }

    /// Чи залежить порядок від часу зміни чи розміру.
    pub(crate) fn needs_details(self) -> bool {
        matches!(self.by, SortBy::Date | SortBy::Size)
    }

    /// Хто з двох іде першим; рівні — лише елементи з однією назвою.
    fn compare(self, left: &Entry, right: &Entry) -> Ordering {
        let directories_first = right.is_directory().cmp(&left.is_directory());
        // Теки ні типом, ні розміром не різняться, тож їхній порядок за ними не обертається.
        let is_reversed = self.is_reversed
            && !(left.is_directory() && matches!(self.by, SortBy::Type | SortBy::Size));
        directories_first.then_with(|| {
            let order = match self.by {
                SortBy::Name => Ordering::Equal,
                SortBy::Date => left.details().modified.cmp(&right.details().modified),
                SortBy::Type => left.compare_kind(right),
                SortBy::Size => left.details().size.cmp(&right.details().size),
            }
            .then_with(|| compare_natural(left.name(), right.name()))
            .then_with(|| left.name().cmp(right.name()));
            if is_reversed { order.reverse() } else { order }
        })
    }

    /// Впорядковує; дані, потрібні для порядку, читаються з диска.
    fn sort(self, entries: &mut [Entry], cancel: &Cancel) -> Result<(), Cancelled> {
        if self.needs_details() {
            entries.par_iter().try_for_each(|entry| {
                cancel.check()?;
                entry.details();
                Ok(())
            })?;
        }
        entries.par_sort_unstable_by(|left, right| self.compare(left, right));
        cancel.check()
    }
}

/// Чого в списку не показувати.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Чи показувати приховані файли.
    pub with_hidden: bool,
    /// Повний шлях теки, якої не показувати: службова тека відкритої колекції.
    pub excluded: Option<String>,
}

/// Чому теку не прочитано.
#[derive(Debug)]
pub enum Error {
    /// Такої теки немає.
    Missing(String),
    /// Помилка диска.
    Io(String, io::Error),
    /// Попросили зупинитися.
    Cancelled,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(formatter, "Location \"{path}\" does not exist."),
            Self::Io(path, error) => write!(formatter, "Could not read \"{path}\": {error}"),
            Self::Cancelled => write!(formatter, "{Cancelled}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Cancelled> for Error {
    fn from(Cancelled: Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Елементи теки, як їх віддає система.
///
/// # Errors
///
/// Теки немає, вона не читається або попросили зупинитися.
pub fn read(directory: &str, filter: &Filter, cancel: &Cancel) -> Result<Vec<Entry>, Error> {
    let failed = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            Error::Missing(directory.to_owned())
        }
        _ => Error::Io(directory.to_owned(), error),
    };
    let shared: Arc<str> = directory.into();
    let mut entries = Vec::new();
    for entry in fs::read_dir(directory).map_err(failed)? {
        cancel.check()?;
        let entry = Entry::listed(&shared, &entry.map_err(failed)?);
        let is_excluded = filter
            .excluded
            .as_ref()
            .is_some_and(|excluded| entry.is_directory() && entry.path() == *excluded);
        if !is_excluded && (filter.with_hidden || !entry.is_hidden()) {
            entries.push(entry);
        }
    }
    Ok(entries)
}

/// Елементи теки в тому порядку, у якому їх показати.
///
/// # Errors
///
/// Ті самі, що в [`read`].
pub fn read_sorted(
    directory: &str,
    filter: &Filter,
    order: Order,
    cancel: &Cancel,
) -> Result<Vec<Entry>, Error> {
    let mut entries = read(directory, filter, cancel)?;
    order.sort(&mut entries, cancel)?;
    Ok(entries)
}

/// Місце, де старий список відрізняється від нового.
#[derive(Debug, Clone)]
pub struct Patch {
    /// Які рядки старого списку прибрати.
    pub removed: Range<usize>,
    /// Що поставити натомість.
    pub added: Vec<Entry>,
}

/// Новий вміст тієї самої теки.
#[derive(Debug, Clone)]
pub enum Update {
    /// Показати наново.
    Whole(Vec<Entry>),
    /// Замінити лише ці рядки; місця йдуть від початку до кінця.
    Patches(Vec<Patch>),
}

impl Update {
    /// Чим `new` відрізняється від показаного `old`; обидва впорядковано за `order`. Якщо майже
    /// всім, то краще показати наново.
    ///
    /// Файл, дані якого вже показано, змінений, якщо змінилися вони: тоді й мініатюра його інша.
    #[must_use]
    pub fn between(old: &[Entry], mut new: Vec<Entry>, order: Order) -> Self {
        if !order.needs_details() {
            // Разом це швидше, ніж по одному під час порівняння.
            let known = old.iter().filter(|entry| entry.known_details().is_some());
            let known: HashSet<_> = known.map(Entry::name).collect();
            new.par_iter()
                .filter(|entry| known.contains(entry.name()))
                .for_each(|entry| {
                    entry.details();
                });
        }
        let Some(changes) = changes(old, &new, order) else {
            return Self::Whole(new);
        };
        // З кінця: номери рядків перед зміною від цього не зсуваються.
        let mut patches: Vec<_> = changes
            .into_iter()
            .rev()
            .map(|(removed, added)| {
                new.truncate(added.end);
                Patch {
                    removed,
                    added: new.split_off(added.start),
                }
            })
            .collect();
        patches.reverse();
        Self::Patches(patches)
    }
}

/// Проміжки, якими списки різняться: у старому й у новому. `None` — їх забагато.
fn changes(
    old: &[Entry],
    new: &[Entry],
    order: Order,
) -> Option<Vec<(Range<usize>, Range<usize>)>> {
    let mut changes: Vec<(Range<usize>, Range<usize>)> = Vec::new();
    let (mut from, mut to) = (0, 0);
    while from < old.len() || to < new.len() {
        let (removed, added) = match (old.get(from), new.get(to)) {
            (Some(old), Some(new)) if is_unchanged(old, new) => {
                from += 1;
                to += 1;
                continue;
            }
            (Some(old), Some(new)) => match order.compare(old, new) {
                Ordering::Less => (1, 0),
                Ordering::Greater => (0, 1),
                Ordering::Equal => (1, 1),
            },
            (Some(_), None) => (old.len() - from, 0),
            (None, _) => (0, new.len() - to),
        };
        if let Some((last_removed, last_added)) = changes.last_mut()
            && last_removed.end == from
            && last_added.end == to
        {
            last_removed.end += removed;
            last_added.end += added;
        } else if changes.len() == MAX_CHANGES {
            return None;
        } else {
            changes.push((from..from + removed, to..to + added));
        }
        from += removed;
        to += added;
    }
    Some(changes)
}

fn is_unchanged(old: &Entry, new: &Entry) -> bool {
    old.is_at_same_path(new)
        && old.is_directory() == new.is_directory()
        && old.is_link() == new.is_link()
        && old
            .known_details()
            .is_none_or(|details| details == new.details())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::fs::File;
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    use super::*;

    const BY_NAME: Order = Order {
        by: SortBy::Name,
        is_reversed: false,
    };

    fn write(directory: &Path, name: &str, size: usize, age: u64) {
        let path = directory.join(name);
        std::fs::write(&path, vec![0; size]).unwrap();
        let modified = SystemTime::now() - Duration::from_secs(age);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    fn list(directory: &Path, order: Order) -> Vec<Entry> {
        let filter = Filter {
            with_hidden: true,
            excluded: None,
        };
        read_sorted(directory.to_str().unwrap(), &filter, order, &Cancel::new()).unwrap()
    }

    fn names(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(Entry::name).collect()
    }

    #[test]
    fn folders_come_first_and_only_files_are_reversed_by_type_and_size() {
        let folder = tempfile::tempdir().unwrap();
        for name in ["dir 2", "dir 10"] {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        write(folder.path(), "file 10.txt", 5, 10);
        write(folder.path(), "file 9.jpg", 7, 30);
        write(folder.path(), "Notes", 5, 20);

        let sorted = |by, is_reversed| {
            let entries = list(folder.path(), Order { by, is_reversed });
            entries
                .iter()
                .map(|entry| entry.name().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            sorted(SortBy::Name, false),
            ["dir 2", "dir 10", "file 9.jpg", "file 10.txt", "Notes"]
        );
        assert_eq!(
            sorted(SortBy::Name, true),
            ["dir 10", "dir 2", "Notes", "file 10.txt", "file 9.jpg"]
        );
        assert_eq!(
            sorted(SortBy::Date, false)[2..],
            ["file 9.jpg", "Notes", "file 10.txt"]
        );
        assert_eq!(
            sorted(SortBy::Type, false),
            ["dir 2", "dir 10", "Notes", "file 9.jpg", "file 10.txt"]
        );
        // Однакові за розміром ідуть за назвою.
        assert_eq!(
            sorted(SortBy::Size, false)[2..],
            ["file 10.txt", "Notes", "file 9.jpg"]
        );
        assert_eq!(
            sorted(SortBy::Size, true),
            ["dir 2", "dir 10", "file 9.jpg", "Notes", "file 10.txt"]
        );
    }

    #[test]
    fn hidden_files_and_the_service_folder_are_left_out() {
        let folder = tempfile::tempdir().unwrap();
        for name in [".collection", "sub"] {
            std::fs::create_dir(folder.path().join(name)).unwrap();
        }
        write(folder.path(), ".hidden", 0, 0);
        let path = folder.path().to_str().unwrap();
        let excluded = Some(format!("{path}/.collection"));

        let shown = |with_hidden, excluded| {
            let filter = Filter {
                with_hidden,
                excluded,
            };
            read(path, &filter, &Cancel::new()).unwrap().len()
        };
        assert_eq!(shown(true, None), 3);
        assert_eq!(shown(true, excluded), 2);
        assert_eq!(shown(false, None), 1);
    }

    #[test]
    fn a_missing_folder_is_named_and_reading_stops_on_request() {
        let read = |directory: &str, cancel: &Cancel| {
            read(directory, &Filter::default(), cancel).unwrap_err()
        };
        assert_eq!(
            read("/no such folder", &Cancel::new()).to_string(),
            "Location \"/no such folder\" does not exist."
        );
        let cancel = Cancel::new();
        cancel.cancel();
        assert!(matches!(read("/", &cancel), Error::Cancelled));
    }

    #[test]
    fn a_link_to_a_folder_is_a_folder_and_a_broken_one_is_a_file() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::create_dir(folder.path().join("target")).unwrap();
        for (target, name) in [("target", "to folder"), ("nothing", "broken")] {
            std::os::unix::fs::symlink(folder.path().join(target), folder.path().join(name))
                .unwrap();
        }
        let entries = list(folder.path(), BY_NAME);
        assert_eq!(names(&entries), ["target", "to folder", "broken"]);
        assert_eq!(
            entries
                .iter()
                .map(|entry| (entry.is_directory(), entry.is_link()))
                .collect::<Vec<_>>(),
            [(true, false), (true, true), (false, true)]
        );
    }

    #[test]
    fn only_what_changed_is_replaced() {
        let folder = tempfile::tempdir().unwrap();
        for index in 0..10 {
            write(folder.path(), &format!("file {index}.txt"), index, 100);
        }
        let old = list(folder.path(), BY_NAME);
        // Дані цих двох уже на екрані, решти — ні.
        old[4].details();
        old[5].details();

        std::fs::remove_file(folder.path().join("file 1.txt")).unwrap();
        write(folder.path(), "file 3a.txt", 1, 0);
        write(folder.path(), "file 4.txt", 9, 0);
        write(folder.path(), "file 7.txt", 9, 0);
        write(folder.path(), "z.txt", 9, 0);
        let new = list(folder.path(), BY_NAME);

        assert_eq!(
            changes(&old, &new, BY_NAME).unwrap(),
            [(1..2, 1..1), (4..5, 3..5), (10..10, 10..11),]
        );
        assert_eq!(changes(&new, &new, BY_NAME).unwrap(), []);
    }

    #[test]
    fn changes_turn_the_old_list_into_the_new_one() {
        let folder = tempfile::tempdir().unwrap();
        let order = Order {
            by: SortBy::Size,
            is_reversed: true,
        };
        for index in 0..60 {
            write(folder.path(), &format!("{index}.txt"), index % 7, 100);
        }
        let old = list(folder.path(), order);
        for index in (0..60).step_by(9) {
            write(folder.path(), &format!("{index}.txt"), index % 5 + 3, 50);
            std::fs::remove_file(folder.path().join(format!("{}.txt", index + 1))).unwrap();
        }
        let new = list(folder.path(), order);

        let mut result = old.clone();
        let Update::Patches(patches) = Update::between(&old, new.clone(), order) else {
            panic!("кілька змін не варті нового списку");
        };
        for patch in patches.into_iter().rev() {
            result.splice(patch.removed, patch.added);
        }
        assert_eq!(names(&result), names(&new));
    }

    #[test]
    fn a_very_different_list_is_shown_anew() {
        let folder = tempfile::tempdir().unwrap();
        for index in 0..300 {
            write(folder.path(), &format!("{index}.txt"), 0, 0);
        }
        let new = list(folder.path(), BY_NAME);
        let old: Vec<_> = new.iter().step_by(2).cloned().collect();
        assert_eq!(changes(&old, &new, BY_NAME), None);
    }
}
