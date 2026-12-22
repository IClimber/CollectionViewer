//! Знайдені обличчя в базі.

use cv_media::faces::{Bounds, Face, Landmarks, SCAN_VERSION, VECTOR_LENGTH, Vector};
use rusqlite::{Connection, OptionalExtension, Result, params};

use super::changes::delete_if_empty;
use super::similarity::similarity;
use crate::element::{Element, ElementKind};
use crate::index::FaceChanges;

/// Від якої схожості знайдене наново — те саме обличчя.
const SAME_FACE: f32 = 0.7;

/// Записує обличчя, знайдені у файлі, замість знайдених раніше. Схоже на одне з них займає
/// його місце, тож id, людина, рішення користувача й обкладинка лишаються. Файла, якого в
/// індексі вже немає, це не стосується.
pub(crate) fn replace(
    connection: &Connection,
    path: &str,
    faces: Vec<Face>,
    changes: &mut FaceChanges,
) -> Result<()> {
    let file = Element::find(connection, path)?.filter(|it| it.kind == ElementKind::File);
    let Some(Element { id: element, .. }) = file else {
        return Ok(());
    };

    let mut old = connection
        .prepare_cached("SELECT id, vector FROM faces WHERE element_id = ? ORDER BY id")?
        .query_map([element], |row| {
            Ok((row.get(0)?, to_vector(row.get_ref(1)?.as_blob()?)))
        })?
        .collect::<Result<Vec<(i64, Option<Vector>)>>>()?;
    let same = same_faces(&faces, &old);
    old.retain(|&(id, _)| !same.contains(&Some(id)));

    for (face, same) in faces.into_iter().zip(same) {
        let Bounds {
            x,
            y,
            width,
            height,
        } = face.bounds;
        let id = connection
            .prepare_cached(
                "INSERT INTO faces (id, element_id, x, y, width, height, landmarks, score, size, vector)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT (id) DO UPDATE SET
                     (x, y, width, height, landmarks, score, size, vector) =
                     (excluded.x, excluded.y, excluded.width, excluded.height,
                      excluded.landmarks, excluded.score, excluded.size, excluded.vector)
                 RETURNING id",
            )?
            .query_row(
                params![
                    same,
                    element,
                    x,
                    y,
                    width,
                    height,
                    landmarks_to_bytes(&face.landmarks),
                    face.score,
                    face.size,
                    to_bytes(&face.vector),
                ],
                |row| row.get(0),
            )?;
        connection
            .prepare_cached("INSERT INTO faces_to_group (face_id) VALUES (?)")?
            .execute([id])?;
        changes.written.push((id, face.avatar));
    }

    for (id, _) in old {
        let person: Option<i64> = connection
            .prepare_cached("DELETE FROM faces WHERE id = ? RETURNING person_id")?
            .query_row([id], |row| row.get(0))?;
        if let Some(person) = person {
            delete_if_empty(connection, person)?;
        }
        changes.deleted.push(id);
    }
    connection
        .prepare_cached("UPDATE elements SET faces_version = ? WHERE id = ?")?
        .execute([SCAN_VERSION, element])?;
    Ok(())
}

/// Для кожного знайденого — id старого, чиє місце воно займає; найсхожіші пари першими.
fn same_faces(faces: &[Face], old: &[(i64, Option<Vector>)]) -> Vec<Option<i64>> {
    let mut pairs: Vec<(f32, usize, i64)> = Vec::new();
    for (index, face) in faces.iter().enumerate() {
        for (id, vector) in old {
            if let Some(vector) = vector {
                pairs.push((similarity(&face.vector, vector), index, *id));
            }
        }
    }
    pairs.retain(|(similarity, ..)| *similarity >= SAME_FACE);
    pairs.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut same = vec![None; faces.len()];
    for (_, index, id) in pairs {
        if same[index].is_none() && !same.contains(&Some(id)) {
            same[index] = Some(id);
        }
    }
    same
}

/// `None` — у стовпці не вектор обличчя.
pub(crate) fn to_vector(bytes: &[u8]) -> Option<Vector> {
    let (values, []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let values: &[[u8; 4]; VECTOR_LENGTH] = values.try_into().ok()?;
    Some(values.map(f32::from_le_bytes))
}

fn to_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn landmarks_to_bytes(landmarks: &Landmarks) -> Vec<u8> {
    to_bytes(landmarks.as_flattened())
}

pub(crate) fn exists(connection: &Connection, face: i64) -> Result<bool> {
    connection
        .prepare_cached("SELECT 1 FROM faces WHERE id = ?")?
        .exists([face])
}

/// Де обличчя на фото і шлях цього фото від кореня колекції.
pub(super) fn place_of(connection: &Connection, face: i64) -> Result<Option<(String, Bounds)>> {
    connection
        .prepare_cached(
            "SELECT e.full_path, f.x, f.y, f.width, f.height
             FROM faces f JOIN elements e ON e.id = f.element_id WHERE f.id = ?",
        )?
        .query_row([face], |row| Ok((row.get(0)?, bounds_at(row, 1)?)))
        .optional()
}

/// Рамка зі стовпців `x, y, width, height`, починаючи з `first`.
pub(super) fn bounds_at(row: &rusqlite::Row<'_>, first: usize) -> Result<Bounds> {
    Ok(Bounds {
        x: row.get(first)?,
        y: row.get(first + 1)?,
        width: row.get(first + 2)?,
        height: row.get(first + 3)?,
    })
}
