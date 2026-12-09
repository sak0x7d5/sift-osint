//! Hosted (cloud) model providers: one OpenAI-compatible chat-completions
//! client covering OpenAI, OpenRouter, Groq, Gemini's OpenAI endpoint and
//! any other server speaking that API, plus Anthropic's Messages API.
//! Port and extension of `OpenAICompatibleProvider` in `ai_provider.py`.
//!
//! Opt-in only. The local llama-server stays the default, and
//! [`AiService`](crate::service::AiService) refuses to send anything to a
//! provider here unless the caller hands it a [`CloudConsent`] for exactly
//! that provider and endpoint: page text from every site found -- other
//! people's profiles -- leaves the machine.
//!
//! What differs from the local path, and why:
//!
//! - **The schema is requested, not guaranteed.** Grammar enforcement is a
//!   llama.cpp property. Here `response_format` carries a `json_schema`
//!   (OpenAI-style, `strict: true` only when the schema can be expressed
//!   strictly -- Pass 1's open-keyed `extraction` cannot) and Anthropic gets
//!   a forced tool call whose `input_schema` is the schema. Either way the
//!   reply is validated locally exactly as a local one is, and the service
//!   gives the model ONE repair attempt with the validation error.
//! - **No `chat_template_kwargs`.** That is a llama.cpp template switch;
//!   a hosted provider gets `reasoning_effort` where its preset names one.
//! - **Request features are dropped, not failed on.** A 400 that names
//!   `reasoning_effort` drops it; one that names the schema steps the
//!   response format down (strict -> non-strict -> `json_object`), once each,
//!   remembered for the run. Output is validated either way.
//! - **Pacing and 429s.** A sliding-window limiter (`requests_per_minute`,
//!   else the preset's guess) paces requests; a 429 honours the provider's
//!   stated delay (`Retry-After`, `retry-after-ms`, Gemini's `RetryInfo`)
//!   for every caller, with jittered exponential backoff otherwise. A spent
//!   allowance -- daily quota, no credit, or a stated delay too long to wait
//!   -- is [`ProviderError::QuotaExhausted`], which the pipeline turns into
//!   `ai_job_deferred` with reason `quota_exhausted`.
//! - **The key** comes from the OS credential store (service `sift-osint`,
//!   account = provider id), else the environment variable `api_key_env`
//!   names. It is held as an [`ApiKey`], sent only as a sensitive header,
//!   and scrubbed from any provider message before that message is kept.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Map, Value, json};
use sift_core::pyunicode;
use sift_core::rate_limit::{RequestRateLimiter, backoff_delay};
use sift_secrets::{ApiKey, KeyStore, OsKeyStore, SecretError};
use sift_store::config::AiSettings;
use sift_store::pyjson::{DumpOptions, dumps};

use crate::provider::{AiModelInfo, Completion, GenerationStats, ProviderError, QuotaCause};

/// The one provider id that is NOT cloud.
pub const LOCAL_PROVIDER: &str = "llamacpp";

/// Anthropic's API version header value.
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// The forced tool / `json_schema` name, as the local path names it.
pub const RESPONSE_NAME: &str = "sherlock_response";

/// True for every provider but the local llama-server. Kept apart from
/// `AiSettings::is_cloud` (the config file's closed list, which also gates
/// the Pass 2 fingerprints): an unknown id is treated as hosted here, so it
/// can never reach a local endpoint with a key.
pub fn is_cloud(settings: &AiSettings) -> bool {
    settings.provider != LOCAL_PROVIDER
}

/// Which wire API a provider speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiStyle {
    /// `POST {base}/chat/completions`, `GET {base}/models`, bearer key.
    OpenAiChat,
    /// `POST {base}/messages`, `GET {base}/models`, `x-api-key`.
    AnthropicMessages,
}

/// What differs between hosted providers, as data (`CloudPreset`).
#[derive(Debug)]
pub struct CloudPreset {
    /// The `[ai] provider` value, and the credential-store account.
    pub id: &'static str,
    pub label: &'static str,
    pub style: ApiStyle,
    /// What setup should offer; the configured `base_url` always wins.
    pub default_base_url: Option<&'static str>,
    /// Used when `[ai] api_key_env` is unset.
    pub api_key_env: Option<&'static str>,
    /// False only for the generic OpenAI-compatible entry, which may be a
    /// keyless server.
    pub key_required: bool,
    /// A guess at the free tier, used only when the config sets nothing.
    /// `None` = no client-side pacing.
    pub requests_per_minute: Option<i64>,
    /// Whether `strict: true` may be sent (when the schema allows it).
    pub strict_schema: bool,
    /// `reasoning_effort` when thinking should be off. `None` sends nothing:
    /// a non-reasoning model rejects the field.
    pub reasoning_off_effort: Option<&'static str>,
}

/// Every hosted provider this build knows.
pub const CLOUD_PRESETS: &[CloudPreset] = &[
    CloudPreset {
        id: "gemini",
        label: "Google Gemini",
        style: ApiStyle::OpenAiChat,
        default_base_url: Some(sift_store::config::DEFAULT_GEMINI_BASE_URL),
        api_key_env: Some(sift_store::config::DEFAULT_GEMINI_API_KEY_ENV),
        key_required: true,
        requests_per_minute: Some(10),
        // Python measured: Gemini's endpoint is used without strict.
        strict_schema: false,
        reasoning_off_effort: Some("none"),
    },
    CloudPreset {
        id: "openai",
        label: "OpenAI",
        style: ApiStyle::OpenAiChat,
        default_base_url: Some("https://api.openai.com/v1"),
        api_key_env: Some("OPENAI_API_KEY"),
        key_required: true,
        requests_per_minute: Some(60),
        strict_schema: true,
        reasoning_off_effort: None,
    },
    CloudPreset {
        id: "openrouter",
        label: "OpenRouter",
        style: ApiStyle::OpenAiChat,
        default_base_url: Some("https://openrouter.ai/api/v1"),
        api_key_env: Some("OPENROUTER_API_KEY"),
        key_required: true,
        requests_per_minute: Some(20),
        strict_schema: true,
        reasoning_off_effort: None,
    },
    CloudPreset {
        id: "groq",
        label: "Groq",
        style: ApiStyle::OpenAiChat,
        default_base_url: Some("https://api.groq.com/openai/v1"),
        api_key_env: Some("GROQ_API_KEY"),
        key_required: true,
        requests_per_minute: Some(30),
        strict_schema: true,
        reasoning_off_effort: None,
    },
    CloudPreset {
        id: "openai_compatible",
        label: "OpenAI-compatible endpoint",
        style: ApiStyle::OpenAiChat,
        default_base_url: None,
        api_key_env: None,
        key_required: false,
        requests_per_minute: None,
        strict_schema: true,
        reasoning_off_effort: None,
    },
    CloudPreset {
        id: "anthropic",
        label: "Anthropic",
        style: ApiStyle::AnthropicMessages,
        default_base_url: Some("https://api.anthropic.com/v1"),
        api_key_env: Some("ANTHROPIC_API_KEY"),
        key_required: true,
        requests_per_minute: Some(50),
        strict_schema: false,
        reasoning_off_effort: None,
    },
];

