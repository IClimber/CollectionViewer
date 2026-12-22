//! Пошук файлів у своєму потоці: в індексі відкритої колекції або просто на диску.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use cv_collection::collection::Collection;
use cv_collection::search::Search;
use cv_core::cancel::Cancel;
use cv_core::path;
use rayon::prelude::*;

use super::listing::Filter;
use super::{Entry, walk};

/// По скільки знайдених в індексі перевіряється на диску.
const CHECKED_AT_ONCE: usize = 5000;

/// Куди пошук віддає знайдене і звідки знає, що пора спинитися.
#[derive(Debug, Clone)]
pub struct Finding {
    /// Знайдене — частинами, у тому порядку, у якому його показати.
    pub found: Sender<Vec<Entry>>,
    /// Просять спинитися.
    pub cancel: Arc<Cancel>,
}

impl Finding {
    fn add(&self, entries: Vec<Entry>) {
        // Коли слухати вже нікому, пошук спиняє `cancel`.
        let _ = self.found.send(entries);
    }
}

/// Шукає в теці та її підтеках усе, у назві чого є `name`.
///
/// # Errors
///
/// Не прочитався індекс колекції.
pub fn by_name(
    collection: Option<&Collection>,
    directory: &str,
    name: &str,
    filter: &Filter,
    finding: &Finding,
) -> Result<(), String> {
    match collection {
        Some(collection) if collection.place().indexes_contents_of(directory) => {
            let search = Search {
                name,
                ..Search::default()
            };
            in_index(collection, directory, &search, finding)
        }
        // Поза колекцією індексу немає, як і в теці-посиланні, що веде за її межі.
        _ => {
            walk::search(directory, name, filter, &finding.cancel, &mut |entries| {
                finding.add(entries);
            });
            Ok(())
        }
    }
}

/// Шукає в індексі колекції серед того, що лежить у теці `directory`. Запис міг застаріти, тож
/// показується лише те, що є на диску.
fn in_index(
    collection: &Collection,
    directory: &str,
    search: &Search<'_>,
    finding: &Finding,
) -> Result<(), String> {
    let place = collection.place();
    let folder = place.relative(&place.real_path(directory));
    let search = Search {
        folder: &folder.unwrap_or_default(),
        ..*search
    };
    let elements = collection
        .search(&search)
        .map_err(|error| error.to_string())?;
    let view = place.link_view(directory);
    // Теку, у якій лежить багато файлів, вони тримають одну на всіх.
    let mut directories: HashMap<String, Arc<str>> = HashMap::new();
    for elements in elements.chunks(CHECKED_AT_ONCE) {
        if finding.cancel.is_cancelled() {
            break;
        }
        let places: Vec<_> = elements
            .iter()
            .map(|element| {
                let shown = view.show(&place.absolute(&element.path));
                let (directory, name) = (path::parent(&shown), path::file_name(&shown));
                if !directories.contains_key(directory) {
                    directories.insert(directory.to_owned(), directory.into());
                }
                (Arc::clone(&directories[directory]), name.to_owned())
            })
            .collect();
        finding.add(
            places
                .par_iter()
                .filter_map(|(directory, name)| Entry::inside(directory, name))
                .collect(),
        );
    }
    Ok(())
}
