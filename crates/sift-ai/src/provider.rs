//! `LlamaCppProvider`: llama.cpp `llama-server` over its OpenAI-compatible
//! routes (port of the llama.cpp half of `ai_provider.py`).
//!
//! Load-bearing rules, all measured on the Python side (see CLAUDE.md):
//!
//! - Router vs single model is decided by `/props.role == "router"`, never
//!   assumed.
//! - Reasoning is turned off ONLY with `chat_template_kwargs:
//!   {"enable_thinking": false}`. `reasoning`, `reasoning_budget` and
//!   `reasoning_format` are never sent: the first two are silently ignored,
//!   the third suppresses extraction rather than thinking.
//! - The schema is ENFORCED through `response_format` (llama.cpp compiles it
//!   to a grammar); it is never pasted into the prompt.
//! - `message.reasoning_content` is read into its own field and never reaches
//!   the JSON that is validated.
//!
//! Hosted providers live in [`crate::cloud`]; nothing here is ever sent to
//! one (no `chat_template_kwargs`, no bearer token from `LLAMA_API_TOKEN`).

use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Map, Value, json};
use sift_core::pyunicode;
use sift_store::config::AiSettings;
use sift_store::pyjson::{DumpOptions, dumps};

/// `CONNECT_TIMEOUT_SECONDS`.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// `READ_TIMEOUT_SECONDS`: sized for a cold model load off a slow disk.
pub const READ_TIMEOUT: Duration = Duration::from_secs(600);
/// `ROUTER_ROLE`.
pub const ROUTER_ROLE: &str = "router";

static QUANT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[-_.])((?:IQ|Q)\d+(?:_[A-Z0-9]+)*|BF16|F16|F32|MXFP4)(?:[-_.]|$)")
        .expect("valid regex")
});
static PARAMS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:^|[-_.])E?(\d+(?:\.\d+)?)\s*B(?:[-_.]|$)").expect("valid regex")
});

/// The provider errors, by the Python class they port. Provider-wide ones
/// ([`ProviderError::is_provider_wide`]) mean every further request this run
/// would fail the same way.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// `AIProviderUnavailableError`: unreachable, timed out, or a 408/429/5xx
    /// (503 is llama-server's "still loading").
    #[error("{0}")]
    Unavailable(String),
    /// `AIProviderAuthenticationError`: 401/403.
    #[error("{0}")]
    Authentication(String),
    /// `AIProviderProtocolError`: an unsupported response shape.
    #[error("{0}")]
    Protocol(String),
    /// `AIModelNotFoundError`: reachable, but not serving the model.
    #[error("{0}")]
    ModelNotFound(String),
    /// `AIProviderError`: anything else (another HTTP error, a hosted
    /// provider this build does not have).
    #[error("{0}")]
    Other(String),
    /// A hosted provider needs an API key and none was found (credential
    /// store, then the configured environment variable).
    #[error("{0}")]
    KeyMissing(String),
    /// A hosted provider refused the API key (401/403). Kept apart from
    /// [`Self::Authentication`], which is llama-server's token, so the local
    /// path's wire codes do not change.
    #[error("{0}")]
    KeyRejected(String),
    /// `AIQuotaExhaustedError`: the allowance is spent (daily quota, no
    /// credit, or a retry delay too long to wait out). Provider-wide.
    #[error("{0}")]
    QuotaExhausted(String, QuotaCause),
    /// `AIRateLimitedError`: refused for pace and kept refusing after the
    /// retries. NOT provider-wide: the next request a minute later may pass.
    #[error("{0}")]
    RateLimited(String),
    /// `AIContentBlockedError`: the provider's own filter declined this one
    /// page. Never provider-wide.
    #[error("{0}")]
    ContentBlocked(String),
}

impl ProviderError {
    /// `ProviderWideError`.
    pub fn is_provider_wide(&self) -> bool {
        matches!(
            self,
            Self::Unavailable(_)
                | Self::Authentication(_)
                | Self::KeyMissing(_)
                | Self::KeyRejected(_)
                | Self::QuotaExhausted(..)
        )
    }

