//! Відкрита колекція: життя від побудови до закриття, кеш, посилання, звірка з диском.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use cv_collection::error::Error;
use cv_collection::host::Host;
use cv_collection::operation::{Operation, Outcome};
use cv_collection::search::{Search, Similar};
use cv_collection::verify::index_problems;
use cv_core::cancel::Cancel;

use common::app::{App, open, step};

const DATABASE: &str = ".collection/collection.db";

#[test]
fn a_new_collection_is_indexed_and_the_next_opening_reads_the_same() {
    let app = App::of(&["a {#Trip}.jpg", "d/sub/b.txt"]);
    app.assert_matches_disk();
    for directory in ["thubmnails", "faces", "temp"] {
        assert!(app.has(&format!(".collection/{directory}")));
    }
    let id = app.element("d/sub/b.txt").id;
    app.host.close().unwrap();

    fs::write(app.path(".collection/temp/left"), "x").unwrap();
    app.open();
    assert_eq!(app.element("d/sub/b.txt").id, id);
    assert!(!app.has(".collection/temp/left"));
}

#[test]
fn a_cancelled_build_leaves_no_database_and_the_next_opening_builds_it() {
    let app = App::closed(&[]);
    for index in 0..600 {
        app.write(&format!("{index}.txt"));
    }
    let cancel = Cancel::new();
    let result = app
        .host
        .open(&app.path(""), false, &cancel, &mut |_| cancel.cancel());
    assert!(matches!(result, Err(Error::Cancelled)));
    assert!(app.host.collection().is_none());
    let left: Vec<_> = fs::read_dir(app.path(".collection"))
        .unwrap()
        .filter_map(|entry| entry.unwrap().file_name().into_string().ok())
        .filter(|name| name.starts_with("collection.db"))
        .collect();
    assert_eq!(left, [""; 0]);

    // Лишки побудови, яку обірвала сама програма, і журнал бази, яку видалили.
    app.write(".collection/collection.db.building");
    app.write(".collection/collection.db-journal");
    app.open();
    app.assert_matches_disk();
    assert!(!app.has(".collection/collection.db.building"));
}

#[test]
fn a_folder_that_does_not_exist_is_an_error_and_is_not_created() {
    let app = App::closed(&[]);
    let result = open(&app.host, &app.path("missing"));
    assert!(matches!(result, Err(Error::UnreadableRoot)));
    assert!(!app.has("missing"));
}

#[test]
fn only_one_collection_is_open_at_a_time() {
    let app = App::of(&["a.jpg", "b/c.jpg"]);
    let same = open(&app.host, &format!("{}/b/..", app.path(""))).unwrap();
    assert!(Arc::ptr_eq(&same, &app.collection()));
    assert!(matches!(
        open(&app.host, &app.path("b")),
        Err(Error::AnotherOpen)
    ));

    app.host.close().unwrap();
    app.host.close().unwrap();
    assert!(app.host.collection().is_none());
    assert!(matches!(
        same.search(&Search::default()),
        Err(Error::Closed)
    ));
    assert!(matches!(same.used_tags(), Err(Error::Closed)));
    let synced = app.host.sync(&app.path(""), &Cancel::new(), &mut |_| ());
    assert!(matches!(synced, Err(Error::Closed)));
    open(&app.host, &app.path("b")).unwrap();
}

#[test]
fn a_database_of_a_newer_version_does_not_open() {
    let app = App::of(&["a.jpg"]);
    app.host.close().unwrap();
    app.database()
        .pragma_update(None, "user_version", 5)
        .unwrap();
    assert!(matches!(
        open(&app.host, &app.path("")),
        Err(Error::NewerVersion(5))
    ));
    assert!(app.host.collection().is_none());
}

#[test]
fn a_path_is_in_the_collection_only_below_its_root_and_outside_the_service_folder() {
    let app = App::of(&[]);
    let collection = app.collection();
    let place = collection.place();
    assert_eq!(place.relative(&app.path("")).as_deref(), Some(""));
    assert_eq!(
        place.relative(&app.path("a/x {#t}.jpg/")).as_deref(),
        Some("a/x {#t}.jpg")
    );
    for outside in [
        format!("{}-other", app.path("")),
        "/".to_owned(),
        app.path(".collection"),
        app.path(".collection/thubmnails/x.jpg"),
    ] {
        assert_eq!(place.relative(&outside), None, "{outside}");
        assert_eq!(collection.thumbnail(&outside), None);
    }
    assert!(place.relative(&app.path(".collection-other")).is_some());
    assert_eq!(collection.thumbnail(&app.path("")), None);
    assert_eq!(
        collection.avatar(12_345),
        Path::new(&app.path(".collection/faces/0012/12345.jpg"))
    );
}

