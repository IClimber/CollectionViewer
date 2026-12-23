//! Налаштування програми: читання, перевірка значень і запис `settings.json`.
//!
//! Зіпсований або чужий файл не зупиняє запуск: беруться типові значення, а файл
//! перезаписується.

mod json;

use std::path::{Path, PathBuf};

use json::{Fields, Invalid};
use serde::ser::SerializeMap;

use crate::path::{INVALID_NAME_CHARS, INVALID_PATH_CHARS};

/// Тема програми.
///
/// У файлі це два ключі: `useDarkMode` і, лише коли тема системна, `followSystemTheme`. Програма,
/// яка другого не знає, бере перший.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    /// Та, що в системі.
    System,
    /// Темна.
    Dark,
    /// Світла.
    Light,
}

impl Theme {
    /// Усі теми; порядок той самий, що в перемикачі.
    pub const ALL: [Self; 3] = [Self::System, Self::Dark, Self::Light];

    /// Назва в перемикачі.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }

    fn read(fields: &Fields) -> Result<Option<Self>, Invalid> {
        let use_dark = fields.bool("useDarkMode")?;
        if fields.bool("followSystemTheme")? == Some(true) {
            return Ok(Some(Self::System));
        }
        Ok(use_dark.map(|use_dark| if use_dark { Self::Dark } else { Self::Light }))
    }
}

impl serde::Serialize for Theme {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut keys = serializer.serialize_map(None)?;
        match self {
            Self::System => {
                keys.serialize_entry("useDarkMode", &true)?;
                keys.serialize_entry("followSystemTheme", &true)?;
            }
            Self::Dark => keys.serialize_entry("useDarkMode", &true)?,
            Self::Light => keys.serialize_entry("useDarkMode", &false)?,
        }
        keys.end()
    }
}

/// Як показувати вміст теки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    /// Списком.
    #[default]
    ListView,
    /// Сіткою з великими значками.
    IconView,
}

impl serde::Serialize for DisplayMode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl DisplayMode {
    /// Усі вигляди; порядок той самий, що в перемикачах.
    pub const ALL: [Self; 2] = [Self::ListView, Self::IconView];

    /// Назва значення у файлі налаштувань.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ListView => "ListView",
            Self::IconView => "IconView",
        }
    }
}

/// Розмір мініатюр і значків, коли теку показано сіткою; скільки це пікселів, каже дизайн-система.
///
/// У файлі цей ключ є, лише коли розмір не типовий.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum IconSize {
    /// Найменший.
    ExtraSmall,
    /// Малий.
    Small,
    /// Середній.
    Medium,
    /// Великий.
    Large,
    /// Дуже великий.
    ExtraLarge,
    /// Найбільший: такими мініатюри й зберігаються.
    #[default]
    Largest,
}

impl serde::Serialize for IconSize {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl IconSize {
    /// Усі розміри, від найменшого.
    pub const ALL: [Self; 6] = [
        Self::ExtraSmall,
        Self::Small,
        Self::Medium,
        Self::Large,
        Self::ExtraLarge,
        Self::Largest,
    ];

    /// Назва значення у файлі налаштувань.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::ExtraSmall => "ExtraSmall",
            Self::Small => "Small",
            Self::Medium => "Medium",
            Self::Large => "Large",
            Self::ExtraLarge => "ExtraLarge",
            Self::Largest => "Largest",
        }
    }

    /// Наступний більший розмір; після найбільшого — він сам.
    #[must_use]
    pub fn larger(self) -> Self {
        let mut sizes = Self::ALL.into_iter();
        sizes.find(|size| *size > self).unwrap_or(self)
    }

    /// Наступний менший розмір; після найменшого — він сам.
    #[must_use]
    pub fn smaller(self) -> Self {
        let mut sizes = Self::ALL.into_iter();
        sizes.rfind(|size| *size < self).unwrap_or(self)
    }
}

/// За чим упорядковувати вміст теки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortBy {
    /// За назвою.
    #[default]
    Name,
    /// За часом зміни.
    Date,
    /// За типом.
    Type,
    /// За розміром.
    Size,
}

impl serde::Serialize for SortBy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl SortBy {
    /// Усі порядки; послідовність та сама, що в меню.
    pub const ALL: [Self; 4] = [Self::Name, Self::Date, Self::Type, Self::Size];

    /// Назва значення у файлі налаштувань.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Date => "Date",
            Self::Type => "Type",
            Self::Size => "Size",
        }
    }
}

