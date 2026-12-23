//! Чому файлова операція не вдалася.

use std::io;
use std::path::{Path, PathBuf};

use cv_core::cancel::Cancelled;

/// Чому файлова операція не вдалася. Текст показується користувачеві.
#[derive(Debug)]
pub enum Error {
    /// Попросили зупинитися до першого кроку або посеред роботи з архівом.
    Cancelled,
    /// Попросили зупинитися посеред кроків; зроблене лишається зробленим.
    Stopped {
        /// Що робили: «Copying».
        verb: &'static str,
        /// Скільки кроків зроблено.
        done: usize,
        /// Скільки їх було всього.
        total: usize,
    },
    /// Таку назву дати не можна.
    InvalidName(String),
    /// На цьому місці вже щось є.
    AlreadyExists(PathBuf),
    /// Переносити чи копіювати нічого.
    NothingToTransfer,
    /// Теку не можна покласти в неї саму чи глибше.
    IntoItself,
    /// Усе вже лежить у цій теці.
    AlreadyThere,
    /// Посилання на теку всередині неї самої: обхід тек ішов би ним без кінця.
    LinkInsideTarget(PathBuf),
    /// Посилання веде назад у теку, в якій воно лежить: її вміст повторювався б без кінця.
    LinkLoop(PathBuf),
    /// Це посилання на той самий файл, який воно мало б замінити.
    OntoItself(PathBuf),
    /// Там уже не те посилання, яке створили.
    NotTheLink(PathBuf),
    /// У кошику такого немає.
    NotInTrash(PathBuf),
    /// Кошик відмовив.
    Trash(PathBuf, String),
    /// Архів не створився чи не розпакувався.
    Archive(PathBuf, String),
    /// Не файл і не тека: канал, сокет чи пристрій.
    NotAFile(PathBuf),
    /// Помилка диска з цим шляхом.
    Io(PathBuf, io::Error),
    /// Перенесення на інший том скопіювало елемент, але оригінал зник не весь.
    OriginalLeft {
        /// Оригінал.
        from: PathBuf,
        /// Копія.
        to: PathBuf,
        /// Чому він не видалився; `None` — у ньому тим часом щось з'явилося чи змінилося, і
        /// видаляти цього не можна.
        error: Option<io::Error>,
    },
    /// Відкрита колекція не дала цього зробити.
    Collection(cv_collection::error::Error),
}

/// Результат файлової операції.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// Помилка диска з цим шляхом.
    pub(crate) fn io(path: &Path) -> impl FnOnce(io::Error) -> Self {
        move |error| Self::Io(path.to_owned(), error)
    }

    /// Помилка архіву з цим шляхом.
    pub(crate) fn archive<E: std::fmt::Display>(path: &str) -> impl FnOnce(E) -> Self {
        move |error| Self::Archive(path.into(), error.to_string())
    }

    /// Чи це не збій, а прохання зупинитися.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        matches!(
            self,
            Self::Cancelled
                | Self::Stopped { .. }
                | Self::Collection(cv_collection::error::Error::Cancelled)
        )
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => Cancelled.fmt(formatter),
            Self::Stopped { verb, done, total } => {
                write!(formatter, "{verb} cancelled: {done} of {total} done")
            }
            Self::InvalidName(name) => write!(formatter, "The name \"{name}\" is invalid."),
            Self::AlreadyExists(path) => {
                write!(formatter, "\"{}\" already exists.", path.display())
            }
            Self::NothingToTransfer => formatter.write_str("There is nothing to transfer."),
            Self::IntoItself => {
                formatter.write_str("The destination folder is a subfolder of the source folder.")
            }
            Self::AlreadyThere => formatter.write_str("Cannot move files to the same directory."),
            Self::LinkInsideTarget(target) => write!(
                formatter,
                "Cannot put a link to \"{}\" inside that folder.",
                target.display()
            ),
            Self::LinkLoop(link) => write!(
                formatter,
                "\"{}\" leads back to a folder that contains it.",
                link.display()
            ),
            Self::OntoItself(link) => write!(
                formatter,
                "\"{}\" is a link to the file it would replace.",
                link.display()
            ),
            Self::NotTheLink(path) => write!(
                formatter,
                "\"{}\" is no longer the link that was created.",
                path.display()
            ),
            Self::NotInTrash(path) => {
                write!(formatter, "Could not find \"{}\" in trash.", path.display())
            }
            Self::Trash(path, message) | Self::Archive(path, message) => {
                write!(formatter, "\"{}\": {message}", path.display())
            }
            Self::NotAFile(path) => write!(
                formatter,
                "\"{}\" is neither a file nor a folder.",
                path.display()
            ),
            Self::Io(path, error) => write!(formatter, "\"{}\": {error}", path.display()),
            Self::OriginalLeft { from, to, error } => {
                let (from, to) = (from.display(), to.display());
                write!(formatter, "\"{from}\" was copied to \"{to}\", but ")?;
                match error {
                    Some(error) => write!(formatter, "the original could not be deleted: {error}"),
                    None => formatter
                        .write_str("what has changed in it meanwhile is still in the old place."),
                }
            }
            Self::Collection(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(_, error)
            | Self::OriginalLeft {
                error: Some(error), ..
            } => Some(error),
            Self::Collection(error) => Some(error),
            _ => None,
        }
    }
}

impl From<Cancelled> for Error {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

impl From<cv_collection::error::Error> for Error {
    fn from(error: cv_collection::error::Error) -> Self {
        Self::Collection(error)
    }
}
