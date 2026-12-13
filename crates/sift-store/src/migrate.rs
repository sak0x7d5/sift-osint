//! Moving a user's data out of the old `sherlock` folder, once.
//!
//! [`crate::legacy`] keeps reading `sherlock/sherlock.db` and
//! `sherlock/config.toml` for as long as nothing exists at the new location,
//! which is safe but means an upgraded user is never actually moved: the app
//! keeps showing `sherlock.db` forever. This module does the move, as a COPY
//! that can never lose data:
//!
//! - The database is copied with `VACUUM INTO` from a read-only connection,
//!   which takes one consistent snapshot (committed WAL content included, a
//!   half-written transaction excluded) without touching the source. The copy
//!   is written next to its destination under a temporary name, checked with
//!   `PRAGMA quick_check`, and only then renamed into place, so the new path
//!   either holds a complete, verified database or does not exist at all.
//! - The config file is copied the same way: temporary name, then rename.
//! - The old files are left exactly where they were. Once the new file exists
//!   `prefer_existing` picks it, so the old one is simply no longer read and
//!   the user can delete the `sherlock` folder whenever they like.
//!
//! Nothing happens when `SIFT_DB` / `SIFT_CONFIG` (or the `SHERLOCK_*`
//! spellings) point somewhere explicit, when the new file already exists, or
//! when there is no old file. Any failure leaves the new location empty, so
//! the old file keeps being used exactly as before.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags};

use crate::legacy::Environment;
use crate::paths::{PathContext, Resolution, config_resolution, database_resolution};

/// What a migration step did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Migration {
    /// Copied `from` to `to`; `from` is untouched.
    Copied { from: PathBuf, to: PathBuf },
    /// Nothing to do: an override is set, the new file exists, or there is no
    /// old file.
    NotNeeded,
}

/// Both steps' results, for the caller to log.
#[derive(Debug)]
pub struct LegacyMigration {
    pub database: io::Result<Migration>,
    pub config: io::Result<Migration>,
}

/// Copy the old database and config into the new folder, for this process.
pub fn migrate_legacy_data(environment: &dyn Environment) -> LegacyMigration {
    let context = PathContext {
        environment,
        ..PathContext::current()
    };
    LegacyMigration {
        database: match database_resolution(&context) {
            Resolution::Candidates { new, legacy } => {
                migrate_database(Path::new(&legacy), Path::new(&new))
            }
            Resolution::Override(_) => Ok(Migration::NotNeeded),
        },
        config: match config_resolution(&context) {
            Resolution::Candidates { new, legacy } => {
                migrate_file(Path::new(&legacy), Path::new(&new))
            }
            Resolution::Override(_) => Ok(Migration::NotNeeded),
        },
    }
}

fn needed(legacy: &Path, new: &Path) -> bool {
    legacy.is_file() && !new.exists()
}

/// `name.migrating`, next to `target`, so the final rename stays on one
/// filesystem and is atomic.
fn staging_path(target: &Path) -> PathBuf {
    let mut name = target.file_name().unwrap_or_default().to_os_string();
    name.push(".migrating");
    target.with_file_name(name)
}

fn other(message: impl Into<String>) -> io::Error {
    io::Error::other(message.into())
}

fn sql(error: rusqlite::Error) -> io::Error {
    other(error.to_string())
}

/// Move the staged copy into place unless something else got there first,
/// in which case the newcomer wins and the copy is dropped.
fn publish(staging: &Path, target: &Path, legacy: &Path) -> io::Result<Migration> {
    if target.exists() {
        let _ = fs::remove_file(staging);
        return Ok(Migration::NotNeeded);
    }
    fs::rename(staging, target).inspect_err(|_| {
        let _ = fs::remove_file(staging);
    })?;
    Ok(Migration::Copied {
        from: legacy.to_path_buf(),
        to: target.to_path_buf(),
    })
}

