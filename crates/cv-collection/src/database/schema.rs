//! Схема бази та її оновлення зі старих версій.

use std::collections::HashMap;

use cv_core::name::tags::remove_tags;
use cv_core::path;
use rusqlite::{Connection, Result, Transaction, params};

use crate::tags::TagIds;

/// Версія схеми в `PRAGMA user_version`.
///
/// 0 — бази, створені до появи версій; 1 — без `tags.last_used_at`; 2 — без облич;
/// 3 — без журналу незавершених змін.
///
/// Колонки журналу `moved_to`, `replaced_id` і `replaced_stamp` з'явилися вже у версії 4: програма,
/// яка про них не знає, працює з такою базою, як і раніше, тож забороняти їй це новою версією
/// нема чого.
pub const SCHEMA_VERSION: i32 = 4;

/// Назва кожного нового елемента — в індекс назв.
const INSERT_TRIGGER: &str = "
    CREATE TRIGGER IF NOT EXISTS elements_ai AFTER INSERT ON elements BEGIN
        INSERT INTO elements_fts(rowid, name) VALUES (new.id, new.name);
    END;";

const REBUILD_NAME_INDEX: &str = "INSERT INTO elements_fts(elements_fts) VALUES('rebuild');";

/// Знімає тригер на час багатьох вставок. Повертає останній наявний елемент: його треба
/// передати в [`resume_name_trigger`].
///
/// FTS5 записує свої зміни після кожної інструкції, тож із тригером тисячі вставок у рази
/// повільніші, ніж додати ті самі назви одним запитом. Лише в транзакції: якщо вона не
/// вдасться, тригер повернеться. Доки його немає, не можна видаляти чи перейменовувати щойно
/// вставлене: індекс назв ще нічого про це не знає.
pub(crate) fn suspend_name_trigger(transaction: &Transaction<'_>) -> Result<i64> {
    transaction.execute_batch("DROP TRIGGER elements_ai")?;
    transaction.query_row("SELECT IFNULL(MAX(id), 0) FROM elements", [], |row| {
        row.get(0)
    })
}

/// Додає в індекс назв усе, що вставлено після елемента `last`, і повертає тригер.
pub(crate) fn resume_name_trigger(transaction: &Transaction<'_>, last: i64) -> Result<()> {
    // Id не повторюються (AUTOINCREMENT), тож усі нові — після останнього старого.
    transaction.execute(
        "INSERT INTO elements_fts(rowid, name) SELECT id, name FROM elements WHERE id > ?",
        [last],
    )?;
    transaction.execute_batch(INSERT_TRIGGER)
}

/// Лише таблиці, без індексів і тригерів.
pub(super) fn create_tables(connection: &Connection) -> Result<()> {
    connection.execute_batch(include_str!("tables.sql"))
}

/// Індекс назв, наповнений одним проходом, і версія схеми — після наповнення без тригерів.
pub(super) fn finish_bulk(connection: &Connection) -> Result<()> {
    connection.execute_batch(REBUILD_NAME_INDEX)?;
    set_version(connection)
}

/// Доводить базу версії `version` до [`SCHEMA_VERSION`].
///
/// Версія записується останньою, а кожен крок можна повторити: якщо програма впаде
/// посередині, наступне відкриття почне спочатку.
pub(super) fn upgrade(connection: &mut Connection, version: i32) -> Result<()> {
    create_tables(connection)?;

    // Колонки потрібні й оновленню з версії 0: воно вже користується ними.
    if version < 2 {
        add_column(connection, "tags", "last_used_at", "INTEGER")?;
    }
    if version < 3 {
        add_column(connection, "elements", "faces_version", "INTEGER")?;
    }
    if version < 1 {
        upgrade_from_0(connection)?;
    }
    for (column, kind) in [
        ("moved_to", "TEXT"),
        ("replaced_id", "INTEGER"),
        ("replaced_stamp", "TEXT"),
    ] {
        add_column(connection, "pending_changes", column, kind)?;
    }
    if version < SCHEMA_VERSION {
        set_version(connection)?;
    }

    connection.execute_batch(include_str!("indexes.sql"))?;
    connection.execute_batch(INSERT_TRIGGER)
}

fn set_version(connection: &Connection) -> Result<()> {
    connection.pragma_update(None, "user_version", SCHEMA_VERSION)
}

/// `CREATE TABLE IF NOT EXISTS` не додає колонок до наявної таблиці. Перевіряється сама
/// колонка, а не лише версія: між `ALTER` і записом версії програма могла впасти.
fn add_column(connection: &Connection, table: &str, column: &str, kind: &str) -> Result<()> {
    if !connection.column_exists(None, table, column)? {
        connection.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {column} {kind};"))?;
    }
    Ok(())
}

/// У версії 0 тригер оновлював індекс назв на будь-яку зміну рядка, а переміщення не
/// оновлювало `parent_id`. Батьки й теги відновлюються зі шляху, індекс назв будується заново.
fn upgrade_from_0(connection: &mut Connection) -> Result<()> {
    connection.execute_batch(
        "DROP TRIGGER IF EXISTS elements_au;
         DROP INDEX IF EXISTS idx_tags_name;",
    )?;

    let transaction = connection.transaction()?;
    let elements: Vec<(i64, String)> = transaction
        .prepare("SELECT id, full_path FROM elements")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_>>()?;
    let ids: HashMap<&str, i64> = elements
        .iter()
        .map(|(id, full_path)| (full_path.as_str(), *id))
        .collect();

    transaction.execute("DELETE FROM elements_tags", [])?;
    let mut tags = TagIds::default();
    for (id, full_path) in &elements {
        let file_name = path::file_name(full_path);
        transaction
            .prepare_cached("UPDATE elements SET parent_id = ?, name = ? WHERE id = ?")?
            .execute(params![
                ids.get(path::parent(full_path)),
                remove_tags(file_name),
                id
            ])?;
        tags.attach(&transaction, *id, file_name)?;
    }
    transaction.commit()?;

    connection.execute_batch(REBUILD_NAME_INDEX)
}
