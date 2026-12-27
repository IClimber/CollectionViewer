//! Теги елементів у базі.

use std::collections::HashMap;

use cv_core::name::tags::parse_tags;
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Result, params};

/// Назви всіх тегів бази, навіть тих, яких не має жоден елемент: спершу щойно призначені, далі ті,
/// яких ще не призначали, за назвою.
///
/// # Errors
///
/// Помилка `SQLite`.
pub fn all_tags(connection: &Connection) -> Result<Vec<String>> {
    connection
        .prepare("SELECT name FROM tags ORDER BY last_used_at DESC NULLS LAST, name")?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Назви тегів, які має хоч один елемент: спершу щойно призначені, далі ті, яких ще не
/// призначали, за кількістю елементів і за назвою.
///
/// # Errors
///
/// Помилка `SQLite`.
pub fn used_tags(connection: &Connection) -> Result<Vec<String>> {
    connection
        .prepare(
            "SELECT t.name FROM tags t JOIN elements_tags et ON et.tag_id = t.id
             GROUP BY t.id
             ORDER BY t.last_used_at DESC NULLS LAST, COUNT(*) DESC, t.name",
        )?
        .query_map([], |row| row.get(0))?
        .collect()
}

/// Позначає теги щойно призначеними; яких у базі немає, ті пропускаються.
///
/// # Errors
///
/// Помилка `SQLite`.
pub fn mark_tags_used(connection: &Connection, names: &[&str]) -> Result<()> {
    // Більше за всі наявні позначки, навіть якщо годинник перевели назад.
    let next: i64 = connection.query_row(
        "SELECT IFNULL(MAX(last_used_at), 0) + 1 FROM tags",
        [],
        |row| row.get(0),
    )?;
    let stamp = next.max(Timestamp::now().as_millisecond());
    let mut statement = connection.prepare("UPDATE tags SET last_used_at = ? WHERE name = ?")?;
    for name in names {
        statement.execute(params![stamp, name.to_lowercase()])?;
    }
    Ok(())
}

/// Id тегів за назвою: щоб не питати базу про той самий тег на кожному файлі.
#[derive(Debug, Default)]
pub(crate) struct TagIds(HashMap<String, i64>);

impl TagIds {
    /// Прив'язує до елемента теги з назви файла; яких ще немає, ті створює.
    pub(crate) fn attach(
        &mut self,
        connection: &Connection,
        element: i64,
        file_name: &str,
    ) -> Result<()> {
        for tag in parse_tags(file_name) {
            let id = if let Some(&id) = self.0.get(&tag) {
                id
            } else {
                let known = connection
                    .prepare_cached("SELECT id FROM tags WHERE name = ?")?
                    .query_row([&tag], |row| row.get(0))
                    .optional()?;
                let id = match known {
                    Some(id) => id,
                    None => connection
                        .prepare_cached("INSERT INTO tags (name) VALUES (?)")?
                        .insert([&tag])?,
                };
                self.0.insert(tag, id);
                id
            };
            connection
                .prepare_cached("INSERT INTO elements_tags (element_id, tag_id) VALUES (?, ?)")?
                .execute([element, id])?;
        }
        Ok(())
    }
}
