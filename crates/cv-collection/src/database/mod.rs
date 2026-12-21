//! База колекції: з'єднання, схема, функції SQL.

mod functions;
mod schema;
mod warm_up;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rusqlite::Connection;

pub use schema::SCHEMA_VERSION;
pub(crate) use schema::{resume_name_trigger, suspend_name_trigger};
use warm_up::WarmUp;

/// Межа кешу сторінок бази, у кібібайтах. Пам'ять береться лише під прочитані сторінки, тож база в
/// 500 МБ займе приблизно стільки ж; ядро не може витіснити цей кеш, як свій кеш файлів.
const CACHE_KIB: i64 = 3 * 1024 * 1024;

/// Чому база не відкрилася.
#[derive(Debug)]
pub enum OpenError {
    /// Базу записала новіша версія програми; вона лишилася недоторканою.
    NewerVersion(i32),
    /// Помилка SQLite.
    Sqlite(rusqlite::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NewerVersion(version) => write!(
                formatter,
                "The collection was last opened by a newer version of CollectionViewer \
                 (database version {version}, this version supports up to {SCHEMA_VERSION})."
            ),
            Self::Sqlite(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::NewerVersion(_) => None,
            Self::Sqlite(error) => Some(error),
        }
    }
}

impl From<rusqlite::Error> for OpenError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// База відкритої колекції: одне з'єднання, яким користуються по черзі.
#[derive(Debug)]
pub struct Database {
    // Порядок полів — це порядок закриття: спершу з'єднання, тоді файл прогріву.
    connection: Mutex<Connection>,
    warm_up: Option<WarmUp>,
}

impl Database {
    /// Відкриває базу (якщо файла немає — створює) і доводить її схему до поточної.
    ///
    /// # Errors
    ///
    /// База новіша за програму або помилка SQLite.
    pub fn open(path: &Path) -> Result<Self, OpenError> {
        // Оголошений першим, щоб і в разі помилки закритися після з'єднання.
        let warm_up;
        let mut connection = Connection::open(path)?;
        // До будь-якого запису: чужу схему не можна навіть доповнювати.
        let version = connection.pragma_query_one(None, "user_version")?;
        if version > SCHEMA_VERSION {
            return Err(OpenError::NewerVersion(version));
        }

        warm_up = WarmUp::start(path);
        functions::register(&connection)?;
        connection.pragma_update(None, "foreign_keys", true)?;
        connection.pragma_update(None, "cache_size", -CACHE_KIB)?;
        schema::upgrade(&mut connection, version)?;

        // Теги, не прив'язані до жодного елемента, і люди, в яких не лишилось облич.
        connection.execute_batch(
            "DELETE FROM tags WHERE id NOT IN (SELECT tag_id FROM elements_tags);
             DELETE FROM persons
             WHERE id NOT IN (SELECT person_id FROM faces WHERE person_id IS NOT NULL);",
        )?;

        Ok(Self {
            connection: Mutex::new(connection),
            warm_up,
        })
    }

    /// З'єднання, доки його не відпустять.
    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        // Паніка під замком базу не псує: незакінчена транзакція відкотилася.
        self.connection
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Закриває базу; на відміну від простого знищення, каже про помилку.
    ///
    /// # Errors
    ///
    /// Помилка SQLite.
    pub fn close(self) -> rusqlite::Result<()> {
        let Self {
            connection,
            warm_up,
        } = self;
        let closed = close(
            connection
                .into_inner()
                .unwrap_or_else(PoisonError::into_inner),
        );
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
    pub fn create(path: &Path) -> rusqlite::Result<Self> {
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
    pub fn finish(self) -> rusqlite::Result<()> {
        // Готова база вже не викидається, тож мусить бути на диску: наступний запис
        // скидає туди весь файл.
        self.0.execute_batch("PRAGMA synchronous = FULL")?;
        schema::finish_bulk(&self.0)?;
        close(self.0)
    }
}

fn close(connection: Connection) -> rusqlite::Result<()> {
    connection.close().map_err(|(_, error)| error)
}