    /// `type(error).__name__`, for the warnings Python writes.
    pub fn python_name(&self) -> &'static str {
        match self {
            Self::Unavailable(_) => "AIProviderUnavailableError",
            Self::Authentication(_) => "AIProviderAuthenticationError",
            Self::Protocol(_) => "AIProviderProtocolError",
            Self::ModelNotFound(_) => "AIModelNotFoundError",
            Self::Other(_) => "AIProviderError",
            Self::KeyMissing(_) | Self::KeyRejected(_) => "AIProviderAuthenticationError",
            Self::QuotaExhausted(..) => "AIQuotaExhaustedError",
            Self::RateLimited(_) => "AIRateLimitedError",
            Self::ContentBlocked(_) => "AIContentBlockedError",
        }
    }
}

/// Why a hosted provider's allowance counts as spent: the UI words the pause
/// by it, and only `no_credit` needs the user to do something first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaCause {
    /// A request quota (per day, per project) is used up; it resets.
    UsageLimit,
    /// The account has no credit or billing left (402, or a credit message).
    NoCredit,
    /// The provider asked for a wait too long to sit out mid-scan.
    LongWait,
}

/// `AIModelInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModelInfo {
    pub key: String,
    pub display_name: String,
    pub quantization: Option<String>,
    pub params: Option<String>,
    pub loaded: bool,
    pub max_context_length: Option<i64>,
    pub reasoning_options: Vec<String>,
    /// The `.gguf` path the server reports, when it reports one (not in the
    /// Python dataclass; setup uses it for `size_bytes`).
    pub path: Option<String>,
}

impl AiModelInfo {
    pub fn supports_reasoning_off(&self) -> bool {
        self.reasoning_options.is_empty() || self.reasoning_options.iter().any(|o| o == "off")
    }

    /// True when the model thinks natively and cannot be told not to: such a
    /// model is allowed (degraded, not incompatible) and gets the variant
    /// Pass 1 pair and the widened budget.
    pub fn requires_native_reasoning(&self) -> bool {
        !self.reasoning_options.is_empty() && !self.reasoning_options.iter().any(|o| o == "off")
    }
}

/// `AIGenerationStats`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GenerationStats {
    pub input_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
    pub reasoning_tokens: Option<i64>,
    pub tokens_per_second: Option<f64>,
    pub generation_seconds: Option<f64>,
    pub time_to_first_token_seconds: Option<f64>,
    pub model_load_time_seconds: Option<f64>,
}

/// `AICompletion`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Completion {
    pub final_text: String,
    pub native_reasoning: String,
    pub stats: GenerationStats,
    pub elapsed: Duration,
}

fn basename(name: &str) -> &str {
    let tail = name.rsplit('/').next().unwrap_or(name);
    let tail = tail.rsplit('\\').next().unwrap_or(tail);
    tail.strip_suffix(".gguf").unwrap_or(tail)
}

/// `_quantization_from_name`.
pub fn quantization_from_name(name: &str) -> Option<String> {
    QUANT
        .captures(basename(name))
        .map(|captures| captures[1].to_uppercase())
}

/// `_params_from_name`.
pub fn params_from_name(name: &str) -> Option<String> {
    PARAMS
        .captures(basename(name))
        .map(|captures| format!("{}B", &captures[1]))
}

fn int_field(map: &Map<String, Value>, key: &str) -> Option<i64> {
    match map.get(key)? {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().map(|f| f.trunc() as i64)),
        _ => None,
    }
}

fn float_field(map: &Map<String, Value>, key: &str) -> Option<f64> {
    match map.get(key)? {
        Value::Number(number) => number.as_f64(),
        _ => None,
    }
}

/// What `/props` and `/v1/models` say about the server's shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerModels {
    pub router: bool,
    pub models: Vec<AiModelInfo>,
}

/// The llama.cpp provider.
pub struct LlamaCppProvider {
    settings: AiSettings,
    client: reqwest::Client,
    token: Option<String>,
    model_info: Mutex<Option<AiModelInfo>>,
}

