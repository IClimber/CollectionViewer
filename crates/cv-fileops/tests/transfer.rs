//! Копіювання й перенесення: однойменні елементи, злиття тек, скасування й повтор. Усе
//! відбувається у відкритій колекції, і після кожної дії вона має збігатися з диском.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::cell::Cell;
use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::sync::mpsc;
use std::thread;

use common::{Desk, assert_ok, tree};
use cv_collection::operation::{Change, Operation, Outcome, StepPlan, WAITING_MESSAGE};
use cv_core::cancel::Cancel;
use cv_fileops::error::Error;
use cv_fileops::operation::Context;
use cv_fileops::transfer::{Conflict, Transfer};

const NOTHING: [&str; 0] = [];

#[test]
fn a_copy_is_undone_and_repeated() {
    let desk = Desk::of(&["src/a.txt=alpha", "src/dir/b {#t}.txt=beta", "dst/"]);
    let files = ["a.txt=alpha", "dir/b {#t}.txt=beta"];

    let mut copy = desk.copy(&["src/a.txt", "src/dir"], "dst", Conflict::KeepBoth);
    assert_eq!(desk.tree("dst"), files);
    assert_eq!(desk.tree("src"), files);

    desk.undo(&mut copy);
    assert_eq!(desk.tree("dst"), NOTHING);
    assert_eq!(desk.tree("src"), files);

    desk.redo(&mut copy);
    assert_eq!(desk.tree("dst"), files);
}

#[test]
fn a_move_is_undone_and_repeated_and_keeps_what_the_collection_knows() {
    let desk = Desk::of(&["src/a.txt=alpha", "src/dir/b {#t}.txt=beta", "dst/"]);
    let files = ["a.txt=alpha", "dir/b {#t}.txt=beta"];
    let id = desk.app.element("src/dir/b {#t}.txt").id;

    let mut moved = desk.move_(&["src/a.txt", "src/dir"], "dst", Conflict::KeepBoth);
    assert_eq!(desk.tree("dst"), files);
    assert_eq!(desk.tree("src"), NOTHING);
    assert_eq!(desk.app.element("dst/dir/b {#t}.txt").id, id);

    desk.undo(&mut moved);
    assert_eq!(desk.tree("dst"), NOTHING);
    assert_eq!(desk.tree("src"), files);

    desk.redo(&mut moved);
    assert_eq!(desk.tree("dst"), files);
    assert_eq!(desk.app.element("dst/dir/b {#t}.txt").id, id);
}

#[test]
fn a_copy_into_the_same_folder_is_a_duplicate() {
    let desk = Desk::of(&["src/a {#t}.txt=alpha", "src/dir/b.txt=beta"]);
    let sources = ["src/a {#t}.txt", "src/dir"];
    let transfer = desk.transfer(false, &sources, "src");
    assert_eq!(transfer.conflicts().unwrap(), NOTHING);

    desk.copy(&sources, "src", Conflict::Skip);
    assert_eq!(
        desk.tree("src"),
        [
            "a - Copy {#t}.txt=alpha",
            "a {#t}.txt=alpha",
            "dir - Copy/b.txt=beta",
            "dir/b.txt=beta"
        ]
    );
}

#[test]
fn a_move_into_the_same_folder_is_refused() {
    let desk = Desk::of(&["src/a.txt", "other/b.txt"]);
    let transfer = desk.transfer(true, &["src/a.txt"], "src");
    assert!(matches!(transfer.conflicts(), Err(Error::AlreadyThere)));
    let plan = transfer.plan(Conflict::KeepBoth, &desk.cancel);
    assert!(matches!(plan, Err(Error::AlreadyThere)));

    // З результатів пошуку: одне вже там, а друге ще ні.
    desk.move_(&["src/a.txt", "other/b.txt"], "src", Conflict::KeepBoth);
    assert_eq!(desk.tree("src"), ["a.txt=x", "b.txt=x"]);

    let nothing = desk.transfer(false, &[], "src");
    assert!(matches!(nothing.conflicts(), Err(Error::NothingToTransfer)));
}

