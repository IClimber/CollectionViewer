//! Кроки файлових операцій: черга до колекції, пачки звітів, журнал, відмови.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use cv_collection::error::Error;
use cv_collection::operation::{BATCH_SIZE, JOURNAL_CHUNK, Operation, Outcome};
use cv_core::cancel::Cancel;

use common::app::{App, broken, delete, step};

/// Стільки чекаємо на те, що не має статися.
const QUIET: Duration = Duration::from_millis(200);
/// А стільки — на те, що має.
const PATIENCE: Duration = Duration::from_secs(10);

/// Видаляє файли по одному; перед файлом `pause_at` каже `paused` і чекає на `resume`.
fn delete_all(
    app: &App,
    files: &[&str],
    pause_at: usize,
    paused: &Sender<()>,
    resume: &Receiver<()>,
) {
    let steps = files.iter().map(|file| app.deleted(file)).collect();
    let mut operation = Operation::new(&app.host, steps);
    for (index, file) in files.iter().enumerate() {
        step(&mut operation, index, || {
            if index == pause_at {
                paused.send(()).unwrap();
                resume.recv_timeout(PATIENCE).unwrap();
            }
            fs::remove_file(app.path(file)).unwrap();
        });
    }
}

/// Видалення `files` стоїть посередині, поки `other` намагається зробити своє в іншому потоці.
/// Каже, чи дочекався він кінця видалення.
fn waits_for_deletion(app: &App, files: &[&str], other: impl FnOnce() + Send) -> bool {
    let (paused, wait_paused) = channel();
    let (resume, wait_resume) = channel();
    let (done, wait_done) = channel();
    thread::scope(|scope| {
        scope.spawn(move || delete_all(app, files, files.len() / 2, &paused, &wait_resume));
        wait_paused.recv_timeout(PATIENCE).unwrap();
        scope.spawn(move || {
            other();
            done.send(()).unwrap();
        });
        let has_waited = wait_done.recv_timeout(QUIET).is_err();
        resume.send(()).unwrap();
        if has_waited {
            wait_done.recv_timeout(PATIENCE).unwrap();
        }
        has_waited
    })
}

const FILES: [&str; 4] = ["a/0.jpg", "a/1.jpg", "a/2.jpg", "a/3.jpg"];

#[test]
fn deletions_reach_the_index_in_batches_and_the_rest_at_the_end() {
    let app = App::closed(&[]);
    let names: Vec<String> = (0..=BATCH_SIZE)
        .map(|index| format!("many/{index}.jpg"))
        .collect();
    for name in &names {
        app.write(name);
    }
    app.open();
    let steps = names.iter().map(|name| app.deleted(name)).collect();
    let mut operation = Operation::new(&app.host, steps);
    for (index, name) in names.iter().enumerate() {
        step(&mut operation, index, || {
            fs::remove_file(app.path(name)).unwrap();
        });
    }
    let left = app.paths().len() - 1;
    assert!((1..BATCH_SIZE).contains(&left), "{left}");
    drop(operation);
    app.assert_matches_disk();
}

#[test]
fn different_changes_of_one_operation_are_written_in_their_order() {
    let app = App::of(&["a.jpg", "b.jpg"]);
    let mut operation = Operation::new(
        &app.host,
        vec![
            app.deleted("a.jpg"),
            app.created("a.jpg"),
            app.deleted("a.jpg"),
        ],
    );
    step(&mut operation, 0, || delete(&app.root.path().join("a.jpg")));
    step(&mut operation, 1, || app.write("a.jpg"));
    step(&mut operation, 2, || delete(&app.root.path().join("a.jpg")));
    drop(operation);
    app.assert_matches_disk();
}

// ---- Черга ----

#[test]
fn a_rename_waits_until_deletions_from_the_folder_are_written() {
    let app = App::of(&FILES);
    let has_waited = waits_for_deletion(&app, &FILES, || app.rename("a", "b").unwrap());
    assert!(has_waited);
    assert!(app.has("b"));
    app.assert_matches_disk();
}

