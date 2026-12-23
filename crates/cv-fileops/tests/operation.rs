//! Створення, перейменування, посилання, кошик, видалення й історія скасувань.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use common::{Desk, assert_ok};
use cv_core::cancel::Cancel;
use cv_fileops::error::Error;
use cv_fileops::operation::{Context, FileOperation, save_new_file};
use cv_fileops::transfer::Conflict;
use cv_fileops::undo::{Attempt, UndoHistory};

const NOTHING: [&str; 0] = [];

/// Скасовує останню операцію, від чого нічого не мало б пропасти.
fn undo(history: &mut UndoHistory, context: &Context<'_>) -> Vec<Error> {
    match history.undo(&[], context).unwrap() {
        Attempt::Done(errors) => errors,
        Attempt::NeedsConsent(lost) => panic!("питає про {lost:?}"),
    }
}

/// Повторює скасоване, від чого нічого не мало б пропасти.
fn redo(history: &mut UndoHistory, context: &Context<'_>) -> Vec<Error> {
    match history.redo(&[], context).unwrap() {
        Attempt::Done(errors) => errors,
        Attempt::NeedsConsent(replaced) => panic!("питає про {replaced:?}"),
    }
}

/// Скасування нічого не робить, доки не погодяться втратити саме ці елементи.
fn undo_only_with_consent(desk: &Desk, history: &mut UndoHistory, lost: &[&str]) {
    let (lost, before) = (desk.paths(lost), desk.tree(""));
    for agreed in [vec![], vec![desk.path("something else")]] {
        let Some(Attempt::NeedsConsent(asked)) = history.undo(&agreed, &desk.context()) else {
            panic!("не питає");
        };
        assert_eq!(asked, lost);
        assert_eq!(desk.tree(""), before);
    }
    let attempt = history.undo(&lost, &desk.context());
    assert!(matches!(&attempt, Some(Attempt::Done(errors)) if errors.is_empty()));
    desk.check();
}

fn rename(desk: &Desk, names: &[(&str, &str)]) -> FileOperation {
    let names = names
        .iter()
        .map(|(path, name)| (desk.path(path), (*name).to_owned()));
    FileOperation::rename(names.collect()).unwrap()
}

#[test]
fn new_files_and_folders_are_created_and_undone() {
    let desk = Desk::of(&["dir/"]);
    let directory = desk.path("dir");
    let mut file = desk.run(FileOperation::create_file(&directory, "a {#t}.txt").unwrap());
    let mut folder = desk.run(FileOperation::create_directory(&directory, "sub").unwrap());
    assert_eq!(desk.tree("dir"), ["a {#t}.txt=", "sub/"]);

    for mut taken in [
        FileOperation::create_file(&directory, "sub").unwrap(),
        FileOperation::create_directory(&directory, "sub").unwrap(),
    ] {
        let errors = taken.run(&desk.context());
        assert!(matches!(&errors[..], [Error::AlreadyExists(_)]));
        assert!(!taken.can_undo());
    }
    for name in ["", "..", "a/b"] {
        let created = FileOperation::create_directory(&directory, name);
        assert!(matches!(created, Err(Error::InvalidName(_))), "{name}");
    }

    desk.undo(&mut folder);
    desk.undo(&mut file);
    assert_eq!(desk.tree("dir"), NOTHING);
    desk.redo(&mut file);
    assert_eq!(desk.tree("dir"), ["a {#t}.txt="]);
}

