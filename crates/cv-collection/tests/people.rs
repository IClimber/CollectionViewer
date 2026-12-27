//! Обличчя й люди в колекції.

#![allow(clippy::unwrap_used, missing_docs)]

use std::cell::Cell;
use std::fs;
use std::os::unix::fs::symlink;
use std::sync::Mutex;

use cv_collection::collection::Computed;
use cv_collection::element::Element;
use cv_collection::error::Error;
use cv_collection::media::{face_photo, face_sample};
use cv_collection::people::{
    AssignedPhotos, GroupingSettings, Person, PersonSuggestion, Regroup, Ungrouped,
};
use cv_collection::search::{LikeFaces, Search};
use cv_core::cancel::Cancel;
use cv_fixtures::faces::{Vector, face, like};
use cv_fixtures::random::Random;
use cv_media::faces::{Bounds, Face, FaceFinder, SCAN_VERSION};
use rusqlite::{Params, params};

mod common;
use common::app::App;

#[allow(clippy::large_types_passed_by_value)]
fn found(x: f32, vector: Vector, avatar: &str) -> Face {
    Face {
        bounds: Bounds {
            x,
            y: 0.2,
            width: 0.1,
            height: 0.15,
        },
        landmarks: [[0.0; 2]; 5],
        score: 0.9,
        size: 120,
        vector,
        avatar: avatar.into(),
    }
}

#[derive(Debug, PartialEq)]
struct Row {
    id: i64,
    person: Option<i64>,
    is_confirmed: bool,
    x: f32,
}

/// Дії, що повторюються в багатьох тестах.
trait People {
    /// Обличчя, ніби щойно знайдені у файлі.
    fn queue_faces(&self, relative: &str, faces: Vec<Face>);
    fn commit_faces(&self, relative: &str, faces: Vec<Face>);
    fn rows(&self, relative: &str) -> Vec<Row>;
    fn change(&self, query: &str, parameters: impl Params) -> i64;
    fn number(&self, query: &str, parameters: impl Params) -> i64;
    fn faces_version(&self, relative: &str) -> Option<i64>;
    fn avatar(&self, face: i64) -> Option<String>;
    fn sync(&self);
    /// Стільки фото, на кожному одне обличчя; повертає обличчя.
    fn photos(&self, prefix: &str, count: u64, vector: impl Fn(u64) -> Vector) -> Vec<i64>;
    fn group(&self);
    fn owner(&self, face: i64) -> Option<i64>;
    fn person(&self, face: i64) -> Person;
    fn name(&self, person: i64, name: &str);
    fn suggestions(&self, person: i64) -> Vec<PersonSuggestion>;
    fn stored(&self, person: i64) -> Vec<(i64, f64)>;
    fn assert_fresh(&self, person: i64);
}

impl People for App {
    fn queue_faces(&self, relative: &str, faces: Vec<Face>) {
        let computed = Computed {
            faces: Some(faces),
            ..Computed::default()
        };
        let path = self.path(relative);
        let commit = self
            .collection()
            .commit_media(&path, self.stamp(relative), computed);
        assert!(commit.unwrap());
    }

    fn commit_faces(&self, relative: &str, faces: Vec<Face>) {
        self.queue_faces(relative, faces);
        self.collection().flush_scan_results();
    }

