//! The AI rows of the scan-event stream (TAURI_UI_PLAN.md 4.4) and the
//! model-setup stream, as values.
//!
//! [`AiEvent`] serialises to exactly the body of one 4.4 row: `type` plus its
//! fields, as `apps/desktop/src/lib/api/types.ts` spells them. The envelope
//! (`seq`, `job_id`, `at`) belongs to whoever owns the run's channel -- the
//! scan orchestrator or the app -- which flattens these bodies into it. This
//! crate never numbers events, so it cannot break the no-gaps rule.

use serde::Serialize;
use serde_json::Value;

/// The `AppError` wire shape (`{ code, message, detail? }`). Its own type so
/// this crate does not depend on `sift-app`; the codes are the `ai_*`,
/// `database_unavailable` and `internal` members of `ErrorCode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EventError {
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl EventError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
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

/// `ai_model.state`. `server_failed` is NOT an ending (rule 9): `ready` may
/// follow it, because a server the user started may still answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelState {
    Starting,
    ServerFailed,
    Ready,
    Failed,
}

/// `ai_job_finished.outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOutcome {
    WithFacts,
    NoFacts,
    Skipped,
}

/// `ai_job_deferred.reason`. `quota_exhausted`: a hosted provider's
/// allowance is spent; that job and every one after it in the run is
/// deferred (its row stays pending for the next run).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DeferReason {
    ModelUnavailable,
    QuotaExhausted,
}

/// `AiTrace.stats`; absent numbers are omitted.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TraceStats {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_tokens: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tokens_per_second: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub generation_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_token_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_load_ms: Option<f64>,
}

/// `AiTrace` (`AIRequestTrace`); Python's empty strings are `null` here.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiTrace {
    /// `pass_one | pass_two`.
    pub phase: &'static str,
    pub username: String,
    pub attempt: u32,
    pub site_id: Option<i64>,
    pub site_name: Option<String>,
    pub provider: String,
    pub model: String,
    pub temperature: Option<f64>,
    pub context_length: Option<i64>,
    pub max_tokens: u32,
    pub elapsed_ms: f64,
    pub stats: TraceStats,
    pub native_reasoning: Option<String>,
    pub native_reasoning_expected: bool,
    pub structured_reasoning: Option<String>,
    pub validated_output: Option<Value>,
    pub final_text: Option<String>,
    pub validation_error: Option<String>,
}

/// One AI row of the 4.4 table.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type")]
pub enum AiEvent {
    #[serde(rename = "ai_model")]
    Model {
        state: ModelState,
        model: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<EventError>,
    },
    #[serde(rename = "ai_job_scheduled")]
    JobScheduled {
        site_id: i64,
        site_name: Option<String>,
    },
    #[serde(rename = "ai_job_started")]
    JobStarted {
        site_id: i64,
        site_name: String,
        /// The username the page was found under.
        #[serde(skip_serializing_if = "Option::is_none")]
        username: Option<String>,
    },
    #[serde(rename = "ai_job_finished")]
    JobFinished {
        site_id: i64,
        site_name: Option<String>,
        outcome: JobOutcome,
        /// Values stored (every value of every key), 0 when skipped.
        fact_count: usize,
        elapsed_ms: u64,
        model: Option<String>,
        /// What was read, as stored: field to values. Absent when skipped.
        #[serde(skip_serializing_if = "Option::is_none")]
        facts: Option<Value>,
        /// The username the page was found under.
        #[serde(skip_serializing_if = "Option::is_none")]
        username: Option<String>,
    },
    #[serde(rename = "ai_job_failed")]
    JobFailed {
        site_id: i64,
        site_name: String,
        error: EventError,
    },
    #[serde(rename = "ai_job_deferred")]
    JobDeferred {
        site_id: i64,
        site_name: Option<String>,
        reason: DeferReason,
        /// With `quota_exhausted` only: why the provider stopped answering.
        #[serde(skip_serializing_if = "Option::is_none")]
        cause: Option<crate::provider::QuotaCause>,
    },
    #[serde(rename = "ai_scheduling_closed")]
    SchedulingClosed { scheduled_total: usize },
    #[serde(rename = "ai_pass_finished")]
    PassFinished {
        with_facts: usize,
        no_facts: usize,
        skipped: usize,
        failed: usize,
        deferred: usize,
        model_available: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        metrics: Option<Value>,
    },
    #[serde(rename = "ai_trace")]
    Trace(Box<AiTrace>),
    #[serde(rename = "synthesis_started")]
    SynthesisStarted,
    /// Whose one account is, as soon as the model has judged it. An unsure
    /// one can be judged a second time, against everything accepted by then.
    #[serde(rename = "synthesis_decision")]
    SynthesisDecision {
        site_id: i64,
        site_name: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        username: Option<String>,
        identity_status: crate::validate::IdentityStatus,
    },
    #[serde(rename = "synthesis_finished")]
    SynthesisFinished { cache_hit: bool, profile: Value },
    #[serde(rename = "synthesis_failed")]
    SynthesisFailed { error: EventError },
}

