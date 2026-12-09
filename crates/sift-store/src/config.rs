//! The stored configuration file (`ai_config.py`).
//!
//! NATIVE ONLY, not bridged to Python. The Python surface of this module is
//! pydantic models -- `SiftSettings.model_copy`, `model_fields`, `ValidationError`
//! -- consumed by the TUI and by `settings.py`'s editable-field table. A Rust
//! loader behind those names would still have to hand pydantic a dict to
//! validate, so Python would run both implementations and Rust would decide
//! nothing. This is the version the Rust CLI and the desktop app will use, and
//! `tests/golden/settings/` holds what it must reproduce.
//!
//! What it reproduces, observably:
//!
//! - Same file, same place: `config.toml` under the per-user config dir, with
//!   `SIFT_CONFIG` / `SHERLOCK_CONFIG` overrides and the legacy `sherlock`
//!   directory used until a new file exists ([`crate::paths`]).
//! - Same schema: unknown keys are refused (pydantic `extra="forbid"`), a file
//!   from a newer build is refused with a sentence, retired AI keys are dropped
//!   on read, and a pre-9 `scan.webbrowser` boolean becomes `scan.transport`.
//!   Values are coerced the way pydantic's lax mode coerces TOML's types.
//! - Same output: [`save_settings`] writes what `tomli_w.dumps(model_dump(
//!   exclude_none=True))` writes, byte for byte -- canonical section and key
//!   order, comments NOT preserved. That is a re-serialisation of the parsed
//!   model, not an edit of the file, and matching it is the requirement: a
//!   format-preserving writer would produce files Python never wrote.
//! - Same merge: [`save_ai_settings`] loads the whole file and replaces only
//!   `[ai]`, so changing model keeps every scan and output preference. Like
//!   Python, a file that fails to LOAD merges as all-defaults (see the report
//!   on that function).
//!
//! Error TEXT from the TOML parser differs: Python's comes from `tomllib`,
//! this from the `toml` crate. The error kind and its prefix
//! ("Unable to read AI configuration at ...") match, and validation errors
//! carry the same first line ("N validation error(s) for SiftSettings").

use std::path::{Path, PathBuf};

use serde_json::{Value as Json, json};
use toml::{Table, Value as Toml};

use crate::legacy::Environment;
use crate::pyfmt::float_repr;

pub const CONFIG_VERSION: i64 = 9;
pub const DEFAULT_LLAMACPP_BASE_URL: &str = "http://127.0.0.1:8080";
pub const DEFAULT_GEMINI_BASE_URL: &str = "https://generativelanguage.googleapis.com/v1beta/openai";
pub const DEFAULT_GEMINI_API_KEY_ENV: &str = "GEMINI_API_KEY";
/// Every `[ai] provider` the file accepts. Everything but `llamacpp` is a
/// hosted provider (`sift-ai`'s `CLOUD_PRESETS`).
pub const AI_PROVIDERS: &[&str] = &[
    "llamacpp",
    "gemini",
    "openai",
    "openrouter",
    "groq",
    "openai_compatible",
    "anthropic",
];
/// Hosted providers: `LLAMA_SERVER_BASE_URL` never redirects them, and
/// their Pass 2 fingerprints carry the global-synthesis strategy.
pub const CLOUD_PROVIDERS: &[&str] = &[
    "gemini",
    "openai",
    "openrouter",
    "groq",
    "openai_compatible",
    "anthropic",
];
pub const DEFAULT_AI_TEMPERATURE: f64 = 0.1;
pub const DEFAULT_AI_CONTEXT_LENGTH: i64 = 8192;
pub const RETIRED_AI_KEYS: &[&str] = &["unload_after_minutes"];
pub const DEFAULT_SCAN_CONCURRENCY: i64 = 30;
pub const DEFAULT_SCAN_TIMEOUT: i64 = 60;
pub const TRANSPORT_CHOICES: &[&str] = &["auto", "browser", "http"];
pub const DEFAULT_SCAN_TRANSPORT: &str = "auto";
pub const DEFAULT_THEME: &str = "sift";
pub const LEGACY_DEFAULT_THEME: &str = "sherlock";
/// `[output] density`: the desktop window's row density. Rust-only so far:
/// Python's `OutputSettings` does not know the key yet and refuses a file
/// that holds it, so writers here leave it out while it is the default.
pub const DENSITY_CHOICES: &[&str] = &["comfortable", "compact"];
pub const DEFAULT_DENSITY: &str = "comfortable";
pub const THEME_CHOICES: &[&str] = &[
    DEFAULT_THEME,
    "amoled",
    "amoled-violet",
    "amoled-mono",
    "nord",
    "tokyo-night",
    "dracula",
    "catppuccin-mocha",
    "gruvbox",
    "solarized-light",
];