/// The preset for a provider id.
pub fn cloud_preset(provider: &str) -> Option<&'static CloudPreset> {
    CLOUD_PRESETS.iter().find(|preset| preset.id == provider)
}

/// The configured model without Gemini's `models/` prefix.
pub fn bare_model(settings: &AiSettings) -> &str {
    let model = settings.model.trim();
    model.strip_prefix("models/").unwrap_or(model)
}

/// `ai_extraction_model` for a hosted model: `provider:model`, so a stored
/// extraction says where it was made. (The local key stays the bare model.)
pub fn cloud_model_key(settings: &AiSettings) -> String {
    format!("{}:{}", settings.provider, bare_model(settings))
}

fn normalise_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_owned()
}

/// The user's go-ahead to send page text to one hosted provider at one
/// endpoint. The UI collects it (and decides how long it lasts); the service
/// refuses a cloud configuration without one that [`covers`] it.
///
/// [`covers`]: CloudConsent::covers
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudConsent {
    provider: String,
    base_url: String,
}

impl CloudConsent {
    /// Consent for `provider` at `base_url` (trailing `/` ignored). A
    /// different endpoint is a different recipient and needs its own.
    pub fn granted(provider: &str, base_url: &str) -> Self {
        Self {
            provider: provider.to_owned(),
            base_url: normalise_url(base_url),
        }
    }

    /// Consent for exactly what `settings` would send to.
    pub fn for_settings(settings: &AiSettings) -> Self {
        Self::granted(&settings.provider, &settings.base_url)
    }

    pub fn covers(&self, settings: &AiSettings) -> bool {
        self.provider == settings.provider && self.base_url == normalise_url(&settings.base_url)
    }
}

/// Retry and timeout knobs for hosted requests. The defaults are Python's;
/// tests shrink them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetryPolicy {
    /// Attempts per request, the first included (`CLOUD_MAX_ATTEMPTS`).
    pub max_attempts: u32,
    pub backoff_base: Duration,
    pub backoff_cap: Duration,
    /// A 429 asking for a longer wait than this is treated as a spent
    /// allowance (deferred), not waited out mid-scan.
    pub max_retry_after: Duration,
    pub connect_timeout: Duration,
    pub read_timeout: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_attempts: 4,
            backoff_base: Duration::from_secs(2),
            backoff_cap: Duration::from_secs(60),
            max_retry_after: Duration::from_secs(120),
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(180),
        }
    }
}

/// Reads an environment variable. Injectable so tests never read the real
/// environment.
pub type EnvLookup = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// Everything a hosted provider needs from the caller: consent, where keys
/// are, and the retry policy. The default has NO consent, so a cloud
/// configuration is refused until the UI supplies one.
#[derive(Clone)]
pub struct CloudAccess {
    pub consent: Option<CloudConsent>,
    pub keys: Arc<dyn KeyStore>,
    pub env: EnvLookup,
    pub policy: RetryPolicy,
}

impl Default for CloudAccess {
    fn default() -> Self {
        Self {
            consent: None,
            keys: Arc::new(OsKeyStore),
            env: Arc::new(|name| std::env::var(name).ok()),
            policy: RetryPolicy::default(),
        }
    }
}

impl std::fmt::Debug for CloudAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudAccess")
            .field("consent", &self.consent)
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

/// The environment variable a provider's key may come from.
pub fn api_key_env_name(settings: &AiSettings) -> Option<String> {
    settings
        .api_key_env
        .clone()
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            cloud_preset(&settings.provider)?
                .api_key_env
                .map(str::to_owned)
        })
}

/// The key for `settings`: the credential store first, then the environment
/// variable. `Ok(None)` only for a provider that needs no key.
pub fn resolve_api_key(
    settings: &AiSettings,
    access: &CloudAccess,
) -> Result<Option<ApiKey>, ProviderError> {
    let preset = cloud_preset(&settings.provider);
    let label = preset.map_or(settings.provider.as_str(), |p| p.label);
    let store_error: Option<SecretError> = match access.keys.get(&settings.provider) {
        Ok(Some(key)) => return Ok(Some(key)),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    let env_name = api_key_env_name(settings);
    if let Some(key) = env_name
        .as_deref()
        .and_then(|name| (access.env)(name))
        .and_then(ApiKey::new)
    {
        return Ok(Some(key));
    }
    if !preset.is_none_or(|p| p.key_required) {
        return Ok(None);
    }
    let mut message = format!("No API key for {label}. Save one in AI settings");
    if let Some(name) = env_name {
        message.push_str(&format!(" or set the {name} environment variable"));
    }
    message.push('.');
    if let Some(error) = store_error {
        message.push_str(&format!(" ({error})"));
    }
    Err(ProviderError::KeyMissing(message))
}

type Limiter = RequestRateLimiter<fn() -> f64, fn(f64) -> tokio::time::Sleep>;

static CLOCK_ORIGIN: LazyLock<Instant> = LazyLock::new(Instant::now);

fn monotonic() -> f64 {
    CLOCK_ORIGIN.elapsed().as_secs_f64()
}

fn sleep_seconds(seconds: f64) -> tokio::time::Sleep {
    tokio::time::sleep(Duration::from_secs_f64(seconds.max(0.0)))
}

fn jitter() -> f64 {
    use std::hash::{BuildHasher, RandomState};
    let bits = RandomState::new().hash_one(Instant::now()) >> 11;
    #[allow(clippy::cast_precision_loss)]
    let unit = bits as f64 / 9_007_199_254_740_992.0;
    unit
}

const RETRYABLE_STATUS: &[u16] = &[408, 500, 502, 503, 504, 529];
const BLOCKED_FINISH_REASONS: &[&str] = &[
    "content_filter",
    "safety",
    "prohibited_content",
    "blocklist",
    "spii",
    "refusal",
];

/// The `error` object of a provider error body, whatever wraps it (Gemini
/// has answered with a one-element list around it).
fn error_object(body: &Value) -> Map<String, Value> {
    let body = match body {
        Value::Array(items) if !items.is_empty() => &items[0],
        other => other,
    };
    if let Value::Object(map) = body {
        match map.get("error") {
            Some(Value::Object(error)) => return error.clone(),
            Some(_) => {}
            None => return map.clone(),
        }
    }
    Map::new()
}

fn error_details(error: &Map<String, Value>) -> impl Iterator<Item = &Map<String, Value>> {
    error
        .get("details")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_object)
}

