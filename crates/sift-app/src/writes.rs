//! The writes that need no engine: saving settings and deleting a username.
//!
//! - [`save_settings`] / [`ai_save`]: a true merge into `config.toml`
//!   ([`sift_store::config_edit::merge_settings`]). Only the patched keys
//!   change; flag > config > default resolution is untouched, because nothing
//!   here resolves anything -- it only changes what the file says.
//! - [`delete_username`]: both tables, one locked transaction, all or nothing.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json};
use sift_store::config_edit::merge_settings;
use sift_store::db::SiftDb;
use sift_store::legacy::Environment;
use sift_store::paths::ai_config_path;

use crate::error::{AppError, ErrorCode};
use crate::settings::{SettingsView, get_settings};

/// Merge `patch` (dotted key -> value; `null` = back to the default, absent =
/// leave alone) into the settings file, then answer what the file now holds.
/// Errors: `invalid_input` (names the key), `config_unreadable`,
/// `config_newer_version`, `config_save_failed`.
pub fn save_settings(
    environment: &dyn Environment,
    patch: &Map<String, Json>,
) -> Result<SettingsView, AppError> {
    let path = ai_config_path(environment);
    merge_settings(&path, patch)?;
    Ok(get_settings(environment))
}

/// `ai_save`'s input (TAURI_UI_PLAN 4.3, Model setup).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct AiSaveRequest {
    pub model: String,
    pub base_url: String,
    #[serde(default)]
    pub models_dir: Option<String>,
    #[serde(default)]
    pub server_binary: Option<String>,
    #[serde(default)]
    pub temperature: Option<f64>,
    /// The `[ai] provider`. Absent = `llamacpp`: Model setup is the local
    /// path, and a local save must never keep a hosted provider beside a
    /// localhost URL. The cloud path names its provider.
    #[serde(default)]
    pub provider: Option<String>,
}

/// Writes only `[ai]`: the same merge, with the keys Model setup chose. An
/// optional field that is absent leaves the stored value alone, so a setup
/// that did not touch the models folder does not erase it.
pub fn ai_save(
    environment: &dyn Environment,
    request: &AiSaveRequest,
) -> Result<SettingsView, AppError> {
    let mut patch = Map::new();
    let provider = request.provider.as_deref().unwrap_or("llamacpp");
    // A different provider: its predecessor's key variable and pacing are
    // not this one's, so they go back to the provider's defaults.
    let stored = sift_store::config::load_settings_or_default(None, environment)
        .0
        .ai
        .map(|ai| ai.provider);
    if stored.as_deref().is_some_and(|stored| stored != provider) {
        patch.insert("ai.api_key_env".to_owned(), Json::Null);
        patch.insert("ai.requests_per_minute".to_owned(), Json::Null);
    }
    patch.insert("ai.provider".to_owned(), Json::from(provider));
    patch.insert("ai.model".to_owned(), Json::from(request.model.as_str()));
    patch.insert(
        "ai.base_url".to_owned(),
        Json::from(request.base_url.as_str()),
    );
    if let Some(folder) = &request.models_dir {
        patch.insert("ai.models_dir".to_owned(), Json::from(folder.as_str()));
    }
    if let Some(binary) = &request.server_binary {
        patch.insert("ai.server_binary".to_owned(), Json::from(binary.as_str()));
    }
    if let Some(temperature) = request.temperature {
        patch.insert("ai.temperature".to_owned(), Json::from(temperature));
    }
    save_settings(environment, &patch)
}

/// What `delete_username` answers: how many stored site results went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DeleteResult {
    pub deleted_results: i64,
}

