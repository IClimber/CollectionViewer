//! Пошук за назвою просто на диску: поза колекцією індексу немає.

use std::collections::{HashSet, VecDeque};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use cv_core::cancel::Cancel;

use super::Entry;
use super::listing::{self, Filter};

/// Знаходить усе в теці та її підтеках, у назві чого є `text` (регістр не важить): спершу те,
/// що ближче. Знайдене віддається частинами. Теки, які не читаються, пропускаються.
pub fn search(
    directory: &str,
    text: &str,
    filter: &Filter,
    cancel: &Cancel,
    found: &mut dyn FnMut(Vec<Entry>),
) {
    let text = text.to_lowercase();
    let mut seen = HashSet::new();
    let mut directories = VecDeque::from([directory.to_owned()]);
    while let Some(directory) = directories.pop_front() {
        // Посилання на теку над собою водило б по колу.
        let is_new = Path::new(&directory)
            .metadata()
            .is_ok_and(|data| seen.insert((data.dev(), data.ino())));
        if !is_new {
            continue;
        }
        let entries = match listing::read(&directory, filter, cancel) {
            Ok(entries) => entries,
            Err(listing::Error::Cancelled) => return,
            Err(error) => {
                log::warn!("Skipped while searching: {error}");
                continue;
            }
        };
        directories.extend(
            entries
                .iter()
                .filter(|entry| entry.is_directory())
                .map(Entry::path),
        );
        let matching: Vec<_> = entries
            .into_iter()
            .filter(|entry| entry.name().to_lowercase().contains(&text))
            .collect();
        if !matching.is_empty() {
            found(matching);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn found(directory: &Path, text: &str, filter: &Filter) -> Vec<String> {
        let mut names = Vec::new();
        search(
            directory.to_str().unwrap(),
            text,
            filter,
            &Cancel::new(),
            &mut |entries| names.extend(entries.iter().map(|entry| entry.name().to_owned())),
        );
        names
    }

    #[test]
    fn names_are_found_at_any_depth_the_nearest_first() {
        let folder = tempfile::tempdir().unwrap();
        let deep = folder.path().join("a photo/b");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::write(deep.join("PHOTO 2.jpg"), "").unwrap();
        std::fs::write(deep.join("other.jpg"), "").unwrap();
        std::fs::write(deep.join(".photo hidden"), "").unwrap();

        assert_eq!(
            found(folder.path(), "Photo", &Filter::default()),
            ["a photo", "PHOTO 2.jpg"]
        );
    }

    #[test]
    fn links_are_followed_once() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("photo.jpg"), "").unwrap();
        for (target, name) in [
            (outside.path(), "outside"),
            (outside.path(), "outside again"),
            (folder.path(), "round"),
        ] {
            std::os::unix::fs::symlink(target, folder.path().join(name)).unwrap();
        }
        assert_eq!(
            found(folder.path(), "photo", &Filter::default()),
            ["photo.jpg"]
        );
    }
}