const NOT_CONFIGURED: &str = "AI is not configured. Run `sift-osint setup ai` first.";

/// `AIConfigError` and its subclass `AIConfigNotFound`, plus the raw OSError
/// Python lets escape from `mkdir` in `save_settings`.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// No file at all: the ordinary state of a fresh install.
    #[error("{NOT_CONFIGURED}")]
    NotFound,
    /// The file has no `[ai]` section, or `LLAMA_SERVER_BASE_URL` is invalid.
    #[error("{0}")]
    NotConfigured(String),
    /// Present but unreadable or not TOML.
    #[error("{0}")]
    Unreadable(String),
    /// TOML, but not a valid config.
    #[error("{0}")]
    Invalid(String),
    /// Writing the file failed.
    #[error("{0}")]
    Save(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq)]
pub struct AiSettings {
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

impl AiSettings {
    /// A validated llama.cpp configuration with every default.
    pub fn new(base_url: &str, model: &str) -> std::result::Result<Self, String> {
        Ok(Self {
            provider: "llamacpp".to_owned(),
            base_url: validate_base_url(base_url)?,
            model: validate_model(model)?,
            models_dir: None,
            server_binary: None,
            temperature: DEFAULT_AI_TEMPERATURE,
            context_length: DEFAULT_AI_CONTEXT_LENGTH,
            api_key_env: None,
            requests_per_minute: None,
        })
    }