#[test]
fn a_folder_does_not_go_into_itself_even_through_a_link() {
    let desk = Desk::of(&["dir/sub/a.txt", "directory/"]);
    symlink(desk.path("dir/sub"), desk.path("link")).unwrap();
    for (moves, directory) in [
        (false, "dir"),
        (true, "dir"),
        (true, "dir/sub"),
        (false, "link"),
        (true, "link"),
    ] {
        let transfer = desk.transfer(moves, &["dir"], directory);
        assert!(matches!(transfer.conflicts(), Err(Error::IntoItself)));
        let plan = transfer.plan(Conflict::Replace, &desk.cancel);
        assert!(matches!(plan, Err(Error::IntoItself)), "{directory}");
    }
    // Саме посилання можна перенести й туди, куди воно веде.
    desk.move_(&["link"], "dir/sub", Conflict::Skip);
    assert!(desk.app.has("dir/sub/link/a.txt"));
    desk.move_(&["dir"], "directory", Conflict::Skip);
    assert!(desk.app.has("directory/dir/sub/a.txt"));
}

#[test]
fn a_file_is_not_replaced_by_itself_through_a_link() {
    let desk = Desk::of(&["src/a.txt=alpha"]);
    symlink(desk.path("src"), desk.path("link")).unwrap();
    let transfer = desk.transfer(true, &["src/a.txt"], "link");
    assert!(matches!(transfer.conflicts(), Err(Error::AlreadyThere)));

    desk.copy(&["src/a.txt"], "link", Conflict::Replace);
    assert_eq!(desk.tree("src"), ["a - Copy.txt=alpha", "a.txt=alpha"]);
}

#[test]
fn elements_from_different_folders_go_into_the_destination() {
    for moves in [false, true] {
        let desk = Desk::of(&["root/a/x.txt=x", "root/b/y.txt=y"]);
        let transfer = desk.transfer(moves, &["root/a/x.txt", "root/b/y.txt"], "root");
        desk.run(transfer.plan(Conflict::KeepBoth, &desk.cancel).unwrap());
        assert!(desk.app.has("root/x.txt") && desk.app.has("root/y.txt"));
        assert_eq!(desk.app.has("root/a/x.txt"), !moves);
        assert_eq!(desk.app.has("root/b/y.txt"), !moves);
    }
}

#[test]
fn a_conflict_is_a_name_taken_in_the_destination_or_by_another_element() {
    let desk = Desk::closed(&[
        "src/taken.txt",
        "src/free.txt",
        "src/dir/x.txt",
        "other/free.txt",
        "dst/taken.txt",
        "dst/dir/y.txt",
        "dst/own.txt",
    ]);
    let transfer = desk.transfer(
        false,
        &[
            "src/taken.txt",
            "src/free.txt",
            "src/dir",
            "other/free.txt",
            "dst/own.txt",
        ],
        "dst",
    );
    assert_eq!(
        transfer.conflicts().unwrap(),
        ["taken.txt", "dir", "free.txt"]
    );
}

#[test]
fn skipped_elements_stay_where_they_are() {
    let desk = Desk::of(&[
        "src/taken.txt=new",
        "src/free.txt=free",
        "dst/taken.txt=old",
    ]);
    desk.move_(&["src/taken.txt", "src/free.txt"], "dst", Conflict::Skip);
    assert_eq!(desk.tree("dst"), ["free.txt=free", "taken.txt=old"]);
    assert_eq!(desk.tree("src"), ["taken.txt=new"]);

    let skipped = desk.move_(&["src/taken.txt"], "dst", Conflict::Skip);
    assert!(!skipped.can_undo());
}

#[test]
fn a_number_for_keeping_both_goes_before_the_tags() {
    let desk = Desk::of(&[
        "src/photo {#sea}.jpg=new",
        "src/docs/a.txt=new",
        "dst/photo {#sea}.jpg=old",
        "dst/docs/a.txt=old",
        "dst/docs (2)/keep.txt",
    ]);
    let before = desk.tree("dst");
    let mut copy = desk.copy(
        &["src/photo {#sea}.jpg", "src/docs"],
        "dst",
        Conflict::KeepBoth,
    );
    assert_eq!(
        desk.tree("dst"),
        [
            "docs (2)/keep.txt=x",
            "docs (3)/a.txt=new",
            "docs/a.txt=old",
            "photo (2) {#sea}.jpg=new",
            "photo {#sea}.jpg=old"
        ]
    );
    desk.undo(&mut copy);
    assert_eq!(desk.tree("dst"), before);
}

