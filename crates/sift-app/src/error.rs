//! `AppError`: every failure a command can return, as a value. Nothing
//! crosses the boundary to the window as a panic or a bare string.
//!
//! `code` is stable and the window switches on it; `message` is plain
//! language for the user; `detail` is the technical text for a Details box.

use serde::{Deserialize, Serialize};
use sift_store::config::ConfigError;
use sift_store::config_edit::MergeError;
use sift_store::people::{MAX_PERSON_NAME, PeopleError};
use sift_store::{ReadOnlyOpenError, StoreError};

/// Every error code the window can receive, spelled `snake_case` on the wire
/// (the TypeScript `ErrorCode` union in `apps/desktop/src/lib/api/types.ts`
/// mirrors it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Another long job is running.
    Busy,
    /// Unknown username, run or site.
    NotFound,
    /// Failed validation; the message names the field.
    InvalidInput,
    ConfigUnreadable,
    ConfigNewerVersion,
    ConfigSaveFailed,
    /// Cannot open, locked, corrupt, missing or outdated; `detail` has the
    /// SQLite class where there is one.
    DatabaseUnavailable,
    /// The site list failed to load.
    ManifestUnavailable,
    BrowserNotInstalled,
    BrowserConsentRequired,
    BrowserUnsupportedPlatform,
    BrowserOverrideMissing,
    BrowserDownloadFailed,
    /// A tampering signal: never retried elsewhere.
    BrowserVerificationFailed,
    BrowserLaunchFailed,
    BrowserBlocked,
    AiNotConfigured,
    AiEndpointUnreachable,
    AiServerNotFound,
    AiNoModels,
    AiModelFailed,
    /// A hosted provider was configured but the user has not agreed to send
    /// page text to it (at that endpoint) yet.
    AiConsentRequired,
    /// A hosted provider needs an API key and none is stored or set.
    AiKeyMissing,
    /// The provider refused the key.
    AiKeyRejected,
    /// The provider's allowance is spent; jobs stay pending.
    AiQuotaExhausted,
    /// Too many requests; retried, then given up on.
    AiRateLimited,
    ProxyInvalid,
    UpdateFailed,
    Cancelled,
    /// The engine part behind this command is not ported yet.
    NotAvailableYet,
    Internal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

/// The technical line for a store failure: the `sqlite3` class Python would
/// raise, where there is one, then SQLite's own message.
fn store_detail(error: &StoreError) -> String {
    match error.class() {
        Some(class) => format!("{}: {error}", class.python_name()),
        None => error.to_string(),
    }
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> Self {
        if let StoreError::NewerDatabase { found } = error {
            return AppError::new(ErrorCode::DatabaseUnavailable, error.to_string()).with_detail(
                format!(
                    "The file has format {found}; this version reads up to {}.",
                    sift_store::db::SCHEMA_VERSION
                ),
            );
        }
        AppError::new(
            ErrorCode::DatabaseUnavailable,
            "The database could not be read.",
        )
        .with_detail(store_detail(&error))
    }
}

impl From<PeopleError> for AppError {
    /// Each refusal says what to do about it.
    fn from(error: PeopleError) -> Self {
        let (code, message) = match error {
            PeopleError::Store(error) => return AppError::from(error),
            PeopleError::NameEmpty => (
                ErrorCode::InvalidInput,
                "Give this person a name.".to_owned(),
            ),
            PeopleError::NameTooLong => (
                ErrorCode::InvalidInput,
                format!("A name can be at most {MAX_PERSON_NAME} characters."),
            ),
            PeopleError::NameTaken(name) => (
                ErrorCode::InvalidInput,
                format!("There is already a person called {name}."),
            ),
            PeopleError::NoSuchPerson(name) => (
                ErrorCode::NotFound,
                format!("There is no person called {name} any more."),
            ),
            PeopleError::NothingStored(username) => (
                ErrorCode::NotFound,
                format!("Nothing is stored for {username}. Scan it first."),
            ),
            PeopleError::BelongsTo { username, owner } => (
                ErrorCode::InvalidInput,
                format!("{username} already belongs to {owner}. Remove it from {owner} first."),
            ),
        };
        AppError::new(code, message)
    }
}

impl From<ReadOnlyOpenError> for AppError {
    /// Plain language in `message`; the path and the missing columns, which
    /// only help a bug report, in `detail`.
    fn from(error: ReadOnlyOpenError) -> Self {
        match error {
            ReadOnlyOpenError::Missing(_) => {
                AppError::new(ErrorCode::DatabaseUnavailable, "No database was found.")
                    .with_detail(error.to_string())
            }
            ReadOnlyOpenError::SchemaOutdated { .. } => AppError::new(
                ErrorCode::DatabaseUnavailable,
                "The database was written by an older version of sift-osint. \
                 Open it once with sift-osint to update it, then reload.",
            )
            .with_detail(error.to_string()),
            ReadOnlyOpenError::Store(error) => AppError::from(error),
        }
    }
}