// ---- Мініатюри, p_hash, аватарки ----

#[test]
fn thumbnails_follow_their_files() {
    let app = App::of(&["d/a.jpg", "d/b.jpg"]);
    app.commit("d/a.jpg", "a", 1);
    app.commit("d/b.jpg", "b", 2);

    app.rename("d/a.jpg", "a2.jpg").unwrap();
    assert_eq!(app.thumbnail("d/a.jpg"), None);
    assert_eq!(app.thumbnail("a2.jpg").as_deref(), Some("a"));

    app.copy("d", "copy");
    assert_eq!(app.thumbnail("copy/b.jpg").as_deref(), Some("b"));
    app.rename("copy", "moved").unwrap();
    assert_eq!(app.thumbnail("moved/b.jpg").as_deref(), Some("b"));
    assert!(!app.thumbnail_path("copy").exists());

    app.delete("d").unwrap();
    assert!(!app.thumbnail_path("d").exists());

    // Новий файл на місці старого не дістає чужої мініатюри, навіть якщо запису вже не було.
    let stale = app.thumbnail_path("n.jpg");
    fs::write(&stale, "stale").unwrap();
    app.create("n.jpg");
    assert!(!stale.exists());

    // Звірка з диском прибирає мініатюри зниклого.
    fs::remove_dir_all(app.path("moved")).unwrap();
    app.host
        .sync(&app.path(""), &Cancel::new(), &mut |_| ())
        .unwrap();
    assert!(!app.thumbnail_path("moved").exists());
    app.assert_matches_disk();
}

#[test]
fn a_copy_and_a_move_keep_the_p_hash_and_a_new_file_does_not() {
    let app = App::of(&["d/a.jpg", "d/sub/b.png", "c.jpg"]);
    app.commit("d/a.jpg", "a", 11);
    app.commit("d/sub/b.png", "b", 22);
    app.commit("c.jpg", "c", 33);

    // Хеші ще чекають на запис: зміна записує їх перед собою.
    app.copy("c.jpg", "c - Copy.jpg");
    app.copy("d", "d2");
    assert_eq!(app.element("c - Copy.jpg").p_hash, Some(33));
    assert_eq!(app.element("d2/a.jpg").p_hash, Some(11));
    assert_eq!(app.element("d2/sub/b.png").p_hash, Some(22));
    assert_eq!(app.element("d2").p_hash, None);

    app.rename("d/a.jpg", "d/a {#tag}.jpg").unwrap();
    app.rename("d", "moved").unwrap();
    assert_eq!(app.element("moved/a {#tag}.jpg").p_hash, Some(11));
    assert_eq!(app.element("moved/sub/b.png").p_hash, Some(22));

    app.create("c.jpg");
    assert_eq!(app.element("c.jpg").p_hash, None);
    app.assert_matches_disk();
}

#[test]
fn what_was_computed_is_kept_only_for_the_same_file() {
    let app = App::of(&["a.jpg", "b.jpg", "c.jpg"]);
    app.commit("a.jpg", "a", 1);
    app.collection().flush_scan_results();
    assert_eq!(app.thumbnail("a.jpg").as_deref(), Some("a"));
    assert_eq!(app.element("a.jpg").p_hash, Some(1));

    // Файл перейменували, доки рахували.
    let stamp = app.stamp("b.jpg");
    app.rename("b.jpg", "b {#tag}.jpg").unwrap();
    assert!(!app.commit_as("b.jpg", stamp, "b", 2));
    assert_eq!(app.thumbnail("b.jpg"), None);

    // Його назву зайняв інший.
    let stamp = app.stamp("c.jpg");
    app.delete("c.jpg").unwrap();
    app.run(app.created("c.jpg"), || {
        Ok(fs::write(app.path("c.jpg"), "another file")?)
    })
    .unwrap();
    assert!(!app.commit_as("c.jpg", stamp, "c", 3));
    app.collection().flush_scan_results();
    assert_eq!(app.thumbnail("c.jpg"), None);
    assert_eq!(app.element("c.jpg").p_hash, None);
}