    pub fn is_cloud(&self) -> bool {
        CLOUD_PROVIDERS.contains(&self.provider.as_str())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScanSettings {
    pub concurrency: i64,
    pub timeout: i64,
    pub proxy: Option<String>,
    pub nsfw: bool,
    pub transport: String,
}

impl Default for ScanSettings {
    fn default() -> Self {
        Self {
            concurrency: DEFAULT_SCAN_CONCURRENCY,
            timeout: DEFAULT_SCAN_TIMEOUT,
            proxy: None,
            nsfw: false,
            transport: DEFAULT_SCAN_TRANSPORT.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct OutputSettings {
    pub color: bool,
    pub verbose: bool,
    pub theme: String,
    /// See [`DENSITY_CHOICES`]. Not in [`SiftSettings::to_json`], which is
    /// Python's `model_dump` and has no such field yet.
    pub density: String,
}

impl Default for OutputSettings {
    fn default() -> Self {
        Self {
            color: true,
            verbose: false,
            theme: DEFAULT_THEME.to_owned(),
            density: DEFAULT_DENSITY.to_owned(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct UpdateSettings {
    pub check_on_startup: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SiftSettings {
    pub version: i64,
    pub ai: Option<AiSettings>,
    pub scan: ScanSettings,
    pub output: OutputSettings,
    pub update: UpdateSettings,
}

impl Default for SiftSettings {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            ai: None,
            scan: ScanSettings::default(),
            output: OutputSettings::default(),
            update: UpdateSettings::default(),
        }
    }
}

impl SiftSettings {
    /// `model_dump(mode="json")`: every field, None as null, pydantic's order.
    pub fn to_json(&self) -> Json {
        let ai = self.ai.as_ref().map_or(Json::Null, |ai| {
            json!({
                "provider": ai.provider,
                "base_url": ai.base_url,
                "model": ai.model,
                "models_dir": ai.models_dir,
                "server_binary": ai.server_binary,
                "temperature": ai.temperature,
                "context_length": ai.context_length,
                "api_key_env": ai.api_key_env,
                "requests_per_minute": ai.requests_per_minute,
            })
        });
        json!({
            "version": self.version,
            "ai": ai,
            "scan": {
                "concurrency": self.scan.concurrency,
                "timeout": self.scan.timeout,
                "proxy": self.scan.proxy,
                "nsfw": self.scan.nsfw,
                "transport": self.scan.transport,
            },
            "output": {
                "color": self.output.color,
                "verbose": self.output.verbose,
                "theme": self.output.theme,
            },
            "update": {"check_on_startup": self.update.check_on_startup},
        })
    }
}

// --------------------------------------------------------------------------
// Validation: pydantic v2 lax mode, as applied to what TOML can hold.
// --------------------------------------------------------------------------

struct Errors {
    lines: Vec<(String, String)>,
}

impl Errors {
    fn push(&mut self, location: &str, message: impl Into<String>) {
        self.lines.push((location.to_owned(), message.into()));
    }

    /// pydantic's `str(ValidationError)`, minus its per-error metadata suffix.
    fn render(&self) -> String {
        let count = self.lines.len();
        let noun = if count == 1 { "error" } else { "errors" };
        let mut text = format!("{count} validation {noun} for SiftSettings");
        for (location, message) in &self.lines {
            text.push_str(&format!("\n{location}\n  {message}"));
        }
        text
    }
}

pub(crate) fn coerce_int(value: &Toml) -> std::result::Result<i64, String> {
    const MESSAGE: &str = "Input should be a valid integer";
    match value {
        Toml::Integer(number) => Ok(*number),
        Toml::Boolean(flag) => Ok(i64::from(*flag)),
        Toml::Float(number) if number.is_finite() && number.fract() == 0.0 => Ok(*number as i64),
        Toml::Float(_) => Err(format!("{MESSAGE}, got a number with a fractional part")),
        Toml::String(text) => text
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("{MESSAGE}, unable to parse string as an integer")),
        _ => Err(MESSAGE.to_owned()),
    }
}

fn coerce_float(value: &Toml) -> std::result::Result<f64, String> {
    match value {
        Toml::Float(number) => Ok(*number),
        Toml::Integer(number) => Ok(*number as f64),
        Toml::Boolean(flag) => Ok(f64::from(u8::from(*flag))),
        Toml::String(text) => text.trim().parse::<f64>().map_err(|_| {
            "Input should be a valid number, unable to parse string as a number".to_owned()
        }),
        _ => Err("Input should be a valid number".to_owned()),
    }
}

fn coerce_bool(value: &Toml) -> std::result::Result<bool, String> {
    const MESSAGE: &str = "Input should be a valid boolean";
    match value {
        Toml::Boolean(flag) => Ok(*flag),
        Toml::Integer(0) => Ok(false),
        Toml::Integer(1) => Ok(true),
        Toml::Float(number) if *number == 0.0 => Ok(false),
        Toml::Float(number) if *number == 1.0 => Ok(true),
        Toml::String(text) => match text.trim().to_lowercase().as_str() {
            "0" | "off" | "f" | "false" | "n" | "no" => Ok(false),
            "1" | "on" | "t" | "true" | "y" | "yes" => Ok(true),
            _ => Err(format!("{MESSAGE}, unable to interpret input")),
        },
        _ => Err(MESSAGE.to_owned()),
    }
}

fn coerce_str(value: &Toml) -> std::result::Result<String, String> {
    match value {
        Toml::String(text) => Ok(text.clone()),
        _ => Err("Input should be a valid string".to_owned()),
    }
}

fn literal(value: &Toml, choices: &[&str]) -> std::result::Result<String, String> {
    match value {
        Toml::String(text) if choices.contains(&text.as_str()) => Ok(text.clone()),
        _ => {
            let quoted: Vec<String> = choices.iter().map(|choice| format!("'{choice}'")).collect();
            let (last, rest) = quoted
                .split_last()
                .map_or(("", &[][..]), |(l, r)| (l.as_str(), r));
            let options = if rest.is_empty() {
                last.to_owned()
            } else {
                format!("{} or {last}", rest.join(", "))
            };
            Err(format!("Input should be {options}"))
        }
    }
}

/// `AISettings.validate_base_url`.
pub fn validate_base_url(value: &str) -> std::result::Result<String, String> {
    let value = value.trim().trim_end_matches('/').to_owned();
    let (scheme, netloc) = url_scheme_and_netloc(&value);
    if !(scheme == "http" || scheme == "https") || netloc.is_empty() {
        return Err("must be an absolute HTTP(S) URL".to_owned());
    }
    Ok(value)
}

fn validate_model(value: &str) -> std::result::Result<String, String> {
    let value = value.trim();
    if value.is_empty() {
        return Err("must not be empty".to_owned());
    }
    Ok(value.to_owned())
}

/// The scheme (lowercased) and netloc `urllib.parse.urlsplit` would report.
fn url_scheme_and_netloc(url: &str) -> (String, String) {
    let url: String = url
        .trim_start_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut scheme = String::new();
    let mut rest = url.as_str();
    if let Some(index) = url.find(':') {
        let candidate = &url[..index];
        let valid = index > 0
            && candidate
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphabetic())
            && candidate
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if valid {
            scheme = candidate.to_ascii_lowercase();
            rest = &url[index + 1..];
        }
    }
    let netloc = match rest.strip_prefix("//") {
        Some(after) => after.split(['/', '?', '#']).next().unwrap_or("").to_owned(),
        None => String::new(),
    };
    (scheme, netloc)
}

/// Read a sub-section's fields, reporting unknown keys and bad values.
struct Section<'a> {
    name: &'a str,
    table: &'a Table,
    errors: &'a mut Errors,
    known: Vec<&'static str>,
}

impl Section<'_> {
    fn field<T>(
        &mut self,
        key: &'static str,
        coerce: impl FnOnce(&Toml) -> std::result::Result<T, String>,
    ) -> Option<T> {
        self.known.push(key);
        let value = self.table.get(key)?;
        match coerce(value) {
            Ok(value) => Some(value),
            Err(message) => {
                let location = format!("{}.{key}", self.name);
                self.errors.push(&location, message);
                None
            }
        }
    }

    fn required(&mut self, key: &'static str) -> bool {
        if self.table.contains_key(key) {
            return true;
        }
        let location = format!("{}.{key}", self.name);
        self.errors.push(&location, "Field required");
        false
    }

    fn finish(self) {
        for key in self.table.keys() {
            if !self.known.contains(&key.as_str()) {
                let location = format!("{}.{key}", self.name);
                self.errors
                    .push(&location, "Extra inputs are not permitted");
            }
        }
    }
}

fn ge(minimum: i64) -> impl Fn(i64) -> std::result::Result<i64, String> {
    move |value| {
        if value >= minimum {
            Ok(value)
        } else {
            Err(format!(
                "Input should be greater than or equal to {minimum}"
            ))
        }
    }
}

fn section_table<'a>(
    payload: &'a Table,
    name: &str,
    model: &str,
    errors: &mut Errors,
) -> Option<&'a Table> {
    match payload.get(name)? {
        Toml::Table(table) => Some(table),
        _ => {
            errors.push(
                name,
                format!("Input should be a valid dictionary or instance of {model}"),
            );
            None
        }
    }
}

/// `SiftSettings.model_validate(payload)`, after the read-time fixups.
pub fn validate(payload: &Table) -> std::result::Result<SiftSettings, String> {
    validate_lines(payload).map_err(|lines| Errors { lines }.render())
}

/// [`validate`], with each failure as `(location, message)` -- the dotted key
/// (`scan.concurrency`) and pydantic's message -- for callers that must say
/// WHICH key was refused.
pub fn validate_lines(payload: &Table) -> std::result::Result<SiftSettings, Vec<(String, String)>> {
    let mut errors = Errors { lines: Vec::new() };
    let mut settings = SiftSettings::default();

    if let Some(value) = payload.get("version") {
        match coerce_int(value) {
            Ok(version) if version < 1 => {
                errors.push("version", "Value error, must be 1 or greater")
            }
            Ok(version) if version > CONFIG_VERSION => errors.push(
                "version",
                format!(
                    "Value error, is {version}, but this build of Sift understands \
                     {CONFIG_VERSION}. The file was written by a newer version"
                ),
            ),
            Ok(version) => settings.version = version,
            Err(message) => errors.push("version", message),
        }
    }

    if let Some(table) = section_table(payload, "ai", "AISettings", &mut errors) {
        let mut section = Section {
            name: "ai",
            table,
            errors: &mut errors,
            known: Vec::new(),
        };
        let provider = section.field("provider", |v| literal(v, AI_PROVIDERS));
        let has_base_url = section.required("base_url");
        let base_url = section.field("base_url", |v| {
            coerce_str(v)
                .and_then(|s| validate_base_url(&s).map_err(|e| format!("Value error, {e}")))
        });
        let has_model = section.required("model");
        let model = section.field("model", |v| {
            coerce_str(v).and_then(|s| validate_model(&s).map_err(|e| format!("Value error, {e}")))
        });
        let models_dir = section.field("models_dir", coerce_str);
        let server_binary = section.field("server_binary", coerce_str);
        let temperature = section.field("temperature", |v| {
            coerce_float(v).and_then(|t| {
                if t < 0.0 {
                    Err("Input should be greater than or equal to 0".to_owned())
                } else if t > 1.0 {
                    Err("Input should be less than or equal to 1".to_owned())
                } else {
                    Ok(t)
                }
            })
        });
        let context_length = section.field("context_length", |v| coerce_int(v).and_then(ge(512)));
        let api_key_env = section.field("api_key_env", coerce_str);
        let requests_per_minute =
            section.field("requests_per_minute", |v| coerce_int(v).and_then(ge(1)));
        section.finish();
        if let (true, true, Some(base_url), Some(model)) =
            (has_base_url, has_model, base_url, model)
        {
            settings.ai = Some(AiSettings {
                provider: provider.unwrap_or_else(|| "llamacpp".to_owned()),
                base_url,
                model,
                models_dir,
                server_binary,
                temperature: temperature.unwrap_or(DEFAULT_AI_TEMPERATURE),
                context_length: context_length.unwrap_or(DEFAULT_AI_CONTEXT_LENGTH),
                api_key_env,
                requests_per_minute,
            });
        }
    }

    if let Some(table) = section_table(payload, "scan", "ScanSettings", &mut errors) {
        let mut section = Section {
            name: "scan",
            table,
            errors: &mut errors,
            known: Vec::new(),
        };
        let defaults = ScanSettings::default();
        settings.scan = ScanSettings {
            concurrency: section
                .field("concurrency", |v| coerce_int(v).and_then(ge(1)))
                .unwrap_or(defaults.concurrency),
            timeout: section
                .field("timeout", |v| coerce_int(v).and_then(ge(1)))
                .unwrap_or(defaults.timeout),
            proxy: section.field("proxy", coerce_str),
            nsfw: section.field("nsfw", coerce_bool).unwrap_or(defaults.nsfw),
            transport: section
                .field("transport", |v| literal(v, TRANSPORT_CHOICES))
                .unwrap_or(defaults.transport),
        };
        section.finish();
    }

    if let Some(table) = section_table(payload, "output", "OutputSettings", &mut errors) {
        let mut section = Section {
            name: "output",
            table,
            errors: &mut errors,
            known: Vec::new(),
        };
        let defaults = OutputSettings::default();
        settings.output = OutputSettings {
            color: section
                .field("color", coerce_bool)
                .unwrap_or(defaults.color),
            verbose: section
                .field("verbose", coerce_bool)
                .unwrap_or(defaults.verbose),
            theme: section
                .field("theme", coerce_str)
                .map(|theme| {
                    if theme == LEGACY_DEFAULT_THEME {
                        DEFAULT_THEME.to_owned()
                    } else {
                        theme
                    }
                })
                .unwrap_or(defaults.theme),
            density: section
                .field("density", |v| literal(v, DENSITY_CHOICES))
                .unwrap_or(defaults.density),
        };
        section.finish();
    }

    if let Some(table) = section_table(payload, "update", "UpdateSettings", &mut errors) {
        let mut section = Section {
            name: "update",
            table,
            errors: &mut errors,
            known: Vec::new(),
        };
        settings.update = UpdateSettings {
            check_on_startup: section
                .field("check_on_startup", coerce_bool)
                .unwrap_or(false),
        };
        section.finish();
    }

    for key in payload.keys() {
        if !matches!(
            key.as_str(),
            "version" | "ai" | "scan" | "output" | "update"
        ) {
            errors.push(key, "Extra inputs are not permitted");
        }
    }

    if errors.lines.is_empty() {
        Ok(settings)
    } else {
        Err(errors.lines)
    }
}

/// `_migrate_scan_section`: a pre-9 `webbrowser` boolean becomes `transport`
/// (true -> "browser", false -> "http"); an existing `transport` wins. A
/// non-boolean `webbrowser` is left for validation to reject by name.
pub fn migrate_scan_section(payload: &mut Table) {
    let Some(Toml::Table(scan)) = payload.get_mut("scan") else {
        return;
    };
    let Some(Toml::Boolean(legacy)) = scan.get("webbrowser").cloned() else {
        return;
    };
    scan.remove("webbrowser");
    if !scan.contains_key("transport") {
        let transport = if legacy { "browser" } else { "http" };
        scan.insert("transport".to_owned(), Toml::String(transport.to_owned()));
    }
}

/// The read-time fixups `_read_settings` applies before validating: retired
/// `[ai]` keys dropped, a pre-9 `scan.webbrowser` migrated.
pub fn apply_read_fixups(payload: &mut Table) {
    if let Some(Toml::Table(ai)) = payload.get_mut("ai") {
        for retired in RETIRED_AI_KEYS {
            ai.remove(*retired);
        }
    }
    migrate_scan_section(payload);
}

/// `_read_settings`.
pub fn read_settings(path: &Path) -> Result<SiftSettings, ConfigError> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(ConfigError::NotFound);
        }
        Err(error) => {
            return Err(ConfigError::Unreadable(format!(
                "Unable to read AI configuration at {}: {error}",
                path.display()
            )));
        }
    };
    let text = String::from_utf8(bytes).map_err(|error| {
        ConfigError::Unreadable(format!(
            "Unable to read AI configuration at {}: {error}",
            path.display()
        ))
    })?;
    let mut payload: Table = text.parse().map_err(|error: toml::de::Error| {
        ConfigError::Unreadable(format!(
            "Unable to read AI configuration at {}: {}",
            path.display(),
            error.message()
        ))
    })?;