#[test]
fn a_replaced_file_is_not_brought_back() {
    let desk = Desk::of(&["src/a.txt=new", "dst/a.txt=old"]);
    let mut copy = desk.copy(&["src/a.txt"], "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst"), ["a.txt=new"]);
    desk.undo(&mut copy);
    assert_eq!(desk.tree("dst"), NOTHING);
    // Під час повтору замінювати вже нічого.
    desk.redo(&mut copy);
    assert_eq!(desk.tree("dst"), ["a.txt=new"]);

    desk.write("dst/a.txt=old");
    let mut moved = desk.move_(&["src/a.txt"], "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst"), ["a.txt=new"]);
    assert_eq!(desk.tree("src"), NOTHING);
    desk.undo(&mut moved);
    assert_eq!(desk.tree("dst"), NOTHING);
    assert_eq!(desk.tree("src"), ["a.txt=new"]);
}

#[test]
fn nothing_is_deleted_for_an_element_that_has_disappeared() {
    let desk = Desk::of(&["src/a.txt=new", "dst/a.txt=old"]);
    for moves in [false, true] {
        let transfer = desk.transfer(moves, &["src/a.txt"], "dst");
        let mut operation = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
        fs::rename(desk.path("src/a.txt"), desk.path("away")).unwrap();
        assert_eq!(operation.run(&desk.context()).len(), 1);
        assert!(!operation.can_undo());
        assert_eq!(desk.tree("dst"), ["a.txt=old"]);
        fs::rename(desk.path("away"), desk.path("src/a.txt")).unwrap();
        desk.sync();
    }
}

#[test]
fn a_file_stays_until_its_replacement_is_whole() {
    for moves in [false, true] {
        for reports in 1..20 {
            let desk = Desk::of(&["src/a.jpg=new", "dst/a.jpg=old"]);
            desk.app.commit("dst/a.jpg", "old thumbnail", 7);
            // p_hash чекає в пам'яті; цей запис заносить його в базу.
            desk.sync();
            fs::create_dir(desk.other("src")).unwrap();
            fs::write(desk.other("src/a.jpg"), "new").unwrap();
            let transfer = Transfer {
                sources: vec![desk.other("src/a.jpg")],
                ..desk.transfer(moves, &[], "dst")
            };
            let mut operation = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
            cancelled_after(&desk, reports, |context| operation.run(context));
            desk.check();
            let is_replaced = operation.can_undo();
            let expected = if is_replaced {
                "a.jpg=new"
            } else {
                "a.jpg=old"
            };
            assert_eq!(desk.tree("dst"), [expected]);
            let p_hash = desk.app.element("dst/a.jpg").p_hash;
            assert_eq!(p_hash, (!is_replaced).then_some(7), "{moves} {reports}");
        }
    }

    let desk = Desk::of(&["src/a.txt=new", "dst/a.txt=old"]);
    desk.app.commit("dst/a.txt", "old thumbnail", 7);
    // Файл не читається, а з теки нічого не забрати.
    for (moves, path, mode) in [(false, "src/a.txt", 0o000), (true, "src", 0o500)] {
        fs::set_permissions(desk.path(path), Permissions::from_mode(mode)).unwrap();
        let transfer = desk.transfer(moves, &["src/a.txt"], "dst");
        let mut operation = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
        assert_eq!(operation.run(&desk.context()).len(), 1);
        fs::set_permissions(desk.path(path), Permissions::from_mode(0o700)).unwrap();
        desk.check();
        assert_eq!(desk.tree("dst"), ["a.txt=old"]);
        assert_eq!(desk.app.element("dst/a.txt").p_hash, Some(7));
    }
}