impl LlamaCppProvider {
    /// A provider for `settings`, with `LLAMA_API_TOKEN` as the bearer token
    /// when `api_token` is `None` (an empty token sends no header).
    pub fn new(settings: AiSettings, api_token: Option<String>) -> Result<Self, ProviderError> {
        let token = api_token
            .or_else(|| std::env::var("LLAMA_API_TOKEN").ok())
            .filter(|token| !token.is_empty());
        let client = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .read_timeout(READ_TIMEOUT)
            // A local endpoint: never route it through a system proxy.
            .no_proxy()
            .build()
            .map_err(|error| ProviderError::Other(format!("HTTP client setup failed: {error}")))?;
        Ok(Self {
            settings,
            client,
            token,
            model_info: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> &AiSettings {
        &self.settings
    }

    /// The model chosen by [`Self::ensure_model_loaded`], if it has run.
    pub fn model_info(&self) -> Option<AiModelInfo> {
        self.model_info.lock().expect("not poisoned").clone()
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.settings.base_url.trim_end_matches('/'))
    }

    async fn request(
        &self,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Map<String, Value>, ProviderError> {
        let mut request = match body {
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
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(|error| {
            if error.is_timeout() {
                ProviderError::Unavailable(format!("llama-server timed out while calling {path}."))
            } else {
                ProviderError::Unavailable(format!(
                    "Unable to reach llama-server at {}.",
                    self.settings.base_url
                ))
            }
        })?;
        let status = response.status().as_u16();
        if matches!(status, 401 | 403) {
            return Err(ProviderError::Authentication(
                "llama-server rejected the configured API token.".into(),
            ));
        }
        if matches!(status, 408 | 429 | 500 | 502 | 503 | 504) {
            return Err(ProviderError::Unavailable(format!(
                "llama-server is temporarily unavailable (HTTP {status})."
            )));
        }
        if status >= 400 {
            return Err(ProviderError::Other(format!(
                "llama-server returned HTTP {status} for {path}."
            )));
        }
        let bytes = response.bytes().await.map_err(|error| {
            if error.is_timeout() {
                ProviderError::Unavailable(format!("llama-server timed out while calling {path}."))
            } else {
                ProviderError::Unavailable(format!(
                    "Unable to reach llama-server at {}.",
                    self.settings.base_url
                ))
            }
        })?;
        match serde_json::from_slice::<Value>(&bytes) {
            Ok(Value::Object(map)) => Ok(map),
            Ok(_) => Err(ProviderError::Protocol(
                "llama-server returned an invalid top-level response.".into(),
            )),
            Err(_) => Err(ProviderError::Protocol(
                "llama-server returned a non-JSON response.".into(),
            )),
        }
    }

    /// `GET /props`, raw.
    pub async fn props(&self) -> Result<Map<String, Value>, ProviderError> {
        self.request("/props", None).await
    }

    /// `list_models`, plus whether the server is a router.
    pub async fn server_models(&self) -> Result<ServerModels, ProviderError> {
        let props = self.props().await?;
        if props.get("role").and_then(Value::as_str) == Some(ROUTER_ROLE) {
            let listing = self.request("/v1/models", None).await?;
            let Some(Value::Array(data)) = listing.get("data") else {
                return Err(ProviderError::Protocol(
                    "llama-server model listing is missing the data array.".into(),
                ));
            };
            return Ok(ServerModels {
                router: true,
                models: data.iter().filter_map(model_from_router_entry).collect(),
            });
        }
        Ok(ServerModels {
            router: false,
            models: model_from_props(&props).into_iter().collect(),
        })
    }

    /// `list_models`: every model this server can serve.
    pub async fn list_models(&self) -> Result<Vec<AiModelInfo>, ProviderError> {
        Ok(self.server_models().await?.models)
    }

    /// `ensure_model_loaded`: the configured model, or the only one on offer;
    /// then the reasoning probe. Nothing is loaded here even in router mode
    /// except by the probe itself, which the first extraction would pay for.
    pub async fn ensure_model_loaded(&self) -> Result<AiModelInfo, ProviderError> {
        let models = self.list_models().await?;
        if models.is_empty() {
            return Err(ProviderError::ModelNotFound(format!(
                "llama-server at {} is serving no models.",
                self.settings.base_url
            )));
        }
        let configured = &self.settings.model;
        let selected = match models.iter().find(|model| &model.key == configured) {
            Some(model) => model.clone(),
            None if models.len() == 1 => models[0].clone(),
            None => {
                let mut keys: Vec<&str> = models.iter().map(|m| m.key.as_str()).collect();
                keys.sort_unstable();
                keys.truncate(8);
                return Err(ProviderError::ModelNotFound(format!(
                    "llama-server is not serving {}. Available: {}",
                    pyunicode::repr(configured),
                    keys.join(", ")
                )));
            }
        };
        // Set BEFORE probing: the probe goes through `generate`.
        *self.model_info.lock().expect("not poisoned") = Some(selected.clone());
        let probed = self.probe_reasoning(selected).await;
        *self.model_info.lock().expect("not poisoned") = Some(probed.clone());
        Ok(probed)
    }

    /// `_probe_reasoning`: ask for no thinking on a trivial prompt and see
    /// whether `reasoning_content` comes back anyway. Failure leaves the
    /// capability unknown (the canonical Pass 1 pair).
    async fn probe_reasoning(&self, model: AiModelInfo) -> AiModelInfo {
        let Ok(completion) = self
            .generate(
                "Reply with the single word ok.",
                &json!({"ping": "ok"}),
                16,
                true,
                None,
            )
            .await
        else {
            return model;
        };
        let thinks_anyway = !completion.native_reasoning.is_empty();
        AiModelInfo {
            loaded: true,
            reasoning_options: if thinks_anyway {
                vec!["on".into()]
            } else {
                vec!["off".into(), "on".into()]
            },
            ..model
        }
    }

    /// The exact `/v1/chat/completions` body `generate` sends.
    pub fn request_body(
        &self,
        model_key: &str,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: Option<&Value>,
    ) -> Value {
        let user = dumps(
            payload,
            DumpOptions {
                indent: None,
                sort_keys: false,
                ensure_ascii: false,
                separators: None,
            },
        );
        let mut body = Map::new();
        body.insert("model".into(), json!(model_key));
        body.insert(
            "messages".into(),
            json!([
                {"role": "system", "content": system_prompt},
                {"role": "user", "content": user},
            ]),
        );
        body.insert("stream".into(), json!(false));
        body.insert("temperature".into(), json!(self.settings.temperature));
        body.insert("max_tokens".into(), json!(max_tokens));
        if let Some(schema) = json_schema {
            body.insert(
                "response_format".into(),
                json!({
                    "type": "json_schema",
                    "json_schema": {"name": "sherlock_response", "schema": schema, "strict": true},
                }),
            );
        }
        if reasoning_off {
            // The ONLY per-request reasoning switch llama-server honours.
            body.insert(
                "chat_template_kwargs".into(),
                json!({"enable_thinking": false}),
            );
        }
        Value::Object(body)
    }

    /// `generate`: one chat completion.
    pub async fn generate(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: Option<&Value>,
    ) -> Result<Completion, ProviderError> {
        let model = match self.model_info() {
            Some(model) => model,
            None => Box::pin(self.ensure_model_loaded()).await?,
        };
        let body = self.request_body(
            &model.key,
            system_prompt,
            payload,
            max_tokens,
            reasoning_off,
            json_schema,
        );
        let started = Instant::now();
        let response = self.request("/v1/chat/completions", Some(&body)).await?;
        let elapsed = started.elapsed();
        let message = match response.get("choices") {
            Some(Value::Array(choices)) if !choices.is_empty() => choices[0].get("message"),
            _ => {
                return Err(ProviderError::Protocol(
                    "llama-server chat response is missing the choices array.".into(),
                ));
            }
        };
        let Some(Value::Object(message)) = message else {
            return Err(ProviderError::Protocol(
                "llama-server chat response is missing the message object.".into(),
            ));
        };
        let text = |key: &str| match message.get(key) {
            Some(Value::String(text)) => pyunicode::strip(text).to_owned(),
            _ => String::new(),
        };
        Ok(Completion {
            final_text: text("content"),
            native_reasoning: text("reasoning_content"),
            stats: build_stats(&response),
            elapsed,
        })
    }
}

fn build_stats(body: &Map<String, Value>) -> GenerationStats {
    let empty = Map::new();
    let usage = body
        .get("usage")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let timings = body
        .get("timings")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let prompt_ms = float_field(timings, "prompt_ms");
    let predicted_ms = float_field(timings, "predicted_ms");
    let output_tokens = int_field(usage, "completion_tokens");
    let tokens_per_second = float_field(timings, "predicted_per_second");
    let mut generation_seconds = predicted_ms.map(|ms| ms / 1000.0);
    if generation_seconds.is_none()
        && let (Some(rate), Some(tokens)) = (tokens_per_second, output_tokens)
        && rate != 0.0
        && tokens != 0
    {
        generation_seconds = Some(tokens as f64 / rate);
    }
    GenerationStats {
        input_tokens: int_field(usage, "prompt_tokens"),
        output_tokens,
        reasoning_tokens: None,
        tokens_per_second,
        generation_seconds,
        time_to_first_token_seconds: prompt_ms.map(|ms| ms / 1000.0),
        model_load_time_seconds: None,
    }
}

fn model_from_router_entry(raw: &Value) -> Option<AiModelInfo> {
    let raw = raw.as_object()?;
    let key = raw.get("id")?.as_str().filter(|key| !key.is_empty())?;
    let empty = Map::new();
    let status = raw
        .get("status")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut path = String::new();
    if let Some(Value::Array(args)) = status.get("args") {
        for (index, argument) in args.iter().enumerate() {
            if matches!(argument.as_str(), Some("-m" | "--model")) && index + 1 < args.len() {
                if let Some(candidate) = args[index + 1].as_str() {
                    path = candidate.to_owned();
                }
                break;
            }
        }
    }
    let source = if path.is_empty() { key } else { path.as_str() };
    Some(AiModelInfo {
        key: key.to_owned(),
        display_name: key.strip_suffix("-GGUF").unwrap_or(key).to_owned(),
        quantization: quantization_from_name(source),
        params: params_from_name(source),
        loaded: status.get("value").and_then(Value::as_str) == Some("loaded"),
        max_context_length: None,
        reasoning_options: Vec::new(),
        path: (!path.is_empty()).then_some(path),
    })
}

fn model_from_props(props: &Map<String, Value>) -> Option<AiModelInfo> {
    let raw_path = props.get("model_path")?.as_str()?;
    if raw_path.is_empty() || raw_path == "none" {
        return None;
    }
    let normalised = raw_path.replace('\\', "/");
    let name = normalised
        .rsplit('/')
        .next()
        .unwrap_or(&normalised)
        .to_owned();
    let context_length = props
        .get("default_generation_settings")
        .and_then(Value::as_object)
        .and_then(|generation| match generation.get("n_ctx") {
            Some(Value::Number(n)) => n.as_i64(),
            _ => None,
        });
    Some(AiModelInfo {
        display_name: name.strip_suffix(".gguf").unwrap_or(&name).to_owned(),
        quantization: quantization_from_name(&name),
        params: params_from_name(&name),
        key: name,
        loaded: true,
        max_context_length: context_length,
        reasoning_options: Vec::new(),
        path: Some(raw_path.to_owned()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quant_and_params_from_names() {
        assert_eq!(
            quantization_from_name("Qwen3-8B-Q4_K_M.gguf").as_deref(),
            Some("Q4_K_M")
        );
        assert_eq!(
            params_from_name("Qwen3-8B-Q4_K_M.gguf").as_deref(),
            Some("8B")
        );
        assert_eq!(
            params_from_name("gemma-3n-E2B-it-iq4_xs").as_deref(),
            Some("2B")
        );
        assert_eq!(
            quantization_from_name("gemma-3n-E2B-it-iq4_xs").as_deref(),
            Some("IQ4_XS")
        );
        assert_eq!(
            quantization_from_name("D:\\m\\model-bf16.gguf").as_deref(),
            Some("BF16")
        );
        assert_eq!(params_from_name("Qwen3"), None);
    }

    #[test]
    fn stats_invert_rate_when_duration_missing() {
        let body = json!({"usage": {"completion_tokens": 50, "prompt_tokens": 10},
                          "timings": {"predicted_per_second": 25.0, "prompt_ms": 200.0}});
        let stats = build_stats(body.as_object().unwrap());
        assert_eq!(stats.generation_seconds, Some(2.0));
        assert_eq!(stats.time_to_first_token_seconds, Some(0.2));
        assert_eq!(stats.input_tokens, Some(10));
    }
}
