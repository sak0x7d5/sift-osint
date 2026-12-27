//! The one error type for the database half of this crate.
//!
//! The variants follow the exceptions the Python `SiftDB` raises, because the
//! bridge has to raise those same exceptions: a SQLite failure becomes the
//! `sqlite3` exception class Python's own driver would have chosen, a broken
//! invariant (no id came back) becomes `RuntimeError`, and so on. Keeping that
//! split here means the bridge maps variants, not message strings.

/// SQLite primary result codes, as in `sqlite3.h`. Only the ones the mapping
/// below needs to name.
pub mod codes {
    pub const ERROR: i32 = 1;
    pub const INTERNAL: i32 = 2;
    pub const PERM: i32 = 3;
    pub const ABORT: i32 = 4;
    pub const BUSY: i32 = 5;
    pub const LOCKED: i32 = 6;
    pub const NOMEM: i32 = 7;
    pub const READONLY: i32 = 8;
    pub const INTERRUPT: i32 = 9;
    pub const IOERR: i32 = 10;
    pub const CORRUPT: i32 = 11;
    pub const NOTFOUND: i32 = 12;
    pub const FULL: i32 = 13;
    pub const CANTOPEN: i32 = 14;
    pub const PROTOCOL: i32 = 15;
    pub const EMPTY: i32 = 16;
    pub const SCHEMA: i32 = 17;
    pub const TOOBIG: i32 = 18;
    pub const CONSTRAINT: i32 = 19;
    pub const MISMATCH: i32 = 20;
    pub const MISUSE: i32 = 21;
    pub const RANGE: i32 = 25;
}

/// Which `sqlite3` exception class Python's driver raises for a result code.
///
/// Mirrors `_pysqlite_seterror` in CPython's `Modules/_sqlite/util.c`, so code
/// that catches `sqlite3.OperationalError` -- the WAL and DDL retry loops, the
/// "duplicate column name" tolerance -- behaves the same on both sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqliteErrorClass {
    Operational,
    Integrity,
    Internal,
    Memory,
    Data,
    Interface,
    Database,
}

impl SqliteErrorClass {
    pub fn for_code(extended_code: i32) -> Self {
        use codes::*;
        match extended_code & 0xff {
            INTERNAL | NOTFOUND => Self::Internal,
            NOMEM => Self::Memory,
            ERROR | PERM | ABORT | BUSY | LOCKED | READONLY | INTERRUPT | IOERR | FULL
            | CANTOPEN | PROTOCOL | EMPTY | SCHEMA => Self::Operational,
            CORRUPT => Self::Database,
            TOOBIG => Self::Data,
            CONSTRAINT | MISMATCH => Self::Integrity,
            MISUSE | RANGE => Self::Interface,
            _ => Self::Database,
        }
    }

    /// The Python class name inside the `sqlite3` module.
    pub fn python_name(self) -> &'static str {
        match self {
            Self::Operational => "OperationalError",
            Self::Integrity => "IntegrityError",
            Self::Internal => "InternalError",
            Self::Memory => "MemoryError",
            Self::Data => "DataError",
            Self::Interface => "InterfaceError",
            Self::Database => "DatabaseError",
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// SQLite itself refused. `message` is `sqlite3_errmsg`, which is what
    /// Python's driver puts in the exception, and what the retry loops match.
    #[error("{message}")]
    Sqlite { extended_code: i32, message: String },
    /// Misuse of the API rather than a database failure: wrong number of
    /// bindings, more than one statement. Python raises `ProgrammingError`.
    #[error("{0}")]
    Programming(String),
    /// A TEXT value that is not valid UTF-8. Python's driver raises
    /// `OperationalError("Could not decode to UTF-8 column '<name>' with text
    /// '<text>'")` when it fetches the row, with no SQLite result code.
    #[error("{0}")]
    Decode(String),
    /// An invariant the Python version raises `RuntimeError` for.
    #[error("{0}")]
    Runtime(String),
    /// `PRAGMA user_version` is above [`crate::db::SCHEMA_VERSION`]. Python's
    /// `NewerDatabaseError`, with the same sentence.
    #[error(
        "This database was written by a newer version of sift-osint. \
         Update sift-osint to open it."
    )]
    NewerDatabase { found: i64 },
    /// The connection was closed, or never opened.
    #[error("no active connection")]
    Closed,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl StoreError {
    pub fn class(&self) -> Option<SqliteErrorClass> {
        match self {
            Self::Sqlite { extended_code, .. } => Some(SqliteErrorClass::for_code(*extended_code)),
            Self::Decode(_) => Some(SqliteErrorClass::Operational),
            _ => None,
        }
    }

    pub fn is_operational(&self) -> bool {
        self.class() == Some(SqliteErrorClass::Operational)
    }
}

impl From<rusqlite::Error> for StoreError {
    fn from(error: rusqlite::Error) -> Self {
        match error {
            rusqlite::Error::SqliteFailure(failure, message) => Self::Sqlite {
                extended_code: failure.extended_code,
                message: message.unwrap_or_else(|| failure.to_string()),
            },
            rusqlite::Error::InvalidParameterCount(supplied, uses) => Self::Programming(format!(
                "Incorrect number of bindings supplied. The current statement uses {uses}, \
                 and there are {supplied} supplied."
            )),
            rusqlite::Error::MultipleStatement => {
                Self::Programming("You can only execute one statement at a time.".to_owned())
            }
            other => Self::Programming(other.to_string()),
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// Why [`crate::db::SiftDb::open_read_only`] refused. Its own type rather than
/// new [`StoreError`] variants: `StoreError` maps one-to-one onto the Python
/// exceptions the bridge raises, and neither of these has a Python
/// counterpart -- `SiftDB` always creates and migrates.
#[derive(Debug, thiserror::Error)]
pub enum ReadOnlyOpenError {
    /// Nothing at the path. A read-only open never creates the file.
    #[error("No database at {}", .0.display())]
    Missing(std::path::PathBuf),
    /// The file is a database, but older than the read queries: the columns
    /// (or tables) named are absent. A read-only open never migrates, so
    /// this is reported instead of failing mid-query with raw SQL text.
    #[error(
        "The database at {} was written by an older version and lacks {}. \
         Open it once with sift-osint to update it.",
        .path.display(),
        .missing.join(", ")
    )]
    SchemaOutdated {
        path: std::path::PathBuf,
        missing: Vec<String>,
    },
    #[error(transparent)]
    Store(#[from] StoreError),
}