    fn rows(&self, relative: &str) -> Vec<Row> {
        self.database()
            .prepare(
                "SELECT f.id, f.person_id, f.assigned_by, f.x FROM faces f
                 JOIN elements e ON e.id = f.element_id WHERE e.full_path = ? ORDER BY f.x",
            )
            .unwrap()
            .query_map([relative], |row| {
                Ok(Row {
                    id: row.get(0)?,
                    person: row.get(1)?,
                    is_confirmed: row.get(2)?,
                    x: row.get(3)?,
                })
            })
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    fn change(&self, query: &str, parameters: impl Params) -> i64 {
        let database = self.database();
        database.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        database.execute(query, parameters).unwrap();
        database.last_insert_rowid()
    }

    fn number(&self, query: &str, parameters: impl Params) -> i64 {
        self.database()
            .query_row(query, parameters, |row| row.get(0))
            .unwrap()
    }

    fn faces_version(&self, relative: &str) -> Option<i64> {
        self.element(relative).faces_version
    }

    fn avatar(&self, face: i64) -> Option<String> {
        fs::read_to_string(self.collection().avatar(face)).ok()
    }

    fn sync(&self) {
        self.host
            .sync(&self.path(""), &Cancel::new(), &mut |_| ())
            .unwrap();
    }

    fn photos(&self, prefix: &str, count: u64, vector: impl Fn(u64) -> Vector) -> Vec<i64> {
        let names: Vec<String> = (0..count).map(|n| format!("{prefix}{n}.jpg")).collect();
        for name in &names {
            self.write(name);
        }
        self.sync();
        for (name, number) in names.iter().zip(0..) {
            self.commit_faces(name, vec![found(0.1, vector(number), name)]);
        }
        names.iter().map(|name| self.rows(name)[0].id).collect()
    }

    fn group(&self) {
        self.collection()
            .group_faces(Regroup::All, &Cancel::new(), &|_| ())
            .unwrap();
    }

    fn owner(&self, face: i64) -> Option<i64> {
        self.database()
            .query_row("SELECT person_id FROM faces WHERE id = ?", [face], |row| {
                row.get(0)
            })
            .unwrap()
    }

    fn person(&self, face: i64) -> Person {
        let id = self.owner(face).unwrap();
        let mut persons = self.collection().persons().unwrap();
        persons.retain(|person| person.id == id);
        persons.pop().unwrap()
    }

    fn name(&self, person: i64, name: &str) {
        let same = self.collection().rename_person(person, name).unwrap();
        assert_eq!(same, None);
    }

    fn suggestions(&self, person: i64) -> Vec<PersonSuggestion> {
        self.collection().person_suggestions(person).unwrap()
    }

    fn stored(&self, person: i64) -> Vec<(i64, f64)> {
        self.database()
            .prepare(
                "SELECT face_id, similarity FROM face_suggestions
                 WHERE person_id = ? ORDER BY face_id",
            )
            .unwrap()
            .query_map([person], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect()
    }

    /// Пропозиції такі самі, як пораховані наново: саме так діє показ уже показаної людини.
    fn assert_fresh(&self, person: i64) {
        let stored = self.stored(person);
        self.collection()
            .set_persons_hidden(&[person], false)
            .unwrap();
        assert_eq!(self.stored(person), stored);
    }
}

/// Дія на першому звіті поступу, поки групування рахує.
fn group_while(app: &App, act: impl Fn() + Sync) {
    let is_done = Mutex::new(false);
    app.collection()
        .group_faces(Regroup::All, &Cancel::new(), &|_| {
            let mut is_done = is_done.lock().unwrap();
            if !*is_done {
                *is_done = true;
                act();
            }
        })
        .unwrap();
    assert!(is_done.into_inner().unwrap());
}

// ---- Обличчя файла ----

#[test]
fn found_faces_are_stored_with_avatars_and_the_scan_version() {
    let app = App::of(&["a.jpg", "empty.jpg", "unscanned.jpg"]);
    app.commit_faces(
        "a.jpg",
        vec![
            found(0.1, face(1, 0, 0.0), "avatar 1"),
            found(0.5, face(2, 0, 0.0), "avatar 2"),
        ],
    );
    app.commit_faces("empty.jpg", vec![]);

    let faces = app.rows("a.jpg");
    assert_eq!(faces.len(), 2);
    assert_eq!(app.avatar(faces[0].id).unwrap(), "avatar 1");
    assert_eq!(app.avatar(faces[1].id).unwrap(), "avatar 2");
    assert!(faces.iter().all(|face| face.person.is_none()));
    assert_eq!(app.faces_version("a.jpg"), Some(SCAN_VERSION));
    // Шукали, але не знайшли — не те саме, що не шукали.
    assert_eq!(app.faces_version("empty.jpg"), Some(SCAN_VERSION));
    assert_eq!(app.faces_version("unscanned.jpg"), None);
}

#[test]
fn faces_of_a_changed_file_are_not_stored() {
    let app = App::of(&["a.jpg"]);
    let stamp = app.stamp("a.jpg");
    app.rename("a.jpg", "b.jpg").unwrap();
    app.create("a.jpg");

    let computed = Computed {
        faces: Some(vec![found(0.1, face(1, 0, 0.0), "x")]),
        ..Computed::default()
    };
    let commit = app
        .collection()
        .commit_media(&app.path("a.jpg"), stamp, computed);
    assert!(!commit.unwrap());
    app.collection().flush_scan_results();
    assert_eq!(app.rows("a.jpg"), []);
    assert_eq!(app.faces_version("a.jpg"), None);
}

#[test]
fn a_copy_gets_its_own_faces_a_move_keeps_them_and_a_deletion_removes_them() {
    let app = App::of(&["d/a.jpg", "d/sub/b.jpg"]);
    app.commit_faces(
        "d/a.jpg",
        vec![
            found(0.1, face(1, 0, 0.0), "a1"),
            found(0.5, face(2, 0, 0.0), "a2"),
        ],
    );
    app.commit_faces("d/sub/b.jpg", vec![found(0.3, face(3, 0, 0.0), "b1")]);
    let ann = app.change("INSERT INTO persons (name) VALUES ('Ann')", []);
    let bob = app.change("INSERT INTO persons (name) VALUES ('Bob')", []);
    let a1 = app.rows("d/a.jpg")[0].id;
    app.change(
        "UPDATE faces SET person_id = ?, assigned_by = 1 WHERE id = ?",
        [ann, a1],
    );
    app.change(
        "INSERT INTO face_rejections (face_id, person_id) VALUES (?, ?)",
        [a1, bob],
    );

    app.copy("d", "d2");
    let copied = app.rows("d2/a.jpg");
    assert_eq!(copied.len(), 2);
    assert_ne!(copied[0].id, a1);
    assert_eq!(
        (copied[0].person, copied[0].is_confirmed),
        (Some(ann), true)
    );
    assert_eq!(copied[1].person, None);
    assert_eq!(app.avatar(copied[0].id).unwrap(), "a1");
    let copied_b = app.rows("d2/sub/b.jpg")[0].id;
    assert_eq!(app.avatar(copied_b).unwrap(), "b1");
    let rejected = "SELECT COUNT(*) FROM face_rejections WHERE face_id = ?";
    assert_eq!(app.number(rejected, [copied[0].id]), 1);
    assert_eq!(app.faces_version("d2/sub/b.jpg"), Some(SCAN_VERSION));

    app.rename("d/a.jpg", "d/a {#tag}.jpg").unwrap();
    app.rename("d", "moved").unwrap();
    let moved = app.rows("moved/a {#tag}.jpg");
    assert_eq!((moved[0].id, moved[0].person), (a1, Some(ann)));
    assert_eq!(app.avatar(a1).unwrap(), "a1");

    let b1 = app.rows("moved/sub/b.jpg")[0].id;
    app.delete("moved").unwrap();
    assert_eq!(app.avatar(a1), None);
    assert_eq!(app.avatar(b1), None);
    assert_eq!(app.number(rejected, [a1]), 0);
    assert_eq!(app.number("SELECT COUNT(*) FROM faces", []), 3);

    // Інший файл на місці скопійованого чужих облич не отримує.
    app.create("d2/a.jpg");
    assert_eq!(app.rows("d2/a.jpg"), []);
    assert_eq!(app.faces_version("d2/a.jpg"), None);
    assert_eq!(app.avatar(copied[0].id), None);
}

#[test]
fn faces_still_in_the_queue_follow_a_copy_and_a_move() {
    let app = App::of(&["a.jpg", "b.jpg"]);
    app.queue_faces("a.jpg", vec![found(0.1, face(1, 0, 0.0), "a")]);
    app.copy("a.jpg", "a - Copy.jpg");
    app.queue_faces("b.jpg", vec![found(0.1, face(2, 0, 0.0), "b")]);
    app.rename("b.jpg", "b2.jpg").unwrap();

    assert_eq!(app.rows("a.jpg").len(), 1);
    for (name, avatar) in [("a - Copy.jpg", "a"), ("b2.jpg", "b")] {
        assert_eq!(app.avatar(app.rows(name)[0].id).unwrap(), avatar);
    }
}

#[test]
fn a_face_found_again_keeps_its_person_decisions_and_cover() {
    let app = App::of(&["a.jpg", "b.jpg"]);
    app.commit_faces(
        "a.jpg",
        vec![
            found(0.1, face(1, 0, 0.0), "old 1"),
            found(0.5, face(2, 0, 0.0), "old 2"),
        ],
    );
    app.commit_faces("b.jpg", vec![found(0.1, face(4, 0, 0.0), "b")]);
    let before = app.rows("a.jpg");
    let (first, second) = (before[0].id, before[1].id);
    let collection = app.collection();
    let ann = collection.assign_faces_to_name(&[first], "Ann").unwrap();
    let bob = collection.assign_faces_to_name(&[second], "Bob").unwrap();
    let cid = collection
        .assign_faces_to_name(&[app.rows("b.jpg")[0].id], "Cid")
        .unwrap();
    collection.set_person_cover(ann, first).unwrap();
    collection.reject_faces(&[first], cid).unwrap();

    // Перше трохи інше, друге зникло, з'явилося нове.
    app.commit_faces(
        "a.jpg",
        vec![
            found(0.8, face(3, 0, 0.0), "new 3"),
            found(0.12, face(1, 99, 0.05), "new 1"),
        ],
    );
    let after = app.rows("a.jpg");
    assert_eq!(after.len(), 2);
    let expected = Row {
        id: first,
        person: Some(ann),
        is_confirmed: true,
        x: 0.12,
    };
    assert_eq!(after[0], expected);
    assert_eq!(app.avatar(first).unwrap(), "new 1");
    assert_eq!(app.person(first).cover, first);
    let rejected = "SELECT COUNT(*) FROM face_rejections WHERE face_id = ?";
    assert_eq!(app.number(rejected, [first]), 1);

    assert!(after[1].id > second);
    assert_eq!(after[1].person, None);
    assert_eq!(app.avatar(after[1].id).unwrap(), "new 3");
    assert_eq!(app.avatar(second), None);
    // У Bob облич не лишилося.
    assert_eq!(
        app.number("SELECT COUNT(*) FROM persons WHERE id = ?", [bob]),
        0
    );
}

#[test]
fn a_missing_avatar_is_made_from_the_photo() {
    let app = App::closed(&["crew.jpg"]);
    app.put("crew.jpg", "faces/apollo11-crew.jpg");
    app.open();
    let sample = face_sample(&FaceFinder::load().unwrap(), &app.path("crew.jpg")).unwrap();
    app.commit_faces("crew.jpg", sample.faces.clone());
    let id = app.rows("crew.jpg")[1].id;
    let path = app.collection().avatar(id);
    assert_eq!(fs::read(&path).unwrap(), sample.faces[1].avatar);

    // Видалена й порожня після втрати живлення.
    fs::remove_file(&path).unwrap();
    for _ in 0..2 {
        let made = app.collection().ensure_avatar(id).unwrap().unwrap();
        assert_eq!(made, path);
        assert!(fs::read(&path).unwrap().starts_with(b"\xff\xd8"));
        fs::write(&path, "").unwrap();
    }
    assert_eq!(app.collection().ensure_avatar(id + 100).unwrap(), None);
}

#[test]
fn a_sample_has_faces_left_to_right_and_leaves_the_collection_alone() {
    let app = App::closed(&["crew.jpg", "notes.txt"]);
    app.put("crew.jpg", "faces/apollo11-crew.jpg");
    app.open();

    let sample = face_sample(&FaceFinder::load().unwrap(), &app.path("crew.jpg")).unwrap();
    assert_eq!(sample.faces.len(), 3);
    assert!(sample.faces.is_sorted_by_key(|face| face.bounds.x));
    assert!(sample.preview.starts_with(b"\x89PNG"));
    assert_eq!(face_photo(&app.path("crew.jpg")).unwrap(), sample.preview);
    assert_eq!(app.rows("crew.jpg"), []);
    assert_eq!(app.faces_version("crew.jpg"), None);
    assert!(face_sample(&FaceFinder::load().unwrap(), &app.path("notes.txt")).is_err());

    // Обличчя зі зразка знаходить це фото, коли воно в колекції.
    app.commit_faces("crew.jpg", sample.faces.clone());
    assert_eq!(like_faces(&app, &[sample.faces[2].vector], 6), ["crew.jpg"]);
}

// ---- Групування ----

#[test]
fn similar_faces_form_unnamed_groups_and_named_persons_stay() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 4, |n| face(1, 100 + n, 0.05));
    let bob = app.photos("bob", 3, |n| face(2, 200 + n, 0.05));
    let pair = app.photos("pair", 2, |n| face(3, 300 + n, 0.05));

