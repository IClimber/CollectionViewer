//! Функції SQL, якими користуються запити пошуку.

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, Result};

/// Реєструє на з'єднанні `hamming_distance` і `name_contains`.
pub(super) fn register(connection: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC;

    // На скільки бітів відрізняються два p_hash; NULL, якщо хоч один із них NULL.
    connection.create_scalar_function("hamming_distance", 2, flags, |context| {
        let left: Option<i64> = context.get(0)?;
        let right: Option<i64> = context.get(1)?;
        Ok(left
            .zip(right)
            .map(|(left, right)| (left ^ right).count_ones()))
    })?;

    // Чи є текст у назві без урахування регістру: LIKE у SQLite не зважає на регістр лише
    // латинських літер.
    connection.create_scalar_function("name_contains", 2, flags, |context| {
        let text = context.get_or_create_aux(1, |value| value.as_str().map(str::to_lowercase))?;
        let name = context.get_raw(0).as_str()?;
        Ok(name.to_lowercase().contains(text.as_str()))
    })
}
