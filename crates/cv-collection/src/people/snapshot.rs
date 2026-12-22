//! Усі обличчя колекції з бази, готові до групування.

use std::collections::HashSet;

use rusqlite::{Connection, Result};

use super::changes;
use super::faces::to_vector;
use super::grouping::{Changes, Faces, Grouping, Owner, Person, Siblings, Similar, Suggestions};
use crate::number;

/// Обличчя й люди колекції. Групування знає їх за номерами в рядах `faces` і `persons`.
#[derive(Debug)]
pub(super) struct Snapshot {
    /// Id облич, за зростанням.
    ids: Vec<i64>,
    /// Id людей, за зростанням.
    persons: Vec<i64>,
    pub(super) faces: Faces,
    pub(super) suggestions: Suggestions,
    /// Номери облич, знайдених після останнього групування.
    pub(super) new: Vec<u32>,
    /// Останній рядок `faces_to_group`, який тут враховано.
    last_new: i64,
}

/// Те саме, що [`Changes`], але обличчя й люди — за id. Порожнє — змінилося лише те, кому і що
/// можна пропонувати: зайве зникне.
#[derive(Debug, Default)]
pub(super) struct Moved {
    pub(super) faces: Vec<i64>,
    pub(super) weakened: Vec<i64>,
}

impl Snapshot {
    pub(super) fn read(connection: &Connection) -> Result<Self> {
        let mut persons = Vec::new();
        let mut kinds = Vec::new();
        for_each(
            connection,
            "SELECT id, name IS NOT NULL, hidden FROM persons ORDER BY id",
            |row| {
                persons.push(row.get(0)?);
                kinds.push(Person {
                    is_named: row.get(1)?,
                    is_hidden: row.get(2)?,
                });
                Ok(())
            },
        )?;

        // Вектори займають найбільше, тож місце під них береться одразу.
        let count: usize =
            connection.query_row("SELECT COUNT(*) FROM faces", [], |row| row.get(0))?;
        let mut ids = Vec::with_capacity(count);
        let mut vectors = Vec::with_capacity(count);
        let mut owners = Vec::with_capacity(count);
        let mut is_confirmed = Vec::with_capacity(count);
        let mut photos = Vec::with_capacity(count);
        for_each(
            connection,
            "SELECT id, vector, person_id, assigned_by, element_id FROM faces ORDER BY id",
            |row| {
                let Some(vector) = to_vector(row.get_ref(1)?.as_blob()?) else {
                    return Ok(());
                };
                let owner = row
                    .get::<_, Option<i64>>(2)?
                    .and_then(|person| find(&persons, person));
                ids.push(row.get(0)?);
                vectors.push(vector);
                owners.push(owner);
                is_confirmed.push(owner.is_some() && row.get(3)?);
                photos.push(row.get(4)?);
                Ok(())
            },
        )?;

        let mut rejections = HashSet::new();
        for_each(
            connection,
            "SELECT face_id, person_id FROM face_rejections",
            |row| {
                rejections.extend(find(&ids, row.get(0)?).zip(find(&persons, row.get(1)?)));
                Ok(())
            },
        )?;
        let mut suggestions = Suggestions::new();
        for_each(
            connection,
            "SELECT person_id, face_id, similarity FROM face_suggestions",
            |row| {
                if let (Some(person), Some(face)) =
                    (find(&persons, row.get(0)?), find(&ids, row.get(1)?))
                {
                    let similarity = row.get(2)?;
                    let list = suggestions.entry(person).or_default();
                    list.push(Similar { face, similarity });
                }
                Ok(())
            },
        )?;
        for list in suggestions.values_mut() {
            list.sort_unstable_by(|a, b| a.closest_first(*b));
        }

        let mut new = Vec::new();
        let mut last_new = 0;
        for_each(
            connection,
            "SELECT seq, face_id FROM faces_to_group ORDER BY seq",
            |row| {
                last_new = row.get(0)?;
                new.extend(find(&ids, row.get(1)?));
                Ok(())
            },
        )?;
        new.sort_unstable();
        new.dedup();

        Ok(Self {
            ids,
            persons,
            faces: Faces {
                vectors,
                owners,
                is_confirmed,
                siblings: Siblings::new(&photos),
                persons: kinds,
                rejections,
            },
            suggestions,
            new,
            last_new,
        })
    }

