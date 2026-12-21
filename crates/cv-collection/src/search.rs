//! Пошук елементів колекції.

use rusqlite::types::ToSql;
use rusqlite::{Connection, Result, params_from_iter};

use crate::element::{COLUMNS, Element, UNDER};

/// Індекс назв складається з трійок символів: коротший текст він не знаходить.
const NAME_INDEX_MIN_CHARS: usize = 3;

/// Що шукати. Діють усі задані умови разом; без умов знаходиться вся колекція.
#[derive(Debug, Clone, Copy, Default)]
pub struct Search<'a> {
    /// Теги, кожен із яких має бути в елемента; регістр не важливий.
    pub tags: &'a [&'a str],
    /// Частина назви без тегів; регістр не важливий.
    pub name: &'a str,
    /// Тека від кореня колекції, у якій і в підтеках якої шукати; порожня — уся колекція.
    pub folder: &'a str,
    /// Схожість на зображення; тоді найсхожіші йдуть першими.
    pub similar: Option<Similar>,
}

/// Схожість на зображення.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Similar {
    /// Перцептивний хеш зразка.
    pub p_hash: i64,
    /// На скільки бітів щонайбільше може відрізнятися хеш.
    pub max_distance: u32,
}

impl Search<'_> {
    /// Знайдені елементи; без [`Search::similar`] — у довільному порядку.
    ///
    /// # Errors
    ///
    /// Помилка `SQLite`.
    pub fn run(&self, connection: &Connection) -> Result<Vec<Element>> {
        let mut conditions: Vec<&str> = Vec::new();
        let mut parameters: Vec<Box<dyn ToSql>> = Vec::new();

        // Перша, бо `UNDER` бере свій параметр за номером: решта нумерується далі.
        if !self.folder.is_empty() {
            conditions.push(UNDER);
            parameters.push(Box::new(self.folder));
        }

        for tag in self.tags {
            conditions.push(
                "id IN (SELECT element_id FROM elements_tags
                        WHERE tag_id = (SELECT id FROM tags WHERE name = ?))",
            );
            parameters.push(Box::new(tag.to_lowercase()));
        }

        if self.name.chars().count() >= NAME_INDEX_MIN_CHARS {
            conditions.push("id IN (SELECT rowid FROM elements_fts WHERE elements_fts MATCH ?)");
            parameters.push(Box::new(format!("\"{}\"", self.name.replace('"', "\"\""))));
        } else if !self.name.is_empty() {
            conditions.push("name_contains(name, ?)");
            parameters.push(Box::new(self.name));
        }

        let mut order = "";
        if let Some(similar) = &self.similar {
            conditions.push("p_hash IS NOT NULL AND hamming_distance(p_hash, ?) <= ?");
            parameters.push(Box::new(similar.p_hash));
            parameters.push(Box::new(similar.max_distance));
            // Параметр ORDER BY стоїть у запиті останнім.
            order = "ORDER BY hamming_distance(p_hash, ?), full_path";
            parameters.push(Box::new(similar.p_hash));
        }

        let filter = if conditions.is_empty() {
            String::new()
        } else {
            format!("WHERE {}", conditions.join(" AND "))
        };
        connection
            .prepare(&format!("SELECT {COLUMNS} FROM elements {filter} {order}"))?
            .query_map(params_from_iter(&parameters), Element::from_row)?
            .collect()
    }
}
