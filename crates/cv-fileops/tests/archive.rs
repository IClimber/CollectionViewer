//! Архіви: створення, розпакування, захист від виходу за межі теки й скасування.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs::{self, File};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;
use std::time::{Duration, SystemTime};

use common::Desk;
use cv_fileops::archive::{is_archive, pack, unpack};
use cv_fileops::error::Error;

/// Запускає програму в теці проби.
fn shell(desk: &Desk, command: &str) {
    let status = Command::new("sh")
        .args(["-c", command])
        .current_dir(desk.path(""))
        .status();
    assert!(status.unwrap().success(), "{command}");
}

#[test]
fn a_zip_round_trip_keeps_files_folders_and_times() {
    let desk = Desk::of(&["src/фото {#t}.txt=alpha", "src/dir/deep/b.txt=beta", "out/"]);
    let time = SystemTime::UNIX_EPOCH + Duration::from_hours(441_000);
    let file = File::open(desk.path("src/фото {#t}.txt")).unwrap();
    file.set_modified(time).unwrap();

    let sources = desk.paths(&["src/фото {#t}.txt", "src/dir"]);
    let archive = pack(&sources, &desk.path("out"), "pack", &desk.context()).unwrap();
    assert_eq!(archive, desk.path("out/pack.zip"));
    let folder = unpack(&archive, &desk.path("out"), &desk.context()).unwrap();
    assert_eq!(folder, desk.path("out/pack"));
    assert_eq!(desk.tree("out/pack"), desk.tree("src"));
    let data = fs::metadata(desk.path("out/pack/фото {#t}.txt")).unwrap();
    assert_eq!(data.modified().unwrap(), time);
    desk.check();

    // Другий раз — поруч, під вільною назвою.
    let again = pack(&sources, &desk.path("out"), "pack", &desk.context()).unwrap();
    assert_eq!(again, desk.path("out/pack (1).zip"));
    let folder = unpack(&archive, &desk.path("out"), &desk.context()).unwrap();
    assert_eq!(folder, desk.path("out/pack (1)"));
    desk.check();
}

#[test]
fn elements_of_one_name_from_different_folders_are_all_packed() {
    let desk = Desk::closed(&["a/x.txt=1", "b/x.txt=2", "c/x.txt/.y=3", "empty/"]);
    let sources = desk.paths(&["a/x.txt", "b/x.txt", "c/x.txt", "empty"]);
    let archive = pack(&sources, &desk.path(""), "all", &desk.context()).unwrap();
    unpack(&archive, &desk.path(""), &desk.context()).unwrap();
    assert_eq!(
        desk.tree("all"),
        ["x (2).txt=2", "x.txt (2)/.y=3", "x.txt=1"]
    );
}

#[test]
fn what_cannot_be_packed_whole_leaves_no_archive() {
    let desk = Desk::of(&["src/a.txt"]);
    symlink("nowhere", desk.path("src/broken")).unwrap();
    let sources = desk.paths(&["src"]);
    let result = pack(&sources, &desk.path(""), "bad", &desk.context());
    assert!(matches!(result, Err(Error::Io(_, _))), "{result:?}");
    let named = pack(&sources, &desk.path(""), "a/b", &desk.context());
    assert!(matches!(named, Err(Error::InvalidName(_))));
    assert!(!desk.app.has("bad.zip"));
    desk.check();
}

