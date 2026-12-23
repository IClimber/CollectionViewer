//! Журнал незавершених змін: шляхи, які файлова операція ось-ось змінить на диску.
//!
//! Якщо програма закриється посеред операції, під час наступного відкриття ці шляхи
//! звіряться з диском.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

use rusqlite::{Connection, Result, params};

use crate::lock;

/// Незавершена зміна.
#[derive(Debug)]
pub(crate) struct Pending {
    pub(crate) path: String,
    /// Крок міг змінити вміст теки частково, тож звіряється і він.
    pub(crate) partly: bool,
    /// Куди переноситься елемент: якщо він уже там, туди переходять і його записи.
    pub(crate) moved_to: Option<String>,
    /// Файл, на місце якого має стати інший.
    pub(crate) replaced: Option<Replaced>,
}

/// Файл, який ось-ось замінять, яким він був до того.
#[derive(Debug)]
pub(crate) struct Replaced {
    /// Його запис: доки він лежить за тим самим шляхом, про заміну в базі ще не записано.
    pub(crate) element: i64,
    /// Розмір і час зміни: за ними видно, чи на диску вже інший файл.
    pub(crate) stamp: String,
}

/// Що відомо про журнал відкритої колекції, крім самих рядків.
#[derive(Debug)]
pub(crate) struct Journal {
    /// Номер останньої операції. Лічба продовжує ту, що вже є в базі: рядки минулого запуску,
    /// які не вдалося звірити, не мають збігтися з новими операціями.
    last_operation: AtomicI64,
    /// Операції, записані до кінця: їхні рядки прибере наступний запис журналу. Під окремим
    /// замком, щоб кінець операції ні на кого не чекав.
    finished: Mutex<Vec<i64>>,
    has_failed: AtomicBool,
}

impl Journal {
    pub(crate) fn open(connection: &Connection) -> Result<Self> {
        let last_operation = connection.query_row(
            "SELECT IFNULL(MAX(op_id), 0) FROM pending_changes",
            [],
            |row| row.get(0),
        )?;
        Ok(Self {
            last_operation: AtomicI64::new(last_operation),
            finished: Mutex::default(),
            has_failed: AtomicBool::new(false),
        })
    }

    pub(crate) fn next_operation(&self) -> i64 {
        self.last_operation.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Операцію записано в базу до кінця.
    pub(crate) fn finish(&self, operation: i64) {
        lock(&self.finished).push(operation);
    }

    /// Забирає операції, рядки яких пора прибрати.
    pub(crate) fn take_finished(&self) -> Vec<i64> {
        std::mem::take(&mut *lock(&self.finished))
    }

    /// Записати журнал не вдалося, тож і рядки `finished` лишилися.
    pub(crate) fn fail(&self, finished: Vec<i64>) {
        lock(&self.finished).extend(finished);
        self.has_failed.store(true, Ordering::Relaxed);
    }

    /// Чи не вдалося щось записати від часу попереднього запитання.
    pub(crate) fn take_failure(&self) -> bool {
        self.has_failed.swap(false, Ordering::Relaxed)
    }
}

pub(crate) fn record<'a>(
    connection: &Connection,
    operation: i64,
    changes: impl IntoIterator<Item = &'a Pending>,
) -> Result<()> {
    let mut insert = connection.prepare_cached(
        "INSERT INTO pending_changes
             (op_id, path, partly, moved_to, replaced_id, replaced_stamp)
         VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT DO UPDATE SET
             partly = MAX(partly, excluded.partly),
             moved_to = IFNULL(excluded.moved_to, moved_to),
             replaced_id = IFNULL(excluded.replaced_id, replaced_id),
             replaced_stamp = IFNULL(excluded.replaced_stamp, replaced_stamp)",
    )?;
    for change in changes {
        let replaced = change.replaced.as_ref();
        insert.execute(params![
            operation,
            change.path,
            change.partly,
            change.moved_to,
            replaced.map(|old| old.element),
            replaced.map(|old| &old.stamp),
        ])?;
    }
    Ok(())
}

/// Операції записано в базу до кінця.
pub(crate) fn forget(connection: &Connection, operations: &[i64]) -> Result<()> {
    let mut delete = connection.prepare_cached("DELETE FROM pending_changes WHERE op_id = ?")?;
    for operation in operations {
        delete.execute([operation])?;
    }
    Ok(())
}

pub(crate) fn pending(connection: &Connection) -> Result<Vec<Pending>> {
    connection
        .prepare(
            "SELECT DISTINCT path, partly, moved_to, replaced_id, replaced_stamp
             FROM pending_changes ORDER BY path",
        )?
        .query_map([], |row| {
            let (element, stamp): (Option<i64>, Option<String>) = (row.get(3)?, row.get(4)?);
            Ok(Pending {
                path: row.get(0)?,
                partly: row.get(1)?,
                moved_to: row.get(2)?,
                replaced: element
                    .zip(stamp)
                    .map(|(element, stamp)| Replaced { element, stamp }),
            })
        })?
        .collect()
}

pub(crate) fn clear(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM pending_changes", [])?;
    Ok(())
}
