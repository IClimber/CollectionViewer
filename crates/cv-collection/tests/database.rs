//! Відкриття бази: схема й міграції, прогрів, функції SQL.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::Path;

use cv_collection::database::{BulkDatabase, Database, SCHEMA_VERSION};
use cv_collection::error::Error;
use cv_fixtures::copy_collection;
use rusqlite::types::FromSql;
use rusqlite::{Connection, ErrorCode};

use common::{assert_name_index_matches, strings};

fn value<T: FromSql>(connection: &Connection, query: &str) -> T {
    connection.query_row(query, [], |row| row.get(0)).unwrap()
}

/// Усі рядки запиту, кожен одним текстом.
fn dump(connection: &Connection, query: &str) -> Vec<String> {
    let mut statement = connection.prepare(query).unwrap();
    let columns = statement.column_count();
    statement
        .query_map([], |row| {
            (0..columns)
                .map(|column| row.get_ref(column).map(|value| format!("{value:?}")))
                .collect::<rusqlite::Result<Vec<_>>>()
        })
        .unwrap()
        .map(|row| row.unwrap().join("|"))
        .collect()
}

/// Схема без різниці у відступах.
fn schema(connection: &Connection) -> Vec<(String, String)> {
    connection
        .prepare("SELECT name, IFNULL(sql, '') FROM sqlite_master ORDER BY type, name")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get::<_, String>(1)?)))
        .unwrap()
        .map(|row| {
            let (name, sql) = row.unwrap();
            (name, sql.split_whitespace().collect::<Vec<_>>().join(" "))
        })
        .collect()
}

fn contents(connection: &Connection) -> Vec<Vec<String>> {
    [
        "SELECT * FROM elements ORDER BY id",
        "SELECT * FROM tags ORDER BY id",
        "SELECT * FROM elements_tags ORDER BY element_id, tag_id",
        "SELECT * FROM faces ORDER BY id",
    ]
    .iter()
    .map(|query| dump(connection, query))
    .collect()
}

/// База ціла, зовнішні ключі теж, а індекс назв відповідає таблиці елементів.
fn assert_intact(connection: &Connection) {
    assert_eq!(value::<String>(connection, "PRAGMA integrity_check"), "ok");
    assert_eq!(dump(connection, "PRAGMA foreign_key_check"), [""; 0]);
    assert_name_index_matches(connection);
}

/// Скільки дескрипторів цього процесу відкрито на файлі.
fn open_descriptors(path: &Path) -> usize {
    fs::read_dir("/proc/self/fd")
        .unwrap()
        .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
        .filter(|target| target == path)
        .count()
}

#[test]
fn a_new_database_has_the_expected_schema() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("new.db");
    BulkDatabase::create(&path).unwrap().finish().unwrap();
    let database = Database::open(&path).unwrap();

    let reference = copy_collection(directory.path());
    let apart_from_journal = |connection: &Connection| {
        let mut schema = schema(connection);
        schema.retain(|(name, _)| name != "pending_changes");
        schema
    };
    assert_eq!(
        apart_from_journal(database.connection()),
        apart_from_journal(&Connection::open(&reference).unwrap())
    );
    // Журнал доводиться до нового під час відкриття.
    let reference = Database::open(&reference).unwrap();
    assert_eq!(
        schema(database.connection()),
        schema(reference.connection())
    );
    assert_eq!(
        value::<i32>(database.connection(), "PRAGMA user_version"),
        SCHEMA_VERSION
    );
}

#[test]
fn a_database_with_data_opens_unchanged() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    let before = contents(&Connection::open(&path).unwrap());
    assert_ne!(before[0], [""; 0]);

    let database = Database::open(&path).unwrap();
    assert_eq!(contents(database.connection()), before);
    assert_intact(database.connection());
}

#[test]
fn the_connection_has_the_expected_settings() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::open(&directory.path().join("collection.db")).unwrap();
    let connection = database.connection();
    // Від'ємне значення — у кібібайтах: 3 ГіБ.
    assert_eq!(
        value::<i64>(connection, "PRAGMA cache_size"),
        -3 * 1024 * 1024
    );
    assert!(value::<bool>(connection, "PRAGMA foreign_keys"));
    assert_eq!(value::<String>(connection, "PRAGMA journal_mode"), "delete");
    // 2 — FULL: після втрати живлення закриті транзакції лишаються.
    assert_eq!(value::<i32>(connection, "PRAGMA synchronous"), 2);
}

