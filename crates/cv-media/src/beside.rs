//! Де лежать нативні бібліотеки й моделі.

use std::env;
use std::io;
use std::path::PathBuf;

/// Бібліотека: у теці `lib` поруч із програмою.
pub(crate) fn library(name: &str) -> io::Result<PathBuf> {
    find("CV_LIB_DIR", "lib", name)
}

/// Модель: у теці `models` поруч із програмою.
pub(crate) fn model(name: &str) -> io::Result<PathBuf> {
    find("CV_MODELS_DIR", "models", name)
}

/// Змінна `variable` задає теку на час розробки; у готовій програмі її немає.
fn find(variable: &str, directory: &str, name: &str) -> io::Result<PathBuf> {
    let directory = match env::var_os(variable) {
        Some(directory) => directory.into(),
        None => env::current_exe()?.with_file_name(directory),
    };
    Ok(directory.join(name))
}
