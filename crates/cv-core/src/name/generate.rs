//! Вибір назви, яка в теці ще вільна.
//!
//! Суфікси ` (1)` і ` - Copy` стають перед блоком тегів і розширенням:
//! `photo {#sea}.jpg` → `photo (1) {#sea}.jpg`.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::fs::EntryLookup;
use crate::name::retag::tags_of;
use crate::name::tags::{self, InvalidTag};

/// Запис, який перейменовують за шаблоном.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    /// Тека, у якій запис лежить.
    pub directory: &'a Path,
    /// Назва запису разом із розширенням і блоком тегів.
    pub name: &'a str,
    /// Чи це тека.
    pub is_directory: bool,
}

/// Дописує суфікс до основи назви, лишаючи блок тегів і розширення на місці.
#[must_use]
pub fn with_suffix(name: &str, suffix: &str, is_directory: bool) -> String {
    let parts = tags::split_name(name, is_directory);
    let stem = if parts.stem.is_empty() {
        suffix.trim_start().to_owned()
    } else {
        format!("{}{suffix}", parts.stem)
    };
    tags::join_name(&stem, parts.block, parts.extension)
}

/// Назва, вільна в цій теці: сама `name`, інакше `name (1)`, `name (2)`, …
#[must_use]
pub fn available_name(
    lookup: &impl EntryLookup,
    directory: &Path,
    name: &str,
    is_directory: bool,
) -> String {
    if !lookup.existence(&directory.join(name)).is_taken() {
        return name.to_owned();
    }
    let (free, _) = numbered_name(name, is_directory, 1, |name| {
        lookup.existence(&directory.join(name)).is_taken()
    });
    free
}

/// Назви, які одна операція дає елементам у одній теці: на диску їх ще немає, але вони вже
/// зайняті.
#[derive(Debug, Default)]
pub struct PlacedNames {
    names: HashSet<String>,
    /// З якого номера шукати далі для цієї назви: усі менші зайняті. Однойменних елементів у
    /// результатах пошуку бувають тисячі.
    next: HashMap<(String, bool), u32>,
}

impl PlacedNames {
    /// Чи дано вже цю назву.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.names.contains(name)
    }

    /// Займає назву.
    pub fn insert(&mut self, name: String) {
        self.names.insert(name);
    }

    /// Займає й повертає назву для елемента, який кладуть поруч із таким самим: нумерація з
    /// 2, як у провіднику.
    pub fn number(
        &mut self,
        lookup: &impl EntryLookup,
        directory: &Path,
        name: &str,
        is_directory: bool,
    ) -> String {
        let next = self.next.entry((name.to_owned(), is_directory));
        let next = next.or_insert(2);
        let (free, number) = numbered_name(name, is_directory, *next, |name| {
            self.names.contains(name) || lookup.existence(&directory.join(name)).is_taken()
        });
        *next = number + 1;
        self.names.insert(free.clone());
        free
    }
}

/// Перша вільна назва з суфіксом ` (N)`, починаючи з номера `from`, і сам цей номер.
fn numbered_name(
    name: &str,
    is_directory: bool,
    from: u32,
    is_taken: impl Fn(&str) -> bool,
) -> (String, u32) {
    for number in from.. {
        let candidate = with_suffix(name, &format!(" ({number})"), is_directory);
        if !is_taken(&candidate) {
            return (candidate, number);
        }
    }

    unreachable!("перебір номерів не закінчується")
}

/// Назва для копії запису: ` - Copy`, а якщо зайнято — ще й ` (1)`.
#[must_use]
pub fn copy_name(lookup: &impl EntryLookup, directory: &Path, entry: Entry<'_>) -> String {
    let base = with_suffix(entry.name, " - Copy", entry.is_directory);
    available_name(lookup, directory, &base, entry.is_directory)
}

/// Нова назва для `name`, яку набрали, не бачачи її тегів: вони лишаються, а набрані додаються до
/// них. З порожньої назви самі теги назви не роблять.
pub fn with_tags_of(name: &str, typed: &str, is_directory: bool) -> Result<String, InvalidTag> {
    if typed.is_empty() {
        return Ok(String::new());
    }
    let all = tags_of([name, typed]);
    tags::write_tags(typed, all.iter().map(String::as_str), is_directory)
}