/// Так заміна однакова на кожному томі: файл без назви вміють тримати не всі.
#[test]
fn a_replacement_is_written_beside_the_old_file() {
    let desk = Desk::of(&["src/a.txt=new", "dst/a.txt=old"]);
    let transfer = desk.transfer(false, &["src/a.txt"], "dst");
    let mut operation = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
    let seen = Cell::new(false);
    let context = Context {
        report: &|_, _| {
            let files = desk.tree("dst");
            if files.len() == 2 {
                assert!(files[0].starts_with('.'), "{files:?}");
                assert_eq!(files[1], "a.txt=old");
                seen.set(true);
            }
        },
        ..desk.context()
    };
    assert_ok(&operation.run(&context));
    assert!(seen.get());
    assert_eq!(desk.tree("dst"), ["a.txt=new"]);
}

#[test]
fn a_file_is_not_replaced_by_a_link_that_leads_to_it() {
    let desk = Desk::of(&["src/", "dst/a.txt=data", "dst/b.txt=data"]);
    symlink("../dst/a.txt", desk.path("src/a.txt")).unwrap();
    // Через ще одне посилання й теку за посиланням.
    symlink("dst", desk.path("folder")).unwrap();
    symlink("../folder/b.txt", desk.path("src/middle")).unwrap();
    symlink("middle", desk.path("src/b.txt")).unwrap();
    let before = desk.tree("");
    for moves in [false, true] {
        let transfer = desk.transfer(moves, &["src/a.txt", "src/b.txt"], "dst");
        let mut operation = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
        let errors = operation.run(&desk.context());
        assert!(
            matches!(&errors[..], [Error::OntoItself(_), Error::OntoItself(_)]),
            "{errors:?}"
        );
        desk.check();
        assert_eq!(desk.tree(""), before);
    }
}

#[test]
fn one_file_under_two_names_is_moved_onto_itself() {
    let desk = Desk::of(&["src/", "dst/a.txt=data"]);
    fs::hard_link(desk.path("dst/a.txt"), desk.path("src/a.txt")).unwrap();
    desk.sync();
    desk.move_(&["src/a.txt"], "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst"), ["a.txt=data"]);
    assert_eq!(desk.tree("src"), NOTHING);
}

#[test]
fn an_undo_continued_after_a_stop_is_repeated_in_the_right_order() {
    for reports in 1..12 {
        let desk = Desk::of(&["src/d/x=1", "src/d/y=2", "dst/d/z=3"]);
        let before = desk.tree("");
        let mut moved = desk.move_(&["src/d"], "dst", Conflict::Replace);
        let after = desk.tree("");
        cancelled_after(&desk, reports, |context| moved.undo(context));
        desk.undo(&mut moved);
        assert_eq!(desk.tree(""), before);
        desk.redo(&mut moved);
        assert_eq!(desk.tree(""), after, "{reports}");
    }
}

#[test]
fn moved_folders_are_merged_and_undo_brings_the_moved_one_back() {
    let desk = Desk::of(&[
        "src/docs/a.txt=new a",
        "src/docs/new.txt=new",
        "src/docs/sub/b.txt=new b",
        "src/docs/sub/deep/c.txt=c",
        "dst/docs/a.txt=old a",
        "dst/docs/keep.txt=keep",
        "dst/docs/sub/b.txt=old b",
        "dst/docs/sub/other.txt=other",
    ]);
    let source = desk.tree("src");
    let merged = [
        "a.txt=new a",
        "keep.txt=keep",
        "new.txt=new",
        "sub/b.txt=new b",
        "sub/deep/c.txt=c",
        "sub/other.txt=other",
    ];
    let mut moved = desk.move_(&["src/docs"], "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst/docs"), merged);
    assert!(!desk.app.has("src/docs"));

    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), source);
    assert_eq!(
        desk.tree("dst/docs"),
        ["keep.txt=keep", "sub/other.txt=other"]
    );

    desk.redo(&mut moved);
    assert_eq!(desk.tree("dst/docs"), merged);
    assert!(!desk.app.has("src/docs"));
}

