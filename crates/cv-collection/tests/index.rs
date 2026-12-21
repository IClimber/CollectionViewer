//! Індексатор: індекс — точна копія диска після побудови, звіряння й окремих змін.

#![allow(clippy::unwrap_used, missing_docs)]

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use cv_collection::database::{BulkDatabase, Database};
use cv_collection::element::{Element, ElementKind};
use cv_collection::index::{Disk, FaceChanges, IndexError, Indexer, Result, Step, Synced};
use cv_collection::search::Search;
use cv_collection::tags::{mark_tags_used, used_tags};
use cv_core::cancel::Cancel;
use cv_core::name::tags::{parse_tags, remove_tags};
use cv_core::path;
use tempfile::TempDir;

const FILE: ElementKind = ElementKind::File;
const DIRECTORY: ElementKind = ElementKind::Directory;

/// Тека на диску й індекс поруч із нею.
struct Collection {
    root: TempDir,
    _data: TempDir,
    database: Database,
    disk: Disk,
}

impl Collection {
    /// Будує індекс так само, як для нової колекції.
    fn open(root: TempDir, with_hidden: bool) -> Self {
        let data = tempfile::tempdir().unwrap();
        let path = data.path().join("collection.db");
        let disk = Disk::new(root.path(), with_hidden);

        let mut bulk = BulkDatabase::create(&path).unwrap();
        let mut indexer = Indexer::begin(bulk.connection(), &disk).unwrap();
        indexer.insert_all(&Cancel::new(), &mut |_| ()).unwrap();
        indexer.commit().unwrap();
        bulk.finish().unwrap();

        Self {
            root,
            database: Database::open(&path).unwrap(),
            _data: data,
            disk,
        }
    }

    fn of(files: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for file in files {
            write(root.path(), file);
        }
        Self::open(root, false)
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.root.path().join(relative)
    }

    fn write(&self, relative: &str) {
        write(self.root.path(), relative);
    }

    fn change<T>(&self, change: impl FnOnce(&mut Indexer<'_>) -> Result<T>) -> (T, FaceChanges) {
        let mut connection = self.database.lock();
        let mut indexer = Indexer::begin(&mut connection, &self.disk).unwrap();
        let result = change(&mut indexer).unwrap();
        (result, indexer.commit().unwrap())
    }

    fn sync(&self, directory: &str) -> Synced {
        self.change(|indexer| indexer.sync(directory, &Cancel::new(), &mut |_| ()))
            .0
    }

    fn execute(&self, sql: &str) {
        self.database.lock().execute_batch(sql).unwrap();
    }

    fn strings(&self, query: &str) -> Vec<String> {
        self.database
            .lock()
            .prepare(query)
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .map(rusqlite::Result::unwrap)
            .collect()
    }

    fn paths(&self) -> Vec<String> {
        self.strings("SELECT full_path FROM elements ORDER BY full_path")
    }

    fn element(&self, relative: &str) -> Element {
        Element::find(&self.database.lock(), relative)
            .unwrap()
            .unwrap_or_else(|| panic!("немає в індексі: {relative}"))
    }

    fn search(&self, search: Search<'_>) -> Vec<String> {
        let mut found: Vec<String> = search
            .run(&self.database.lock())
            .unwrap()
            .into_iter()
            .map(|element| element.path)
            .collect();
        found.sort();
        found
    }

    /// Ті самі шляхи й типи, батьки, назви без блоку тегів і теги, нічого зайвого, а індекс
    /// назв відповідає таблиці.
    fn assert_matches_disk(&self) {
        let mut on_disk = BTreeMap::new();
        list(self.root.path(), "", &mut on_disk);
        let elements = Search::default().run(&self.database.lock()).unwrap();
        let ids: BTreeMap<&str, i64> = elements
            .iter()
            .map(|element| (element.path.as_str(), element.id))
            .collect();
        assert_eq!(
            ids.keys().copied().collect::<Vec<_>>(),
            on_disk.keys().map(String::as_str).collect::<Vec<_>>()
        );

        for element in &elements {
            let file_name = path::file_name(&element.path);
            assert_eq!(element.kind, on_disk[&element.path], "{}", element.path);
            assert_eq!(element.name, remove_tags(file_name));
            assert_eq!(
                element.parent.as_ref(),
                ids.get(path::parent(&element.path)),
                "{}",
                element.path
            );
            let mut tags = parse_tags(file_name);
            tags.sort();
            assert_eq!(self.tags_of(element.id), tags, "{}", element.path);
        }

        assert_eq!(
            self.strings("SELECT 'зайвий' FROM elements_tags WHERE element_id NOT IN (SELECT id FROM elements)"),
            [""; 0]
        );
        // З rank = 1 звіряє індекс назв із таблицею й повертає помилку, якщо він розійшовся.
        self.execute("INSERT INTO elements_fts(elements_fts, rank) VALUES('integrity-check', 1)");
        assert_eq!(
            self.strings("SELECT name FROM sqlite_master WHERE name = 'elements_ai'"),
            ["elements_ai"]
        );
    }

    fn tags_of(&self, element: i64) -> Vec<String> {
        self.strings(&format!(
            "SELECT t.name FROM tags t JOIN elements_tags et ON et.tag_id = t.id
             WHERE et.element_id = {element} ORDER BY t.name"
        ))
    }
}

fn write(root: &Path, relative: &str) {
    let path = root.join(relative);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, "x").unwrap();
}

