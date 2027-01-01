//! The SQLite results database (`database.py`'s `SiftDB`).
//!
//! Two layers, because two callers need different things:
//!
//! - [`Store`] is one connection plus every operation `SiftDB` performs, each
//!   written to leave the transaction OPEN. Writes begin a transaction exactly
//!   where Python's `sqlite3` would begin one implicitly -- immediately before
//!   the first INSERT/UPDATE/DELETE, never before a leading SELECT -- and the
//!   caller commits or rolls back. That is what lets the Python bridge keep
//!   `SiftDB`'s own commit/rollback structure (cancellation rolls back, a
//!   patched `commit` is honoured) while the SQL itself runs here.
//! - [`SiftDb`] is the native API for the Rust CLI: the same operations, each
//!   committed on success and rolled back on failure.
//!
//! The file this writes must be the file Python writes and vice versa: same
//! DDL text (SQLite stores it verbatim, and `ALTER TABLE ... ADD COLUMN` edits
//! that text in place, so the order of the column additions is part of the
//! format), same PRAGMAs, same upsert rules, same timestamps (SQLite's own
//! `CURRENT_TIMESTAMP`, `YYYY-MM-DD HH:MM:SS` UTC), same NULL-vs-empty choices.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OpenFlags, params_from_iter};

use crate::error::{ReadOnlyOpenError, Result, StoreError};
use crate::pyfmt::{optional_str, str_repr, value_str};

pub const MEMORY_DATABASE: &str = ":memory:";

/// `str(QueryStatus.CLAIMED)`.
// TODO(port): unify with sift-core's QueryStatus once both sides settle.
pub const CLAIMED: &str = "Claimed";

/// The version of the database format, kept in the file's own `user_version`.
/// Must equal `SCHEMA_VERSION` in `sift_osint/database.py`.
///
/// 0 is a file from before the number existed. It has the same tables, but
/// those builds left the text of deleted rows in the file, so the next open for
/// writing rewrites it once without them and then stamps it.
///
/// Raise it only for a change that an older build would get wrong, such as a
/// column whose meaning changes: from then on, older builds refuse the file. A
/// new table or column that older builds can ignore does not need it. A change
/// that does need it must also copy the file before touching it, because there
/// is no way back.
pub const SCHEMA_VERSION: i64 = 1;

/// Same budget as `_LOCK_RETRY_ATTEMPTS` / `_LOCK_RETRY_BASE_SECONDS`, sized
/// for Windows, where NTFS locking makes the losers of a creation race wait
/// longest.
const LOCK_RETRY_ATTEMPTS: u32 = 8;
const LOCK_RETRY_BASE: Duration = Duration::from_millis(30);

// The DDL is byte-for-byte the Python text, indentation included: SQLite keeps
// it in sqlite_master, and `tests/golden/sample.schema.sql` holds the result.
const CREATE_USERNAMES: &str = r#"CREATE TABLE IF NOT EXISTS usernames (
                id INTEGER PRIMARY KEY,
                username TEXT UNIQUE NOT NULL,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP,
                last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP
            )"#;

const CREATE_RESULTS: &str = r#"CREATE TABLE IF NOT EXISTS results (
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
                scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                FOREIGN KEY (username_id) REFERENCES usernames(id),
                UNIQUE(username_id, site_name)
            )"#;

// People: named groups of usernames that one human is believed to use. The
// operations are in `people.rs`.
const CREATE_PEOPLE: &str = r#"CREATE TABLE IF NOT EXISTS people (
                id INTEGER PRIMARY KEY,
                name TEXT UNIQUE NOT NULL,
                created_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                profile_summary TEXT,
                profile_summary_input_hash TEXT,
                profile_summary_updated_at TIMESTAMP
            )"#;

const CREATE_PERSON_USERNAMES: &str = r#"CREATE TABLE IF NOT EXISTS person_usernames (
                person_id INTEGER NOT NULL,
                username_id INTEGER NOT NULL UNIQUE,
                linked_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
                PRIMARY KEY (person_id, username_id),
                FOREIGN KEY (person_id) REFERENCES people(id) ON DELETE CASCADE,
                FOREIGN KEY (username_id) REFERENCES usernames(id) ON DELETE CASCADE
            )"#;

const CREATE_SITE_CALIBRATION: &str = r#"CREATE TABLE IF NOT EXISTS site_calibration (
                site_name TEXT PRIMARY KEY,
                tier TEXT NOT NULL,
                reason TEXT,
                detail TEXT,
                known_user TEXT,
                calibrated_at TIMESTAMP NOT NULL,
                manifest_fingerprint TEXT NOT NULL
            )"#;

/// The columns `_ensure_column` adds on connect, IN ORDER. Each addition is
/// spliced into the stored CREATE text, so reordering this list changes the
/// schema text of every database created afterwards.
pub const ENSURED_COLUMNS: &[(&str, &str, &str)] = &[
    ("usernames", "profile_summary_input_hash", "TEXT"),
    ("usernames", "profile_summary_updated_at", "TIMESTAMP"),
    ("results", "ai_extraction_contract_hash", "TEXT"),
    ("results", "ai_extraction_model", "TEXT"),
    ("results", "ai_extraction_reasoning", "TEXT"),
    ("results", "confidence", "TEXT"),
    ("results", "transport", "TEXT"),
];

/// The columns of the original CREATE text that the read queries name, per
/// table. [`SiftDb::open_read_only`] requires these plus every
/// [`ENSURED_COLUMNS`] entry for the table. `site_calibration` is not listed:
/// it is created after the ensured columns, read by nothing a viewer needs to
/// open a record, and requiring it would refuse a file that is otherwise fine.
const READ_COLUMNS: &[(&str, &[&str])] = &[
    ("usernames", &["id", "username", "profile_summary"]),
    (
        "results",
        &[
            "id",
            "username_id",
            "site_name",
            "site_url",
            "status",
            "status_code",
            "query_time_ms",
            "error_context",
            "response_text",
            "ai_extraction",
            "scanned_at",
        ],
    ),
];

const SAVE_RESULT_UPSERT: &str = r#"
    INSERT INTO results (
        username_id,
        site_name,
        site_url,
        status,
        status_code,
        query_time_ms,
        error_context,
        response_text,
        ai_extraction,
        ai_extraction_contract_hash,
        confidence,
        transport
    )
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
    ON CONFLICT(username_id, site_name) DO UPDATE SET
        site_url = excluded.site_url,
        status = excluded.status,
        status_code = excluded.status_code,
        query_time_ms = excluded.query_time_ms,
        error_context = excluded.error_context,
        response_text = excluded.response_text,
        confidence = excluded.confidence,
        transport = excluded.transport,
        ai_extraction = CASE
            WHEN excluded.ai_extraction IS NOT NULL
                THEN excluded.ai_extraction
            WHEN ?
                THEN NULL
            WHEN excluded.status IS NOT results.status
                OR excluded.response_text IS NOT results.response_text
                THEN NULL
            ELSE results.ai_extraction
        END,
        ai_extraction_contract_hash = CASE
            WHEN excluded.ai_extraction IS NOT NULL
                THEN excluded.ai_extraction_contract_hash
            WHEN ?
                THEN NULL
            WHEN excluded.status IS NOT results.status
                OR excluded.response_text IS NOT results.response_text
                THEN NULL
            ELSE results.ai_extraction_contract_hash
        END,
        ai_extraction_model = CASE
            WHEN excluded.ai_extraction IS NOT NULL
                THEN NULL
            WHEN ?
                THEN NULL
            WHEN excluded.status IS NOT results.status
                OR excluded.response_text IS NOT results.response_text
                THEN NULL
            ELSE results.ai_extraction_model
        END,
        ai_extraction_reasoning = CASE
            WHEN excluded.ai_extraction IS NOT NULL
                THEN NULL
            WHEN ?
                THEN NULL
            WHEN excluded.status IS NOT results.status
                OR excluded.response_text IS NOT results.response_text
                THEN NULL
            ELSE results.ai_extraction_reasoning
        END,
        scanned_at = CURRENT_TIMESTAMP
        RETURNING id, ai_extraction
