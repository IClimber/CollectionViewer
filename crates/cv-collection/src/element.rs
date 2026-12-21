//! Елемент індексу: файл або тека колекції.

use rusqlite::types::{Assign, FromSql, FromSqlError, FromSqlResult, ToSql, ValueRef};
use rusqlite::{Connection, OptionalExtension, Result, Row, params};

/// Файл чи тека.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ElementKind {
    /// Файл.
    File,
    /// Тека.
    Directory,
}

impl ToSql for ElementKind {
    fn to_sql(&self, target: Assign<'_>) -> Result<()> {
        let stored: i64 = match self {
            Self::File => 0,
            Self::Directory => 1,
        };
        stored.to_sql(target)
    }
}

impl FromSql for ElementKind {
    fn column_result(value: ValueRef<'_>) -> FromSqlResult<Self> {
        match value.as_i64()? {
            0 => Ok(Self::File),
            1 => Ok(Self::Directory),
            other => Err(FromSqlError::OutOfRange(other)),
        }
    }
}

/// Стовпці, які читає [`Element::from_row`], у його порядку.
pub(crate) const COLUMNS: &str = "id, parent_id, full_path, name, type, p_hash, faces_version";

/// Усе під текою `?1`. Діапазон замість LIKE: «0» — наступний символ після «/». Для кореня
/// (порожнього шляху) не годиться: під ним уся таблиця.
macro_rules! under {
    () => {
        "(full_path >= ?1 || '/' AND full_path < ?1 || '0')"
    };
}
pub(crate) const UNDER: &str = under!();

/// Елемент `?1` і все під ним.
pub(crate) const IN_SUBTREE: &str = concat!("(full_path = ?1 OR ", under!(), ")");

/// Рядок таблиці `elements`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    /// Незмінний, доки елемент у колекції; після видалення не використовується знову.
    pub id: i64,
    /// Тека, у якій він лежить; `None` — корінь колекції.
    pub parent: Option<i64>,
    /// Шлях від кореня колекції.
    pub path: String,
    /// Назва без блоку тегів.
    pub name: String,
    /// Файл чи тека.
    pub kind: ElementKind,
    /// Перцептивний хеш; `None` — ще не порахований.
    pub p_hash: Option<i64>,
    /// Якою версією пошуку облич шукали обличчя; `None` — ще не шукали.
    pub faces_version: Option<i64>,
}

impl Element {
    pub(crate) fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            parent: row.get(1)?,
            path: row.get(2)?,
            name: row.get(3)?,
            kind: row.get(4)?,
            p_hash: row.get(5)?,
            faces_version: row.get(6)?,
        })
    }

    /// Елемент за шляхом від кореня колекції.
    ///
    /// # Errors
    ///
    /// Помилка `SQLite`.
    pub fn find(connection: &Connection, path: &str) -> Result<Option<Self>> {
        connection
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM elements WHERE full_path = ?"
            ))?
            .query_row([path], Self::from_row)
            .optional()
    }

    /// Елемент за його id.
    pub(crate) fn get(connection: &Connection, id: i64) -> Result<Option<Self>> {
        connection
            .prepare_cached(&format!("SELECT {COLUMNS} FROM elements WHERE id = ?"))?
            .query_row([id], Self::from_row)
            .optional()
    }
}

/// Ставить файлам пораховані `p_hash`; яких в індексі вже немає, ті пропускаються.
pub(crate) fn set_p_hashes(connection: &Connection, p_hashes: &[(String, i64)]) -> Result<()> {
    let mut update = connection
        .prepare_cached("UPDATE elements SET p_hash = ? WHERE full_path = ? AND type = ?")?;
    for (path, p_hash) in p_hashes {
        update.execute(params![p_hash, path, ElementKind::File])?;
    }
    Ok(())
}

/// Кличе `visit` для кожного файла теки й усіх її підтек, у довільному порядку. `folder` — її
/// шлях від кореня колекції; порожній — уся колекція. `columns` — що читати про файл.
pub(crate) fn for_each_file(
    connection: &Connection,
    folder: &str,
    columns: &str,
    mut visit: impl FnMut(&Row<'_>) -> Result<()>,
) -> Result<()> {
    // Одна умова на обидва випадки не дала б SQLite взяти індекс шляхів.
    let is_inside = if folder.is_empty() { "?1 = ''" } else { UNDER };
    let mut statement = connection.prepare(&format!(
        "SELECT {columns} FROM elements WHERE type = ?2 AND {is_inside}"
    ))?;
    let mut rows = statement.query(params![folder, ElementKind::File])?;
    while let Some(row) = rows.next()? {
        visit(row)?;
    }
    Ok(())
}