fn error_text(error: &Map<String, Value>, key: &str) -> String {
    match error.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

/// A 429 that means "the allowance is spent", not "slow down".
fn is_quota_exhausted(error: &Map<String, Value>) -> bool {
    for detail in error_details(error) {
        for violation in detail
            .get("violations")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
        {
            let quota_id = error_text(violation, "quotaId");
            let metric = error_text(violation, "quotaMetric").to_lowercase();
            if quota_id.contains("PerDay") || metric.contains("per_day") {
                return true;
            }
        }
    }
    let code = error_text(error, "code").to_lowercase();
    let kind = error_text(error, "type").to_lowercase();
    if code == "insufficient_quota" || kind == "insufficient_quota" {
        return true;
    }
    let message = error_text(error, "message").to_lowercase();
    message.contains("per day")
        || message.contains("perday")
        // OpenRouter's free-model cap: "Rate limit exceeded: free-models-per-day".
        || message.contains("per-day")
        || message.contains("exceeded your current quota")
        || is_credit_message(&message)
}

/// What a quota error means for the user: an account without credit needs
/// topping up; any other spent quota resets by itself.
fn quota_cause(error: &Map<String, Value>) -> QuotaCause {
    let code = error_text(error, "code").to_lowercase();
    let kind = error_text(error, "type").to_lowercase();
    if code == "insufficient_quota"
        || kind == "insufficient_quota"
        || is_credit_message(&error_text(error, "message").to_lowercase())
    {
        QuotaCause::NoCredit
    } else {
        QuotaCause::UsageLimit
    }
}

fn is_credit_message(folded: &str) -> bool {
    folded.contains("credit balance") || folded.contains("insufficient credits")
}

/// The provider's own retry delay, in seconds.
fn retry_after_seconds(headers: &HeaderMap, error: &Map<String, Value>) -> Option<f64> {
    static DELAY: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"^\s*(\d+(?:\.\d+)?)s\s*$").expect("valid regex"));
    for detail in error_details(error) {
        if let Some(Value::String(delay)) = detail.get("retryDelay")
            && let Some(captures) = DELAY.captures(delay)
            && let Ok(seconds) = captures[1].parse::<f64>()
        {
            return Some(seconds);
        }
    }
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if let Some(ms) = header("retry-after-ms").and_then(|v| v.trim().parse::<f64>().ok()) {
        return Some((ms / 1000.0).max(0.0));
    }
    header("retry-after")
        .and_then(|v| v.trim().parse::<f64>().ok())
        .map(|seconds| seconds.max(0.0))
}

/// A provider message fit to keep: one line, bounded, and with the key
/// scrubbed out in case the provider echoed it.
fn safe_message(error: &Map<String, Value>, status: u16, key: Option<&ApiKey>) -> String {
    let mut message = error_text(error, "message")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if let Some(key) = key
        && !key.expose().is_empty()
    {
        message = message.replace(key.expose(), "[redacted]");
    }
    if message.chars().count() > 300 {
        message = message.chars().take(297).collect::<String>() + "...";
    }
    if message.is_empty() {
        format!("HTTP {status}")
    } else {
        message
    }
}

/// Whether `schema` can be sent with `strict: true`: every object closes its
/// properties (`additionalProperties: false`) and requires all of them.
/// Pass 1's open-keyed `extraction` cannot; `TargetDecision` can.
pub fn schema_allows_strict(schema: &Value) -> bool {
    match schema {
        Value::Object(map) => {
            let is_object = map.get("type") == Some(&json!("object"));
            if is_object {
                if map.get("additionalProperties") != Some(&Value::Bool(false)) {
                    return false;
                }
                let properties = map.get("properties").and_then(Value::as_object);
                let required: Vec<&str> = map
                    .get("required")
                    .and_then(Value::as_array)
                    .map(|r| r.iter().filter_map(Value::as_str).collect())
                    .unwrap_or_default();
                if let Some(properties) = properties
                    && properties.keys().any(|k| !required.contains(&k.as_str()))
                {
                    return false;
                }
            }
            map.iter().all(|(key, value)| match key.as_str() {
                "properties" | "$defs" | "definitions" => value
                    .as_object()
                    .is_none_or(|children| children.values().all(schema_allows_strict)),
                "items" | "additionalProperties" | "not" => schema_allows_strict(value),
                "anyOf" | "oneOf" | "allOf" => value
                    .as_array()
                    .is_none_or(|options| options.iter().all(schema_allows_strict)),
                _ => true,
            })
        }
        _ => true,
    }
}

/// The model's rejected reply and why, for the one repair attempt.
#[derive(Debug, Clone)]
pub struct Repair {
    pub previous_reply: String,
    pub problem: String,
}

impl Repair {
    fn instruction(&self) -> String {
        format!(
            "Your previous reply could not be used: {}. Reply again with exactly one corrected \
             JSON object that matches the required schema, and nothing else.",
            self.problem
        )
    }
}

/// `structured_output_mode`, stepped down by a 400 that names the schema.
const MODE_SCHEMA: u8 = 0;
const MODE_SCHEMA_NOT_STRICT: u8 = 1;
const MODE_JSON_OBJECT: u8 = 2;

/// One hosted provider (`OpenAICompatibleProvider`, plus Anthropic).
pub struct CloudProvider {
    settings: AiSettings,
    preset: &'static CloudPreset,
    client: reqwest::Client,
    key: Option<ApiKey>,
    limiter: Option<Limiter>,
    policy: RetryPolicy,
    schema_mode: AtomicU8,
    effort_supported: AtomicBool,
    model_info: Mutex<Option<AiModelInfo>>,
}

impl std::fmt::Debug for CloudProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloudProvider")
            .field("provider", &self.settings.provider)
            .field("base_url", &self.settings.base_url)
            .field("model", &self.settings.model)
            .field("has_key", &self.key.is_some())
            .finish_non_exhaustive()
    }
}

