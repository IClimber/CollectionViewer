//! Що робить кидання елементів у теку.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;

use cv_fileops::drop::DropAction::{self, Copy, Move, Nothing};
use cv_fileops::drop::Modifiers;
use tempfile::TempDir;

const NONE: Modifiers = Modifiers {
    copy: false,
    moves: false,
};
const CTRL: Modifiers = Modifiers { copy: true, ..NONE };
const SHIFT: Modifiers = Modifiers {
    moves: true,
    ..NONE
};
const BOTH: Modifiers = Modifiers {
    copy: true,
    moves: true,
};

fn choose(root: &TempDir, sources: &[&str], directory: &str, modifiers: Modifiers) -> DropAction {
    let root = root.path();
    let sources = sources.iter().map(|source| root.join(source));
    let sources = sources.map(|source| source.into_os_string().into_string().unwrap());
    // Повний шлях лишається собою: так кидають і на інший том.
    let directory = root.join(directory).into_os_string().into_string();
    DropAction::choose(sources.collect(), directory.unwrap(), modifiers)
}

fn folder() -> TempDir {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(root.path().join("src/dir/sub")).unwrap();
    fs::create_dir_all(root.path().join("src/directory")).unwrap();
    fs::create_dir(root.path().join("dst")).unwrap();
    fs::write(root.path().join("src/a.txt"), "").unwrap();
    root
}

#[test]
fn modifiers_and_the_volume_choose_the_action() {
    let root = folder();
    let other = tempfile::tempdir_in("/dev/shm").unwrap();
    for (modifiers, same_volume, expected) in [
        (NONE, true, Move),
        (NONE, false, Copy),
        (CTRL, true, Copy),
        (SHIFT, false, Move),
        (BOTH, true, Move),
        (BOTH, false, Copy),
    ] {
        let directory = if same_volume {
            "dst"
        } else {
            other.path().to_str().unwrap()
        };
        let action = choose(&root, &["src/a.txt"], directory, modifiers);
        assert_eq!(action, expected, "{modifiers:?}, {same_volume}");
    }
}

#[test]
fn a_folder_is_not_dropped_into_itself() {
    let root = folder();
    let dir = ["src/dir"];
    assert_eq!(choose(&root, &dir, "src/dir", CTRL), Nothing);
    let both = ["src/a.txt", "src/dir"];
    assert_eq!(choose(&root, &both, "src/dir/sub", NONE), Nothing);
    assert_eq!(choose(&root, &dir, "src/directory", NONE), Move);
}

#[test]
fn a_move_into_the_same_folder_does_nothing_but_a_copy_duplicates() {
    let root = folder();
    let file = ["src/a.txt"];
    assert_eq!(choose(&root, &file, "src", NONE), Nothing);
    assert_eq!(choose(&root, &file, "src", CTRL), Copy);
    // З результатів пошуку: частина елементів з іншої теки.
    let mixed = ["src/a.txt", "src/dir/sub"];
    assert_eq!(choose(&root, &mixed, "src", NONE), Move);
    assert_eq!(choose(&root, &[], "dst", NONE), Nothing);
}

#[test]
fn the_source_narrows_the_action() {
    for (action, copy, moves, expected) in [
        (Move, true, true, Move),
        (Move, true, false, Copy),
        (Move, false, false, Nothing),
        (Copy, true, true, Copy),
        (Copy, false, true, Nothing),
        (Nothing, true, true, Nothing),
    ] {
        assert_eq!(action.allowed(copy, moves), expected);
    }
}
