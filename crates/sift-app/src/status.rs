//! `app_status`: what the window needs at start-up and after any job. It
//! never fails; every problem is a field.
//!
//! Reduced to what this crate can know. The `browser` state,
//! `paths.browser_cache` and `active_job` are the desktop app's to add (it
//! owns the browser and the job slot); they are absent here rather than
//! present with made-up values.

use std::path::Path;
use std::sync::OnceLock;

use serde::Serialize;
use sift_core::sites::SitesInformation;
use sift_store::config::{ConfigError, load_ai_settings, read_settings};
use sift_store::db::SiftDb;
use sift_store::legacy::Environment;
use sift_store::paths::{
    PathContext, Resolution, ai_config_path, database_resolution, default_database_path,
};

use crate::error::is_newer_version;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppStatus {
    pub app_version: String,
    pub capabilities: Capabilities,
    pub paths: AppPaths,
    /// No config file and no database.
    pub first_run: bool,
    /// The database in use is the one at the old "Sherlock" location, because
    /// nothing exists at the new one yet.
    pub legacy_data_found: bool,
    pub config: ConfigStatus,
    pub database: DatabaseStatus,
    pub manifest: ManifestStatus,
    pub ai: AiStatus,
}

/// Which engine parts this build contains. All false in the Viewer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Capabilities {
    pub scan: bool,
    pub ai: bool,
    pub calibration: bool,
    pub updater: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppPaths {
    pub database: String,
    pub config: String,
    /// The stealth browser's cache folder. Left out here: sift-app knows
    /// nothing of the browser, and the desktop app fills it in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_cache: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigState {
    Ok,
    Missing,
    Unreadable,
    NewerVersion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ConfigStatus {
    pub state: ConfigState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DatabaseState {
    Ok,
    Missing,
    /// Cannot be opened, is not a database, or has a schema older than the
    /// read queries; `message` says which.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DatabaseStatus {
    pub state: DatabaseState,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ManifestState {
    Ok,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ManifestStatus {
    pub state: ManifestState,
    pub site_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiStatus {
    /// `load_ai_settings` succeeds: an `[ai]` section, and a valid
    /// `LLAMA_SERVER_BASE_URL` if one is set.
    pub configured: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The URL a run would use, after the environment override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    /// `base_url` came from `LLAMA_SERVER_BASE_URL`, not the file. Never true
    /// for a cloud provider, which the variable does not redirect.
    pub base_url_from_env: bool,
    pub is_cloud: bool,
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The bundled manifest's site count, parsed once per process: it is compiled
/// in and cannot change while the app runs.
fn manifest_status() -> ManifestStatus {
    static LOADED: OnceLock<Result<usize, String>> = OnceLock::new();
    match LOADED.get_or_init(|| {
        SitesInformation::bundled()
            .map(|sites| sites.len())
            .map_err(|error| error.to_string())
    }) {
        Ok(count) => ManifestStatus {
            state: ManifestState::Ok,
            site_count: *count,
            message: None,
        },
        Err(message) => ManifestStatus {
            state: ManifestState::Failed,
            site_count: 0,
            message: Some(message.clone()),
        },
    }
}

fn config_status(path: &Path) -> ConfigStatus {
    match read_settings(path) {
        Ok(_) => ConfigStatus {
            state: ConfigState::Ok,
            message: None,
        },
        Err(ConfigError::NotFound) => ConfigStatus {
            state: ConfigState::Missing,
            message: None,
        },
        Err(error) => ConfigStatus {
            state: if is_newer_version(&error) {
                ConfigState::NewerVersion
            } else {
                ConfigState::Unreadable
            },
            message: Some(error.to_string()),
        },
    }
}

fn database_status(path: &Path) -> DatabaseStatus {
    if !path.exists() {
        return DatabaseStatus {
            state: DatabaseState::Missing,
            message: None,
        };
    }
    // The read-only open is the check: it never creates or migrates, and it
    // reports an outdated schema by name.
    match SiftDb::open_read_only(&path_text(path)) {
        Ok(db) => {
            let _ = db.close();
            DatabaseStatus {
                state: DatabaseState::Ok,
                message: None,
            }
        }
        Err(error) => DatabaseStatus {
            state: DatabaseState::Unavailable,
            message: Some(error.to_string()),
        },
    }
}

fn ai_status(config_path: &Path, environment: &dyn Environment) -> AiStatus {
    let env_base_url = environment
        .get("LLAMA_SERVER_BASE_URL")
        .filter(|value| !value.is_empty());
    match load_ai_settings(Some(config_path), environment) {
        Ok(ai) => AiStatus {
            configured: true,
            base_url_from_env: env_base_url.is_some() && !ai.is_cloud(),
            is_cloud: ai.is_cloud(),
            provider: Some(ai.provider),
            model: Some(ai.model),
            base_url: Some(ai.base_url),
        },
        // Not usable as configured -- no `[ai]`, an unreadable file, or an
        // invalid override. Still say what the file holds, if anything.
        Err(_) => match read_settings(config_path)
            .ok()
            .and_then(|settings| settings.ai)
        {
            Some(ai) => AiStatus {
                configured: false,
                base_url_from_env: false,
                is_cloud: ai.is_cloud(),
                provider: Some(ai.provider),
                model: Some(ai.model),
                base_url: Some(ai.base_url),
            },
            None => AiStatus {
                configured: false,
                provider: None,
                model: None,
                base_url: None,
                base_url_from_env: false,
                is_cloud: false,
            },
        },
    }
}

/// Whether `database_resolution` lands on the legacy file: no override, no
/// file at the new location, a file at the old one (`prefer_existing`).
fn uses_legacy_database(environment: &dyn Environment) -> bool {
    let context = PathContext {
        environment,
        ..PathContext::current()
    };
    match database_resolution(&context) {
        Resolution::Override(_) => false,
        Resolution::Candidates { new, legacy } => {
            !Path::new(&new).exists() && Path::new(&legacy).exists()
        }
    }
}

/// The app's state, read from the same places the CLI reads: paths from
/// `sift-store` (`SIFT_DB`, `SIFT_CONFIG`, the `SHERLOCK_*` fallbacks and the
/// legacy folders), `LLAMA_SERVER_BASE_URL` for the model endpoint.
pub fn app_status(environment: &dyn Environment) -> AppStatus {
    let database_path = default_database_path(environment);
    let config_path = ai_config_path(environment);
    let config = config_status(&config_path);
    let database = database_status(&database_path);
    AppStatus {
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        capabilities: Capabilities {
            scan: false,
            ai: false,
            calibration: false,
            updater: false,
        },
        paths: AppPaths {
            database: path_text(&database_path),
            config: path_text(&config_path),
            browser_cache: None,
        },
        first_run: config.state == ConfigState::Missing && database.state == DatabaseState::Missing,
        legacy_data_found: uses_legacy_database(environment),
        ai: ai_status(&config_path, environment),
        config,
        database,
        manifest: manifest_status(),
    }
}