#[test]
fn a_newer_database_is_refused_and_left_untouched() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE pending_changes; PRAGMA user_version = 5;")
        .unwrap();
    let before = fs::read(&path).unwrap();

    let error = Database::open(&path).unwrap_err();
    assert!(matches!(error, Error::NewerVersion(5)), "{error}");
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn a_file_that_is_not_a_database_is_an_error() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("collection.db");
    fs::write(&path, "not a database, just some text ".repeat(100)).unwrap();
    let error = Database::open(&path).unwrap_err();
    assert!(
        matches!(&error, Error::Sqlite(error)
            if error.sqlite_error_code() == Some(ErrorCode::NotADatabase)),
        "{error}"
    );
}

#[test]
fn a_closed_database_releases_the_file_and_opens_again() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    let database = Database::open(&path).unwrap();
    assert!(open_descriptors(&path) > 0);
    database.close().unwrap();
    assert_eq!(open_descriptors(&path), 0);

    let moved = directory.path().join("moved.db");
    fs::rename(&path, &moved).unwrap();
    let reopened = Database::open(&moved).unwrap();
    assert!(value::<i64>(reopened.connection(), "SELECT COUNT(*) FROM tags") > 0);
}

#[test]
fn version_0_gets_its_parents_tags_and_name_index_back() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    let links = "SELECT e.full_path, p.full_path, e.name FROM elements e
                 LEFT JOIN elements p ON p.id = e.parent_id ORDER BY e.full_path";
    let tags = "SELECT e.full_path, t.name FROM elements_tags et
                JOIN elements e ON e.id = et.element_id
                JOIN tags t ON t.id = et.tag_id ORDER BY e.full_path, t.name";

    let old = Connection::open(&path).unwrap();
    let (links_before, tags_before) = (dump(&old, links), dump(&old, tags));
    assert_ne!(tags_before, [""; 0]);
    // Стан старої схеми: батьків не оновлено після переміщення, старий тригер, версії немає.
    old.execute_batch(
        "UPDATE elements SET parent_id = NULL, name = 'old ' || name;
         DELETE FROM elements_tags;
         DELETE FROM tags;
         ALTER TABLE tags DROP COLUMN last_used_at;
         ALTER TABLE elements DROP COLUMN faces_version;
         DROP TABLE pending_changes;
         DROP TRIGGER elements_au;
         CREATE TRIGGER elements_au AFTER UPDATE ON elements BEGIN
             INSERT INTO elements_fts(elements_fts, rowid, name) VALUES('delete', old.id, old.name);
             INSERT INTO elements_fts(rowid, name) VALUES (new.id, new.name);
         END;
         PRAGMA user_version = 0;",
    )
    .unwrap();
    drop(old);

    let database = Database::open(&path).unwrap();
    let connection = database.connection();
    assert_eq!(dump(connection, links), links_before);
    assert_eq!(dump(connection, tags), tags_before);
    assert_eq!(
        value::<i32>(connection, "PRAGMA user_version"),
        SCHEMA_VERSION
    );
    let trigger: String = value(
        connection,
        "SELECT sql FROM sqlite_master WHERE name = 'elements_au'",
    );
    assert!(trigger.contains("UPDATE OF name"));
    assert_intact(connection);
}

#[test]
fn every_old_version_gets_what_it_lacks_and_keeps_the_rest() {
    // Чого немає в базах до цієї версії включно.
    let missing = [
        (3, "DROP TABLE pending_changes;"),
        (2, "ALTER TABLE elements DROP COLUMN faces_version;"),
        (1, "ALTER TABLE tags DROP COLUMN last_used_at;"),
    ];
    for start in 1..=3 {
        let directory = tempfile::tempdir().unwrap();
        let path = copy_collection(directory.path());
        let old = Connection::open(&path).unwrap();
        let tags = dump(&old, "SELECT id, name FROM tags ORDER BY id");
        for (version, change) in missing {
            if start <= version {
                old.execute_batch(change).unwrap();
            }
        }
        old.pragma_update(None, "user_version", start).unwrap();
        drop(old);

        let database = Database::open(&path).unwrap();
        let connection = database.connection();
        assert_eq!(
            dump(connection, "SELECT id, name FROM tags ORDER BY id"),
            tags
        );
        for (table, column) in [("tags", "last_used_at"), ("elements", "faces_version")] {
            assert!(connection.column_exists(None, table, column).unwrap());
        }
        assert!(connection.table_exists(None, "pending_changes").unwrap());
        assert_eq!(
            value::<i32>(connection, "PRAGMA user_version"),
            SCHEMA_VERSION
        );
        assert_intact(connection);
    }
}