    app.group();
    let (ann_group, bob_group) = (app.person(ann[0]), app.person(bob[0]));
    assert_eq!((ann_group.name, ann_group.photos), (None, 4));
    assert_eq!(bob_group.photos, 3);
    assert!(ann.iter().all(|&id| app.owner(id) == Some(ann_group.id)));
    // Для групи їх замало.
    assert!(pair.iter().all(|&id| app.owner(id).is_none()));
    assert_eq!(app.collection().persons().unwrap().len(), 2);

    app.name(ann_group.id, "  Ann ");
    assert_eq!(app.person(ann[0]).name.as_deref(), Some("Ann"));
    assert!(app.rows("ann0.jpg")[0].is_confirmed);
    app.group();
    assert_eq!(app.person(ann[3]).id, ann_group.id);
    assert_eq!(app.person(bob[0]).id, bob_group.id);

    let settings = GroupingSettings {
        min_group_size: 2,
        ..GroupingSettings::default()
    };
    app.collection().set_grouping_settings(settings).unwrap();
    app.group();
    assert_eq!(app.person(pair[0]).photos, 2);
    assert_eq!(app.collection().persons().unwrap().len(), 3);
}

#[test]
fn the_collection_keeps_grouping_settings() {
    let app = App::of(&[]);
    let default = app.collection().grouping_settings().unwrap();
    assert_eq!(default, GroupingSettings::default());
    let settings = GroupingSettings {
        strictness: 10,
        min_group_size: 5,
    };
    app.collection().set_grouping_settings(settings).unwrap();
    app.open();
    assert_eq!(app.collection().grouping_settings().unwrap(), settings);
}

#[test]
fn a_taken_name_offers_a_merge_and_a_merge_keeps_its_target() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.05));
    let other = app.photos("other", 3, |n| face(2, 200 + n, 0.05));
    app.group();
    let (first, second) = (app.person(ann[0]).id, app.person(other[0]).id);
    app.name(first, "Олена");
    let collection = app.collection();
    collection.set_person_cover(second, other[1]).unwrap();
    // Чуже обличчя обкладинкою не стає.
    collection.set_person_cover(second, ann[1]).unwrap();

    // Те саме ім'я іншими літерами.
    let same = collection.rename_person(second, "ОЛЕНА").unwrap();
    assert_eq!(same, Some(first));
    assert_eq!(app.person(other[0]).name, None);

    collection.merge_persons(first, &[second]).unwrap();
    let merged = Person {
        id: first,
        name: Some("Олена".to_owned()),
        is_hidden: false,
        cover: other[1],
        photos: 6,
        suggestions: 0,
    };
    assert_eq!(collection.persons().unwrap(), std::slice::from_ref(&merged));
    // Групи без імені й людина, чиї обличчя забрала інша, сюди не потрапляють.
    assert_eq!(
        collection.named_persons().unwrap(),
        [(first, "Олена".to_owned())]
    );
    let automatic = "SELECT COUNT(*) FROM faces WHERE assigned_by = 0";
    assert_eq!(app.number(automatic, []), 0);
    app.group();
    assert_eq!(collection.persons().unwrap(), [merged]);
}

#[test]
fn grouping_only_suggests_similar_faces_to_named_persons() {
    let app = App::of(&[]);
    // Одна людина молодшою й старшою: для групи схожі замало.
    let young = app.photos("young", 4, |n| face(1, 100 + n, 0.02));
    let old = app.photos("old", 4, |n| like(0.3, 1, 60, 600 + n));
    let stranger = app.photos("stranger", 1, |_| face(2, 0, 0.0));
    app.group();
    let (ann, old_group) = (app.person(young[0]).id, app.person(old[0]).id);
    assert_ne!(ann, old_group);
    let collection = app.collection();
    collection.merge_persons(ann, &[old_group]).unwrap();
    app.name(ann, "Ann");
    // Чуже, яке групування колись додало до неї саме.
    app.change(
        "UPDATE faces SET person_id = ?, assigned_by = 0 WHERE id = ?",
        [ann, stranger[0]],
    );

    // Схожі на обидві: за будь-якої суворості збираються окремо й лише пропонуються.
    let later = app.photos("later", 3, |n| like(0.6, 1, 60, 700 + n));
    for strictness in [0, 6, 16] {
        let settings = GroupingSettings {
            strictness,
            ..GroupingSettings::default()
        };
        collection.set_grouping_settings(settings).unwrap();
        app.group();
        assert_eq!(app.person(young[0]).photos, 9);
        let group = app.person(later[0]);
        assert_eq!((group.name, group.photos), (None, 3));
        let [suggestion] = app.suggestions(ann).try_into().unwrap();
        assert_eq!(suggestion.group, Some(group.id));
    }

    // Додати може лише користувач.
    let group = app.person(later[0]).id;
    collection.merge_persons(ann, &[group]).unwrap();
    app.group();
    assert_eq!(collection.persons().unwrap().len(), 1);
    assert_eq!(app.person(later[0]).photos, 12);
}