#[test]
fn elements_from_different_folders_are_renamed_and_keep_what_the_collection_knows() {
    let desk = Desk::of(&["a/1.jpg=1", "b/dir/2.jpg=2"]);
    let id = desk.app.element("b/dir/2.jpg").id;
    desk.app.commit("b/dir/2.jpg", "thumbnail", 7);

    let names = [("a/1.jpg", "one {#t}.jpg"), ("b/dir", "new")];
    let mut renamed = desk.run(rename(&desk, &names));
    assert_eq!(desk.tree("a"), ["one {#t}.jpg=1"]);
    assert_eq!(desk.tree("b"), ["new/2.jpg=2"]);
    let element = desk.app.element("b/new/2.jpg");
    assert_eq!((element.id, element.p_hash), (id, Some(7)));

    desk.undo(&mut renamed);
    assert_eq!(desk.tree("a"), ["1.jpg=1"]);
    assert_eq!(desk.app.element("b/dir/2.jpg").id, id);
}

#[test]
fn a_chain_of_names_is_undone_from_the_end() {
    let desk = Desk::of(&["a=1", "b=2"]);
    let mut renamed = desk.run(rename(&desk, &[("b", "c"), ("a", "b")]));
    assert_eq!(desk.tree(""), ["b=1", "c=2"]);
    desk.undo(&mut renamed);
    assert_eq!(desk.tree(""), ["a=1", "b=2"]);
}

#[test]
fn a_new_name_never_replaces_another_element() {
    let desk = Desk::of(&["a=1", "b=2", "same=3"]);
    let mut renamed = rename(&desk, &[("a", "b"), ("same", "same")]);
    let errors = renamed.run(&desk.context());
    assert!(
        matches!(&errors[..], [Error::AlreadyExists(_)]),
        "{errors:?}"
    );
    desk.check();
    assert_eq!(desk.tree(""), ["a=1", "b=2", "same=3"]);
    let invalid = FileOperation::rename(vec![(desk.path("a"), "x/y".into())]);
    assert!(matches!(invalid, Err(Error::InvalidName(_))));
}

#[test]
fn trash_is_restored_and_repeated() {
    let desk = Desk::of(&["a {#t}.txt=a", "dir/b.txt=b"]);
    let before = desk.tree("");
    let paths = desk.paths(&["a {#t}.txt", "dir"]);
    let mut trashed = desk.run(FileOperation::trash(paths));
    assert_eq!(desk.tree(""), NOTHING);
    desk.undo(&mut trashed);
    assert_eq!(desk.tree(""), before);
    desk.redo(&mut trashed);
    assert_eq!(desk.tree(""), NOTHING);

    // На старому місці вже є інше.
    desk.write("dir/new.txt");
    desk.sync();
    let errors = trashed.undo(&desk.context());
    assert!(
        matches!(&errors[..], [Error::AlreadyExists(_)]),
        "{errors:?}"
    );
    desk.check();
    assert_eq!(desk.tree(""), ["a {#t}.txt=a", "dir/new.txt=x"]);
}

#[test]
fn a_permanent_deletion_cannot_be_undone() {
    let desk = Desk::of(&["a.txt", "dir/b.txt", "keep/c.txt"]);
    symlink(desk.path("keep"), desk.path("link")).unwrap();
    let paths = desk.paths(&["a.txt", "dir", "link", "missing"]);
    let mut deleted = FileOperation::delete(paths);
    assert_eq!(deleted.run(&desk.context()).len(), 1);
    desk.check();
    assert_eq!(desk.tree(""), ["keep/c.txt=x"]);
    assert!(!deleted.can_undo());
    let mut history = UndoHistory::new();
    history.add(deleted);
    assert!(history.undo(&[], &desk.context()).is_none());
}

#[test]
fn links_are_named_as_their_targets_and_undo_deletes_only_the_links() {
    let desk = Desk::of(&[
        "src/a.txt=A",
        "src/dir/b.txt=B",
        "other/a.txt=O",
        "dst/a.txt=T",
    ]);
    let (src, other) = (desk.tree("src"), desk.tree("other"));
    let targets = desk.paths(&["src/a.txt", "src/dir", "other/a.txt"]);
    let mut linked = desk.run(FileOperation::link(targets, &desk.path("dst")));
    let links = [
        format!("a (2).txt -> {}", desk.path("src/a.txt")),
        format!("a (3).txt -> {}", desk.path("other/a.txt")),
        "a.txt=T".to_owned(),
        format!("dir -> {}", desk.path("src/dir")),
    ];
    assert_eq!(desk.tree("dst"), links);
    desk.undo(&mut linked);
    assert_eq!(desk.tree("dst"), ["a.txt=T"]);
    assert_eq!((desk.tree("src"), desk.tree("other")), (src, other));
    desk.redo(&mut linked);
    assert_eq!(desk.tree("dst"), links);
}

