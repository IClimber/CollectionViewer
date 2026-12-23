//! Копіювання частинами й прості зміни на диску.

#![allow(clippy::unwrap_used, missing_docs)]

use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use cv_core::cancel::Cancel;
use cv_fileops::copy::{CopyProgress, copy, data_size};
use cv_fileops::disk;
use cv_fileops::error::Error;
use tempfile::TempDir;

const MIB: usize = 1 << 20;

struct Folder(TempDir);

impl Folder {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.0.path().join(relative)
    }

    /// Файл, у якому кожна частина має свій вміст.
    fn write(&self, relative: &str, size: usize) -> Vec<u8> {
        let data: Vec<u8> = (0..=250).cycle().take(size).collect();
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, &data).unwrap();
        data
    }

    fn set_modified(&self, relative: &str, time: SystemTime) {
        File::open(self.path(relative))
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    fn modified(&self, relative: &str) -> SystemTime {
        fs::metadata(self.path(relative))
            .unwrap()
            .modified()
            .unwrap()
    }
}

#[derive(Default)]
struct Recorder<'a> {
    files: Vec<PathBuf>,
    bytes: u64,
    chunks: u32,
    /// Після стількох байтів просить зупинитися.
    cancel: Option<(u64, &'a Cancel)>,
}

impl CopyProgress for Recorder<'_> {
    fn file_started(&mut self, path: &Path) {
        self.files.push(path.to_owned());
    }

    fn copied(&mut self, bytes: u64) {
        self.bytes += bytes;
        self.chunks += 1;
        if let Some((after, cancel)) = self.cancel
            && self.bytes >= after
        {
            cancel.cancel();
        }
    }
}

fn long_ago() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_hours(441_000)
}

#[test]
fn a_copied_file_has_the_same_data_time_and_permissions_and_reports_every_chunk() {
    let folder = Folder::new();
    let data = folder.write("a.bin", 3 * MIB + 17);
    folder.set_modified("a.bin", long_ago());
    fs::set_permissions(folder.path("a.bin"), PermissionsExt::from_mode(0o740)).unwrap();

    let mut progress = Recorder::default();
    copy(
        &folder.path("a.bin"),
        &folder.path("b.bin"),
        &mut progress,
        &Cancel::new(),
    )
    .unwrap();
    assert_eq!(fs::read(folder.path("b.bin")).unwrap(), data);
    assert_eq!(folder.modified("b.bin"), long_ago());
    let mode = fs::metadata(folder.path("b.bin"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o740);
    assert_eq!(progress.files, [folder.path("a.bin")]);
    assert_eq!(progress.bytes, data.len() as u64);
    assert_eq!(progress.chunks, 4);
}

#[test]
fn a_copied_folder_has_everything_and_its_size_is_what_was_reported() {
    let folder = Folder::new();
    folder.write("src/a.bin", 1000);
    folder.write("src/sub/b.bin", 2_000_000);
    folder.write("src/sub/deeper/c.bin", 0);
    fs::create_dir(folder.path("src/empty")).unwrap();
    // Посилання розкривається: у копії — сам файл.
    folder.write("outside.bin", 5);
    symlink(folder.path("outside.bin"), folder.path("src/link.bin")).unwrap();
    folder.set_modified("src/sub", long_ago());

    let mut progress = Recorder::default();
    let (from, to) = (folder.path("src"), folder.path("dst"));
    copy(&from, &to, &mut progress, &Cancel::new()).unwrap();
    for file in ["a.bin", "sub/b.bin", "sub/deeper/c.bin", "link.bin"] {
        assert_eq!(
            fs::read(from.join(file)).unwrap(),
            fs::read(to.join(file)).unwrap()
        );
    }
    assert!(!to.join("link.bin").is_symlink());
    assert!(to.join("empty").is_dir());
    assert_eq!(folder.modified("dst/sub"), long_ago());
    assert_eq!(progress.files.len(), 4);
    assert_eq!(progress.bytes, 2_001_005);
    assert_eq!(data_size(&from, &Cancel::new()), 2_001_005);
    assert_eq!(data_size(&folder.path("missing"), &Cancel::new()), 0);
}

#[test]
fn what_already_exists_is_neither_overwritten_nor_deleted() {
    let folder = Folder::new();
    folder.write("a.bin", 100);
    folder.write("src/x.bin", 1);
    let existing = folder.write("b.bin", 10);
    symlink("nowhere", folder.path("broken")).unwrap();

    for (from, to) in [
        ("a.bin", "b.bin"),
        ("src", "b.bin"),
        ("a.bin", "src"),
        ("a.bin", "broken"),
    ] {
        let (from, to) = (folder.path(from), folder.path(to));
        for result in [
            copy(&from, &to, &mut (), &Cancel::new()).map(drop),
            disk::rename(&from, &to),
            disk::create_file(&to),
            disk::create_directory(&to),
        ] {
            assert!(matches!(result, Err(Error::AlreadyExists(path)) if path == to));
        }
    }
    assert_eq!(fs::read(folder.path("b.bin")).unwrap(), existing);
    assert!(folder.path("a.bin").exists() && folder.path("src/x.bin").exists());
    assert!(folder.path("broken").is_symlink());
}

/// Дві назви одного файла тут — як на томі, де регістр не важить: система каже, що
/// перейменувала, а нічого не робить.
#[test]
fn a_name_in_another_case_is_taken_if_it_leads_to_the_same_file() {
    let folder = Folder::new();
    folder.write("photo.JPG", 1);
    let (from, to) = (folder.path("photo.JPG"), folder.path("photo.jpg"));
    disk::rename(&from, &to).unwrap();
    disk::rename(&to, &from).unwrap();
    fs::hard_link(&from, &to).unwrap();
    let result = disk::rename(&from, &to);
    assert!(matches!(result, Err(Error::AlreadyExists(path)) if path == to));
}

#[test]
fn a_cancelled_copy_leaves_nothing_and_keeps_the_original() {
    let folder = Folder::new();
    folder.write("src/a.bin", 2 * MIB);
    folder.write("src/sub/b.bin", 2 * MIB);
    for from in ["src", "src/a.bin"] {
        let cancel = Cancel::new();
        let mut progress = Recorder {
            cancel: Some((1, &cancel)),
            ..Recorder::default()
        };
        let (from, to) = (folder.path(from), folder.path("dst"));
        let result = copy(&from, &to, &mut progress, &cancel);
        assert!(result.unwrap_err().is_cancelled());
        assert!(!to.exists());
        assert!(folder.path("src/a.bin").exists() && folder.path("src/sub/b.bin").exists());
    }
}

#[test]
fn a_folder_that_cannot_be_copied_whole_is_not_copied_at_all() {
    let folder = Folder::new();
    folder.write("src/a.bin", 10);
    symlink("nowhere", folder.path("src/broken")).unwrap();
    let to = folder.path("dst");
    assert!(matches!(
        copy(&folder.path("src"), &to, &mut (), &Cancel::new()),
        Err(Error::Io(path, _)) if path == folder.path("src/broken")
    ));
    assert!(!to.exists());

    // Канал: читання з нього ніколи б не скінчилося.
    let pipe = folder.path("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    assert!(matches!(
        copy(&pipe, &to, &mut (), &Cancel::new()),
        Err(Error::NotAFile(_))
    ));
}