    apply_read_fixups(&mut payload);

    validate(&payload).map_err(|error| {
        ConfigError::Invalid(format!(
            "Invalid AI configuration at {}: {error}",
            path.display()
        ))
    })
}

/// `ai_config_path()` for an explicit environment.
pub fn config_path(environment: &dyn Environment) -> PathBuf {
    crate::paths::ai_config_path(environment)
}

/// `load_settings`.
pub fn load_settings(
    path: Option<&Path>,
    environment: &dyn Environment,
) -> Result<SiftSettings, ConfigError> {
    match path {
        Some(path) => read_settings(path),
        None => read_settings(&config_path(environment)),
    }
}

/// `load_settings_or_default`: never fails; says why when it fell back, and
/// says nothing when there simply was no file.
pub fn load_settings_or_default(
    path: Option<&Path>,
    environment: &dyn Environment,
) -> (SiftSettings, Option<String>) {
    match load_settings(path, environment) {
        Ok(settings) => (settings, None),
        Err(ConfigError::NotFound) => (SiftSettings::default(), None),
        Err(error) => (SiftSettings::default(), Some(error.to_string())),
    }
}

/// `try_load_settings`.
pub fn try_load_settings(path: Option<&Path>, environment: &dyn Environment) -> SiftSettings {
    load_settings_or_default(path, environment).0
}

