//! Зміни людей і того, чиї обличчя: усередині транзакції.
//!
//! Людини, з якою щось роблять, могло вже не стати: її ще показує вікно, а останні її фото
//! видалено. Тоді нічого не міняється.

use jiff::Timestamp;
use rusqlite::{Connection, Result, params};

use super::snapshot::Moved;
use crate::database::json;
use crate::element::IN_SUBTREE;

/// Значення `assigned_by`: чиє обличчя, вирішило групування.
const AUTOMATICALLY: bool = false;
/// Те саме, але вирішив користувач.
const BY_USER: bool = true;

/// Нова людина; без імені це група.
pub(super) fn create(connection: &Connection, name: Option<&str>) -> Result<i64> {
    connection
        .prepare_cached("INSERT INTO persons (name, hidden) VALUES (?, 0)")?
        .insert([name])
}

pub(super) fn exists(connection: &Connection, person: i64) -> Result<bool> {
    connection
        .prepare_cached("SELECT 1 FROM persons WHERE id = ?")?
        .exists([person])
}

fn is_named(connection: &Connection, person: i64) -> Result<bool> {
    connection
        .prepare_cached("SELECT 1 FROM persons WHERE id = ? AND name IS NOT NULL")?
        .exists([person])
}

pub(super) fn faces_of(connection: &Connection, person: i64) -> Result<Vec<i64>> {
    connection
        .prepare_cached("SELECT id FROM faces WHERE person_id = ?")?
        .query_map([person], |row| row.get(0))?
        .collect()
}

/// Обличчя людини на фото за шляхом від кореня колекції.
pub(super) fn faces_on(connection: &Connection, photo: &str, person: i64) -> Result<Vec<i64>> {
    connection
        .prepare_cached(
            "SELECT id FROM faces WHERE person_id = ?
             AND element_id = (SELECT id FROM elements WHERE full_path = ?)",
        )?
        .query_map(params![person, photo], |row| row.get(0))?
        .collect()
}

/// Людина з таким іменем, хоч би як були написані великі й малі літери.
pub(super) fn find_by_name(connection: &Connection, name: &str) -> Result<Option<i64>> {
    let name = name.to_lowercase();
    let mut statement =
        connection.prepare("SELECT id, name FROM persons WHERE name IS NOT NULL ORDER BY id")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        if row.get_ref(1)?.as_str()?.to_lowercase() == name {
            return row.get(0).map(Some);
        }
    }
    Ok(None)
}

/// Людина з таким ім'ям; немає — створюється.
pub(super) fn named(connection: &Connection, name: &str) -> Result<i64> {
    match find_by_name(connection, name)? {
        Some(person) => Ok(person),
        None => create(connection, Some(name)),
    }
}

/// Дає людині ім'я або прибирає його. Обличчя групи, яку назвали, стають рішенням користувача:
/// вони лишаються з нею, і якщо ім'я потім прибрати.
pub(super) fn rename(
    connection: &Connection,
    person: i64,
    name: Option<&str>,
) -> Result<Option<Moved>> {
    let was_named = is_named(connection, person)?;
    if name.is_some() {
        confirm_unnamed(connection, person)?;
    }
    connection.execute(
        "UPDATE persons SET name = ? WHERE id = ?",
        params![name, person],
    )?;
    if was_named == name.is_some() {
        return Ok(None);
    }
    Ok(Some(Moved {
        faces: faces_of(connection, person)?,
        ..Moved::default()
    }))
}

/// Віддає всі обличчя людей `sources` людині `target`, а їх видаляє. Відмови теж переходять до
/// неї, а обкладинка — якщо своєї немає.
pub(super) fn merge(
    connection: &Connection,
    target: i64,
    sources: &[i64],
) -> Result<Option<Moved>> {
    if !exists(connection, target)? {
        return Ok(None);
    }
    // Об'єднав сам користувач, тож групи без імені — його рішення такими, як він їх бачив.
    confirm_unnamed(connection, target)?;
    let mut faces = Vec::new();
    for &source in sources.iter().filter(|&&source| source != target) {
        faces.append(&mut faces_of(connection, source)?);
        connection.execute(
            "UPDATE persons SET cover_face_id = COALESCE(cover_face_id,
                 (SELECT cover_face_id FROM persons WHERE id = ?2)) WHERE id = ?1",
            [target, source],
        )?;
        confirm_unnamed(connection, source)?;
        connection.execute(
            "UPDATE faces SET person_id = ? WHERE person_id = ?",
            [target, source],
        )?;
        connection.execute(
            "INSERT OR IGNORE INTO face_rejections (face_id, person_id)
             SELECT face_id, ? FROM face_rejections WHERE person_id = ?",
            [target, source],
        )?;
        connection.execute("DELETE FROM persons WHERE id = ?", [source])?;
    }
    connection.execute(
        "DELETE FROM face_rejections WHERE person_id = ?1
         AND face_id IN (SELECT id FROM faces WHERE person_id = ?1)",
        [target],
    )?;
    Ok(Some(Moved {
        faces,
        ..Moved::default()
    }))
}