#[test]
fn a_shortcut_stands_beside_its_original() {
    let desk = Desk::of(&["src/a.txt=A", "src/dir.d/b.txt=B", "src/a - link.txt=L"]);
    let before = desk.tree("src");
    for (target, link) in [("a.txt", "a - link (1).txt"), ("dir.d", "dir.d - link")] {
        let target = desk.path(&format!("src/{target}"));
        let mut made = desk.run(FileOperation::shortcut(target.clone()));
        let tree = desk.tree("src");
        assert!(tree.contains(&format!("{link} -> {target}")), "{tree:?}");
        desk.undo(&mut made);
        assert_eq!(desk.tree("src"), before);
    }
}

#[test]
fn undo_of_a_link_keeps_what_has_taken_its_place() {
    for replacement in ["dst/dir/mine.txt", "dst/dir"] {
        let desk = Desk::of(&["src/dir/b.txt", "mine/", "dst/"]);
        let targets = desk.paths(&["src/dir"]);
        let mut linked = desk.run(FileOperation::link(targets, &desk.path("dst")));
        fs::remove_file(desk.path("dst/dir")).unwrap();
        if replacement == "dst/dir" {
            symlink(desk.path("mine"), desk.path("dst/dir")).unwrap();
        } else {
            desk.write(replacement);
        }
        desk.sync();
        let before = desk.tree("dst");
        let errors = linked.undo(&desk.context());
        assert!(matches!(&errors[..], [Error::NotTheLink(_)]), "{errors:?}");
        assert_eq!(desk.tree("dst"), before);
        assert_eq!(desk.tree("src"), ["dir/b.txt=x"]);
    }
}

#[test]
fn a_link_leads_to_something_and_never_out_of_itself() {
    let desk = Desk::of(&["src/dir/b.txt", "dst/"]);
    symlink("nowhere", desk.path("dst/broken")).unwrap();
    let before = desk.tree("");
    let mut looped = FileOperation::link(desk.paths(&["src/dir", "src"]), &desk.path("src/dir"));
    let errors = looped.run(&desk.context());
    assert!(
        matches!(
            &errors[..],
            [Error::LinkInsideTarget(_), Error::LinkInsideTarget(_)]
        ),
        "{errors:?}"
    );
    let mut missing = FileOperation::link(desk.paths(&["src/gone.txt"]), &desk.path("dst"));
    assert_eq!(missing.run(&desk.context()).len(), 1);
    assert!(!missing.can_undo());
    desk.check();
    assert_eq!(desk.tree(""), before);
}

#[test]
fn pasted_data_is_saved_under_a_free_name() {
    let desk = Desk::of(&["New Text File.txt=old"]);
    let root = desk.path("");
    let saved = save_new_file(
        &root,
        "New Text File.txt",
        "текст".as_bytes(),
        &desk.context(),
    );
    assert_eq!(saved.unwrap(), desk.path("New Text File (1).txt"));
    desk.check();
    assert_eq!(
        desk.tree(""),
        ["New Text File (1).txt=текст", "New Text File.txt=old"]
    );

    let cancel = Cancel::new();
    cancel.cancel();
    let context = Context {
        cancel: &cancel,
        ..desk.context()
    };
    assert!(save_new_file(&desk.path("missing"), "a.txt", b"", &context).is_err());
}

