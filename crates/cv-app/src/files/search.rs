//! Пошук файлів у своєму потоці: в індексі відкритої колекції або просто на диску.

use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use cv_collection::collection::Collection;
use cv_collection::duplicates::{Duplicates, Options};
use cv_collection::place::LinkView;
use cv_collection::search::{LikeFaces, Search, Similar};
use cv_core::cancel::Cancel;
use cv_core::path;
use cv_core::progress::Progress;
use cv_media::faces::Vector;
use rayon::prelude::*;

use super::listing::Filter;
use super::{Entry, walk};
use crate::text::{counted, grouped};

/// По скільки знайдених в індексі перевіряється на диску.
const CHECKED_AT_ONCE: usize = 5000;
/// А дублікатів — по скільки груп.
const GROUPS_AT_ONCE: usize = 1000;

/// Група облич, якій ще не дали імені.
pub(crate) const UNNAMED: &str = "Unnamed";

/// Що написати, коли пошук скінчився.
pub(crate) const FINISHED: &str = "Searching finished";

/// Людина, яку шукають.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Її id у колекції.
    pub id: i64,
    /// `None` — група без імені.
    pub name: Option<String>,
}

impl Person {
    /// Людини з таким ім'ям у колекції немає, тож і знайти за нею нічого.
    #[must_use]
    pub fn unknown(name: &str) -> Self {
        Self {
            // Справжні починаються з 1.
            id: 0,
            name: Some(name.to_owned()),
        }
    }
}

/// На що має бути схоже знайдене.
#[derive(Debug, Clone, PartialEq)]
pub enum Like {
    /// На зображення.
    Picture(Similar),
    /// На кожне з цих облич.
    Faces {
        /// Самі обличчя.
        vectors: Vec<Vector>,
        /// Наскільки схожими вони мають бути.
        strictness: u8,
    },
}

/// Що й де шукати; діють усі умови разом.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Query {
    /// Тека, у якій і в підтеках якої шукати.
    pub directory: String,
    /// Частина назви.
    pub name: String,
    /// Теги, які всі мають бути у файла.
    pub tags: Vec<String>,
    /// Люди, які всі мають бути на фото.
    pub persons: Vec<Person>,
    /// Зразок.
    pub like: Option<Like>,
}

/// Що шукати.
#[derive(Debug, Clone)]
pub enum Request {
    /// Файли за запитом.
    Query(Query),
    /// Схожі між собою зображення й відео теки та її підтек.
    Duplicates {
        /// Сама тека.
        directory: String,
        /// Що вважати схожим.
        options: Options,
    },
}

impl Request {
    /// Запит словами.
    #[must_use]
    pub fn title(&self) -> String {
        match self {
            Self::Query(query) => query.title(),
            Self::Duplicates { options, .. } => format!("[duplicates ≤{}]", options.max_distance),
        }
    }

    /// Тека, у якій шукають.
    #[must_use]
    pub fn directory(&self) -> &str {
        match self {
            Self::Query(query) => &query.directory,
            Self::Duplicates { directory, .. } => directory,
        }
    }

    /// Шукає й повертає, що написати наприкінці.
    ///
    /// # Errors
    ///
    /// Не прочитався індекс колекції.
    pub fn run(
        &self,
        collection: Option<&Collection>,
        filter: &Filter,
        finding: &Finding,
    ) -> Result<String, String> {
        match (self, collection) {
            (Self::Query(query), _) => query.run(collection, filter, finding),
            (Self::Duplicates { directory, options }, Some(collection)) => {
                duplicates(collection, directory, *options, finding)
            }
            // Дублікати шукають лише за хешами з індексу.
            (Self::Duplicates { .. }, None) => Ok(FINISHED.to_owned()),
        }
    }
}

/// Куди пошук віддає знайдене і звідки знає, що пора спинитися.
#[derive(Debug, Clone)]
pub struct Finding {
    /// Знайдене — частинами, у тому порядку, у якому його показати.
    pub found: Sender<Vec<Entry>>,
    /// Скільки зроблено, якщо це відомо.
    pub progress: Arc<Progress>,
    /// Просять спинитися.
    pub cancel: Arc<Cancel>,
}

impl Finding {
    fn add(&self, entries: Vec<Entry>) {
        // Коли слухати вже нікому, пошук спиняє `cancel`.
        let _ = self.found.send(entries);
    }
}