/// Значення, які залежать від системи: їх підставляє середовище, а не ядро.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlatformDefaults {
    /// Типова назва нової теки.
    pub new_directory_name: String,
    /// Текстовий редактор для пункту «Відкрити в редакторі».
    pub notepad_app: String,
    /// Аргументи редактора.
    pub notepad_app_args: String,
    /// Термінал.
    pub terminal: String,
    /// Аргумент термінала, після якого йде тека.
    pub terminal_args: String,
}

/// Чинні налаштування програми.
///
/// Перемикачів тут справді багато, але склад полів задає формат файла, тож
/// групувати їх в окремі типи ніде. Порядок полів тут — це порядок ключів у файлі.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct Settings {
    /// Типова назва для вставленого зображення.
    pub new_image_name: String,
    /// Типова назва для вставленого тексту.
    pub new_text_file_name: String,
    /// Типова назва нового файла.
    pub new_file_name: String,
    /// Типова назва нової теки.
    pub new_directory_name: String,
    /// Текстовий редактор.
    pub notepad_app: String,
    /// Аргументи редактора.
    pub notepad_app_args: String,
    /// Термінал.
    pub terminal: String,
    /// Аргументи термінала.
    pub terminal_args: String,
    /// Тема.
    #[serde(flatten)]
    pub theme: Theme,
    /// Як показувати вміст теки.
    pub display_mode: DisplayMode,
    /// Розмір плиток.
    #[serde(skip_serializing_if = "is_default")]
    pub icon_size: IconSize,
    /// За чим упорядковувати вміст теки.
    #[serde(rename = "defaultSort")]
    pub sorting_mode: SortBy,
    /// Після скількох одиниць розміру переходити до наступної. Програма цього не питає: межа
    /// в неї стала ([`crate::size`]), а поле лише зберігається у файлі.
    pub file_size_unit_limit: i32,
    /// Зворотний порядок.
    pub sort_reversed: bool,
    /// Показувати особливі теки збоку.
    pub show_special_folders: bool,
    /// Показувати захищені системні файли Windows. На Linux таких немає, тож у вікні цього поля
    /// теж немає: воно лише зберігається у файлі.
    pub show_protected_files: bool,
    /// Показувати приховані файли.
    pub show_hidden_files: bool,
    /// Вважати прихованими файли, назва яких починається з крапки.
    pub treat_dot_files_as_hidden: bool,
    /// Показувати вікна помилок для скасування й повтору.
    pub show_undo_redo_error_dialogs: bool,
    /// Самостійно оновлювати вміст теки.
    pub automatic_refresh: bool,
    /// Проміжок між оновленнями, мілісекунди.
    pub automatic_refresh_interval: i32,
    /// Швидкий доступ: теки й файли, додані користувачем.
    pub quick_access: Vec<String>,
    /// Заносити приховані файли до колекції.
    pub sync_hidden_files: bool,
    /// Показувати блок тегів у назвах, доки відкрита колекція.
    pub show_tags_in_names: bool,
}

impl Settings {
    /// Найменше й найбільше [`Settings::file_size_unit_limit`].
    const FILE_SIZE_UNIT_LIMIT: (i32, i32) = (512, 9999);
    /// Найменший і найбільший [`Settings::automatic_refresh_interval`].
    pub const AUTOMATIC_REFRESH_INTERVAL: (i32, i32) = (100, 60 * 1000);

    /// Типові налаштування.
    #[must_use]
    pub fn defaults(platform: &PlatformDefaults) -> Self {
        Self {
            new_image_name: "New Image".to_owned(),
            new_text_file_name: "New Text File".to_owned(),
            new_file_name: "New File".to_owned(),
            new_directory_name: platform.new_directory_name.clone(),
            notepad_app: platform.notepad_app.clone(),
            notepad_app_args: platform.notepad_app_args.clone(),
            terminal: platform.terminal.clone(),
            terminal_args: platform.terminal_args.clone(),
            theme: Theme::Dark,
            display_mode: DisplayMode::ListView,
            icon_size: IconSize::default(),
            sorting_mode: SortBy::Name,
            file_size_unit_limit: 4096,
            sort_reversed: false,
            show_special_folders: true,
            show_protected_files: false,
            show_hidden_files: true,
            treat_dot_files_as_hidden: true,
            show_undo_redo_error_dialogs: true,
            automatic_refresh: true,
            automatic_refresh_interval: 3000,
            quick_access: Vec::new(),
            sync_hidden_files: false,
            show_tags_in_names: false,
        }
    }

