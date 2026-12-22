//! Пошук дає на готовій базі саме ті відповіді, що записані у `fixtures/expected`.

#![allow(clippy::unwrap_used, missing_docs)]

use cv_collection::database::Database;
use cv_collection::search::{Search, Similar};
use cv_collection::tags::used_tags;
use cv_fixtures::{copy_collection, expected_json, strings};
use tempfile::TempDir;

fn reference() -> (TempDir, Database) {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::open(&copy_collection(directory.path())).unwrap();
    (directory, database)
}

fn find(database: &Database, search: Search<'_>) -> Vec<String> {
    search
        .run(database.connection())
        .unwrap()
        .into_iter()
        .map(|element| element.path)
        .collect()
}

#[test]
fn tags_names_and_folders_find_what_is_expected() {
    let (_directory, database) = reference();
    let answers = expected_json("collection.json");
    for case in answers["searches"].as_array().unwrap() {
        let mut found = find(
            &database,
            Search {
                tags: &strings(&case["tags"]),
                name: case["text"].as_str().unwrap(),
                folder: case["parent"].as_str().unwrap_or_default(),
                ..Search::default()
            },
        );
        found.sort();
        let mut expected = strings(&case["found"]);
        expected.sort_unstable();
        assert_eq!(found, expected, "{case}");
    }
}

#[test]
fn similar_images_come_in_the_expected_order() {
    let (_directory, database) = reference();
    let answers = expected_json("collection.json");
    for case in answers["similar"].as_array().unwrap() {
        let p_hash = u64::from_str_radix(case["p_hash"].as_str().unwrap(), 16).unwrap();
        let similar = Similar {
            p_hash: p_hash.cast_signed(),
            max_distance: case["distance"].as_u64().unwrap().try_into().unwrap(),
        };
        let found = find(
            &database,
            Search {
                similar: Some(similar),
                ..Search::default()
            },
        );
        assert_eq!(found, strings(&case["found"]), "{case}");
    }
}

#[test]
fn used_tags_come_in_the_expected_order() {
    let (_directory, database) = reference();
    let answers = expected_json("collection.json");
    assert_eq!(
        used_tags(database.connection()).unwrap(),
        strings(&answers["tags"])
    );
}

#[test]
fn a_short_name_is_counted_in_characters() {
    let (_directory, database) = reference();
    database
        .connection()
        .execute_batch(
            "INSERT INTO elements (full_path, name, type) VALUES ('😀a.png', '😀a.png', 0)",
        )
        .unwrap();
    for name in ["😀a", "😀a.", "A.PNG"] {
        let search = Search {
            name,
            ..Search::default()
        };
        assert!(
            find(&database, search).contains(&"😀a.png".to_owned()),
            "{name}"
        );
    }
}