impl Query {
    fn title(&self) -> String {
        let mut words = Vec::new();
        if !self.name.trim().is_empty() {
            words.push(format!("\"{}\"", self.name));
        }
        words.extend(self.tags.iter().map(|tag| format!("#{tag}")));
        words.extend(self.persons.iter().map(|person| {
            let name = person.name.as_deref();
            format!("@{}", name.unwrap_or(UNNAMED))
        }));
        match &self.like {
            Some(Like::Picture(_)) => words.push("[image]".to_owned()),
            Some(Like::Faces { vectors, .. }) => {
                words.push(format!("[{}]", counted(vectors.len() as u64, "face")));
            }
            None => {}
        }
        if words.is_empty() {
            "Search".to_owned()
        } else {
            words.join(" ")
        }
    }

    /// Чи досить для цього запиту самих назв файлів.
    fn is_by_name(&self) -> bool {
        self.tags.is_empty() && self.persons.is_empty() && self.like.is_none()
    }

    /// Шукає в індексі колекції, а чого в ньому немає — на диску.
    fn run(
        &self,
        collection: Option<&Collection>,
        filter: &Filter,
        finding: &Finding,
    ) -> Result<String, String> {
        match collection {
            Some(collection)
                if !self.is_by_name()
                    || collection.place().indexes_contents_of(&self.directory) =>
            {
                self.run_in_index(collection, finding)
                    .map_err(|error| error.to_string())?;
            }
            // Тегів, людей і зразка без індексу не перевірити.
            None if !self.is_by_name() => {}
            // Поза колекцією індексу немає, як і в теці-посиланні, що веде за її межі.
            _ => walk::search(
                &self.directory,
                &self.name,
                filter,
                &finding.cancel,
                &mut |entries| finding.add(entries),
            ),
        }
        Ok(FINISHED.to_owned())
    }

    fn run_in_index(
        &self,
        collection: &Collection,
        finding: &Finding,
    ) -> cv_collection::error::Result<()> {
        let folder = collection.folder(&self.directory)?;
        let tags: Vec<_> = self.tags.iter().map(String::as_str).collect();
        let persons: Vec<_> = self.persons.iter().map(|person| person.id).collect();
        let mut search = Search {
            tags: &tags,
            name: &self.name,
            folder: &folder,
            persons: &persons,
            ..Search::default()
        };
        match &self.like {
            Some(Like::Picture(similar)) => search.similar = Some(*similar),
            Some(Like::Faces {
                vectors,
                strictness,
            }) => {
                search.faces = Some(LikeFaces {
                    vectors,
                    strictness: *strictness,
                });
            }
            None => {}
        }
        // Решта знайденого потрібна лише запиту, а місця займає багато.
        let found = collection.search(&search)?.into_iter();
        let paths: Vec<_> = found.map(|element| element.path).collect();
        let mut shown = OnDisk::new(collection, &self.directory);
        for paths in paths.chunks(CHECKED_AT_ONCE) {
            if finding.cancel.is_cancelled() {
                break;
            }
            let paths: Vec<_> = paths.iter().map(String::as_str).collect();
            finding.add(shown.entries(&paths).into_iter().flatten().collect());
        }
        Ok(())
    }
}

fn duplicates(
    collection: &Collection,
    directory: &str,
    options: Options,
    finding: &Finding,
) -> Result<String, String> {
    let found = collection
        .duplicates(directory, options, &finding.cancel, &|done| {
            finding.progress.report(Some(done), "");
        })
        .map_err(|error| error.to_string())?;
    // Решта — читання диска, і скільки його лишилося, видно зі знайденого.
    finding.progress.report(None, "");

    let mut shown = OnDisk::new(collection, directory);
    for groups in found.groups.chunks(GROUPS_AT_ONCE) {
        if finding.cancel.is_cancelled() {
            break;
        }
        let elements = groups.iter().flatten();
        let paths: Vec<_> = elements.map(|element| element.path.as_str()).collect();
        let mut entries = shown.entries(&paths).into_iter();
        let mut there = Vec::with_capacity(paths.len());
        for group in groups {
            let group: Vec<_> = entries.by_ref().take(group.len()).flatten().collect();
            // Решту групи вже могли видалити, а один файл сам собі не дублікат.
            if group.len() > 1 {
                there.extend(group);
            }
        }
        finding.add(there);
    }
    Ok(duplicates_summary(&found, options))
}