    /// Читає налаштування з тексту файла. Зіпсований файл дає типові значення.
    #[must_use]
    pub fn load(text: &str, platform: &PlatformDefaults) -> Self {
        Self::read(text, platform).unwrap_or_else(|Invalid| Self::defaults(platform))
    }

    fn read(text: &str, platform: &PlatformDefaults) -> Result<Self, Invalid> {
        let fields = Fields::parse(text)?;
        let defaults = Self::defaults(platform);

        Ok(Self {
            new_image_name: fields
                .string("newImageName")?
                .map_or(defaults.new_image_name, ToOwned::to_owned),
            new_text_file_name: fields
                .string("newTextFileName")?
                .map_or(defaults.new_text_file_name, ToOwned::to_owned),
            new_file_name: fields
                .string("newFileName")?
                .map_or(defaults.new_file_name, ToOwned::to_owned),
            new_directory_name: fields
                .string("newDirectoryName")?
                .map_or(defaults.new_directory_name, ToOwned::to_owned),
            notepad_app: fields
                .string("notepadApp")?
                .map_or(defaults.notepad_app, ToOwned::to_owned),
            notepad_app_args: fields
                .trimmed_string("notepadAppArgs")?
                .map_or(defaults.notepad_app_args, ToOwned::to_owned),
            terminal: fields
                .string("terminal")?
                .map_or(defaults.terminal, ToOwned::to_owned),
            terminal_args: fields
                .trimmed_string("terminalArgs")?
                .map_or(defaults.terminal_args, ToOwned::to_owned),
            theme: Theme::read(&fields)?.unwrap_or(defaults.theme),
            display_mode: fields
                .string("displayMode")?
                .map_or_else(DisplayMode::default, |value| {
                    parse_enum(value, &DisplayMode::ALL.map(|mode| (mode.name(), mode)))
                }),
            icon_size: fields
                .string("iconSize")?
                .map_or_else(IconSize::default, |value| {
                    parse_enum(value, &IconSize::ALL.map(|size| (size.name(), size)))
                }),
            sorting_mode: fields
                .string("defaultSort")?
                .map_or_else(SortBy::default, |value| {
                    parse_enum(value, &SortBy::ALL.map(|by| (by.name(), by)))
                }),
            file_size_unit_limit: fields
                .int("fileSizeUnitLimit")?
                .unwrap_or(defaults.file_size_unit_limit),
            sort_reversed: fields
                .bool("sortReversed")?
                .unwrap_or(defaults.sort_reversed),
            show_special_folders: fields
                .bool("showSpecialFolders")?
                .unwrap_or(defaults.show_special_folders),
            show_protected_files: fields
                .bool("showProtectedFiles")?
                .unwrap_or(defaults.show_protected_files),
            show_hidden_files: fields
                .bool("showHiddenFiles")?
                .unwrap_or(defaults.show_hidden_files),
            treat_dot_files_as_hidden: fields
                .bool("treatDotFilesAsHidden")?
                .unwrap_or(defaults.treat_dot_files_as_hidden),
            show_undo_redo_error_dialogs: fields
                .bool("showUndoRedoErrorDialogs")?
                .unwrap_or(defaults.show_undo_redo_error_dialogs),
            automatic_refresh: fields
                .bool("automaticRefresh")?
                .unwrap_or(defaults.automatic_refresh),
            automatic_refresh_interval: fields
                .int("automaticRefreshInterval")?
                .unwrap_or(defaults.automatic_refresh_interval),
            quick_access: fields
                .strings("quickAccess")?
                .unwrap_or(defaults.quick_access),
            sync_hidden_files: fields
                .bool("syncHiddenFiles")?
                .unwrap_or(defaults.sync_hidden_files),
            show_tags_in_names: fields
                .bool("showTagsInNames")?
                .unwrap_or(defaults.show_tags_in_names),
        }
        .normalized(platform))
    }

    /// Ті самі налаштування, але на місці порожніх назв і назв із забороненими символами —
    /// типові, а числа — у своїх межах.
    #[must_use]
    pub fn normalized(self, platform: &PlatformDefaults) -> Self {
        let defaults = Self::defaults(platform);
        Self {
            new_image_name: name(
                self.new_image_name,
                INVALID_NAME_CHARS,
                defaults.new_image_name,
            ),
            new_text_file_name: name(
                self.new_text_file_name,
                INVALID_NAME_CHARS,
                defaults.new_text_file_name,
            ),
            new_file_name: name(
                self.new_file_name,
                INVALID_NAME_CHARS,
                defaults.new_file_name,
            ),
            new_directory_name: name(
                self.new_directory_name,
                INVALID_NAME_CHARS,
                defaults.new_directory_name,
            ),
            notepad_app: name(self.notepad_app, INVALID_PATH_CHARS, defaults.notepad_app),
            terminal: name(self.terminal, INVALID_PATH_CHARS, defaults.terminal),
            file_size_unit_limit: clamp(self.file_size_unit_limit, Self::FILE_SIZE_UNIT_LIMIT),
            automatic_refresh_interval: clamp(
                self.automatic_refresh_interval,
                Self::AUTOMATIC_REFRESH_INTERVAL,
            ),
            ..self
        }
    }