#[test]
fn history_undoes_and_repeats_in_order() {
    let desk = Desk::of(&["a=1"]);
    let mut history = UndoHistory::new();
    assert!(history.undo(&[], &desk.context()).is_none());
    assert!(history.redo(&[], &desk.context()).is_none());
    history.add(desk.run(rename(&desk, &[("a", "b")])));
    history.add(desk.run(rename(&desk, &[("b", "c")])));

    for expected in ["b=1", "a=1"] {
        assert_ok(&undo(&mut history, &desk.context()));
        assert_eq!(desk.tree(""), [expected]);
    }
    assert!(history.undo(&[], &desk.context()).is_none());
    for expected in ["b=1", "c=1"] {
        assert_ok(&redo(&mut history, &desk.context()));
        assert_eq!(desk.tree(""), [expected]);
    }
    assert!(history.redo(&[], &desk.context()).is_none());
    assert_ok(&undo(&mut history, &desk.context()));
    assert_eq!(desk.tree(""), ["b=1"]);

    // Нова операція забирає можливість повторити скасовану.
    history.add(desk.run(rename(&desk, &[("b", "d")])));
    assert!(history.redo(&[], &desk.context()).is_none());
}

#[test]
fn an_operation_that_cannot_be_undone_does_not_block_the_earlier_ones() {
    let desk = Desk::of(&["a=1", "x=2"]);
    let mut history = UndoHistory::new();
    history.add(desk.run(rename(&desk, &[("a", "b")])));
    history.add(desk.run(rename(&desk, &[("x", "y")])));
    fs::remove_file(desk.path("y")).unwrap();
    desk.sync();
    assert_eq!(undo(&mut history, &desk.context()).len(), 1);
    assert_ok(&undo(&mut history, &desk.context()));
    assert_eq!(desk.tree(""), ["a=1"]);
}

#[test]
fn a_cancelled_undo_can_be_continued() {
    let desk = Desk::of(&["a=1"]);
    let mut history = UndoHistory::new();
    history.add(desk.run(rename(&desk, &[("a", "b")])));
    let cancel = Cancel::new();
    cancel.cancel();
    let context = Context {
        cancel: &cancel,
        ..desk.context()
    };
    let errors = undo(&mut history, &context);
    assert!(errors.iter().all(Error::is_cancelled) && errors.len() == 1);
    assert!(Path::new(&desk.path("b")).exists());
    assert_ok(&undo(&mut history, &desk.context()));
    assert_eq!(desk.tree(""), ["a=1"]);
}

#[test]
fn everything_moved_or_deleted_is_reported_with_its_new_place() {
    let desk = Desk::of(&["a.txt=1", "b.txt=2", "dir/c.txt=3"]);
    let gone = RefCell::new(Vec::new());
    let context = Context {
        gone: &|from, to| {
            let to = to.map(ToOwned::to_owned);
            gone.borrow_mut().push((from.to_owned(), to));
        },
        ..desk.context()
    };
    let mut renamed = rename(&desk, &[("a.txt", "z.txt")]);
    assert_ok(&renamed.run(&context));
    let (old, new) = (desk.path("a.txt"), desk.path("z.txt"));
    assert_eq!(gone.take(), [(old.clone(), Some(new.clone()))]);
    assert_ok(&renamed.undo(&context));
    assert_eq!(gone.take(), [(new, Some(old.clone()))]);

    assert_ok(&FileOperation::trash(vec![old.clone()]).run(&context));
    assert_eq!(gone.take(), [(old, None)]);
    assert_ok(&FileOperation::delete(desk.paths(&["dir"])).run(&context));
    assert!(gone.take().contains(&(desk.path("dir"), None)));

    // Чого не сталося, про те й не сказано.
    assert!(!rename(&desk, &[("missing", "x")]).run(&context).is_empty());
    assert_eq!(gone.take(), []);
}