fn list(directory: &Path, relative: &str, into: &mut BTreeMap<String, ElementKind>) {
    for entry in fs::read_dir(directory).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        let relative = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if entry.file_type().unwrap().is_dir() {
            list(&entry.path(), &relative, into);
            into.insert(relative, DIRECTORY);
        } else {
            into.insert(relative, FILE);
        }
    }
}

/// Назви, що в порядку рядків стоять поруч з «a» і «a/»: пробіл, «!», «-», «.» менші за «/»,
/// а «0» — наступний після нього, тож зміна «a» має не зачепити жодної.
const TRICKY: [&str; 11] = [
    "a",
    "a b",
    "a!",
    "a-b",
    "a.b",
    "a0",
    "ab",
    "фото 2024",
    "x {#Trip}",
    "100%_done",
    "it's",
];

fn tricky_tree(root: &Path) {
    for directory in TRICKY {
        for file in [
            "f.jpg",
            "g {#Beach #2024 #beach}.jpg",
            "a",
            "sub/h.txt",
            "sub/a b/i.png",
        ] {
            write(root, &format!("{directory}/{file}"));
        }
    }
    write(root, "a.jpg");
    write(root, "a b.jpg");
}

fn tricky() -> Collection {
    let root = tempfile::tempdir().unwrap();
    tricky_tree(root.path());
    Collection::open(root, false)
}

#[test]
fn a_new_index_has_the_tree_with_its_tags_and_parents() {
    let collection = Collection::of(&["a/photo {#Beach #2024}.jpg", "a/b/doc.txt", "top.txt"]);
    assert_eq!(
        collection.paths(),
        [
            "a",
            "a/b",
            "a/b/doc.txt",
            "a/photo {#Beach #2024}.jpg",
            "top.txt"
        ]
    );
    let photo = collection.element("a/photo {#Beach #2024}.jpg");
    assert_eq!(photo.name, "photo.jpg");
    assert_eq!(collection.tags_of(photo.id), ["2024", "beach"]);
    collection.assert_matches_disk();
}

#[test]
fn a_tag_repeated_in_another_case_is_one_tag() {
    let collection = Collection::of(&["x {#a #A}.txt"]);
    let element = collection.element("x {#a #A}.txt");
    assert_eq!(collection.tags_of(element.id), ["a"]);
}

#[test]
fn building_reports_progress_and_can_be_stopped() {
    let root = tempfile::tempdir().unwrap();
    for index in 0..1200 {
        fs::write(root.path().join(format!("{index}.txt")), "x").unwrap();
    }
    let disk = Disk::new(root.path(), false);
    let mut bulk = BulkDatabase::create(&root.path().join("new.db")).unwrap();
    let mut indexer = Indexer::begin(bulk.connection(), &disk).unwrap();

    let cancel = Cancel::new();
    let mut reports = Vec::new();
    let result = indexer.insert_all(&cancel, &mut |count| {
        reports.push(count);
        if count == 1000 {
            cancel.cancel();
        }
    });
    assert!(matches!(result, Err(IndexError::Cancelled)));
    assert_eq!(reports, [500, 1000]);
}