/// Назви для групи записів за шаблоном перейменування.
///
/// Кожен запис лишає своє розширення й свої теги; теги з шаблону додаються до них.
/// Розширення шаблону відкидається лише тоді, коли збігається з розширенням запису.
pub fn available_names(
    lookup: &impl EntryLookup,
    entries: &[Entry<'_>],
    pattern: &str,
) -> Result<Vec<String>, InvalidTag> {
    let Some(first) = entries.first() else {
        return Ok(Vec::new());
    };

    let pattern_parts = tags::split_name(pattern, first.is_directory);

    // Основа залежить лише від того, чи збіглося розширення, тож обидва варіанти відомі
    // наперед.
    let stem_with_extension = format!("{}{}", pattern_parts.stem, pattern_parts.extension);

    let mut names = Vec::with_capacity(entries.len());
    let mut next_index = 1;

    for entry in entries {
        let parts = tags::split_name(entry.name, entry.is_directory);
        let stem = if pattern_parts
            .extension
            .eq_ignore_ascii_case(parts.extension)
        {
            pattern_parts.stem
        } else {
            &stem_with_extension
        };

        let all = tags_of([entry.name, pattern]);
        let block = tags::format_tag_block(all.iter().map(String::as_str))?;

        for index in next_index.. {
            let candidate = tags::join_name(&format!("{stem} ({index})"), &block, parts.extension);
            if !lookup
                .existence(&entry.directory.join(&candidate))
                .is_taken()
            {
                names.push(candidate);
                next_index = index + 1;
                break;
            }
        }
    }

    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::fs::Existence;

    /// Тека, яка існує лише в тесті.
    #[derive(Debug, Default)]
    struct FakeDirectory {
        taken: RefCell<HashSet<String>>,
    }

    impl FakeDirectory {
        fn with(names: &[&str]) -> Self {
            let directory = Self::default();
            for name in names {
                directory.taken.borrow_mut().insert((*name).to_owned());
            }
            directory
        }
    }

    impl EntryLookup for FakeDirectory {
        fn existence(&self, path: &Path) -> Existence {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if self.taken.borrow().contains(name) {
                Existence::FILE
            } else {
                Existence::NOTHING
            }
        }
    }

    #[test]
    fn the_suffix_goes_before_the_tags_and_the_extension() {
        assert_eq!(
            with_suffix("photo {#sea}.jpg", " (1)", false),
            "photo (1) {#sea}.jpg"
        );
        assert_eq!(
            with_suffix("archive.tar.gz", " - Copy", false),
            "archive - Copy.tar.gz"
        );
        assert_eq!(with_suffix(".bashrc", " (1)", false), ".bashrc (1)");
    }

    #[test]
    fn unseen_tags_stay_in_the_new_name() {
        for (name, typed, is_directory, expected) in [
            ("a {#sea #sun}.jpg", "b.jpg", false, "b {#sea #sun}.jpg"),
            ("a {#sea}.jpg", "b.png", false, "b {#sea}.png"),
            ("a {#sea}.jpg", "b", false, "b {#sea}"),
            ("a {#sea}", "b.c", true, "b.c {#sea}"),
            (
                "a {#sea}.jpg",
                "b {#sun #sea}.jpg",
                false,
                "b {#sea #sun}.jpg",
            ),
            ("{#sea}.jpg", "b.jpg", false, "b {#sea}.jpg"),
            ("a {#sea}.jpg", "", false, ""),
        ] {
            assert_eq!(
                with_tags_of(name, typed, is_directory),
                Ok(expected.to_owned())
            );
        }
    }

    #[test]
    fn a_free_name_is_taken_as_it_is() {
        let directory = FakeDirectory::default();
        assert_eq!(
            available_name(&directory, Path::new("/d"), "photo.jpg", false),
            "photo.jpg"
        );
    }

    #[test]
    fn a_taken_name_gets_the_next_free_number() {
        let directory = FakeDirectory::with(&["photo.jpg", "photo (1).jpg"]);
        assert_eq!(
            available_name(&directory, Path::new("/d"), "photo.jpg", false),
            "photo (2).jpg"
        );
    }

    #[test]
    fn keeping_both_numbers_from_two_and_skips_reserved_names() {
        let directory = FakeDirectory::with(&["photo.jpg"]);
        let mut placed = PlacedNames::default();
        placed.insert("photo (2).jpg".to_owned());
        for expected in ["photo (3).jpg", "photo (4).jpg"] {
            let name = placed.number(&directory, Path::new("/d"), "photo.jpg", false);
            assert_eq!(name, expected);
            assert!(placed.contains(expected));
        }
    }
}