#[test]
fn closing_and_opening_wait_for_the_running_step() {
    let app = App::of(&FILES);
    assert!(waits_for_deletion(&app, &FILES, || app
        .host
        .close()
        .unwrap()));
    app.open();
    app.assert_matches_disk();

    // Крок, що почався без колекції.
    app.host.close().unwrap();
    for file in FILES {
        app.write(file);
    }
    assert!(waits_for_deletion(&app, &FILES, || drop(app.open())));
    app.assert_matches_disk();
}

#[test]
fn closing_writes_what_was_computed_before_waiting() {
    let app = App::of(&["a/0.jpg", "x.jpg"]);
    app.commit("x.jpg", "x", 42);
    let has_waited = waits_for_deletion(&app, &["a/0.jpg"], || {
        thread::scope(|scope| {
            let closing = scope.spawn(|| app.host.close().unwrap());
            for _ in 0..3 {
                if app.element("x.jpg").p_hash.is_some() {
                    break;
                }
                thread::sleep(Duration::from_millis(30));
            }
            assert_eq!(app.element("x.jpg").p_hash, Some(42));
            assert!(!closing.is_finished());
        });
    });
    assert!(has_waited);
}

#[test]
fn a_cancelled_closing_leaves_the_collection_open() {
    let app = App::of(&["a/0.jpg", "x.jpg"]);
    let has_waited = waits_for_deletion(&app, &["a/0.jpg"], || {
        let cancel = Cancel::new();
        cancel.cancel();
        let closed = app.host.close_or_cancel(&cancel);
        assert!(matches!(closed, Err(Error::Cancelled)));
        assert!(app.host.collection().is_some());
    });
    assert!(!has_waited);
    app.create("b.jpg");
    app.assert_matches_disk();
}

#[test]
fn a_step_outside_the_collection_does_not_wait() {
    let app = App::of(&FILES);
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("b").to_str().unwrap().to_owned();
    let has_waited = waits_for_deletion(&app, &FILES, || {
        app.run(app.created(&path), || Ok(fs::create_dir(&path)?))
            .unwrap();
    });
    assert!(!has_waited);
    app.assert_matches_disk();
}

#[test]
fn waiting_is_reported_and_can_be_cancelled() {
    let app = App::of(&["a/0.jpg", "b/1.jpg"]);
    let (paused, wait_paused) = channel();
    let (resume, wait_resume) = channel();
    thread::scope(|scope| {
        let app = &app;
        scope.spawn(move || delete_all(app, &["a/0.jpg"], 0, &paused, &wait_resume));
        wait_paused.recv_timeout(PATIENCE).unwrap();

        let cancel = Cancel::new();
        let mut reported = Vec::new();
        let result = Operation::run(
            &app.host,
            app.deleted("b"),
            &mut |is_waiting| {
                reported.push(is_waiting);
                cancel.cancel();
            },
            &cancel,
            || -> Result<_, Error> { panic!("крок не мав початися") },
        );
        assert!(matches!(&result, Err(error @ Error::Cancelled)
            if error.to_string() == "Operation was cancelled."));
        assert_eq!(reported, [true, false]);
        resume.send(()).unwrap();
    });
    // Хто передумав чекати, той нікого не тримає.
    app.rename("b", "c").unwrap();
    app.assert_matches_disk();
}

#[test]
fn whoever_waits_goes_before_the_next_step_of_a_long_operation() {
    let app = App::of(&["b/1.jpg"]);
    // Копія записується одразу, тож замок відпускається на мить між кроками.
    let steps = ["0.jpg", "1.jpg"].map(|name| app.copied("/nowhere", name));
    let mut operation = Operation::new(&app.host, steps.into());
    let (waiting, wait_waiting) = channel();
    thread::scope(|scope| {
        step(&mut operation, 0, || {
            scope.spawn(|| {
                Operation::run(
                    &app.host,
                    app.moved("b", "c"),
                    &mut |_| waiting.send(()).unwrap(),
                    &Cancel::new(),
                    || {
                        fs::rename(app.path("b"), app.path("c"))?;
                        Ok::<_, Error>(Outcome::Done)
                    },
                )
                .unwrap();
            });
            wait_waiting.recv_timeout(PATIENCE).unwrap();
            app.write("0.jpg");
        });
        let mut is_renamed = false;
        step(&mut operation, 1, || {
            is_renamed = app.has("c");
            app.write("1.jpg");
        });
        assert!(is_renamed);
    });
    app.assert_matches_disk();
}

