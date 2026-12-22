//! Робота зі шляхами.
//!
//! Шлях тут — рядок, а не [`std::path::Path`]: рядками шляхи лежать і в базі колекції. Назви
//! файлів на Linux — байти, тож файл, назва якого не в UTF-8, програмі недоступний.
//!
//! Від цих правил залежать записані шляхи, а [`std::path`] у дрібницях поводиться інакше
//! (зайві роздільники, крапка на початку назви), тож кожна дія написана тут, а тест `path`
//! звіряє її з `fixtures/expected/path-tools.json`.

use std::borrow::Cow;

/// Роздільник частин шляху.
pub const SEPARATOR: char = '/';

/// Символи, яких не може бути в назві файла; на Linux їх лише два.
pub const INVALID_NAME_CHARS: &[char] = &['\0', SEPARATOR];
/// Символи, яких не може бути в шляху; на Linux лише один.
pub const INVALID_PATH_CHARS: &[char] = &['\0'];

/// Зводить шлях до повного, без зайвих і кінцевих роздільників.
///
/// `working_directory` — тека, від якої рахується відносний шлях. Шлях з самих пробілів
/// лишається як є.
#[must_use]
pub fn normalize(path: &str, working_directory: &str) -> String {
    if path.trim().is_empty() {
        return path.to_owned();
    }

    let mut full = resolve(path, working_directory);
    full.truncate(full.trim_end_matches(SEPARATOR).len());
    if full.is_empty() {
        full.push(SEPARATOR);
    }
    full
}

/// Частини шляху; кінцеві роздільники не рахуються.
pub fn explode(path: &str) -> impl Iterator<Item = &str> {
    path.trim_end_matches(SEPARATOR).split(SEPARATOR)
}

/// Склеює шлях і те, що до нього додається.
#[must_use]
pub fn combine(base: &str, suffix: &str) -> String {
    let base = base.trim_end_matches(SEPARATOR);
    let suffix = suffix.trim_matches(SEPARATOR);
    format!("{base}{SEPARATOR}{suffix}")
}

/// Батьківська тека; порожній рядок, якщо її немає. Шлях не зводиться.
#[must_use]
pub fn parent(path: &str) -> &str {
    let trimmed = path.trim_end_matches(SEPARATOR);
    let Some(index) = trimmed.rfind(SEPARATOR) else {
        return "";
    };

    // Зайві роздільники перед назвою до батьківської теки не належать, а корінь лишається.
    let cut = trimmed[..index].trim_end_matches(SEPARATOR);
    if cut.is_empty() { &trimmed[..1] } else { cut }
}

/// Сам шлях і всі теки над ним, знизу вгору.
pub fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(path), |path| {
        let parent = parent(path);
        (!parent.is_empty() && parent.len() < path.len()).then_some(parent)
    })
}

/// Назва з розширенням: усе після останнього роздільника. Шлях не зводиться.
#[must_use]
pub fn file_name(path: &str) -> &str {
    let trimmed = path.trim_end_matches(SEPARATOR);
    match trimmed.rfind(SEPARATOR) {
        Some(index) => &trimmed[index + SEPARATOR.len_utf8()..],
        None => trimmed,
    }
}

/// Розширення разом із крапкою; порожнє, якщо крапки немає або вона остання.
///
/// Крапка на початку назви теж дає розширення: у `.gitignore` воно
/// `.gitignore`.
#[must_use]
pub fn extension(path: &str) -> &str {
    let name = file_name(path);
    match name.rfind('.') {
        Some(index) if index + 1 < name.len() => &name[index..],
        _ => "",
    }
}

/// Усі розширення назви: те, що йде після кожної крапки, крім останнього символу.
///
/// Для `b.tar.gz` це `tar.gz` і `gz` — так знаходяться складені розширення.
pub fn extensions(path: &str) -> impl Iterator<Item = &str> {
    let name = file_name(path);
    let last = name.len().saturating_sub(1);
    name.char_indices()
        .filter(move |&(index, symbol)| symbol == '.' && index < last)
        .map(move |(index, _)| &name[index + 1..])
}

/// Шлях `path` від теки `directory` (`.` — сама тека), якщо він у ній.
///
/// Обидва мають бути повними шляхами; кінцевий роздільник лишається, а зайві
/// прибираються.
#[must_use]
pub fn relative_to(directory: &str, path: &str, working_directory: &str) -> Option<String> {
    let full = resolve(path, working_directory);
    let base = resolve(directory, working_directory);
    let base = base.trim_end_matches(SEPARATOR);

    if full.trim_end_matches(SEPARATOR) == base {
        return Some(String::from("."));
    }

    full.strip_prefix(base)?
        .strip_prefix(SEPARATOR)
        .map(ToOwned::to_owned)
}

/// Чи однакові два шляхи після зведення.
#[must_use]
pub fn paths_are_equal(left: &str, right: &str, working_directory: &str) -> bool {
    normalize(left, working_directory) == normalize(right, working_directory)
}

/// Повний шлях без звертання до диска: відносний рахується від `working_directory`,
/// `.` і `..` прибираються, зайві роздільники теж. Кінцевий роздільник лишається.
fn resolve(path: &str, working_directory: &str) -> String {
    let rooted = if path.starts_with(SEPARATOR) {
        Cow::Borrowed(path)
    } else {
        Cow::Owned(combine(working_directory, path))
    };

    let mut parts: Vec<&str> = Vec::new();
    for part in rooted.split(SEPARATOR) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }

    let trailing = rooted.ends_with(SEPARATOR) && !parts.is_empty();

    let mut full = String::with_capacity(rooted.len());
    for part in parts {
        full.push(SEPARATOR);
        full.push_str(part);
    }
    if full.is_empty() || trailing {
        full.push(SEPARATOR);
    }
    full
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_of_only_spaces_is_left_alone() {
        assert_eq!(normalize("  ", "/home"), "  ");
        assert_eq!(normalize("", "/home"), "");
    }

    #[test]
    fn ancestors_go_from_the_path_itself_up_to_the_root() {
        assert_eq!(ancestors("/a/b").collect::<Vec<_>>(), ["/a/b", "/a", "/"]);
        assert_eq!(ancestors("/").collect::<Vec<_>>(), ["/"]);
    }

    #[test]
    fn dots_are_removed_without_touching_the_disk() {
        assert_eq!(normalize("/a/../b/./c", "/home"), "/b/c");
        assert_eq!(normalize("../x", "/home/user"), "/home/x");
        assert_eq!(normalize("/../..", "/home"), "/");
    }

    #[test]
    fn a_dot_at_the_start_of_a_name_is_still_an_extension() {
        assert_eq!(extension("/a/.gitignore"), ".gitignore");
        assert_eq!(extension("/a/b."), "");
        assert_eq!(
            extensions("/a/b.tar.gz").collect::<Vec<_>>(),
            ["tar.gz", "gz"]
        );
    }

    #[test]
    fn a_path_inside_a_directory_keeps_its_own_text() {
        assert_eq!(relative_to("/a", "/a/b/", "/home").as_deref(), Some("b/"));
        assert_eq!(relative_to("/a", "/a", "/home").as_deref(), Some("."));
        assert_eq!(relative_to("/a", "/a/../b", "/home"), None);
    }
}
