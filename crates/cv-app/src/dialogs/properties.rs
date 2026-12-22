//! Властивості файла, теки чи кількох одразу.

use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cv_core::cancel::Cancel;
use cv_core::fs::{DirectorySize, directory_size, resolve_links};
use cv_core::path;
use cv_desktop::access::{Permissions, owner};
use gtk::prelude::*;
use gtk::{gio, glib};

use super::Dialog;
use crate::files::entry::common_directory;
use crate::files::{Entry, Pictures};
use crate::widgets::form::{Form, card};
use crate::widgets::{Picture, message, primary_button, stack};

/// Сторона зображення біля назви.
const PICTURE_SIZE: i32 = 64;
/// Як часто показувати, скільки вже нараховано.
const REFRESH: Duration = Duration::from_millis(100);

/// Те, що рахується: теки з усім умістом і те, що вже відомо без підрахунку.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Contents {
    directories: Vec<PathBuf>,
    known: DirectorySize,
}

impl Contents {
    /// Кілька елементів рахуються й самі. Те, що лежить у вибраній поруч теці (так буває в
    /// результатах пошуку), пораховано разом із нею.
    fn of(entries: &[Entry]) -> Self {
        let directories: HashSet<_> = entries
            .iter()
            .filter(|entry| entry.is_directory())
            .map(Entry::path)
            .collect();
        let mut contents = Self::default();
        for entry in entries {
            let is_inside =
                path::ancestors(entry.directory()).any(|directory| directories.contains(directory));
            if is_inside {
                continue;
            }
            if entry.is_directory() {
                contents.directories.push(entry.path().into());
                contents.known.directories += u64::from(entries.len() > 1);
            } else {
                contents.known.files += 1;
                contents.known.bytes += entry.details().size;
            }
        }
        contents
    }
}

/// Показує вікно властивостей; воно не заважає працювати з головним.
pub fn show(parent: &gtk::Window, entries: &[Entry], pictures: &Rc<Pictures>, unit_limit: u64) {
    let title = match entries {
        [] => return,
        [entry] => entry.name().to_owned(),
        entries => format!("{} items", grouped(entries.len() as u64)),
    };
    let dialog = Dialog::new(parent, &format!("Properties for: {title}"));
    dialog.window().set_resizable(false);

    let same_kind = entries
        .iter()
        .all(|entry| entry.compare_kind(&entries[0]).is_eq());
    let heading = stack(gtk::Orientation::Horizontal, &["gap-4"]);
    if same_kind {
        heading.append(&picture(&entries[0], pictures));
    }
    let names = stack(gtk::Orientation::Vertical, &["gap-1"]);
    names.set_valign(gtk::Align::Center);
    names.append(&message(&title, &["text-title"]));
    names.append(&message(&location(entries), &["text-small", "muted"]));
    heading.append(&names);
    dialog.body().append(&heading);

    let form = Form::facts();
    let data = match entries {
        [entry] => Path::new(&entry.path())
            .metadata()
            .or_else(|_| Path::new(&entry.path()).symlink_metadata())
            .ok(),
        _ => None,
    };
    if let [entry] = entries
        && entry.is_link()
    {
        form.add_fact("Link to", &link_target(&entry.path()));
    }
    let kind = if same_kind {
        entries[0].kind()
    } else {
        "Multiple types".to_owned()
    };
    form.add_fact("Type", &kind);
    let size = form.add_fact("Size", "Counting…");
    match entries {
        [entry] if !entry.is_directory() => {
            size.set_label(&size_text(entry.details().size, unit_limit));
        }
        entries => {
            let inside = form.add_fact("Contains", "Counting…");
            count(dialog.window(), entries.to_vec(), unit_limit, size, inside);
        }
    }
    let facts = card(None);
    facts.append(form.widget());
    dialog.body().append(&facts);

    if let ([entry], Some(data)) = (entries, data) {
        for (name, time) in [
            ("Created", data.created()),
            ("Modified", data.modified()),
            ("Accessed", data.accessed()),
        ] {
            // Не кожна файлова система пам'ятає час створення.
            form.add_fact(name, &time.map_or("Unknown".to_owned(), crate::time::long));
        }
        let owner = owner(Path::new(&entry.path())).unwrap_or_else(|| "Unknown".to_owned());
        form.add_fact("Owner", &owner);

        let permissions = Permissions::new(data.mode(), entry.is_directory());
        let form = Form::facts();
        form.add_fact("Owner", permissions.owner());
        form.add_fact("Group", permissions.group());
        form.add_fact("Others", permissions.others());
        let access = card(Some("Permissions"));
        access.append(form.widget());
        dialog.body().append(&access);
    }

    let close = primary_button("Close");
    close.connect_clicked(glib::clone!(
        #[weak(rename_to = window)]
        dialog.window(),
        move |_| window.close()
    ));
    dialog.add_default(&close);
    dialog.window().present();
}

fn picture(entry: &Entry, pictures: &Rc<Pictures>) -> Picture {
    let picture = Picture::new(PICTURE_SIZE);
    picture.set_valign(gtk::Align::Start);
    picture.set_link(entry.is_link());
    picture.set_paintable(Some(pictures.icon(entry, PICTURE_SIZE)));
    if Pictures::has_thumbnail(entry) {
        let (entry, pictures) = (entry.clone(), Rc::clone(pictures));
        glib::spawn_future_local(glib::clone!(
            #[weak]
            picture,
            async move {
                if let Some(thumbnail) = pictures.thumbnail(&entry, 0).await {
                    picture.set_paintable(Some(thumbnail.upcast()));
                }
            }
        ));
    }
    picture
}