#[test]
fn undo_asks_before_it_deletes_what_was_put_into_a_new_file_or_folder() {
    let desk = Desk::of(&["dir/"]);
    let directory = desk.path("dir");
    for name in ["photos", "notes.txt"] {
        let is_folder = name == "photos";
        let create = || {
            let operation = if is_folder {
                FileOperation::create_directory(&directory, name)
            } else {
                FileOperation::create_file(&directory, name)
            };
            let mut history = UndoHistory::new();
            history.add(desk.run(operation.unwrap()));
            history
        };
        // Порожнє зникає без запитань, хоч би його й чіпали.
        let mut history = create();
        let path = format!("dir/{name}");
        if !is_folder {
            desk.write(&format!("{path}="));
        }
        assert_ok(&undo(&mut history, &desk.context()));
        assert_eq!(desk.tree("dir"), NOTHING);

        let mut history = create();
        desk.write(&if is_folder {
            format!("{path}/sub/cat.jpg")
        } else {
            format!("{path}=two pages")
        });
        desk.sync();
        undo_only_with_consent(&desk, &mut history, &[&path]);
        assert_eq!(desk.tree("dir"), NOTHING);
    }
}

#[test]
fn undo_of_a_copy_asks_only_about_what_is_nowhere_else() {
    let desk = Desk::of(&["src/a.txt=a", "src/b.txt=b", "src/d/c.txt=c", "dst/"]);
    let sources = ["src/a.txt", "src/b.txt", "src/d"];
    let copy = || {
        let mut history = UndoHistory::new();
        history.add(desk.copy(&sources, "dst", Conflict::Skip));
        history
    };
    assert_ok(&undo(&mut copy(), &desk.context()));
    assert_eq!(desk.tree("dst"), NOTHING);

    for (changed, lost) in [
        ("dst/a.txt=edited", "dst/a.txt"),
        ("dst/d/c.txt=edited", "dst/d"),
        ("dst/d/new.txt=", "dst/d"),
        ("dst/d/new/", "dst/d"),
    ] {
        let mut history = copy();
        desk.write(changed);
        desk.sync();
        undo_only_with_consent(&desk, &mut history, &[lost]);
        assert_eq!(desk.tree("dst"), NOTHING);
    }

    // Файл із тим самим розміром, але вже інший.
    let mut history = copy();
    std::thread::sleep(std::time::Duration::from_millis(20));
    desk.write("dst/a.txt=z");
    undo_only_with_consent(&desk, &mut history, &["dst/a.txt"]);

    // З оригіналу зникло чи змінилося не все, а в копії є те, що було.
    for changed in ["src/d/c.txt", "src/a.txt"] {
        let mut history = copy();
        let old = fs::read(desk.path(changed)).unwrap();
        if changed == "src/a.txt" {
            desk.write("src/a.txt=edited");
        } else {
            fs::remove_file(desk.path(changed)).unwrap();
        }
        desk.sync();
        let lost = changed.replace("src", "dst").replace("/c.txt", "");
        undo_only_with_consent(&desk, &mut history, &[&lost]);
        fs::write(desk.path(changed), old).unwrap();
        desk.sync();
    }

    // Замість оригіналу — посилання на копію.
    let mut history = copy();
    fs::remove_file(desk.path("src/a.txt")).unwrap();
    symlink(desk.path("dst/a.txt"), desk.path("src/a.txt")).unwrap();
    desk.sync();
    undo_only_with_consent(&desk, &mut history, &["dst/a.txt"]);
    fs::remove_file(desk.path("src/a.txt")).unwrap();
    desk.write("src/a.txt=a");
    desk.sync();

    // Доданого до оригіналу скасування не зачіпає.
    let mut history = copy();
    desk.write("src/d/new.txt=new");
    assert_ok(&undo(&mut history, &desk.context()));
    fs::remove_file(desk.path("src/d/new.txt")).unwrap();
    desk.sync();

    // Оригінали видалено: копії — єдине, що лишилося.
    let mut history = copy();
    desk.run(FileOperation::delete(desk.paths(&["src/b.txt", "src/d"])));
    undo_only_with_consent(&desk, &mut history, &["dst/b.txt", "dst/d"]);
    assert_eq!(desk.tree(""), ["dst/", "src/a.txt=a"]);
}