#[test]
fn undo_of_a_merged_copy_removes_only_the_copies() {
    let desk = Desk::of(&[
        "src/docs/a.txt=a",
        "src/docs/sub/b.txt=b",
        "dst/docs/keep.txt=k",
    ]);
    let mut copy = desk.copy(&["src/docs"], "dst", Conflict::Replace);
    assert_eq!(
        desk.tree("dst/docs"),
        ["a.txt=a", "keep.txt=k", "sub/b.txt=b"]
    );
    assert_eq!(desk.tree("src/docs"), ["a.txt=a", "sub/b.txt=b"]);
    desk.undo(&mut copy);
    assert_eq!(desk.tree("dst/docs"), ["keep.txt=k"]);
}

#[test]
fn a_folder_keeps_what_could_not_be_moved_out_of_it() {
    let desk = Desk::of(&["src/docs/a.txt=a", "src/docs/b.txt=b", "dst/docs/"]);
    let transfer = desk.transfer(true, &["src/docs"], "dst");
    let mut moved = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();
    desk.write("dst/docs/a.txt=came later");
    let errors = moved.run(&desk.context());
    assert!(
        matches!(&errors[..], [Error::AlreadyExists(_)]),
        "{errors:?}"
    );
    assert_eq!(desk.tree("src"), ["docs/a.txt=a"]);
    desk.sync();

    // Теку не видаляли, тож і створювати її скасуванню не треба.
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["docs/a.txt=a", "docs/b.txt=b"]);
}

#[test]
fn a_file_and_a_folder_of_one_name_and_links_to_folders_are_kept_both() {
    let desk = Desk::of(&[
        "src/name=file",
        "src/dir/a.txt=a",
        "dst/name/inside.txt",
        "real/",
    ]);
    symlink(desk.path("real"), desk.path("dst/dir")).unwrap();
    desk.copy(&["src/name", "src/dir"], "dst", Conflict::Replace);
    assert_eq!(
        desk.tree("dst"),
        [
            "dir (2)/a.txt=a".to_owned(),
            format!("dir -> {}", desk.path("real")),
            "name (2)=file".to_owned(),
            "name/inside.txt=x".to_owned(),
        ]
    );
    assert_eq!(desk.tree("real"), NOTHING);
}

#[test]
fn an_operation_does_not_replace_what_it_placed_itself() {
    let desk = Desk::of(&["a/x.txt=from a", "b/x.txt=from b", "dst/"]);
    let sources = ["a/x.txt", "b/x.txt"];
    let conflicts = desk.transfer(false, &sources, "dst").conflicts();
    assert_eq!(conflicts.unwrap(), ["x.txt"]);
    desk.copy(&sources, "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst"), ["x (2).txt=from b", "x.txt=from a"]);
}

#[test]
fn a_failed_step_does_not_stop_the_rest_and_the_done_part_is_undone() {
    let desk = Desk::of(&["src/a.txt", "src/c.txt", "dst/"]);
    let transfer = desk.transfer(true, &["src/a.txt", "src/missing.txt", "src/c.txt"], "dst");
    let mut moved = transfer.plan(Conflict::KeepBoth, &desk.cancel).unwrap();
    assert_eq!(moved.run(&desk.context()).len(), 1);
    desk.check();
    assert_eq!(desk.tree("dst"), ["a.txt=x", "c.txt=x"]);
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["a.txt=x", "c.txt=x"]);
    assert_eq!(desk.tree("dst"), NOTHING);
}

#[test]
fn what_could_not_be_undone_can_be_undone_later() {
    let desk = Desk::of(&["src/a.txt=a", "src/b.txt=b", "dst/"]);
    let mut moved = desk.move_(&["src/a.txt", "src/b.txt"], "dst", Conflict::Skip);
    desk.write("src/a.txt=in the way");
    desk.sync();
    let errors = moved.undo(&desk.context());
    assert!(
        matches!(&errors[..], [Error::AlreadyExists(_)]),
        "{errors:?}"
    );
    assert_eq!(desk.tree("src"), ["a.txt=in the way", "b.txt=b"]);

    fs::remove_file(desk.path("src/a.txt")).unwrap();
    desk.sync();
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["a.txt=a", "b.txt=b"]);
    desk.redo(&mut moved);
    assert_eq!(desk.tree("dst"), ["a.txt=a", "b.txt=b"]);
}