#[test]
fn a_rejected_face_leaves_and_does_not_come_back_until_assigned() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 4, |n| face(1, 100 + n, 0.05));
    app.group();
    let group = app.person(ann[0]).id;
    let collection = app.collection();
    collection.set_person_cover(group, ann[2]).unwrap();

    collection.reject_faces(&[ann[2]], group).unwrap();
    assert_eq!(app.owner(ann[2]), None);
    let after = app.person(ann[0]);
    assert_eq!(after.photos, 3);
    assert_ne!(after.cover, ann[2]);

    app.group();
    assert_eq!(app.owner(ann[2]), None);
    assert_eq!(app.owner(ann[0]), Some(group));

    collection.assign_faces(&[ann[2]], group).unwrap();
    assert_eq!(app.owner(ann[2]), Some(group));
    let rejections = "SELECT COUNT(*) FROM face_rejections";
    assert_eq!(app.number(rejections, []), 0);
}

#[test]
fn persons_disappear_with_their_last_face() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.05));
    app.group();
    let collection = app.collection();

    let bob = collection.assign_faces_to_name(&ann[..1], "Bob").unwrap();
    assert_eq!(app.person(ann[0]).name.as_deref(), Some("Bob"));
    assert_eq!(app.person(ann[1]).photos, 2);
    // Так уже когось звуть — це він.
    assert_eq!(
        collection
            .assign_faces_to_name(&ann[1..2], " bob ")
            .unwrap(),
        bob
    );
    collection.assign_faces(&ann[2..], bob).unwrap();
    assert_eq!(app.number("SELECT COUNT(*) FROM persons", []), 1);

    for name in ["ann0.jpg", "ann1.jpg", "ann2.jpg"] {
        app.delete(name).unwrap();
    }
    assert_eq!(collection.persons().unwrap(), []);
    assert_eq!(app.number("SELECT COUNT(*) FROM persons", []), 0);
}

#[test]
fn a_face_deleted_before_it_is_named_leaves_no_empty_person() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 1, |_| face(1, 100, 0.0));
    app.delete("ann0.jpg").unwrap();
    for name in ["Ann", ""] {
        app.collection().assign_faces_to_name(&ann, name).unwrap();
        assert_eq!(app.number("SELECT COUNT(*) FROM persons", []), 0, "{name}");
    }
}

#[test]
fn removed_faces_come_first_among_ungrouped_ones() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 4, |n| face(1, 100 + n, 0.05));
    let collection = app.collection();
    let faces = || -> Vec<i64> {
        let faces = collection.ungrouped_faces().unwrap();
        faces.iter().map(|face| face.face).collect()
    };
    assert_eq!(faces(), [ann[3], ann[2], ann[1], ann[0]]);

    app.group();
    assert_eq!(collection.ungrouped().unwrap(), None);
    let group = app.person(ann[0]).id;
    collection.reject_faces(&[ann[2]], group).unwrap();
    collection.reject_faces(&[ann[0]], group).unwrap();
    let late = app.photos("late", 1, |_| face(5, 0, 0.0))[0];
    assert_eq!(faces(), [ann[0], ann[2], late]);
    let expected = Ungrouped {
        cover: ann[0],
        photos: 3,
    };
    assert_eq!(collection.ungrouped().unwrap(), Some(expected));
    let first = &collection.ungrouped_faces().unwrap()[0];
    assert_eq!(first.photo, app.path("ann0.jpg"));
}

// ---- Пропозиції ----

#[test]
fn similar_faces_and_groups_are_suggested_to_named_persons() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    // Для групи схожі замало, а для пропозиції досить.
    let maybe = app.photos("maybe", 2, |n| like(0.36, 1, 50 + n, 500 + n));
    let group = app.photos("group", 3, |n| like(0.36, 1, 60, 600 + n));
    app.group();
    let (ann_id, group_id) = (app.person(ann[0]).id, app.person(group[0]).id);
    assert_eq!(app.person(group[0]).photos, 3);
    assert_eq!(app.suggestions(ann_id), []);

    app.name(ann_id, "Ann");
    let suggestions = app.suggestions(ann_id);
    assert_eq!(suggestions.len(), 3);
    assert!(suggestions.is_sorted_by(|a, b| a.similarity >= b.similarity));
    assert_eq!(app.person(ann[0]).suggestions, 3);
    let of_group = suggestions.iter().find(|found| found.group.is_some());
    let of_group = of_group.unwrap();
    assert_eq!((of_group.group, of_group.faces), (Some(group_id), 3));
    let index = group.iter().position(|&id| id == of_group.face).unwrap();
    assert_eq!(of_group.photo, app.path(&format!("group{index}.jpg")));
    let mut alone: Vec<i64> = suggestions.iter().map(|found| found.face).collect();
    alone.retain(|id| maybe.contains(id));
    assert_eq!(alone.len(), 2);

    let collection = app.collection();
    collection.assign_faces(&maybe[..1], ann_id).unwrap();
    collection.reject_faces(&maybe[1..], ann_id).unwrap();
    let [left] = app.suggestions(ann_id).try_into().unwrap();
    assert_eq!(left.group, Some(group_id));
    collection.merge_persons(ann_id, &[group_id]).unwrap();
    for _ in 0..2 {
        assert_eq!(app.suggestions(ann_id), []);
        assert_eq!(collection.persons().unwrap().len(), 1);
        assert_eq!(app.person(ann[0]).photos, 7);
        assert_eq!(app.owner(maybe[1]), None);
        app.group();
    }
}

#[test]
fn a_group_is_offered_the_names_of_those_it_is_suggested_to() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    let bob = app.photos("bob", 3, |n| face(2, 200 + n, 0.02));
    let near_ann = app.photos("near-ann", 3, |n| like(0.36, 1, 60, 600 + n));
    let near_bob = app.photos("near-bob", 3, |n| like(0.36, 2, 70, 700 + n));
    app.group();
    let (ann, bob) = (app.person(ann[0]).id, app.person(bob[0]).id);
    let (like_ann, like_bob) = (app.person(near_ann[0]).id, app.person(near_bob[0]).id);
    let collection = app.collection();
    let names = |group| collection.name_suggestions(group).unwrap();
    assert_eq!(names(like_ann), []);
    app.name(ann, "Ann");
    app.name(bob, "Bob");

    let [to_ann] = app.suggestions(ann).try_into().unwrap();
    let [from_group] = names(like_ann).try_into().unwrap();
    assert_eq!(to_ann.group, Some(like_ann));
    assert_eq!(from_group.person, ann);
    assert!((to_ann.similarity - from_group.similarity).abs() < f32::EPSILON);
    assert_eq!(app.person(near_ann[0]).suggestions, 1);
    assert_eq!(names(ann), []);

    // «Ні»: більше не пропонуються з обох боків.
    collection.reject_group(like_ann, ann).unwrap();
    assert_eq!(names(like_ann), []);
    assert_eq!(app.suggestions(ann), []);
    assert_eq!(app.person(near_ann[0]).suggestions, 0);
    let rejected = "SELECT COUNT(*) FROM face_rejections WHERE person_id = ?";
    assert_eq!(app.number(rejected, [ann]), 3);
    app.group();
    assert_eq!(names(app.person(near_ann[0]).id), []);

    // «Так».
    assert_eq!(names(like_bob)[0].person, bob);
    collection.merge_persons(bob, &[like_bob]).unwrap();
    let after = app.person(near_bob[0]);
    assert_eq!((after.id, after.photos), (bob, 6));
    assert_eq!(app.suggestions(bob), []);
}

