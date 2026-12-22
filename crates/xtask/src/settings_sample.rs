//! Записує `settings.json`, зроблений програмою, у корпус вхідних файлів: тести звіряють і те,
//! що вона сама записала.

use std::fs;

use cv_core::settings::{PlatformDefaults, Settings, Theme};

const TARGET: &str = "fixtures/corpora/settings/50-written-by-the-app.input";

pub(crate) fn write() -> Result<(), String> {
    let mut settings = Settings::defaults(&PlatformDefaults {
        new_directory_name: "New Directory".to_owned(),
        notepad_app: "gedit".to_owned(),
        notepad_app_args: String::new(),
        terminal: "kitty".to_owned(),
        terminal_args: "--directory".to_owned(),
    });

    // Значення, у яких видно все, що може зламати запис: лапки, скоса, перенос рядка,
    // не латинські літери, емодзі й список.
    settings.new_image_name.clear();
    settings
        .new_image_name
        .push_str("лапка \" скоса \\ \u{1F30A}");
    settings.new_text_file_name.clear();
    settings.new_text_file_name.push_str("рядок\nдругий");
    settings.quick_access = vec!["/дом/фото".to_owned(), "/a b/c".to_owned()];
    settings.theme = Theme::Light;
    settings.file_size_unit_limit = 1024;

    let file = crate::workspace_root().join(TARGET);
    fs::write(&file, settings.to_json())
        .map_err(|error| format!("не записано {}: {error}", file.display()))?;
    println!("{TARGET}");
    Ok(())
}