fn sensitive(value: &str) -> Result<HeaderValue, ProviderError> {
    let mut header = HeaderValue::from_str(value).map_err(|_| {
        ProviderError::KeyRejected("The API key contains invalid characters.".into())
    })?;
    header.set_sensitive(true);
    Ok(header)
}

impl CloudProvider {
    /// A provider for `settings`. Fails on an unknown provider or a missing
    /// key; nothing is sent yet.
    pub fn new(settings: AiSettings, access: &CloudAccess) -> Result<Self, ProviderError> {
        let preset = cloud_preset(&settings.provider).ok_or_else(|| {
            ProviderError::Other(format!(
                "{} is not a hosted provider this build knows.",
                pyunicode::repr(&settings.provider)
            ))
        })?;
        let key = resolve_api_key(&settings, access)?;
        let mut headers = HeaderMap::new();
        match (preset.style, &key) {
            (ApiStyle::OpenAiChat, Some(key)) => {
                headers.insert(
                    reqwest::header::AUTHORIZATION,
                    sensitive(&format!("Bearer {}", key.expose()))?,
                );
            }
            (ApiStyle::AnthropicMessages, key) => {
                if let Some(key) = key {
                    headers.insert(
                        HeaderName::from_static("x-api-key"),
                        sensitive(key.expose())?,
                    );
                }
                headers.insert(
                    HeaderName::from_static("anthropic-version"),
                    HeaderValue::from_static(ANTHROPIC_VERSION),
                );
            }
            (ApiStyle::OpenAiChat, None) => {}
        }
        let client = reqwest::Client::builder()
            .connect_timeout(access.policy.connect_timeout)
            .read_timeout(access.policy.read_timeout)
            .default_headers(headers)
            .build()
            .map_err(|error| ProviderError::Other(format!("HTTP client setup failed: {error}")))?;
        let limiter = settings
            .requests_per_minute
            .or(preset.requests_per_minute)
            .and_then(|rpm| {
                Limiter::new(rpm, monotonic as fn() -> f64, sleep_seconds as fn(f64) -> _).ok()
            });
        Ok(Self {
            settings,
            preset,
            client,
            key,
            limiter,
            policy: access.policy,
            schema_mode: AtomicU8::new(MODE_SCHEMA),
            effort_supported: AtomicBool::new(true),
            model_info: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> &AiSettings {
        &self.settings
    }

    pub fn preset(&self) -> &'static CloudPreset {
        self.preset
    }

    /// The pacing ceiling in force, if any.
    pub fn requests_per_minute(&self) -> Option<usize> {
        self.limiter.as_ref().map(Limiter::requests_per_minute)
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.settings.base_url.trim_end_matches('/'))
    }

    fn backoff(&self, attempt: u32) -> f64 {
        let cap = self.policy.backoff_cap.as_secs_f64();
        backoff_delay(
            i64::from(attempt),
            self.policy.backoff_base.as_secs_f64(),
            cap,
            jitter,
        )
        .unwrap_or(cap)
    }

    /// One logical request, retried through pacing and transient faults.
    /// Returns the status and the parsed body (`Null` when not JSON) of the
    /// first answer that is neither retryable nor provider-wide.
    async fn send(
        &self,
        path: &str,
        body: Option<&Value>,
        paced: bool,
    ) -> Result<(u16, Value), ProviderError> {
        let label = self.preset.label;
        let unreachable = || {
            ProviderError::Unavailable(format!(
                "Unable to reach {label} at {}.",
                self.settings.base_url
            ))
        };
        let timed_out = || ProviderError::Unavailable(format!("{label} timed out calling {path}."));
        let attempts = self.policy.max_attempts.max(1);
        for attempt in 1..=attempts {
            let last = attempt == attempts;
            if paced && let Some(limiter) = &self.limiter {
                limiter.acquire().await;
            }
            let request = match body {
                Some(body) => self
                    .client
                    .post(self.url(path))
                    .header("content-type", "application/json")
                    .body(dumps(
                        body,
                        DumpOptions {
                            indent: None,
                            sort_keys: false,
                            ensure_ascii: false,
                            separators: Some((",", ":")),
                        },
                    )),
                None => self.client.get(self.url(path)),
            };
            let response = match request.send().await {
                Ok(response) => response,
                Err(error) if error.is_timeout() => {
                    if last {
                        return Err(timed_out());
                    }
                    sleep_seconds(self.backoff(attempt)).await;
                    continue;
                }
                Err(_) => return Err(unreachable()),
            };
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let bytes = match response.bytes().await {
                Ok(bytes) => bytes,
                Err(error) if error.is_timeout() => {
                    if last {
                        return Err(timed_out());
                    }
                    sleep_seconds(self.backoff(attempt)).await;
                    continue;
                }
                Err(_) => return Err(unreachable()),
            };
            let parsed = serde_json::from_slice::<Value>(&bytes).unwrap_or(Value::Null);
            let error = error_object(&parsed);

            if matches!(status, 401 | 403) {
                return Err(match &self.key {
                    None => ProviderError::KeyMissing(format!(
                        "{label} requires an API key and none is configured."
                    )),
                    Some(_) => ProviderError::KeyRejected(format!("{label} rejected the API key.")),
                });
            }
            if status == 402 {
                return Err(ProviderError::QuotaExhausted(
                    format!(
                        "{label} has no credit left ({}).",
                        safe_message(&error, status, self.key.as_ref())
                    ),
                    QuotaCause::NoCredit,
                ));
            }
            if status == 429 {
                if is_quota_exhausted(&error) {
                    return Err(ProviderError::QuotaExhausted(
                        format!(
                            "{label}'s request quota is used up ({}). Pending sites stay queued \
                             and are picked up by the next run.",
                            safe_message(&error, status, self.key.as_ref())
                        ),
                        quota_cause(&error),
                    ));
                }
                let retry_after = retry_after_seconds(&headers, &error);
                if let Some(seconds) = retry_after
                    && seconds > self.policy.max_retry_after.as_secs_f64()
                {
                    return Err(ProviderError::QuotaExhausted(
                        format!(
                            "{label} asks to wait {seconds:.0}s before the next request. Pending \
                             sites stay queued and are picked up by the next run."
                        ),
                        QuotaCause::LongWait,
                    ));
                }
                if last {
                    return Err(ProviderError::RateLimited(format!(
                        "{label} kept refusing requests for pace ({}).",
                        safe_message(&error, status, self.key.as_ref())
                    )));
                }
                let delay = retry_after.unwrap_or_else(|| self.backoff(attempt));
                match (&self.limiter, paced) {
                    // Every caller waits, not just this one: the window is shared.
                    (Some(limiter), true) => limiter.defer(delay),
                    (Some(limiter), false) => {
                        limiter.defer(delay);
                        sleep_seconds(delay).await;
                    }
                    (None, _) => sleep_seconds(delay).await,
                }
                continue;
            }
            if status == 400 && is_credit_message(&error_text(&error, "message").to_lowercase()) {
                return Err(ProviderError::QuotaExhausted(
                    format!(
                        "{label} has no credit left ({}).",
                        safe_message(&error, status, self.key.as_ref())
                    ),
                    QuotaCause::NoCredit,
                ));
            }
            if RETRYABLE_STATUS.contains(&status) {
                if last {
                    return Err(ProviderError::Unavailable(format!(
                        "{label} is temporarily unavailable (HTTP {status})."
                    )));
                }
                sleep_seconds(self.backoff(attempt)).await;
                continue;
            }
            return Ok((status, parsed));
        }
        Err(unreachable())
    }

    /// Every model the provider lists; `None` when it has no listing route
    /// (404), in which case the configured model is trusted.
    pub async fn list_models(&self) -> Result<Option<Vec<AiModelInfo>>, ProviderError> {
        Ok(self
            .model_entries()
            .await?
            .map(|data| data.iter().filter_map(model_from_entry).collect()))
    }

    /// The model picker's view of the listing: what [`list_models`] reads,
    /// plus the price, context and parameter fields a provider states.
    /// `None` when the provider has no listing route (404).
    ///
    /// [`list_models`]: CloudProvider::list_models
    pub async fn list_model_listings(
        &self,
    ) -> Result<Option<Vec<CloudModelListing>>, ProviderError> {
        Ok(self.model_entries().await?.map(|data| {
            data.iter()
                .filter_map(|entry| listing_from_entry(entry, self.preset.id))
                .collect()
        }))
    }

    /// OpenRouter's `GET {base}/key`: the free-model daily allowance for the
    /// key. `None` when the answer does not carry one. Never paced: it is not
    /// a model request.
    pub async fn free_daily_requests(&self) -> Result<Option<FreeDailyRequests>, ProviderError> {
        let (status, body) = self.send("/key", None, false).await?;
        if status >= 400 {
            return Err(ProviderError::Other(format!(
                "{} could not report the key's allowance ({}).",
                self.preset.label,
                safe_message(&error_object(&body), status, self.key.as_ref())
            )));
        }
        let data = body.get("data").unwrap_or(&Value::Null);
        let Some(counts) = data
            .get("free_model_daily_requests")
            .and_then(Value::as_object)
        else {
            return Ok(None);
        };
        let count = |name: &str| counts.get(name).and_then(Value::as_i64).map(|n| n.max(0));
        let (Some(used), Some(limit)) = (count("used"), count("limit")) else {
            return Ok(None);
        };
        Ok(Some(FreeDailyRequests {
            used,
            limit,
            remaining: count("remaining").unwrap_or_else(|| (limit - used).max(0)),
            is_free_tier: data.get("is_free_tier").and_then(Value::as_bool),
        }))
    }

    /// The `data` array of `GET {base}/models`; `None` on a 404.
    async fn model_entries(&self) -> Result<Option<Vec<Value>>, ProviderError> {
        let (status, mut body) = self.send("/models", None, false).await?;
        if status == 404 {
            return Ok(None);
        }
        if status >= 400 {
            return Err(ProviderError::Other(format!(
                "{} could not list models ({}).",
                self.preset.label,
                safe_message(&error_object(&body), status, self.key.as_ref())
            )));
        }
        let Some(Value::Array(data)) = body.get_mut("data").map(Value::take) else {
            return Err(ProviderError::Protocol(format!(
                "{} model list is missing its data array.",
                self.preset.label
            )));
        };
        Ok(Some(data))
    }

    /// Confirm the key works and the configured model exists. Nothing is
    /// loaded: a hosted model is always resident. This is the one place a bad
    /// key or a misspelt model fails before the first site is sent.
    pub async fn ensure_model_loaded(&self) -> Result<AiModelInfo, ProviderError> {
        if let Some(info) = self.model_info() {
            return Ok(info);
        }
        let wanted = bare_model(&self.settings).to_owned();
        let info = match self.list_models().await? {
            None => configured_model(&wanted),
            Some(models) => models
                .into_iter()
                .find(|model| model.key == wanted)
                .ok_or_else(|| {
                    ProviderError::ModelNotFound(format!(
                        "{} does not offer model {}.",
                        self.preset.label,
                        pyunicode::repr(&wanted)
                    ))
                })?,
        };
        *self.model_info.lock().expect("not poisoned") = Some(info.clone());
        Ok(info)
    }

    pub fn model_info(&self) -> Option<AiModelInfo> {
        self.model_info.lock().expect("not poisoned").clone()
    }

    fn user_text(payload: &Value) -> String {
        dumps(
            payload,
            DumpOptions {
                indent: None,
                sort_keys: false,
                ensure_ascii: false,
                separators: None,
            },
        )
    }

    fn conversation(payload: &Value, repair: Option<&Repair>) -> Vec<Value> {
        let user = Self::user_text(payload);
        let Some(repair) = repair else {
            return vec![json!({"role": "user", "content": user})];
        };
        if repair.previous_reply.is_empty() {
            // No assistant turn to show: say it in the one user turn.
            return vec![json!({"role": "user",
                               "content": format!("{user}\n\n{}", repair.instruction())})];
        }
        vec![
            json!({"role": "user", "content": user}),
            json!({"role": "assistant", "content": repair.previous_reply}),
            json!({"role": "user", "content": repair.instruction()}),
        ]
    }

    /// The exact OpenAI-style chat body [`Self::generate`] sends now.
    pub fn openai_request_body(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: Option<&Value>,
        repair: Option<&Repair>,
    ) -> Value {
        let mut messages = vec![json!({"role": "system", "content": system_prompt})];
        messages.extend(Self::conversation(payload, repair));
        let mut body = Map::new();
        body.insert("model".into(), json!(bare_model(&self.settings)));
        body.insert("messages".into(), Value::Array(messages));
        body.insert("stream".into(), json!(false));
        body.insert("temperature".into(), json!(self.settings.temperature));
        body.insert("max_tokens".into(), json!(max_tokens));
        if let Some(schema) = json_schema {
            let mode = self.schema_mode.load(Ordering::Relaxed);
            let format = if mode == MODE_JSON_OBJECT {
                json!({"type": "json_object"})
            } else {
                let strict = mode == MODE_SCHEMA
                    && self.preset.strict_schema
                    && schema_allows_strict(schema);
                json!({
                    "type": "json_schema",
                    "json_schema": {"name": RESPONSE_NAME, "schema": schema, "strict": strict},
                })
            };
            body.insert("response_format".into(), format);
        }
        if reasoning_off
            && let Some(effort) = self.preset.reasoning_off_effort
            && self.effort_supported.load(Ordering::Relaxed)
        {
            body.insert("reasoning_effort".into(), json!(effort));
        }
        Value::Object(body)
    }

    /// The exact Anthropic Messages body [`Self::generate`] sends: the schema
    /// travels as the input schema of one tool the model is forced to call.
    pub fn anthropic_request_body(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        json_schema: Option<&Value>,
        repair: Option<&Repair>,
    ) -> Value {
        let mut body = Map::new();
        body.insert("model".into(), json!(bare_model(&self.settings)));
        body.insert("max_tokens".into(), json!(max_tokens));
        body.insert("temperature".into(), json!(self.settings.temperature));
        body.insert("system".into(), json!(system_prompt));
        body.insert(
            "messages".into(),
            Value::Array(Self::conversation(payload, repair)),
        );
        if let Some(schema) = json_schema {
            body.insert(
                "tools".into(),
                json!([{
                    "name": RESPONSE_NAME,
                    "description": "Record the structured response.",
                    "input_schema": schema,
                }]),
            );
            body.insert(
                "tool_choice".into(),
                json!({"type": "tool", "name": RESPONSE_NAME}),
            );
        }
        Value::Object(body)
    }

    /// One completion. `repair` carries the rejected reply and the reason
    /// for the service's single retry.
    pub async fn generate(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: Option<&Value>,
        repair: Option<&Repair>,
    ) -> Result<Completion, ProviderError> {
        self.ensure_model_loaded().await?;
        match self.preset.style {
            ApiStyle::OpenAiChat => {
                self.generate_openai(
                    system_prompt,
                    payload,
                    max_tokens,
                    reasoning_off,
                    json_schema,
                    repair,
                )
                .await
            }
            ApiStyle::AnthropicMessages => {
                self.generate_anthropic(system_prompt, payload, max_tokens, json_schema, repair)
                    .await
            }
        }
    }

    fn http_error(&self, status: u16, body: &Value) -> ProviderError {
        ProviderError::Other(format!(
            "{} returned HTTP {status} ({}).",
            self.preset.label,
            safe_message(&error_object(body), status, self.key.as_ref())
        ))
    }

    async fn generate_openai(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: Option<&Value>,
        repair: Option<&Repair>,
    ) -> Result<Completion, ProviderError> {
        let label = self.preset.label;
        let started = Instant::now();
        let body = loop {
            let request = self.openai_request_body(
                system_prompt,
                payload,
                max_tokens,
                reasoning_off,
                json_schema,
                repair,
            );
            let (status, body) = self.send("/chat/completions", Some(&request), true).await?;
            if status != 400 {
                if status >= 400 {
                    return Err(self.http_error(status, &body));
                }
                break body;
            }
            // A 400 is the provider refusing a request feature: drop the one
            // it names, once, and remember it for the run.
            let message = safe_message(&error_object(&body), status, self.key.as_ref());
            let folded = message.to_lowercase();
            if request.get("reasoning_effort").is_some()
                && ["reasoning", "thinking", "effort"]
                    .iter()
                    .any(|w| folded.contains(w))
            {
                self.effort_supported.store(false, Ordering::Relaxed);
                continue;
            }
            let mode = self.schema_mode.load(Ordering::Relaxed);
            if json_schema.is_some()
                && mode != MODE_JSON_OBJECT
                && ["schema", "response_format", "strict", "json"]
                    .iter()
                    .any(|w| folded.contains(w))
            {
                let sent_strict = request["response_format"]["json_schema"]["strict"] == true;
                let next = if mode == MODE_SCHEMA && sent_strict {
                    MODE_SCHEMA_NOT_STRICT
                } else {
                    MODE_JSON_OBJECT
                };
                self.schema_mode.store(next, Ordering::Relaxed);
                continue;
            }
            return Err(ProviderError::Other(format!(
                "{label} rejected the request ({message})."
            )));
        };
        let elapsed = started.elapsed();
        let Some(Value::Array(choices)) = body
            .get("choices")
            .filter(|c| c.as_array().is_some_and(|choices| !choices.is_empty()))
        else {
            return Err(ProviderError::Protocol(format!(
                "{label} chat response is missing the choices array."
            )));
        };
        let first = choices[0].as_object().cloned().unwrap_or_default();
        let finish_reason = error_text(&first, "finish_reason").to_lowercase();
        if BLOCKED_FINISH_REASONS.contains(&finish_reason.as_str()) {
            return Err(ProviderError::ContentBlocked(format!(
                "{label}'s content filter declined this page (finish_reason={finish_reason})."
            )));
        }
        let Some(Value::Object(message)) = first.get("message") else {
            return Err(ProviderError::Protocol(format!(
                "{label} chat response is missing the message object."
            )));
        };
        if let Some(Value::String(refusal)) = message.get("refusal")
            && !refusal.trim().is_empty()
        {
            return Err(ProviderError::ContentBlocked(format!(
                "{label} refused to answer for this page."
            )));
        }
        let text = |key: &str| match message.get(key) {
            Some(Value::String(text)) => pyunicode::strip(text).to_owned(),
            _ => String::new(),
        };
        let usage = body
            .get("usage")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let details = usage
            .get("completion_tokens_details")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(Completion {
            final_text: text("content"),
            native_reasoning: text("reasoning_content"),
            stats: GenerationStats {
                input_tokens: usage.get("prompt_tokens").and_then(Value::as_i64),
                output_tokens: usage.get("completion_tokens").and_then(Value::as_i64),
                reasoning_tokens: details.get("reasoning_tokens").and_then(Value::as_i64),
                ..GenerationStats::default()
            },
            elapsed,
        })
    }

    async fn generate_anthropic(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        json_schema: Option<&Value>,
        repair: Option<&Repair>,
    ) -> Result<Completion, ProviderError> {
        let label = self.preset.label;
        let started = Instant::now();
        let request =
            self.anthropic_request_body(system_prompt, payload, max_tokens, json_schema, repair);
        let (status, body) = self.send("/messages", Some(&request), true).await?;
        if status == 400 {
            return Err(ProviderError::Other(format!(
                "{label} rejected the request ({}).",
                safe_message(&error_object(&body), status, self.key.as_ref())
            )));
        }
        if status >= 400 {
            return Err(self.http_error(status, &body));
        }
        let elapsed = started.elapsed();
        let Some(Value::Array(blocks)) = body.get("content") else {
            return Err(ProviderError::Protocol(format!(
                "{label} response is missing the content array."
            )));
        };
        let stop_reason = body
            .get("stop_reason")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if stop_reason == "refusal" {
            return Err(ProviderError::ContentBlocked(format!(
                "{label} refused to answer for this page."
            )));
        }
        let mut final_text = String::new();
        let mut thinking = String::new();
        for block in blocks.iter().filter_map(Value::as_object) {
            match block.get("type").and_then(Value::as_str) {
                Some("tool_use") if block.get("name") == Some(&json!(RESPONSE_NAME)) => {
                    // The tool input IS the structured reply; serialise it
                    // in the order the model wrote it.
                    if let Some(input) = block.get("input") {
                        final_text = input.to_string();
                    }
                }
                Some("text") if json_schema.is_none() || final_text.is_empty() => {
                    if let Some(Value::String(text)) = block.get("text") {
                        final_text.push_str(text);
                    }
                }
                Some("thinking") => {
                    if let Some(Value::String(text)) = block.get("thinking") {
                        thinking.push_str(text);
                    }
                }
                _ => {}
            }
        }
        let usage = body
            .get("usage")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        Ok(Completion {
            final_text: pyunicode::strip(&final_text).to_owned(),
            native_reasoning: pyunicode::strip(&thinking).to_owned(),
            stats: GenerationStats {
                input_tokens: usage.get("input_tokens").and_then(Value::as_i64),
                output_tokens: usage.get("output_tokens").and_then(Value::as_i64),
                ..GenerationStats::default()
            },
            elapsed,
        })
    }
}

fn configured_model(key: &str) -> AiModelInfo {
    AiModelInfo {
        key: key.to_owned(),
        display_name: key.to_owned(),
        quantization: None,
        params: None,
        loaded: true,
        max_context_length: None,
        // Empty = "can be told not to think": the canonical Pass 1 pair.
        reasoning_options: Vec::new(),
        path: None,
    }
}

fn model_from_entry(raw: &Value) -> Option<AiModelInfo> {
    let raw = raw.as_object()?;
    let key = raw.get("id")?.as_str()?.trim();
    // Gemini lists `models/gemini-2.5-flash`; the bare id is what is stored.
    let key = key.strip_prefix("models/").unwrap_or(key);
    if key.is_empty() {
        return None;
    }
    let mut info = configured_model(key);
    if let Some(display) = raw
        .get("display_name")
        .and_then(Value::as_str)
        .filter(|d| !d.is_empty())
    {
        display.clone_into(&mut info.display_name);
    }
    Some(info)
}

/// One model as the settings picker shows it. Apart from [`AiModelInfo`] on
/// purpose: nothing here reaches a run, a stored extraction or either hash.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CloudModelListing {
    /// The value `[ai] model` takes (Gemini's `models/` prefix removed).
    pub id: String,
    pub display_name: String,
    pub context_length: Option<i64>,
    /// On OpenRouter: a `:free` id (what the free-request allowance covers).
    /// Elsewhere: both stated token prices zero. Never with any non-zero
    /// price field (a per-request fee included), and never guessed: a
    /// provider that states no price is not free here.
    pub free: bool,
    /// US dollars per million prompt tokens; `None` when no price is stated.
    pub prompt_price_per_million: Option<f64>,
    pub completion_price_per_million: Option<f64>,
    /// Whether the listing says the model takes `response_format` /
    /// structured outputs; `None` when it does not say.
    pub structured_output: Option<bool>,
}

