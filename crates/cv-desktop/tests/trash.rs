//! Справжній кошик GIO, але не користувача: тест запускає себе ще раз в окремому сеансі D-Bus
//! із власною домашньою текою.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::Path;

use cv_desktop::trash::SystemTrash;
use cv_fileops::error::Error;
use cv_fileops::trash::Trash;

const HOME: &str = "TRASH_TEST_HOME";

/// Не тест, а процес в окремому сеансі.
#[test]
fn child() {
    let Ok(home) = std::env::var(HOME) else {
        return;
    };
    fs::create_dir_all(format!("{home}/files/dir/sub")).unwrap();
    fs::write(format!("{home}/files/dir/sub/a.txt"), "a").unwrap();
    fs::write(format!("{home}/files/фото {{#t}}.txt"), "first").unwrap();
    std::os::unix::fs::symlink(format!("{home}/files"), format!("{home}/link")).unwrap();

    let trash = SystemTrash;
    trash.put(&format!("{home}/files/dir")).unwrap();
    trash.put(&format!("{home}/link/фото {{#t}}.txt")).unwrap();
    assert_eq!(fs::read_dir(format!("{home}/files")).unwrap().count(), 0);
    assert!(Path::new(&format!("{home}/data/Trash/files/dir/sub/a.txt")).exists());

    // Час у кошику — з точністю до секунди.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    fs::write(format!("{home}/files/фото {{#t}}.txt"), "second").unwrap();
    trash.put(&format!("{home}/files/фото {{#t}}.txt")).unwrap();

    let mut contents = trash.open();
    contents.restore(&format!("{home}/files/dir")).unwrap();
    assert_eq!(
        fs::read_to_string(format!("{home}/files/dir/sub/a.txt")).unwrap(),
        "a"
    );
    for expected in ["second", "first"] {
        contents
            .restore(&format!("{home}/link/фото {{#t}}.txt"))
            .unwrap();
        let text = fs::read_to_string(format!("{home}/files/фото {{#t}}.txt")).unwrap();
        assert_eq!(text, expected);
        fs::remove_file(format!("{home}/files/фото {{#t}}.txt")).unwrap();
    }
    let missing = contents.restore(&format!("{home}/files/фото {{#t}}.txt"));
    assert!(matches!(missing, Err(Error::NotInTrash(_))), "{missing:?}");
    assert!(matches!(
        trash.put(&format!("{home}/files/none")),
        Err(Error::Trash(_, _))
    ));
}

#[test]
fn what_was_trashed_is_restored_the_newest_first() {
    // GIO кладе в домашній кошик лише те, що лежить на одному томі з домашньою текою, а на
    // `/tmp` кошика не веде.
    let home = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let runtime = home.path().join("runtime");
    fs::create_dir(&runtime).unwrap();
    let home = home.path();
    common::run_child(&[
        (HOME, home),
        ("HOME", home),
        ("XDG_DATA_HOME", &home.join("data")),
        ("XDG_RUNTIME_DIR", &runtime),
        ("GVFS_DISABLE_FUSE", Path::new("1")),
    ]);
}
