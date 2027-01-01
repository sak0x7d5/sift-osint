//! `AIService` (port of `ai_engine.py`): Pass 1 extraction and the anchored,
//! model-driven half of Pass 2, over one provider.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Map, Value, json};
use sift_core::investigation_context::InvestigationContext;
use sift_core::profile_fields::{canonical_field, normalize_value};
use sift_store::config::AiSettings;
use sift_store::corrections::AccountState;

use crate::cloud::{self, CloudAccess, CloudProvider, Repair};
use crate::contract::{
    self, DEFAULT_STRUCTURED_RESPONSE_MAX_TOKENS, NATIVE_REASONING_TOKEN_ALLOWANCE,
    PASS_TWO_MAX_INPUT_BYTES, PASS_TWO_MAX_OUTPUT_TOKENS,
};
use crate::events::{AiEvent, AiEventSink, AiTrace, TraceStats};
use crate::provider::{AiModelInfo, Completion, LlamaCppProvider, ProviderError};
use crate::sanitize::{SanitizeError, sanitize_pass_one_extraction};
use crate::synthesis::{
    IdentityStatus, ProfileSynthesis, SiteExtraction, SourceDecision, SynthesisEvidence,
    UserDecisions, aggregate_synthesis, assemble_anchored_profile, merge_extraction, owner_of,
    synthesis_warnings,
};
use crate::validate::{
    PassOneResponse, PassOneShape, ValidationFailure, extraction_value, validate_pass_one_json,
    validate_target_decision,
};

/// `StructuredResponseError`: the model answered, but not with a valid
/// structured reply. Carries response-shape diagnostics only, never content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructuredResponseError {
    pub error_context: String,
    pub stop_reason: Option<String>,
    pub predicted_tokens: Option<i64>,
    pub max_tokens: u32,
    pub parsed_type: &'static str,
    pub final_content_chars: usize,
    pub validation_error: String,
}

impl StructuredResponseError {
    /// `safe_diagnostics()`.
    pub fn safe_diagnostics(&self) -> String {
        format!(
            "validation={}, output_tokens={}/{}, final_chars={}, stop={}",
            self.validation_error,
            self.predicted_tokens
                .map_or_else(|| "unknown".into(), |t| t.to_string()),
            self.max_tokens,
            self.final_content_chars,
            self.stop_reason.as_deref().unwrap_or("unknown")
        )
    }
}

impl std::fmt::Display for StructuredResponseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "llama-server did not return a valid structured {} (predicted_tokens={}, \
             max_tokens={}, parsed_type={}, final_chars={}, validation={}).",
            self.error_context,
            self.predicted_tokens
                .map_or_else(|| "unknown".into(), |t| t.to_string()),
            self.max_tokens,
            self.parsed_type,
            self.final_content_chars,
            self.validation_error
        )
    }
}

/// Every way an AI call can fail.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AiError {
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error("{0}")]
    Structured(StructuredResponseError),
    /// Python `RuntimeError` (no model loaded, an over-budget Pass 2 input).
    #[error("{0}")]
    Runtime(String),
    /// Python `ValueError` (from `urlsplit` or the branding stripper).
    #[error("{0}")]
    Value(String),
    /// A configuration this build cannot serve (the global Pass 2).
    #[error("{0}")]
    NotPorted(String),
    /// A hosted provider was configured but the caller passed no consent
    /// covering it: nothing was sent. The UI shows its consent screen.
    #[error(
        "Sending page text to {provider} needs your consent first: analysis with a hosted \
         model sends other people's profile pages to that provider."
    )]
    ConsentRequired { provider: String },
}

impl From<SanitizeError> for AiError {
    fn from(error: SanitizeError) -> Self {
        Self::Value(error.0)
    }
}

impl AiError {
    /// `type(error).__name__`.
    pub fn python_name(&self) -> &'static str {
        match self {
            Self::Provider(error) => error.python_name(),
            Self::Structured(_) => "StructuredResponseError",
            Self::Runtime(_) => "RuntimeError",
            Self::Value(_) => "ValueError",
            Self::NotPorted(_) => "AIProviderError",
            Self::ConsentRequired { .. } => "AIConsentRequiredError",
        }
    }

    /// `isinstance(error, ProviderWideError)`.
    pub fn is_provider_wide(&self) -> bool {
        matches!(self, Self::Provider(error) if error.is_provider_wide())
    }
}

