//! `SiftDb::open_read_only`: a viewer's open that never writes, never creates,
//! never migrates, and still reads while another connection writes.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use rusqlite::Connection;
use sift_store::ReadOnlyOpenError;
use sift_store::db::{SaveResult, SiftDb};

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/sample.sqlite")
}

/// A private copy of the golden database, so nothing here can touch the
/// fixture itself.
fn sample_copy(dir: &tempfile::TempDir) -> PathBuf {
    let path = dir.path().join("copy.sqlite");
    std::fs::copy(sample(), &path).expect("copy sample.sqlite");
    path
}

fn fingerprint(path: &Path) -> (Vec<u8>, SystemTime) {
    let bytes = std::fs::read(path).expect("read db");
    let modified = std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .expect("mtime");
    (bytes, modified)
}

fn as_str(path: &Path) -> &str {
    path.to_str().expect("utf-8 temp path")
}

#[test]
fn reading_leaves_the_file_byte_for_byte_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = sample_copy(&dir);
    let before = fingerprint(&path);

    let db = SiftDb::open_read_only(as_str(&path)).expect("open read-only");
    let listing = db.list_usernames().expect("list");
    assert!(!listing.is_empty());
    for user in ["golden_user", "zo\u{eb}_\u{674e}\u{96f7}", "nobody_here"] {
        db.get_username_overview(user).expect("overview");
        db.get_saved_results(user).expect("saved");
        db.get_profile_summary_cache(user).expect("cache");
        db.get_extraction_model_counts(user).expect("models");
        db.get_site_extractions(user).expect("extractions");
        db.get_ai_profile_evidence(user).expect("evidence");
        db.get_pending_ai_extraction_ids(user, "hash")
            .expect("pending");
    }
    db.close().expect("close");

    assert_eq!(fingerprint(&path), before, "bytes or mtime changed");
    // SQLite keeps a `-wal` / `-shm` pair beside a WAL database for any
    // reader, read-only or not. What matters is that no frame was written.
    let wal = dir.path().join("copy.sqlite-wal");
    if wal.exists() {
        assert_eq!(
            std::fs::metadata(&wal).expect("wal").len(),
            0,
            "WAL frames written"
        );
    }
}

#[test]
fn a_write_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = sample_copy(&dir);
    let before = fingerprint(&path);

    let db = SiftDb::open_read_only(as_str(&path)).expect("open read-only");
    assert!(
        db.save_result(&SaveResult::new("intruder", "GitHub"))
            .is_err()
    );
    assert!(db.delete_username("golden_user").is_err());
    assert!(db.store().execute_raw("DELETE FROM results", &[]).is_err());
    // Still intact, through this same connection.
    assert!(
        db.get_username_overview("golden_user")
            .expect("read")
            .is_some()
    );
    db.close().expect("close");

    assert_eq!(fingerprint(&path), before);
}

#[test]
fn a_missing_file_is_its_own_error_and_is_not_created() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("absent.db");

    let error = SiftDb::open_read_only(as_str(&path))
        .err()
        .expect("must fail");
    assert!(
        matches!(&error, ReadOnlyOpenError::Missing(missing) if missing == &path),
        "{error:?}"
    );
    assert!(!path.exists(), "file created");
    assert!(
        !path.parent().expect("parent").exists(),
        "directory created"
    );
}

#[test]
fn an_old_schema_is_reported_and_left_alone() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("old.sqlite");
    {
        // The schema before `_ensure_column` added anything after the hash:
        // no model, reasoning, confidence or transport columns.
        let connection = Connection::open(&path).expect("create old db");
        connection
            .execute_batch(
                "CREATE TABLE usernames (
                     id INTEGER PRIMARY KEY,
                     username TEXT UNIQUE NOT NULL,
                     profile_summary TEXT,
                     profile_summary_input_hash TEXT,
                     profile_summary_updated_at TIMESTAMP,
                     last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                 );
                 CREATE TABLE results (
                     id INTEGER PRIMARY KEY,
                     username_id INTEGER NOT NULL,
                     site_name TEXT NOT NULL,
                     site_url TEXT,
                     status TEXT NOT NULL,
                     status_code INTEGER,
                     query_time_ms REAL,
                     error_context TEXT,
                     response_text TEXT,
                     ai_extraction TEXT,
                     ai_extraction_contract_hash TEXT,
                     scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
                 );
                 INSERT INTO usernames (username) VALUES ('old');",
            )
            .expect("old schema");
    }
    let before = fingerprint(&path);

    let error = SiftDb::open_read_only(as_str(&path))
        .err()
        .expect("must fail");
    match &error {
        ReadOnlyOpenError::SchemaOutdated { missing, .. } => assert_eq!(
            missing,
            &[
                "results.ai_extraction_model",
                "results.ai_extraction_reasoning",
                "results.confidence",
                "results.transport",
            ]
        ),
        other => panic!("expected SchemaOutdated, got {other:?}"),
    }
    assert!(error.to_string().contains("results.transport"));
    assert_eq!(fingerprint(&path), before, "old schema was altered");
}

#[test]
fn a_file_with_no_tables_is_outdated_not_a_raw_sql_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("empty.sqlite");
    std::fs::write(&path, b"").expect("empty file");

    let error = SiftDb::open_read_only(as_str(&path))
        .err()
        .expect("must fail");
    assert!(
        matches!(&error, ReadOnlyOpenError::SchemaOutdated { missing, .. }
            if missing == &["usernames", "results"]),
        "{error:?}"
    );
    assert_eq!(std::fs::read(&path).expect("read"), b"");
}

#[test]
fn reads_while_another_connection_is_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = sample_copy(&dir);

    // The CLI's side: a normal open (WAL), with a write transaction left open.
    let writer = SiftDb::open(as_str(&path)).expect("open writer");
    writer
        .store()
        .save_result(&SaveResult::new("golden_user", "Brand New Site"))
        .expect("uncommitted write");

    let reader = SiftDb::open_read_only(as_str(&path)).expect("open reader");
    let overview = reader
        .get_username_overview("golden_user")
        .expect("read during write")
        .expect("known");
    assert_eq!(overview.total_sites, 8, "uncommitted row must not be seen");

    writer.store().commit().expect("commit");
    let overview = reader
        .get_username_overview("golden_user")
        .expect("read after commit")
        .expect("known");
    assert_eq!(overview.total_sites, 9, "committed row is visible");

    reader.close().expect("close reader");
    writer.close().expect("close writer");
}
