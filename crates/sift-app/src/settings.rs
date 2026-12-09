//! `get_settings`: the stored settings, the defaults and the allowed values,
//! read with the same loader the CLI uses. Never writes or creates the file.
//!
//! A file the loader refuses is reported in `state` and the values fall back
//! to the defaults, as the CLI falls back (`load_settings_or_default`).

use std::path::Path;

use serde::Serialize;
use sift_store::config::{
    AiSettings, ConfigError, DEFAULT_AI_CONTEXT_LENGTH, DEFAULT_AI_TEMPERATURE,
    DEFAULT_LLAMACPP_BASE_URL, SiftSettings, THEME_CHOICES, TRANSPORT_CHOICES, read_settings,
};
use sift_store::legacy::Environment;
use sift_store::paths::ai_config_path;

use crate::error::is_newer_version;
use crate::status::ConfigState;

/// `scan.concurrency` choices (TAURI_UI_PLAN 3.4).
pub const CONCURRENCY_CHOICES: &[i64] = &[1, 5, 10, 20, 30, 50, 75, 100];
/// `scan.timeout` choices, seconds (TAURI_UI_PLAN 3.4).
pub const TIMEOUT_CHOICES: &[i64] = &[10, 15, 30, 45, 60, 90, 120];
/// `ai.context_length` steps, 2048 to 131072 (TAURI_UI_PLAN 3.4).
pub const CONTEXT_LENGTH_CHOICES: &[i64] = &[2048, 4096, 8192, 16384, 32768, 65536, 131072];

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiValues {
    pub provider: String,
    pub base_url: String,
    pub model: String,
    pub models_dir: Option<String>,
    pub server_binary: Option<String>,
    pub temperature: f64,
    pub context_length: i64,
    pub api_key_env: Option<String>,
    pub requests_per_minute: Option<i64>,
}

impl From<&AiSettings> for AiValues {
    fn from(ai: &AiSettings) -> Self {
        Self {
            provider: ai.provider.clone(),
            base_url: ai.base_url.clone(),
            model: ai.model.clone(),
            models_dir: ai.models_dir.clone(),
            server_binary: ai.server_binary.clone(),
            temperature: ai.temperature,
            context_length: ai.context_length,
            api_key_env: ai.api_key_env.clone(),
            requests_per_minute: ai.requests_per_minute,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScanValues {
    pub transport: String,
    pub concurrency: i64,
    pub timeout: i64,
    pub proxy: Option<String>,
    pub nsfw: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutputValues {
    pub color: bool,
    pub verbose: bool,
    pub theme: String,
    pub density: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateValues {
    pub check_on_startup: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsValues {
    pub ai: Option<AiValues>,
    pub scan: ScanValues,
    pub output: OutputValues,
    pub update: UpdateValues,
}

impl From<&SiftSettings> for SettingsValues {
    fn from(settings: &SiftSettings) -> Self {
        Self {
            ai: settings.ai.as_ref().map(AiValues::from),
            scan: ScanValues {
                transport: settings.scan.transport.clone(),
                concurrency: settings.scan.concurrency,
                timeout: settings.scan.timeout,
                proxy: settings.scan.proxy.clone(),
                nsfw: settings.scan.nsfw,
            },
            output: OutputValues {
                color: settings.output.color,
                verbose: settings.output.verbose,
                theme: settings.output.theme.clone(),
                // `[output] density`: the Rust loader knows the key; the
                // Python CLI does not yet, so the writer leaves it out while
                // it is the default.
                density: settings.output.density.clone(),
            },
            update: UpdateValues {
                check_on_startup: settings.update.check_on_startup,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SettingsChoices {
    pub transport: Vec<String>,
    pub theme: Vec<String>,
    pub concurrency: Vec<i64>,
    pub timeout: Vec<i64>,
    pub context_length: Vec<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct EnvOverrides {
    /// `LLAMA_SERVER_BASE_URL`, as set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsView {
    pub path: String,
    pub state: ConfigState,
    pub values: SettingsValues,
    /// Same shape as `values`, with `ai` filled in with its defaults.
    pub defaults: SettingsValues,
    pub choices: SettingsChoices,
    pub env_overrides: EnvOverrides,
}

fn default_values() -> SettingsValues {
    let mut defaults = SettingsValues::from(&SiftSettings::default());
    defaults.ai = Some(AiValues {
        provider: "llamacpp".to_owned(),
        base_url: DEFAULT_LLAMACPP_BASE_URL.to_owned(),
        model: String::new(),
        models_dir: None,
        server_binary: None,
        temperature: DEFAULT_AI_TEMPERATURE,
        context_length: DEFAULT_AI_CONTEXT_LENGTH,
        api_key_env: None,
        requests_per_minute: None,
    });
    defaults
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// The settings file as the CLI would read it. Missing, unreadable and
/// newer-version files are states, not errors.
pub fn get_settings(environment: &dyn Environment) -> SettingsView {
    let path = ai_config_path(environment);
    let (state, stored) = read(&path);
    SettingsView {
        path: path.to_string_lossy().into_owned(),
        state,
        values: SettingsValues::from(&stored),
        defaults: default_values(),
        choices: SettingsChoices {
            transport: strings(TRANSPORT_CHOICES),
            theme: strings(THEME_CHOICES),
            concurrency: CONCURRENCY_CHOICES.to_vec(),
            timeout: TIMEOUT_CHOICES.to_vec(),
            context_length: CONTEXT_LENGTH_CHOICES.to_vec(),
        },
        env_overrides: EnvOverrides {
            base_url: environment
                .get("LLAMA_SERVER_BASE_URL")
                .filter(|value| !value.is_empty()),
        },
    }
}

fn read(path: &Path) -> (ConfigState, SiftSettings) {
    match read_settings(path) {
        Ok(settings) => (ConfigState::Ok, settings),
        Err(ConfigError::NotFound) => (ConfigState::Missing, SiftSettings::default()),
        Err(error) if is_newer_version(&error) => {
            (ConfigState::NewerVersion, SiftSettings::default())
        }
        Err(_) => (ConfigState::Unreadable, SiftSettings::default()),
    }
}