/// One structured request's description, for the trace.
struct Request<'a> {
    phase: &'static str,
    username: &'a str,
    site_name: &'a str,
    site_id: Option<i64>,
    system_prompt: &'a str,
    payload: Value,
    schema: &'static str,
    error_context: String,
    max_tokens: u32,
    reasoning_off: bool,
    native_reasoning_expected: bool,
}

/// The model a service talks to. One per service, so its size is moot.
#[allow(clippy::large_enum_variant)]
enum Backend {
    Local(LlamaCppProvider),
    Cloud(CloudProvider),
}

impl Backend {
    async fn generate(
        &self,
        system_prompt: &str,
        payload: &Value,
        max_tokens: u32,
        reasoning_off: bool,
        json_schema: &Value,
        repair: Option<&Repair>,
    ) -> Result<Completion, ProviderError> {
        match self {
            // Local: the grammar enforces the schema; there is never a repair.
            Self::Local(provider) => {
                provider
                    .generate(
                        system_prompt,
                        payload,
                        max_tokens,
                        reasoning_off,
                        Some(json_schema),
                    )
                    .await
            }
            Self::Cloud(provider) => {
                provider
                    .generate(
                        system_prompt,
                        payload,
                        max_tokens,
                        reasoning_off,
                        Some(json_schema),
                        repair,
                    )
                    .await
            }
        }
    }

    /// Attempts per structured request: a hosted reply gets one repair.
    const fn attempts(&self) -> u32 {
        match self {
            Self::Local(_) => 1,
            Self::Cloud(_) => 2,
        }
    }
}

/// The AI service: a provider plus the settings and model it runs.
pub struct AiService {
    provider: Option<Backend>,
    settings: Option<AiSettings>,
    model_info: Option<AiModelInfo>,
    sink: Arc<dyn AiEventSink>,
    diagnostics: bool,
}

impl AiService {
    /// A service with no model, as an unanchored rebuild uses: aggregate
    /// synthesis needs none. Traces go to `sink` only when `diagnostics`.
    pub fn without_model(
        settings: Option<AiSettings>,
        sink: Arc<dyn AiEventSink>,
        diagnostics: bool,
    ) -> Self {
        Self {
            provider: None,
            settings,
            model_info: None,
            sink,
            diagnostics,
        }
    }

    /// `AIService.create` with no cloud access: a local llama-server only.
    /// A hosted configuration answers [`AiError::ConsentRequired`].
    pub async fn create(
        settings: AiSettings,
        sink: Arc<dyn AiEventSink>,
        diagnostics: bool,
    ) -> Result<Self, AiError> {
        Self::create_with_access(settings, sink, diagnostics, &CloudAccess::default()).await
    }

    /// `AIService.create`: connect, pick the model, probe its reasoning. A
    /// hosted provider is used only with a consent in `access` covering
    /// exactly this provider and endpoint; without one nothing is sent and
    /// not even the key is looked up.
    pub async fn create_with_access(
        settings: AiSettings,
        sink: Arc<dyn AiEventSink>,
        diagnostics: bool,
        access: &CloudAccess,
    ) -> Result<Self, AiError> {
        let (backend, model_info) = if cloud::is_cloud(&settings) {
            if !access
                .consent
                .as_ref()
                .is_some_and(|consent| consent.covers(&settings))
            {
                return Err(AiError::ConsentRequired {
                    provider: settings.provider.clone(),
                });
            }
            let provider = CloudProvider::new(settings.clone(), access)?;
            let model_info = provider.ensure_model_loaded().await?;
            (Backend::Cloud(provider), model_info)
        } else {
            let provider = LlamaCppProvider::new(settings.clone(), None)?;
            let model_info = provider.ensure_model_loaded().await?;
            (Backend::Local(provider), model_info)
        };
        Ok(Self {
            provider: Some(backend),
            settings: Some(settings),
            model_info: Some(model_info),
            sink,
            diagnostics,
        })
    }

    /// The loaded model, if any.
    pub fn model_info(&self) -> Option<&AiModelInfo> {
        self.model_info.as_ref()
    }

    pub fn settings(&self) -> Option<&AiSettings> {
        self.settings.as_ref()
    }

    pub fn has_model(&self) -> bool {
        self.provider.is_some()
    }

    /// `model_key`: recorded on every extraction. The configured model name
    /// for llama-server (unchanged from Python), `provider:model` for a
    /// hosted one, so a stored row says where it was made.
    pub fn model_key(&self) -> String {
        match &self.settings {
            None => "unconfigured".into(),
            Some(settings) if cloud::is_cloud(settings) => cloud::cloud_model_key(settings),
            Some(settings) => settings.model.clone(),
        }
    }

