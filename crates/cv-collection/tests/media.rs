//! Мініатюри, `p_hash` і дублікати у відкритій колекції.

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::sync::Mutex;

use cv_collection::database::Database;
use cv_collection::duplicates::{Duplicates, Grouping, Options, find};
use cv_collection::error::Error;
use cv_collection::media::{self, FindFaces, MediaFile, Sample};
use cv_core::cancel::Cancel;
use cv_fixtures::{copy_collection, expected_json, root, strings};

mod common;
use common::app::App;

const PHOTO: &str = "images/rgb-1024x640-40.jpg";
const OTHER_PHOTO: &str = "images/127x129.tif";
const VIDEO: &str = "videos/middle.mp4";
/// Троє людей.
const CREW: &str = "faces/apollo11-crew.jpg";

/// Колекція, у якій кожен із файлів `(назва, файл корпусу)` справжній.
fn collection_of(files: &[(&str, &str)]) -> App {
    let names: Vec<&str> = files.iter().map(|&(name, _)| name).collect();
    let app = App::closed(&names);
    for (name, corpus) in files {
        app.put(name, corpus);
    }
    app.open();
    app
}

fn p_hash_of(name: &str) -> i64 {
    let images = expected_json("images.json");
    let image = images
        .as_array()
        .unwrap()
        .iter()
        .find(|image| image["file"] == name.trim_start_matches("images/"))
        .unwrap();
    u64::from_str_radix(image["p_hash"].as_str().unwrap(), 16)
        .unwrap()
        .cast_signed()
}

fn scan(app: &App, directory: &str) {
    scan_with(app, directory, FindFaces::Nowhere);
}

fn scan_with(app: &App, directory: &str, find_faces: FindFaces) {
    let directory = app.path(directory);
    media::scan(
        &app.collection(),
        &directory,
        find_faces,
        &Cancel::new(),
        &|_, _| {},
    )
    .unwrap();
}

fn thumbnail(app: &App, relative: &str) -> Option<Vec<u8>> {
    media::thumbnail(Some(&app.collection()), &app.path(relative)).unwrap()
}

fn p_hash(app: &App, relative: &str) -> Option<i64> {
    app.element(relative).p_hash
}

fn sample(app: &App, relative: &str) -> Sample {
    media::sample(&app.collection(), &app.path(relative)).unwrap()
}

fn duplicates(app: &App, directory: &str, options: Options) -> Duplicates {
    let directory = app.path(directory);
    app.collection()
        .duplicates(&directory, options, &Cancel::new(), &|_| {})
        .unwrap()
}

fn paths(duplicates: &Duplicates) -> Vec<Vec<&str>> {
    let groups = duplicates.groups.iter();
    groups
        .map(|group| group.iter().map(|file| file.path.as_str()).collect())
        .collect()
}

// ---- Мініатюри ----

#[test]
fn a_shown_thumbnail_is_stored_with_its_p_hash() {
    let app = collection_of(&[("a.jpg", PHOTO)]);

    let shown = thumbnail(&app, "a.jpg").unwrap();

    assert_eq!(fs::read(app.thumbnail_path("a.jpg")).unwrap(), shown);
    app.collection().flush_scan_results();
    assert_eq!(app.element("a.jpg").p_hash, Some(p_hash_of(PHOTO)));
    // Тимчасових файлів не лишилося.
    let temporary = fs::read_dir(app.path(".collection/temp")).unwrap();
    assert_eq!(temporary.count(), 0);
}