/// `load_ai_settings`: the `[ai]` section, with `LLAMA_SERVER_BASE_URL`
/// redirecting llama-server only -- never a cloud provider, which would send
/// its API key to whatever local URL the variable names.
pub fn load_ai_settings(
    path: Option<&Path>,
    environment: &dyn Environment,
) -> Result<AiSettings, ConfigError> {
    let Some(mut settings) = load_settings(path, environment)?.ai else {
        return Err(ConfigError::NotConfigured(NOT_CONFIGURED.to_owned()));
    };
    let base_url_override = environment
        .get("LLAMA_SERVER_BASE_URL")
        .filter(|value| !value.is_empty());
    if let Some(value) = base_url_override
        && !settings.is_cloud()
    {
        settings.base_url = validate_base_url(&value).map_err(|error| {
            ConfigError::NotConfigured(format!("Invalid LLAMA_SERVER_BASE_URL: {error}"))
        })?;
    }
    Ok(settings)
}

pub fn try_load_ai_settings(
    path: Option<&Path>,
    environment: &dyn Environment,
) -> Option<AiSettings> {
    load_ai_settings(path, environment).ok()
}

/// `save_ai_settings`: replace `[ai]`, keep every other stored section.
///
/// Like Python, "keep" means "keep what LOADED": the existing file is read
/// through `try_load_settings`, so one that fails to load -- corrupt, holding
/// an unknown key, or written by a newer build -- merges as all-defaults and
/// its other settings are lost on save.
pub fn save_ai_settings(
    settings: AiSettings,
    path: Option<&Path>,
    environment: &dyn Environment,
) -> Result<PathBuf, ConfigError> {
    let destination = path.map_or_else(|| config_path(environment), Path::to_path_buf);
    let mut existing = try_load_settings(Some(&destination), environment);
    existing.ai = Some(settings);
    save_settings(&existing, Some(&destination), environment)
}

