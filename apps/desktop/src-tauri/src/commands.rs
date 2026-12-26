//! What each command does, as plain functions over an [`Environment`]: no
//! Tauri types, so the integration test produces exactly the JSON the window
//! receives, and the window-facing wrappers in `lib.rs` stay one-liners.
//!
//! Every database read opens the file READ-ONLY (`SiftDb::open_read_only`):
//! no file or folder is created, no schema is migrated, nothing is written.
//! The writes ([`delete`] and the ones on people) go through
//! [`with_writable_library`], which opens it read-write for that call only,
//! and never create a database that is not there.
//! The CLI may be writing to the same file at the same time; SQLite's WAL mode
//! lets both proceed. A missing database is the normal first-run state and
//! reads as an empty library, never as an error.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use sift_app::{
    AccountState, AiSaveRequest, AppError, AppStatus, CalibrationRow, CaseSummary, CorrectionsView,
    DeleteResult, ErrorCode, FactLevel, LinkSuggestion, PersonSummary, PersonView, RecordView,
    SettingsView, SharedFact, SiteExtraction, SiteInfo, UsernameListing, UsernameRecord,
};
use sift_store::ReadOnlyOpenError;
use sift_store::db::SiftDb;
use sift_store::legacy::Environment;
use sift_store::paths::{ai_config_path, default_database_path};
use sift_store::people::PeopleError;

/// Where the commands read `SIFT_DB`, `SIFT_CONFIG` and friends from. The app
/// manages the real process environment; tests manage a map, so no test ever
/// reads the user's real database or config.
pub type SharedEnvironment = Arc<dyn Environment + Send + Sync>;

/// The current Pass 1 contract hash: sift-ai's, never a copy, so it cannot
/// go stale when the extraction prompt changes. It switches on the two
/// analysis counts in a record (`analysis_counts_known`), each extraction's
/// `current` / `superseded` contract, and Export JSON. Still an `Option`, so
/// the callers keep their "counts unknown" path.
pub fn contract_hash() -> Option<String> {
    Some(sift_ai::pass_one_contract_hash())
}

/// `app_status` as the desktop app answers it: sift-app's status, plus what
/// only the app knows -- that it can scan, and the job running now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DesktopStatus {
    #[serde(flatten)]
    pub status: AppStatus,
    /// Read from the disk at each call: no network, nothing written.
    pub browser: crate::browser::BrowserState,
    pub active_job: Option<crate::jobs::ActiveJob>,
}

pub fn status(environment: &dyn Environment) -> DesktopStatus {
    status_with(environment, None)
}

