//! Перевірка колекції: база справна й знає рівно те, що є на диску.
//!
//! Читається копія бази в тимчасовій теці, тож сама колекція лишається недоторканою.

use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;

use cv_collection::database::{Database, SCHEMA_VERSION};
use cv_collection::index::SERVICE_DIRECTORY;
use cv_collection::verify::{hash_problems, index_problems};
use rusqlite::Connection;

const DATABASE: &str = "collection.db";

/// Перевіряє колекцію й повертає все, що в ній не так. `with_hashes` — чи перерахувати кожен
/// `p_hash`: це довго.
///
/// # Errors
///
/// Колекції там немає або її не прочитати.
pub(crate) fn verify(
    root: &Path,
    with_hidden: bool,
    with_hashes: bool,
) -> Result<Vec<String>, Box<dyn Error>> {
    let service = root.join(SERVICE_DIRECTORY);
    let copies = tempfile::tempdir()?;
    let copy = copies.path().join(DATABASE);
    fs::copy(service.join(DATABASE), &copy)?;
    // Програма, яку вбили посеред запису, лишає журнал SQLite: без нього копія була б зіпсована.
    let journal = format!("{DATABASE}-journal");
    if service.join(&journal).exists() {
        fs::copy(service.join(&journal), copies.path().join(&journal))?;
    }

    let connection = Connection::open(&copy)?;
    let mut problems = schema_problems(&connection, copies.path())?;
    let answers = strings(&connection, "PRAGMA integrity_check")?;
    problems.extend(answers.into_iter().filter(|answer| answer != "ok"));
    let changes = strings(&connection, "SELECT path FROM pending_changes")?;
    let changes = changes.into_iter();
    problems.extend(changes.map(|path| format!("Незакінчена зміна в журналі: {path}")));
    problems.extend(index_problems(&connection, root, with_hidden)?);
    if with_hashes {
        problems.extend(hash_problems(&connection, root)?);
    }
    Ok(problems)
}

/// Таблиці, індекси й тригери мають бути ті самі, що в новій базі.
fn schema_problems(
    connection: &Connection,
    temporary: &Path,
) -> Result<Vec<String>, Box<dyn Error>> {
    let mut problems = Vec::new();
    let version: i32 = connection.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version != SCHEMA_VERSION {
        problems.push(format!(
            "Версія схеми {version}, а має бути {SCHEMA_VERSION}"
        ));
    }
    let new = Database::open(&temporary.join("new.db"))?;
    let (actual, expected) = (schema(connection)?, schema(new.connection())?);
    new.close()?;
    for (name, sql) in &expected {
        match actual.get(name) {
            None => problems.push(format!("У схемі немає {name}")),
            Some(other) if other != sql => {
                problems.push(format!("У схемі інакше {name}: {other}"));
            }
            Some(_) => {}
        }
    }
    let extra = actual.keys().filter(|name| !expected.contains_key(*name));
    problems.extend(extra.map(|name| format!("У схемі зайве {name}")));
    Ok(problems)
}

/// Означення за назвою, без різниці в пробілах.
fn schema(connection: &Connection) -> rusqlite::Result<BTreeMap<String, String>> {
    connection
        .prepare("SELECT type || ' ' || name, coalesce(sql, '') FROM sqlite_master")?
        .query_map([], |row| {
            let sql: String = row.get(1)?;
            let sql: Vec<&str> = sql.split_whitespace().collect();
            Ok((row.get(0)?, sql.join(" ")))
        })?
        .collect()
}

fn strings(connection: &Connection, query: &str) -> rusqlite::Result<Vec<String>> {
    connection
        .prepare(query)?
        .query_map([], |row| row.get(0))?
        .collect()
}