#[test]
fn a_computed_p_hash_is_written_by_itself_before_a_search_and_on_closing() {
    let app = App::of(&["a.jpg", "b.jpg", "c.jpg"]);
    app.commit("a.jpg", "a", 1);
    assert_eq!(app.element("a.jpg").p_hash, None);
    for _ in 0..100 {
        if app.element("a.jpg").p_hash.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(app.element("a.jpg").p_hash, Some(1));

    app.commit("b.jpg", "b", 2);
    let similar = Search {
        similar: Some(Similar {
            p_hash: 2,
            max_distance: 0,
        }),
        ..Search::default()
    };
    let found = app.collection().search(&similar).unwrap();
    assert_eq!(found[0].path, "b.jpg");

    app.commit("c.jpg", "c", 3);
    app.host.close().unwrap();
    assert_eq!(app.element("c.jpg").p_hash, Some(3));
}

#[test]
fn avatars_follow_the_faces() {
    let app = App::of(&["a.jpg"]);
    app.database()
        .execute_batch(
            "INSERT INTO faces (id, element_id, x, y, width, height, landmarks, score, size, vector)
             SELECT 7, id, 0, 0, 1, 1, x'', 1, 100, x'' FROM elements WHERE full_path = 'a.jpg'",
        )
        .unwrap();
    let collection = app.collection();
    fs::create_dir_all(collection.avatar(7).parent().unwrap()).unwrap();
    fs::write(collection.avatar(7), "avatar").unwrap();

    app.copy("a.jpg", "b.jpg");
    assert_eq!(fs::read_to_string(collection.avatar(8)).unwrap(), "avatar");
    app.delete("a.jpg").unwrap();
    assert!(!collection.avatar(7).exists());
    assert!(collection.avatar(8).exists());
}

// ---- Посилання ----

/// `1/1.1` — справжня тека, `2/1.1` — посилання на неї.
fn with_link(files: &[&str]) -> App {
    let app = App::closed(&[]);
    for file in files {
        app.write(&format!("1/1.1/{file}"));
    }
    fs::create_dir(app.path("2")).unwrap();
    symlink(app.path("1/1.1"), app.path("2/1.1")).unwrap();
    app.open();
    app
}

#[test]
fn paths_through_links_lead_to_real_files_of_the_collection() {
    let app = with_link(&["a.jpg"]);
    symlink(app.path("1/1.1/a.jpg"), app.path("2/a.jpg")).unwrap();
    let outside = tempfile::tempdir().unwrap();
    let outside_path = outside.path().to_str().unwrap();
    symlink(outside.path(), app.path("2/out")).unwrap();
    symlink(app.path("1"), outside.path().join("in")).unwrap();

    let collection = app.collection();
    let place = collection.place();
    for path in [
        app.path("2/1.1/a.jpg"),
        app.path("2/a.jpg"),
        app.path("1/1.1/a.jpg"),
        format!("{outside_path}/in/1.1/a.jpg"),
    ] {
        assert_eq!(place.real_path(&path), app.path("1/1.1/a.jpg"));
    }
    assert_eq!(place.real_path(&app.path("2/1.1")), app.path("1/1.1"));
    // Ціль поза колекцією — шлях як є.
    for path in [app.path("2/out/b.jpg"), format!("{outside_path}/b.jpg")] {
        assert_eq!(place.real_path(&path), path);
    }

    for (directory, is_indexed) in [
        ("", true),
        ("1/1.1", true),
        ("2/1.1", true),
        ("2/out", false),
    ] {
        assert_eq!(
            place.indexes_contents_of(&app.path(directory)),
            is_indexed,
            "{directory}"
        );
    }
}

#[test]
fn a_collection_opened_through_a_link_knows_real_paths() {
    let app = App::closed(&["real/1/a.jpg"]);
    symlink(app.path("real"), app.path("link")).unwrap();
    let collection = open(&app.host, &app.path("link")).unwrap();
    for path in ["real/1/a.jpg", "link/1/a.jpg"] {
        assert_eq!(
            collection.place().real_path(&app.path(path)),
            app.path("link/1/a.jpg")
        );
    }
    // Крок за справжнім шляхом теж змінює колекцію.
    app.rename("real/1/a.jpg", "real/1/b.jpg").unwrap();
    assert!(
        collection
            .find(&app.path("link/1/b.jpg"))
            .unwrap()
            .is_some()
    );
}

#[test]
fn operations_through_a_folder_link_change_the_original() {
    let app = with_link(&["a.jpg", "b.jpg", "c.jpg"]);
    app.commit("1/1.1/a.jpg", "a", 1);

    app.rename("2/1.1/a.jpg", "2/1.1/a {#sea}.jpg").unwrap();
    assert_eq!(app.thumbnail("1/1.1/a {#sea}.jpg").as_deref(), Some("a"));
    assert_eq!(app.thumbnail("1/1.1/a.jpg"), None);
    app.delete("2/1.1/b.jpg").unwrap();
    app.create("2/1.1/new.jpg");
    app.copy("2/1.1/c.jpg", "2/1.1/c - Copy.jpg");
    app.rename("2/1.1/c.jpg", "2/c.jpg").unwrap();

    app.assert_matches_disk();
    assert_eq!(app.collection().used_tags().unwrap(), ["sea"]);
}

#[test]
fn a_copy_of_a_link_has_the_data_of_the_original() {
    let app = with_link(&["a.jpg"]);
    symlink(app.path("1/1.1/a.jpg"), app.path("2/a.jpg")).unwrap();
    app.commit("1/1.1/a.jpg", "a", 11);
    app.copy("2/1.1", "copy");
    app.copy("2/a.jpg", "a.jpg");
    for copy in ["copy/a.jpg", "a.jpg"] {
        assert_eq!(app.element(copy).p_hash, Some(11), "{copy}");
        assert_eq!(app.thumbnail(copy).as_deref(), Some("a"), "{copy}");
    }
}

#[test]
fn deleting_or_moving_a_link_keeps_the_original() {
    let app = with_link(&["a.jpg"]);
    app.commit("1/1.1/a.jpg", "a", 1);
    let before = app.paths();
    app.rename("2/1.1", "2/renamed").unwrap();
    assert_eq!(app.paths(), before);
    app.delete("2/renamed").unwrap();
    assert_eq!(app.paths(), before);
    assert_eq!(app.thumbnail("1/1.1/a.jpg").as_deref(), Some("a"));
}

#[test]
fn a_folder_link_is_synced_and_searched_as_the_original_and_shown_through_the_link() {
    let app = with_link(&["a {#sea}.jpg"]);
    app.write("other {#sea}.jpg");
    fs::remove_file(app.path("1/1.1/a {#sea}.jpg")).unwrap();
    app.write("1/1.1/b {#sea}.jpg");
    let link = app.path("2/1.1");
    app.host.sync(&link, &Cancel::new(), &mut |_| ()).unwrap();
    assert_eq!(app.paths(), ["1", "1/1.1", "1/1.1/b {#sea}.jpg", "2"]);

    let collection = app.collection();
    let place = collection.place();
    let folder = place.relative(&place.real_path(&link)).unwrap();
    let found = collection
        .search(&Search {
            tags: &["sea"],
            folder: &folder,
            ..Search::default()
        })
        .unwrap();
    let view = place.link_view(&link);
    assert_eq!(
        view.show(&place.absolute(&found[0].path)),
        app.path("2/1.1/b {#sea}.jpg")
    );
    assert_eq!(view.show(&app.path("1/1.1")), link);
    for other in ["1/1.1-x/a.jpg", "other.jpg"] {
        assert_eq!(view.show(&app.path(other)), app.path(other));
    }
    // Звичайна тека — шляхи як є.
    let plain = place.link_view(&app.path("1"));
    assert_eq!(
        plain.show(&app.path("1/1.1/b.jpg")),
        app.path("1/1.1/b.jpg")
    );
}

// ---- Зміни на диску ----

#[test]
fn moving_out_of_the_collection_deletes_and_moving_in_adds() {
    let app = App::of(&["in.txt"]);
    let outside = tempfile::tempdir().unwrap();
    let outside = outside.path().join("in.txt").to_str().unwrap().to_owned();
    // Повний шлях замінює собою корінь колекції.
    app.run(app.moved("in.txt", &outside), || {
        fs::copy(app.path("in.txt"), &outside)?;
        Ok(fs::remove_file(app.path("in.txt"))?)
    })
    .unwrap();
    assert_eq!(app.paths(), [""; 0]);

    app.run(app.moved(&outside, "back {#t}.txt"), || {
        fs::copy(&outside, app.path("back {#t}.txt"))?;
        Ok(())
    })
    .unwrap();
    app.assert_matches_disk();
}

#[test]
fn a_created_folder_is_indexed_with_everything_in_it_and_above_it() {
    let app = App::of(&[]);
    app.run(app.created("p/q"), || {
        app.write("p/q/r/s {#t}.txt");
        Ok(())
    })
    .unwrap();
    app.assert_matches_disk();
}

#[test]
fn many_created_files_reach_the_index_together() {
    let app = App::of(&["many/0.txt", "many/known {#t}/a.txt"]);
    let names: Vec<String> = (0..50)
        .map(|index| format!("many/{index}.txt"))
        .chain(["many/known {#t}".to_owned(), "many/folder".to_owned()])
        .collect();
    app.write("many/folder/b {#t}.txt");
    let steps = names.iter().map(|name| app.created(name)).collect();
    let mut operation = Operation::new(&app.host, steps);
    for (index, name) in names.iter().enumerate() {
        step(&mut operation, index, || {
            if !app.has(name) {
                app.write(name);
            }
        });
    }
    drop(operation);
    app.assert_matches_disk();
}

#[test]
fn hidden_files_are_indexed_only_when_asked() {
    let app = App::closed(&[".hidden/a.txt", "v/.dot", "v/plain.txt"]);
    let host = Host::new();
    let collection = host
        .open(&app.path(""), true, &Cancel::new(), &mut |_| ())
        .unwrap();
    let problems = index_problems(&app.database(), app.root.path(), true).unwrap();
    assert_eq!(problems, [""; 0]);

    // Перемикач діє одразу: перейменоване на приховане зникає з індексу.
    collection.set_with_hidden(false);
    Operation::run(
        &host,
        app.moved("v/plain.txt", "v/.plain.txt"),
        &mut |_| (),
        &Cancel::new(),
        |_| {
            fs::rename(app.path("v/plain.txt"), app.path("v/.plain.txt"))?;
            Ok::<_, Error>(Outcome::Done)
        },
    )
    .unwrap();
    assert_eq!(app.paths(), [".hidden", ".hidden/a.txt", "v", "v/.dot"]);
    host.sync(&app.path(""), &Cancel::new(), &mut |_| ())
        .unwrap();
    assert_eq!(app.paths(), ["v"]);
}

#[test]
fn a_sync_keeps_the_records_of_a_folder_it_cannot_read_and_names_it() {
    let app = App::of(&["locked/1.jpg", "open/2.jpg"]);
    app.write("open/3.jpg");
    app.set_mode("locked", 0o000);
    let result = app.host.sync(&app.path(""), &Cancel::new(), &mut |_| ());
    app.set_mode("locked", 0o755);
    assert_eq!(result.unwrap(), [app.path("locked")]);
    app.assert_matches_disk();

    let result = app.host.sync("/", &Cancel::new(), &mut |_| ());
    assert!(matches!(result, Err(Error::Outside(_))));
}

#[test]
fn a_cancelled_sync_changes_nothing() {
    let app = App::of(&["gone.txt"]);
    let before = app.paths();
    fs::remove_file(app.path("gone.txt")).unwrap();
    for index in 0..600 {
        app.write(&format!("{index}.txt"));
    }
    let cancel = Cancel::new();
    let result = app
        .host
        .sync(&app.path(""), &cancel, &mut |_| cancel.cancel());
    assert!(matches!(result, Err(Error::Cancelled)));
    assert_eq!(app.paths(), before);
}

#[test]
fn tags_marked_as_used_come_first() {
    let app = App::of(&["1 {#a #b}.txt", "2 {#a}.txt"]);
    let collection = app.collection();
    assert_eq!(collection.used_tags().unwrap(), ["a", "b"]);
    collection.mark_tags_used(&["B"]).unwrap();
    assert_eq!(collection.used_tags().unwrap(), ["b", "a"]);
    assert!(app.has(DATABASE));
}