/// Обкладинка людини. Обличчя стає рішенням користувача, щоб групування не віддало його іншій
/// людині разом з обкладинкою.
pub(super) fn set_cover(connection: &Connection, person: i64, face: i64) -> Result<()> {
    let is_theirs = connection.execute(
        "UPDATE faces SET assigned_by = ? WHERE id = ? AND person_id = ?",
        params![BY_USER, face, person],
    )?;
    if is_theirs > 0 {
        connection.execute(
            "UPDATE persons SET cover_face_id = ? WHERE id = ?",
            [face, person],
        )?;
    }
    Ok(())
}

/// Ховає людей або показує знову. Прихована група лишається такою, як є: інакше групування
/// показало б її обличчя новою групою.
pub(super) fn set_hidden(
    connection: &Connection,
    persons: &[i64],
    is_hidden: bool,
) -> Result<Moved> {
    let mut shown = Moved::default();
    for &person in persons {
        connection.execute(
            "UPDATE persons SET hidden = ? WHERE id = ?",
            params![is_hidden, person],
        )?;
        if is_hidden {
            confirm_unnamed(connection, person)?;
        } else {
            shown.faces.append(&mut faces_of(connection, person)?);
        }
    }
    Ok(shown)
}

/// Обличчя `faces` тепер людини `person`, бо так сказав користувач.
pub(super) fn assign(connection: &Connection, faces: &[i64], person: i64) -> Result<Option<Moved>> {
    if !exists(connection, person)? {
        return Ok(None);
    }
    // Кількома запитами на всі: людині можуть перенести й сотні тисяч.
    let ids = json(faces);
    let previous = connection
        .prepare(
            "SELECT DISTINCT person_id FROM faces
             WHERE id IN (SELECT value FROM json_each(?)) AND person_id != ?",
        )?
        .query_map(params![ids, person], |row| row.get(0))?
        .collect::<Result<Vec<i64>>>()?;
    connection.execute(
        "UPDATE persons SET cover_face_id = NULL
         WHERE id != ? AND cover_face_id IN (SELECT value FROM json_each(?))",
        params![person, ids],
    )?;
    connection.execute(
        "UPDATE faces SET person_id = ?, assigned_by = ?
         WHERE id IN (SELECT value FROM json_each(?))",
        params![person, BY_USER, ids],
    )?;
    connection.execute(
        "DELETE FROM face_rejections
         WHERE person_id = ? AND face_id IN (SELECT value FROM json_each(?))",
        params![person, ids],
    )?;
    connection.execute(
        "DELETE FROM face_removals WHERE face_id IN (SELECT value FROM json_each(?))",
        [&ids],
    )?;
    // І сама `person`, якщо вона нова: обличчя могли зникнути разом із фото, доки їй давали ім'я.
    for &person in previous.iter().chain([&person]) {
        delete_if_empty(connection, person)?;
    }
    Ok(Some(Moved {
        faces: faces.to_vec(),
        weakened: previous,
    }))
}