#[test]
fn a_step_outside_the_collection_does_not_hold_it() {
    let app = App::of(&["a/1.jpg", "b/2.jpg"]);
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("copy.jpg").to_str().unwrap().to_owned();
    // Перенесення на інший том: видалення набираються в пачку, а копіювання між ними довгі.
    let steps = vec![app.deleted("a/1.jpg"), app.copied("b/2.jpg", &path)];
    let mut operation = Operation::new(&app.host, steps);
    step(&mut operation, 0, || {
        delete(&app.root.path().join("a/1.jpg"));
    });
    step(&mut operation, 1, || {
        app.assert_matches_disk();
        thread::scope(|scope| {
            let (done, wait_done) = channel();
            scope.spawn(|| {
                let done = done;
                app.rename("a", "c").unwrap();
                done.send(()).unwrap();
            });
            wait_done.recv_timeout(PATIENCE).unwrap();
        });
    });
    drop(operation);
    app.assert_matches_disk();
}

// ---- Невдачі ----

#[test]
fn a_step_that_panics_is_reconciled_and_releases_the_collection() {
    let app = App::of(&["a/1.jpg", "a/2.jpg"]);
    let result = catch_unwind(AssertUnwindSafe(|| {
        app.run(app.deleted("a"), || {
            fs::remove_file(app.path("a/1.jpg"))?;
            panic!("посеред кроку");
        })
    }));
    assert!(result.is_err());
    app.assert_matches_disk();
    app.rename("a", "b").unwrap();
    app.assert_matches_disk();
}

#[test]
fn a_step_that_fails_midway_leaves_the_index_as_on_disk() {
    let app = App::of(&["src/dir/1.jpg", "src/dir/sub/2.jpg", "src/dir/3.jpg"]);
    // Перенесення на інший том: щось уже скопійовано, щось видалено.
    let mut plan = app.moved("src/dir", "mnt/dir");
    plan.partly = true;
    let result = app.run(plan, || {
        app.write("mnt/dir/1.jpg");
        app.write("mnt/dir/sub/2.jpg");
        fs::remove_file(app.path("src/dir/1.jpg"))?;
        Err(broken())
    });
    assert!(matches!(result, Err(Error::Io(_))));
    app.assert_matches_disk();

    // Крок посеред пачки: решта пачки теж записана.
    let steps = ["mnt/dir/1.jpg", "src/dir", "mnt/dir/sub"].map(|path| app.deleted(path));
    let mut operation = Operation::new(&app.host, steps.into());
    step(&mut operation, 0, || {
        delete(&app.root.path().join("mnt/dir/1.jpg"));
    });
    let result = operation.step(1, &mut |_| (), &Cancel::new(), || {
        fs::remove_file(app.path("src/dir/3.jpg"))?;
        Err(broken())
    });
    assert!(matches!(result, Err(Error::Io(_))));
    step(&mut operation, 2, || {
        delete(&app.root.path().join("mnt/dir/sub"));
    });
    drop(operation);
    app.assert_matches_disk();
}

#[test]
fn a_replaced_file_loses_its_data_even_if_the_copy_breaks() {
    let app = App::of(&["a.jpg"]);
    app.commit("a.jpg", "a", 1);
    let result = app.run(app.copied_over("/nowhere", "a.jpg"), || {
        fs::write(app.path("a.jpg"), "half")?;
        Err(broken())
    });
    assert!(matches!(result, Err(Error::Io(_))));
    assert_eq!(app.element("a.jpg").p_hash, None);
    assert_eq!(app.thumbnail("a.jpg"), None);
}