#[test]
fn a_link_back_to_an_outer_folder_is_refused_and_a_repeated_folder_is_not() {
    let folder = Folder::new();
    folder.write("src/dir/a.bin", 10);
    symlink("dir", folder.path("src/same")).unwrap();
    let (from, to) = (folder.path("src"), folder.path("dst"));
    copy(&from, &to, &mut (), &Cancel::new()).unwrap();
    assert!(folder.path("dst/same/a.bin").exists() && folder.path("dst/dir/a.bin").exists());
    assert_eq!(data_size(&from, &Cancel::new()), 20);
    fs::remove_dir_all(&to).unwrap();

    for link in ["src/dir/one", "src/dir/two"] {
        symlink("..", folder.path(link)).unwrap();
    }
    assert_eq!(data_size(&from, &Cancel::new()), 20);
    let result = copy(&from, &to, &mut (), &Cancel::new());
    assert!(matches!(result, Err(Error::LinkLoop(_))), "{result:?}");
    assert!(!to.exists());
}

#[test]
fn deleting_a_link_keeps_what_it_leads_to() {
    let folder = Folder::new();
    folder.write("dir/a.bin", 1);
    symlink(folder.path("dir"), folder.path("link")).unwrap();
    // Чекали на файл, а там тека: це вже не те, що мали видалити.
    for path in ["dir", "missing"] {
        let result = disk::delete(&folder.path(path), false);
        assert!(matches!(result, Err(Error::Io(_, _))), "{path}");
    }
    disk::delete(&folder.path("link"), false).unwrap();
    assert!(folder.path("dir/a.bin").exists());
    disk::delete(&folder.path("dir"), true).unwrap();
    assert!(!folder.path("dir").exists());
}

#[test]
fn a_name_is_one_part_of_a_path() {
    for name in ["a.txt", " a", "…", "a\\b", ".hidden", "..."] {
        assert!(disk::is_valid_name(name), "{name}");
    }
    for name in ["", "  ", ".", "..", "a/b", "/", "a\0b"] {
        assert!(!disk::is_valid_name(name), "{name:?}");
    }
}

#[test]
fn volumes_are_told_apart() {
    let folder = Folder::new();
    folder.write("a.bin", 1);
    let file = folder.path("a.bin");
    assert!(!disk::is_on_other_volume(
        &file,
        &folder.path("missing/b.bin")
    ));
    assert!(disk::is_on_other_volume(&file, Path::new("/proc/b.bin")));
}