#[test]
fn suggestions_updated_after_changes_equal_recomputed_ones() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 12, |n| face(1, 100 + n, 0.3));
    // Для пропозиції то трохи досить, то трохи замало.
    let near = app.photos("near", 10, |n| {
        like(
            0.3 + 0.01 * f32::from(u8::try_from(n).unwrap()),
            1,
            50 + n,
            500 + n,
        )
    });
    let other = app.photos("other", 6, |n| face(2, 200 + n, 0.3));
    app.group();
    let id = app.person(ann[0]).id;
    app.name(id, "Ann");
    assert_ne!(app.stored(id), []);
    app.assert_fresh(id);
    let collection = app.collection();

    collection.assign_faces(&near[..2], id).unwrap();
    app.assert_fresh(id);
    collection.reject_faces(&[ann[3], near[0]], id).unwrap();
    app.assert_fresh(id);
    // Перенесені від неї в групу без імені самі стають їй пропозиціями.
    collection.assign_faces_to_name(&ann[4..6], "").unwrap();
    assert!(app.stored(id).iter().any(|(face, _)| *face == ann[4]));
    app.assert_fresh(id);

    let bob = collection.assign_faces_to_name(&other, "Bob").unwrap();
    app.assert_fresh(bob);
    collection.merge_persons(id, &[bob]).unwrap();
    app.assert_fresh(id);
    let (first, second) = (app.path("ann6.jpg"), app.path("other0.jpg"));
    collection
        .remove_photos_from_person(&[&first, &second], id)
        .unwrap();
    assert_eq!(app.owner(ann[6]), None);
    assert_eq!(app.owner(other[0]), None);
    app.assert_fresh(id);

    let named = app.stored(id);
    app.name(id, "Ann Smith");
    assert_eq!(app.stored(id), named);
    app.name(id, "");
    assert_eq!(app.stored(id), []);
}

#[test]
fn hidden_persons_get_no_suggestions_and_are_not_suggested() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    let bob = app.photos("bob", 3, |n| like(0.36, 1, 60, 600 + n));
    let carl = app.photos("carl", 3, |n| like(0.36, 1, 70, 700 + n));
    app.group();
    let id = app.person(ann[0]).id;
    let groups = [app.person(bob[0]).id, app.person(carl[0]).id];
    app.name(id, "Ann");
    let suggested = app.stored(id);
    for group in [&bob, &carl] {
        assert!(suggested.iter().any(|(face, _)| *face == group[0]));
    }

    let collection = app.collection();
    collection.set_persons_hidden(&groups, true).unwrap();
    assert_eq!(app.stored(id), []);
    app.assert_fresh(id);
    // Прихована група лишається, якою була.
    app.group();
    let hidden = app.person(bob[2]);
    assert_eq!((hidden.id, hidden.is_hidden), (groups[0], true));
    assert_eq!(app.stored(id), []);
    collection.set_persons_hidden(&groups, false).unwrap();
    assert_eq!(app.stored(id), suggested);
    app.assert_fresh(id);

    collection.set_persons_hidden(&[id], true).unwrap();
    app.group();
    assert_eq!(app.suggestions(id), []);
    collection.set_persons_hidden(&[id], false).unwrap();
    assert_eq!(app.stored(id), suggested);
}

#[test]
fn faces_freed_from_a_person_are_suggested_to_others() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    let bob = app.photos("bob", 3, |n| like(0.36, 1, 60, 600 + n));
    let carl = app.photos("carl", 3, |n| like(0.36, 1, 70, 700 + n));
    app.group();
    let [ann, bob_id, carl_id] = [ann[0], bob[0], carl[0]].map(|face| app.person(face).id);
    app.name(ann, "Ann");
    app.name(bob_id, "Bob");
    app.name(carl_id, "Carl");
    let is_suggested = |face: i64| app.stored(ann).iter().any(|(found, _)| *found == face);
    assert_eq!(app.stored(ann), []);

    app.name(bob_id, "");
    assert_eq!(app.suggestions(ann)[0].group, Some(bob_id));
    let collection = app.collection();
    assert_eq!(collection.name_suggestions(bob_id).unwrap()[0].person, ann);
    app.assert_fresh(ann);

    collection.reject_faces(&carl[..1], carl_id).unwrap();
    assert!(is_suggested(carl[0]));
    app.assert_fresh(ann);

    collection.assign_faces(&carl[1..2], bob_id).unwrap();
    assert!(is_suggested(carl[1]));
    app.assert_fresh(ann);

    collection.set_persons_hidden(&[bob_id], true).unwrap();
    assert!(!is_suggested(bob[0]));
    collection.set_persons_hidden(&[bob_id], false).unwrap();
    assert!(is_suggested(bob[0]));
    app.assert_fresh(ann);

    collection.merge_persons(bob_id, &[carl_id]).unwrap();
    assert!(is_suggested(carl[2]));
    app.assert_fresh(ann);
}

// ---- Одночасні зміни ----

#[test]
fn persons_deleted_while_grouping_runs_or_still_shown_in_a_window_break_nothing() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    let bob = app.photos("bob", 3, |n| face(2, 200 + n, 0.02));
    let cid = app.photos("cid", 3, |n| face(3, 300 + n, 0.02));
    let near = app.photos("near", 2, |n| like(0.36, 1, 50 + n, 500 + n));
    app.group();
    let [ann, _, cid_id] = [ann[0], bob[0], cid[0]].map(|face| app.person(face).id);
    app.name(ann, "Ann");
    assert_ne!(app.stored(ann), []);

    // Їй пропозиції, а місце групи Bob займає та сама група — і все це вже видалено.
    group_while(&app, || {
        for name in ["ann", "bob"] {
            for number in 0..3 {
                app.delete(&format!("{name}{number}.jpg")).unwrap();
            }
        }
    });
    let collection = app.collection();
    let persons = collection.persons().unwrap();
    assert_eq!(persons.len(), 1);
    assert_eq!(persons[0].id, cid_id);
    assert_eq!(app.number("SELECT COUNT(*) FROM persons", []), 1);
    assert_eq!(app.number("SELECT COUNT(*) FROM face_suggestions", []), 0);

    collection.assign_faces(&near[..1], ann).unwrap();
    collection.merge_persons(ann, &[cid_id]).unwrap();
    collection.reject_faces(&near[1..], ann).unwrap();
    collection.reject_group(cid_id, ann).unwrap();
    app.name(ann, "Ann");
    assert_eq!(app.owner(near[0]), None);
    assert_eq!(collection.persons().unwrap(), persons);
    assert_eq!(app.number("SELECT COUNT(*) FROM face_rejections", []), 0);
}