#[test]
fn a_thumbnail_seen_through_a_link_belongs_to_the_real_file() {
    let app = App::closed(&["1/1.1/a.jpg", "2/x", "3/x"]);
    app.put("1/1.1/a.jpg", PHOTO);
    symlink(app.path("1/1.1"), app.path("2/1.1")).unwrap();
    symlink(app.path("1/1.1"), app.path("3/y")).unwrap();
    app.open();

    let created = thumbnail(&app, "2/1.1/a.jpg").unwrap();
    app.collection().flush_scan_results();
    assert!(app.element("1/1.1/a.jpg").p_hash.is_some());
    assert_eq!(
        fs::read(app.thumbnail_path("1/1.1/a.jpg")).unwrap(),
        created
    );

    // Друге посилання бере ту саму.
    fs::write(app.thumbnail_path("1/1.1/a.jpg"), "the same").unwrap();
    assert_eq!(thumbnail(&app, "3/y/a.jpg").unwrap(), b"the same");
    assert!(!app.has(".collection/thubmnails/2"));
    assert!(!app.has(".collection/thubmnails/3"));
}

#[test]
fn outside_the_collection_only_images_have_thumbnails() {
    let app = App::of(&["a.txt"]);
    let photo = root().join("corpora").join(PHOTO);
    let video = root().join("corpora").join(VIDEO);

    for collection in [None, Some(&app.collection())] {
        let photo = media::thumbnail(collection, photo.to_str().unwrap());
        assert!(photo.unwrap().is_some());
        for path in [video.to_str().unwrap(), "/a.txt"] {
            assert_eq!(media::thumbnail(collection, path).unwrap(), None);
        }
    }
}

// ---- Сканування ----

#[test]
fn a_scan_creates_only_what_is_missing() {
    let app = collection_of(&[
        ("m/new.jpg", PHOTO),
        ("m/with thumbnail.jpg", PHOTO),
        ("m/ready.jpg", PHOTO),
        ("m/sub/clip.mp4", VIDEO),
        ("other/a.jpg", PHOTO),
    ]);
    app.write("m/broken.jpg");
    app.create("m/notes.txt");
    app.commit("m/with thumbnail.jpg", "old", 1);
    app.commit("m/ready.jpg", "ready", 2);
    app.collection().flush_scan_results();
    app.database()
        .execute(
            "UPDATE elements SET p_hash = NULL WHERE full_path = 'm/with thumbnail.jpg'",
            [],
        )
        .unwrap();

    scan(&app, "m");

    assert_eq!(p_hash(&app, "m/new.jpg"), Some(p_hash_of(PHOTO)));
    assert!(app.has(".collection/thubmnails/m/new.jpg"));
    assert_eq!(p_hash(&app, "m/with thumbnail.jpg"), Some(p_hash_of(PHOTO)));
    assert_eq!(app.thumbnail("m/with thumbnail.jpg").unwrap(), "old");
    assert_eq!(p_hash(&app, "m/ready.jpg"), Some(2));
    assert_eq!(app.thumbnail("m/ready.jpg").unwrap(), "ready");
    assert!(p_hash(&app, "m/sub/clip.mp4").is_some());
    assert!(app.has(".collection/thubmnails/m/sub/clip.mp4"));
    assert_eq!(p_hash(&app, "other/a.jpg"), None);
}

