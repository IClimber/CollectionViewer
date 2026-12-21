//! Підрахунок розміру теки на справжніх файлах.

#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use cv_core::cancel::{Cancel, Cancelled};
use cv_core::fs::{DirectorySize, directory_size};

fn count(root: &Path) -> DirectorySize {
    directory_size(
        &[root.to_path_buf()],
        DirectorySize::default(),
        &mut |_| {},
        &Cancel::new(),
    )
    .expect("без скасування")
}

fn write(path: &Path, bytes: usize) {
    fs::write(path, vec![b'x'; bytes]).expect("файл");
}

#[test]
fn files_and_folders_at_any_depth_are_counted_hidden_too() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    let deep = root.path().join("sub").join("deeper");
    fs::create_dir_all(&deep).expect("теки");
    write(&root.path().join("a.txt"), 10);
    write(&root.path().join(".hidden"), 5);
    write(&deep.join("b.bin"), 100);
    fs::create_dir(root.path().join(".hidden-dir")).expect("прихована тека");

    assert_eq!(
        count(root.path()),
        DirectorySize {
            bytes: 115,
            files: 3,
            directories: 3,
        }
    );
}

#[test]
fn links_are_counted_but_not_followed() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    let target = root.path().join("target");
    fs::create_dir(&target).expect("тека");
    write(&target.join("inside.txt"), 7);

    symlink(&target, root.path().join("to-dir")).expect("посилання на теку");
    symlink(target.join("inside.txt"), root.path().join("to-file")).expect("посилання на файл");
    symlink(root.path().join("nowhere"), root.path().join("broken")).expect("бите посилання");
    // Коло: тека саму себе. Без розкриття посилань підрахунок усе одно скінчиться.
    symlink(root.path(), root.path().join("loop")).expect("коло");

    assert_eq!(
        count(root.path()),
        DirectorySize {
            // Лише `inside.txt`: посилання розміру не мають.
            bytes: 7,
            // `inside.txt`, посилання на файл і бите посилання.
            files: 3,
            // `target`, посилання на теку й коло.
            directories: 3,
        }
    );
}

#[test]
fn counting_stops_when_asked() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    for index in 0..50 {
        write(&root.path().join(format!("{index}.txt")), 1);
    }

    let cancel = Cancel::new();
    cancel.cancel();

    let stopped = directory_size(
        &[root.path().to_path_buf()],
        DirectorySize::default(),
        &mut |_| {},
        &cancel,
    );
    assert_eq!(stopped, Err(Cancelled));
}

#[test]
fn several_directories_add_up_to_the_start() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    let first = root.path().join("first");
    let second = root.path().join("second");
    fs::create_dir_all(&first).expect("тека");
    fs::create_dir_all(&second).expect("тека");
    write(&first.join("a"), 3);
    write(&second.join("b"), 4);

    let start = DirectorySize {
        bytes: 100,
        files: 1,
        directories: 2,
    };
    let roots: Vec<PathBuf> = vec![first, second];

    assert_eq!(
        directory_size(&roots, start, &mut |_| {}, &Cancel::new()).expect("без скасування"),
        DirectorySize {
            bytes: 107,
            files: 3,
            directories: 2,
        }
    );
}

#[test]
fn a_directory_that_cannot_be_read_is_skipped() {
    let root = tempfile::tempdir().expect("тимчасова тека");
    write(&root.path().join("a"), 1);
    let closed = root.path().join("closed");
    fs::create_dir(&closed).expect("тека");
    write(&closed.join("inside"), 50);

    let mut permissions = fs::metadata(&closed).expect("права").permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        permissions.set_mode(0o000);
    }
    fs::set_permissions(&closed, permissions).expect("заборона");

    let counted = count(root.path());

    // Повертаємо права, щоб тимчасова тека прибралася.
    let mut permissions = fs::metadata(&closed).expect("права").permissions();
    {
        use std::os::unix::fs::PermissionsExt as _;
        permissions.set_mode(0o700);
    }
    fs::set_permissions(&closed, permissions).expect("повернення прав");

    assert_eq!(
        counted,
        DirectorySize {
            bytes: 1,
            files: 1,
            directories: 1,
        }
    );
}