/// Where AI events go. Implementations must not block for long: they are
/// called from the pipeline task.
pub trait AiEventSink: Send + Sync {
    fn emit(&self, event: AiEvent);
}

impl<F: Fn(AiEvent) + Send + Sync> AiEventSink for F {
    fn emit(&self, event: AiEvent) {
        self(event);
    }
}

/// A sink that drops everything.
pub struct NoEvents;

impl AiEventSink for NoEvents {
    fn emit(&self, _event: AiEvent) {}
}

/// `SetupEvent.phase`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPhase {
    Probing,
    StartingServer,
    Waiting,
    Listing,
}

/// `SetupEvent` (the `ai_discover` stream).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum SetupEvent {
    Phase {
        phase: SetupPhase,
    },
    ServerOutput {
        line: String,
    },
    Finished {
        /// `ok | failed | cancelled`.
        outcome: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<EventError>,
    },
}

/// One model in `AiDiscovery.models`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiscoveredModel {
    pub id: String,
    pub size_bytes: Option<u64>,
    pub quant: Option<String>,
    pub context_length: Option<i64>,
    /// Always `null`: nothing detects it at setup time.
    pub can_disable_thinking: Option<bool>,
    pub selected: bool,
    pub loaded: bool,
}

/// `AiDiscovery`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AiDiscovery {
    pub endpoint: String,
    pub adopted: bool,
    /// `router | single`, from `/props.role`.
    pub mode: &'static str,
    pub models: Vec<DiscoveredModel>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bodies_match_the_typescript_contract() {
        let body = |e: AiEvent| serde_json::to_value(e).unwrap();
        assert_eq!(
            body(AiEvent::Model {
                state: ModelState::ServerFailed,
                model: "m".into(),
                error: Some(EventError::new("ai_server_not_found", "x")),
            }),
            json!({"type": "ai_model", "state": "server_failed", "model": "m",
                   "error": {"code": "ai_server_not_found", "message": "x"}})
        );
        assert_eq!(
            body(AiEvent::JobDeferred {
                site_id: 3,
                site_name: None,
                reason: DeferReason::ModelUnavailable,
                cause: None,
            }),
            json!({"type": "ai_job_deferred", "site_id": 3, "site_name": null,
                   "reason": "model_unavailable"})
        );
        assert_eq!(
            body(AiEvent::SynthesisStarted),
            json!({"type": "synthesis_started"})
        );
        let trace = body(AiEvent::Trace(Box::new(AiTrace {
            phase: "pass_one",
            username: "u".into(),
            attempt: 1,
            site_id: None,
            site_name: Some("S".into()),
            provider: "llamacpp".into(),
            model: "m".into(),
            temperature: Some(0.1),
            context_length: Some(8192),
            max_tokens: 1024,
            elapsed_ms: 5.0,
            stats: TraceStats::default(),
            native_reasoning: None,
            native_reasoning_expected: false,
            structured_reasoning: None,
            validated_output: None,
            final_text: None,
            validation_error: None,
        })));
        assert_eq!(trace["type"], "ai_trace");
        assert_eq!(trace["phase"], "pass_one");
        assert_eq!(trace["stats"], json!({}));
        assert_eq!(
            serde_json::to_value(SetupEvent::Phase {
                phase: SetupPhase::StartingServer
            })
            .unwrap(),
            json!({"type": "phase", "phase": "starting_server"})
        );
    }
}
