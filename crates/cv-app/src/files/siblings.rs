//! Зображення тієї самої теки: їх гортають у програмі перегляду, де відкрили одне з них.

use std::mem::size_of;

use cv_core::cancel::Cancel;
use cv_core::path;
use gtk::{gio, glib};

use super::Entry;
use super::listing::{self, Filter, Order};
use super::pictures::content_type;

/// Скільки байтів займе список у команді запуску. На неї й змінні середовища разом Linux дає
/// два мегабайти, а довшої не запускає.
const MAX_BYTES: usize = 1_800_000;

/// Шляхи зображень із теки файла `opened` у порядку `order`, по колу: спершу він сам, далі
/// наступні за ним, тоді ті, що перед ним. Якщо всі не вміщаються в команду, то найближчі.
///
/// Зображення — це файли тих типів `image/*`, що є в `types`. Прихованих серед решти немає:
/// Xviewer їх теж не гортає.
///
/// # Errors
///
/// Теку не прочитано.
pub fn images(
    opened: &str,
    types: &[glib::GString],
    order: Order,
) -> Result<Vec<String>, listing::Error> {
    let directory = path::parent(opened);
    let mut entries = listing::read_sorted(directory, &Filter::default(), order, &Cancel::new())?;
    let name = path::file_name(opened);
    // Якщо він сам прихований, його тут немає: тоді решта йде з початку теки.
    let place = entries.iter().position(|entry| entry.name() == name);
    entries.rotate_left(place.unwrap_or(0));
    let others = entries
        .iter()
        .filter(|entry| !entry.is_directory() && entry.name() != name && is_one_of(entry, types))
        .map(Entry::path);
    Ok(nearest(opened, others, MAX_BYTES))
}

/// Чи файл одного з цих типів. Вміст читається лише тоді, коли назви замало: `.png`, наприклад,
/// може бути й анімованим APNG, але програмі, яка відкриває PNG, це однаково.
fn is_one_of(entry: &Entry, types: &[glib::GString]) -> bool {
    // У типу буває кілька назв: `.ico` — це і `image/x-ico`, і `image/vnd.microsoft.icon`.
    let is_known = |own: &str| {
        own.starts_with("image/") && types.iter().any(|one| gio::content_type_equals(own, one))
    };
    let (guess, is_uncertain) = gio::content_type_guess(Some(entry.name()), None::<&[u8]>);
    is_known(&guess)
        || is_uncertain && content_type(&entry.path()).is_some_and(|own| is_known(&own))
}

/// Відкритий файл і найближчі до нього в колі з обох боків: скільки їх уміщається в `limit`
/// байтів. Решту `others` не читає.
fn nearest(
    opened: &str,
    mut others: impl DoubleEndedIterator<Item = String>,
    limit: usize,
) -> Vec<String> {
    let mut free = limit.saturating_sub(size(opened));
    let (mut after, mut before) = (vec![opened.to_owned()], Vec::new());
    loop {
        let is_after = after.len() <= before.len() + 1;
        let next = if is_after {
            others.next()
        } else {
            others.next_back()
        };
        let Some((path, rest)) =
            next.and_then(|path| free.checked_sub(size(&path)).map(|rest| (path, rest)))
        else {
            break;
        };
        free = rest;
        if is_after {
            after.push(path);
        } else {
            before.push(path);
        }
    }
    after.extend(before.into_iter().rev());
    after
}

/// Скільки шлях займе в команді: система рахує й нуль у кінці рядка, і вказівник на нього.
fn size(path: &str) -> usize {
    path.len() + 1 + size_of::<*const u8>()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::fs;
    use std::process::Command;

    use cv_core::settings::SortBy;

    use super::*;

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0\0\x10JFIF\0";

    #[test]
    fn images_go_around_from_the_opened_one() {
        let folder = tempfile::tempdir().unwrap();
        fs::create_dir(folder.path().join("5.jpg")).unwrap();
        for name in ["1.jpg", "2 {#гори #a b}.png", "3.txt", "4.gif", "8.ico"] {
            fs::write(folder.path().join(name), "").unwrap();
        }
        // З назви цих двох не видно, що вони таке.
        fs::write(folder.path().join("6"), JPEG).unwrap();
        fs::write(folder.path().join("7"), "just a text").unwrap();
        fs::write(folder.path().join("10.JPG"), "").unwrap();
        fs::write(folder.path().join(".hidden.jpg"), "").unwrap();

        let types = ["image/jpeg", "image/png", "image/x-ico"].map(glib::GString::from);
        let names = |opened: &str, is_reversed| -> Vec<_> {
            let order = Order {
                by: SortBy::Name,
                is_reversed,
            };
            let opened = folder.path().join(opened);
            let images = images(opened.to_str().unwrap(), &types, order);
            let images = images.unwrap().into_iter();
            images
                .map(|path| {
                    let name = path.strip_prefix(folder.path().to_str().unwrap()).unwrap();
                    name.trim_start_matches('/').to_owned()
                })
                .collect()
        };
        assert_eq!(
            names("2 {#гори #a b}.png", false),
            ["2 {#гори #a b}.png", "6", "8.ico", "10.JPG", "1.jpg"]
        );
        assert_eq!(
            names("6", true),
            ["6", "2 {#гори #a b}.png", "1.jpg", "10.JPG", "8.ico"]
        );
        // Відкрити можна й те, чого в списку не було б.
        assert_eq!(
            names("4.gif", false),
            [
                "4.gif",
                "6",
                "8.ico",
                "10.JPG",
                "1.jpg",
                "2 {#гори #a b}.png"
            ]
        );
        assert_eq!(names(".hidden.jpg", false)[..2], [".hidden.jpg", "1.jpg"]);
    }

    #[test]
    fn the_nearest_stay_when_all_do_not_fit() {
        let one = size("0");
        let nearest = |limit| {
            let others = ["1", "2", "3", "4", "5", "6"].map(str::to_owned);
            nearest("0", others.into_iter(), limit).concat()
        };
        assert_eq!(nearest(7 * one), "0123456");
        assert_eq!(nearest(5 * one), "01256");
        assert_eq!(nearest(4 * one + 1), "0126");
        assert_eq!(nearest(one), "0");
    }

    #[test]
    fn the_system_starts_a_command_with_the_longest_list() {
        let path = "/home/user/Pictures/2024/IMG_0001.jpg";
        let others = std::iter::repeat_n(path.to_owned(), 100_000);
        let longest = nearest(path, others, MAX_BYTES);
        assert!(longest.len() < 100_000);
        assert!(
            Command::new("true")
                .args(longest)
                .status()
                .unwrap()
                .success()
        );
    }
}
