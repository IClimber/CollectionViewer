//! Природний порядок назв: `file 9` стоїть перед `file 10`.
//!
//! Назва — це по черзі текст і числа (текст на початку й у кінці може бути порожнім).
//! Текст порівнюється без урахування регістру, числа — за значенням. Цифри — `0`–`9`.

use std::cmp::Ordering;

/// Порівнює дві назви в природному порядку.
#[must_use]
pub fn compare_natural(left: &str, right: &str) -> Ordering {
    let mut left = left;
    let mut right = right;

    loop {
        match compare_text(take_text(&mut left), take_text(&mut right)) {
            Ordering::Equal => {}
            difference => return difference,
        }

        // Назва скінчилась: та, у якій лишилося менше, — раніше.
        if left.is_empty() || right.is_empty() {
            return left.len().cmp(&right.len());
        }

        match compare_numbers(take_digits(&mut left), take_digits(&mut right)) {
            Ordering::Equal => {}
            difference => return difference,
        }
    }
}

/// Відрізає з початку все до першої цифри.
fn take_text<'a>(rest: &mut &'a str) -> &'a str {
    take_run(rest, false)
}

/// Відрізає з початку всі цифри поспіль.
fn take_digits<'a>(rest: &mut &'a str) -> &'a str {
    take_run(rest, true)
}

/// Відрізає з початку наступні поспіль цифри або не цифри.
///
/// Межу шукаємо по байтах: цифри — лише `0`–`9`, а байт будь-якого іншого символу більший
/// за `0x7F`, тож на середину символу межа не потрапляє.
fn take_run<'a>(rest: &mut &'a str, digits: bool) -> &'a str {
    let end = rest
        .as_bytes()
        .iter()
        .position(|byte| byte.is_ascii_digit() != digits)
        .unwrap_or(rest.len());
    let (run, tail) = rest.split_at(end);
    *rest = tail;
    run
}

/// Текст — без урахування регістру.
fn compare_text(left: &str, right: &str) -> Ordering {
    lowercase(left).cmp(lowercase(right))
}

fn lowercase(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars().flat_map(char::to_lowercase)
}

/// Числа — за значенням, будь-якої довжини: спершу за кількістю цифр, потім цифра за цифрою.
fn compare_numbers(left: &str, right: &str) -> Ordering {
    let left = left.trim_start_matches('0');
    let right = right.trim_start_matches('0');
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_compare_by_value() {
        assert_eq!(compare_natural("file 9.txt", "file 10.txt"), Ordering::Less);
        assert_eq!(
            compare_natural("file 010.txt", "file 10.txt"),
            Ordering::Equal
        );
        assert_eq!(compare_natural("file 2.txt", "file 10.txt"), Ordering::Less);
        // Довжина числа не обмежена: у ціле число воно не перетворюється.
        assert_eq!(
            compare_natural("99999999999999999999.txt", "100000000000000000000.txt"),
            Ordering::Less
        );
    }

    #[test]
    fn text_compares_without_case() {
        assert_eq!(compare_natural("File.TXT", "file.txt"), Ordering::Equal);
        assert_eq!(compare_natural("a", "b"), Ordering::Less);
    }

    #[test]
    fn only_zero_to_nine_count_as_digits() {
        // Повнорозмірна двійка для Unicode цифра, а тут це звичайний текст.
        assert_eq!(compare_natural("\u{FF12}.txt", "2.txt"), Ordering::Greater);
    }

    #[test]
    fn punctuation_comes_before_letters() {
        // Назви зводяться в нижній регістр, тож `_` і `\` стоять перед літерами —
        // так само, як їх показує провідник системи.
        assert_eq!(compare_natural("_file", "file"), Ordering::Less);
        assert_eq!(compare_natural("a\\b", "archive"), Ordering::Less);
    }

    #[test]
    fn a_shorter_name_comes_first() {
        assert_eq!(compare_natural("a", "a1"), Ordering::Less);
        assert_eq!(compare_natural("", ""), Ordering::Equal);
    }
}