"#;

/// One row with its column names, for the queries `SiftDB` returns as
/// `dict(row)`: the values keep their SQLite storage class, as Python's do.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub columns: Vec<String>,
    pub values: Vec<Value>,
}

impl Row {
    pub fn get(&self, column: &str) -> Option<&Value> {
        self.columns
            .iter()
            .position(|name| name.eq_ignore_ascii_case(column))
            .and_then(|index| self.values.get(index))
    }
}

/// What `cursor.execute` yields, for the raw-SQL path tests and tools use.
#[derive(Debug, Clone, PartialEq)]
pub struct RawResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Value>>,
    /// `sqlite3`'s rowcount: changes for INSERT/UPDATE/DELETE/REPLACE, else -1.
    pub rowcount: i64,
    pub lastrowid: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiExtractionJob {
    pub site_id: i64,
    pub username: String,
    pub site_name: String,
    pub response_text: String,
    pub site_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiProfileEvidenceRecord {
    pub site_id: i64,
    pub site_name: String,
    pub site_url: Option<String>,
    pub scanned_at: Option<String>,
    pub ai_extraction: Option<String>,
    pub ai_extraction_contract_hash: Option<String>,
    /// Whose page it is. Set only when the evidence belongs to a person, whose
    /// profile spans several usernames (`get_person_profile_evidence`).
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteExtractionRecord {
    pub site_id: i64,
    pub site_name: String,
    pub site_url: Option<String>,
    pub scanned_at: Option<String>,
    pub ai_extraction: Option<String>,
    pub ai_extraction_contract_hash: Option<String>,
    pub ai_extraction_model: Option<String>,
    pub ai_extraction_reasoning: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSummaryCache {
    pub profile_summary: Option<String>,
    pub input_hash: Option<String>,
    pub updated_at: Option<String>,
}

/// `last_scanned_at` is returned raw, as Python returns it without `str()`.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredUsernameOverview {
    pub total_sites: i64,
    pub claimed_sites: i64,
    pub last_scanned_at: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StoredUsernameListing {
    pub username: Value,
    pub total_sites: i64,
    pub claimed_sites: i64,
    pub last_scanned_at: Value,
    pub has_profile: bool,
}

/// One (username, stored status) group of results, for the desktop app's case
/// list. Raw values, as every other read here returns them.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredStatusCount {
    pub username: Value,
    pub status: Value,
    pub count: i64,
    /// Rows of this group whose transport is exactly "http".
    pub http_count: i64,
}

/// A username's stored Pass 2 profile, raw.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredProfileSummary {
    pub username: Value,
    pub profile_summary: Option<String>,
    pub updated_at: Option<String>,
}

/// `save_result`'s arguments. Every one is bound exactly as given, as Python's
/// driver binds whatever object it is handed -- `Value` rather than typed
/// fields, so the two sides cannot disagree about a value one of them coerced.
#[derive(Debug, Clone)]
pub struct SaveResult {
    pub username: Value,
    pub site_name: Value,
    pub site_url: Value,
    pub status: Value,
    pub status_code: Value,
    pub query_time_ms: Value,
    pub error_context: Value,
    pub response_text: Value,
    pub ai_extraction: Value,
    pub ai_extraction_contract_hash: Value,
    pub force_ai_extraction: Value,
    pub confidence: Value,
    pub transport: Value,
}

impl SaveResult {
    /// A result with Python's defaults: status "UNKNOWN", everything else None.
    pub fn new(username: &str, site_name: &str) -> Self {
        Self {
            username: Value::Text(username.to_owned()),
            site_name: Value::Text(site_name.to_owned()),
            site_url: Value::Null,
            status: Value::Text("UNKNOWN".to_owned()),
            status_code: Value::Null,
            query_time_ms: Value::Null,
            error_context: Value::Null,
            response_text: Value::Null,
            ai_extraction: Value::Null,
            ai_extraction_contract_hash: Value::Null,
            force_ai_extraction: Value::Integer(0),
            confidence: Value::Null,
            transport: Value::Null,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Calibration {
    pub site_name: Value,
    pub tier: Value,
    pub manifest_fingerprint: Value,
    pub calibrated_at: Value,
    pub reason: Value,
    pub detail: Value,
    pub known_user: Value,
}

/// A column value from a row. Invalid UTF-8 in TEXT is an error, exactly as
/// Python's driver makes it -- same class, same message -- so callers that
/// already handle that failure keep handling it the same way on both sides.
fn owned_value(value: ValueRef<'_>, column: &str) -> Result<Value> {
    Ok(match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(number) => Value::Integer(number),
        ValueRef::Real(number) => Value::Real(number),
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => Value::Text(text.to_owned()),
            Err(_) => return Err(StoreError::Decode(decode_error_message(column, bytes))),
        },
        ValueRef::Blob(bytes) => Value::Blob(bytes.to_vec()),
    })
}

/// CPython's `"Could not decode to UTF-8 column '%s' with text '%s'"`: the
/// text goes through `PyUnicode_FromFormat`'s `%s`, which stops at the first
/// NUL and decodes with the 'replace' handler.
fn decode_error_message(column: &str, bytes: &[u8]) -> String {
    let until_nul = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    format!(
        "Could not decode to UTF-8 column '{column}' with text '{}'",
        String::from_utf8_lossy(until_nul)
    )
}

/// Python's `int(value)` for the id and count columns.
pub(crate) fn value_int(value: &Value) -> Result<i64> {
    match value {
        Value::Integer(number) => Ok(*number),
        Value::Real(number) if number.is_finite() => Ok(number.trunc() as i64),
        Value::Text(text) => text.trim().parse().map_err(|_| {
            StoreError::Runtime(format!("invalid literal for int(): {}", str_repr(text)))
        }),
        other => Err(StoreError::Runtime(format!(
            "int() cannot convert {other:?}"
        ))),
    }
}

/// Python's `int(value or 0)`.
pub(crate) fn value_int_or_zero(value: &Value) -> Result<i64> {
    if py_truthy(value) {
        value_int(value)
    } else {
        Ok(0)
    }
}

/// Python truthiness of a bound or returned value.
pub fn py_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Integer(number) => *number != 0,
        Value::Real(number) => *number != 0.0,
        Value::Text(text) => !text.is_empty(),
        Value::Blob(bytes) => !bytes.is_empty(),
    }
}

/// Python `==` between two column/parameter values.
fn py_eq(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Null, Value::Null) => true,
        (Value::Integer(a), Value::Integer(b)) => a == b,
        (Value::Integer(a), Value::Real(b)) | (Value::Real(b), Value::Integer(a)) => {
            (*a as f64) == *b
        }
        (Value::Real(a), Value::Real(b)) => a == b,
        (Value::Text(a), Value::Text(b)) => a == b,
        (Value::Blob(a), Value::Blob(b)) => a == b,
        _ => false,
    }
}