#[test]
fn grouping_is_pending_until_one_sees_the_found_faces() {
    let app = App::of(&["empty.jpg"]);
    let is_pending = || app.collection().is_grouping_pending().unwrap();
    assert!(!is_pending());
    app.commit_faces("empty.jpg", vec![]);
    assert!(!is_pending());
    app.photos("ann", 3, |n| face(1, 100 + n, 0.02));
    assert!(is_pending());

    // Скасоване нічого не записує.
    let cancel = Cancel::new();
    let cancelled = app
        .collection()
        .group_faces(Regroup::All, &cancel, &|_| cancel.cancel());
    assert!(matches!(cancelled, Err(Error::Cancelled)));
    assert_eq!(app.number("SELECT COUNT(*) FROM persons", []), 0);
    app.open();
    assert!(is_pending());
    app.group();
    assert!(!is_pending());

    // Зниклі групування не потребують, знайдені наново — так.
    app.commit_faces("ann0.jpg", vec![]);
    assert!(!is_pending());
    app.commit_faces("ann0.jpg", vec![found(0.1, face(1, 100, 0.02), "ann0")]);
    assert!(is_pending());
    app.collection()
        .group_faces(Regroup::New, &Cancel::new(), &|_| ())
        .unwrap();
    assert!(!is_pending());

    // Знайдене, поки групування рахує, лишається наступному.
    app.create("late.jpg");
    group_while(&app, || {
        app.commit_faces("late.jpg", vec![found(0.1, face(1, 900, 0.02), "late")]);
    });
    assert_eq!(app.rows("late.jpg").len(), 1);
    assert!(is_pending());

    // Копія чекає, лише якщо чекає оригінал.
    app.copy("late.jpg", "late2.jpg");
    app.copy("ann1.jpg", "ann1 copy.jpg");
    for (name, count) in [("late2.jpg", 1), ("ann1 copy.jpg", 0)] {
        let waiting = "SELECT COUNT(*) FROM faces_to_group WHERE face_id = ?";
        assert_eq!(app.number(waiting, [app.rows(name)[0].id]), count);
    }
}

#[test]
fn only_new_faces_are_grouped_unless_there_are_many_or_the_settings_changed() {
    let app = App::of(&[]);
    let group_new = || {
        app.collection()
            .group_faces(Regroup::New, &Cancel::new(), &|_| ())
            .unwrap();
        assert!(!app.collection().is_grouping_pending().unwrap());
    };
    let ann = app.photos("ann", 30, |n| face(1, 100 + n, 0.05));
    let bob = app.photos("bob", 30, |n| face(2, 200 + n, 0.05));
    // Ще не групували — групуються всі.
    group_new();
    let (ann_id, bob_id) = (app.owner(ann[0]).unwrap(), app.owner(bob[0]).unwrap());
    assert!(ann.iter().all(|&face| app.owner(face) == Some(ann_id)));
    assert!(bob.iter().all(|&face| app.owner(face) == Some(bob_id)));

    // Повне групування повернуло б це обличчя, а групування нових його не чіпає. Без позначки
    // про останнє групування вважається, що налаштування ті самі.
    let give = |face: i64, person: Option<i64>| {
        app.change(
            "UPDATE faces SET person_id = ? WHERE id = ?",
            params![person, face],
        );
    };
    give(bob[0], Some(ann_id));
    app.change(
        "DELETE FROM collection_settings WHERE key = 'faces.grouped_with'",
        [],
    );
    let more = app.photos("more", 3, |n| face(1, 300 + n, 0.05));
    group_new();
    assert!(more.iter().all(|&face| app.owner(face) == Some(ann_id)));
    assert_eq!(app.owner(bob[0]), Some(ann_id));

    // Інші налаштування.
    let settings = GroupingSettings {
        strictness: 7,
        ..GroupingSettings::default()
    };
    app.collection().set_grouping_settings(settings).unwrap();
    app.photos("one", 1, |n| face(1, 400 + n, 0.05));
    group_new();
    assert_eq!(app.owner(bob[0]), Some(bob_id));

    // Нових більше за 5 %: чотири з 68.
    give(bob[0], Some(ann_id));
    app.photos("many", 4, |n| face(1, 500 + n, 0.05));
    group_new();
    assert_eq!(app.owner(bob[0]), Some(bob_id));
    assert_eq!(app.owner(ann[0]), Some(ann_id));

    // Знайдені наново обличчя людини з іменем не групуються, тож і всіх наново — ні.
    app.name(bob_id, "Bob");
    give(ann[1], None);
    for number in 0..30 {
        let name = format!("bob{number}.jpg");
        app.commit_faces(&name, vec![found(0.1, face(2, 200 + number, 0.05), &name)]);
    }
    assert_eq!(app.number("SELECT COUNT(*) FROM faces_to_group", []), 30);
    group_new();
    assert_eq!(app.owner(ann[1]), None);
    assert!(bob.iter().all(|&face| app.owner(face) == Some(bob_id)));
}

// ---- Читання ----

#[test]
fn faces_of_a_person_go_least_similar_first_and_of_a_photo_left_to_right() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 4, |n| {
        face(1, 100 + n, if n == 2 { 0.4 } else { 0.02 })
    });
    app.group();
    let id = app.person(ann[0]).id;
    let collection = app.collection();
    let faces = collection.person_faces(id).unwrap();
    assert_eq!(faces.len(), 4);
    assert_eq!(faces[0].face, ann[2]);
    assert_eq!(faces[0].photo, app.path("ann2.jpg"));
    assert!(faces[0].similarity < faces[1].similarity);
    assert!(faces.iter().all(|face| !face.is_confirmed));

    app.create("both.jpg");
    app.commit_faces(
        "both.jpg",
        vec![
            found(0.6, face(9, 0, 0.0), "right"),
            found(0.2, face(1, 900, 0.02), "left"),
        ],
    );
    app.name(id, "Ann");
    let left = app.rows("both.jpg")[0].id;
    collection.assign_faces(&[left], id).unwrap();
    let on_photo = collection.photo_faces(&app.path("both.jpg")).unwrap();
    assert_eq!(on_photo.len(), 2);
    assert_eq!(on_photo[0].face, left);
    let person = on_photo[0].person.as_ref().unwrap();
    assert_eq!((person.id, person.name.as_deref()), (id, Some("Ann")));
    assert_eq!(on_photo[1].person, None);
}