#[test]
fn the_journal_of_an_older_program_gets_new_columns_and_keeps_its_rows() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    let new = {
        let database = Database::open(&path).unwrap();
        schema(database.connection())
    };
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE pending_changes;
             CREATE TABLE pending_changes (
                 op_id  INTEGER NOT NULL,
                 path   TEXT    NOT NULL,
                 partly INTEGER NOT NULL,
                 PRIMARY KEY (op_id, path)
             ) WITHOUT ROWID;
             INSERT INTO pending_changes VALUES (3, 'a', 1), (4, 'a', 0);",
        )
        .unwrap();
    for _ in 0..2 {
        let database = Database::open(&path).unwrap();
        let connection = database.connection();
        assert_eq!(schema(connection), new);
        assert_eq!(
            value::<i32>(connection, "PRAGMA user_version"),
            SCHEMA_VERSION
        );
        let rows = "SELECT op_id || path || partly FROM pending_changes
                    WHERE moved_to IS NULL AND replaced_id IS NULL ORDER BY op_id";
        assert_eq!(strings(connection, rows), ["3a1", "4a0"]);
        // Так рядки пише програма, яка про нові колонки не знає.
        connection
            .execute(
                "INSERT OR IGNORE INTO pending_changes (op_id, path, partly) VALUES (3, 'a', 1)",
                [],
            )
            .unwrap();
    }
}

#[test]
fn an_upgrade_cut_off_after_adding_a_column_is_finished_next_time() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    // Колонка вже є, а версія ще стара.
    Connection::open(&path)
        .unwrap()
        .pragma_update(None, "user_version", 1)
        .unwrap();
    let database = Database::open(&path).unwrap();
    assert_eq!(
        value::<i32>(database.connection(), "PRAGMA user_version"),
        SCHEMA_VERSION
    );
}

#[test]
fn opening_drops_tags_without_files_and_people_without_faces() {
    let directory = tempfile::tempdir().unwrap();
    let path = copy_collection(directory.path());
    let old = Connection::open(&path).unwrap();
    let tags = dump(&old, "SELECT name FROM tags ORDER BY id");
    old.execute_batch(
        "INSERT INTO tags (name) VALUES ('unused');
         INSERT INTO persons (name) VALUES ('Nobody');",
    )
    .unwrap();
    drop(old);

    let database = Database::open(&path).unwrap();
    let connection = database.connection();
    assert_eq!(dump(connection, "SELECT name FROM tags ORDER BY id"), tags);
    let nobody: i64 = value(
        connection,
        "SELECT COUNT(*) FROM persons WHERE name = 'Nobody'",
    );
    assert_eq!(nobody, 0);
}

#[test]
fn hashes_are_compared_by_bits_and_nothing_gives_nothing() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::open(&directory.path().join("collection.db")).unwrap();
    let connection = database.connection();
    for (arguments, expected) in [
        ("15, 15", Some(0)),
        ("15, 1", Some(3)),
        ("0, -1", Some(64)),
        ("NULL, 1", None),
        ("1, NULL", None),
    ] {
        let query = format!("SELECT hamming_distance({arguments})");
        assert_eq!(
            value::<Option<i64>>(connection, &query),
            expected,
            "{query}"
        );
    }
}

#[test]
fn a_name_is_searched_without_case_in_any_alphabet() {
    let directory = tempfile::tempdir().unwrap();
    let database = Database::open(&directory.path().join("collection.db")).unwrap();
    let connection = database.connection();
    for (name, text, expected) in [
        ("Фото.txt", "фо", true),
        ("фото.txt", "ФО", true),
        ("Sea.jpg", "EA", true),
        ("Sea.jpg", "eb", false),
        ("100%.txt", "%", true),
        ("100.txt", "%", false),
    ] {
        let found: bool = connection
            .query_row("SELECT name_contains(?, ?)", [name, text], |row| row.get(0))
            .unwrap();
        assert_eq!(found, expected, "{name}, {text}");
    }
}