#[test]
fn a_file_that_could_not_be_replaced_keeps_its_data() {
    let app = App::of(&["a.jpg", "b.jpg"]);
    app.commit("a.jpg", "a", 1);
    app.commit("b.jpg", "b", 2);
    for plan in [
        app.copied_over("b.jpg", "a.jpg"),
        app.moved_over("b.jpg", "a.jpg"),
    ] {
        let result = app.run(plan, || Err(broken()));
        assert!(matches!(result, Err(Error::Io(_))));
        assert_eq!(app.element("a.jpg").p_hash, Some(1));
        assert_eq!(app.thumbnail("a.jpg").as_deref(), Some("a"));
        assert_eq!(app.element("b.jpg").p_hash, Some(2));
    }
    app.assert_matches_disk();
}

#[test]
fn a_move_of_what_is_already_gone_leaves_the_records_of_its_target() {
    for (from, to, file) in [("a.jpg", "b.jpg", "b.jpg"), ("dir", "other", "other/1.jpg")] {
        let app = App::of(&["a.jpg", "b.jpg", "dir/1.jpg", "other/1.jpg"]);
        app.commit(file, "own", 2);
        delete(Path::new(&app.path(from)));
        assert!(app.rename(from, to).is_err());
        assert_eq!(app.element(file).p_hash, Some(2));
        assert_eq!(app.thumbnail(file).as_deref(), Some("own"));
        app.assert_matches_disk();
    }
}

#[test]
fn a_move_to_an_unreadable_place_is_finished_when_it_can_be_read() {
    let app = App::of(&["a.jpg", "closed/b.jpg"]);
    app.commit("a.jpg", "a", 1);
    let id = app.element("a.jpg").id;
    let result = app.run(app.moved("a.jpg", "closed/a.jpg"), || {
        fs::rename(app.path("a.jpg"), app.path("closed/a.jpg"))?;
        app.set_mode("closed", 0o000);
        Err(broken())
    });
    assert!(result.is_err());
    assert_eq!(app.element("a.jpg").id, id);

    app.host.close().unwrap();
    app.set_mode("closed", 0o700);
    app.open();
    app.assert_matches_disk();
    assert_eq!(app.element("closed/a.jpg").id, id);
    assert_eq!(app.journal(), [""; 0]);
}

#[test]
fn a_step_that_changed_nothing_leaves_the_records() {
    let app = App::of(&["dir/a.jpg"]);
    let id = app.element("dir").id;
    Operation::run(
        &app.host,
        app.deleted("dir"),
        &mut |_| (),
        &Cancel::new(),
        || Ok::<_, Error>(Outcome::Nothing),
    )
    .unwrap();
    assert_eq!(app.element("dir").id, id);
    app.assert_matches_disk();
}

#[test]
fn a_path_that_cannot_be_checked_keeps_its_records() {
    let app = App::of(&["2024/x/1.jpg"]);
    let before = app.paths();
    for plan in [
        app.created("2024/x/1.jpg"),
        app.moved("2024/x/1.jpg", "2024/x/2.jpg"),
    ] {
        app.set_mode("2024", 0o400);
        app.run(plan, || Ok(())).unwrap();
        app.set_mode("2024", 0o755);
        assert_eq!(app.paths(), before);
    }
    // Чого не звірено, те чекає наступного відкриття.
    app.host.close().unwrap();
    assert_eq!(
        app.journal(),
        ["2024/x/1.jpg", "2024/x/1.jpg", "2024/x/2.jpg"]
    );
    app.open();
    assert_eq!(app.journal(), [""; 0]);
}

#[test]
fn a_folder_that_was_not_deleted_whole_is_reconciled_before_it_is_renamed() {
    let app = App::of(&["a/1.jpg", "a/2.jpg"]);
    let steps = vec![app.deleted("a"), app.moved("a", "b")];
    let mut operation = Operation::new(&app.host, steps);
    let result = operation.step(0, &mut |_| (), &Cancel::new(), || {
        fs::remove_file(app.path("a/1.jpg"))?;
        Err(broken())
    });
    assert!(matches!(result, Err(Error::Io(_))));
    step(&mut operation, 1, || {
        fs::rename(app.path("a"), app.path("b")).unwrap();
    });
    drop(operation);
    app.assert_matches_disk();
}

// ---- Посилання, що міняються ----

/// Те саме посилання веде вже до іншої теки.
fn relink(app: &App, link: &str, folder: &str) {
    fs::remove_file(app.path(link)).unwrap();
    symlink(app.path(folder), app.path(link)).unwrap();
}

