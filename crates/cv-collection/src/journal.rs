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

pub(crate) fn record(connection: &Connection, operation: i64, changes: &[Pending]) -> Result<()> {
    let mut insert = connection.prepare_cached(
        "INSERT INTO pending_changes (op_id, path, partly) VALUES (?, ?, ?)
         ON CONFLICT DO UPDATE SET partly = 1 WHERE excluded.partly > partly",
    )?;
    for change in changes {
        insert.execute(params![operation, change.path, change.partly])?;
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
        .prepare("SELECT DISTINCT path, partly FROM pending_changes ORDER BY path")?
        .query_map([], |row| {
            Ok(Pending {
                path: row.get(0)?,
                partly: row.get(1)?,
            })
        })?
        .collect()
}

pub(crate) fn clear(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM pending_changes", [])?;
    Ok(())
}