/// Виконує операцію, яку посередині просять зупинитися: про інші помилки вона не каже.
fn cancelled_after(desk: &Desk, reports: u32, work: impl FnOnce(&Context<'_>) -> Vec<Error>) {
    let (errors, is_cancelled) = desk.cancelled_after(reports, work);
    if is_cancelled {
        assert!(
            errors.len() <= 1 && errors.iter().all(Error::is_cancelled),
            "{errors:?}"
        );
    } else {
        assert_ok(&errors);
    }
}

#[test]
fn a_cancelled_operation_leaves_whole_elements_and_undoes_what_was_done() {
    for moves in [false, true] {
        for reports in 1..20 {
            let desk = Desk::of(&[
                "src/a.txt=a",
                "src/d/b.txt=b",
                "src/d/c.txt=c",
                "src/e.txt=e",
            ]);
            let before = desk.tree("src");
            let transfer = Transfer {
                directory: desk.other(""),
                ..desk.transfer(moves, &["src/a.txt", "src/d", "src/e.txt"], "")
            };
            let mut operation = transfer.plan(Conflict::Skip, &desk.cancel).unwrap();
            cancelled_after(&desk, reports, |context| operation.run(context));
            desk.check();

            // Кожен елемент або весь на новому місці, або весь на старому.
            let there = tree(&desk.other(""));
            assert_ne!(
                there.contains(&"d/b.txt=b".to_owned()),
                !there.contains(&"d/c.txt=c".to_owned())
            );
            if moves {
                let mut everything = [there, desk.tree("src")].concat();
                everything.sort();
                assert_eq!(everything, before);
            } else {
                assert_eq!(desk.tree("src"), before);
            }
            desk.undo(&mut operation);
            assert_eq!(desk.tree("src"), before);
            assert_eq!(tree(&desk.other("")), NOTHING);
        }
    }
}

/// Скопійоване чекає, доки можна буде видалити оригінал у колекції, а тоді його скасовують.
#[test]
fn a_move_out_cancelled_before_the_original_is_deleted_loses_nothing() {
    for (old, left) in [(None, vec![]), (Some("old"), vec!["a.txt=new"])] {
        let desk = Desk::of(&["src/a.txt=new"]);
        if let Some(old) = old {
            fs::write(desk.other("a.txt"), old).unwrap();
        }
        let transfer = Transfer {
            directory: desk.other(""),
            ..desk.transfer(true, &["src/a.txt"], "")
        };
        let mut moved = transfer.plan(Conflict::Replace, &desk.cancel).unwrap();

        let (host, busy) = (&desk.app.host, desk.path("busy"));
        let (entered, has_entered) = mpsc::channel();
        let (release, is_released) = mpsc::channel::<()>();
        let errors = thread::scope(|scope| {
            scope.spawn(move || {
                let plan = StepPlan {
                    change: Change::Created(busy),
                    partly: false,
                };
                Operation::run(host, plan, &mut |_| (), &Cancel::new(), || {
                    entered.send(()).unwrap();
                    let _ = is_released.recv();
                    Ok::<_, cv_collection::error::Error>(Outcome::Nothing)
                })
            });
            has_entered.recv().unwrap();
            let report = |_: Option<f64>, text: &str| {
                if text == WAITING_MESSAGE {
                    desk.cancel.cancel();
                }
            };
            let errors = moved.run(&Context {
                report: &report,
                ..desk.context()
            });
            drop(release);
            errors
        });
        assert!(errors.iter().all(Error::is_cancelled), "{errors:?}");
        assert!(desk.cancel.is_cancelled());
        desk.check();
        assert_eq!(tree(&desk.other("")), left);
        assert_eq!(desk.tree("src"), ["a.txt=new"]);
    }
}

#[test]
fn an_operation_cancelled_before_it_starts_changes_nothing() {
    let desk = Desk::of(&["a.txt", "dst/"]);
    let mut copy = desk.copy(&["a.txt"], "dst", Conflict::Skip);
    let cancel = Cancel::new();
    cancel.cancel();
    let context = Context {
        cancel: &cancel,
        ..desk.context()
    };
    let errors = copy.undo(&context);
    assert!(errors[0].is_cancelled());
    assert_eq!(errors[0].to_string(), "Deleting cancelled: 0 of 1 done");
    assert_eq!(desk.tree("dst"), ["a.txt=x"]);
    desk.undo(&mut copy);

    let transfer = desk.transfer(false, &["a.txt"], "dst");
    let plan = transfer.plan(Conflict::Skip, &cancel);
    assert!(matches!(plan, Err(Error::Cancelled)));
}

#[test]
fn a_cancelled_operation_keeps_what_is_done_and_tells_how_much() {
    let desk = Desk::of(&["a.txt", "b.txt", "c.txt", "dst/"]);
    let cancel = Cancel::new();
    let copy = desk.transfer(false, &["a.txt", "b.txt", "c.txt"], "dst");
    let mut copy = copy.plan(Conflict::Skip, &cancel).unwrap();
    let context = Context {
        cancel: &cancel,
        report: &|_, item| {
            if item.contains("Copying") && item.contains("b.txt") {
                cancel.cancel();
            }
        },
        ..desk.context()
    };
    let errors = copy.run(&context);
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].to_string(), "Copying cancelled: 1 of 3 done");
    assert_eq!(desk.tree("dst"), ["a.txt=x"]);
    desk.undo(&mut copy);
    assert_eq!(desk.tree("dst"), NOTHING);
}

