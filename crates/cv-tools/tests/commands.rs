//! Команди: операції змінюють диск і колекцію разом, а перевірка бачить розбіжності.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn path(root: &TempDir, relative: &str) -> PathBuf {
    root.path().join(relative)
}

fn tools(root: &TempDir, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cv-tools"))
        .args(arguments)
        .current_dir(root.path())
        .output()
        .unwrap()
}

fn succeeds(root: &TempDir, arguments: &[&str]) -> String {
    let output = tools(root, arguments);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{arguments:?}: {errors}");
    String::from_utf8(output.stdout).unwrap()
}

fn files(root: &TempDir, arguments: &[&str]) -> String {
    let all = [&["files", "--collection", "."], arguments].concat();
    let output = succeeds(root, &all);
    succeeds(root, &["verify", "."]);
    output
}

#[test]
fn operations_change_the_disk_and_the_collection_together() {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir_all(path(&root, "src/dir")).unwrap();
    fs::write(path(&root, "src/dir/a {#t}.txt"), "a").unwrap();
    fs::write(path(&root, "src/b.txt"), "b").unwrap();

    files(&root, &["new-folder", ".", "dst"]);
    files(&root, &["copy", "src/dir", "src/b.txt", "--to", "dst"]);
    assert!(path(&root, "dst/dir/a {#t}.txt").exists());
    files(
        &root,
        &[
            "--then",
            "undo",
            "move",
            "src/b.txt",
            "--to",
            "dst",
            "--conflict",
            "replace",
        ],
    );
    assert!(path(&root, "src/b.txt").exists() && !path(&root, "dst/b.txt").exists());
    files(
        &root,
        &["--then", "undo,redo", "rename", "src/b.txt", "c {#n}.txt"],
    );
    assert!(path(&root, "src/c {#n}.txt").exists());
    files(&root, &["link", "src/dir", "--to", "dst"]);
    assert!(path(&root, "dst/dir (2)").is_symlink());
    let archive = files(&root, &["pack", "src", "--to", ".", "--name", "all"]);
    assert!(Path::new(archive.lines().next().unwrap()).exists());
    files(&root, &["unpack", "all.zip", "--to", "."]);
    assert!(path(&root, "all/src/c {#n}.txt").exists());
    files(&root, &["delete", "all", "all.zip"]);
    assert!(!path(&root, "all").exists() && !path(&root, "all.zip").exists());

    let missing = tools(&root, &["files", "delete", "missing"]);
    assert!(!missing.status.success());
}

#[test]
fn verification_sees_what_differs_and_changes_nothing() {
    let root = tempfile::tempdir().unwrap();
    fs::write(path(&root, "a.txt"), "").unwrap();
    fs::write(path(&root, "b {#t}.txt"), "").unwrap();
    files(&root, &["new-file", ".", "c.txt"]);
    let database = path(&root, ".collection/collection.db");
    let before = fs::read(&database).unwrap();

    fs::rename(path(&root, "a.txt"), path(&root, "new.txt")).unwrap();
    let output = tools(&root, &["verify", "."]);
    assert!(!output.status.success());
    let errors = String::from_utf8(output.stderr).unwrap();
    assert!(errors.contains("Немає в базі: new.txt"), "{errors}");
    assert!(errors.contains("Немає на диску: a.txt"), "{errors}");
    assert_eq!(errors.lines().count(), 2);
    assert_eq!(fs::read(&database).unwrap(), before);
}

#[test]
fn faces_are_found_and_grouped() {
    let root = tempfile::tempdir().unwrap();
    let photo = cv_fixtures::root().join("corpora/faces/armstrong-1969.jpg");
    for name in ["1.jpg", "2.jpg", "3.jpg"] {
        fs::copy(&photo, path(&root, name)).unwrap();
    }

    // Телеметрію вимикає сама програма, а не її оточення.
    let scan = Command::new(env!("CARGO_BIN_EXE_cv-tools"))
        .args(["scan", ".", "--faces", "missing"])
        .current_dir(root.path())
        .env_remove("ORT_DISABLE_TELEMETRY")
        .output()
        .unwrap();
    let errors = String::from_utf8_lossy(&scan.stderr);
    assert!(scan.status.success(), "{errors}");

    let grouped = succeeds(&root, &["group", "."]);
    assert!(grouped.starts_with("Людей: 1;"), "{grouped}");
    let people = succeeds(&root, &["people", "."]);
    assert!(people.contains("без імені; фото: 3;"), "{people}");
    succeeds(&root, &["scan", ".", "--faces", "again"]);
    succeeds(&root, &["group", ".", "--new"]);
    assert_eq!(succeeds(&root, &["people", "."]), people);
}

#[test]
fn a_scan_that_cannot_look_for_faces_still_does_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let photo = cv_fixtures::root().join("corpora/faces/armstrong-1969.jpg");
    fs::copy(&photo, path(&root, "a.jpg")).unwrap();

    let scan = Command::new(env!("CARGO_BIN_EXE_cv-tools"))
        .args(["scan", ".", "--faces", "missing"])
        .current_dir(root.path())
        .env("CV_MODELS_DIR", root.path())
        .output()
        .unwrap();
    assert!(!scan.status.success());
    let errors = String::from_utf8(scan.stderr).unwrap();
    assert!(errors.contains("Failed to look for faces"), "{errors}");
    assert!(path(&root, ".collection/thubmnails/a.jpg").exists());
}