pub fn status_with(
    environment: &dyn Environment,
    active_job: Option<crate::jobs::ActiveJob>,
) -> DesktopStatus {
    let mut status = sift_app::app_status(environment);
    // The live scan, the AI passes and calibration are in this build; the
    // updater is not.
    status.capabilities.scan = true;
    status.capabilities.ai = true;
    status.capabilities.calibration = true;
    let (browser, cache) = crate::browser::browser_state(environment);
    status.paths.browser_cache = cache;
    DesktopStatus {
        status,
        browser,
        active_job,
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The database, opened read-only, or None when there is none yet.
fn open_library(environment: &dyn Environment) -> Result<Option<SiftDb>, AppError> {
    let path = default_database_path(environment);
    match SiftDb::open_read_only(&path_text(&path)) {
        Ok(db) => Ok(Some(db)),
        Err(ReadOnlyOpenError::Missing(_)) => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// Run one read against a freshly opened read-only connection, closed again
/// afterwards; `missing` answers when there is no database file at all.
fn with_library<T>(
    environment: &dyn Environment,
    missing: impl FnOnce() -> T,
    read: impl FnOnce(&SiftDb) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let Some(db) = open_library(environment)? else {
        return Ok(missing());
    };
    let result = read(&db);
    let _ = db.close();
    result
}

pub fn usernames(environment: &dyn Environment) -> Result<Vec<UsernameListing>, AppError> {
    with_library(environment, Vec::new, sift_app::list_usernames)
}

pub fn record(
    environment: &dyn Environment,
    username: &str,
    contract_hash: Option<&str>,
) -> Result<RecordView, AppError> {
    with_library(
        environment,
        || RecordView {
            record: UsernameRecord::Unknown {
                username: username.to_owned(),
            },
            analysis_counts_known: contract_hash.is_some(),
            person: None,
            corrections: CorrectionsView::default(),
            facts: Vec::new(),
        },
        |db| sift_app::get_record(db, username, contract_hash),
    )
}

pub fn extractions(
    environment: &dyn Environment,
    username: &str,
    contract_hash: Option<&str>,
) -> Result<Vec<SiteExtraction>, AppError> {
    with_library(environment, Vec::new, |db| {
        sift_app::get_extractions(db, username, contract_hash)
    })
}

/// The case list. `contract_hash` as for [`record`]: without it every
/// `pending_analysis` is null.
pub fn cases(
    environment: &dyn Environment,
    contract_hash: Option<&str>,
) -> Result<Vec<CaseSummary>, AppError> {
    with_library(environment, Vec::new, |db| {
        sift_app::list_cases(db, contract_hash)
    })
}

/// The bundled manifest's sites. Reads no file.
pub fn sites() -> Result<Vec<SiteInfo>, AppError> {
    sift_app::list_sites()
}

pub fn shared(environment: &dyn Environment) -> Result<Vec<SharedFact>, AppError> {
    with_library(environment, Vec::new, sift_app::shared_facts)
}

/// The settings file, read only. Never fails: problems are the `state`.
pub fn settings(environment: &dyn Environment) -> SettingsView {
    sift_app::get_settings(environment)
}

/// Merge a patch into the settings file (`null` = back to the default) and
/// answer what it now holds. The only writer of config.toml in the app.
pub fn save_settings(
    environment: &dyn Environment,
    patch: &Map<String, Json>,
) -> Result<SettingsView, AppError> {
    sift_app::save_settings(environment, patch)
}

/// Model setup's save: only `[ai]`, by the same merge.
pub fn ai_save(
    environment: &dyn Environment,
    request: &AiSaveRequest,
) -> Result<SettingsView, AppError> {
    sift_app::ai_save(environment, request)
}

/// Delete a username and everything stored for it, in one transaction. The
/// database is opened read-write for this call only and closed again; a
/// missing database is `not_found`, and is not created.
pub fn delete(environment: &dyn Environment, username: &str) -> Result<DeleteResult, AppError> {
    with_writable_library(
        environment,
        || {
            AppError::new(ErrorCode::NotFound, "Nothing is stored for this username.")
                .with_detail(username.to_owned())
        },
        |db| sift_app::delete_username(db, username),
    )
}

/// Run one write against a connection opened for it and closed again;
/// `missing` is the refusal when there is no database file at all.
fn with_writable_library<T>(
    environment: &dyn Environment,
    missing: impl FnOnce() -> AppError,
    write: impl FnOnce(&SiftDb) -> Result<T, AppError>,
) -> Result<T, AppError> {
    let path = default_database_path(environment);
    if !path.is_file() {
        return Err(missing());
    }
    let db = SiftDb::open(&path_text(&path))?;
    let result = write(&db);
    let _ = db.close();
    result
}

// ------------------------------------------------------------------ People

pub fn people(environment: &dyn Environment) -> Result<Vec<PersonSummary>, AppError> {
    with_library(environment, Vec::new, sift_app::list_people)
}

fn no_such_person(name: &str) -> AppError {
    AppError::from(PeopleError::NoSuchPerson(name.to_owned()))
}

pub fn person(
    environment: &dyn Environment,
    name: &str,
    contract_hash: Option<&str>,
) -> Result<PersonView, AppError> {
    match open_library(environment)? {
        Some(db) => {
            let result = sift_app::get_person(&db, name, contract_hash);
            let _ = db.close();
            result
        }
        None => Err(no_such_person(name)),
    }
}

pub fn person_extractions(
    environment: &dyn Environment,
    name: &str,
    contract_hash: Option<&str>,
) -> Result<Vec<SiteExtraction>, AppError> {
    with_library(environment, Vec::new, |db| {
        sift_app::get_person_extractions(db, name, contract_hash)
    })
}

pub fn suggested_links(environment: &dyn Environment) -> Result<Vec<LinkSuggestion>, AppError> {
    with_library(environment, Vec::new, sift_app::suggest_links)
}

pub fn create_person(
    environment: &dyn Environment,
    name: &str,
    usernames: &[String],
) -> Result<String, AppError> {
    with_writable_library(
        environment,
        || {
            AppError::new(
                ErrorCode::NotFound,
                "Nothing is stored yet. Scan a username first.",
            )
        },
        |db| sift_app::create_person(db, name, usernames),
    )
}

pub fn rename_person(
    environment: &dyn Environment,
    name: &str,
    new_name: &str,
) -> Result<String, AppError> {
    with_writable_library(
        environment,
        || no_such_person(name),
        |db| sift_app::rename_person(db, name, new_name),
    )
}

pub fn delete_person(environment: &dyn Environment, name: &str) -> Result<Vec<String>, AppError> {
    with_writable_library(
        environment,
        || no_such_person(name),
        |db| sift_app::delete_person(db, name),
    )
}

pub fn link_usernames(
    environment: &dyn Environment,
    name: &str,
    usernames: &[String],
) -> Result<(), AppError> {
    with_writable_library(
        environment,
        || no_such_person(name),
        |db| sift_app::link_usernames(db, name, usernames),
    )
}

pub fn unlink_username(
    environment: &dyn Environment,
    name: &str,
    username: &str,
) -> Result<(), AppError> {
    with_writable_library(
        environment,
        || no_such_person(name),
        |db| sift_app::unlink_username(db, name, username),
    )
}

// ------------------------------------------------------------- Corrections

fn nothing_stored() -> AppError {
    AppError::new(ErrorCode::NotFound, "Nothing is stored for this username.")
}

/// Say whose an account is; None goes back to the automatic decision.
pub fn set_account_state(
    environment: &dyn Environment,
    username: &str,
    site_name: &str,
    state: Option<AccountState>,
) -> Result<(), AppError> {
    with_writable_library(environment, nothing_stored, |db| {
        sift_app::set_account_state(db, username, site_name, state)
    })
}

/// Say how strong a fact is; None goes back to the automatic level.
pub fn set_fact_level(
    environment: &dyn Environment,
    usernames: &[String],
    field: &str,
    value: &str,
    level: Option<FactLevel>,
) -> Result<(), AppError> {
    with_writable_library(environment, nothing_stored, |db| {
        sift_app::set_fact_level(db, usernames, field, value, level)
    })
}

pub fn remove_fact(
    environment: &dyn Environment,
    usernames: &[String],
    field: &str,
    value: &str,
) -> Result<(), AppError> {
    with_writable_library(environment, nothing_stored, |db| {
        sift_app::remove_fact(db, usernames, field, value)
    })
}

pub fn restore_fact(
    environment: &dyn Environment,
    usernames: &[String],
    field: &str,
    value: &str,
) -> Result<(), AppError> {
    with_writable_library(environment, nothing_stored, |db| {
        sift_app::restore_fact(db, usernames, field, value)
    })
}

/// Every bundled site's rule fingerprint as the engine computes it
/// (`calibration.manifest_fingerprint`, with this build's HTTP client tag).
/// Computed once per process; None when the manifest cannot be loaded, and
/// staleness then falls back to the date alone.
pub fn current_fingerprints() -> Option<&'static std::collections::HashMap<String, String>> {
    static CURRENT: std::sync::OnceLock<Option<std::collections::HashMap<String, String>>> =
        std::sync::OnceLock::new();
    CURRENT
        .get_or_init(|| {
            sift_scan::plan::bundled_manifest().ok().map(|manifest| {
                manifest
                    .iter()
                    .map(|(name, record)| {
                        (name.clone(), sift_scan::auto::manifest_fingerprint(record))
                    })
                    .collect()
            })
        })
        .as_ref()
}

/// Stored calibrations, judged stale against `now` (Unix seconds) and the
/// current site rules: older than 14 days, or made against a rule (or an
/// HTTP client) the engine no longer uses, as auto routing judges them.
pub fn calibrations(
    environment: &dyn Environment,
    now: i64,
) -> Result<Vec<CalibrationRow>, AppError> {
    with_library(environment, Vec::new, |db| {
        sift_app::get_calibrations(db, now, current_fingerprints())
    })
}

// ------------------------------------------------------------------ Export

/// What `export_record` answers: the file written, or the dialog cancelled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum ExportResult {
    Written { path: String },
    Cancelled { cancelled: bool },
}

/// The formats Export offers: the two the CLI writes. `json` is
/// `show --json`; `txt` is the scan's `--txt` file (the address of every site
/// the username was found on, then the total). The CLI's old `--csv` and
/// `--xlsx` were deleted, so there is no third.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    #[default]
    Json,
    Txt,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Json => "json",
            Self::Txt => "txt",
        }
    }

    pub fn filter_name(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Txt => "Text",
        }
    }
}

