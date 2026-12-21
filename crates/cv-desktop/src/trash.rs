//! Системний кошик через GIO, той самий, що у файловому менеджері системи.
//!
//! GIO не веде кошика в системних точках монтування (наприклад, `/tmp`). Там його замінює
//! `trash-cli`, якщо його встановлено.

use std::collections::HashMap;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use cv_core::fs::resolve_links;
use cv_core::path;
use cv_fileops::disk;
use cv_fileops::error::{Error, Result};
use cv_fileops::trash::{Trash, TrashContents};
use gio::prelude::*;
use gio::{Cancellable, File, FileCopyFlags, FileQueryInfoFlags, IOErrorEnum};

const TRASH: &str = "trash:///";

/// Кошик системи.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemTrash;

/// Елемент кошика.
#[derive(Debug)]
struct Item {
    /// `рік-місяць-деньTгодина:хвилина:секунда`: порівнюється як рядок.
    deleted: String,
    file: File,
}

/// Елементи за шляхом, з якого їх видалили; останній видалений — у кінці.
#[derive(Debug, Default)]
struct Contents(HashMap<String, Vec<Item>>);

impl Trash for SystemTrash {
    fn put(&self, path: &str) -> Result<()> {
        let result = File::for_path(path).trash(Cancellable::NONE);
        result.or_else(|error| {
            if error.matches(IOErrorEnum::NotSupported)
                && let Some(output) = run("trash-put", &["--", path], "")
            {
                return succeeded(path, &output);
            }
            Err(refused(path, &error))
        })
    }

    fn open(&self) -> Box<dyn TrashContents + '_> {
        // Без кошика GIO лишається ще `trash-cli`.
        Box::new(list().unwrap_or_default())
    }
}

impl TrashContents for Contents {
    fn restore(&mut self, path: &str) -> Result<()> {
        let Some(item) = self.take_newest(path) else {
            return restore_with_trash_cli(path);
        };
        item.file
            .move_(
                &File::for_path(path),
                FileCopyFlags::NOFOLLOW_SYMLINKS | FileCopyFlags::ALL_METADATA,
                Cancellable::NONE,
                None,
            )
            .map_err(|error| refused(path, &error))
    }
}

impl Contents {
    /// Те, що видалили за цим шляхом останнім.
    fn take_newest(&mut self, path: &str) -> Option<Item> {
        // Кошик може пам'ятати теку без посилань, через які до неї дійшли.
        let real = resolve_links(path::parent(path), "/")
            .map(|parent| path::combine(&parent, path::file_name(path)));
        let newest = [Some(path), real.as_deref()]
            .into_iter()
            .flatten()
            .max_by_key(|path| Some(&self.0.get(*path)?.last()?.deleted))?;
        self.0.get_mut(newest)?.pop()
    }
}

fn refused(path: &str, error: &gio::glib::Error) -> Error {
    Error::Trash(path.into(), error.message().to_owned())
}

/// Усе, що є в кошику.
fn list() -> std::result::Result<Contents, gio::glib::Error> {
    let trash = File::for_uri(TRASH);
    let attributes = [
        gio::FILE_ATTRIBUTE_STANDARD_NAME,
        gio::FILE_ATTRIBUTE_TRASH_ORIG_PATH,
        gio::FILE_ATTRIBUTE_TRASH_DELETION_DATE,
    ];
    let children = trash.enumerate_children(
        &attributes.map(gio::glib::GStr::as_str).join(","),
        FileQueryInfoFlags::NOFOLLOW_SYMLINKS,
        Cancellable::NONE,
    )?;
    let mut contents: HashMap<String, Vec<Item>> = HashMap::new();
    while let Some(info) = children.next_file(Cancellable::NONE)? {
        let Some(original) = info.attribute_byte_string(gio::FILE_ATTRIBUTE_TRASH_ORIG_PATH) else {
            continue;
        };
        let deleted = info.attribute_string(gio::FILE_ATTRIBUTE_TRASH_DELETION_DATE);
        contents.entry(original.into()).or_default().push(Item {
            deleted: deleted.map_or_else(String::new, Into::into),
            file: children.child(&info),
        });
    }
    for items in contents.values_mut() {
        items.sort_by(|left, right| left.deleted.cmp(&right.deleted));
    }
    Ok(Contents(contents))
}

/// Запускає програму; `None` — її немає.
fn run(program: &str, arguments: &[&str], input: &str) -> Option<Output> {
    let child = Command::new(program)
        .args(arguments)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(error) if error.kind() == ErrorKind::NotFound => return None,
        Err(error) => {
            log::warn!("{program}: {error}");
            return None;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        // Програма могла скінчитися, не читаючи.
        let _ = stdin.write_all(input.as_bytes());
    }
    child.wait_with_output().ok()
}

fn succeeded(path: &str, output: &Output) -> Result<()> {
    if output.status.success() {
        Ok(())
    } else {
        let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        Err(Error::Trash(path.into(), message))
    }
}

fn not_in_trash(path: &str) -> Error {
    Error::NotInTrash(path.into())
}

fn restore_with_trash_cli(path: &str) -> Result<()> {
    // На порожню відповідь він лише показує перелік.
    let listing = run("trash-restore", &[path], "\n").ok_or_else(|| not_in_trash(path))?;
    let listing = String::from_utf8_lossy(&listing.stdout);
    let index = newest_in_listing(&listing, path).ok_or_else(|| not_in_trash(path))?;
    let output =
        run("trash-restore", &[path], &format!("{index}\n")).ok_or_else(|| not_in_trash(path))?;
    succeeded(path, &output)?;
    // Відмову він теж може вважати успіхом.
    if disk::is_taken(Path::new(path)) {
        Ok(())
    } else {
        Err(not_in_trash(path))
    }
}

/// Номер, яким `trash-restore` позначив останній видалений елемент саме з цим шляхом. У
/// переліку можуть бути й сусіди з таким самим початком, а порядок залежить від версії.
fn newest_in_listing(listing: &str, path: &str) -> Option<u32> {
    listing
        .lines()
        .filter_map(|line| {
            // «   3 2024-05-01 12:00:00 /шлях/до/елемента»
            let (index, rest) = line.trim_start().split_once(' ')?;
            let (date, rest) = rest.split_once(' ')?;
            let (time, original) = rest.split_once(' ')?;
            (original == path).then_some(((date, time), index.parse::<u32>().ok()?))
        })
        .max_by_key(|&(deleted, _)| deleted)
        .map(|(_, index)| index)
}

#[cfg(test)]
mod tests {
    use super::newest_in_listing;

    #[test]
    fn the_newest_element_with_exactly_this_path_is_chosen() {
        let listing = "   0 2024-05-01 10:00:00 /home/u/report.txt
   1 2024-05-03 10:00:00 /home/u/report
   2 2024-05-02 10:00:00 /home/u/report/a.jpg
   3 2024-04-01 10:00:00 /home/u/report
   4 2024-05-04 10:00:00 /home/u/report 2
  10 2024-05-01 10:00:00 /home/u/my photos/a b.jpg
  11 2024-05-01 10:00:00 /home/u/my photos/a b.jpg
What file to restore [0..11]: No files were restored";
        for (path, expected) in [
            ("/home/u/report", Some(1)),
            ("/home/u/report/a.jpg", Some(2)),
            ("/home/u/my photos/a b.jpg", Some(11)),
            ("/home/u/my photos", None),
        ] {
            assert_eq!(newest_in_listing(listing, path), expected, "{path}");
        }
        assert_eq!(newest_in_listing("No files trashed", "/home/u"), None);
    }
}
