//! Де лежать нативні бібліотеки.

use std::env;
use std::io;
use std::path::PathBuf;

/// Тека, задана на час розробки; у готовій програмі змінної немає.
const VARIABLE: &str = "CV_LIB_DIR";

/// Файл бібліотеки: у теці `lib` поруч із програмою.
pub(crate) fn find(name: &str) -> io::Result<PathBuf> {
    let directory = match env::var_os(VARIABLE) {
        Some(directory) => directory.into(),
        None => env::current_exe()?.with_file_name("lib"),
    };
    Ok(directory.join(name))
}
