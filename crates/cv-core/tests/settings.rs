//! Налаштування: що виходить із кожного `settings.json` і що записується назад.

#![allow(clippy::expect_used, clippy::unwrap_used, missing_docs)]

use cv_core::settings::{DisplayMode, IconSize, PlatformDefaults, Settings, SortBy, Theme};
use serde_json::Value;

/// Типові значення, з якими записано очікувані відповіді: справжні залежать від того, який
/// термінал і редактор знайдено в системі.
fn platform() -> PlatformDefaults {
    PlatformDefaults {
        new_directory_name: "New Directory".to_owned(),
        notepad_app: "gedit".to_owned(),
        notepad_app_args: String::new(),
        terminal: "kitty".to_owned(),
        terminal_args: "--directory".to_owned(),
    }
}

/// Число, якому не відповідає жодне значення переліку: у відповідях воно лишилося числом, а
/// програма бере типове значення, тож цей файл перевіряється окремо.
const UNNAMED_NUMBER: &str = "35-enum-out-of-range.input";

/// Значення одного налаштування з очікуваних, щоб порівнювати поле за полем.
fn expected(current: &Value, key: &str) -> Value {
    current.get(key).cloned().expect(key)
}

fn check(current: &Value, got: &Settings, input: &str) {
    let text = |key: &str, value: &str| {
        assert_eq!(expected(current, key), Value::from(value), "{input}: {key}");
    };
    let flag = |key: &str, value: bool| {
        assert_eq!(expected(current, key), Value::from(value), "{input}: {key}");
    };
    let number = |key: &str, value: i32| {
        assert_eq!(expected(current, key), Value::from(value), "{input}: {key}");
    };

    text("newImageName", &got.new_image_name);
    text("newTextFileName", &got.new_text_file_name);
    text("newFileName", &got.new_file_name);
    text("newDirectoryName", &got.new_directory_name);
    text("notepadApp", &got.notepad_app);
    text("notepadAppArgs", &got.notepad_app_args);
    text("terminal", &got.terminal);
    text("terminalArgs", &got.terminal_args);
    flag("useDarkMode", got.theme == Theme::Dark);
    assert_ne!(got.theme, Theme::System, "{input}");
    text("displayMode", got.display_mode.name());
    text("defaultSort", got.sorting_mode.name());
    number("fileSizeUnitLimit", got.file_size_unit_limit);
    flag("sortReversed", got.sort_reversed);
    flag("showSpecialFolders", got.show_special_folders);
    flag("showProtectedFiles", got.show_protected_files);
    flag("showHiddenFiles", got.show_hidden_files);
    flag("treatDotFilesAsHidden", got.treat_dot_files_as_hidden);
    flag("showUndoRedoErrorDialogs", got.show_undo_redo_error_dialogs);
    flag("automaticRefresh", got.automatic_refresh);
    number("automaticRefreshInterval", got.automatic_refresh_interval);
    flag("syncHiddenFiles", got.sync_hidden_files);
    flag("showTagsInNames", got.show_tags_in_names);

    // У відповідях порожній рядок швидкого доступу буває записаний як `null`: для програми це
    // однаково «нікуди», тож `null` зводиться до порожнього рядка.
    let quick_access: Vec<String> = expected(current, "quickAccess")
        .as_array()
        .expect("масив")
        .iter()
        .map(|item| item.as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(got.quick_access, quick_access, "{input}: quickAccess");
}

#[test]
fn reading_settings_matches_the_expected_answers() {
    let reference = cv_fixtures::expected_json("settings.json");

    for case in reference["results"].as_array().expect("масив") {
        let input = case["input"].as_str().expect("назва");
        if input == UNNAMED_NUMBER {
            continue;
        }

        let text = cv_fixtures::text(&format!("corpora/settings/{input}"));
        check(&case["current"], &Settings::load(&text, &platform()), input);
    }
}

#[test]
fn what_we_write_is_read_back_the_same() {
    // Запис програми лежить у корпусі (`cargo xtask settings-sample`), тож значення з нього
    // звірено вище. Тут — що прочитане записується назад так само.
    let text = cv_fixtures::text("corpora/settings/50-written-by-the-app.input");
    let settings = Settings::load(&text, &platform());

    assert_eq!(settings.to_json(), text.trim_end());
    assert_eq!(Settings::load(&settings.to_json(), &platform()), settings);
}

#[test]
fn the_theme_of_the_system_is_kept_in_the_file() {
    let text = cv_fixtures::text("corpora/settings/51-system-theme.input");
    let settings = Settings::load(&text, &platform());
    assert_eq!(settings.theme, Theme::System);
    assert_eq!(settings.to_json(), text.trim_end());

    for (text, theme) in [
        (r#"{"followSystemTheme": true}"#, Theme::System),
        (r#"{"followSystemTheme": false}"#, Theme::Dark),
        (
            r#"{"useDarkMode": false, "followSystemTheme": false}"#,
            Theme::Light,
        ),
    ] {
        assert_eq!(Settings::load(text, &platform()).theme, theme, "{text}");
    }
}

#[test]
fn the_size_of_icons_is_kept_in_the_file() {
    let text = cv_fixtures::text("corpora/settings/52-icon-size.input");
    let settings = Settings::load(&text, &platform());
    assert_eq!(settings.icon_size, IconSize::Small);
    assert_eq!(settings.to_json(), text.trim_end());

    for (text, size) in [
        (r#"{"iconSize": "extrasmall"}"#, IconSize::ExtraSmall),
        (r#"{"iconSize": "Largest"}"#, IconSize::Largest),
        (r#"{"iconSize": "Enormous"}"#, IconSize::Largest),
        (r#"{"displayMode": "IconView"}"#, IconSize::Largest),
    ] {
        assert_eq!(Settings::load(text, &platform()).icon_size, size, "{text}");
    }
}

#[test]
fn the_default_settings_match_the_expected_answers() {
    let reference = cv_fixtures::expected_json("settings.json");
    check(
        &reference["defaults"],
        &Settings::defaults(&platform()),
        "defaults",
    );
}

#[test]
fn a_number_without_a_name_falls_back_to_the_default() {
    let reference = cv_fixtures::expected_json("settings.json");
    let case = reference["results"]
        .as_array()
        .expect("масив")
        .iter()
        .find(|case| case["input"] == UNNAMED_NUMBER)
        .expect("випадок");

    assert_eq!(case["current"]["displayMode"], Value::from("7"));
    assert_eq!(case["current"]["defaultSort"], Value::from("-1"));

    let text = cv_fixtures::text(&format!("corpora/settings/{UNNAMED_NUMBER}"));
    let settings = Settings::load(&text, &platform());
    assert_eq!(settings.display_mode, DisplayMode::ListView);
    assert_eq!(settings.sorting_mode, SortBy::Name);
}