#[test]
fn a_scan_looks_for_faces_only_where_asked() {
    let app = collection_of(&[
        ("new.jpg", CREW),
        ("ready.jpg", CREW),
        ("empty.jpg", PHOTO),
        ("clip.mp4", VIDEO),
    ]);
    app.write("broken.jpg");
    let scanned = || -> Vec<String> {
        app.strings("SELECT full_path FROM elements WHERE faces_version = 1 ORDER BY full_path")
    };
    let faces = |name: &str| {
        app.strings(&format!(
            "SELECT CAST(f.id AS TEXT) FROM faces f JOIN elements e ON e.id = f.element_id
             WHERE e.full_path = '{name}' ORDER BY f.id"
        ))
    };
    scan(&app, "");
    assert_eq!(scanned(), [""; 0]);

    // Мініатюри вже є, але обличчя ще не шукалися.
    scan_with(&app, "", FindFaces::WhereMissing);
    assert_eq!(scanned(), ["clip.mp4", "empty.jpg", "new.jpg", "ready.jpg"]);
    let found = faces("new.jpg");
    assert_eq!(found.len(), 3);
    assert_eq!(faces("empty.jpg"), [""; 0]);

    app.database().execute("DELETE FROM faces", []).unwrap();
    scan_with(&app, "", FindFaces::WhereMissing);
    assert_eq!(faces("new.jpg"), [""; 0]);
    scan_with(&app, "", FindFaces::Everywhere);
    let again = faces("new.jpg");
    assert_eq!(again.len(), 3);
    // Знайдені ще раз — ті самі.
    scan_with(&app, "", FindFaces::Everywhere);
    assert_eq!(faces("new.jpg"), again);

    // Файл без мініатюри отримує все за один раз.
    app.create("late.jpg");
    app.put("late.jpg", CREW);
    app.host
        .sync(&app.path(""), &Cancel::new(), &mut |_| ())
        .unwrap();
    scan_with(&app, "", FindFaces::WhereMissing);
    assert_eq!(faces("late.jpg").len(), 3);
    assert!(p_hash(&app, "late.jpg").is_some());
    assert!(app.has(".collection/thubmnails/late.jpg"));
}

#[test]
fn faces_are_found_in_a_single_file() {
    let app = collection_of(&[("photo.jpg", CREW), ("other.jpg", CREW)]);
    let (collection, photo) = (app.collection(), app.path("photo.jpg"));

    media::scan_file(&collection, &photo).unwrap();
    assert_eq!(collection.photo_faces(&photo).unwrap().len(), 3);
    assert!(collection.has_scanned_faces(&photo).unwrap());
    assert!(p_hash(&app, "photo.jpg").is_some());
    assert!(app.has(".collection/thubmnails/photo.jpg"));
    let other = app.path("other.jpg");
    assert!(!collection.has_scanned_faces(&other).unwrap());
}

#[test]
fn a_cancelled_scan_keeps_what_is_done() {
    let names: Vec<String> = (0..40).map(|number| format!("{number}.jpg")).collect();
    let files: Vec<(&str, &str)> = names.iter().map(|name| (name.as_str(), PHOTO)).collect();
    let app = collection_of(&files);

    let cancel = Cancel::new();
    let reports = Mutex::new(BTreeSet::new());
    let scanned = media::scan(
        &app.collection(),
        &app.path(""),
        FindFaces::Nowhere,
        &cancel,
        &|done, total| {
            assert_eq!(total, 40);
            reports.lock().unwrap().insert(done);
            cancel.cancel();
        },
    );

    assert!(matches!(scanned, Err(Error::Cancelled)));
    let done = app.strings("SELECT full_path FROM elements WHERE p_hash IS NOT NULL");
    assert_eq!(done.len(), reports.into_inner().unwrap().len());
    assert!(!done.is_empty() && done.len() < 40);
}

#[test]
fn media_files_are_taken_from_the_index_of_the_folder() {
    let app = App::of(&["m/a.jpg", "m/sub/b.MP4", "m/notes.txt", "other/c.png"]);
    app.commit("m/a.jpg", "a", 1);

    let files = app.collection().media_files(&app.path("m")).unwrap();
    let expected = [("m/a.jpg", true), ("m/sub/b.MP4", false)];
    assert_eq!(
        files,
        expected.map(|(relative, has_p_hash)| MediaFile {
            path: app.path(relative),
            has_p_hash,
            has_faces: false,
        })
    );
    let everywhere = app.collection().media_files(&app.path("")).unwrap();
    assert_eq!(everywhere.len(), 3);
    assert!(matches!(
        app.collection().media_files("/"),
        Err(Error::Outside(_))
    ));
}