/// OpenRouter's free-model daily allowance for one key (`GET /key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FreeDailyRequests {
    pub used: i64,
    pub limit: i64,
    pub remaining: i64,
    pub is_free_tier: Option<bool>,
}

/// A per-token price (a decimal string or a number) as dollars per million
/// tokens. Negative ("varies", as OpenRouter's router models say) or
/// unreadable is no price.
fn per_million(raw: Option<&Value>) -> Option<f64> {
    let per_token = match raw? {
        Value::String(text) => text.trim().parse::<f64>().ok()?,
        Value::Number(number) => number.as_f64()?,
        _ => return None,
    };
    if !per_token.is_finite() || per_token < 0.0 {
        return None;
    }
    // Rounded to a millionth of a dollar: 0.0000003 * 1e6 is not exactly 0.3.
    Some((per_token * 1_000_000.0 * 1_000_000.0).round() / 1_000_000.0)
}

/// True when no field of `pricing` states a cost: every one present reads as
/// exactly zero. A non-zero, negative ("varies") or unreadable price is a cost.
fn no_stated_cost(pricing: Option<&Value>) -> bool {
    let Some(fields) = pricing.and_then(Value::as_object) else {
        return true;
    };
    fields.values().all(|value| {
        let number = match value {
            Value::String(text) => text.trim().parse::<f64>().ok(),
            Value::Number(number) => number.as_f64(),
            _ => None,
        };
        number == Some(0.0)
    })
}