#[test]
fn syncing_picks_up_what_changed_outside_the_program() {
    let collection = Collection::of(&["keep/a.txt", "gone/b.txt"]);
    fs::remove_dir_all(collection.path("gone")).unwrap();
    collection.write("keep/new {#t}.txt");
    collection.write("fresh/deep/c.txt");
    fs::remove_file(collection.path("keep/a.txt")).unwrap();
    fs::create_dir(collection.path("keep/a.txt")).unwrap();

    let mut synced = collection.sync("");
    synced.removed.sort();
    assert_eq!(synced.removed, ["gone", "keep/a.txt"]);
    assert_eq!(synced.unreadable, [""; 0]);
    collection.assert_matches_disk();
    // Друге звіряння вже нічого не знаходить.
    let ids = collection.strings("SELECT id || full_path FROM elements ORDER BY id");
    assert_eq!(collection.sync(""), Synced::default());
    assert_eq!(
        collection.strings("SELECT id || full_path FROM elements ORDER BY id"),
        ids
    );
}

#[test]
fn neighbours_with_similar_names_survive_every_change() {
    let collection = tricky();
    collection.assert_matches_disk();

    tricky_tree(&collection.path("new"));
    collection.write("a b/sub/added {#new}.jpg");
    fs::remove_dir_all(collection.path("a")).unwrap();
    fs::remove_file(collection.path("a0/a")).unwrap();
    collection.write("a0/a/inner.jpg"); // файл став текою
    fs::remove_dir_all(collection.path("ab/sub")).unwrap();
    collection.write("ab/sub"); // тека стала файлом
    collection.sync("");
    collection.assert_matches_disk();
    let named = |name| {
        collection.search(Search {
            name,
            ..Search::default()
        })
    };
    assert_eq!(named("inner"), ["a0/a/inner.jpg"]);
    assert_eq!(named("фото"), ["new/фото 2024", "фото 2024"]);

    // Звіряння однієї теки не чіпає сусідів.
    collection.write("a-b/outside.jpg");
    fs::remove_file(collection.path("a.b/f.jpg")).unwrap();
    collection.write("ab/inside.jpg");
    collection.sync("ab");
    let paths = collection.paths();
    assert!(paths.contains(&"ab/inside.jpg".to_owned()));
    assert!(!paths.contains(&"a-b/outside.jpg".to_owned()));
    assert!(paths.contains(&"a.b/f.jpg".to_owned()));
    collection.sync("");
    collection.assert_matches_disk();

    // Видалення тек і файлів разом.
    let deleted = ["a.b", "a0/f.jpg", "new/a", "x {#Trip}/sub"];
    for relative in deleted {
        let path = collection.path(relative);
        if path.is_dir() {
            fs::remove_dir_all(path).unwrap();
        } else {
            fs::remove_file(path).unwrap();
        }
    }
    collection.change(|indexer| indexer.delete(&deleted));
    collection.assert_matches_disk();

    // Перейменування теки й перенесення її вглиб.
    fs::rename(collection.path("a b"), collection.path("a-b/a {#moved}")).unwrap();
    let id = collection.element("a b").id;
    collection.change(|indexer| indexer.rename("a b", "a-b/a {#moved}", DIRECTORY));
    collection.assert_matches_disk();
    assert_eq!(collection.element("a-b/a {#moved}").id, id);
}

#[test]
fn a_moved_file_outlives_its_old_directory() {
    let collection = Collection::of(&["old/pic {#cat}.jpg", "new/other.jpg"]);
    let (from, to) = ("old/pic {#cat}.jpg", "new/pic {#cat}.jpg");
    fs::rename(collection.path(from), collection.path(to)).unwrap();
    collection.change(|indexer| indexer.rename(from, to, FILE));
    fs::remove_dir_all(collection.path("old")).unwrap();
    collection.change(|indexer| indexer.delete(&["old"]));
    collection.assert_matches_disk();
}

#[test]
fn a_file_moved_over_the_directory_it_was_in_is_indexed() {
    let collection = Collection::of(&["a/a {#t}"]);
    fs::rename(collection.path("a/a {#t}"), collection.path("b")).unwrap();
    fs::remove_dir(collection.path("a")).unwrap();
    fs::rename(collection.path("b"), collection.path("a")).unwrap();
    collection.change(|indexer| indexer.rename("a/a {#t}", "a", FILE));
    collection.assert_matches_disk();
}

#[test]
fn a_rename_without_an_old_record_indexes_the_new_place() {
    let collection = Collection::of(&["a.txt"]);
    collection.write("late/deep/b.txt");
    collection.change(|indexer| indexer.rename("unknown", "late/deep", DIRECTORY));
    collection.assert_matches_disk();
}