/// Copy the SQLite database at `legacy` to `new`, verified, leaving `legacy`
/// untouched.
pub fn migrate_database(legacy: &Path, new: &Path) -> io::Result<Migration> {
    if !needed(legacy, new) {
        return Ok(Migration::NotNeeded);
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    let staging = staging_path(new);
    // A leftover from an interrupted earlier attempt is never trusted.
    if staging.exists() {
        fs::remove_file(&staging)?;
    }

    let copied = (|| -> io::Result<()> {
        let source = Connection::open_with_flags(
            legacy,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(sql)?;
        // Another process (the Python CLI, a scan) may be writing: wait for
        // it rather than fail on the first busy lock.
        source
            .busy_timeout(std::time::Duration::from_secs(10))
            .map_err(sql)?;
        let staging_text = staging
            .to_str()
            .ok_or_else(|| other("the new database path is not valid Unicode"))?;
        source
            .execute("VACUUM INTO ?1", [staging_text])
            .map_err(sql)?;
        drop(source);

        let copy =
            Connection::open_with_flags(&staging, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql)?;
        let check: String = copy
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(sql)?;
        if check != "ok" {
            return Err(other(format!(
                "the copied database failed its check: {check}"
            )));
        }
        Ok(())
    })();

    if let Err(error) = copied {
        let _ = fs::remove_file(&staging);
        return Err(error);
    }
    publish(&staging, new, legacy)
}

/// Copy a plain file (the config) from `legacy` to `new`, leaving `legacy`
/// untouched.
pub fn migrate_file(legacy: &Path, new: &Path) -> io::Result<Migration> {
    if !needed(legacy, new) {
        return Ok(Migration::NotNeeded);
    }
    if let Some(parent) = new.parent() {
        fs::create_dir_all(parent)?;
    }
    let staging = staging_path(new);
    if let Err(error) = fs::copy(legacy, &staging).and_then(|_| {
        // Windows' FlushFileBuffers needs a handle opened for writing; a
        // read-only one fails with "Access is denied".
        fs::OpenOptions::new()
            .write(true)
            .open(&staging)?
            .sync_all()
    }) {
        let _ = fs::remove_file(&staging);
        return Err(error);
    }
    publish(&staging, new, legacy)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_db(dir: &Path) -> PathBuf {
        let path = dir.join("sherlock").join("sherlock.db");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA user_version = 7;
             CREATE TABLE usernames (id INTEGER PRIMARY KEY, name TEXT);
             INSERT INTO usernames (name) VALUES ('alice'), ('bob');",
        )
        .unwrap();
        // Left open on purpose by callers that want the WAL to hold data.
        drop(db);
        path
    }

    #[test]
    fn copies_database_and_keeps_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = legacy_db(dir.path());
        let new = dir.path().join("sift-osint").join("sift-osint.db");

        let outcome = migrate_database(&legacy, &new).unwrap();
        assert_eq!(
            outcome,
            Migration::Copied {
                from: legacy.clone(),
                to: new.clone()
            }
        );
        assert!(legacy.is_file(), "the old database must be left in place");
        assert!(!staging_path(&new).exists());

        let copy = Connection::open(&new).unwrap();
        let names: Vec<String> = copy
            .prepare("SELECT name FROM usernames ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(names, ["alice", "bob"]);
        let version: i64 = copy
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 7, "schema version must carry over");
    }

    #[test]
    fn includes_rows_still_in_the_wal() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = legacy_db(dir.path());
        // A writer that has committed but not checkpointed: the row lives
        // only in sherlock.db-wal while this connection stays open.
        let writer = Connection::open(&legacy).unwrap();
        writer
            .execute_batch(
                "PRAGMA wal_autocheckpoint = 0;
                 INSERT INTO usernames (name) VALUES ('carol');",
            )
            .unwrap();
        let new = dir.path().join("sift-osint").join("sift-osint.db");
        migrate_database(&legacy, &new).unwrap();
        drop(writer);

        let count: i64 = Connection::open(&new)
            .unwrap()
            .query_row("SELECT count(*) FROM usernames", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 3);
    }

    #[test]
    fn never_overwrites_an_existing_new_database() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = legacy_db(dir.path());
        let new = dir.path().join("sift-osint.db");
        fs::write(&new, b"already here").unwrap();
        assert_eq!(
            migrate_database(&legacy, &new).unwrap(),
            Migration::NotNeeded
        );
        assert_eq!(fs::read(&new).unwrap(), b"already here");
    }

    #[test]
    fn nothing_to_do_without_an_old_database() {
        let dir = tempfile::tempdir().unwrap();
        let new = dir.path().join("sift-osint.db");
        let legacy = dir.path().join("sherlock.db");
        assert_eq!(
            migrate_database(&legacy, &new).unwrap(),
            Migration::NotNeeded
        );
        assert!(!new.exists());
    }

    #[test]
    fn a_broken_old_database_leaves_the_new_location_empty() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("sherlock.db");
        fs::write(&legacy, b"this is not a database").unwrap();
        let new = dir.path().join("new").join("sift-osint.db");
        assert!(migrate_database(&legacy, &new).is_err());
        assert!(!new.exists());
        assert!(!staging_path(&new).exists());
        assert_eq!(fs::read(&legacy).unwrap(), b"this is not a database");
    }

    #[test]
    fn a_stale_staging_file_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = legacy_db(dir.path());
        let new = dir.path().join("sift-osint").join("sift-osint.db");
        fs::create_dir_all(new.parent().unwrap()).unwrap();
        fs::write(staging_path(&new), b"half a copy").unwrap();
        migrate_database(&legacy, &new).unwrap();
        let count: i64 = Connection::open(&new)
            .unwrap()
            .query_row("SELECT count(*) FROM usernames", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 2);
    }

    #[test]
    fn copies_config_once() {
        let dir = tempfile::tempdir().unwrap();
        let legacy = dir.path().join("sherlock").join("config.toml");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "[ai]\nmodel = \"x\"\n").unwrap();
        let new = dir.path().join("sift-osint").join("config.toml");

        assert!(matches!(
            migrate_file(&legacy, &new).unwrap(),
            Migration::Copied { .. }
        ));
        assert_eq!(fs::read_to_string(&new).unwrap(), "[ai]\nmodel = \"x\"\n");
        assert!(legacy.is_file());

        fs::write(&new, "edited").unwrap();
        assert_eq!(migrate_file(&legacy, &new).unwrap(), Migration::NotNeeded);
        assert_eq!(fs::read_to_string(&new).unwrap(), "edited");
    }
}