/// The record to export in `format`, or why there is none. JSON refuses
/// while the analysis counts are unknown, before touching the database; the
/// text list needs no counts, and leaves out accounts marked as not theirs.
pub fn export_record_for(
    environment: &dyn Environment,
    username: &str,
    format: ExportFormat,
    contract_hash: Option<&str>,
) -> Result<UsernameRecord, AppError> {
    if format == ExportFormat::Txt {
        let mut view = record(environment, username, contract_hash)?;
        let UsernameRecord::Known(known) = &mut view.record else {
            return Err(
                AppError::new(ErrorCode::NotFound, "Nothing is stored for this username.")
                    .with_detail(username.to_owned()),
            );
        };
        known.accounts.retain(|account| {
            !view.corrections.accounts.iter().any(|said| {
                said.state == AccountState::NotThem && said.site_name == account.site_name
            })
        });
        return Ok(view.record);
    }
    let Some(hash) = contract_hash else {
        return Err(AppError::new(
            ErrorCode::NotAvailableYet,
            "Export JSON arrives in a later version. The file must hold the analysis counts, \
             and this version cannot work them out yet.",
        ));
    };
    let view = record(environment, username, Some(hash))?;
    if !view.record.is_known() {
        return Err(
            AppError::new(ErrorCode::NotFound, "Nothing is stored for this username.")
                .with_detail(username.to_owned()),
        );
    }
    Ok(view.record)
}

