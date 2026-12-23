//! Файлові операції: копіювання, перенесення, перейменування, архіви, скасування.
//!
//! [`operation::FileOperation`] — низка кроків, кожен з яких змінює диск і відкриту колекцію
//! разом; її можна скасувати й повторити. [`transfer`] планує копіювання й перенесення, а
//! [`undo::UndoHistory`] пам'ятає зроблене.

pub mod archive;
pub mod contents;
pub mod copy;
pub mod disk;
pub mod drop;
pub mod error;
pub mod operation;
mod progress;
mod step;
pub mod transfer;
pub mod trash;
pub mod undo;