#[test]
fn a_rename_changes_tags_and_the_list_of_used_ones() {
    let collection = Collection::of(&["a {#old}.txt"]);
    fs::rename(
        collection.path("a {#old}.txt"),
        collection.path("a {#new}.txt"),
    )
    .unwrap();
    collection.change(|indexer| indexer.rename("a {#old}.txt", "a {#new}.txt", FILE));
    collection.assert_matches_disk();
    assert_eq!(used_tags(&collection.database.lock()).unwrap(), ["new"]);
}

#[test]
fn tags_go_by_last_use_then_by_count_then_by_name() {
    let collection = Collection::of(&[
        "a {#work #homework}.txt",
        "b {#work #zeta}.txt",
        "c {#work #zeta #work_1}.txt",
        "d {#workflow}.txt",
        "e {#alpha}.txt",
    ]);
    let connection = collection.database.lock();
    let used = || used_tags(&connection).unwrap();
    assert_eq!(
        used(),
        ["work", "zeta", "alpha", "homework", "work_1", "workflow"]
    );
    mark_tags_used(&connection, &["workflow"]).unwrap();
    mark_tags_used(&connection, &["work_1", "missing"]).unwrap();
    assert_eq!(
        used(),
        ["work_1", "workflow", "work", "zeta", "alpha", "homework"]
    );
    // Одразу ще раз, у ту саму мілісекунду: тег знову піднімається нагору.
    mark_tags_used(&connection, &["workflow"]).unwrap();
    assert_eq!(
        used(),
        ["workflow", "work_1", "work", "zeta", "alpha", "homework"]
    );
}

#[test]
fn links_and_the_service_directory_are_never_indexed_and_hidden_files_by_choice() {
    for with_hidden in [false, true] {
        let root = tempfile::tempdir().unwrap();
        for file in ["real/a.txt", ".collection/x.db", ".hidden", ".dir/b.txt"] {
            write(root.path(), file);
        }
        symlink(root.path().join("real"), root.path().join("link")).unwrap();
        symlink("nowhere", root.path().join("broken")).unwrap();
        let collection = Collection::open(root, with_hidden);
        let expected: &[&str] = if with_hidden {
            &[".dir", ".dir/b.txt", ".hidden", "real", "real/a.txt"]
        } else {
            &["real", "real/a.txt"]
        };
        assert_eq!(collection.paths(), expected);

        // Звіряння окремих шляхів тримається того самого правила.
        for relative in [
            "link",
            "link/a.txt",
            "broken",
            ".collection/x.db",
            ".dir/b.txt",
        ] {
            collection.change(|indexer| indexer.reconcile(relative, Step::Created));
        }
        assert_eq!(collection.paths(), expected);
        collection.sync("");
        assert_eq!(collection.paths(), expected);
    }
}

#[test]
fn an_unreadable_directory_keeps_its_records() {
    let collection = Collection::of(&["closed/a.txt", "closed/deep/b.txt", "empty/c.txt"]);
    fs::remove_file(collection.path("empty/c.txt")).unwrap();
    collection.sync("");
    let before = collection.paths();
    let set = |relative: &str, mode| {
        fs::set_permissions(collection.path(relative), PermissionsExt::from_mode(mode)).unwrap();
    };
    set("closed", 0o000);
    set("empty", 0o000);
    if fs::read_dir(collection.path("closed")).is_ok() {
        return; // від імені root прав немає
    }

    let whole = collection.sync("");
    let inside = collection.sync("closed/deep");
    let file = collection.change(|indexer| indexer.reconcile("closed/a.txt", Step::Whole));
    set("closed", 0o755);
    set("empty", 0o755);

    // Під порожньою текою втрачати нічого, тож про неї не сказано.
    assert_eq!(whole.unreadable, ["closed"]);
    assert_eq!(whole.removed, [""; 0]);
    assert_eq!(inside.unreadable, ["closed/deep"]);
    assert_eq!(file.0, Synced::default());
    assert_eq!(collection.paths(), before);
}

#[test]
fn a_missing_root_does_not_empty_the_index() {
    let collection = Collection::of(&["a/b.txt"]);
    let before = collection.paths();
    let aside = collection.root.path().with_extension("aside");
    fs::rename(collection.root.path(), &aside).unwrap();
    let whole = collection.sync("");
    let inside = collection.sync("a");
    let (file, _) = collection.change(|indexer| indexer.reconcile("a/b.txt", Step::Whole));
    fs::rename(&aside, collection.root.path()).unwrap();
    assert_eq!(whole.unreadable, [""]);
    assert_eq!(inside.unreadable, ["a"]);
    assert_eq!(file, Synced::default());
    assert_eq!(collection.paths(), before);
}