#[test]
fn tar_archives_keep_links_and_single_files_are_unpacked_too() {
    let desk = Desk::closed(&["t/x.txt=x", "t/dir/y.txt=y", "note.txt=note", "t/empty/"]);
    shell(&desk, "ln -s x.txt t/soft && ln t/x.txt t/hard");
    shell(
        &desk,
        "tar -czf data.tar.gz -C t . && tar -cf data.tar -C t .",
    );
    shell(
        &desk,
        "cp data.tar.gz tar-inside.gz && gzip -k note.txt && mv note.txt.gz memo.txt.gz",
    );
    desk.app.open();

    let expected = [
        "dir/y.txt=y",
        "empty/",
        "hard=x",
        "soft -> x.txt",
        "x.txt=x",
    ];
    for (archive, folder) in [
        ("data.tar.gz", "data"),
        ("data.tar", "data (1)"),
        ("tar-inside.gz", "tar-inside"),
    ] {
        let unpacked = unpack(&desk.path(archive), &desk.path(""), &desk.context());
        assert_eq!(unpacked.unwrap(), desk.path(folder));
        assert_eq!(desk.tree(folder), expected, "{archive}");
    }
    unpack(&desk.path("memo.txt.gz"), &desk.path(""), &desk.context()).unwrap();
    assert_eq!(desk.tree("memo.txt"), ["memo.txt=note"]);
    desk.check();
}

/// Tar, у якому назви такі, як написано: звичайні програми їх чистять.
fn evil_tar(desk: &Desk, script: &str) {
    let script = format!(
        "import tarfile, io\n\
         t = tarfile.open('evil.tar', 'w')\n\
         def file(name):\n    i = tarfile.TarInfo(name); i.size = 4; t.addfile(i, io.BytesIO(b'evil'))\n\
         def link(name, to, kind):\n    i = tarfile.TarInfo(name); i.type = kind; i.linkname = to; t.addfile(i)\n\
         file('ok.txt')\n{script}\nt.close()"
    );
    let status = Command::new("python3")
        .args(["-I", "-c", &script])
        .current_dir(desk.path("box"))
        .status();
    assert!(status.unwrap().success());
}

#[test]
fn an_archive_cannot_write_outside_its_folder() {
    for script in [
        "file('../../escaped.txt')",
        "file('dir/../../../escaped.txt')",
        "link('out', '../..', tarfile.SYMTYPE); file('out/escaped.txt')",
        "link('hard', '../../victim.txt', tarfile.LNKTYPE)",
    ] {
        let desk = Desk::closed(&["box/", "victim.txt=mine"]);
        evil_tar(&desk, script);
        desk.app.open();
        let result = unpack(
            &desk.path("box/evil.tar"),
            &desk.path("box"),
            &desk.context(),
        );
        assert!(
            matches!(result, Err(Error::Archive(_, _))),
            "{script}: {result:?}"
        );
        assert!(!desk.app.has("escaped.txt") && !desk.app.has("box/escaped.txt"));
        assert!(!desk.app.has("box/evil"), "{script}");
        assert_eq!(fs::read_to_string(desk.path("victim.txt")).unwrap(), "mine");
        desk.check();
    }
    // Абсолютний шлях стає шляхом у теці.
    let desk = Desk::closed(&["box/"]);
    evil_tar(&desk, "file('/etc/absolute.txt')");
    unpack(
        &desk.path("box/evil.tar"),
        &desk.path("box"),
        &desk.context(),
    )
    .unwrap();
    assert_eq!(
        desk.tree("box/evil"),
        ["etc/absolute.txt=evil", "ok.txt=evil"]
    );
}

#[test]
fn an_archive_inside_the_packed_folder_does_not_pack_itself() {
    let desk = Desk::of(&["src/a.txt=a"]);
    let archive = pack(
        &desk.paths(&["src"]),
        &desk.path("src"),
        "z",
        &desk.context(),
    )
    .unwrap();
    unpack(&archive, &desk.path(""), &desk.context()).unwrap();
    assert_eq!(desk.tree("z"), ["src/a.txt=a"]);

    symlink(".", desk.path("src/loop")).unwrap();
    let looped = pack(&desk.paths(&["src"]), &desk.path(""), "y", &desk.context());
    assert!(matches!(looped, Err(Error::LinkLoop(_))), "{looped:?}");
    assert!(!desk.app.has("y.zip"));
    desk.check();
}