/// `save_settings`: written whole, to a temp file beside it, then renamed
/// over it, so an interrupted save never leaves half a config.
pub fn save_settings(
    settings: &SiftSettings,
    path: Option<&Path>,
    environment: &dyn Environment,
) -> Result<PathBuf, ConfigError> {
    let destination = path.map_or_else(|| config_path(environment), Path::to_path_buf);
    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent)?;
    }
    let serialized = serialize(settings);
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let temporary = destination.with_file_name(format!(".{name}.tmp"));
    let written = std::fs::write(&temporary, serialized.as_bytes())
        .and_then(|()| std::fs::rename(&temporary, &destination));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(ConfigError::Save(format!(
            "Unable to save AI configuration at {}: {error}",
            destination.display()
        )));
    }
    Ok(destination)
}

// --------------------------------------------------------------------------
// Writing: tomli_w's exact output for the dumped model.
// --------------------------------------------------------------------------

enum Scalar<'a> {
    Str(&'a str),
    Int(i64),
    Float(f64),
    Bool(bool),
}

/// tomli_w's `format_string` (single-line basic string).
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '\u{8}' => out.push_str("\\b"),
            '\n' => out.push_str("\\n"),
            '\u{c}' => out.push_str("\\f"),
            '\r' => out.push_str("\\r"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\t' => out.push('\t'),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\u{:04x}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn literal_line(key: &str, value: Scalar<'_>) -> String {
    let rendered = match value {
        Scalar::Str(text) => toml_string(text),
        Scalar::Int(number) => number.to_string(),
        Scalar::Float(number) => float_repr(number),
        Scalar::Bool(flag) => if flag { "true" } else { "false" }.to_owned(),
    };
    format!("{key} = {rendered}\n")
}

