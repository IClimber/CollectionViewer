//! Перевірка назви нового файла чи теки на кожну зміну в діалозі, як у Nautilus:
//! поки назва не годиться, створити не можна, а під полем сказано чому.

use std::path::Path;

use crate::fs::EntryLookup;

/// Найдовша назва, яку приймають ext4 і btrfs: 255 байтів UTF-8.
const MAX_NAME_BYTES: usize = 255;

/// Що діалог уводу каже про набраний текст.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputCheck {
    /// Чи можна натиснути кнопку підтвердження.
    pub is_valid: bool,
    /// Пояснення під полем; [`None`] — нічого не показувати.
    pub message: Option<String>,
}

impl InputCheck {
    /// Текст годиться, пояснювати нічого.
    #[must_use]
    pub fn ok() -> Self {
        Self {
            is_valid: true,
            message: None,
        }
    }

    /// Текст не годиться, а пояснювати нічого (наприклад, поле порожнє).
    #[must_use]
    pub fn empty() -> Self {
        Self {
            is_valid: false,
            message: None,
        }
    }

    /// Текст не годиться, і ось чому.
    #[must_use]
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            is_valid: false,
            message: Some(message.into()),
        }
    }

    /// Текст годиться, але про щось варто знати.
    #[must_use]
    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            is_valid: true,
            message: Some(message.into()),
        }
    }
}

/// Перевіряє назву нового запису в теці `directory`.
///
/// `is_directory` впливає лише на слова повідомлень.
#[must_use]
pub fn check_new_entry_name(
    lookup: &impl EntryLookup,
    directory: &Path,
    name: &str,
    is_directory: bool,
) -> InputCheck {
    let kind = if is_directory { "folder" } else { "file" };
    let kinds = if is_directory { "Folders" } else { "Files" };
    let kind_capital = if is_directory { "Folder" } else { "File" };

    let name = name.trim();
    if name.is_empty() {
        return InputCheck::empty();
    }

    if name == "." || name == ".." {
        return InputCheck::error(format!("A {kind} cannot be called \u{201C}{name}\u{201D}."));
    }

    if let Some(invalid) = name
        .chars()
        .find(|symbol| crate::path::INVALID_NAME_CHARS.contains(symbol))
    {
        return if invalid.is_control() {
            InputCheck::error(format!(
                "{kind_capital} names cannot contain control characters."
            ))
        } else {
            InputCheck::error(format!(
                "{kind_capital} names cannot contain \u{201C}{invalid}\u{201D}."
            ))
        };
    }

    if name.len() > MAX_NAME_BYTES {
        return InputCheck::error(format!("{kind_capital} name is too long."));
    }

    let existence = lookup.existence(&directory.join(name));
    if existence.as_directory {
        return InputCheck::error("A folder with that name already exists.");
    }
    if existence.as_file {
        return InputCheck::error("A file with that name already exists.");
    }

    if name.starts_with('.') {
        return InputCheck::warning(format!(
            "{kinds} with \u{201C}.\u{201D} at the beginning of their name are hidden."
        ));
    }

    InputCheck::ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::Existence;

    struct Empty;

    impl EntryLookup for Empty {
        fn existence(&self, _path: &Path) -> Existence {
            Existence::NOTHING
        }
    }

    #[test]
    fn spaces_around_the_name_do_not_count() {
        assert_eq!(
            check_new_entry_name(&Empty, Path::new("/d"), "   ", false),
            InputCheck::empty()
        );
        assert!(check_new_entry_name(&Empty, Path::new("/d"), "  a  ", false).is_valid);
    }

    #[test]
    fn a_slash_is_named_but_a_zero_byte_is_not() {
        let slash = check_new_entry_name(&Empty, Path::new("/d"), "a/b", false);
        assert_eq!(
            slash.message.as_deref(),
            Some("File names cannot contain \u{201C}/\u{201D}.")
        );

        let zero = check_new_entry_name(&Empty, Path::new("/d"), "a\0b", true);
        assert_eq!(
            zero.message.as_deref(),
            Some("Folder names cannot contain control characters.")
        );
    }

    #[test]
    fn the_limit_is_in_bytes_not_characters() {
        // 127 кириличних літер — це 254 байти; з розширенням уже задовго.
        let name = "а".repeat(127) + ".txt";
        assert!(!check_new_entry_name(&Empty, Path::new("/d"), &name, false).is_valid);
        assert!(check_new_entry_name(&Empty, Path::new("/d"), &"a".repeat(255), false).is_valid);
    }
}