#[test]
fn a_move_to_another_volume_and_back_copies_everything() {
    let desk = Desk::of(&["src/a {#t}.txt=a", "src/d/b.txt=b", "in/"]);
    let before = desk.tree("src");
    let out = Transfer {
        directory: desk.other(""),
        ..desk.transfer(true, &["src/a {#t}.txt", "src/d"], "")
    };
    let mut out = desk.run(out.plan(Conflict::Skip, &desk.cancel).unwrap());
    assert_eq!(tree(&desk.other("")), before);
    assert_eq!(desk.tree("src"), NOTHING);

    let into = Transfer {
        sources: vec![desk.other("a {#t}.txt"), desk.other("d")],
        ..desk.transfer(true, &[], "in")
    };
    let mut into = desk.run(into.plan(Conflict::Skip, &desk.cancel).unwrap());
    assert_eq!(desk.tree("in"), before);
    assert_eq!(tree(&desk.other("")), NOTHING);

    desk.undo(&mut into);
    desk.undo(&mut out);
    assert_eq!(desk.tree("src"), before);
}

#[test]
fn a_move_to_another_volume_leaves_what_came_or_changed_meanwhile() {
    let files = ["d/a.txt=a", "d/empty.txt=", "d/sub/b.txt=b"];
    for out in [true, false] {
        let desk = Desk::of(&["src/", "in/", "real/r.txt=r"]);
        let (from, to) = if out {
            (desk.path("src"), desk.other(""))
        } else {
            (desk.other(""), desk.path("in"))
        };
        for file in files {
            let (path, text) = file.split_once('=').unwrap();
            let path = Path::new(&from).join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        symlink(desk.path("real"), format!("{from}/d/link")).unwrap();
        desk.sync();
        let transfer = Transfer {
            sources: vec![format!("{from}/d")],
            directory: to.clone(),
            moves: true,
        };
        let mut moved = transfer.plan(Conflict::Skip, &desk.cancel).unwrap();
        let is_changed = Cell::new(false);
        let context = Context {
            report: &|_, _| {
                // Скопійовано все, а оригінал ще цілий.
                let is_copied = ["a.txt", "empty.txt", "sub/b.txt", "link/r.txt"]
                    .iter()
                    .all(|file| Path::new(&format!("{to}/d/{file}")).exists());
                if is_copied && !is_changed.replace(true) {
                    fs::write(format!("{from}/d/a.txt"), "edited").unwrap();
                    fs::write(format!("{from}/d/sub/new.txt"), "new").unwrap();
                    fs::create_dir(format!("{from}/d/new")).unwrap();
                }
            },
            ..desk.context()
        };
        let errors = moved.run(&context);
        assert!(is_changed.get());
        assert!(
            matches!(&errors[..], [Error::OriginalLeft { error: None, .. }]),
            "{errors:?}"
        );
        desk.sync();
        desk.check();
        assert_eq!(
            tree(&from),
            ["d/a.txt=edited", "d/new/", "d/sub/new.txt=new"]
        );
        // Що саме прочиталося зі зміненого файла, залежить від миті.
        let mut copied = tree(&to);
        assert!(copied.remove(0).starts_with("d/a.txt="));
        assert_eq!(copied, ["d/empty.txt=", "d/link/r.txt=r", "d/sub/b.txt=b"]);
        assert_eq!(desk.tree("real"), ["r.txt=r"]);
    }
}

#[test]
fn a_file_changed_while_it_moves_to_another_volume_stays() {
    let desk = Desk::of(&["src/a.txt=a", "src/b.txt=b"]);
    let transfer = Transfer {
        directory: desk.other(""),
        ..desk.transfer(true, &["src/a.txt", "src/b.txt"], "")
    };
    let mut moved = transfer.plan(Conflict::Skip, &desk.cancel).unwrap();
    let copy = desk.other("a.txt");
    let context = Context {
        report: &|_, _| {
            if fs::read_to_string(&copy).is_ok_and(|text| text == "a") {
                fs::write(desk.path("src/a.txt"), "edited").unwrap();
            }
        },
        ..desk.context()
    };
    let errors = moved.run(&context);
    let text = format!(
        "\"{}\" was copied to \"{copy}\", but what has changed in it meanwhile is still in the \
         old place.",
        desk.path("src/a.txt")
    );
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].to_string(), text);
    desk.check();
    assert_eq!(desk.tree("src"), ["a.txt=edited"]);
    assert!(tree(&desk.other("")).contains(&"b.txt=b".to_owned()));
    // Решта перенеслася і повертається.
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["a.txt=edited", "b.txt=b"]);
}