/// `tomli_w.dumps(settings.model_copy(update={"version": CONFIG_VERSION})
/// .model_dump(mode="python", exclude_none=True))`.
pub fn serialize(settings: &SiftSettings) -> String {
    let mut sections: Vec<(&str, Vec<String>)> = Vec::new();
    if let Some(ai) = &settings.ai {
        let mut lines = vec![
            literal_line("provider", Scalar::Str(&ai.provider)),
            literal_line("base_url", Scalar::Str(&ai.base_url)),
            literal_line("model", Scalar::Str(&ai.model)),
        ];
        if let Some(value) = &ai.models_dir {
            lines.push(literal_line("models_dir", Scalar::Str(value)));
        }
        if let Some(value) = &ai.server_binary {
            lines.push(literal_line("server_binary", Scalar::Str(value)));
        }
        lines.push(literal_line("temperature", Scalar::Float(ai.temperature)));
        lines.push(literal_line(
            "context_length",
            Scalar::Int(ai.context_length),
        ));
        if let Some(value) = &ai.api_key_env {
            lines.push(literal_line("api_key_env", Scalar::Str(value)));
        }
        if let Some(value) = ai.requests_per_minute {
            lines.push(literal_line("requests_per_minute", Scalar::Int(value)));
        }
        sections.push(("ai", lines));
    }
    let scan = &settings.scan;
    let mut scan_lines = vec![
        literal_line("concurrency", Scalar::Int(scan.concurrency)),
        literal_line("timeout", Scalar::Int(scan.timeout)),
    ];
    if let Some(proxy) = &scan.proxy {
        scan_lines.push(literal_line("proxy", Scalar::Str(proxy)));
    }
    scan_lines.push(literal_line("nsfw", Scalar::Bool(scan.nsfw)));
    scan_lines.push(literal_line("transport", Scalar::Str(&scan.transport)));
    sections.push(("scan", scan_lines));
    let mut output_lines = vec![
        literal_line("color", Scalar::Bool(settings.output.color)),
        literal_line("verbose", Scalar::Bool(settings.output.verbose)),
        literal_line("theme", Scalar::Str(&settings.output.theme)),
    ];
    // Python does not know `density` yet: written only when it is not the
    // default, so a default save stays a file Python can read.
    if settings.output.density != DEFAULT_DENSITY {
        output_lines.push(literal_line(
            "density",
            Scalar::Str(&settings.output.density),
        ));
    }
    sections.push(("output", output_lines));
    sections.push((
        "update",
        vec![literal_line(
            "check_on_startup",
            Scalar::Bool(settings.update.check_on_startup),
        )],
    ));

    let mut out = literal_line("version", Scalar::Int(CONFIG_VERSION));
    for (name, lines) in sections {
        out.push('\n');
        out.push_str(&format!("[{name}]\n"));
        for line in lines {
            out.push_str(&line);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_validation_matches_urlsplit() {
        assert_eq!(
            validate_base_url(" http://h:1/ ").as_deref(),
            Ok("http://h:1")
        );
        assert_eq!(validate_base_url("HTTPS://h").as_deref(), Ok("HTTPS://h"));
        assert!(validate_base_url("ftp://h").is_err());
        assert!(validate_base_url("http:/h").is_err());
        assert!(validate_base_url("localhost:8080").is_err());
    }

    #[test]
    fn lax_coercion_like_pydantic() {
        let payload: Table = "[scan]\nconcurrency = \"12\"\nnsfw = \"yes\"\ntimeout = 45.0\n"
            .parse()
            .unwrap();
        let settings = validate(&payload).unwrap();
        assert_eq!(settings.scan.concurrency, 12);
        assert!(settings.scan.nsfw);
        assert_eq!(settings.scan.timeout, 45);

        let payload: Table = "[scan]\nconcurrency = 0\nbogus = 1\n".parse().unwrap();
        let error = validate(&payload).unwrap_err();
        assert!(
            error.starts_with("2 validation errors for SiftSettings"),
            "{error}"
        );
    }

    #[test]
    fn every_hosted_provider_loads_and_is_never_redirected() {
        let dir = std::env::temp_dir().join(format!("sift-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut env = std::collections::BTreeMap::new();
        env.insert(
            "LLAMA_SERVER_BASE_URL".to_owned(),
            "http://127.0.0.1:9999".to_owned(),
        );
        for provider in AI_PROVIDERS {
            std::fs::write(
                &path,
                format!(
                    "version = 9\n\n[ai]\nprovider = \"{provider}\"\n\
                     base_url = \"https://example.invalid/v1\"\nmodel = \"m\"\n"
                ),
            )
            .unwrap();
            let settings = load_ai_settings(Some(&path), &env).unwrap();
            assert_eq!(settings.provider, *provider);
            let cloud = *provider != "llamacpp";
            assert_eq!(settings.is_cloud(), cloud, "{provider}");
            let expected = if cloud {
                "https://example.invalid/v1"
            } else {
                "http://127.0.0.1:9999"
            };
            assert_eq!(settings.base_url, expected, "{provider}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn strings_escape_like_tomli_w() {
        assert_eq!(toml_string("a\"b\\c\td\u{1}"), "\"a\\\"b\\\\c\td\\u0001\"");
        assert_eq!(toml_string("zoë"), "\"zoë\"");
    }
}
