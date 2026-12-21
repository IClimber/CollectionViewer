//! Чому дія з колекцією не вдалася.

use std::io;

use cv_core::cancel::Cancelled;

use crate::database::SCHEMA_VERSION;

/// Чому дія з колекцією не вдалася.
#[derive(Debug)]
pub enum Error {
    /// Попросили зупинитися.
    Cancelled,
    /// Колекцію вже закрито.
    Closed,
    /// Відкрито іншу колекцію, а одночасно можна лише одну.
    AnotherOpen,
    /// Базу записала новіша версія програми; вона лишилася недоторканою.
    NewerVersion(i32),
    /// Не вдалося прочитати саму теку колекції.
    UnreadableRoot,
    /// Шлях поза відкритою колекцією.
    Outside(String),
    /// Шлях не можна змінити: це корінь відкритої колекції або тека над ним.
    HoldsCollection(String),
    /// Шлях не можна змінити: це службова тека відкритої колекції чи щось у ній.
    HoldsData(String),
    /// Помилка диска.
    Io(io::Error),
    /// Помилка `SQLite`.
    Sqlite(rusqlite::Error),
    /// Зображення чи відео не прочитати.
    Media(cv_media::error::Error),
}

/// Результат дії з колекцією.
pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => Cancelled.fmt(formatter),
            Self::Closed => formatter.write_str("The collection is closed."),
            Self::AnotherOpen => formatter.write_str("Another collection is already open."),
            Self::NewerVersion(version) => write!(
                formatter,
                "The collection was last opened by a newer version of CollectionViewer \
                 (database version {version}, this version supports up to {SCHEMA_VERSION})."
            ),
            Self::UnreadableRoot => formatter.write_str("The collection folder cannot be read."),
            Self::Outside(path) => write!(formatter, "\"{path}\" is outside the open collection."),
            Self::HoldsCollection(path) => write!(
                formatter,
                "\"{path}\" contains the open collection. Close the collection to change it."
            ),
            Self::HoldsData(path) => write!(
                formatter,
                "\"{path}\" holds the data of the open collection and cannot be changed."
            ),
            Self::Io(error) => error.fmt(formatter),
            Self::Sqlite(error) => error.fmt(formatter),
            Self::Media(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Sqlite(error) => Some(error),
            Self::Media(error) => Some(error),
            _ => None,
        }
    }
}

impl From<Cancelled> for Error {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl From<rusqlite::Error> for Error {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

impl From<cv_media::error::Error> for Error {
    fn from(error: cv_media::error::Error) -> Self {
        Self::Media(error)
    }
}