#[test]
fn a_root_that_disappears_during_a_sync_does_not_lose_records() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "inside/a.txt");
    for index in 0..600 {
        write(root.path(), &format!("{index}.txt"));
    }
    let collection = Collection::open(root, false);
    let before = collection.paths();
    let aside = collection.root.path().with_extension("aside");
    let (synced, _) = collection.change(|indexer| {
        indexer.sync("", &Cancel::new(), &mut |_| {
            fs::rename(collection.root.path(), &aside).unwrap();
        })
    });
    fs::rename(&aside, collection.root.path()).unwrap();
    assert_eq!(synced.unreadable, ["inside"]);
    assert_eq!(collection.paths(), before);
}

#[test]
fn an_unreadable_root_is_an_error_and_not_an_empty_collection() {
    let data = tempfile::tempdir().unwrap();
    let disk = Disk::new(data.path().join("missing"), false);
    let mut bulk = BulkDatabase::create(&data.path().join("new.db")).unwrap();
    let mut indexer = Indexer::begin(bulk.connection(), &disk).unwrap();
    let result = indexer.insert_all(&Cancel::new(), &mut |_| ());
    assert!(matches!(result, Err(IndexError::UnreadableRoot)));
}

#[test]
fn syncing_an_unchanged_directory_writes_nothing() {
    let collection = tricky();
    let written = || {
        let connection = collection.database.lock();
        let schema: i64 = connection.pragma_query_one(None, "schema_version").unwrap();
        (connection.total_changes(), schema)
    };
    let before = written();
    collection.sync("");
    collection.sync("a b");
    assert_eq!(written(), before);
}

#[test]
fn a_file_that_became_a_directory_is_replaced_by_its_own_sync() {
    let collection = Collection::of(&["turned"]);
    fs::remove_file(collection.path("turned")).unwrap();
    collection.write("turned/a.txt");
    assert_eq!(collection.sync("turned").removed, ["turned"]);
    collection.assert_matches_disk();
}

#[test]
fn a_change_that_is_not_committed_leaves_everything_as_it_was() {
    let collection = Collection::of(&["a {#t}.txt"]);
    collection.write("new/b {#fresh}.txt");
    {
        let mut connection = collection.database.lock();
        let mut indexer = Indexer::begin(&mut connection, &collection.disk).unwrap();
        indexer.add("new", DIRECTORY).unwrap();
        indexer.delete(&["a {#t}.txt"]).unwrap();
    }
    assert_eq!(collection.paths(), ["a {#t}.txt"]);
    assert_eq!(used_tags(&collection.database.lock()).unwrap(), ["t"]);
    fs::remove_dir_all(collection.path("new")).unwrap();
    collection.assert_matches_disk();
}

#[test]
fn one_path_is_reconciled_with_the_disk() {
    let collection = Collection::of(&["gone.txt", "same/a.txt", "turned"]);
    let reconcile = |relative: &str, step| {
        collection
            .change(|indexer| indexer.reconcile(relative, step))
            .0
            .removed
    };
    fs::remove_file(collection.path("gone.txt")).unwrap();
    assert_eq!(reconcile("gone.txt", Step::Whole), ["gone.txt"]);
    assert_eq!(reconcile("never.txt", Step::Whole), [""; 0]);

    collection.write("fresh/deep/b.txt");
    assert_eq!(reconcile("fresh", Step::Whole), [""; 0]);

    fs::remove_file(collection.path("turned")).unwrap();
    collection.write("turned/c.txt");
    assert_eq!(reconcile("turned", Step::Whole), ["turned"]);
    collection.assert_matches_disk();

    // Запис того самого типу лишається; вміст звіряється, лише якщо він міг змінитися.
    let id = collection.element("same").id;
    collection.write("same/new.txt");
    assert_eq!(reconcile("same", Step::Whole), [""; 0]);
    assert!(!collection.paths().contains(&"same/new.txt".to_owned()));
    assert_eq!(reconcile("same", Step::Partly), [""; 0]);
    collection.assert_matches_disk();
    assert_eq!(collection.element("same").id, id);

    // Щойно створене заміняє застарілий запис.
    assert_eq!(reconcile("same", Step::Created), ["same"]);
    collection.assert_matches_disk();
    assert_ne!(collection.element("same").id, id);
}