#[test]
fn an_empty_thumbnail_left_by_a_power_loss_is_made_again() {
    let app = collection_of(&[
        ("shown.jpg", PHOTO),
        ("scanned.jpg", PHOTO),
        ("asked.jpg", PHOTO),
    ]);
    scan(&app, "");
    let expected = app.thumbnail_path("shown.jpg");
    let expected = fs::read(expected).unwrap();
    for name in ["shown.jpg", "scanned.jpg", "asked.jpg"] {
        fs::write(app.thumbnail_path(name), "").unwrap();
    }

    assert_eq!(thumbnail(&app, "shown.jpg").unwrap(), expected);
    assert_eq!(sample(&app, "asked.jpg").thumbnail, expected);
    scan(&app, "");
    for name in ["shown.jpg", "scanned.jpg", "asked.jpg"] {
        assert_eq!(fs::read(app.thumbnail_path(name)).unwrap(), expected);
    }
}

#[test]
fn a_folder_link_leading_outside_has_nothing_of_the_collection() {
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("a.jpg"), "x").unwrap();
    let app = App::closed(&["b.jpg"]);
    symlink(outside.path(), app.path("link")).unwrap();
    app.open();

    let link = app.path("link");
    assert_eq!(app.collection().media_files(&link).unwrap(), []);
    assert_eq!(duplicates(&app, "link", CLOSE).without_p_hash, 0);
    let unreadable = app.host.sync(&link, &Cancel::new(), &mut |_| ()).unwrap();
    assert_eq!(unreadable, [""; 0]);
    assert_eq!(app.paths(), ["b.jpg"]);
}

// ---- Зразок для пошуку ----

#[test]
fn the_sample_of_an_indexed_file_comes_from_the_collection() {
    let app = App::closed(&["1/a.jpg"]);
    symlink(app.path("1"), app.path("link")).unwrap();
    app.open();
    app.commit("1/a.jpg", "stored", 42);

    // Сам файл не прочитати, тож інакше зразка не було б.
    for path in ["1/a.jpg", "link/a.jpg"] {
        let sample = sample(&app, path);
        assert_eq!((sample.thumbnail, sample.p_hash), (b"stored".to_vec(), 42));
    }
}

#[test]
fn what_the_sample_lacks_is_created_in_the_collection() {
    let app = collection_of(&[
        ("new.jpg", PHOTO),
        ("hash only.jpg", PHOTO),
        ("clip.mp4", VIDEO),
    ]);
    app.commit("hash only.jpg", "gone", 33);
    fs::remove_file(app.thumbnail_path("hash only.jpg")).unwrap();

    for path in ["new.jpg", "hash only.jpg", "clip.mp4"] {
        let sample = sample(&app, path);
        assert_eq!(app.element(path).p_hash, Some(sample.p_hash), "{path}");
        assert_eq!(
            fs::read(app.thumbnail_path(path)).unwrap(),
            sample.thumbnail
        );
    }
    // Хеш, порахований разом із новою мініатюрою, замінює збережений.
    assert_eq!(app.element("hash only.jpg").p_hash, Some(p_hash_of(PHOTO)));
}

#[test]
fn the_sample_of_a_file_outside_the_index_changes_nothing() {
    let app = App::of(&["broken.jpg"]);
    app.put("unindexed.jpg", PHOTO);

    assert_eq!(sample(&app, "unindexed.jpg").p_hash, p_hash_of(PHOTO));
    assert!(!app.has(".collection/thubmnails/unindexed.jpg"));
    assert_eq!(app.paths(), ["broken.jpg"]);

    let other = root().join("corpora").join(OTHER_PHOTO);
    let outside = media::sample(&app.collection(), other.to_str().unwrap()).unwrap();
    assert_eq!(outside.p_hash, p_hash_of(OTHER_PHOTO));

    let broken = media::sample(&app.collection(), &app.path("broken.jpg"));
    assert!(matches!(broken, Err(Error::Media(_))));
    assert_eq!(app.element("broken.jpg").p_hash, None);
}

// ---- Дублікати ----

const CLOSE: Options = Options {
    max_distance: 4,
    grouping: Grouping::Exclusive,
    max_rows: 100,
};