/// `validate`'s wording for a file whose `version` is above this build's.
/// `ConfigError` carries no separate variant for it, so the sentence is the
/// only signal (`sift_store::config`, the version check in `validate`).
const NEWER_VERSION_MARKER: &str = "written by a newer version";

/// Whether a config failure is "a newer build wrote this file".
pub(crate) fn is_newer_version(error: &ConfigError) -> bool {
    matches!(error, ConfigError::Invalid(message) if message.contains(NEWER_VERSION_MARKER))
}

impl From<ConfigError> for AppError {
    fn from(error: ConfigError) -> Self {
        let code = match &error {
            ConfigError::NotFound | ConfigError::NotConfigured(_) => ErrorCode::AiNotConfigured,
            ConfigError::Invalid(_) if is_newer_version(&error) => ErrorCode::ConfigNewerVersion,
            ConfigError::Unreadable(_) | ConfigError::Invalid(_) => ErrorCode::ConfigUnreadable,
            // `Io` only escapes from creating the folder on save.
            ConfigError::Save(_) | ConfigError::Io(_) => ErrorCode::ConfigSaveFailed,
        };
        AppError::new(code, error.to_string())
    }
}

impl From<MergeError> for AppError {
    /// `invalid_input` names the key in its message (TAURI_UI_PLAN 4.3) and
    /// carries it alone in `detail`, for the window to point at the row.
    fn from(error: MergeError) -> Self {
        match error {
            MergeError::InvalidValue { key, message } => AppError::new(
                ErrorCode::InvalidInput,
                format!("The value for {key} was refused: {message}"),
            )
            .with_detail(key),
            MergeError::Unreadable(message) => AppError::new(ErrorCode::ConfigUnreadable, message),
            MergeError::NewerVersion(message) => {
                AppError::new(ErrorCode::ConfigNewerVersion, message)
            }
            MergeError::Save(message) => AppError::new(ErrorCode::ConfigSaveFailed, message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialises_as_the_plan_spells_it() {
        let error = AppError::new(ErrorCode::NotAvailableYet, "later");
        assert_eq!(
            serde_json::to_string(&error).expect("json"),
            r#"{"code":"not_available_yet","message":"later"}"#
        );
        let error = AppError::new(ErrorCode::DatabaseUnavailable, "x").with_detail("d");
        assert_eq!(
            serde_json::to_string(&error).expect("json"),
            r#"{"code":"database_unavailable","message":"x","detail":"d"}"#
        );
    }

    #[test]
    fn config_errors_map_to_codes() {
        let newer = ConfigError::Invalid(
            "Invalid AI configuration at x: 1 validation error for SiftSettings\nversion\n  \
             Value error, is 10, but this build of Sift understands 9. The file was \
             written by a newer version"
                .to_owned(),
        );
        assert_eq!(AppError::from(newer).code, ErrorCode::ConfigNewerVersion);
        assert_eq!(
            AppError::from(ConfigError::Invalid("bad key".to_owned())).code,
            ErrorCode::ConfigUnreadable
        );
        assert_eq!(
            AppError::from(ConfigError::NotFound).code,
            ErrorCode::AiNotConfigured
        );
    }

    #[test]
    fn a_newer_database_says_what_to_do() {
        let error = AppError::from(ReadOnlyOpenError::Store(StoreError::NewerDatabase {
            found: 7,
        }));
        assert_eq!(error.code, ErrorCode::DatabaseUnavailable);
        assert!(
            error.message.contains("Update sift-osint"),
            "{}",
            error.message
        );
        assert!(
            error
                .detail
                .is_some_and(|detail| detail.contains("format 7"))
        );
    }

    #[test]
    fn an_outdated_database_is_unavailable_in_plain_words() {
        let error = AppError::from(ReadOnlyOpenError::SchemaOutdated {
            path: "C:/data/sift-osint.db".into(),
            missing: vec!["results.transport".to_owned()],
        });
        assert_eq!(error.code, ErrorCode::DatabaseUnavailable);
        assert!(error.message.contains("older version"), "{}", error.message);
        assert!(!error.message.contains("results.transport"));
        assert!(
            error
                .detail
                .as_deref()
                .is_some_and(|detail| detail.contains("results.transport"))
        );
    }
}
