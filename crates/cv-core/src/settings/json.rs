//! Читання `settings.json` з поступками для файла, який правили руками.
//!
//! Їх три: дозволені коми перед закривальною дужкою, знімається позначка порядку байтів (BOM),
//! яку додають деякі редактори, а з двох однакових ключів лишається останній.

use serde_json::{Map, Value};

/// Налаштування не вдалося прочитати, тож програма бере типові значення.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Invalid;

/// Розібраний вміст `settings.json` — поля ще не перевірені.
#[derive(Debug, Clone)]
pub(super) struct Fields(Map<String, Value>);

impl Fields {
    /// Розбирає текст файла. Будь-яка невдача — це `Invalid`: програма мовчки бере
    /// типові значення й перезаписує файл.
    pub(super) fn parse(text: &str) -> Result<Self, Invalid> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        match serde_json::from_str(&without_trailing_commas(text)) {
            Ok(Value::Object(fields)) => Ok(Self(fields)),
            _ => Err(Invalid),
        }
    }

    /// Рядок. Пропущене поле й `null` однакові: береться типове значення.
    pub(super) fn string(&self, key: &str) -> Result<Option<&str>, Invalid> {
        match self.0.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(Invalid),
        }
    }

    /// Рядок без пробілів з боків. Тут `null` робить непридатним увесь файл.
    pub(super) fn trimmed_string(&self, key: &str) -> Result<Option<&str>, Invalid> {
        match self.0.get(key) {
            None => Ok(None),
            Some(Value::String(text)) => Ok(Some(text.trim())),
            Some(_) => Err(Invalid),
        }
    }

    /// Ознака. Тут `null` теж робить непридатним увесь файл.
    pub(super) fn bool(&self, key: &str) -> Result<Option<bool>, Invalid> {
        match self.0.get(key) {
            None => Ok(None),
            Some(Value::Bool(value)) => Ok(Some(*value)),
            Some(_) => Err(Invalid),
        }
    }

    /// Ціле число. Дробове або таке, що не влазить у 32 біти, ламає весь файл.
    pub(super) fn int(&self, key: &str) -> Result<Option<i32>, Invalid> {
        match self.0.get(key) {
            None => Ok(None),
            Some(Value::Number(number)) => number
                .as_i64()
                .and_then(|value| i32::try_from(value).ok())
                .map(Some)
                .ok_or(Invalid),
            Some(_) => Err(Invalid),
        }
    }

    /// Список рядків. `null` замість списку дає порожній, а `null` всередині —
    /// порожній рядок.
    pub(super) fn strings(&self, key: &str) -> Result<Option<Vec<String>>, Invalid> {
        let Some(value) = self.0.get(key) else {
            return Ok(None);
        };

        match value {
            Value::Null => Ok(None),
            Value::Array(items) => items
                .iter()
                .map(|item| match item {
                    Value::Null => Ok(String::new()),
                    Value::String(text) => Ok(text.clone()),
                    _ => Err(Invalid),
                })
                .collect::<Result<Vec<String>, Invalid>>()
                .map(Some),
            _ => Err(Invalid),
        }
    }
}

/// Прибирає коми перед `}` і `]`. Усе інше лишається як є, зокрема коментарі: з ними
/// файл не читається.
fn without_trailing_commas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut comma: Option<usize> = None;

    for symbol in text.chars() {
        if in_string {
            out.push(symbol);
            match symbol {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }

        match symbol {
            ',' => comma = Some(out.len()),
            '}' | ']' => {
                if let Some(at) = comma.take() {
                    out.remove(at);
                }
            }
            _ if symbol.is_whitespace() => {}
            _ => {
                comma = None;
                in_string = symbol == '"';
            }
        }

        out.push(symbol);
    }

    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used)]

    use super::*;

    #[test]
    fn a_comma_before_a_closing_bracket_is_dropped() {
        assert_eq!(
            without_trailing_commas(r#"{"a": [1, 2,],}"#),
            r#"{"a": [1, 2]}"#
        );
    }

    #[test]
    fn a_comma_inside_a_string_is_kept() {
        assert_eq!(
            without_trailing_commas(r#"{"a": "x,]"}"#),
            r#"{"a": "x,]"}"#
        );
        assert_eq!(
            without_trailing_commas(r#"{"a": "x\\",}"#),
            r#"{"a": "x\\"}"#
        );
    }

    #[test]
    fn the_last_of_two_equal_keys_wins() {
        let fields = Fields::parse(r#"{"a": "first", "a": "second"}"#).expect("розбір");
        assert_eq!(fields.string("a"), Ok(Some("second")));
    }

    #[test]
    fn only_an_object_is_accepted() {
        assert!(Fields::parse("[]").is_err());
        assert!(Fields::parse("null").is_err());
        assert!(Fields::parse("").is_err());
    }
}