fn duplicates_summary(found: &Duplicates, options: Options) -> String {
    let mut text = if found.is_truncated {
        let limit = grouped(options.max_rows as u64);
        // Нижче нуля відстань не зменшити.
        let advice = if options.max_distance > 0 {
            ": lower the max distance"
        } else {
            ""
        };
        format!("Stopped at {limit} files{advice}")
    } else {
        FINISHED.to_owned()
    };
    if found.without_p_hash > 0 {
        let skipped = grouped(found.without_p_hash as u64);
        let _ = write!(
            text,
            ", {skipped} images and videos without hash were skipped"
        );
    }
    text
}

/// Показує знайдене в індексі так, як воно лежить на диску. Запис міг застаріти, тож чого там
/// немає, того й не показує.
struct OnDisk<'a> {
    collection: &'a Collection,
    view: LinkView,
    /// Теку, у якій лежить багато файлів, вони тримають одну на всіх.
    directories: HashMap<String, Arc<str>>,
}

impl<'a> OnDisk<'a> {
    fn new(collection: &'a Collection, directory: &str) -> Self {
        Self {
            collection,
            view: collection.place().link_view(directory),
            directories: HashMap::new(),
        }
    }

    /// На кожен шлях з індексу — файл або `None`.
    fn entries(&mut self, paths: &[&str]) -> Vec<Option<Entry>> {
        let place = self.collection.place();
        let shown: Vec<_> = paths
            .par_iter()
            .map(|path| self.view.show(&place.absolute(path)))
            .collect();
        let places: Vec<_> = shown
            .iter()
            .map(|shown| {
                let directory = path::parent(shown);
                if !self.directories.contains_key(directory) {
                    self.directories
                        .insert(directory.to_owned(), directory.into());
                }
                (
                    Arc::clone(&self.directories[directory]),
                    path::file_name(shown),
                )
            })
            .collect();
        places
            .par_iter()
            .map(|(directory, name)| Entry::inside(directory, name))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use cv_collection::duplicates::Grouping;

    use super::*;

    #[test]
    fn a_query_is_told_in_words() {
        let person = |id, name: Option<&str>| Person {
            id,
            name: name.map(ToOwned::to_owned),
        };
        let mut query = Query::default();
        assert_eq!(query.title(), "Search");
        query.name = "cat".to_owned();
        query.tags = vec!["sea".to_owned(), "2024".to_owned()];
        query.persons = vec![person(3, Some("Ann")), person(4, None)];
        query.like = Some(Like::Picture(Similar {
            p_hash: 1,
            max_distance: 2,
        }));
        assert_eq!(query.title(), "\"cat\" #sea #2024 @Ann @Unnamed [image]");
    }

    #[test]
    fn only_names_can_be_searched_without_a_collection() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("cat.txt"), "").unwrap();
        let mut query = Query {
            directory: folder.path().to_str().unwrap().to_owned(),
            ..Query::default()
        };
        assert_eq!(found_without_collection(&query), ["cat.txt"]);
        query.tags = vec!["sea".to_owned()];
        assert_eq!(found_without_collection(&query), [""; 0]);
    }

    fn found_without_collection(query: &Query) -> Vec<String> {
        let (sender, found) = std::sync::mpsc::channel();
        let finding = Finding {
            found: sender,
            progress: Arc::default(),
            cancel: Arc::default(),
        };
        let filter = Filter {
            with_hidden: false,
            excluded: None,
        };
        query.run(None, &filter, &finding).unwrap();
        drop(finding);
        let entries = found.iter().flatten();
        entries.map(|entry| entry.name().to_owned()).collect()
    }

    #[test]
    fn the_end_of_a_duplicate_search_tells_what_is_missing() {
        let summary = |is_truncated, max_distance, without_p_hash| {
            duplicates_summary(
                &Duplicates {
                    groups: Vec::new(),
                    without_p_hash,
                    is_truncated,
                },
                Options {
                    max_distance,
                    grouping: Grouping::Exclusive,
                    max_rows: 100_000,
                },
            )
        };
        assert_eq!(summary(false, 4, 0), "Searching finished");
        assert_eq!(
            summary(true, 4, 0),
            "Stopped at 100,000 files: lower the max distance"
        );
        assert_eq!(
            summary(true, 0, 1234),
            "Stopped at 100,000 files, 1,234 images and videos without hash were skipped"
        );
    }
}