/// Characters Windows refuses in a file name, plus the path separators.
const UNSAFE_IN_FILE_NAME: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// `<user>-<stamp>.json`, the name the Save dialog proposes. Anything a file
/// name cannot hold becomes `_`; the user can still change the name.
pub fn export_file_name(username: &str, stamp: &str) -> String {
    export_file_name_as(username, stamp, ExportFormat::Json)
}

/// [`export_file_name`] with the format's extension.
pub fn export_file_name_as(username: &str, stamp: &str, format: ExportFormat) -> String {
    let safe: String = username
        .chars()
        .map(|ch| {
            if ch.is_control() || UNSAFE_IN_FILE_NAME.contains(&ch) {
                '_'
            } else {
                ch
            }
        })
        .collect();
    // Windows drops trailing dots and spaces, which would change the name.
    let safe = safe.trim_end_matches(['.', ' ']);
    let safe = if safe.is_empty() { "username" } else { safe };
    format!("{safe}-{stamp}.{}", format.extension())
}

/// What the CLI's `--txt` writes for a username (`sherlock.py`, the
/// `output_txt` block): each found account's address on its own line, then
/// `Total Websites Username Detected On : N`. The scan merges the stored
/// results into its own before writing, so the file describes the username,
/// which is what the stored record holds. Accounts in the record's order.
pub fn export_txt(record: &UsernameRecord) -> String {
    let mut out = String::new();
    let mut found = 0usize;
    if let UsernameRecord::Known(known) = record {
        for account in &known.accounts {
            found += 1;
            out.push_str(&account.url);
            out.push('\n');
        }
    }
    out.push_str(&format!("Total Websites Username Detected On : {found}\n"));
    out
}

/// Write exactly what `sift-osint show <user> --json` prints: a one-element
/// array, keys sorted, two-space indent, ASCII-escaped.
pub fn write_export(path: &Path, record: &UsernameRecord) -> Result<(), AppError> {
    write_export_as(path, record, ExportFormat::Json)
}

/// Write the record in `format` (UTF-8, `\n` line ends, as the CLI does).
pub fn write_export_as(
    path: &Path,
    record: &UsernameRecord,
    format: ExportFormat,
) -> Result<(), AppError> {
    let contents = match format {
        ExportFormat::Json => sift_app::export_json(std::slice::from_ref(record)),
        ExportFormat::Txt => export_txt(record),
    };
    std::fs::write(path, contents).map_err(|error| {
        AppError::new(ErrorCode::Internal, "The export file could not be written.")
            .with_detail(format!("{}: {error}", path.display()))
    })
}

// ------------------------------------------------------------ open_external

/// The longest address `open_external` opens, in characters, checked on the
/// input and again on the normalised form that is actually opened. Windows
/// caps URLs at `INTERNET_MAX_URL_LENGTH` (2083) in much of the shell, so a
/// longer one may be cut short on its way to the browser -- opening something
/// other than what was shown. 2048 sits under that and is far beyond any
/// profile address a site hands out.
pub const MAX_EXTERNAL_URL_LEN: usize = 2048;

