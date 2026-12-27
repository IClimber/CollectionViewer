//! База колекції: з'єднання, схема, функції SQL.

mod functions;
mod schema;
mod warm_up;

use std::path::Path;

use rusqlite::Connection;

pub use schema::SCHEMA_VERSION;
pub(crate) use schema::{resume_name_trigger, suspend_name_trigger};
use warm_up::WarmUp;

use crate::error::{Error, Result};

/// Межа кешу сторінок бази, у кібібайтах. Пам'ять береться лише під прочитані сторінки, тож база в
/// 500 МБ займе приблизно стільки ж; ядро не може витіснити цей кеш, як свій кеш файлів.
const CACHE_KIB: i64 = 3 * 1024 * 1024;

/// База відкритої колекції.
#[derive(Debug)]
pub struct Database {
    // Порядок полів — це порядок закриття: спершу з'єднання, тоді файл прогріву.
    connection: Connection,
    warm_up: Option<WarmUp>,
}

impl Database {
    /// Відкриває базу (якщо файла немає — створює) і доводить її схему до поточної.
    ///
    /// Таблиць і індексів поточної схеми не перебирає: у великій базі на жорсткому диску це
    /// десятки секунд, і весь цей час чекало б вікно.
    ///
    /// # Errors
    ///
    /// База новіша за програму або помилка SQLite.
    pub fn open(path: &Path) -> Result<Self> {
        // Оголошений першим, щоб і в разі помилки закритися після з'єднання.
        let warm_up;
        let mut connection = Connection::open(path)?;
        // До будь-якого запису: чужу схему не можна навіть доповнювати.
        let version = connection.pragma_query_one(None, "user_version")?;
        if version > SCHEMA_VERSION {
            return Err(Error::NewerVersion(version));
        }

        warm_up = WarmUp::start(path);
        functions::register(&connection)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "cache_size", -CACHE_KIB)?;
        // Транзакцію закриває видалення журналу. FULL не чекає, доки воно потрапить на диск, тож
        // після втрати живлення журнал міг би лишитися й відкотити останню з них.
        connection.pragma_update(None, "synchronous", "EXTRA")?;
        schema::upgrade(&mut connection, version)?;

        Ok(Self {
            connection,
            warm_up,
        })
    }

    /// З'єднання для читання й окремих запитів.
    #[must_use]
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    /// З'єднання для транзакцій.
    pub fn connection_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }

    /// Закриває базу; на відміну від простого знищення, каже про помилку.
    ///
    /// # Errors
    ///
    /// Помилка SQLite.
    pub fn close(self) -> Result<()> {
        let Self {
            connection,
            warm_up,
        } = self;
        let closed = close(connection);
        drop(warm_up);
        closed
    }
}

/// База нової колекції, поки її наповнюють: лише таблиці, без індексів і тригерів.
///
/// Журнал у пам'яті й запис без очікування диска: перервана побудова однаково викидається.
/// На диск усе потрапляє в [`BulkDatabase::finish`].
#[derive(Debug)]
pub struct BulkDatabase(Connection);

impl BulkDatabase {
    /// Створює базу у файлі `path`.
    ///
    /// # Errors
    ///
    /// Помилка SQLite.
    pub fn create(path: &Path) -> Result<Self> {
        let connection = Connection::open(path)?;
        schema::create_tables(&connection)?;
        connection.execute_batch(
            "PRAGMA foreign_keys = OFF;
             PRAGMA journal_mode = MEMORY;
             PRAGMA synchronous = OFF;
             PRAGMA temp_store = MEMORY;
             PRAGMA cache_size = -262144;",
        )?;
        Ok(Self(connection))
    }

    /// З'єднання для наповнення.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.0
    }

    /// Будує індекс назв, записує версію й закриває: далі базу відкриває [`Database::open`].
    ///
    /// # Errors
    ///
    /// Помилка SQLite.
    pub fn finish(self) -> Result<()> {
        // Готова база вже не викидається, тож мусить бути на диску: наступний запис
        // скидає туди весь файл.
        self.0.execute_batch("PRAGMA synchronous = FULL")?;
        schema::finish_bulk(&self.0)?;
        close(self.0)
    }
}

fn close(connection: Connection) -> Result<()> {
    connection.close().map_err(|(_, error)| error.into())
}

/// Числа як масив JSON для `json_each`: так їх кількість у запиті не обмежена.
pub(crate) fn json(ids: &[i64]) -> String {
    serde_json::Value::from(ids).to_string()
}