    /// True when this service sends to a hosted provider.
    pub fn is_cloud(&self) -> bool {
        matches!(self.provider, Some(Backend::Cloud(_)))
    }

    /// True when the loaded model thinks natively and cannot be stopped.
    /// Unknown model info reads as false (the pipeline's tuned case).
    pub fn uses_native_reasoning(&self) -> bool {
        self.model_info
            .as_ref()
            .is_some_and(AiModelInfo::requires_native_reasoning)
    }

    /// Pass 1 output budget, widened only for always-thinking models.
    pub fn pass_one_max_tokens(&self) -> u32 {
        if self.uses_native_reasoning() {
            DEFAULT_STRUCTURED_RESPONSE_MAX_TOKENS + NATIVE_REASONING_TOKEN_ALLOWANCE
        } else {
            DEFAULT_STRUCTURED_RESPONSE_MAX_TOKENS
        }
    }

    /// The canonical pair's hash, whatever this service sends.
    pub fn pass_one_contract_hash(&self) -> String {
        contract::pass_one_contract_hash()
    }

    pub fn synthesis_prompt_fingerprints(&self) -> Map<String, Value> {
        contract::synthesis_prompt_fingerprints(self.settings.as_ref())
    }

    /// Release the provider. Idempotent; the server is the caller's.
    pub fn close(&mut self) {
        self.provider = None;
    }

    /// `extract_profile`: one site's Pass 1. Always-thinking models get the
    /// variant prompt + `NativeReasoningOSINTResponse` and the wider budget,
    /// and no `enable_thinking` switch (`reasoning_off=not native`, as in
    /// Python); every other model gets `enable_thinking: false`.
    pub async fn extract_profile(
        &self,
        username: &str,
        site_name: &str,
        site_id: Option<i64>,
        site_content: &str,
        known_profile_keys: &[String],
    ) -> Result<PassOneResponse, AiError> {
        let native = self.uses_native_reasoning();
        let shape = if native {
            PassOneShape::NativeReasoning
        } else {
            PassOneShape::Canonical
        };
        let request = Request {
            phase: "pass_one",
            username,
            site_name,
            site_id,
            system_prompt: if native {
                contract::pass_one_native_reasoning_prompt()
            } else {
                contract::pass_one_prompt()
            },
            payload: json!({
                "searched_username_do_not_extract": username,
                "site_name": site_name,
                "known_profile_keys": known_profile_keys,
                "site_content": site_content,
            }),
            schema: if native {
                contract::NATIVE_REASONING_SCHEMA
            } else {
                contract::OSINT_RESPONSE_SCHEMA
            },
            error_context: "OSINT extraction".into(),
            max_tokens: self.pass_one_max_tokens(),
            // As Python: the variant relies on the thinking rather than
            // tolerating it, so it does not ask for it to be switched off.
            reasoning_off: !native,
            native_reasoning_expected: native,
        };
        self.respond_structured(
            request,
            |text| validate_pass_one_json(shape, text),
            |mut response: PassOneResponse| {
                response.extraction = sanitize_pass_one_extraction(
                    &response.extraction,
                    username,
                    site_name,
                    site_content,
                )?;
                Ok(response)
            },
            |response| (response.dump(), response.structured_reasoning()),
        )
        .await
    }