#[test]
fn names_that_are_not_utf8_do_not_break_the_index() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "good.txt");
    for name in [b"bad\xFF.txt", b"bad\xFE.txt"] {
        fs::write(root.path().join(OsStr::from_bytes(name)), "x").unwrap();
    }
    let collection = Collection::open(root, false);
    assert_eq!(collection.paths(), ["bad\u{FFFD}.txt", "good.txt"]);
    assert_eq!(collection.sync(""), Synced::default());
}

/// Обличчя 1 і 2 на `a/p.jpg` (люди 1 і 2), обличчя 3 на `q.jpg` (людина 2, чекає групування).
fn with_faces() -> Collection {
    let collection = Collection::of(&["a/p.jpg", "q.jpg"]);
    let photo = collection.element("a/p.jpg").id;
    let other = collection.element("q.jpg").id;
    let face = |id: i64, element: i64, person: i64| {
        format!(
            "INSERT INTO faces (id, element_id, x, y, width, height, landmarks, score, size,
                                vector, person_id, assigned_by)
             VALUES ({id}, {element}, 0.1, 0.2, 0.3, 0.4, x'00', 0.9, 50, x'{id:02}', {person}, 0);"
        )
    };
    collection.execute(&format!(
        "INSERT INTO persons (id, name) VALUES (1, 'One'), (2, 'Two');
         {} {} {}
         INSERT INTO face_rejections (face_id, person_id) VALUES (1, 2);
         INSERT INTO faces_to_group (face_id) VALUES (3);
         UPDATE elements SET p_hash = id * 10, faces_version = 7 WHERE type = 0;",
        face(1, photo, 1),
        face(2, photo, 2),
        face(3, other, 2)
    ));
    collection
}

#[test]
fn deleting_a_photo_takes_its_faces_and_people_left_without_any() {
    let collection = with_faces();
    let (_, mut faces) = collection.change(|indexer| indexer.delete(&["a"]));
    faces.deleted.sort_unstable();
    assert_eq!(
        faces,
        FaceChanges {
            deleted: vec![1, 2],
            ..FaceChanges::default()
        }
    );
    assert_eq!(collection.strings("SELECT name FROM persons"), ["Two"]);
}

#[test]
fn moving_says_whether_photos_with_faces_moved() {
    let collection = with_faces();
    collection.write("plain/x.txt");
    collection.change(|indexer| indexer.add("plain", DIRECTORY));
    for (from, to, kind, moved) in [
        ("plain", "plain 2", DIRECTORY, false),
        ("a", "b", DIRECTORY, true),
        ("q.jpg", "r.jpg", FILE, true),
    ] {
        let ((), faces) = collection.change(|indexer| indexer.rename(from, to, kind));
        assert_eq!(faces.moved, moved, "{from}");
        assert_eq!(faces.deleted, [0; 0]);
    }
}

#[test]
fn a_copy_gets_the_hashes_faces_and_decisions_of_the_original() {
    let collection = with_faces();
    fs::create_dir(collection.path("copy")).unwrap();
    fs::copy(collection.path("a/p.jpg"), collection.path("copy/p.jpg")).unwrap();
    fs::copy(collection.path("q.jpg"), collection.path("q 2.jpg")).unwrap();
    let ((), faces) = collection.change(|indexer| {
        indexer.add("copy", DIRECTORY)?;
        indexer.copy_media_data("a", "copy")?;
        indexer.add("q 2.jpg", FILE)?;
        indexer.copy_media_data("q.jpg", "q 2.jpg")
    });
    collection.assert_matches_disk();

    assert_eq!(faces.copied, [(1, 4), (2, 5), (3, 6)]);
    for (original, copy) in [("a/p.jpg", "copy/p.jpg"), ("q.jpg", "q 2.jpg")] {
        let (original, copy) = (collection.element(original), collection.element(copy));
        assert!(original.p_hash.is_some());
        assert_eq!(copy.p_hash, original.p_hash);
        assert_eq!(copy.faces_version, Some(7));
    }
    assert_eq!(
        collection.strings("SELECT hex(vector) || ' ' || person_id FROM faces ORDER BY id"),
        ["01 1", "02 2", "03 2", "01 1", "02 2", "03 2"]
    );
    assert_eq!(
        collection.strings("SELECT face_id || ' ' || person_id FROM face_rejections"),
        ["1 2", "4 2"]
    );
    assert_eq!(
        collection.strings("SELECT CAST(face_id AS TEXT) FROM faces_to_group ORDER BY seq"),
        ["3", "6"]
    );
}
