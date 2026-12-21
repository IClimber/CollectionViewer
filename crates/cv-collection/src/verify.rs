//! Перевірка, що індекс — точна копія диска.
//!
//! Диск обходиться тут окремо від [`crate::index`]: інакше помилка в його обході лишилася б
//! непоміченою.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use cv_core::name::tags::{parse_tags, remove_tags};
use cv_core::path;
use cv_media::still::Still;
use rayon::prelude::*;
use rusqlite::Connection;

use crate::element::{Element, ElementKind};
use crate::error::Result;
use crate::index::SERVICE_DIRECTORY;
use crate::search::Search;

/// Усе, у чому індекс розійшовся з диском або сам із собою: зайві й відсутні елементи, їхні
/// типи, батьки, назви без блоку тегів і теги, рядки без пари й індекс назв. `with_hidden` —
/// чи мають бути в ньому приховані файли.
///
/// # Errors
///
/// Базу чи диск не прочитати.
pub fn index_problems(
    connection: &Connection,
    root: &Path,
    with_hidden: bool,
) -> Result<Vec<String>> {
    let mut on_disk = BTreeMap::new();
    list(root, "", with_hidden, &mut on_disk)?;
    let elements = Search::default().run(connection)?;
    let ids: BTreeMap<&str, i64> = elements
        .iter()
        .map(|element| (element.path.as_str(), element.id))
        .collect();

    let missing = on_disk
        .keys()
        .filter(|path| !ids.contains_key(path.as_str()));
    let mut problems: Vec<String> = missing
        .map(|path| format!("Немає в базі: {path}"))
        .collect();
    let mut tags_of = connection.prepare(
        "SELECT t.name FROM tags t JOIN elements_tags et ON et.tag_id = t.id
         WHERE et.element_id = ?1",
    )?;
    for element in &elements {
        let stored = tags_of
            .query_map([element.id], |row| row.get(0))?
            .collect::<rusqlite::Result<Vec<String>>>()?;
        problems.extend(element_problem(element, stored, &on_disk, &ids));
    }

    let orphans = connection
        .prepare("SELECT \"table\" FROM pragma_foreign_key_check")?
        .query_map([], |row| row.get(0))?
        .collect::<rusqlite::Result<Vec<String>>>()?;
    let orphans = orphans.into_iter();
    problems.extend(orphans.map(|table| format!("Рядок {table} посилається на те, чого немає")));
    // З rank = 1 ця перевірка звіряє індекс назв із таблицею.
    let names = "INSERT INTO elements_fts(elements_fts, rank) VALUES('integrity-check', 1)";
    if let Err(error) = connection.execute_batch(names) {
        problems.push(format!("Індекс назв розійшовся з таблицею: {error}"));
    }
    Ok(problems)
}

/// Файли, у яких порахований `p_hash` не такий, як збережений.
///
/// # Errors
///
/// Базу не прочитати.
pub fn hash_problems(connection: &Connection, root: &Path) -> Result<Vec<String>> {
    let elements = Search::default().run(connection)?;
    let problems = elements.par_iter().filter_map(|element| {
        let (path, stored) = (&element.path, element.p_hash?);
        match Still::of(&root.join(path)).and_then(|still| still.p_hash()) {
            Ok(p_hash) if p_hash == stored => None,
            Ok(p_hash) => Some(format!(
                "p_hash {stored:016x}, а має бути {p_hash:016x}: {path}"
            )),
            Err(error) => Some(format!("p_hash не порахувати ({error}): {path}")),
        }
    });
    Ok(problems.collect())
}

fn element_problem(
    element: &Element,
    mut stored: Vec<String>,
    on_disk: &BTreeMap<String, ElementKind>,
    ids: &BTreeMap<&str, i64>,
) -> Option<String> {
    let path = &element.path;
    let name = path::file_name(path);
    let mut tags = parse_tags(name);
    tags.sort();
    stored.sort();
    match on_disk.get(path) {
        None => Some(format!("Немає на диску: {path}")),
        Some(kind) if *kind != element.kind => Some(format!("Не той тип: {path}")),
        Some(_) if element.name != remove_tags(name) => Some(format!("Не та назва: {path}")),
        Some(_) if element.parent.as_ref() != ids.get(path::parent(path)) => {
            Some(format!("Не та тека: {path}"))
        }
        Some(_) if stored != tags => Some(format!("Не ті теги {stored:?}: {path}")),
        Some(_) => None,
    }
}

/// Усе, що має бути в індексі: без службової теки й посилань.
fn list(
    directory: &Path,
    relative: &str,
    with_hidden: bool,
    found: &mut BTreeMap<String, ElementKind>,
) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let kind = entry.file_type()?;
        let is_hidden = name.starts_with('.') && !with_hidden;
        if is_hidden || kind.is_symlink() || (relative.is_empty() && name == SERVICE_DIRECTORY) {
            continue;
        }
        let relative = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if kind.is_dir() {
            list(&entry.path(), &relative, with_hidden, found)?;
            found.insert(relative, ElementKind::Directory);
        } else {
            found.insert(relative, ElementKind::File);
        }
    }
    Ok(())
}