#[test]
fn a_move_within_the_collection_to_another_volume_keeps_what_it_knows() {
    let desk = Desk::of(&["src/a.txt=a"]);
    // Колекція, частина якої лежить на іншому томі, буває лише з точкою монтування, а тут її
    // зображає корінь: колекція — на іншому томі, елемент — теж у ній через посилання.
    let id = desk.app.element("src/a.txt").id;
    symlink(desk.other(""), desk.path("mount")).unwrap();
    let mut moved = desk.move_(&["src/a.txt"], "mount", Conflict::Skip);
    assert_eq!(tree(&desk.other("")), ["a.txt=a"]);
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["a.txt=a"]);
    // Поза колекцією її запис не зберігається, тож це новий елемент.
    assert_ne!(desk.app.element("src/a.txt").id, id);
}

#[test]
fn the_open_collection_and_its_data_cannot_be_moved_away() {
    let desk = Desk::of(&["a.txt"]);
    let root = desk.path("");
    let sources = [root.clone(), desk.path(".collection")];
    for source in sources {
        let transfer = Transfer {
            sources: vec![source],
            directory: desk.other(""),
            moves: true,
        };
        let mut moved = transfer.plan(Conflict::Skip, &desk.cancel).unwrap();
        let errors = moved.run(&desk.context());
        assert!(matches!(&errors[..], [Error::Collection(_)]), "{errors:?}");
        // Відмовлено ще до копіювання.
        assert_eq!(tree(&desk.other("")), NOTHING);
    }
    desk.check();
}

#[test]
fn without_a_collection_everything_works_the_same_and_hidden_files_go_too() {
    let desk = Desk::closed(&["src/d/a.txt=a", "src/d/.hidden=h", "dst/d/a.txt=old"]);
    let mut moved = desk.move_(&["src/d"], "dst", Conflict::Replace);
    assert_eq!(desk.tree("dst"), ["d/.hidden=h", "d/a.txt=a"]);
    assert_eq!(desk.tree("src"), NOTHING);
    desk.undo(&mut moved);
    assert_eq!(desk.tree("src"), ["d/.hidden=h", "d/a.txt=a"]);
}
