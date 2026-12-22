//! Файл налаштувань на диску.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use cv_core::settings::{Settings, config_directory};
use cv_desktop::programs::platform_defaults;
use gtk::glib;

/// Де лежать налаштування програми.
#[must_use]
pub fn directory() -> PathBuf {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    config_directory(&glib::home_dir(), xdg.as_deref())
}

/// Читає налаштування; без файла вони типові.
#[must_use]
pub fn load(file: &Path) -> Settings {
    let platform = platform_defaults();
    match fs::read_to_string(file) {
        Ok(text) => Settings::load(&text, &platform),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                log::error!("Failed to read \"{}\": {error}", file.display());
            }
            Settings::defaults(&platform)
        }
    }
}

/// Записує налаштування: поруч, а тоді на місце старих, щоб збій посеред запису їх не зіпсував.
///
/// # Errors
///
/// Помилка диска.
pub fn save(file: &Path, settings: &Settings) -> io::Result<()> {
    if let Some(directory) = file.parent() {
        fs::create_dir_all(directory)?;
    }
    let directory = file.parent().unwrap_or(Path::new("."));
    let mut unfinished = tempfile::NamedTempFile::new_in(directory)?;
    unfinished.write_all(settings.to_json().as_bytes())?;
    unfinished.persist(file)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use cv_core::settings::Theme;

    use super::*;

    #[test]
    fn saved_settings_are_read_back() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("CollectionViewer/settings.json");
        let mut settings = load(&file);
        settings.theme = Theme::System;
        settings.quick_access = vec!["/tmp".to_owned()];
        save(&file, &settings).unwrap();
        assert_eq!(load(&file), settings);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1);
    }
}