/// За порядком появи: a схожий на b і c, b — на d, а d на a — ні; e — копія a в іншій теці.
fn with_duplicates() -> App {
    let app = App::of(&["m/sub/x", "m2/x"]);
    for (path, p_hash) in [
        ("m/a.jpg", 0),
        ("m/b.jpg", 0b0011),
        ("m/sub/c.jpg", 0b1100_0000_0000),
        ("m/d.jpg", 0b11_1111),
        ("m/far.jpg", -1),
        ("m2/e.jpg", 0),
    ] {
        app.create(path);
        app.commit(path, "", p_hash);
    }
    app
}

#[test]
fn duplicates_are_grouped_in_the_order_of_appearance_within_the_folder() {
    let app = with_duplicates();

    let exclusive = duplicates(&app, "m", CLOSE);
    assert_eq!(paths(&exclusive), [["m/a.jpg", "m/b.jpg", "m/sub/c.jpg"]]);
    let all_pairs = Options {
        grouping: Grouping::AllPairs,
        ..CLOSE
    };
    assert_eq!(
        paths(&duplicates(&app, "m", all_pairs)),
        [
            vec!["m/a.jpg", "m/b.jpg", "m/sub/c.jpg"],
            vec!["m/b.jpg", "m/d.jpg"]
        ]
    );
    // У всій колекції найсхожіша на a — копія з іншої теки.
    assert_eq!(
        paths(&duplicates(&app, "", CLOSE)),
        [["m/a.jpg", "m2/e.jpg", "m/b.jpg", "m/sub/c.jpg"]]
    );
}

#[test]
fn the_search_for_duplicates_stops_at_the_limit() {
    let app = with_duplicates();
    let two = Options {
        max_rows: 2,
        ..CLOSE
    };
    let found = duplicates(&app, "", two);
    assert!(found.is_truncated);
    assert_eq!(paths(&found), [["m/a.jpg", "m2/e.jpg"]]);
}

#[test]
fn media_without_p_hash_are_counted_in_the_folder() {
    let app = App::of(&[
        "m/a.jpg",
        "m/b.JPG",
        "m/c.mp4",
        "m/notes.txt",
        "other/d.png",
    ]);
    app.commit("m/a.jpg", "", 5);

    let found = duplicates(&app, "m", CLOSE);
    assert_eq!((found.groups.len(), found.without_p_hash), (0, 2));
    assert_eq!(duplicates(&app, "", CLOSE).without_p_hash, 3);
}

#[test]
fn duplicates_are_as_expected() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::open(&copy_collection(directory.path())).unwrap();
    let files: Vec<(String, i64)> = database
        .connection()
        .prepare("SELECT full_path, p_hash FROM elements WHERE p_hash IS NOT NULL ORDER BY id")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let hashes: Vec<u64> = files.iter().map(|file| file.1.cast_unsigned()).collect();

    for case in expected_json("collection.json")["duplicates"]
        .as_array()
        .unwrap()
    {
        let options = Options {
            max_distance: case["distance"].as_u64().unwrap().try_into().unwrap(),
            grouping: match case["grouping"].as_str().unwrap() {
                "AllPairs" => Grouping::AllPairs,
                _ => Grouping::Exclusive,
            },
            max_rows: case["limit"].as_u64().unwrap().try_into().unwrap(),
        };
        let found = find(&hashes, options, &Cancel::new(), &|_| {}).unwrap();
        let groups: Vec<Vec<&str>> = found
            .groups
            .iter()
            .map(|group| {
                group
                    .iter()
                    .map(|&file| files[file as usize].0.as_str())
                    .collect()
            })
            .collect();
        let expected = case["groups"].as_array().unwrap();
        assert_eq!(groups, expected.iter().map(strings).collect::<Vec<_>>());
        assert_eq!(found.is_truncated, case["truncated"].as_bool().unwrap());
    }
}