/// Whether Python's `sqlite3` would open a transaction before this statement:
/// the first keyword after whitespace and comments is INSERT, UPDATE, DELETE
/// or REPLACE (CPython 3.13, `Modules/_sqlite/statement.c`).
pub fn is_dml(sql: &str) -> bool {
    let mut rest = sql;
    loop {
        let trimmed = rest.trim_start_matches([' ', '\t', '\u{c}', '\n', '\r']);
        if let Some(comment) = trimmed.strip_prefix("--") {
            rest = comment.split_once('\n').map_or("", |(_, after)| after);
        } else if let Some(comment) = trimmed.strip_prefix("/*") {
            rest = comment.split_once("*/").map_or("", |(_, after)| after);
        } else {
            rest = trimmed;
            break;
        }
    }
    // `get`, not slicing: SQL may start with a multi-byte character.
    let starts = |keyword: &str| {
        rest.get(..keyword.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(keyword))
    };
    starts("insert") || starts("update") || starts("delete") || starts("replace")
}

/// One open connection and every operation `SiftDB` performs on it.
///
/// Operations do not commit; see the module comment.
pub struct Store {
    connection: Connection,
}

impl Store {
    /// Open (or create) the file, with nothing configured yet. `:memory:` is a
    /// private in-memory database, as with Python's driver. URI filenames are
    /// NOT interpreted, matching `sqlite3.connect` without `uri=True`.
    pub fn open(path: &str) -> Result<Self> {
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_CREATE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags)?;
        // sqlite3.connect's default timeout=5.0 sets this on every connection.
        connection.busy_timeout(Duration::from_secs(5))?;
        Ok(Self { connection })
    }

    /// The connection, for callers that need SQLite directly (tests, tools).
    pub fn connection(&self) -> &Connection {
        &self.connection
    }

    pub fn close(self) -> Result<()> {
        self.connection.close().map_err(|(_, error)| error.into())
    }

    /// Python's implicit `BEGIN` before the first data-modifying statement.
    fn begin_implicit(&self) -> Result<()> {
        if self.connection.is_autocommit() {
            self.connection.execute_batch("BEGIN ")?;
        }
        Ok(())
    }

    /// `connection.commit()`: a no-op outside a transaction, as in Python.
    pub fn commit(&self) -> Result<()> {
        if !self.connection.is_autocommit() {
            self.connection.execute_batch("COMMIT")?;
        }
        Ok(())
    }

    /// `connection.rollback()`: a no-op outside a transaction, as in Python.
    pub fn rollback(&self) -> Result<()> {
        if !self.connection.is_autocommit() {
            self.connection.execute_batch("ROLLBACK")?;
        }
        Ok(())
    }

    /// The statement's parameters in binding order: `Some(":name")` (with its
    /// prefix, as SQLite reports it) for named ones, `None` for `?`. Preparing
    /// first is also Python's order: a syntax error wins over a binding error.
    pub fn parameter_names(&self, sql: &str) -> Result<Vec<Option<String>>> {
        let statement = self.connection.prepare(sql)?;
        Ok((1..=statement.parameter_count())
            .map(|index| statement.parameter_name(index).map(str::to_owned))
            .collect())
    }

    /// `cursor.execute(sql, params)` with Python's transaction rules.
    pub fn execute_raw(&self, sql: &str, params: &[Value]) -> Result<RawResult> {
        let dml = is_dml(sql);
        if dml {
            self.begin_implicit()?;
        }
        let mut statement = self.connection.prepare(sql)?;
        let columns: Vec<String> = statement
            .column_names()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let width = columns.len();
        let mut rows = Vec::new();
        {
            let mut cursor = statement.query(params_from_iter(params.iter()))?;
            while let Some(row) = cursor.next()? {
                let mut values = Vec::with_capacity(width);
                for (index, column) in columns.iter().enumerate() {
                    values.push(owned_value(row.get_ref(index)?, column)?);
                }
                rows.push(values);
            }
        }
        drop(statement);
        let rowcount = if dml {
            self.connection.changes() as i64
        } else {
            -1
        };
        Ok(RawResult {
            columns,
            rows,
            rowcount,
            lastrowid: self.connection.last_insert_rowid(),
        })
    }

    pub(crate) fn query(&self, sql: &str, params: &[Value]) -> Result<Vec<Row>> {
        let result = self.execute_raw(sql, params)?;
        Ok(result
            .rows
            .into_iter()
            .map(|values| Row {
                columns: result.columns.clone(),
                values,
            })
            .collect())
    }

    pub(crate) fn query_one(&self, sql: &str, params: &[Value]) -> Result<Option<Row>> {
        Ok(self.query(sql, params)?.into_iter().next())
    }

    pub(crate) fn column(row: &Row, name: &str) -> Value {
        row.get(name).cloned().unwrap_or(Value::Null)
    }

    // ------------------------------------------------------------------
    // Connecting
    // ------------------------------------------------------------------

    /// The PRAGMAs `SiftDB.connect` sets, in its order: foreign keys, secure
    /// delete, a 5 s busy timeout, then WAL (tolerating a concurrent opener).
    ///
    /// Without secure delete SQLite only marks deleted rows as free space, and
    /// a deleted person's pages stay readable in the file. It covers replaced
    /// rows too, so what an earlier scan stored goes when a new one replaces it.
    pub fn configure(&self) -> Result<()> {
        self.execute_raw("PRAGMA foreign_keys = ON", &[])?;
        self.execute_raw("PRAGMA secure_delete = ON", &[])?;
        self.execute_raw("PRAGMA busy_timeout = 5000", &[])?;
        self.enable_wal()
    }

    /// `_enable_wal`: retry the switch on an OperationalError unless someone
    /// else already made the file WAL. Ending up without WAL is not an error.
    fn enable_wal(&self) -> Result<()> {
        for attempt in 0..LOCK_RETRY_ATTEMPTS {
            match self.execute_raw("PRAGMA journal_mode = WAL", &[]) {
                Ok(_) => return Ok(()),
                Err(error) if error.is_operational() => {
                    let mode = self.execute_raw("PRAGMA journal_mode", &[])?;
                    let is_wal = mode
                        .rows
                        .first()
                        .and_then(|row| row.first())
                        .is_some_and(|value| value_str(value).to_lowercase() == "wal");
                    if is_wal {
                        return Ok(());
                    }
                    std::thread::sleep(LOCK_RETRY_BASE * (attempt + 1));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// `BEGIN IMMEDIATE`, retried while another connection holds the write
    /// lock: the transaction holds that lock from its first statement, so
    /// nothing another writer does can land between this one's reads and its
    /// writes.
    pub(crate) fn begin_immediate(&self) -> Result<()> {
        for attempt in 0..LOCK_RETRY_ATTEMPTS {
            match self.connection.execute_batch("BEGIN IMMEDIATE") {
                Ok(()) => break,
                Err(error) => {
                    let error = StoreError::from(error);
                    if !error.is_operational() || attempt == LOCK_RETRY_ATTEMPTS - 1 {
                        return Err(error);
                    }
                    std::thread::sleep(LOCK_RETRY_BASE * (attempt + 1));
                }
            }
        }
        Ok(())
    }

    /// `PRAGMA user_version`, refused when a newer build wrote the file.
    fn schema_version(&self) -> Result<i64> {
        let found = match self.query_one("PRAGMA user_version", &[])? {
            Some(row) => value_int(&Self::column(&row, "user_version"))?,
            None => 0,
        };
        if found > SCHEMA_VERSION {
            return Err(StoreError::NewerDatabase { found });
        }
        Ok(found)
    }

    /// Rewrite a file from before [`SCHEMA_VERSION`] without the text that its
    /// deleted and replaced rows left behind. `secure_delete` only covers what
    /// goes from now on.
    ///
    /// False when that was not possible, because another program is writing or
    /// the disk has no room for the copy SQLite makes. The rows themselves are
    /// fine, so the open goes on, and the file stays unstamped so that the next
    /// one tries again.
    fn erase_leftovers(&self) -> Result<bool> {
        if self.schema_version()? > 0 {
            return Ok(true);
        }
        let new = self
            .query_one("SELECT 1 FROM sqlite_master LIMIT 1", &[])?
            .is_none();
        Ok(new || self.execute_raw("VACUUM", &[]).is_ok())
    }

    /// `_initialize_tables` up to, not including, its commit.
    pub fn initialize_tables(&self) -> Result<()> {
        let rewritten = self.erase_leftovers()?;
        self.begin_immediate()?;
        // Under the write lock, so no other build can raise it in between.
        let found = self.schema_version()?;

        self.execute_raw(CREATE_USERNAMES, &[])?;
        self.execute_raw(CREATE_RESULTS, &[])?;
        self.execute_raw(CREATE_PEOPLE, &[])?;
        self.execute_raw(CREATE_PERSON_USERNAMES, &[])?;
        for (table, column, definition) in ENSURED_COLUMNS {
            self.ensure_column(table, column, definition)?;
        }
        self.execute_raw(CREATE_SITE_CALIBRATION, &[])?;
        if found < SCHEMA_VERSION && rewritten {
            self.execute_raw(&format!("PRAGMA user_version = {SCHEMA_VERSION}"), &[])?;
        }
        Ok(())
    }

    /// `_ensure_column`: add the column unless present; losing the race to a
    /// concurrent opener ("duplicate column name") counts as success.
    pub fn ensure_column(&self, table: &str, column: &str, definition: &str) -> Result<()> {
        let info = self.query(&format!("PRAGMA table_info({table})"), &[])?;
        let present = info
            .iter()
            .any(|row| matches!(row.get("name"), Some(Value::Text(name)) if name == column));
        if present {
            return Ok(());
        }
        match self.execute_raw(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
            &[],
        ) {
            Ok(_) => Ok(()),
            Err(error)
                if error.is_operational()
                    && error
                        .to_string()
                        .to_lowercase()
                        .contains("duplicate column name") =>
            {
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    // ------------------------------------------------------------------
    // Writes (transaction left open)
    // ------------------------------------------------------------------

    pub fn clear_tables(&self) -> Result<()> {
        self.execute_raw("DELETE FROM person_usernames", &[])?;
        self.execute_raw("DELETE FROM people", &[])?;
        self.execute_raw("DELETE FROM results", &[])?;
        self.execute_raw("DELETE FROM usernames", &[])?;
        Ok(())
    }

    fn ensure_username_id(&self, username: &Value) -> Result<i64> {
        self.execute_raw(
            "INSERT OR IGNORE INTO usernames (username) VALUES (?)",
            std::slice::from_ref(username),
        )?;
        let row = self.query_one(
            "SELECT id FROM usernames WHERE username = ?",
            std::slice::from_ref(username),
        )?;
        match row {
            Some(row) => value_int(&Self::column(&row, "id")),
            None => Err(StoreError::Runtime(format!(
                "Failed to get username id for {}",
                display_repr(username)
            ))),
        }
    }

    pub fn get_or_create_username_id(&self, username: &Value) -> Result<i64> {
        self.ensure_username_id(username)
    }

    pub fn save_result(&self, result: &SaveResult) -> Result<i64> {
        let username_id = self.ensure_username_id(&result.username)?;
        let contract_hash = if matches!(result.ai_extraction, Value::Null) {
            Value::Null
        } else {
            result.ai_extraction_contract_hash.clone()
        };
        let force = &result.force_ai_extraction;
        let params = [
            Value::Integer(username_id),
            result.site_name.clone(),
            result.site_url.clone(),
            result.status.clone(),
            result.status_code.clone(),
            result.query_time_ms.clone(),
            result.error_context.clone(),
            result.response_text.clone(),
            result.ai_extraction.clone(),
            contract_hash,
            result.confidence.clone(),
            result.transport.clone(),
            force.clone(),
            force.clone(),
            force.clone(),
            force.clone(),
        ];
        let Some(row) = self.query_one(SAVE_RESULT_UPSERT, &params)? else {
            return Err(StoreError::Runtime(format!(
                "Failed to get site id for {}",
                display_repr(&result.site_name)
            )));
        };
        let result_id = value_int(&Self::column(&row, "id"))?;
        let stored_is_null = matches!(Self::column(&row, "ai_extraction"), Value::Null);
        if stored_is_null || !matches!(result.ai_extraction, Value::Null) {
            self.invalidate_profile_summary(username_id)?;
        }
        Ok(result_id)
    }

    /// `_invalidate_profile_summary`: the username's profile, AND the profile of
    /// the person it belongs to (if any), since both were built from the same
    /// extractions. A write that touches an extraction invalidates every
    /// profile built from it -- a store rule, not something callers remember.
    pub(crate) fn invalidate_profile_summary(&self, username_id: i64) -> Result<()> {
        self.execute_raw(
            "UPDATE usernames SET profile_summary_input_hash = NULL WHERE id = ?",
            &[Value::Integer(username_id)],
        )?;
        self.execute_raw(
            r#"
            UPDATE people
            SET profile_summary_input_hash = NULL
            WHERE id = (
                SELECT person_id FROM person_usernames WHERE username_id = ?
            )
            "#,
            &[Value::Integer(username_id)],
        )?;
        Ok(())
    }

    /// `get_ai_extraction_job`: the job, clearing a stale extraction first.
    pub fn get_ai_extraction_job(
        &self,
        site_id: &Value,
        contract_hash: &Value,
    ) -> Result<Option<AiExtractionJob>> {
        let row = self.query_one(
            r#"
            SELECT
                r.id,
                r.username_id,
                u.username,
                r.site_name,
                r.site_url,
                r.response_text,
                r.ai_extraction_contract_hash
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE r.id = ?
                AND (
                    r.ai_extraction IS NULL
                    OR r.ai_extraction_contract_hash IS NOT ?
                )
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            "#,
            &[
                site_id.clone(),
                contract_hash.clone(),
                Value::Text(CLAIMED.to_owned()),
            ],
        )?;
        let Some(row) = row else {
            return Ok(None);
        };

        if !py_eq(
            &Self::column(&row, "ai_extraction_contract_hash"),
            contract_hash,
        ) {
            self.execute_raw(
                r#"
                UPDATE results
                SET
                    ai_extraction = NULL,
                    ai_extraction_contract_hash = NULL,
                    ai_extraction_model = NULL,
                    ai_extraction_reasoning = NULL
                WHERE id = ?
                "#,
                std::slice::from_ref(site_id),
            )?;
            self.invalidate_profile_summary(value_int(&Self::column(&row, "username_id"))?)?;
        }

        Ok(Some(AiExtractionJob {
            site_id: value_int(&Self::column(&row, "id"))?,
            username: value_str(&Self::column(&row, "username")),
            site_name: value_str(&Self::column(&row, "site_name")),
            response_text: value_str(&Self::column(&row, "response_text")),
            site_url: optional_str(&Self::column(&row, "site_url")),
        }))
    }

    pub fn update_result_ai_extraction(
        &self,
        site_id: &Value,
        ai_extraction: &Value,
        contract_hash: &Value,
        model_key: &Value,
        reasoning: &Value,
    ) -> Result<()> {
        // `reasoning or None`: an empty answer is stored as "not recorded".
        let reasoning = if py_truthy(reasoning) {
            reasoning.clone()
        } else {
            Value::Null
        };
        let updated = self.execute_raw(
            r#"
            UPDATE results
            SET
                ai_extraction = ?,
                ai_extraction_contract_hash = ?,
                ai_extraction_model = ?,
                ai_extraction_reasoning = ?
            WHERE id = ?
            "#,
            &[
                ai_extraction.clone(),
                contract_hash.clone(),
                model_key.clone(),
                reasoning,
                site_id.clone(),
            ],
        )?;
        if updated.rowcount == 0 {
            return Err(StoreError::Runtime(format!(
                "Failed to update AI extraction for site id {}",
                display_repr(site_id)
            )));
        }
        if let Some(owner) = self.query_one(
            "SELECT username_id FROM results WHERE id = ?",
            std::slice::from_ref(site_id),
        )? {
            self.invalidate_profile_summary(value_int(&Self::column(&owner, "username_id"))?)?;
        }
        Ok(())
    }

    pub fn update_username_profile_summary(
        &self,
        username: &Value,
        profile_summary: &Value,
        input_hash: &Value,
    ) -> Result<()> {
        self.execute_raw(
            r#"
            INSERT INTO usernames (
                username,
                profile_summary,
                profile_summary_input_hash,
                profile_summary_updated_at
            )
            VALUES (?, ?, ?, CURRENT_TIMESTAMP)
            ON CONFLICT(username) DO UPDATE SET
                profile_summary = excluded.profile_summary,
                profile_summary_input_hash = excluded.profile_summary_input_hash,
                profile_summary_updated_at = CURRENT_TIMESTAMP
            "#,
            &[
                username.clone(),
                profile_summary.clone(),
                input_hash.clone(),
            ],
        )?;
        Ok(())
    }

    pub fn invalidate_username_profile_summary(&self, username: &Value) -> Result<()> {
        self.execute_raw(
            "UPDATE usernames SET profile_summary_input_hash = NULL WHERE username = ?",
            std::slice::from_ref(username),
        )?;
        Ok(())
    }

    /// `delete_username`: both tables, returning the RESULT rows removed.
    pub fn delete_username(&self, username: &Value) -> Result<i64> {
        let Some(row) = self.query_one(
            "SELECT id FROM usernames WHERE username = ?",
            std::slice::from_ref(username),
        )?
        else {
            return Ok(0);
        };
        let username_id = Value::Integer(value_int(&Self::column(&row, "id"))?);
        let counted = self.query_one(
            "SELECT COUNT(*) AS n FROM results WHERE username_id = ?",
            std::slice::from_ref(&username_id),
        )?;
        let removed = match counted {
            Some(row) => value_int(&Self::column(&row, "n"))?,
            None => 0,
        };
        // The person loses this username's evidence, so its profile is stale;
        // then the link goes, so a person never points at a deleted username.
        self.invalidate_profile_summary(value_int(&username_id)?)?;
        self.execute_raw(
            "DELETE FROM person_usernames WHERE username_id = ?",
            std::slice::from_ref(&username_id),
        )?;
        // Named, not left to the foreign key: an id can be used again.
        for table in ["account_corrections", "removed_facts"] {
            if self.has_table(table)? {
                self.execute_raw(
                    &format!("DELETE FROM {table} WHERE username_id = ?"),
                    std::slice::from_ref(&username_id),
                )?;
            }
        }
        self.execute_raw(
            "DELETE FROM results WHERE username_id = ?",
            std::slice::from_ref(&username_id),
        )?;
        self.execute_raw(
            "DELETE FROM usernames WHERE id = ?",
            std::slice::from_ref(&username_id),
        )?;
        Ok(removed)
    }

    /// `delete_retired_sites`. An EMPTY `known_site_names` means "the manifest
    /// is unknown", never "every site is retired": it deletes nothing.
    pub fn delete_retired_sites(
        &self,
        username: &Value,
        known_site_names: &HashSet<String>,
    ) -> Result<i64> {
        if known_site_names.is_empty() {
            return Ok(0);
        }
        let Some(row) = self.query_one(
            "SELECT id FROM usernames WHERE username = ?",
            std::slice::from_ref(username),
        )?
        else {
            return Ok(0);
        };
        let username_id = value_int(&Self::column(&row, "id"))?;
        let stored = self.query(
            "SELECT site_name FROM results WHERE username_id = ?",
            &[Value::Integer(username_id)],
        )?;
        let retired: Vec<Value> = stored
            .into_iter()
            .map(|row| Self::column(&row, "site_name"))
            .filter(|site| !matches!(site, Value::Text(name) if known_site_names.contains(name)))
            .collect();
        if retired.is_empty() {
            return Ok(0);
        }
        for site in &retired {
            self.execute_raw(
                "DELETE FROM results WHERE username_id = ? AND site_name = ?",
                &[Value::Integer(username_id), site.clone()],
            )?;
        }
        Ok(retired.len() as i64)
    }

    pub fn save_calibration(&self, calibration: &Calibration) -> Result<()> {
        self.execute_raw(
            r#"
            INSERT INTO site_calibration (
                site_name, tier, reason, detail, known_user,
                calibrated_at, manifest_fingerprint
            )
            VALUES (?, ?, ?, ?, ?, ?, ?)
            ON CONFLICT(site_name) DO UPDATE SET
                tier = excluded.tier,
                reason = excluded.reason,
                detail = excluded.detail,
                known_user = excluded.known_user,
                calibrated_at = excluded.calibrated_at,
                manifest_fingerprint = excluded.manifest_fingerprint
            "#,
            &[
                calibration.site_name.clone(),
                calibration.tier.clone(),
                calibration.reason.clone(),
                calibration.detail.clone(),
                calibration.known_user.clone(),
                calibration.calibrated_at.clone(),
                calibration.manifest_fingerprint.clone(),
            ],
        )?;
        Ok(())
    }

    pub fn delete_calibration(&self, site_name: &Value) -> Result<bool> {
        let deleted = self.execute_raw(
            "DELETE FROM site_calibration WHERE site_name = ?",
            std::slice::from_ref(site_name),
        )?;
        Ok(deleted.rowcount > 0)
    }

    // ------------------------------------------------------------------
    // Reads (autocommit, no transaction opened)
    // ------------------------------------------------------------------

    pub fn get_pending_ai_extraction_ids(
        &self,
        username: &Value,
        contract_hash: &Value,
    ) -> Result<Vec<i64>> {
        self.query(
            r#"
            SELECT r.id
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND (
                    r.ai_extraction IS NULL
                    OR r.ai_extraction_contract_hash IS NOT ?
                )
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            ORDER BY r.id
            "#,
            &[
                username.clone(),
                contract_hash.clone(),
                Value::Text(CLAIMED.to_owned()),
            ],
        )?
        .iter()
        .map(|row| value_int(&Self::column(row, "id")))
        .collect()
    }

    pub fn get_ai_profile_evidence(
        &self,
        username: &Value,
    ) -> Result<Vec<AiProfileEvidenceRecord>> {
        self.query(
            r#"
            SELECT
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.status = ?
                AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
            ORDER BY r.id
            "#,
            &[username.clone(), Value::Text(CLAIMED.to_owned())],
        )?
        .iter()
        .map(|row| {
            Ok(AiProfileEvidenceRecord {
                site_id: value_int(&Self::column(row, "id"))?,
                site_name: value_str(&Self::column(row, "site_name")),
                site_url: optional_str(&Self::column(row, "site_url")),
                scanned_at: optional_str(&Self::column(row, "scanned_at")),
                ai_extraction: optional_str(&Self::column(row, "ai_extraction")),
                ai_extraction_contract_hash: optional_str(&Self::column(
                    row,
                    "ai_extraction_contract_hash",
                )),
                username: None,
            })
        })
        .collect()
    }

    pub fn get_site_extractions(&self, username: &Value) -> Result<Vec<SiteExtractionRecord>> {
        self.query(
            r#"
            SELECT
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash,
                r.ai_extraction_model,
                r.ai_extraction_reasoning
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.status = ?
            ORDER BY r.site_name COLLATE NOCASE
            "#,
            &[username.clone(), Value::Text(CLAIMED.to_owned())],
        )?
        .iter()
        .map(|row| {
            Ok(SiteExtractionRecord {
                site_id: value_int(&Self::column(row, "id"))?,
                site_name: value_str(&Self::column(row, "site_name")),
                site_url: optional_str(&Self::column(row, "site_url")),
                scanned_at: optional_str(&Self::column(row, "scanned_at")),
                ai_extraction: optional_str(&Self::column(row, "ai_extraction")),
                ai_extraction_contract_hash: optional_str(&Self::column(
                    row,
                    "ai_extraction_contract_hash",
                )),
                ai_extraction_model: optional_str(&Self::column(row, "ai_extraction_model")),
                ai_extraction_reasoning: optional_str(&Self::column(
                    row,
                    "ai_extraction_reasoning",
                )),
            })
        })
        .collect()
    }

    /// Per model, in the order SQLite groups them; None is "not recorded".
    pub fn get_extraction_model_counts(
        &self,
        username: &Value,
    ) -> Result<Vec<(Option<String>, i64)>> {
        self.query(
            r#"
            SELECT
                r.ai_extraction_model AS model,
                COUNT(*) AS extraction_count
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
                AND r.ai_extraction IS NOT NULL
            GROUP BY r.ai_extraction_model
            "#,
            std::slice::from_ref(username),
        )?
        .iter()
        .map(|row| {
            Ok((
                optional_str(&Self::column(row, "model")),
                value_int(&Self::column(row, "extraction_count"))?,
            ))
        })
        .collect()
    }

    pub fn get_profile_summary_cache(
        &self,
        username: &Value,
    ) -> Result<Option<ProfileSummaryCache>> {
        let row = self.query_one(
            r#"
            SELECT
                profile_summary,
                profile_summary_input_hash,
                profile_summary_updated_at
            FROM usernames
            WHERE username = ?
            "#,
            std::slice::from_ref(username),
        )?;
        Ok(row.map(|row| ProfileSummaryCache {
            profile_summary: optional_str(&Self::column(&row, "profile_summary")),
            input_hash: optional_str(&Self::column(&row, "profile_summary_input_hash")),
            updated_at: optional_str(&Self::column(&row, "profile_summary_updated_at")),
        }))
    }

    /// The stored username, raw (Python returns `row["username"]` as is).
    pub fn get_username_by_id(&self, username_id: &Value) -> Result<Option<Value>> {
        Ok(self
            .query_one(
                "SELECT username FROM usernames WHERE id = ?",
                std::slice::from_ref(username_id),
            )?
            .map(|row| Self::column(&row, "username")))
    }

    /// The scan date is `MAX(results.scanned_at)`, NOT `usernames.last_scanned_at`,
    /// which is written once on insert and so records first-seen.
    pub fn get_username_overview(
        &self,
        username: &Value,
    ) -> Result<Option<StoredUsernameOverview>> {
        let row = self.query_one(
            r#"
            SELECT
                COUNT(*) AS total_sites,
                SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                MAX(r.scanned_at) AS last_scanned_at
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
            "#,
            &[Value::Text(CLAIMED.to_owned()), username.clone()],
        )?;
        let Some(row) = row else {
            return Ok(None);
        };
        let total = Self::column(&row, "total_sites");
        if !py_truthy(&total) {
            return Ok(None);
        }
        Ok(Some(StoredUsernameOverview {
            total_sites: value_int(&total)?,
            claimed_sites: value_int_or_zero(&Self::column(&row, "claimed_sites"))?,
            last_scanned_at: Self::column(&row, "last_scanned_at"),
        }))
    }

    /// Most recently scanned first, then by name; usernames with no results
    /// are excluded by the join.
    pub fn list_usernames(&self) -> Result<Vec<StoredUsernameListing>> {
        self.query(
            r#"
            SELECT
                u.username AS username,
                COUNT(r.id) AS total_sites,
                SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                MAX(r.scanned_at) AS last_scanned_at,
                u.profile_summary IS NOT NULL AS has_profile
            FROM usernames u
            JOIN results r
                ON u.id = r.username_id
            GROUP BY u.id, u.username, u.profile_summary
            ORDER BY MAX(r.scanned_at) DESC, u.username ASC
            "#,
            &[Value::Text(CLAIMED.to_owned())],
        )?
        .iter()
        .map(|row| {
            Ok(StoredUsernameListing {
                username: Self::column(row, "username"),
                total_sites: value_int_or_zero(&Self::column(row, "total_sites"))?,
                claimed_sites: value_int_or_zero(&Self::column(row, "claimed_sites"))?,
                last_scanned_at: Self::column(row, "last_scanned_at"),
                has_profile: py_truthy(&Self::column(row, "has_profile")),
            })
        })
        .collect()
    }

    /// Mean seconds per site, keyed by the raw site name, in query order.
    pub fn get_site_latencies(&self, timeout_seconds: f64) -> Result<Vec<(Value, f64)>> {
        self.query(
            r#"
            SELECT
                site_name,
                AVG(
                    CASE
                        WHEN query_time_ms IS NOT NULL THEN query_time_ms
                        WHEN error_context = 'Timeout Error' THEN ?
                    END
                ) AS mean_seconds
            FROM results
            GROUP BY site_name
            HAVING mean_seconds IS NOT NULL
            "#,
            &[Value::Real(timeout_seconds)],
        )?
        .iter()
        .map(|row| {
            let mean = match Self::column(row, "mean_seconds") {
                Value::Real(number) => number,
                Value::Integer(number) => number as f64,
                other => value_str(&other).parse().map_err(|_| {
                    StoreError::Runtime("could not convert mean_seconds to float".to_owned())
                })?,
            };
            Ok((Self::column(row, "site_name"), mean))
        })
        .collect()
    }

    pub fn get_calibrations(&self) -> Result<Vec<Row>> {
        self.query(
            r#"
            SELECT
                site_name, tier, reason, detail, known_user,
                calibrated_at, manifest_fingerprint
            FROM site_calibration
            "#,
            &[],
        )
    }

    /// Whether the file has a table of this name. A database no scan has
    /// calibrated predates `site_calibration`, and the read-only open never
    /// creates it.
    pub fn has_table(&self, name: &str) -> Result<bool> {
        Ok(self
            .query_one(
                "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?",
                &[Value::Text(name.to_owned())],
            )?
            .is_some())
    }

    /// Result counts per username and stored status, with how many of each
    /// were fetched over plain http. Usernames with no results do not appear.
    pub fn get_status_counts(&self) -> Result<Vec<StoredStatusCount>> {
        self.query(
            r#"
            SELECT
                u.username AS username,
                r.status AS status,
                COUNT(r.id) AS total,
                SUM(CASE WHEN r.transport = 'http' THEN 1 ELSE 0 END) AS http_total
            FROM usernames u
            JOIN results r
                ON u.id = r.username_id
            GROUP BY u.id, u.username, r.status
            "#,
            &[],
        )?
        .iter()
        .map(|row| {
            Ok(StoredStatusCount {
                username: Self::column(row, "username"),
                status: Self::column(row, "status"),
                count: value_int_or_zero(&Self::column(row, "total"))?,
                http_count: value_int_or_zero(&Self::column(row, "http_total"))?,
            })
        })
        .collect()
    }

    /// Every username that has a stored Pass 2 profile, by username.
    pub fn get_profile_summaries(&self) -> Result<Vec<StoredProfileSummary>> {
        Ok(self
            .query(
                r#"
                SELECT username, profile_summary, profile_summary_updated_at
                FROM usernames
                WHERE profile_summary IS NOT NULL
                ORDER BY username ASC
                "#,
                &[],
            )?
            .iter()
            .map(|row| StoredProfileSummary {
                username: Self::column(row, "username"),
                profile_summary: optional_str(&Self::column(row, "profile_summary")),
                updated_at: optional_str(&Self::column(row, "profile_summary_updated_at")),
            })
            .collect())
    }

    /// Stored results for a username, WITHOUT `response_text` (whole pages
    /// nobody downstream reads). One row per site, in SQLite's order.
    pub fn get_saved_results(&self, username: &Value) -> Result<Vec<Row>> {
        self.query(
            r#"
            SELECT
                r.site_name,
                r.site_url,
                r.status,
                r.status_code,
                r.query_time_ms,
                r.error_context,
                r.confidence,
                r.transport,
                r.scanned_at
            FROM results r
            JOIN usernames u
                ON u.id = r.username_id
            WHERE u.username = ?
            "#,
            std::slice::from_ref(username),
        )
    }
}

/// `{value!r}` in a Python f-string, for the RuntimeError messages.
fn display_repr(value: &Value) -> String {
    match value {
        Value::Text(text) => str_repr(text),
        other => value_str(other),
    }
}

/// The native API: every operation committed on success, rolled back on
/// failure. What the Rust CLI uses once Python is gone.
pub struct SiftDb {
    store: Store,
}

impl SiftDb {
    /// `SiftDB.create(path)`: create missing parent directories (except for
    /// `:memory:`), open, configure, create or migrate the schema.
    pub fn open(path: &str) -> Result<Self> {
        if path != MEMORY_DATABASE {
            match Path::new(path).parent() {
                Some(parent) if !parent.as_os_str().is_empty() => std::fs::create_dir_all(parent)?,
                _ => {}
            }
        }
        let store = Store::open(path)?;
        let prepared = store
            .configure()
            .and_then(|()| store.initialize_tables())
            .and_then(|()| store.commit());
        if let Err(error) = prepared {
            let _ = store.rollback();
            let _ = store.close();
            return Err(error);
        }
        Ok(Self { store })
    }

    /// Open an EXISTING database for reading only, for a viewer that may run
    /// while the CLI writes to the same file.
    ///
    /// Unlike [`SiftDb::open`] this never writes: no parent directories, no
    /// file creation (SQLite's read-only flag, without the create flag), no
    /// schema creation or `_ensure_column` migration, no `journal_mode`
    /// switch. The connection is also `query_only`, so a write through
    /// [`SiftDb::store`] fails instead of reaching the file. A database in
    /// WAL mode stays readable while another connection writes to it. SQLite
    /// creates its empty `-wal` / `-shm` companions beside such a file if they
    /// are absent, as it does for any reader (Python's `show` included); the
    /// database file itself is never touched.
    ///
    /// A missing file and a schema older than the read queries are reported as
    /// their own errors ([`ReadOnlyOpenError`]) rather than as SQLite text. A
    /// file from a newer build is refused, as it is by [`SiftDb::open`].
    pub fn open_read_only(path: &str) -> std::result::Result<Self, ReadOnlyOpenError> {
        match std::fs::metadata(path) {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(ReadOnlyOpenError::Missing(path.into()));
            }
            Err(error) => return Err(StoreError::Io(error).into()),
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        let connection = Connection::open_with_flags(path, flags).map_err(StoreError::from)?;
        let store = Self {
            store: Store { connection },
        };
        let prepared = store
            .configure_read_only()
            .and_then(|()| store.store.schema_version())
            .and_then(|_| store.missing_columns());
        match prepared {
            Ok(missing) if missing.is_empty() => Ok(store),
            Ok(missing) => {
                let _ = store.close();
                Err(ReadOnlyOpenError::SchemaOutdated {
                    path: path.into(),
                    missing,
                })
            }
            Err(error) => {
                let _ = store.close();
                Err(error.into())
            }
        }
    }

    /// The connection-level settings of [`Store::configure`] that write
    /// nothing: the 5 s busy timeout (so a reader waits out a writer's brief
    /// lock instead of failing), plus `query_only`. Foreign keys only matter to
    /// writes, and the journal-mode switch IS a write, so both are left out.
    fn configure_read_only(&self) -> Result<()> {
        let connection = self.store.connection();
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch("PRAGMA query_only = ON")?;
        Ok(())
    }

    /// Every table and column the read queries name that this file lacks, as
    /// `table` or `table.column`. Empty means the schema is current enough.
    fn missing_columns(&self) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        for (table, columns) in READ_COLUMNS {
            let info = self
                .store
                .query(&format!("PRAGMA table_info({table})"), &[])?;
            let present: HashSet<String> = info
                .iter()
                .filter_map(|row| match row.get("name") {
                    Some(Value::Text(name)) => Some(name.clone()),
                    _ => None,
                })
                .collect();
            if present.is_empty() {
                missing.push((*table).to_owned());
                continue;
            }
            let ensured = ENSURED_COLUMNS
                .iter()
                .filter(|(owner, _, _)| owner == table)
                .map(|(_, column, _)| column);
            for column in columns.iter().chain(ensured) {
                if !present.contains(*column) {
                    missing.push(format!("{table}.{column}"));
                }
            }
        }
        Ok(missing)
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn close(self) -> Result<()> {
        self.store.close()
    }

    /// Run `operation`, committing on success and rolling back on failure.
    /// Generic over the error so [`crate::people`] can refuse in its own words.
    pub(crate) fn write<T, E: From<StoreError>>(
        &self,
        operation: impl FnOnce(&Store) -> std::result::Result<T, E>,
    ) -> std::result::Result<T, E> {
        match operation(&self.store) {
            Ok(value) => match self.store.commit() {
                Ok(()) => Ok(value),
                Err(error) => {
                    let _ = self.store.rollback();
                    Err(error.into())
                }
            },
            Err(error) => {
                let _ = self.store.rollback();
                Err(error)
            }
        }
    }

    pub fn clear_tables(&self) -> Result<()> {
        self.write(Store::clear_tables)
    }

    pub fn get_or_create_username_id(&self, username: &str) -> Result<i64> {
        self.write(|store| store.get_or_create_username_id(&text(username)))
    }

    pub fn save_result(&self, result: &SaveResult) -> Result<i64> {
        self.write(|store| store.save_result(result))
    }

    pub fn get_ai_extraction_job(
        &self,
        site_id: i64,
        contract_hash: &str,
    ) -> Result<Option<AiExtractionJob>> {
        self.write(|store| {
            store.get_ai_extraction_job(&Value::Integer(site_id), &text(contract_hash))
        })
    }

    pub fn update_result_ai_extraction(
        &self,
        site_id: i64,
        ai_extraction: &str,
        contract_hash: &str,
        model_key: &str,
        reasoning: Option<&str>,
    ) -> Result<()> {
        self.write(|store| {
            store.update_result_ai_extraction(
                &Value::Integer(site_id),
                &text(ai_extraction),
                &text(contract_hash),
                &text(model_key),
                &reasoning.map_or(Value::Null, text),
            )
        })
    }

    pub fn update_username_profile_summary(
        &self,
        username: &str,
        profile_summary: &str,
        input_hash: Option<&str>,
    ) -> Result<()> {
        self.write(|store| {
            store.update_username_profile_summary(
                &text(username),
                &text(profile_summary),
                &input_hash.map_or(Value::Null, text),
            )
        })
    }

    pub fn invalidate_username_profile_summary(&self, username: &str) -> Result<()> {
        self.write(|store| store.invalidate_username_profile_summary(&text(username)))
    }

    pub fn delete_username(&self, username: &str) -> Result<i64> {
        let removed = self.write(|store| store.delete_username(&text(username)))?;
        self.empty_wal();
        Ok(removed)
    }

    /// Move the write-ahead log into the database file and empty it. The log
    /// keeps the old copy of every page it has seen, so a delete is not off the
    /// disk until this has run.
    ///
    /// Best effort: the delete is already committed, so a connection that is
    /// still reading (`busy`, after the 5 s timeout) must not turn it into an
    /// error. SQLite empties the log itself when the last connection closes.
    fn empty_wal(&self) {
        let _ = self
            .store
            .execute_raw("PRAGMA wal_checkpoint(TRUNCATE)", &[]);
    }

    /// [`SiftDb::delete_username`] as the desktop app needs it (TODO P3: the
    /// Python-shaped one takes no lock): the whole delete -- the lookup, the
    /// count, both tables -- runs in ONE `BEGIN IMMEDIATE` transaction, so no
    /// other writer can add a row between the count and the delete, and any
    /// failure rolls ALL of it back. `None` when the username is not stored.
    pub fn delete_username_locked(&self, username: &str) -> Result<Option<i64>> {
        let removed = self.write(|store| {
            store.begin_immediate()?;
            let known = store
                .query_one(
                    "SELECT id FROM usernames WHERE username = ?",
                    &[text(username)],
                )?
                .is_some();
            if !known {
                return Ok(None);
            }
            store.delete_username(&text(username)).map(Some)
        })?;
        if removed.is_some() {
            self.empty_wal();
        }
        Ok(removed)
    }

    pub fn delete_retired_sites(
        &self,
        username: &str,
        known_site_names: &HashSet<String>,
    ) -> Result<i64> {
        self.write(|store| store.delete_retired_sites(&text(username), known_site_names))
    }

    pub fn save_calibration(&self, calibration: &Calibration) -> Result<()> {
        self.write(|store| store.save_calibration(calibration))
    }

    pub fn delete_calibration(&self, site_name: &str) -> Result<bool> {
        self.write(|store| store.delete_calibration(&text(site_name)))
    }

    pub fn get_pending_ai_extraction_ids(
        &self,
        username: &str,
        contract_hash: &str,
    ) -> Result<Vec<i64>> {
        self.store
            .get_pending_ai_extraction_ids(&text(username), &text(contract_hash))
    }

    pub fn get_ai_profile_evidence(&self, username: &str) -> Result<Vec<AiProfileEvidenceRecord>> {
        self.store.get_ai_profile_evidence(&text(username))
    }

    pub fn get_site_extractions(&self, username: &str) -> Result<Vec<SiteExtractionRecord>> {
        self.store.get_site_extractions(&text(username))
    }

    pub fn get_extraction_model_counts(
        &self,
        username: &str,
    ) -> Result<Vec<(Option<String>, i64)>> {
        self.store.get_extraction_model_counts(&text(username))
    }

    pub fn get_profile_summary_cache(&self, username: &str) -> Result<Option<ProfileSummaryCache>> {
        self.store.get_profile_summary_cache(&text(username))
    }

    pub fn get_username_by_id(&self, username_id: i64) -> Result<Option<Value>> {
        self.store.get_username_by_id(&Value::Integer(username_id))
    }

    pub fn get_username_overview(&self, username: &str) -> Result<Option<StoredUsernameOverview>> {
        self.store.get_username_overview(&text(username))
    }

    pub fn list_usernames(&self) -> Result<Vec<StoredUsernameListing>> {
        self.store.list_usernames()
    }

    pub fn get_site_latencies(&self, timeout_seconds: f64) -> Result<Vec<(Value, f64)>> {
        self.store.get_site_latencies(timeout_seconds)
    }

    pub fn get_calibrations(&self) -> Result<Vec<Row>> {
        self.store.get_calibrations()
    }

    pub fn get_saved_results(&self, username: &str) -> Result<Vec<Row>> {
        self.store.get_saved_results(&text(username))
    }

    pub fn has_table(&self, name: &str) -> Result<bool> {
        self.store.has_table(name)
    }

    pub fn get_status_counts(&self) -> Result<Vec<StoredStatusCount>> {
        self.store.get_status_counts()
    }

    pub fn get_profile_summaries(&self) -> Result<Vec<StoredProfileSummary>> {
        self.store.get_profile_summaries()
    }
}

pub fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dml_detection_follows_cpython() {
        assert!(is_dml("INSERT INTO t VALUES (1)"));
        assert!(is_dml("\n  -- note\n  update t set x = 1"));
        assert!(is_dml("/* c */ DELETE FROM t"));
        assert!(is_dml("REPLACE INTO t VALUES (1)"));
        assert!(!is_dml("SELECT 1"));
        assert!(!is_dml("BEGIN"));
        assert!(!is_dml("CREATE TABLE t (x)"));
        assert!(!is_dml("PRAGMA journal_mode"));
    }

    #[test]
    fn invalid_utf8_text_is_python_s_operational_error() {
        let store = Store::open(MEMORY_DATABASE).expect("open");
        store
            .connection()
            .execute_batch(
                "CREATE TABLE t (name TEXT); INSERT INTO t VALUES (CAST(X'61FF6200FF' AS TEXT));",
            )
            .expect("seed");
        let error = store
            .execute_raw("SELECT name AS nm FROM t", &[])
            .unwrap_err();
        assert!(error.is_operational());
        // Truncated at the NUL and decoded with 'replace', as CPython's %s is.
        assert_eq!(
            error.to_string(),
            "Could not decode to UTF-8 column 'nm' with text 'a\u{fffd}b'"
        );
    }

    #[test]
    fn operations_leave_the_transaction_to_the_caller() {
        let db = SiftDb::open(MEMORY_DATABASE).expect("open");
        let store = db.store();
        assert!(store.connection().is_autocommit());
        store
            .save_result(&SaveResult::new("blue", "GitHub"))
            .expect("save");
        assert!(
            !store.connection().is_autocommit(),
            "a write opens a transaction"
        );
        store.rollback().expect("rollback");
        assert!(db.get_saved_results("blue").expect("read").is_empty());

        // A read opens nothing.
        db.get_saved_results("blue").expect("read");
        assert!(store.connection().is_autocommit());
    }
}