#[test]
fn a_step_that_waited_follows_the_link_as_it_is_now() {
    let app = App::of(&["a/x.jpg", "b/x.jpg"]);
    symlink(app.path("a"), app.path("link")).unwrap();
    let (waiting, wait_waiting) = channel();
    thread::scope(|scope| {
        app.run(app.created("link"), || {
            scope.spawn(|| {
                Operation::run(
                    &app.host,
                    app.deleted("link/x.jpg"),
                    &mut |_| waiting.send(()).unwrap(),
                    &Cancel::new(),
                    || {
                        let mut journal = app.journal();
                        // Операція, на яку чекали, могла ще не прибрати свій рядок.
                        journal.retain(|path| path != "link");
                        assert_eq!(journal, ["b/x.jpg"]);
                        fs::remove_file(app.path("link/x.jpg"))?;
                        Ok::<_, Error>(Outcome::Done)
                    },
                )
                .unwrap();
            });
            wait_waiting.recv_timeout(PATIENCE).unwrap();
            relink(&app, "link", "b");
            Ok(())
        })
        .unwrap();
    });
    assert!(app.has("a/x.jpg"));
    app.assert_matches_disk();
}

#[test]
fn a_step_follows_the_link_changed_by_the_step_before_it() {
    let app = App::of(&["a/1.jpg", "a/2.jpg", "b/2.jpg"]);
    symlink(app.path("a"), app.path("link")).unwrap();
    let steps = vec![
        app.deleted("link/1.jpg"),
        app.created("link"),
        app.deleted("link/2.jpg"),
    ];
    let mut operation = Operation::new(&app.host, steps);
    step(&mut operation, 0, || {
        delete(&app.root.path().join("link/1.jpg"));
    });
    step(&mut operation, 1, || relink(&app, "link", "b"));
    step(&mut operation, 2, || {
        delete(&app.root.path().join("link/2.jpg"));
    });
    drop(operation);
    assert!(app.has("a/2.jpg"));
    app.assert_matches_disk();
}

// ---- Журнал ----

#[test]
fn a_path_changed_twice_is_journaled_as_changed_partly() {
    let app = App::of(&["x/1.jpg"]);
    let steps = vec![app.moved("x", "d"), app.deleted("d")];
    let mut operation = Operation::new(&app.host, steps);
    step(&mut operation, 0, || {
        fs::rename(app.path("x"), app.path("d")).unwrap();
        assert_eq!(
            app.strings("SELECT path || partly FROM pending_changes ORDER BY path"),
            ["d1", "x0"]
        );
    });
}

#[test]
fn the_journal_holds_the_steps_of_a_running_operation_until_the_next_one_or_closing() {
    let app = App::of(&FILES);
    let (paused, wait_paused) = channel();
    let (resume, wait_resume) = channel();
    thread::scope(|scope| {
        let app = &app;
        scope.spawn(move || delete_all(app, &FILES, 1, &paused, &wait_resume));
        wait_paused.recv_timeout(PATIENCE).unwrap();
        assert_eq!(app.journal(), FILES);
        resume.send(()).unwrap();
    });

    app.rename("a", "b").unwrap();
    assert_eq!(app.journal(), ["a", "b"]);
    app.host.close().unwrap();
    assert_eq!(app.journal(), [""; 0]);
}

#[test]
fn opening_reconciles_what_the_journal_left() {
    let app = App::of(&["a/1.jpg", "a/sub/2.jpg", "c/3.jpg", "whole/5.jpg"]);
    app.host.close().unwrap();
    fs::rename(app.path("a"), app.path("b")).unwrap();
    fs::remove_file(app.path("c/3.jpg")).unwrap();
    app.write("c/4.jpg");
    app.database()
        .execute_batch(
            "INSERT INTO pending_changes (op_id, path, partly)
             VALUES (7, 'a', 0), (7, 'b', 0), (9, 'c', 1), (9, 'c/3.jpg', 0)",
        )
        .unwrap();
    app.open();
    assert_eq!(app.journal(), [""; 0]);
    app.assert_matches_disk();
}

