//! Люди й обличчя, як їх показують вікна.

use std::collections::{HashMap, HashSet};

use cv_media::faces::{VECTOR_LENGTH, Vector};
use rusqlite::{Connection, OptionalExtension, Result};

use super::faces::{bounds_at, to_vector};
use super::similarity::{add, normalize, similarity};
use super::{
    NameSuggestion, Person, PersonFace, PersonSuggestion, PhotoFace, PhotoPerson, Ungrouped,
};

/// Скільки фото в людини і яке її обличчя найбільше.
struct Summary {
    photos: usize,
    last_photo: i64,
    cover: Cover,
}

#[derive(Clone, Copy)]
struct Cover {
    face: i64,
    size: i64,
    score: f64,
}

impl Cover {
    /// Більше за розміром, далі за впевненістю, далі — знайдене раніше.
    fn is_better(&self, other: &Self) -> bool {
        (self.size, self.score, -self.face) > (other.size, other.score, -other.face)
    }
}

/// Обличчя людей читаються лише з індексу `idx_faces_person`, у його порядку: рядок обличчя з
/// вектором у багато разів довший.
const FACES_OF_PERSONS: &str = "SELECT person_id, element_id, size, score, id FROM faces
    WHERE person_id IS NOT NULL ORDER BY person_id, element_id";
const ALL_SUGGESTIONS: &str = "SELECT person_id, face_id FROM face_suggestions";
/// Чи є в людини обличчя, тут не перевіряється: це окреме читання з диска на кожну, а без облич
/// вона в базі не лишається.
const NAMED_PERSONS: &str = "SELECT id, name FROM persons WHERE name IS NOT NULL";

/// Усі, в кого є обличчя, за id.
pub(super) fn persons(connection: &Connection) -> Result<Vec<Person>> {
    let suggestions: Vec<(i64, i64)> = connection
        .prepare(ALL_SUGGESTIONS)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_>>()?;
    let suggested: HashSet<i64> = suggestions.iter().map(|&(_, face)| face).collect();

    let mut summaries: HashMap<i64, Summary> = HashMap::new();
    let mut owner_of_suggested: HashMap<i64, i64> = HashMap::new();
    {
        let mut statement = connection.prepare(FACES_OF_PERSONS)?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let (person, photo) = (row.get(0)?, row.get(1)?);
            let cover = Cover {
                size: row.get(2)?,
                score: row.get(3)?,
                face: row.get(4)?,
            };
            if suggested.contains(&cover.face) {
                owner_of_suggested.insert(cover.face, person);
            }
            let summary = summaries.entry(person).or_insert(Summary {
                photos: 1,
                last_photo: photo,
                cover,
            });
            if summary.last_photo != photo {
                summary.photos += 1;
                summary.last_photo = photo;
            }
            if cover.is_better(&summary.cover) {
                summary.cover = cover;
            }
        }
    }

    // Людині з іменем група пропонується одним рядком, скільки б її облич не підходило; групі —
    // скільком людям її пропонують.
    let mut to_named: HashMap<i64, usize> = HashMap::new();
    let mut of_group: HashMap<i64, usize> = HashMap::new();
    let mut groups: HashSet<(i64, i64)> = HashSet::new();
    for (person, face) in suggestions {
        if let Some(&group) = owner_of_suggested.get(&face) {
            if !groups.insert((person, group)) {
                continue;
            }
            *of_group.entry(group).or_default() += 1;
        }
        *to_named.entry(person).or_default() += 1;
    }

    let mut persons = Vec::with_capacity(summaries.len());
    let mut statement =
        connection.prepare("SELECT id, name, hidden, cover_face_id FROM persons ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id = row.get(0)?;
        let Some(summary) = summaries.get(&id) else {
            continue;
        };
        let name: Option<String> = row.get(1)?;
        let suggestions = if name.is_some() { &to_named } else { &of_group };
        persons.push(Person {
            id,
            name,
            is_hidden: row.get(2)?,
            cover: row.get::<_, Option<i64>>(3)?.unwrap_or(summary.cover.face),
            photos: summary.photos,
            suggestions: suggestions.get(&id).copied().unwrap_or_default(),
        });
    }
    Ok(persons)
}

