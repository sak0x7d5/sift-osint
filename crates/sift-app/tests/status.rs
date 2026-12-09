//! `app_status` against an explicit environment, so the real per-user config
//! and database are never read.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use sift_app::{ConfigState, DatabaseState, ManifestState, app_status};

fn env(pairs: &[(&str, &Path)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.to_string_lossy().into_owned()))
        .collect()
}

fn golden_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/sample.sqlite")
}

/// A private, per-process copy of the golden database. SQLite leaves
/// `-shm`/`-wal` files beside whatever it opens in WAL mode, and those beside
/// the fixture break the Python golden-baseline tests, so nothing here ever
/// opens `tests/golden/sample.sqlite` itself.
fn sample() -> PathBuf {
    static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    COPY.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sift-golden-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir for the golden copy");
        let path = dir.join("sample.sqlite");
        std::fs::copy(golden_source(), &path).expect("copy sample.sqlite");
        path
    })
    .clone()
}

#[test]
fn a_fresh_machine_is_a_first_run_and_nothing_is_created() {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = dir.path().join("data").join("sift-osint.db");
    let config = dir.path().join("config").join("config.toml");
    let status = app_status(&env(&[("SIFT_DB", &database), ("SIFT_CONFIG", &config)]));

    assert!(status.first_run);
    assert!(!status.legacy_data_found, "an override is never legacy");
    assert_eq!(status.config.state, ConfigState::Missing);
    assert_eq!(status.database.state, DatabaseState::Missing);
    assert_eq!(status.paths.database, database.to_string_lossy());
    assert_eq!(status.paths.config, config.to_string_lossy());
    assert!(!status.ai.configured);
    assert_eq!(status.ai.provider, None);
    assert_eq!(status.manifest.state, ManifestState::Ok);
    assert!(status.manifest.site_count > 100);
    assert!(!status.capabilities.scan && !status.capabilities.ai);
    assert!(
        !database.parent().expect("parent").exists(),
        "created a folder"
    );

    // Absent optionals are omitted from the JSON, matching the optional
    // (`message?`) fields of the TypeScript `AppStatus` type.
    let wire = serde_json::to_value(&status).expect("json");
    assert_eq!(wire["config"], serde_json::json!({"state": "missing"}));
    assert!(wire.get("browser").is_none() && wire.get("active_job").is_none());
}

#[test]
fn an_existing_database_and_config_are_reported_ok() {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = dir.path().join("sift-osint.db");
    std::fs::copy(sample(), &database).expect("copy");
    let config = dir.path().join("config.toml");
    std::fs::write(
        &config,
        "version = 9\n\n[ai]\nprovider = \"llamacpp\"\nbase_url = \"http://127.0.0.1:8080\"\nmodel = \"m.gguf\"\n",
    )
    .expect("config");
    let before = std::fs::read(&database).expect("bytes");

    let mut environment = env(&[("SIFT_DB", &database), ("SIFT_CONFIG", &config)]);
    let status = app_status(&environment);
    assert!(!status.first_run);
    assert_eq!(
        status.database.state,
        DatabaseState::Ok,
        "{:?}",
        status.database
    );
    assert_eq!(status.config.state, ConfigState::Ok, "{:?}", status.config);
    assert!(status.ai.configured);
    assert_eq!(status.ai.model.as_deref(), Some("m.gguf"));
    assert!(!status.ai.base_url_from_env);
    assert!(!status.ai.is_cloud);
    assert_eq!(std::fs::read(&database).expect("bytes"), before);

    environment.insert(
        "LLAMA_SERVER_BASE_URL".to_owned(),
        "http://127.0.0.1:9999".to_owned(),
    );
    let status = app_status(&environment);
    assert!(status.ai.base_url_from_env);
    assert_eq!(status.ai.base_url.as_deref(), Some("http://127.0.0.1:9999"));
}

#[test]
fn problems_are_fields_not_failures() {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = dir.path().join("not-a-db.db");
    std::fs::write(
        &database,
        b"this is not sqlite, just text that is long enough",
    )
    .expect("w");
    let config = dir.path().join("config.toml");
    std::fs::write(&config, "version = 99\n").expect("config");

    let status = app_status(&env(&[("SIFT_DB", &database), ("SIFT_CONFIG", &config)]));
    assert_eq!(status.database.state, DatabaseState::Unavailable);
    assert!(status.database.message.is_some());
    assert_eq!(
        status.config.state,
        ConfigState::NewerVersion,
        "{:?}",
        status.config
    );

    std::fs::write(&config, "this is = = not toml").expect("config");
    let status = app_status(&env(&[("SIFT_DB", &database), ("SIFT_CONFIG", &config)]));
    assert_eq!(status.config.state, ConfigState::Unreadable);
}