#[test]
fn what_could_not_be_reconciled_stays_in_the_journal_apart_from_new_operations() {
    let app = App::of(&["a/x/1.jpg", "b.jpg"]);
    app.host.close().unwrap();
    app.database()
        .execute_batch(
            "INSERT INTO pending_changes (op_id, path, partly)
             VALUES (9000000000000000000, 'a/x/1.jpg', 0)",
        )
        .unwrap();
    app.set_mode("a", 0o000);
    app.open();
    app.rename("b.jpg", "c.jpg").unwrap();
    app.host.close().unwrap();
    app.set_mode("a", 0o755);
    assert_eq!(app.journal(), ["a/x/1.jpg"]);

    fs::remove_file(app.path("a/x/1.jpg")).unwrap();
    app.open();
    assert_eq!(app.journal(), [""; 0]);
    app.assert_matches_disk();
}

#[test]
fn the_next_chunk_of_the_journal_keeps_the_steps_before_it() {
    let app = App::of(&["many/a.jpg"]);
    let steps = (0..=JOURNAL_CHUNK)
        .map(|index| app.created(&format!("many/{index}.jpg")))
        .collect();
    let mut operation = Operation::new(&app.host, steps);
    for (index, count) in [(0, JOURNAL_CHUNK), (JOURNAL_CHUNK, JOURNAL_CHUNK + 1)] {
        step(&mut operation, index, || {
            assert_eq!(app.journal().len(), count);
        });
    }
}

#[test]
fn the_journal_follows_a_collection_that_was_opened_again() {
    let app = App::of(&["a/x.jpg"]);
    let steps = ["a/0.jpg", "a/1.jpg"].map(|name| app.copied("/nowhere", name));
    let mut operation = Operation::new(&app.host, steps.into());
    step(&mut operation, 0, || app.write("a/0.jpg"));
    app.host.close().unwrap();
    app.open();
    assert_eq!(app.journal(), [""; 0]);
    step(&mut operation, 1, || assert_eq!(app.journal(), ["a/1.jpg"]));
}

// ---- Відмови ----

#[test]
fn the_service_folder_the_root_and_what_is_above_it_cannot_be_changed() {
    let app = App::of(&["a/1.jpg"]);
    let above = app
        .root
        .path()
        .parent()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    symlink(&above, app.path("up")).unwrap();
    let name = app.root.path().file_name().unwrap().to_str().unwrap();
    let root_through_link = app.path(&format!("up/{name}"));

    for (path, is_data) in [
        (app.path(".collection"), true),
        (app.path(".collection/x"), true),
        (format!("{root_through_link}/.collection/x"), true),
        (app.path(""), false),
        (root_through_link.clone(), false),
        (above, false),
        ("/".to_owned(), false),
    ] {
        let result = app.run(app.moved("a", &path), || panic!("крок не мав початися"));
        match result {
            Err(Error::HoldsData(refused)) => assert!(is_data && refused == path, "{path}"),
            Err(Error::HoldsCollection(refused)) => assert!(!is_data && refused == path, "{path}"),
            other => panic!("{path}: {other:?}"),
        }
    }
    assert_eq!(app.journal(), [""; 0]);

    // Файл колекції за шляхом через посилання і саме посилання змінювати можна.
    app.delete(&format!("up/{name}/a/1.jpg")).unwrap();
    app.rename("up", "up2").unwrap();
    app.assert_matches_disk();
}

#[test]
fn a_refused_step_does_not_stop_the_others() {
    let app = App::of(&["a.jpg", "b.jpg"]);
    let paths = ["a.jpg", ".collection", "b.jpg"];
    let steps = paths.iter().map(|path| app.deleted(path)).collect();
    let mut operation = Operation::new(&app.host, steps);
    for (index, path) in paths.iter().enumerate() {
        let result = operation.step(index, &mut |_| (), &Cancel::new(), || {
            fs::remove_file(app.path(path))?;
            Ok::<_, Error>(Outcome::Done)
        });
        assert_eq!(result.is_err(), index == 1);
    }
    drop(operation);
    assert_eq!(app.paths(), [""; 0]);
}