/// Id та імена всіх, хто має ім'я.
pub(super) fn named_persons(connection: &Connection) -> Result<Vec<(i64, String)>> {
    connection
        .prepare(NAMED_PERSONS)?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect()
}

/// Обличчя людини, найменш схожі на неї першими; шляхи — від кореня колекції.
pub(super) fn faces_of(connection: &Connection, person: i64) -> Result<Vec<PersonFace>> {
    let mut faces: Vec<(PersonFace, Option<Vector>)> = connection
        .prepare(
            "SELECT f.id, e.full_path, f.assigned_by, f.vector
             FROM faces f JOIN elements e ON e.id = f.element_id WHERE f.person_id = ?",
        )?
        .query_map([person], |row| {
            let face = PersonFace {
                face: row.get(0)?,
                photo: row.get(1)?,
                similarity: 0.0,
                is_confirmed: row.get(2)?,
            };
            Ok((face, to_vector(row.get_ref(3)?.as_blob()?)))
        })?
        .collect::<Result<_>>()?;

    let mut mean = [0.0; VECTOR_LENGTH];
    for (_, vector) in &faces {
        if let Some(vector) = vector {
            add(&mut mean, vector);
        }
    }
    normalize(&mut mean);
    for (face, vector) in &mut faces {
        if let Some(vector) = vector {
            face.similarity = similarity(vector, &mean);
        }
    }
    let mut faces: Vec<PersonFace> = faces.into_iter().map(|(face, _)| face).collect();
    faces.sort_by(|a, b| {
        a.similarity
            .total_cmp(&b.similarity)
            .then(a.face.cmp(&b.face))
    });
    Ok(faces)
}

/// Обличчя без людини: щойно прибрані з людей першими, далі — знайдені останніми.
const UNGROUPED: &str = "FROM faces f LEFT JOIN face_removals r ON r.face_id = f.id
    WHERE f.person_id IS NULL ORDER BY r.removed_at DESC, f.id DESC";

pub(super) fn ungrouped(connection: &Connection) -> Result<Option<Ungrouped>> {
    let cover = connection
        .query_row(&format!("SELECT f.id {UNGROUPED} LIMIT 1"), [], |row| {
            row.get(0)
        })
        .optional()?;
    let Some(cover) = cover else {
        return Ok(None);
    };
    let photos = connection.query_row(
        "SELECT COUNT(DISTINCT element_id) FROM faces WHERE person_id IS NULL",
        [],
        |row| row.get(0),
    )?;
    Ok(Some(Ungrouped { cover, photos }))
}

pub(super) fn ungrouped_faces(connection: &Connection) -> Result<Vec<PersonFace>> {
    connection
        .prepare(&format!(
            "SELECT f.id, (SELECT full_path FROM elements WHERE id = f.element_id) {UNGROUPED}"
        ))?
        .query_map([], |row| {
            Ok(PersonFace {
                face: row.get(0)?,
                photo: row.get(1)?,
                similarity: 0.0,
                is_confirmed: false,
            })
        })?
        .collect()
}

pub(super) fn suggestions_to(
    connection: &Connection,
    person: i64,
) -> Result<Vec<PersonSuggestion>> {
    let mut suggestions: Vec<PersonSuggestion> = connection
        .prepare(
            "SELECT s.face_id, f.person_id, e.full_path, s.similarity
             FROM face_suggestions s
             JOIN faces f ON f.id = s.face_id
             JOIN elements e ON e.id = f.element_id
             WHERE s.person_id = ?
             ORDER BY s.similarity DESC, s.face_id",
        )?
        .query_map([person], |row| {
            Ok(PersonSuggestion {
                face: row.get(0)?,
                group: row.get(1)?,
                photo: row.get(2)?,
                similarity: row.get(3)?,
                faces: 1,
            })
        })?
        .collect::<Result<_>>()?;
    // Групу представляє найсхоже з її облич.
    let mut groups = HashSet::new();
    suggestions.retain(|suggestion| suggestion.group.is_none_or(|group| groups.insert(group)));
    let mut count = connection.prepare("SELECT COUNT(*) FROM faces WHERE person_id = ?")?;
    for suggestion in &mut suggestions {
        if let Some(group) = suggestion.group {
            suggestion.faces = count.query_row([group], |row| row.get(0))?;
        }
    }
    Ok(suggestions)
}

