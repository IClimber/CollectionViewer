//! База колекції, узгодженість із диском, пошук, дублікати, люди.
//!
//! [`host::Host`] тримає відкриту колекцію й пускає зміни до неї по одній,
//! [`operation::Operation`] записує в неї кроки файлової операції, а
//! [`collection::Collection`] — це сама відкрита колекція.

mod cache;
pub mod collection;
pub mod database;
pub mod duplicates;
pub mod element;
pub mod error;
pub mod host;
pub mod index;
mod journal;
pub mod media;
pub mod operation;
pub mod people;
pub mod place;
mod progress;
pub mod search;
pub mod tags;
pub mod thumbnails;
pub mod verify;

use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Замок, навіть якщо інший потік запанікував, тримаючи його: незакінчена транзакція тоді
/// відкотилася, а решта значень під замками цієї бібліотеки міняється за один крок.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Номер у ряду. Вони 32-бітні: стільки файлів чи облич у колекції не буває.
#[allow(clippy::cast_possible_truncation)]
fn number(position: usize) -> u32 {
    position as u32
}

/// Чи означає помилка, що за шляхом нічого немає.
fn is_missing(error: &io::Error) -> bool {
    matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
}
