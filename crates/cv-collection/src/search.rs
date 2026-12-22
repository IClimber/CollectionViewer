//! Пошук елементів колекції.

use std::collections::HashMap;

use cv_media::faces::Vector;
use rusqlite::types::ToSql;
use rusqlite::{Connection, Result, params_from_iter};

use crate::database::json;
use crate::element::{COLUMNS, Element, UNDER};
use crate::people::read::photos_with_faces;
use crate::people::threshold;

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
    /// Люди, кожна з яких має бути на фото.
    pub persons: &'a [i64],
    /// Обличчя, на які схожі мають бути на фото; тоді найсхожіші йдуть першими.
    pub faces: Option<LikeFaces<'a>>,
}

/// Схожість на обличчя.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LikeFaces<'a> {
    /// На кожне з них на фото має бути схоже.
    pub vectors: &'a [Vector],
    /// Те саме, що [`crate::people::GroupingSettings::strictness`].
    pub strictness: u8,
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
    /// Знайдені елементи; без [`Search::similar`] і [`Search::faces`] — у довільному порядку.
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

        for person in self.persons {
            conditions.push("id IN (SELECT element_id FROM faces WHERE person_id = ?)");
            parameters.push(Box::new(person));
        }

        let photos = match &self.faces {
            Some(faces) => {
                photos_with_faces(connection, faces.vectors, threshold(faces.strictness))?
            }
            None => HashMap::new(),
        };
        if self.faces.is_some() {
            let ids: Vec<i64> = photos.keys().copied().collect();
            conditions.push("id IN (SELECT value FROM json_each(?))");
            parameters.push(Box::new(json(&ids)));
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
        let mut found = connection
            .prepare(&format!("SELECT {COLUMNS} FROM elements {filter} {order}"))?
            .query_map(params_from_iter(&parameters), Element::from_row)?
            .collect::<Result<Vec<Element>>>()?;
        if self.faces.is_some() {
            found.sort_by(|a, b| {
                photos[&b.id]
                    .total_cmp(&photos[&a.id])
                    .then_with(|| a.path.cmp(&b.path))
            });
        }
        Ok(found)
    }
}