    async fn respond_structured<T>(
        &self,
        request: Request<'_>,
        validate: impl Fn(&str) -> Result<T, ValidationFailure>,
        transform: impl FnOnce(T) -> Result<T, AiError>,
        describe: impl Fn(&T) -> (Value, String),
    ) -> Result<T, AiError> {
        let Some(provider) = &self.provider else {
            return Err(AiError::Runtime(
                "Load a model before requesting a response.".into(),
            ));
        };
        let schema = contract::schema_value(request.schema);
        let system_prompt = contract::structured_system_prompt(request.system_prompt);
        let attempts = provider.attempts();
        let mut transform = Some(transform);
        let mut repair: Option<Repair> = None;
        let mut attempt = 1;
        loop {
            let started = Instant::now();
            let generated = provider
                .generate(
                    &system_prompt,
                    &request.payload,
                    request.max_tokens,
                    request.reasoning_off,
                    &schema,
                    repair.as_ref(),
                )
                .await;
            let mut retry_with: Option<Repair> = None;
            let (outcome, completion): (Result<T, AiError>, Option<Completion>) = match generated {
                Err(error) => (Err(error.into()), None),
                Ok(completion) => {
                    let structured = |code: String, chars: usize| {
                        AiError::Structured(StructuredResponseError {
                            error_context: request.error_context.clone(),
                            stop_reason: None,
                            predicted_tokens: completion.stats.output_tokens,
                            max_tokens: request.max_tokens,
                            parsed_type: "str",
                            final_content_chars: chars,
                            validation_error: code,
                        })
                    };
                    let validated = if completion.final_text.is_empty() {
                        Err(("empty_final_response".to_owned(), 0, String::new()))
                    } else {
                        validate(&completion.final_text).map_err(|failure| {
                            (
                                failure.code.to_owned(),
                                completion.final_text.chars().count(),
                                failure.to_string(),
                            )
                        })
                    };
                    let result = match validated {
                        // Validation passed: the transform (the sanitiser)
                        // runs once, and its refusals are never repaired.
                        Ok(value) => match transform.take() {
                            Some(transform) => transform(value),
                            None => Ok(value),
                        },
                        Err((code, chars, detail)) => {
                            if attempt < attempts {
                                retry_with = Some(Repair {
                                    previous_reply: completion.final_text.clone(),
                                    problem: if detail.is_empty() {
                                        "the reply was empty".to_owned()
                                    } else {
                                        detail.split_whitespace().collect::<Vec<_>>().join(" ")
                                    },
                                });
                            }
                            Err(structured(code, chars))
                        }
                    };
                    (result, Some(completion))
                }
            };
            self.emit_trace(
                &request,
                attempt,
                started,
                &outcome,
                completion.as_ref(),
                &describe,
            );
            match retry_with {
                Some(next) => {
                    repair = Some(next);
                    attempt += 1;
                }
                None => return outcome,
            }
        }
    }

