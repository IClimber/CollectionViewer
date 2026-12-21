//! Посилання розкриваються в кожній частині шляху, як у `realpath`; і межі цього.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use cv_core::fs::resolve_links;

/// Тека з посиланнями; віддає її справжній шлях (сама тимчасова тека теж може бути за
/// посиланням).
fn tree(root: &Path) -> String {
    fs::create_dir_all(root.join("a/b/c")).unwrap();
    symlink("a/b", root.join("rel")).unwrap();
    symlink(root.join("a/b/c"), root.join("a/abs")).unwrap();
    symlink(root.join("rel"), root.join("chain")).unwrap();
    symlink(root.join("loop2"), root.join("loop1")).unwrap();
    symlink(root.join("loop1"), root.join("loop2")).unwrap();
    fs::canonicalize(root).unwrap().to_str().unwrap().to_owned()
}

#[test]
fn every_part_is_resolved_like_realpath() {
    let directory = tempfile::tempdir().unwrap();
    let real = tree(directory.path());
    let root = directory.path().to_str().unwrap();

    for (path, expected) in [
        ("a/b/c/x.jpg", "a/b/c/x.jpg"),
        ("rel/c/x.jpg", "a/b/c/x.jpg"),
        ("a/abs/x.jpg", "a/b/c/x.jpg"),
        ("chain/c", "a/b/c"),
        ("chain//./c/", "a/b/c"),
        // `..` після посилання веде до батька цілі (a/b/c → a/b), а не посилання (a).
        ("a/abs/../x.jpg", "a/b/x.jpg"),
        ("gone/deeper/../x.jpg", "gone/x.jpg"),
    ] {
        let expected = Some(format!("{real}/{expected}"));
        assert_eq!(
            resolve_links(&format!("{root}/{path}"), "/"),
            expected,
            "{path}"
        );
        assert_eq!(resolve_links(path, root), expected, "{path}, відносний");
    }
    assert_eq!(resolve_links("loop1/x.jpg", root), None);
}

#[test]
fn forty_links_are_followed_and_one_more_is_not() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path();
    fs::write(root.join("0"), "").unwrap();
    for link in 1..=41 {
        symlink((link - 1).to_string(), root.join(link.to_string())).unwrap();
    }
    let real = fs::canonicalize(root).unwrap();
    let real = real.to_str().unwrap();
    assert_eq!(resolve_links("40", real), Some(format!("{real}/0")));
    assert_eq!(resolve_links("41", real), None);
}

#[test]
fn the_root_has_no_parent() {
    assert_eq!(resolve_links("/../..", "/"), Some("/".to_owned()));
}