    pub(super) fn has_persons(&self) -> bool {
        !self.persons.is_empty()
    }

    /// Чого тут немає, те пропускається.
    pub(super) fn changes(&self, moved: &Moved) -> Changes {
        let persons = |ids: &[i64]| {
            ids.iter()
                .filter_map(|&id| find(&self.persons, id))
                .collect()
        };
        Changes {
            faces: moved
                .faces
                .iter()
                .filter_map(|&id| find(&self.ids, id))
                .collect(),
            weakened: persons(&moved.weakened),
            ..Changes::default()
        }
    }

    /// Записує результат групування.
    ///
    /// Поки воно рахувалося, фото могли видалити, а сканування — знайти нові обличчя. Обличчя,
    /// віднесене до людини, якої вже немає, лишається, де було, а група на її місці стає новою.
    pub(super) fn write_grouping(
        &self,
        connection: &Connection,
        grouping: &Grouping,
    ) -> Result<()> {
        let mut persons = Vec::with_capacity(self.persons.len());
        for &person in &self.persons {
            persons.push(changes::exists(connection, person)?.then_some(person));
        }
        let groups = grouping
            .groups
            .iter()
            .map(
                |replaced| match replaced.and_then(|person| persons[person as usize]) {
                    Some(person) => Ok(person),
                    None => changes::create(connection, None),
                },
            )
            .collect::<Result<Vec<i64>>>()?;

        // Одним запитом на людину, а не на обличчя.
        let mut moved: Vec<(Option<i64>, i64)> = Vec::new();
        for (index, owner) in grouping.owners.iter().enumerate() {
            let before = self.faces.owners[index].map(|person| self.persons[person as usize]);
            let after = match owner {
                Owner::Nobody => None,
                Owner::Group(group) => Some(groups[*group as usize]),
                Owner::Person(person) => match persons[*person as usize] {
                    Some(person) => Some(person),
                    None => continue,
                },
            };
            if before != after && !self.faces.is_confirmed[index] {
                moved.push((after, self.ids[index]));
            }
        }
        moved.sort_unstable();
        for moved in moved.chunk_by(|a, b| a.0 == b.0) {
            let faces: Vec<i64> = moved.iter().map(|&(_, face)| face).collect();
            changes::assign_automatically(connection, &faces, moved[0].0)?;
        }
        self.write_suggestions(connection, &grouping.suggestions)?;
        connection.execute(
            "DELETE FROM face_removals WHERE EXISTS
                 (SELECT 1 FROM faces WHERE id = face_id AND person_id IS NOT NULL)",
            [],
        )?;
        changes::delete_empty_persons(connection)
    }

    /// Замінює списки пропозицій.
    pub(super) fn write_suggestions(
        &self,
        connection: &Connection,
        suggestions: &Suggestions,
    ) -> Result<()> {
        let mut delete =
            connection.prepare_cached("DELETE FROM face_suggestions WHERE person_id = ?")?;
        let mut insert = connection.prepare_cached(
            "INSERT INTO face_suggestions (person_id, face_id, similarity)
             SELECT p.id, f.id, ?3 FROM persons p, faces f WHERE p.id = ?1 AND f.id = ?2",
        )?;
        for (&person, list) in suggestions {
            let person = self.persons[person as usize];
            delete.execute([person])?;
            for suggestion in list {
                let face = self.ids[suggestion.face as usize];
                insert.execute((person, face, suggestion.similarity))?;
            }
        }
        Ok(())
    }

    /// Обличчя, які тут були новими, більше не чекають на групування; знайдені пізніше —
    /// чекають.
    pub(super) fn forget_new(&self, connection: &Connection) -> Result<()> {
        connection.execute("DELETE FROM faces_to_group WHERE seq <= ?", [self.last_new])?;
        Ok(())
    }
}

/// Номер `id` у ряду, що зростає.
fn find(ids: &[i64], id: i64) -> Option<u32> {
    ids.binary_search(&id).ok().map(number)
}

fn for_each(
    connection: &Connection,
    query: &str,
    mut visit: impl FnMut(&rusqlite::Row<'_>) -> Result<()>,
) -> Result<()> {
    let mut statement = connection.prepare(query)?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        visit(row)?;
    }
    Ok(())
}