/// Delete the username and every row stored for it, in one transaction that
/// holds the write lock from its first statement and rolls back entirely on
/// any failure. `not_found` when nothing is stored under that name.
pub fn delete_username(db: &SiftDb, username: &str) -> Result<DeleteResult, AppError> {
    match db.delete_username_locked(username)? {
        Some(deleted_results) => Ok(DeleteResult { deleted_results }),
        None => Err(
            AppError::new(ErrorCode::NotFound, "Nothing is stored for this username.")
                .with_detail(username.to_owned()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;
    use serde_json::json;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const OTHER: &str = "zo\u{eb}_\u{674e}\u{96f7}";

    fn sample_copy(dir: &tempfile::TempDir) -> PathBuf {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/sample.sqlite");
        let target = dir.path().join("sample.sqlite");
        std::fs::copy(source, &target).expect("copy");
        target
    }

    fn counts(db: &SiftDb, username: &str) -> (i64, i64) {
        let connection = db.store().connection();
        let users: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM usernames WHERE username = ?",
                params![username],
                |row| row.get(0),
            )
            .expect("count");
        let results: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM results r JOIN usernames u ON u.id = r.username_id \
                 WHERE u.username = ?",
                params![username],
                |row| row.get(0),
            )
            .expect("count");
        (users, results)
    }

    fn total_results(db: &SiftDb) -> i64 {
        db.store()
            .connection()
            .query_row("SELECT COUNT(*) FROM results", [], |row| row.get(0))
            .expect("count")
    }

    #[test]
    fn deletes_everything_for_that_username_and_nothing_else() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = SiftDb::open(&sample_copy(&dir).to_string_lossy()).expect("open");
        let (users, results) = counts(&db, "golden_user");
        assert_eq!(users, 1);
        assert!(results > 0);
        let other = counts(&db, OTHER);
        assert!(other.1 > 0, "precondition: the other username has rows");

        let answer = delete_username(&db, "golden_user").expect("delete");
        assert_eq!(answer.deleted_results, results);
        assert_eq!(counts(&db, "golden_user"), (0, 0));
        assert_eq!(counts(&db, OTHER), other);
        assert_eq!(total_results(&db), other.1);
        // No orphaned result rows.
        let orphans: i64 = db
            .store()
            .connection()
            .query_row(
                "SELECT COUNT(*) FROM results WHERE username_id NOT IN (SELECT id FROM usernames)",
                [],
                |row| row.get(0),
            )
            .expect("count");
        assert_eq!(orphans, 0);
        assert_eq!(
            serde_json::to_value(answer).expect("json"),
            json!({"deleted_results": results})
        );
    }

    /// Whether `needle` is in the database file or in the files SQLite keeps
    /// beside it (`-wal`, `-journal`).
    fn on_disk(path: &Path, needle: &str) -> bool {
        ["", "-wal", "-journal"].iter().any(|suffix| {
            let mut name = path.as_os_str().to_owned();
            name.push(suffix);
            std::fs::read(name)
                .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle.as_bytes()))
        })
    }

    /// Deleting a person's record has to take it off the disk, not only out
    /// of the app: SQLite by default leaves deleted text in the file until
    /// something else is written over it.
    #[test]
    fn a_deleted_username_leaves_no_text_in_the_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = sample_copy(&dir);
        // Long enough to need its own pages, as a stored web page does.
        let page = "text of the stored page ".repeat(2_000);
        let db = SiftDb::open(path.to_str().expect("utf-8")).expect("open");
        db.store()
            .connection()
            .execute(
                "UPDATE results SET response_text = ?1 WHERE username_id = \
                 (SELECT id FROM usernames WHERE username = 'golden_user')",
                params![page],
            )
            .expect("store a page");
        // The sample's calibration rows name golden_user as the account each
        // site was tried with. They are not part of the username's record.
        db.store()
            .connection()
            .execute("DELETE FROM site_calibration", [])
            .expect("clear calibration");
        assert!(on_disk(&path, "golden_user"));
        assert!(on_disk(&path, "text of the stored page"));

        delete_username(&db, "golden_user").expect("delete");

        // While the app still has the database open, and after it closes it.
        assert!(!on_disk(&path, "golden_user"));
        assert!(!on_disk(&path, "text of the stored page"));
        drop(db);
        assert!(!on_disk(&path, "golden_user"));
        assert!(!on_disk(&path, "text of the stored page"));
        assert!(on_disk(&path, OTHER), "the other username is still stored");
    }

    #[test]
    fn a_failure_part_way_rolls_everything_back() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = SiftDb::open(&sample_copy(&dir).to_string_lossy()).expect("open");
        let before = (counts(&db, "golden_user"), total_results(&db));
        // The results delete succeeds; the usernames delete is then refused.
        db.store()
            .connection()
            .execute_batch(
                "CREATE TEMP TRIGGER refuse_delete BEFORE DELETE ON usernames \
                 BEGIN SELECT RAISE(ABORT, 'forced failure'); END;",
            )
            .expect("trigger");
        let error = delete_username(&db, "golden_user").expect_err("forced");
        assert_eq!(error.code, ErrorCode::DatabaseUnavailable);
        assert!(
            db.store().connection().is_autocommit(),
            "no transaction left open"
        );
        assert_eq!((counts(&db, "golden_user"), total_results(&db)), before);
    }

    #[test]
    fn an_unknown_username_is_not_found() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db = SiftDb::open(&sample_copy(&dir).to_string_lossy()).expect("open");
        let before = total_results(&db);
        let error = delete_username(&db, "nobody_here").expect_err("unknown");
        assert_eq!(error.code, ErrorCode::NotFound);
        assert_eq!(total_results(&db), before);
    }

    fn environment(config: &Path) -> HashMap<String, String> {
        HashMap::from([(
            "SIFT_CONFIG".to_owned(),
            config.to_string_lossy().into_owned(),
        )])
    }

    #[test]
    fn save_settings_merges_and_answers_the_new_view() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        std::fs::write(&config, "# mine\n[scan]\ntimeout = 45\n").expect("write");
        let env = environment(&config);
        let patch = json!({"output.density": "compact", "scan.concurrency": 5});
        let view = save_settings(&env, patch.as_object().expect("map")).expect("save");
        assert_eq!(view.values.output.density, "compact");
        assert_eq!(view.values.scan.concurrency, 5);
        assert_eq!(view.values.scan.timeout, 45);
        let text = std::fs::read_to_string(&config).expect("read");
        assert!(text.starts_with("# mine\n"), "{text}");

        let bad = json!({"scan.timeout": 0});
        let error = save_settings(&env, bad.as_object().expect("map")).expect_err("bad");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert!(error.message.contains("scan.timeout"), "{}", error.message);
        assert_eq!(error.detail.as_deref(), Some("scan.timeout"));
    }

    #[test]
    fn save_settings_error_codes() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        let env = environment(&config);
        let patch = json!({"scan.timeout": 30});
        let patch = patch.as_object().expect("map");

        std::fs::write(&config, "version = 99\n").expect("write");
        let error = save_settings(&env, patch).expect_err("newer");
        assert_eq!(error.code, ErrorCode::ConfigNewerVersion);

        std::fs::write(&config, "[scan\n").expect("write");
        let error = save_settings(&env, patch).expect_err("broken");
        assert_eq!(error.code, ErrorCode::ConfigUnreadable);
    }

    #[test]
    fn ai_save_writes_only_ai_and_keeps_what_it_was_not_given() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            "[ai]\nbase_url = \"http://h:1\"\nmodel = \"old\"\nmodels_dir = \"D:/models\"\n\
             context_length = 16384\n\n[scan]\ntimeout = 45\n",
        )
        .expect("write");
        let env = environment(&config);
        let request: AiSaveRequest = serde_json::from_value(json!({
            "model": "qwen3", "base_url": "http://127.0.0.1:8080", "temperature": 0.2
        }))
        .expect("request");
        let view = ai_save(&env, &request).expect("save");
        let ai = view.values.ai.expect("ai");
        assert_eq!(ai.model, "qwen3");
        assert_eq!(ai.models_dir.as_deref(), Some("D:/models"));
        assert_eq!(ai.context_length, 16384);
        assert!((ai.temperature - 0.2).abs() < 1e-9);
        assert_eq!(view.values.scan.timeout, 45);
    }

    #[test]
    fn ai_save_switches_provider_and_drops_the_old_ones_key_variable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let config = dir.path().join("config.toml");
        std::fs::write(
            &config,
            "version = 9\n\n[ai]\nprovider = \"gemini\"\nbase_url = \"https://g.example/v1\"\n\
             model = \"gem\"\napi_key_env = \"MY_GEMINI\"\nrequests_per_minute = 5\n",
        )
        .expect("write");
        let env = environment(&config);
        // Same provider again: the key variable stays.
        let request: AiSaveRequest = serde_json::from_value(json!({
            "model": "gem2", "base_url": "https://g.example/v1", "provider": "gemini"
        }))
        .expect("request");
        let ai = ai_save(&env, &request)
            .expect("save")
            .values
            .ai
            .expect("ai");
        assert_eq!(ai.api_key_env.as_deref(), Some("MY_GEMINI"));
        // A local save (no provider) is llamacpp, without gemini's variable.
        let request: AiSaveRequest = serde_json::from_value(json!({
            "model": "qwen3", "base_url": "http://127.0.0.1:8080"
        }))
        .expect("request");
        let ai = ai_save(&env, &request)
            .expect("save")
            .values
            .ai
            .expect("ai");
        assert_eq!(ai.provider, "llamacpp");
        assert_eq!(ai.api_key_env, None);
        assert_eq!(ai.requests_per_minute, None);
    }
}