fn listing_from_entry(raw: &Value, provider: &str) -> Option<CloudModelListing> {
    let info = model_from_entry(raw)?;
    let raw = raw.as_object()?;
    let display_name = if info.display_name == info.key {
        raw.get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map_or_else(|| info.key.clone(), str::to_owned)
    } else {
        info.display_name.clone()
    };
    let context_length = ["context_length", "context_window", "max_context_length"]
        .iter()
        .find_map(|name| raw.get(*name).and_then(Value::as_i64))
        .filter(|n| *n > 0);
    let pricing = raw.get("pricing");
    let prompt = per_million(pricing.and_then(|p| p.get("prompt")));
    let completion = per_million(pricing.and_then(|p| p.get("completion")));
    let free = no_stated_cost(pricing)
        && if provider == "openrouter" {
            info.key.ends_with(":free")
        } else {
            prompt == Some(0.0) && completion == Some(0.0)
        };
    let structured_output = raw
        .get("supported_parameters")
        .and_then(Value::as_array)
        .map(|params| {
            params
                .iter()
                .any(|p| matches!(p.as_str(), Some("response_format" | "structured_outputs")))
        });
    Some(CloudModelListing {
        id: info.key,
        display_name,
        context_length,
        free,
        prompt_price_per_million: prompt,
        completion_price_per_million: completion,
        structured_output,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::{self, OSINT_RESPONSE_SCHEMA, TARGET_DECISION_SCHEMA};

    #[test]
    fn listing_reads_price_context_and_parameters_without_guessing() {
        let or = |raw: Value| listing_from_entry(&raw, "openrouter").unwrap();
        let paid = or(json!({
            "id": "openai/gpt-4o-mini", "name": "OpenAI: GPT-4o-mini",
            "context_length": 128000,
            "pricing": {"prompt": "0.00000015", "completion": "0.0000006"},
            "supported_parameters": ["tools", "response_format", "structured_outputs"],
        }));
        assert_eq!(paid.id, "openai/gpt-4o-mini");
        assert_eq!(paid.display_name, "OpenAI: GPT-4o-mini");
        assert_eq!(paid.context_length, Some(128_000));
        assert_eq!(paid.prompt_price_per_million, Some(0.15));
        assert_eq!(paid.completion_price_per_million, Some(0.6));
        assert!(!paid.free);
        assert_eq!(paid.structured_output, Some(true));

        let free = or(json!({
            "id": "meta-llama/llama-3.3-70b-instruct:free",
            "pricing": {"prompt": "0", "completion": "0", "request": "0", "image": "0"},
            "supported_parameters": ["temperature"],
        }));
        assert!(free.free);
        assert_eq!(free.prompt_price_per_million, Some(0.0));
        assert_eq!(free.structured_output, Some(false));
        assert_eq!(free.display_name, free.id);

        // On OpenRouter only the `:free` suffix is free (it is what the free
        // allowance covers): zero token prices alone are not.
        assert!(!or(json!({"id": "x/y", "pricing": {"prompt": 0, "completion": 0}})).free);
        assert!(or(json!({"id": "x/z:free"})).free);
        // Any non-zero price field is a cost, a per-request fee included.
        assert!(
            !or(json!({"id": "x/w:free",
                "pricing": {"prompt": "0", "completion": "0", "request": "0.005"}}))
            .free
        );
        assert!(!or(json!({"id": "x/v:free", "pricing": {"prompt": "-1"}})).free);

        // Elsewhere, both stated token prices zero is free; a suffix means nothing.
        let other = |raw: Value| listing_from_entry(&raw, "openai_compatible").unwrap();
        assert!(other(json!({"id": "x/y", "pricing": {"prompt": 0, "completion": 0}})).free);
        assert!(!other(json!({"id": "x/z:free"})).free);
        assert!(
            !other(json!({"id": "x/y",
                "pricing": {"prompt": 0, "completion": 0, "request": 0.01}}))
            .free
        );

        // No pricing at all (OpenAI, Gemini, Anthropic): never claimed free.
        let bare = listing_from_entry(
            &json!({"id": "models/gemini-2.5-flash", "display_name": "Gemini 2.5 Flash"}),
            "gemini",
        )
        .unwrap();
        assert_eq!(bare.id, "gemini-2.5-flash");
        assert_eq!(bare.display_name, "Gemini 2.5 Flash");
        assert!(!bare.free);
        assert_eq!(bare.prompt_price_per_million, None);
        assert_eq!(bare.structured_output, None);
        assert_eq!(bare.context_length, None);

        // Groq states its window as `context_window`; a router model's "-1"
        // is "varies", not a price; one stated price is not "both zero".
        let groq = listing_from_entry(
            &json!({"id": "llama-3.1-8b-instant", "context_window": 131072,
                "pricing": {"prompt": "-1", "completion": "0"}}),
            "groq",
        )
        .unwrap();
        assert_eq!(groq.context_length, Some(131_072));
        assert_eq!(groq.prompt_price_per_million, None);
        assert!(!groq.free);
        assert!(listing_from_entry(&json!({"id": "  "}), "groq").is_none());
    }

    #[test]
    fn strict_only_where_the_schema_closes_every_object() {
        assert!(!schema_allows_strict(&contract::schema_value(
            OSINT_RESPONSE_SCHEMA
        )));
        assert!(schema_allows_strict(&contract::schema_value(
            TARGET_DECISION_SCHEMA
        )));
    }

    #[test]
    fn quota_and_retry_delay_are_read_from_every_shape() {
        let gemini = error_object(&json!([{"error": {"message": "x", "details": [
            {"violations": [{"quotaId": "GenerateRequestsPerDayPerProjectPerModel"}]},
            {"retryDelay": "17s"}]}}]));
        assert!(is_quota_exhausted(&gemini));
        assert_eq!(retry_after_seconds(&HeaderMap::new(), &gemini), Some(17.0));
        let openai = error_object(&json!({"error": {"code": "insufficient_quota"}}));
        assert!(is_quota_exhausted(&openai));
        let pace = error_object(&json!({"error": {"message": "Rate limit reached"}}));
        assert!(!is_quota_exhausted(&pace));
        // The cause the pause is worded by.
        assert_eq!(quota_cause(&gemini), QuotaCause::UsageLimit);
        assert_eq!(quota_cause(&openai), QuotaCause::NoCredit);
        let openrouter = error_object(&json!({"error": {"code": 429,
            "message": "Rate limit exceeded: free-models-per-day. Add 10 credits to unlock 1000 free model requests per day"}}));
        assert!(is_quota_exhausted(&openrouter));
        assert_eq!(quota_cause(&openrouter), QuotaCause::UsageLimit);
        let mut headers = HeaderMap::new();
        headers.insert("retry-after", HeaderValue::from_static("3"));
        assert_eq!(retry_after_seconds(&headers, &pace), Some(3.0));
        headers.insert("retry-after-ms", HeaderValue::from_static("250"));
        assert_eq!(retry_after_seconds(&headers, &pace), Some(0.25));
    }

    #[test]
    fn safe_message_scrubs_an_echoed_key() {
        let key = ApiKey::new("sk-live-abc").unwrap();
        let error = error_object(&json!({"error": {"message": "bad key sk-live-abc  here"}}));
        assert_eq!(
            safe_message(&error, 400, Some(&key)),
            "bad key [redacted] here"
        );
    }

    #[test]
    fn consent_is_per_provider_and_endpoint() {
        let mut settings = AiSettings::new("https://api.openai.com/v1/", "gpt-x").unwrap();
        settings.provider = "openai".into();
        assert!(CloudConsent::granted("openai", "https://api.openai.com/v1").covers(&settings));
        assert!(!CloudConsent::granted("openai", "https://evil.example/v1").covers(&settings));
        assert!(!CloudConsent::granted("groq", "https://api.openai.com/v1").covers(&settings));
        assert_eq!(cloud_model_key(&settings), "openai:gpt-x");
    }
}