#[test]
fn a_person_is_assigned_to_photos_and_folders_with_one_face() {
    let names = [
        "trip/a.jpg",
        "trip/sub/b.jpg",
        "trip/two.jpg",
        "trip-other/c.jpg",
        "d.jpg",
    ];
    let app = App::of(&names);
    for (name, person) in names.iter().zip(1..) {
        let mut faces = vec![found(0.1, face(person, 0, 0.0), name)];
        if *name == "trip/two.jpg" {
            faces.push(found(0.5, face(10, 0, 0.0), "second"));
        }
        app.commit_faces(name, faces);
    }
    let collection = app.collection();
    let face = |name: &str| app.rows(name)[0].id;
    let ann = collection.assign_faces_to_name(&[face("d.jpg")], "Ann");
    let ann = ann.unwrap();
    let bob = collection.assign_faces_to_name(&[face("trip/sub/b.jpg")], "Bob");
    let bob = bob.unwrap();

    let assign = |paths: &[&str], name: &str| {
        let paths: Vec<String> = paths.iter().map(|path| app.path(path)).collect();
        let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
        collection.assign_photos(&paths, name).unwrap()
    };
    // Файл, виділений разом зі своєю текою, рахується раз.
    let result = assign(&["trip", "trip/a.jpg", "d.jpg"], " ann ");
    let expected = |assigned, already, several_faces| AssignedPhotos {
        assigned,
        already,
        several_faces,
    };
    assert_eq!(result, expected(2, 1, 1));
    for name in ["trip/a.jpg", "trip/sub/b.jpg", "d.jpg"] {
        let row = &app.rows(name)[0];
        assert_eq!((row.person, row.is_confirmed), (Some(ann), true));
    }
    assert!(
        app.rows("trip/two.jpg")
            .iter()
            .all(|row| row.person.is_none())
    );
    assert_eq!(app.rows("trip-other/c.jpg")[0].person, None);
    let bobs = app.number("SELECT COUNT(*) FROM persons WHERE id = ?", [bob]);
    assert_eq!(bobs, 0);

    assert_eq!(assign(&[""], "Carol"), expected(4, 0, 1));
    let [carol] = collection.persons().unwrap().try_into().unwrap();
    assert_eq!((carol.name.as_deref(), carol.photos), (Some("Carol"), 4));
    // Нікого віддати — людину не створено.
    assert_eq!(assign(&["trip/two.jpg"], "Dan"), expected(0, 0, 1));
    assert_eq!(collection.persons().unwrap(), [carol]);
}

#[test]
fn photos_seen_through_a_folder_link_are_the_real_ones() {
    let app = App::closed(&["1/1.1/a.jpg", "2/x"]);
    symlink(app.path("1/1.1"), app.path("2/1.1")).unwrap();
    app.open();
    let collection = app.collection();
    let link = app.path("2/1.1/a.jpg");
    assert!(!collection.has_scanned_faces(&link).unwrap());

    app.commit_faces("1/1.1/a.jpg", vec![found(0.1, face(1, 0, 0.0), "a")]);
    assert!(collection.has_scanned_faces(&link).unwrap());
    let files = collection.media_files(&app.path("2/1.1")).unwrap();
    assert_eq!(files[0].path, app.path("1/1.1/a.jpg"));
    assert!(files[0].has_faces);
    let id = app.rows("1/1.1/a.jpg")[0].id;
    assert_eq!(collection.photo_faces(&link).unwrap()[0].face, id);
    let result = collection.assign_photos(&[&app.path("2/1.1")], "Ann");
    assert_eq!(result.unwrap().assigned, 1);
    assert!(app.owner(id).is_some());
}

