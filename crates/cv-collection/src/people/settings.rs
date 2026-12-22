//! Налаштування групування, які зберігає сама колекція.

use rusqlite::{Connection, OptionalExtension, Result};

use super::grouping::Options;

const STRICTNESS_KEY: &str = "faces.strictness";
const MIN_GROUP_SIZE_KEY: &str = "faces.min_group_size";
/// З якими налаштуваннями групували востаннє.
const GROUPED_WITH_KEY: &str = "faces.grouped_with";

/// Пропонуються обличчя, трохи менш схожі, ніж треба для групи.
const SUGGESTION_MARGIN: f32 = 0.08;

/// Як групувати обличчя колекції.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupingSettings {
    /// Від 0 до [`GroupingSettings::MAX_STRICTNESS`]. М'якше — більші групи, але частіше різні
    /// люди разом; суворіше — менше помилок, але та сама людина частіше в кількох групах.
    pub strictness: u8,
    /// Групи без імені, у яких менше облич, не показуються; не більше за
    /// [`GroupingSettings::MAX_MIN_GROUP_SIZE`].
    pub min_group_size: u8,
}

impl Default for GroupingSettings {
    /// З цією суворістю на справжніх фото виходить найбільше груп без змішування людей.
    fn default() -> Self {
        Self {
            strictness: 6,
            min_group_size: 3,
        }
    }
}

impl GroupingSettings {
    /// Найбільша суворість.
    pub const MAX_STRICTNESS: u8 = 16;
    /// Найбільше значення [`GroupingSettings::min_group_size`].
    pub const MAX_MIN_GROUP_SIZE: u8 = 50;

    pub(super) fn read(connection: &Connection) -> Result<Self> {
        let default = Self::default();
        Ok(Self {
            strictness: read_number(connection, STRICTNESS_KEY)?.unwrap_or(default.strictness),
            min_group_size: read_number(connection, MIN_GROUP_SIZE_KEY)?
                .unwrap_or(default.min_group_size),
        })
    }

    pub(super) fn write(self, connection: &Connection) -> Result<()> {
        write(connection, STRICTNESS_KEY, &self.strictness.to_string())?;
        write(
            connection,
            MIN_GROUP_SIZE_KEY,
            &self.min_group_size.to_string(),
        )
    }

    pub(super) fn options(self) -> Options {
        let threshold = threshold(self.strictness);
        Options {
            threshold,
            suggestion_threshold: threshold - SUGGESTION_MARGIN,
            min_group_size: self
                .min_group_size
                .clamp(1, Self::MAX_MIN_GROUP_SIZE)
                .into(),
        }
    }

    /// Чи відтоді, як групували востаннє, налаштування ті самі. `None` — не записано.
    pub(super) fn is_grouped_with(self, connection: &Connection) -> Result<Option<bool>> {
        Ok(read(connection, GROUPED_WITH_KEY)?.map(|value| value == self.stamp()))
    }

    pub(super) fn set_grouped_with(self, connection: &Connection) -> Result<()> {
        write(connection, GROUPED_WITH_KEY, &self.stamp())
    }

    fn stamp(self) -> String {
        format!("{}/{}", self.strictness, self.min_group_size)
    }
}

fn read_number(connection: &Connection, key: &str) -> Result<Option<u8>> {
    Ok(read(connection, key)?.and_then(|value| value.parse().ok()))
}

/// Від якої схожості двоє облич можуть бути однією людиною.
pub(crate) fn threshold(strictness: u8) -> f32 {
    0.25 + 0.025 * f32::from(strictness.min(GroupingSettings::MAX_STRICTNESS))
}

fn read(connection: &Connection, key: &str) -> Result<Option<String>> {
    connection
        .prepare_cached("SELECT value FROM collection_settings WHERE key = ?")?
        .query_row([key], |row| row.get(0))
        .optional()
}

fn write(connection: &Connection, key: &str, value: &str) -> Result<()> {
    connection
        .prepare_cached("INSERT OR REPLACE INTO collection_settings (key, value) VALUES (?, ?)")?
        .execute([key, value])?;
    Ok(())
}
