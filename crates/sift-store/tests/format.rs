//! The version of the database format: results survive an upgrade, and a file
//! from a newer build is refused. The Python half, with the reason for the
//! `released` folder, is `tests/test_database_format.py`.

use std::path::{Path, PathBuf};

use rusqlite::Connection;
use rusqlite::types::Value;
use sift_store::db::{SCHEMA_VERSION, SiftDb};
use sift_store::{ReadOnlyOpenError, StoreError};

fn golden() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden")
}

/// Every database an earlier version wrote.
fn older() -> Vec<PathBuf> {
    let mut found = vec![golden().join("sample.sqlite")];
    if let Ok(folder) = std::fs::read_dir(golden().join("released")) {
        found.extend(
            folder
                .map(|entry| entry.expect("entry").path())
                .filter(|path| path.extension().is_some_and(|kind| kind == "sqlite")),
        );
    }
    found
}

fn copy(from: &Path, dir: &tempfile::TempDir) -> String {
    let path = dir.path().join("copy.sqlite");
    std::fs::copy(from, &path).expect("copy");
    path.to_str().expect("utf-8 temp path").to_owned()
}

fn version(path: &str) -> i64 {
    Connection::open(path)
        .expect("open")
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("user_version")
}

fn set_version(path: &str, version: i64) {
    Connection::open(path)
        .expect("open")
        .execute_batch(&format!("PRAGMA user_version = {version}"))
        .expect("set user_version");
}

fn names(connection: &Connection, sql: &str) -> Vec<String> {
    let mut statement = connection.prepare(sql).expect("prepare");
    statement
        .query_map([], |row| row.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("names")
}

/// Every table with its columns.
fn columns(path: &str) -> Vec<(String, Vec<String>)> {
    let connection = Connection::open(path).expect("open");
    names(
        &connection,
        "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name",
    )
    .into_iter()
    .map(|table| {
        let columns = names(
            &connection,
            &format!("SELECT name FROM pragma_table_info('{table}')"),
        );
        (table, columns)
    })
    .collect()
}

fn rows(path: &str, table: &str, columns: &[String]) -> Vec<Vec<Value>> {
    let connection = Connection::open(path).expect("open");
    let mut statement = connection
        .prepare(&format!("SELECT {} FROM {table}", columns.join(", ")))
        .expect("prepare");
    statement
        .query_map([], |row| (0..columns.len()).map(|i| row.get(i)).collect())
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
}

#[test]
fn opening_an_older_database_keeps_every_row() {
    for file in older() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = copy(&file, &dir);
        let before: Vec<_> = columns(&path)
            .into_iter()
            .map(|(table, columns)| {
                let rows = rows(&path, &table, &columns);
                (table, columns, rows)
            })
            .collect();
        assert!(
            before
                .iter()
                .any(|(table, _, rows)| table == "results" && !rows.is_empty()),
            "an empty database would prove nothing"
        );

        SiftDb::open(&path).expect("open").close().expect("close");

        for (table, columns, expected) in before {
            assert_eq!(rows(&path, &table, &columns), expected, "{table}");
        }
        assert_eq!(version(&path), SCHEMA_VERSION);
    }
}

/// Builds before the number marked deleted rows as free space and left their
/// text in the file.
#[test]
fn text_deleted_by_an_older_build_leaves_the_file() {
    const DELETED: &str = "deleted-by-an-older-build";
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy(&golden().join("sample.sqlite"), &dir);
    let holds_it = || {
        let bytes = std::fs::read(&path).expect("read");
        bytes
            .windows(DELETED.len())
            .any(|window| window == DELETED.as_bytes())
    };
    Connection::open(&path)
        .expect("open")
        .execute_batch(&format!(
            "PRAGMA secure_delete = OFF;
             INSERT INTO usernames (username) VALUES ('{DELETED}');
             DELETE FROM usernames WHERE username = '{DELETED}';"
        ))
        .expect("delete as an older build did");
    assert!(
        holds_it(),
        "nothing was left behind, so this proves nothing"
    );

    SiftDb::open(&path).expect("open").close().expect("close");
    assert!(!holds_it());
    assert_eq!(version(&path), SCHEMA_VERSION);
}

#[test]
fn a_new_database_carries_the_version() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("new.sqlite");
    let path = path.to_str().expect("utf-8 temp path");
    SiftDb::open(path).expect("open").close().expect("close");
    assert_eq!(version(path), SCHEMA_VERSION);
}

#[test]
fn a_newer_database_is_refused_for_reading_and_for_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = copy(&golden().join("sample.sqlite"), &dir);
    set_version(&path, SCHEMA_VERSION + 1);
    let before = columns(&path);

    let refused = SiftDb::open(&path).err().expect("refused");
    assert!(matches!(refused, StoreError::NewerDatabase { found } if found == SCHEMA_VERSION + 1));
    assert!(refused.to_string().contains("Update sift-osint"));

    let refused = SiftDb::open_read_only(&path).err().expect("refused");
    assert!(matches!(
        refused,
        ReadOnlyOpenError::Store(StoreError::NewerDatabase { .. })
    ));

    assert_eq!(columns(&path), before);
    assert_eq!(version(&path), SCHEMA_VERSION + 1);
}
