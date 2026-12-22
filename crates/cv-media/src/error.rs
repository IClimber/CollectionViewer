//! Чому із файлом не вийшло.

use std::io;

/// Чому із файлом не вийшло.
#[derive(Debug)]
pub enum Error {
    /// Бібліотека не завантажилася: без неї не прочитати жодного зображення.
    Library(String),
    /// Це не зображення й не відео.
    NotMedia,
    /// Зображення не прочитати або не записати.
    Image(String),
    /// Модель, що шукає обличчя, не завантажилася або не спрацювала.
    Model(String),
    /// Кадру з відео не дістати.
    Video(String),
    /// Помилка диска.
    Io(io::Error),
}

/// Результат роботи із зображенням чи відео.
pub type Result<T> = std::result::Result<T, Error>;

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Library(message) => write!(formatter, "Failed to load a library: {message}"),
            Self::NotMedia => formatter.write_str("The file is neither an image nor a video."),
            Self::Image(message) => write!(formatter, "Failed to process the image: {message}"),
            Self::Model(message) => write!(formatter, "Failed to look for faces: {message}"),
            Self::Video(message) => {
                write!(formatter, "Failed to take a frame of the video: {message}")
            }
            Self::Io(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