#[test]
fn unpacked_files_have_no_rights_of_their_own_and_closed_folders_are_removed() {
    let desk = Desk::closed(&["t/ro/program=p", "t/ro/deep/a.txt=a", "t/big=b"]);
    shell(
        &desk,
        "chmod 6755 t/ro/program && chmod 555 t/ro t/ro/deep \
         && tar -cf good.tar -C t ro big && chmod -R u+w t",
    );
    // Обірвано посеред останнього файла, коли закрита тека вже розпакована.
    let data = fs::read(desk.path("good.tar")).unwrap();
    let cut = data.windows(3).rposition(|part| part == b"big").unwrap() + 100;
    fs::write(desk.path("cut.tar"), &data[..cut]).unwrap();
    desk.app.open();

    unpack(&desk.path("good.tar"), &desk.path(""), &desk.context()).unwrap();
    let program = fs::metadata(desk.path("good/ro/program")).unwrap();
    assert_eq!(program.permissions().mode() & 0o7777, 0o755);
    fs::remove_dir_all(desk.path("good/ro/deep")).unwrap();
    desk.sync();

    assert!(unpack(&desk.path("cut.tar"), &desk.path(""), &desk.context()).is_err());
    assert!(!desk.app.has("cut"));
    desk.check();
}

#[test]
fn a_broken_archive_and_not_an_archive_leave_no_folder() {
    let desk = Desk::of(&["broken.zip=not a zip", "broken.gz=no", "photo.jpg"]);
    for file in ["broken.zip", "broken.gz", "photo.jpg", "missing.zip"] {
        assert!(unpack(&desk.path(file), &desk.path(""), &desk.context()).is_err());
    }
    assert_eq!(desk.tree("").len(), 3);
    desk.check();
}

#[test]
fn archives_are_known_by_their_extension() {
    for name in [
        "a.zip", "a.RAR", "a.7z", "a.gzip", "a.tar.gz", "a.tar", "b.gz",
    ] {
        assert!(is_archive(&format!("/x/{name}")), "{name}");
    }
    for name in ["a.jpg", "zip", "a.zip.txt"] {
        assert!(!is_archive(&format!("/x/{name}")), "{name}");
    }
}

#[test]
fn a_cancelled_archive_or_folder_is_removed() {
    let desk = Desk::of(&["src/a.txt", "src/b.txt"]);
    let large: Vec<u8> = (0..3_000_000_u32)
        .map(|n| n.wrapping_mul(2_654_435_761).to_le_bytes()[3])
        .collect();
    fs::write(desk.path("src/large.bin"), large).unwrap();
    desk.sync();
    let sources = desk.paths(&["src"]);
    let archive = pack(&sources, &desk.path(""), "full", &desk.context()).unwrap();
    let before = desk.app.paths();

    let directory = desk.path("");
    for reports in 1..6 {
        let (packed, _) = desk.cancelled_after(reports, |context| {
            pack(&sources, &directory, "new", context)
        });
        assert!(packed.unwrap_err().is_cancelled());
        assert!(!desk.app.has("new.zip"));

        let (unpacked, _) =
            desk.cancelled_after(reports, |context| unpack(&archive, &directory, context));
        assert!(unpacked.unwrap_err().is_cancelled());
        assert!(!desk.app.has("full"));
        assert_eq!(desk.app.paths(), before);
        desk.check();
    }
}

/// Windows стискає великі файли методом Deflate64. Дані, стиснуті звичайним Deflate без довгих
/// повторів, для нього теж справні, тож досить змінити номер методу в обох заголовках.
#[test]
fn a_zip_with_deflate64_is_unpacked() {
    let desk = Desk::of(&["src/a.txt=some text"]);
    let archive = pack(&[desk.path("src")], &desk.path(""), "big", &desk.context()).unwrap();
    let mut data = fs::read(&archive).unwrap();
    for (signature, method) in [(b"PK\x03\x04", 8), (b"PK\x01\x02", 10)] {
        let header = data.windows(4).position(|part| part == signature).unwrap();
        assert_eq!(data[header + method], 8);
        data[header + method] = 9;
    }
    fs::write(&archive, data).unwrap();

    unpack(&archive, &desk.path(""), &desk.context()).unwrap();
    assert_eq!(desk.tree("big"), ["src/a.txt=some text"]);
}
