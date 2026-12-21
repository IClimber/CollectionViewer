//! Вибір вільної назви й перевірка введення.
//!
//! Тести працюють зі справжніми файлами у тимчасовій теці, тож перевіряється ще й
//! [`cv_core::fs::LocalEntryLookup`].

#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use cv_core::fs::LocalEntryLookup;
use cv_core::name::check::check_new_entry_name;
use cv_core::name::generate::{self, Entry};

#[test]
fn the_new_name_check_matches_the_expected_answers() {
    let reference = cv_fixtures::expected_json("name-check.json");
    let results = reference["results"].as_array().expect("масив");

    let root = tempfile::tempdir().expect("тимчасова тека");
    fs::write(root.path().join("taken.txt"), "").expect("файл");
    fs::create_dir(root.path().join("taken-dir")).expect("тека");

    for case in results {
        let name = case["name"].as_str().expect("назва");

        for (key, is_directory) in [("file", false), ("directory", true)] {
            let want_valid = case[key]["IsValid"].as_bool().expect("ознака");
            let want_message = case[key]["Message"].as_str();

            let got = check_new_entry_name(&LocalEntryLookup, root.path(), name, is_directory);
            assert_eq!(got.is_valid, want_valid, "{key}: {name:?}");
            assert_eq!(got.message.as_deref(), want_message, "{key}: {name:?}");
        }
    }
}

#[test]
fn choosing_a_free_name_matches_the_expected_answers() {
    let reference = cv_fixtures::expected_json("name-generator.json");
    let cases = reference.as_array().expect("масив");
    let root = tempfile::tempdir().expect("тимчасова тека");

    for (number, case) in cases.iter().enumerate() {
        let name = case["name"].as_str().expect("назва");
        let directory = root.path().join(number.to_string());
        fs::create_dir(&directory).expect("тека випадку");

        // Та сама послідовність, що в експортері: спершу назва вільна, потім зайнята сама
        // назва, потім ще й перший її варіант із номером.
        let free = generate::available_name(&LocalEntryLookup, &directory, name, false);
        fs::write(directory.join(name), "").expect("файл");
        let second = generate::available_name(&LocalEntryLookup, &directory, name, false);
        fs::write(directory.join(&second), "").expect("файл");
        let third = generate::available_name(&LocalEntryLookup, &directory, name, false);

        let keep_both =
            generate::keep_both_name(&LocalEntryLookup, &directory, name, false, &HashSet::new());
        let reserved: HashSet<String> = [keep_both.clone()].into_iter().collect();
        let keep_both_reserved =
            generate::keep_both_name(&LocalEntryLookup, &directory, name, false, &reserved);

        let copy = generate::copy_name(
            &LocalEntryLookup,
            &directory,
            Entry {
                directory: &directory,
                name,
                is_directory: false,
            },
        );

        for (key, got) in [
            ("free", &free),
            ("second", &second),
            ("third", &third),
            ("keepBoth", &keep_both),
            ("keepBothReserved", &keep_both_reserved),
            ("copy", &copy),
        ] {
            assert_eq!(
                got.as_str(),
                case[key].as_str().expect(key),
                "{key}: {name:?}"
            );
        }
    }
}

#[test]
fn renaming_a_group_by_pattern_matches_the_expected_answers() {
    let reference = cv_fixtures::expected_json("name-generator-pattern.json");
    let cases = reference.as_array().expect("масив");
    let root = tempfile::tempdir().expect("тимчасова тека");

    for (number, case) in cases.iter().enumerate() {
        let pattern = case["pattern"].as_str().expect("шаблон");
        let names = cv_fixtures::strings(&case["names"]);
        let expected = cv_fixtures::strings(&case["renamed"]);

        let directory = root.path().join(format!("pattern-{number}"));
        fs::create_dir(&directory).expect("тека випадку");
        for name in &names {
            fs::write(directory.join(name), "").expect("файл");
        }

        let entries: Vec<Entry<'_>> = names
            .iter()
            .map(|name| Entry {
                directory: directory.as_path(),
                name,
                is_directory: false,
            })
            .collect();

        let renamed = generate::available_names(&LocalEntryLookup, &entries, pattern)
            .expect("теги шаблону допустимі");
        assert_eq!(renamed, expected, "шаблон {pattern:?}");
    }
}

#[test]
fn a_broken_symbolic_link_does_not_take_the_name() {
    // Чи зайнято шлях, видно за ціллю посилання, а в битого її немає. Назва вважається
    // вільною, хоча створити на тому місці файл не вийде.
    let root = tempfile::tempdir().expect("тимчасова тека");
    let link = root.path().join("broken");
    std::os::unix::fs::symlink(root.path().join("nowhere"), &link).expect("посилання");

    let taken = generate::available_name(&LocalEntryLookup, root.path(), "broken", false);
    assert_eq!(taken, "broken");
    assert!(Path::new(&link).symlink_metadata().is_ok());
}

#[test]
fn a_link_to_a_directory_is_seen_as_a_directory() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    fs::create_dir(root.path().join("target")).expect("тека");
    std::os::unix::fs::symlink(root.path().join("target"), root.path().join("link"))
        .expect("посилання");

    let check = check_new_entry_name(&LocalEntryLookup, root.path(), "link", false);
    assert_eq!(
        check.message.as_deref(),
        Some("A folder with that name already exists.")
    );
}