/// «Це не він»: обличчя, які були людини, лишаються без неї, а групування й пропозиції більше не
/// віддадуть їх їй. Решта облич групи без імені стають рішенням користувача: інакше групування
/// зібрало б її наново разом із відхиленим.
pub(super) fn reject(connection: &Connection, faces: &[i64], person: i64) -> Result<Option<Moved>> {
    if !exists(connection, person)? {
        return Ok(None);
    }
    let ids = json(faces);
    connection.execute(
        "INSERT OR IGNORE INTO face_rejections (face_id, person_id)
         SELECT id, ? FROM faces WHERE id IN (SELECT value FROM json_each(?))",
        params![person, ids],
    )?;
    let left = connection
        .prepare(
            "UPDATE faces SET person_id = NULL, assigned_by = ?
             WHERE person_id = ? AND id IN (SELECT value FROM json_each(?)) RETURNING id",
        )?
        .query_map(params![AUTOMATICALLY, person, ids], |row| row.get(0))?
        .collect::<Result<Vec<i64>>>()?;
    confirm_unnamed(connection, person)?;
    if left.is_empty() {
        return Ok(Some(Moved::default()));
    }

    // Більше за всі наявні, навіть якщо годинник перевели назад: прибрані пізніше стоять вище.
    connection.execute(
        "INSERT OR REPLACE INTO face_removals (face_id, removed_at)
         SELECT value, MAX(?, (SELECT IFNULL(MAX(removed_at) + 1, 0) FROM face_removals))
         FROM json_each(?)",
        params![Timestamp::now().as_millisecond(), json(&left)],
    )?;
    connection.execute(
        "UPDATE persons SET cover_face_id = NULL
         WHERE id = ? AND cover_face_id IN (SELECT value FROM json_each(?))",
        params![person, ids],
    )?;
    delete_if_empty(connection, person)?;
    Ok(Some(Moved {
        faces: left,
        weakened: vec![person],
    }))
}

/// Файли з одним-єдиним обличчям серед `paths` і всього в них: їхні обличчя, а також скільки
/// файлів має кілька облич. Порожній шлях — уся колекція.
pub(super) fn single_faces(connection: &Connection, paths: &[String]) -> Result<(Vec<i64>, usize)> {
    // Виділено й теку, і щось у ній — файл рахується раз.
    let mut files = std::collections::BTreeMap::new();
    for path in paths {
        // Одна умова на обидва випадки перебирала б усю таблицю заради кожного шляху.
        let is_inside = if path.is_empty() {
            "?1 = ''"
        } else {
            IN_SUBTREE
        };
        let mut statement = connection.prepare_cached(&format!(
            "SELECT element_id, COUNT(*), MIN(id) FROM faces
             WHERE element_id IN (SELECT id FROM elements WHERE {is_inside})
             GROUP BY element_id"
        ))?;
        let mut rows = statement.query([path])?;
        while let Some(row) = rows.next()? {
            files.insert(
                row.get::<_, i64>(0)?,
                (row.get::<_, i64>(1)?, row.get::<_, i64>(2)?),
            );
        }
    }
    let faces: Vec<i64> = files
        .values()
        .filter(|(count, _)| *count == 1)
        .map(|&(_, face)| face)
        .collect();
    let several = files.len() - faces.len();
    Ok((faces, several))
}

/// Скільки з цих облич уже людини `person`.
pub(super) fn count_of(connection: &Connection, faces: &[i64], person: i64) -> Result<usize> {
    connection.query_row(
        "SELECT COUNT(*) FROM faces
         WHERE person_id = ? AND id IN (SELECT value FROM json_each(?))",
        params![person, json(faces)],
        |row| row.get(0),
    )
}

/// Обличчя, розподілені групуванням. Чого тим часом торкнувся користувач, те лишається, крім
/// облич, чию людину видалено.
pub(super) fn assign_automatically(
    connection: &Connection,
    faces: &[i64],
    person: Option<i64>,
) -> Result<()> {
    connection
        .prepare_cached(
            "UPDATE faces SET person_id = ?1, assigned_by = ?2
             WHERE id IN (SELECT value FROM json_each(?3))
             AND (assigned_by = ?2 OR person_id IS NULL)",
        )?
        .execute(params![person, AUTOMATICALLY, json(faces)])?;
    Ok(())
}

/// Обличчя групи без імені — відтепер рішення користувача. Людей з іменем групування й так не
/// чіпає.
fn confirm_unnamed(connection: &Connection, person: i64) -> Result<()> {
    connection.execute(
        "UPDATE faces SET assigned_by = ?1 WHERE person_id = ?2
         AND EXISTS (SELECT 1 FROM persons WHERE id = ?2 AND name IS NULL)",
        params![BY_USER, person],
    )?;
    Ok(())
}

pub(super) fn delete_if_empty(connection: &Connection, person: i64) -> Result<()> {
    connection
        .prepare_cached(
            "DELETE FROM persons WHERE id = ?1
             AND NOT EXISTS (SELECT 1 FROM faces WHERE person_id = ?1)",
        )?
        .execute([person])?;
    Ok(())
}

pub(super) fn delete_empty_persons(connection: &Connection) -> Result<()> {
    connection.execute(
        "DELETE FROM persons WHERE NOT EXISTS (SELECT 1 FROM faces WHERE person_id = persons.id)",
        [],
    )?;
    Ok(())
}