#[test]
fn undo_does_not_ask_again_when_less_is_lost_than_agreed() {
    let desk = Desk::of(&["src/a.txt=a", "src/b.txt=b", "dst/"]);
    let mut history = UndoHistory::new();
    history.add(desk.copy(&["src/a.txt", "src/b.txt"], "dst", Conflict::Skip));
    desk.write("dst/a.txt=edited");
    desk.write("dst/b.txt=edited");
    // Доки питали, одну з копій видалили деінде.
    let agreed = desk.paths(&["dst/b.txt", "dst/a.txt"]);
    fs::remove_file(desk.path("dst/a.txt")).unwrap();
    let attempt = history.undo(&agreed, &desk.context());
    assert!(matches!(attempt, Some(Attempt::Done(_))), "{attempt:?}");
    assert_eq!(desk.tree("dst"), NOTHING);
}

#[test]
fn a_check_before_undo_can_be_cancelled() {
    let desk = Desk::of(&["src/d/a.txt", "dst/"]);
    let mut history = UndoHistory::new();
    history.add(desk.copy(&["src/d"], "dst", Conflict::Skip));
    let cancel = Cancel::new();
    cancel.cancel();
    let context = Context {
        cancel: &cancel,
        ..desk.context()
    };
    let errors = undo(&mut history, &context);
    assert!(errors.len() == 1 && errors[0].is_cancelled(), "{errors:?}");
    assert_eq!(desk.tree("dst"), ["d/a.txt=x"]);
    assert_ok(&undo(&mut history, &desk.context()));
    assert_eq!(desk.tree("dst"), NOTHING);
}

#[test]
fn redo_asks_before_it_replaces_a_file_that_came_later() {
    let desk = Desk::of(&["src/a.txt=new", "src/b.txt=b", "dst/a.txt=old"]);
    for moves in [false, true] {
        for conflict in [Conflict::Replace, Conflict::KeepBoth] {
            let sources = ["src/a.txt", "src/b.txt"];
            let mut history = UndoHistory::new();
            if conflict == Conflict::KeepBoth {
                fs::remove_file(desk.path("dst/a.txt")).unwrap();
                desk.sync();
            }
            history.add(if moves {
                desk.move_(&sources, "dst", conflict)
            } else {
                desk.copy(&sources, "dst", conflict)
            });
            assert_ok(&undo(&mut history, &desk.context()));
            desk.write("dst/a.txt=came later");
            desk.sync();
            let before = desk.tree("");

            let Some(Attempt::NeedsConsent(replaced)) = history.redo(&[], &desk.context()) else {
                panic!("не питає");
            };
            assert_eq!(replaced, desk.paths(&["dst/a.txt"]));
            assert_eq!(desk.tree(""), before);
            let attempt = history.redo(&replaced, &desk.context());
            assert!(matches!(&attempt, Some(Attempt::Done(errors)) if errors.is_empty()));
            desk.check();
            assert_eq!(desk.tree("dst"), ["a.txt=new", "b.txt=b"]);
            assert_ok(&undo(&mut history, &desk.context()));
            desk.write("dst/a.txt=old");
            desk.sync();
        }
    }
}

#[test]
fn redo_does_not_ask_about_a_place_the_operation_frees_itself() {
    let desk = Desk::of(&["a=1", "b=2"]);
    let mut history = UndoHistory::new();
    history.add(desk.run(rename(&desk, &[("b", "c"), ("a", "b")])));
    assert_ok(&undo(&mut history, &desk.context()));
    assert_ok(&redo(&mut history, &desk.context()));
    assert_eq!(desk.tree(""), ["b=1", "c=2"]);
}