/// Де лежить: шлях одного чи спільна тека кількох.
fn location(entries: &[Entry]) -> String {
    if let [entry] = entries {
        return entry.path();
    }
    match common_directory(entries.iter()) {
        Some(directory) => format!("All in {directory}"),
        None => "Various folders".to_owned(),
    }
}

/// Куди врешті веде посилання.
fn link_target(link: &str) -> String {
    match resolve_links(link, "/") {
        Some(target) if Path::new(&target).symlink_metadata().is_ok() => target,
        Some(target) => format!("{target} (missing)"),
        None => {
            let target = std::fs::read_link(link).unwrap_or_default();
            format!("{} (link loop)", target.display())
        }
    }
}

/// Рахує у фоні, показуючи, скільки вже є; закрите вікно спиняє підрахунок.
fn count(
    window: &gtk::Window,
    entries: Vec<Entry>,
    unit_limit: u64,
    size: gtk::Label,
    inside: gtk::Label,
) {
    let cancel = Arc::new(Cancel::new());
    window.connect_unmap(glib::clone!(
        #[strong]
        cancel,
        move |_| cancel.cancel()
    ));
    let latest = Arc::new(Mutex::new(DirectorySize::default()));
    let counting = gio::spawn_blocking({
        let latest = Arc::clone(&latest);
        move || {
            // Розмірів того, що ще не показувалося, теж ніхто не знає.
            let contents = Contents::of(&entries);
            directory_size(
                &contents.directories,
                contents.known,
                &mut |counted| *latest.lock().unwrap_or_else(PoisonError::into_inner) = counted,
                &cancel,
            )
        }
    });
    glib::spawn_future_local(async move {
        let mut counting = counting;
        loop {
            match glib::future_with_timeout(REFRESH, &mut counting).await {
                Ok(Ok(Ok(counted))) => {
                    show_count(counted, "", unit_limit, &size, &inside);
                    break;
                }
                // Вікно закрили.
                Ok(_) => break,
                Err(_) => {
                    let counted = *latest.lock().unwrap_or_else(PoisonError::into_inner);
                    show_count(counted, "…", unit_limit, &size, &inside);
                }
            }
        }
    });
}

/// `more` — позначка, що це ще не все.
fn show_count(
    counted: DirectorySize,
    more: &str,
    unit_limit: u64,
    size: &gtk::Label,
    inside: &gtk::Label,
) {
    size.set_label(&format!("{}{more}", size_text(counted.bytes, unit_limit)));
    let files = counted_text(counted.files, "file");
    let directories = counted_text(counted.directories, "folder");
    inside.set_label(&format!("{files}, {directories}{more}"));
}

/// «4.2 GiB (4,509,715,660 B)».
fn size_text(bytes: u64, unit_limit: u64) -> String {
    let short = cv_core::size::format(bytes, unit_limit);
    if short.ends_with(" B") {
        short
    } else {
        format!("{short} ({} B)", grouped(bytes))
    }
}

fn counted_text(count: u64, noun: &str) -> String {
    let ending = if count == 1 { "" } else { "s" };
    format!("{} {noun}{ending}", grouped(count))
}

/// Число з комами між тисячами.
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push(',');
        }
        text.push(digit);
    }
    text
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn thousands_are_separated() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(4_509_715_660), "4,509,715,660");
        assert_eq!(size_text(100, 4096), "100 B");
        assert_eq!(size_text(4_000_512, 4096), "3907 KiB (4,000,512 B)");
        assert_eq!(counted_text(1, "file"), "1 file");
    }

    #[test]
    fn several_entries_are_counted_once_each() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap();
        for (name, size) in [("dir/a", 1000), ("dir/sub/b", 2000), ("c", 30), ("d", 4)] {
            let file = folder.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, vec![0; size]).unwrap();
        }
        let entries = |names: &[&str]| {
            names
                .iter()
                .map(|name| Entry::at(&format!("{root}/{name}")).unwrap())
                .collect::<Vec<_>>()
        };

        // `dir/a` вибрано разом зі своєю текою.
        let mixed = entries(&["dir", "c", "dir/a"]);
        let contents = Contents::of(&mixed);
        let counted = directory_size(
            &contents.directories,
            contents.known,
            &mut |_| (),
            &Cancel::new(),
        )
        .unwrap();
        // Самі вибрані теж: c, a, b і теки dir, sub.
        assert_eq!(
            (counted.bytes, counted.files, counted.directories),
            (3030, 3, 2)
        );
        assert_eq!(location(&mixed), "Various folders");

        let files = entries(&["c", "d"]);
        let contents = Contents::of(&files);
        assert_eq!(contents.directories, [] as [std::path::PathBuf; 0]);
        assert_eq!((contents.known.bytes, contents.known.files), (34, 2));
        assert_eq!(location(&files), format!("All in {root}"));
    }

    #[test]
    fn a_link_shows_the_path_of_its_original() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        let at = |name: &str| root.join(name).to_str().unwrap().to_owned();
        fs::create_dir(at("orig")).unwrap();
        fs::write(at("orig/a"), "a").unwrap();
        symlink(at("orig"), at("dir_link")).unwrap();
        symlink(at("dir_link/a"), at("file_link")).unwrap();
        symlink(at("gone"), at("broken")).unwrap();
        symlink("loop_b", at("loop_a")).unwrap();
        symlink("loop_a", at("loop_b")).unwrap();

        assert_eq!(link_target(&at("dir_link")), at("orig"));
        assert_eq!(link_target(&at("file_link")), at("orig/a"));
        assert_eq!(
            link_target(&at("broken")),
            format!("{} (missing)", at("gone"))
        );
        assert_eq!(link_target(&at("loop_a")), "loop_b (link loop)");
    }
}
