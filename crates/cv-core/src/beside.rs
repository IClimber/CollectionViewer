//! Де лежать файли, з якими програма постачається: бібліотеки, моделі, шрифти.

use std::env;
use std::io;
use std::path::PathBuf;

/// Бібліотека: у теці `lib` поруч із програмою.
///
/// # Errors
///
/// Не вдалося дізнатися, де лежить сама програма.
pub fn library(name: &str) -> io::Result<PathBuf> {
    find("CV_LIB_DIR", "lib", name)
}

/// Модель: у теці `models` поруч із програмою.
///
/// # Errors
///
/// Не вдалося дізнатися, де лежить сама програма.
pub fn model(name: &str) -> io::Result<PathBuf> {
    find("CV_MODELS_DIR", "models", name)
}

/// Шрифт: у теці `fonts` поруч із програмою.
///
/// # Errors
///
/// Не вдалося дізнатися, де лежить сама програма.
pub fn font(name: &str) -> io::Result<PathBuf> {
    find("CV_FONTS_DIR", "fonts", name)
}

/// Змінна `variable` задає теку на час розробки; у готовій програмі її немає.
fn find(variable: &str, directory: &str, name: &str) -> io::Result<PathBuf> {
    let directory = match env::var_os(variable) {
        Some(directory) => directory.into(),
        None => env::current_exe()?.with_file_name(directory),
    };
    Ok(directory.join(name))
}
