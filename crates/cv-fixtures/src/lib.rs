//! Доступ до даних у `fixtures/` для тестів усіх крейтів: вхід — `fixtures/corpora/`,
//! правильні відповіді — `fixtures/expected/`.
//!
//! Крейт призначений лише для `[dev-dependencies]`: у готову програму він не потрапляє,
//! тому тут можна й панікувати — зламані дані мають валити тест одразу й зрозуміло.

#![allow(clippy::expect_used, clippy::unwrap_used)]

pub mod faces;
pub mod random;

use std::fs;
use std::path::{Path, PathBuf};

/// Тека `fixtures/` у корені репозиторію.
#[must_use]
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("крейт лежить у crates/cv-fixtures")
        .join("fixtures")
}

/// Вміст файла з `fixtures/`, шлях відносно неї.
#[must_use]
pub fn text(relative: &str) -> String {
    let path = root().join(relative);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Розібраний JSON з `fixtures/expected/`.
#[must_use]
pub fn expected_json(name: &str) -> serde_json::Value {
    let raw = text(&format!("expected/{name}"));
    serde_json::from_str(&raw).unwrap_or_else(|error| panic!("expected/{name}: {error}"))
}

/// Копія готової бази колекції в теці `directory`: відкриття бази в неї пише.
#[must_use]
pub fn copy_collection(directory: &Path) -> PathBuf {
    let copy = directory.join("collection.db");
    fs::copy(root().join("expected/collection.db"), &copy).expect("копія collection.db");
    copy
}

/// Корпус із `fixtures/corpora/`: рядки-літерали, уже розібрані в самі рядки.
#[must_use]
pub fn corpus(name: &str) -> Vec<String> {
    text(&format!("corpora/{name}"))
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            parse_literal(line).unwrap_or_else(|| panic!("corpora/{name}: не літерал «{line}»"))
        })
        .collect()
}

/// Розбирає рядковий літерал корпусу: `"текст"` з екрануванням `\\`, `\"`, `\n`, `\t`, `\u{XXXX}`.
#[must_use]
pub fn parse_literal(literal: &str) -> Option<String> {
    let body = literal.strip_prefix('"')?.strip_suffix('"')?;
    let mut text = String::with_capacity(body.len());
    let mut chars = body.chars();

    while let Some(symbol) = chars.next() {
        if symbol != '\\' {
            text.push(symbol);
            continue;
        }

        match chars.next()? {
            'n' => text.push('\n'),
            't' => text.push('\t'),
            '"' => text.push('"'),
            '\\' => text.push('\\'),
            'u' => {
                if chars.next()? != '{' {
                    return None;
                }
                let digits: String = chars.by_ref().take_while(|&c| c != '}').collect();
                text.push(char::from_u32(u32::from_str_radix(&digits, 16).ok()?)?);
            }
            _ => return None,
        }
    }

    Some(text)
}

/// Рядки JSON-масиву: часта форма відповідей.
#[must_use]
pub fn strings(value: &serde_json::Value) -> Vec<&str> {
    value
        .as_array()
        .expect("масив")
        .iter()
        .map(|item| item.as_str().expect("рядок"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_carry_invisible_characters_through() {
        assert_eq!(parse_literal(r#""""#).as_deref(), Some(""));
        assert_eq!(parse_literal(r#"" ""#).as_deref(), Some(" "));
        assert_eq!(parse_literal(r#""a\u{0000}b""#).as_deref(), Some("a\0b"));
        assert_eq!(
            parse_literal(r#""\u{1F600}""#).as_deref(),
            Some("\u{1F600}")
        );
        assert_eq!(parse_literal("no quotes"), None);
    }

    #[test]
    fn the_corpora_are_readable() {
        assert!(corpus("names.txt").len() > 100);
        assert!(corpus("tags.txt").len() > 30);
    }
}