/// Only an http or https address with a host is ever opened. Anything else --
/// `javascript:`, `file:`, `data:`, a custom scheme, a bare word -- is refused
/// here, whatever the window sent. Also refused, because the address the user
/// read could differ from the one opened:
///
/// - ASCII control characters, tabs and newlines anywhere, and leading or
///   trailing spaces. Checked BEFORE parsing: the URL parser silently strips
///   them, so `https://exa<TAB>mple.com` would open `https://example.com`.
/// - A user-info part (`https://good.com@evil.com` goes to evil.com), even an
///   empty one (`https://@host`).
/// - Anything longer than [`MAX_EXTERNAL_URL_LEN`].
///
/// The caller opens the returned URL's normalised string (`Url::as_str`), never
/// the raw input.
pub fn validate_external_url(raw: &str) -> Result<url::Url, AppError> {
    let refused = |why: &str| {
        let shown: String = raw
            .chars()
            .take(200)
            .map(|ch| if ch.is_control() { '\u{fffd}' } else { ch })
            .collect();
        AppError::new(
            ErrorCode::InvalidInput,
            "Only http and https links can be opened.",
        )
        .with_detail(format!("{why}: {shown}"))
    };
    if raw.chars().count() > MAX_EXTERNAL_URL_LEN {
        return Err(refused("longer than 2048 characters"));
    }
    if raw.chars().any(|ch| ch.is_ascii_control()) {
        return Err(refused("contains a control character, tab or newline"));
    }
    if raw.trim_matches(' ') != raw {
        return Err(refused("leading or trailing spaces"));
    }
    let parsed = url::Url::parse(raw).map_err(|error| refused(&error.to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(refused("not an http or https address"));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(refused("no host"));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() || has_userinfo(raw) {
        return Err(refused("has a user-info part (user@host)"));
    }
    if parsed.as_str().chars().count() > MAX_EXTERNAL_URL_LEN {
        return Err(refused("longer than 2048 characters once normalised"));
    }
    Ok(parsed)
}

/// An `@` in the authority of the raw text. The parser drops an empty
/// user-info (`https://@host`), so the parsed URL alone cannot show it was
/// there. Authority ends at the first `/`, `\` (a separator for http/https),
/// `?` or `#`.
fn has_userinfo(raw: &str) -> bool {
    let Some((_, rest)) = raw.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or("");
    authority.contains('@')
}

// -------------------------------------------------------------- reveal_path

/// Which file to show in Explorer. The window names one of these; it never
/// passes a path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevealTarget {
    Database,
    Config,
    /// The stealth browser: its executable, or its cache folder.
    Browser,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RevealAction {
    /// The file exists: open its folder with it selected.
    Select(PathBuf),
    /// Not created yet, but its folder exists: open the folder.
    OpenFolder(PathBuf),
}

pub fn reveal_action(
    environment: &dyn Environment,
    which: RevealTarget,
) -> Result<RevealAction, AppError> {
    let (path, message) = match which {
        RevealTarget::Database => (
            default_database_path(environment),
            "There is no database yet. The first scan creates it.",
        ),
        RevealTarget::Config => (
            ai_config_path(environment),
            "There is no settings file yet. Saving settings creates it.",
        ),
        RevealTarget::Browser => return crate::browser::reveal_action(environment),
    };
    if path.exists() {
        return Ok(RevealAction::Select(path));
    }
    if let Some(folder) = path.parent().filter(|folder| folder.is_dir()) {
        return Ok(RevealAction::OpenFolder(folder.to_path_buf()));
    }
    Err(AppError::new(ErrorCode::NotFound, message).with_detail(path_text(&path)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn environment(database: &Path, config: &Path) -> HashMap<String, String> {
        HashMap::from([
            ("SIFT_DB".to_owned(), path_text(database)),
            ("SIFT_CONFIG".to_owned(), path_text(config)),
        ])
    }

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/golden/sample.sqlite")
    }

    #[test]
    fn a_missing_database_is_an_empty_library_and_creates_nothing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("data").join("sift-osint.db");
        let env = environment(&database, &dir.path().join("config.toml"));

        assert_eq!(usernames(&env).expect("list"), Vec::new());
        let view = record(&env, "someone", None).expect("record");
        assert_eq!(
            serde_json::to_value(&view).expect("json"),
            serde_json::json!({
                "record": {"username": "someone", "known": false},
                "analysis_counts_known": false,
                "person": null,
                "corrections": {"accounts": [], "removed": [], "levels": []},
                "facts": []
            })
        );
        assert_eq!(extractions(&env, "someone", None).expect("x"), Vec::new());
        assert_eq!(cases(&env, None).expect("cases"), Vec::new());
        assert_eq!(shared(&env).expect("shared"), Vec::new());
        assert_eq!(calibrations(&env, 0).expect("calibrations"), Vec::new());
        assert!(!database.parent().expect("parent").exists());
    }

    #[test]
    fn an_unreadable_database_is_database_unavailable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("broken.db");
        std::fs::write(&database, b"not a database, only some text long enough").expect("w");
        let env = environment(&database, &dir.path().join("config.toml"));
        let error = usernames(&env).expect_err("must fail");
        assert_eq!(error.code, ErrorCode::DatabaseUnavailable);
        assert_eq!(error.message, "The database could not be read.");
        assert!(error.detail.is_some());
    }

    #[test]
    fn export_is_refused_without_the_contract_hash() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("sample.sqlite");
        std::fs::copy(sample(), &database).expect("copy");
        let env = environment(&database, &dir.path().join("config.toml"));
        let error =
            export_record_for(&env, "golden_user", ExportFormat::Json, None).expect_err("refused");
        assert_eq!(error.code, ErrorCode::NotAvailableYet);
        // With a hash, an unknown username is not_found.
        let error = export_record_for(&env, "nobody_here", ExportFormat::Json, Some("hash"))
            .expect_err("unknown");
        assert_eq!(error.code, ErrorCode::NotFound);
        // The text list needs no hash; unknown is still not_found.
        assert!(export_record_for(&env, "golden_user", ExportFormat::Txt, None).is_ok());
        let error =
            export_record_for(&env, "nobody_here", ExportFormat::Txt, None).expect_err("unknown");
        assert_eq!(error.code, ErrorCode::NotFound);
    }

    /// Copied links and the text list leave out what is not theirs; the count
    /// in the record stays what the scan measured.
    #[test]
    fn the_text_export_leaves_out_accounts_that_are_not_theirs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("sample.sqlite");
        std::fs::copy(sample(), &database).expect("copy");
        let env = environment(&database, &dir.path().join("config.toml"));
        let lines = || {
            let shown =
                export_record_for(&env, "golden_user", ExportFormat::Txt, None).expect("record");
            export_txt(&shown).lines().count()
        };
        let before = lines();
        let state = Some(AccountState::NotThem);
        set_account_state(&env, "golden_user", "ExampleSite Beta", state).expect("set");
        assert_eq!(lines(), before - 1);
        let UsernameRecord::Known(known) =
            record(&env, "golden_user", None).expect("record").record
        else {
            panic!("known");
        };
        assert_eq!(known.accounts.len() as i64, known.accounts_found);
    }

    #[test]
    fn the_text_export_is_the_cli_txt_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("sample.sqlite");
        std::fs::copy(sample(), &database).expect("copy");
        let env = environment(&database, &dir.path().join("config.toml"));
        let record =
            export_record_for(&env, "golden_user", ExportFormat::Txt, None).expect("record");
        let UsernameRecord::Known(known) = &record else {
            panic!("known");
        };
        let mut expected: String = known
            .accounts
            .iter()
            .map(|account| format!("{}\n", account.url))
            .collect();
        expected.push_str(&format!(
            "Total Websites Username Detected On : {}\n",
            known.accounts.len()
        ));
        assert!(!known.accounts.is_empty());
        let target = dir
            .path()
            .join(export_file_name_as("golden_user", "1", ExportFormat::Txt));
        assert!(target.to_string_lossy().ends_with("golden_user-1.txt"));
        write_export_as(&target, &record, ExportFormat::Txt).expect("write");
        assert_eq!(std::fs::read_to_string(&target).expect("read"), expected);
        assert_eq!(
            export_txt(&UsernameRecord::Unknown {
                username: "x".to_owned()
            }),
            "Total Websites Username Detected On : 0\n"
        );
    }

    #[test]
    fn delete_removes_the_username_and_a_missing_database_is_not_created() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("data").join("sift-osint.db");
        let env = environment(&missing, &dir.path().join("config.toml"));
        assert_eq!(
            delete(&env, "golden_user").expect_err("none").code,
            ErrorCode::NotFound
        );
        assert!(!missing.parent().expect("parent").exists());

        let database = dir.path().join("sample.sqlite");
        std::fs::copy(sample(), &database).expect("copy");
        let env = environment(&database, &dir.path().join("config.toml"));
        let before = record(&env, "golden_user", None).expect("record");
        assert!(before.record.is_known());
        let answer = delete(&env, "golden_user").expect("delete");
        assert!(answer.deleted_results > 0);
        assert!(
            !record(&env, "golden_user", None)
                .expect("record")
                .record
                .is_known()
        );
        assert!(
            record(&env, "zo\u{eb}_\u{674e}\u{96f7}", None)
                .expect("r")
                .record
                .is_known()
        );
        assert_eq!(
            delete(&env, "golden_user").expect_err("gone").code,
            ErrorCode::NotFound
        );
    }

    #[test]
    fn save_settings_writes_the_file_and_answers_the_view() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("cfg").join("config.toml");
        let env = environment(&dir.path().join("x.db"), &config);
        let patch = serde_json::json!({"output.theme": "nord", "output.density": "compact"});
        let view = save_settings(&env, patch.as_object().expect("map")).expect("save");
        assert_eq!(view.values.output.theme, "nord");
        assert_eq!(view.values.output.density, "compact");
        assert!(config.is_file());
        assert_eq!(settings(&env).values.output.density, "compact");
    }

    /// The hash the app uses is the one the goldens were cut with, so the
    /// byte-equal export below is the export the window gets.
    #[test]
    fn the_app_contract_hash_is_the_golden_one() {
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/golden");
        let hashes: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(golden.join("hashes.json")).expect("r"))
                .expect("json");
        assert_eq!(
            contract_hash().as_deref(),
            hashes["pass_one_contract"]["contract_hash"].as_str()
        );
    }

    /// The writing half of Export JSON, against the bytes `show --json`
    /// printed.
    #[test]
    fn the_export_file_is_show_json_byte_for_byte() {
        let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/golden");
        let hashes: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(golden.join("hashes.json")).expect("r"))
                .expect("json");
        let hash = hashes["pass_one_contract"]["contract_hash"]
            .as_str()
            .expect("hash");

        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("sample.sqlite");
        std::fs::copy(sample(), &database).expect("copy");
        let env = environment(&database, &dir.path().join("config.toml"));

        for (username, golden_file) in [
            ("golden_user", "show/golden_user.json.json"),
            ("zo\u{eb}_\u{674e}\u{96f7}", "show/user2_nonascii.json.json"),
        ] {
            let record =
                export_record_for(&env, username, ExportFormat::Json, Some(hash)).expect("record");
            let target = dir
                .path()
                .join(export_file_name(username, "20260301-120000"));
            write_export(&target, &record).expect("write");
            assert_eq!(
                std::fs::read(&target).expect("read back"),
                std::fs::read(golden.join(golden_file)).expect("golden"),
                "{username}"
            );
        }
    }

    #[test]
    fn a_failed_write_is_an_error_value() {
        let dir = tempfile::tempdir().expect("tempdir");
        let record = UsernameRecord::Unknown {
            username: "x".to_owned(),
        };
        let error = write_export(&dir.path().join("no-such-folder").join("x.json"), &record)
            .expect_err("must fail");
        assert_eq!(error.code, ErrorCode::Internal);
    }

    #[test]
    fn export_file_names_are_safe() {
        assert_eq!(
            export_file_name("golden_user", "20260301-120000"),
            "golden_user-20260301-120000.json"
        );
        assert_eq!(
            export_file_name("zo\u{eb}_\u{674e}\u{96f7}", "1"),
            "zo\u{eb}_\u{674e}\u{96f7}-1.json"
        );
        assert_eq!(
            export_file_name("a/b\\c:d*?\"<>|", "1"),
            "a_b_c_d______-1.json"
        );
        assert_eq!(export_file_name("dots...", "1"), "dots-1.json");
        assert_eq!(export_file_name("\u{0}\n", "1"), "__-1.json");
        assert_eq!(export_file_name("...", "1"), "username-1.json");
    }

    #[test]
    fn only_http_and_https_links_with_a_host_open() {
        for good in [
            "https://example.com/u/golden_user",
            "http://example.com",
            "https://cafe.example.com/zo\u{eb}_\u{674e}\u{96f7}",
        ] {
            assert!(validate_external_url(good).is_ok(), "{good}");
        }
        for bad in [
            "javascript:alert(1)",
            "JAVASCRIPT:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "data:text/html,<script>alert(1)</script>",
            "ms-settings:privacy",
            "example.com",
            "",
            "https://",
            "<img src=x onerror=alert(1)>",
        ] {
            let error = validate_external_url(bad).expect_err(bad);
            assert_eq!(error.code, ErrorCode::InvalidInput, "{bad}");
        }
    }

    fn refused(raw: &str) -> AppError {
        let error = validate_external_url(raw).expect_err(raw);
        assert_eq!(error.code, ErrorCode::InvalidInput, "{raw}");
        error
    }

    #[test]
    fn a_user_info_part_is_refused() {
        for bad in [
            "https://good.com@evil.com",
            "https://good.com@evil.com/path",
            "https://user:pass@example.com/",
            "https://:pass@example.com/",
            "https://@example.com/",
            "http://good.com%40x@evil.com",
        ] {
            let error = refused(bad);
            assert!(
                error.detail.as_deref().unwrap_or("").contains("user-info"),
                "{bad}: {error:?}"
            );
        }
        // An @ after the host is path or query, not user-info.
        let ok = validate_external_url("https://example.com/@golden_user?a=b@c").expect("ok");
        assert_eq!(ok.host_str(), Some("example.com"));
    }

    #[test]
    fn control_characters_tabs_and_newlines_are_refused_before_parsing() {
        // Each of these parses -- the parser strips or percent-encodes the
        // character -- to an address that differs from the one shown.
        for bad in [
            "https://exa\tmple.com/",
            "https://example.com/\nevil",
            "https://example.com/a\rb",
            "https://example.com/a\u{0}b",
            "https://example.com/\u{7f}",
            "\thttps://example.com/",
            "https://example.com/\u{1f}",
            " https://example.com/",
            "https://example.com/ ",
        ] {
            assert!(
                url::Url::parse(bad).is_ok(),
                "precondition: the parser accepts {bad:?}"
            );
            refused(bad);
        }
        // A bare control character in the detail is replaced, never echoed.
        let detail = refused("https://a\n.com").detail.expect("detail");
        assert!(!detail.contains('\n'), "{detail:?}");
    }

    #[test]
    fn non_web_schemes_and_hostless_addresses_are_refused() {
        for bad in [
            "http:",
            "http://",
            "https:",
            "http:/",
            "file:///C:/Windows/win.ini",
            "file://server/share/x",
            "javascript:alert(1)",
            "javascript://example.com/%0Aalert(1)",
            "data:text/html,<script>alert(1)</script>",
            "data:text/plain;base64,SGk=",
        ] {
            refused(bad);
        }
    }

    #[test]
    fn a_10000_character_url_is_refused() {
        let long = format!("https://example.com/{}", "a".repeat(10_000 - 20));
        assert_eq!(long.chars().count(), 10_000);
        let error = refused(&long);
        assert!(error.detail.as_deref().unwrap_or("").contains("2048"));
        // The limit itself is allowed, one past it is not.
        let at_limit = format!(
            "https://example.com/{}",
            "a".repeat(MAX_EXTERNAL_URL_LEN - 20)
        );
        assert!(validate_external_url(&at_limit).is_ok());
        refused(&format!("{at_limit}a"));
        // Normalisation can lengthen an address (percent-encoding); the
        // opened form is held to the same limit.
        let expands = format!("https://example.com/{}", "\u{e9}".repeat(1000));
        assert!(expands.chars().count() <= MAX_EXTERNAL_URL_LEN);
        refused(&expands);
    }

    #[test]
    fn a_normal_https_url_opens_as_its_normalised_form() {
        let raw = "https://example.com/u/golden_user?tab=posts&lang=en#about";
        let parsed = validate_external_url(raw).expect("ok");
        assert_eq!(parsed.as_str(), raw);
        assert_eq!(parsed.query(), Some("tab=posts&lang=en"));
        assert_eq!(parsed.fragment(), Some("about"));
        // What is opened is the normalised string, not the raw text.
        let parsed = validate_external_url("HTTPS://Example.COM/a b").expect("ok");
        assert_eq!(parsed.as_str(), "https://example.com/a%20b");
    }

    #[test]
    fn reveal_takes_a_name_never_a_path() {
        let dir = tempfile::tempdir().expect("tempdir");
        let database = dir.path().join("sift-osint.db");
        let config = dir.path().join("nested").join("config.toml");
        let env = environment(&database, &config);

        assert_eq!(
            reveal_action(&env, RevealTarget::Database).expect("folder"),
            RevealAction::OpenFolder(dir.path().to_path_buf())
        );
        assert_eq!(
            reveal_action(&env, RevealTarget::Config)
                .expect_err("nothing")
                .code,
            ErrorCode::NotFound
        );
        std::fs::write(&database, b"x").expect("w");
        assert_eq!(
            reveal_action(&env, RevealTarget::Database).expect("file"),
            RevealAction::Select(database.clone())
        );

        let parsed: Result<RevealTarget, _> = serde_json::from_str("\"C:/Windows\"");
        assert!(parsed.is_err(), "a path is not a target");
        let parsed: Result<RevealTarget, _> = serde_json::from_str("\"browser\"");
        assert_eq!(parsed.expect("a name"), RevealTarget::Browser);
    }
}