/// Список людей, як його рахує один запит: правильний, але довгий.
fn persons_by_one_query(app: &App) -> Vec<Person> {
    app.database()
        .prepare(
            "SELECT p.id, p.name, p.hidden,
                 COALESCE(p.cover_face_id,
                     (SELECT f.id FROM faces f WHERE f.person_id = p.id
                      ORDER BY f.size DESC, f.score DESC, f.id LIMIT 1)),
                 (SELECT COUNT(DISTINCT f.element_id) FROM faces f WHERE f.person_id = p.id),
                 CASE WHEN p.name IS NOT NULL
                     THEN (SELECT COUNT(DISTINCT COALESCE(-f.person_id, f.id))
                           FROM face_suggestions s JOIN faces f ON f.id = s.face_id
                           WHERE s.person_id = p.id)
                     ELSE (SELECT COUNT(DISTINCT s.person_id)
                           FROM faces f JOIN face_suggestions s ON s.face_id = f.id
                           WHERE f.person_id = p.id)
                 END
             FROM persons p WHERE EXISTS (SELECT 1 FROM faces f WHERE f.person_id = p.id)
             ORDER BY p.id",
        )
        .unwrap()
        .query_map([], |row| {
            Ok(Person {
                id: row.get(0)?,
                name: row.get(1)?,
                is_hidden: row.get(2)?,
                cover: row.get(3)?,
                photos: row.get(4)?,
                suggestions: row.get(5)?,
            })
        })
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn named_persons_are_listed_first_and_groups_from_the_largest() {
    let app = App::of(&[]);
    let faces = ["zoe", "small", "adam", "large"].iter().zip(1..);
    let owners: Vec<_> = faces
        .map(|(name, direction)| {
            let count = if *name == "large" { 5 } else { 3 };
            app.photos(name, count, |n| face(direction, 100 + n, 0.05))[0]
        })
        .collect();
    app.group();
    app.name(app.owner(owners[0]).unwrap(), "Zoe");
    app.name(app.owner(owners[2]).unwrap(), "adam");

    let persons = app.collection().persons().unwrap();
    let listed: Vec<_> = persons
        .iter()
        .map(|person| (person.name.as_deref(), person.photos))
        .collect();
    assert_eq!(
        listed,
        [(Some("adam"), 3), (Some("Zoe"), 3), (None, 5), (None, 3)]
    );
}

#[test]
fn the_list_of_persons_is_right_after_grouping_naming_and_copying() {
    let app = App::of(&[]);
    let ann = app.photos("ann", 4, |n| face(1, 100 + n, 0.05));
    app.photos("bob", 3, |n| face(2, 200 + n, 0.05));
    app.group();
    app.name(app.person(ann[0]).id, "Ann");
    let group = app.photos("like-ann", 3, |n| like(0.36, 1, 50, 500 + n));
    app.photos("single", 1, |_| like(0.36, 1, 70, 700));
    // Обличчя з тим самим розміром і впевненістю: обкладинку вирішує id.
    app.copy("bob0.jpg", "bob-copy.jpg");
    app.group();

    let mut persons = app.collection().persons().unwrap();
    persons.sort_by_key(|person| person.id);
    assert_eq!(persons, persons_by_one_query(&app));
    assert_eq!(persons.len(), 3);
    assert_eq!(app.person(ann[0]).suggestions, 2);
    assert_eq!(app.person(group[0]).suggestions, 1);
}

#[test]
fn the_list_of_persons_is_right_in_random_collections() {
    let names: Vec<String> = (0..40).map(|number| format!("{number}.jpg")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let app = App::of(&names);
    let elements: Vec<i64> = names.iter().map(|name| app.element(name).id).collect();

    for seed in 1..=30 {
        let random = Cell::new(Random::new(seed).number());
        let below = |limit: usize| {
            let mut next = Random::new(random.get());
            random.set(next.number());
            usize::try_from(next.below(limit as u64)).unwrap()
        };
        let mut database = app.database();
        database.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        let transaction = database.transaction().unwrap();
        transaction
            .execute_batch("DELETE FROM persons; DELETE FROM faces;")
            .unwrap();
        let persons: Vec<i64> = (0..=below(12))
            .map(|number| {
                let name = (below(3) == 0).then(|| format!("Person {number}"));
                transaction
                    .execute(
                        "INSERT INTO persons (name, hidden) VALUES (?, ?)",
                        params![name, below(5) == 0],
                    )
                    .unwrap();
                transaction.last_insert_rowid()
            })
            .collect();
        let faces: Vec<i64> = (0..below(80))
            .map(|_| {
                transaction
                    .execute(
                        "INSERT INTO faces (element_id, x, y, width, height, landmarks, score,
                             size, vector, person_id)
                         VALUES (?, 0.1, 0.1, 0.2, 0.2, x'', ?, ?, zeroblob(512), ?)",
                        params![
                            elements[below(elements.len())],
                            [0.8, 0.9, 0.95][below(3)],
                            [60, 100, 120][below(3)],
                            (below(4) != 0).then(|| persons[below(persons.len())]),
                        ],
                    )
                    .unwrap();
                transaction.last_insert_rowid()
            })
            .collect();
        if !faces.is_empty() {
            for person in &persons {
                if below(4) == 0 {
                    transaction
                        .execute(
                            "UPDATE persons SET cover_face_id = ? WHERE id = ?",
                            [faces[below(faces.len())], *person],
                        )
                        .unwrap();
                }
            }
            for _ in 0..below(60) {
                transaction
                    .execute(
                        "INSERT OR IGNORE INTO face_suggestions (person_id, face_id, similarity)
                         VALUES (?, ?, 0.5)",
                        [persons[below(persons.len())], faces[below(faces.len())]],
                    )
                    .unwrap();
            }
        }
        transaction.commit().unwrap();
        let mut persons = app.collection().persons().unwrap();
        persons.sort_by_key(|person| person.id);
        assert_eq!(persons, persons_by_one_query(&app), "{seed}");
    }
}

#[test]
fn the_people_version_grows_only_with_changes_of_faces_and_their_photos() {
    let app = App::of(&["plain.jpg", "dir/a.jpg", "dir/b.jpg"]);
    let version = Cell::new(app.collection().people_version());
    let is_changed = || version.replace(app.collection().people_version()) != version.get();

    app.copy("plain.jpg", "plain2.jpg");
    app.rename("plain2.jpg", "plain3.jpg").unwrap();
    app.delete("plain3.jpg").unwrap();
    app.commit("plain.jpg", "x", 42);
    app.collection().flush_scan_results();
    app.sync();
    assert!(!is_changed());

    app.commit_faces("dir/a.jpg", vec![found(0.1, face(1, 0, 0.0), "a")]);
    assert!(is_changed());
    app.copy("dir/a.jpg", "dir/a2.jpg");
    assert!(is_changed());
    app.rename("dir/a2.jpg", "dir/a3.jpg").unwrap();
    assert!(is_changed());
    app.rename("dir", "dir2").unwrap();
    assert!(is_changed());
    app.rename("dir2/b.jpg", "dir2/c.jpg").unwrap();
    assert!(!is_changed());
    app.delete("dir2/a3.jpg").unwrap();
    assert!(is_changed());

    // Фото з обличчям зникло з диска без програми.
    fs::remove_file(app.path("dir2/a.jpg")).unwrap();
    app.sync();
    assert!(is_changed());
    app.sync();
    assert!(!is_changed());

    let ann = app.photos("ann", 3, |n| face(1, 100 + n, 0.05));
    assert!(is_changed());
    app.group();
    assert!(is_changed());
    app.name(app.person(ann[0]).id, "Ann");
    assert!(is_changed());
}

// ---- Пошук ----

fn searched(app: &App, search: &Search<'_>) -> Vec<String> {
    let found = app.collection().search(search).unwrap();
    found.into_iter().map(|Element { path, .. }| path).collect()
}

fn like_faces(app: &App, vectors: &[Vector], strictness: u8) -> Vec<String> {
    let faces = Some(LikeFaces {
        vectors,
        strictness,
    });
    searched(
        app,
        &Search {
            faces,
            ..Search::default()
        },
    )
}

#[test]
fn search_finds_photos_with_all_the_given_persons() {
    let app = App::of(&["ann-and-bob.jpg", "ann.jpg", "bob.jpg"]);
    app.commit_faces(
        "ann-and-bob.jpg",
        vec![
            found(0.1, face(1, 0, 0.0), "a"),
            found(0.5, face(2, 0, 0.0), "b"),
        ],
    );
    app.commit_faces("ann.jpg", vec![found(0.1, face(1, 7, 0.02), "a")]);
    app.commit_faces("bob.jpg", vec![found(0.1, face(2, 8, 0.02), "b")]);
    let both = app.rows("ann-and-bob.jpg");
    let collection = app.collection();
    let of = |face: i64, name: &str, person: &str| {
        let faces = [face, app.rows(name)[0].id];
        collection.assign_faces_to_name(&faces, person).unwrap()
    };
    let ann = of(both[0].id, "ann.jpg", "Ann");
    let bob = of(both[1].id, "bob.jpg", "Bob");
    let with = |persons: &[i64], name: &str| {
        let mut found = searched(
            &app,
            &Search {
                persons,
                name,
                ..Search::default()
            },
        );
        found.sort();
        found
    };

    assert_eq!(with(&[ann], ""), ["ann-and-bob.jpg", "ann.jpg"]);
    assert_eq!(with(&[ann, bob], ""), ["ann-and-bob.jpg"]);
    assert_eq!(with(&[ann], "ann."), ["ann.jpg"]);

    collection
        .remove_photos_from_person(&[&app.path("ann-and-bob.jpg")], ann)
        .unwrap();
    assert_eq!(with(&[ann], ""), ["ann.jpg"]);
    assert_eq!(app.owner(both[1].id), Some(bob));
}

#[test]
fn search_by_faces_puts_the_most_similar_photos_first() {
    let names = [
        "close.jpg",
        "far.jpg",
        "pair.jpg",
        "other.jpg",
        "d/closest.jpg",
    ];
    let app = App::of(&names);
    let faces = [
        vec![like(0.9, 1, 5, 51)],
        vec![like(0.45, 1, 6, 61), face(3, 0, 0.0)],
        vec![like(0.7, 1, 7, 71), like(0.8, 2, 8, 81)],
        vec![face(4, 0, 0.0)],
        vec![like(0.95, 1, 9, 91)],
    ];
    for (name, vectors) in names.iter().zip(faces) {
        let faces = vectors.into_iter().map(|vector| found(0.1, vector, "x"));
        app.commit_faces(name, faces.collect());
    }
    let (ann, bob) = (face(1, 0, 0.0), face(2, 0, 0.0));

    let expected = ["d/closest.jpg", "close.jpg", "pair.jpg", "far.jpg"];
    assert_eq!(like_faces(&app, &[ann], 6), expected);
    // Поріг суворості 10 — 0,5.
    assert_eq!(like_faces(&app, &[ann], 10), expected[..3]);
    assert_eq!(like_faces(&app, &[ann, bob], 6), ["pair.jpg"]);
    assert_eq!(like_faces(&app, &[face(50, 0, 0.0)], 6), [""; 0]);

    let vectors = [ann];
    let faces = Some(LikeFaces {
        vectors: &vectors,
        strictness: 6,
    });
    let close = Search {
        faces,
        name: "close",
        ..Search::default()
    };
    assert_eq!(searched(&app, &close), ["d/closest.jpg", "close.jpg"]);
    let in_folder = Search {
        faces,
        folder: "d",
        ..Search::default()
    };
    assert_eq!(searched(&app, &in_folder), ["d/closest.jpg"]);
}