    /// One `ai_trace` per attempt, when diagnostics are on.
    fn emit_trace<T>(
        &self,
        request: &Request<'_>,
        attempt: u32,
        started: Instant,
        outcome: &Result<T, AiError>,
        completion: Option<&Completion>,
        describe: &impl Fn(&T) -> (Value, String),
    ) {
        if !self.diagnostics {
            return;
        }
        let validation_error = match outcome {
            Ok(_) => None,
            Err(AiError::Structured(error)) => Some(error.validation_error.clone()),
            Err(error) => Some(error.python_name().to_owned()),
        };
        let (validated_output, structured_reasoning) = match outcome {
            Ok(value) => {
                let (dump, reasoning) = describe(value);
                (Some(dump), reasoning)
            }
            Err(_) => (None, String::new()),
        };
        let stats = completion.map(|c| c.stats.clone()).unwrap_or_default();
        let elapsed = completion.map_or_else(|| started.elapsed(), |c| c.elapsed);
        let nonempty = |text: &str| (!text.is_empty()).then(|| text.to_owned());
        let trace = AiTrace {
            phase: request.phase,
            username: request.username.to_owned(),
            attempt,
            site_id: request.site_id,
            site_name: Some(request.site_name.to_owned()),
            provider: self
                .settings
                .as_ref()
                .map_or_else(|| "unconfigured".into(), |s| s.provider.clone()),
            model: self.model_key(),
            temperature: self.settings.as_ref().map(|s| s.temperature),
            context_length: self.settings.as_ref().map(|s| s.context_length),
            max_tokens: request.max_tokens,
            elapsed_ms: elapsed.as_secs_f64() * 1000.0,
            stats: TraceStats {
                input_tokens: stats.input_tokens,
                output_tokens: stats.output_tokens,
                reasoning_tokens: stats.reasoning_tokens,
                tokens_per_second: stats.tokens_per_second,
                generation_ms: stats.generation_seconds.map(|s| s * 1000.0),
                first_token_ms: stats.time_to_first_token_seconds.map(|s| s * 1000.0),
                model_load_ms: stats.model_load_time_seconds.map(|s| s * 1000.0),
            },
            native_reasoning: completion.and_then(|c| nonempty(&c.native_reasoning)),
            native_reasoning_expected: request.native_reasoning_expected,
            structured_reasoning: nonempty(&structured_reasoning),
            validated_output,
            final_text: completion.and_then(|c| nonempty(&c.final_text)),
            validation_error,
        };
        // Reporting must not change extraction or synthesis behaviour.
        let sink = Arc::clone(&self.sink);
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            sink.emit(AiEvent::Trace(Box::new(trace)));
        }));
    }

    /// `_format_anchors`: anchor values grouped by canonical field,
    /// deduplicated by normalised value, fields sorted.
    fn format_anchors(context: &InvestigationContext) -> Result<Map<String, Value>, AiError> {
        let mut grouped: BTreeMap<String, Vec<Value>> = BTreeMap::new();
        let mut seen: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for anchor in &context.anchors {
            let field = canonical_field(&anchor.field);
            let normalised =
                normalize_value(&field, &anchor.value).map_err(|e| AiError::Value(e.0))?;
            let field_seen = seen.entry(field.clone()).or_default();
            if field_seen.contains(&normalised) {
                continue;
            }
            field_seen.push(normalised);
            grouped
                .entry(field)
                .or_default()
                .push(Value::String(anchor.value.clone()));
        }
        Ok(grouped
            .into_iter()
            .map(|(field, values)| (field, Value::Array(values)))
            .collect())
    }

    async fn assess_target(
        &self,
        username: &str,
        anchors: &Map<String, Value>,
        strong_profile: &Map<String, Value>,
        extraction: &SiteExtraction,
    ) -> Result<IdentityStatus, AiError> {
        let mut payload = Map::new();
        payload.insert("username".into(), json!(username));
        payload.insert(
            "current_site".into(),
            json!({"site_name": extraction.site_name, "extraction": extraction.extraction}),
        );
        if !anchors.is_empty() {
            payload.insert("anchors".into(), Value::Object(anchors.clone()));
        }
        if !strong_profile.is_empty() {
            payload.insert(
                "strong_profile".into(),
                Value::Object(strong_profile.clone()),
            );
        }
        let payload = Value::Object(payload);
        let size = contract::structured_system_prompt(contract::pass_two_prompt()).len()
            + 1
            + sift_store::pyjson::dumps(
                &payload,
                sift_store::pyjson::DumpOptions {
                    indent: None,
                    sort_keys: false,
                    ensure_ascii: false,
                    separators: None,
                },
            )
            .len();
        if size > PASS_TWO_MAX_INPUT_BYTES {
            return Err(AiError::Runtime(format!(
                "Pass-two evidence for site id {} exceeds the {PASS_TWO_MAX_INPUT_BYTES}-byte \
                 input budget.",
                extraction.site_id
            )));
        }
        let request = Request {
            phase: "pass_two",
            username,
            site_name: &extraction.site_name,
            site_id: Some(extraction.site_id),
            system_prompt: contract::pass_two_prompt(),
            payload,
            schema: contract::TARGET_DECISION_SCHEMA,
            error_context: format!("target decision for site id {}", extraction.site_id),
            max_tokens: PASS_TWO_MAX_OUTPUT_TOKENS,
            reasoning_off: false,
            native_reasoning_expected: false,
        };
        self.respond_structured(request, validate_target_decision, Ok, |status| {
            (json!({"identity_status": status.as_str()}), String::new())
        })
        .await
    }

    fn emit_decision(&self, extraction: &SiteExtraction, identity_status: IdentityStatus) {
        self.sink.emit(AiEvent::SynthesisDecision {
            site_id: extraction.site_id,
            site_name: extraction.site_name.clone(),
            username: extraction.username.clone(),
            identity_status,
        });
    }

    /// `synthesize`: aggregate when there are no anchors (no model needed),
    /// else the local two-sweep anchored Pass 2, which works from what the
    /// user `decided`. Without anchors that is not looked at.
    pub async fn synthesize(
        &self,
        username: &str,
        context: &InvestigationContext,
        evidence: &SynthesisEvidence,
        decided: &UserDecisions,
        input_hash: &str,
    ) -> Result<ProfileSynthesis, AiError> {
        if !context.has_anchors() {
            return Ok(aggregate_synthesis(username, input_hash, context, evidence));
        }
        if self.provider.is_none() {
            return Err(AiError::Runtime(
                "Load a model before anchored profile synthesis.".into(),
            ));
        }
        if self.is_cloud() || self.settings.as_ref().is_some_and(AiSettings::is_cloud) {
            return Err(AiError::NotPorted(
                "Anchored synthesis with a hosted model (the global Pass 2) is not available \
                 in this build yet."
                    .into(),
            ));
        }

        let anchors = Self::format_anchors(context)?;
        let mut strong = Map::new();
        let mut decisions: BTreeMap<i64, SourceDecision> = BTreeMap::new();
        let mut warnings = synthesis_warnings(evidence);
        let mut provider_unavailable = false;
        let mut unsure: Vec<SiteExtraction> = Vec::new();

        let mut sorted: Vec<SiteExtraction> = evidence
            .extractions
            .iter()
            .map(|extraction| decided.without_removed(extraction))
            .collect();
        sorted.sort_by_key(|extraction| extraction.site_id);
        for extraction in &sorted {
            if decided.state_of(extraction) == Some(AccountState::Theirs) {
                merge_extraction(
                    &mut strong,
                    &extraction.extraction,
                    Some(owner_of(extraction, username)),
                );
            }
        }
        for extraction in &sorted {
            if extraction.extraction.is_empty() {
                decisions.insert(
                    extraction.site_id,
                    SourceDecision::new(extraction, "ignored", None),
                );
                continue;
            }
            if decided.state_of(extraction).is_some() {
                decisions.insert(extraction.site_id, decided.unjudged(extraction));
                continue;
            }
            if provider_unavailable {
                decisions.insert(
                    extraction.site_id,
                    SourceDecision::new(extraction, "failed", None),
                );
                continue;
            }
            let status = match self
                .assess_target(
                    owner_of(extraction, username),
                    &anchors,
                    &strong,
                    extraction,
                )
                .await
            {
                Ok(status) => status,
                Err(error) if error.is_provider_wide() => {
                    provider_unavailable = true;
                    decisions.insert(
                        extraction.site_id,
                        SourceDecision::new(extraction, "failed", None),
                    );
                    warnings.push(
                        "The AI provider became unavailable during pass two; remaining sources \
                         were left unresolved."
                            .into(),
                    );
                    continue;
                }
                Err(error) => {
                    decisions.insert(
                        extraction.site_id,
                        SourceDecision::new(extraction, "failed", None),
                    );
                    let diagnostics = match &error {
                        AiError::Structured(structured) => {
                            format!(" [{}]", structured.safe_diagnostics())
                        }
                        _ => String::new(),
                    };
                    warnings.push(format!(
                        "Pass-two decision failed for site id {} ({}){diagnostics}; its facts \
                         were not merged.",
                        extraction.site_id,
                        error.python_name()
                    ));
                    continue;
                }
            };
            let disposition = match status {
                IdentityStatus::StrongMatch => {
                    merge_extraction(
                        &mut strong,
                        &extraction.extraction,
                        Some(owner_of(extraction, username)),
                    );
                    "included"
                }
                IdentityStatus::Unsure => {
                    unsure.push(extraction.clone());
                    "included"
                }
                IdentityStatus::Reject => "excluded",
            };
            decisions.insert(
                extraction.site_id,
                SourceDecision::new(extraction, disposition, Some(status)),
            );
            self.emit_decision(extraction, status);
        }

        // Sweep 2: unsure sources, against the grown strong profile.
        for extraction in &unsure {
            if provider_unavailable {
                break;
            }
            let Ok(status) = self
                .assess_target(
                    owner_of(extraction, username),
                    &anchors,
                    &strong,
                    extraction,
                )
                .await
            else {
                continue;
            };
            self.emit_decision(extraction, status);
            let entry = decisions
                .get_mut(&extraction.site_id)
                .expect("decided in sweep one");
            match status {
                IdentityStatus::StrongMatch => {
                    merge_extraction(
                        &mut strong,
                        &extraction.extraction,
                        Some(owner_of(extraction, username)),
                    );
                    entry.identity_status = Some(IdentityStatus::StrongMatch);
                }
                IdentityStatus::Reject => {
                    entry.disposition = "excluded".into();
                    entry.identity_status = Some(IdentityStatus::Reject);
                }
                IdentityStatus::Unsure => {}
            }
        }

        Ok(assemble_anchored_profile(
            username, input_hash, context, evidence, &decisions, warnings,
        ))
    }
}

/// Total values in an extraction: `ai_job_finished.fact_count`.
pub fn fact_count(extraction: &crate::validate::Extraction) -> usize {
    extraction.values().map(Vec::len).sum()
}

/// The stored form of an extraction: `json.dumps(extraction,
/// ensure_ascii=False)`.
pub fn stored_extraction_json(extraction: &crate::validate::Extraction) -> String {
    sift_store::pyjson::dumps(
        &extraction_value(extraction),
        sift_store::pyjson::DumpOptions {
            indent: None,
            sort_keys: false,
            ensure_ascii: false,
            separators: None,
        },
    )
}