pub(super) fn names_for(connection: &Connection, group: i64) -> Result<Vec<NameSuggestion>> {
    connection
        .prepare(
            "SELECT s.person_id, MAX(s.similarity) AS similarity
             FROM faces f JOIN face_suggestions s ON s.face_id = f.id
             WHERE f.person_id = ?
             GROUP BY s.person_id
             ORDER BY similarity DESC, s.person_id",
        )?
        .query_map([group], |row| {
            Ok(NameSuggestion {
                person: row.get(0)?,
                similarity: row.get(1)?,
            })
        })?
        .collect()
}

pub(super) fn faces_on_photo(connection: &Connection, path: &str) -> Result<Vec<PhotoFace>> {
    connection
        .prepare(
            "SELECT f.id, f.x, f.y, f.width, f.height, p.id, p.name, p.hidden
             FROM elements e
             JOIN faces f ON f.element_id = e.id
             LEFT JOIN persons p ON p.id = f.person_id
             WHERE e.full_path = ?
             ORDER BY f.x, f.id",
        )?
        .query_map([path], |row| {
            let person = match row.get(5)? {
                Some(id) => Some(PhotoPerson {
                    id,
                    name: row.get(6)?,
                    is_hidden: row.get(7)?,
                }),
                None => None,
            };
            Ok(PhotoFace {
                face: row.get(0)?,
                bounds: bounds_at(row, 1)?,
                person,
            })
        })?
        .collect()
}

/// Елементи, на яких для кожного з облич `wanted` є схоже на нього; число — наскільки схоже
/// найменш схоже з них.
pub(crate) fn photos_with_faces(
    connection: &Connection,
    wanted: &[Vector],
    threshold: f32,
) -> Result<HashMap<i64, f32>> {
    let mut best: HashMap<i64, Vec<f32>> = HashMap::new();
    // Без умов і порядку таблиця читається підряд, а вектори — це майже весь її обсяг.
    let mut statement = connection.prepare("SELECT element_id, vector FROM faces")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let Some(vector) = to_vector(row.get_ref(1)?.as_blob()?) else {
            continue;
        };
        for (index, wanted_vector) in wanted.iter().enumerate() {
            let similarity = similarity(&vector, wanted_vector);
            if similarity >= threshold {
                let best = best
                    .entry(row.get(0)?)
                    .or_insert_with(|| vec![f32::NEG_INFINITY; wanted.len()]);
                best[index] = best[index].max(similarity);
            }
        }
    }
    Ok(best
        .into_iter()
        .map(|(element, best)| (element, best.into_iter().fold(f32::INFINITY, f32::min)))
        .filter(|(_, similarity)| *similarity >= threshold)
        .collect())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::database::Database;

    #[test]
    fn lists_of_persons_do_not_read_rows_of_faces() {
        let directory = tempfile::tempdir().unwrap();
        let database = Database::open(&directory.path().join("collection.db")).unwrap();
        let plan = |query: &str| -> Vec<String> {
            let mut plan = database
                .connection()
                .prepare(&format!("EXPLAIN QUERY PLAN {query}"))
                .unwrap();
            let steps = plan.query_map([], |row| row.get("detail")).unwrap();
            steps.map(Result::unwrap).collect()
        };
        assert_eq!(
            plan(FACES_OF_PERSONS),
            ["SEARCH faces USING COVERING INDEX idx_faces_person (person_id>?)"]
        );
        assert_eq!(
            plan(ALL_SUGGESTIONS),
            ["SCAN face_suggestions USING COVERING INDEX idx_face_suggestions_face_id"]
        );
        assert_eq!(plan(NAMED_PERSONS), ["SCAN persons"]);
    }
}