    /// Текст `settings.json`: усі поля в сталому порядку.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| String::from("{}"))
    }
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

/// Тека з налаштуваннями: `$XDG_CONFIG_HOME/CollectionViewer` або `~/.config/CollectionViewer`.
#[must_use]
pub fn config_directory(home: &Path, xdg_config_home: Option<&Path>) -> PathBuf {
    match xdg_config_home {
        Some(directory) if directory.is_absolute() => directory.join("CollectionViewer"),
        _ => home.join(".config").join("CollectionViewer"),
    }
}

/// Назва, якщо вона не порожня й без заборонених символів; інакше типова.
fn name(value: String, invalid: &[char], default: String) -> String {
    if value.is_empty() || value.contains(invalid) {
        default
    } else {
        value
    }
}

fn clamp(value: i32, (low, high): (i32, i32)) -> i32 {
    value.clamp(low, high)
}

/// Значення переліку: назва без огляду на регістр або число,
/// пробіли навколо не рахуються, а кілька значень через кому складаються побітово.
///
/// Замість числа, якому не відповідає жодне значення переліку, береться типове.
fn parse_enum<T: Copy + Default>(value: &str, names: &[(&str, T)]) -> T {
    let mut bits: u32 = 0;

    for part in value.split(',') {
        let part = part.trim();
        let Some(number) = named(part, names).or_else(|| parse_signed(part)) else {
            return T::default();
        };
        bits |= number;
    }

    usize::try_from(bits)
        .ok()
        .and_then(|index| names.get(index))
        .map_or_else(T::default, |&(_, found)| found)
}

/// Номер значення за назвою, без огляду на регістр.
fn named<T>(part: &str, names: &[(&str, T)]) -> Option<u32> {
    names
        .iter()
        .position(|(name, _)| name.eq_ignore_ascii_case(part))
        .and_then(|index| u32::try_from(index).ok())
}

/// Число зі знаком; від'ємне стає тим самим набором бітів.
fn parse_signed(part: &str) -> Option<u32> {
    part.parse::<i32>().ok().map(i32::cast_unsigned)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    fn platform() -> PlatformDefaults {
        PlatformDefaults {
            new_directory_name: "New Directory".to_owned(),
            notepad_app: "gedit".to_owned(),
            notepad_app_args: String::new(),
            terminal: "kitty".to_owned(),
            terminal_args: "--directory".to_owned(),
        }
    }

    #[test]
    fn what_was_written_is_read_back_unchanged() {
        let mut settings = Settings::defaults(&platform());
        settings.quick_access = vec!["/home/x".to_owned(), "лапка \" і скоса \\".to_owned()];
        settings.display_mode = DisplayMode::IconView;
        settings.sorting_mode = SortBy::Size;
        settings.new_image_name = "фото 🌊".to_owned();

        assert_eq!(Settings::load(&settings.to_json(), &platform()), settings);
    }

    #[test]
    fn sizes_go_one_by_one_and_stop_at_the_ends() {
        for pair in IconSize::ALL.windows(2) {
            assert_eq!(pair[0].larger(), pair[1]);
            assert_eq!(pair[1].smaller(), pair[0]);
        }
        assert_eq!(IconSize::Largest.larger(), IconSize::Largest);
        assert_eq!(IconSize::ExtraSmall.smaller(), IconSize::ExtraSmall);
    }

    #[test]
    fn the_config_directory_follows_the_environment() {
        assert_eq!(
            config_directory(Path::new("/home/x"), None),
            Path::new("/home/x/.config/CollectionViewer")
        );
        assert_eq!(
            config_directory(Path::new("/home/x"), Some(Path::new("/cfg"))),
            Path::new("/cfg/CollectionViewer")
        );
        // Відносний шлях у змінній середовища не береться, як і велить сам стандарт XDG.
        assert_eq!(
            config_directory(Path::new("/home/x"), Some(Path::new("cfg"))),
            Path::new("/home/x/.config/CollectionViewer")
        );
    }
}
