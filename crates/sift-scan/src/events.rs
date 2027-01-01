//! The wire types of a scan: the request, the plan, and the event stream
//! (`TAURI_UI_PLAN.md` 4.3 / 4.4). The window's TypeScript copy is
//! `apps/desktop/src/lib/api/types.ts`; field names, enum spellings and the
//! `type` tag match it exactly.
//!
//! AI events (`ai_model`, `ai_job_*`, `synthesis_*`, `ai_trace`, ...) are
//! built by `sift-ai` (`AiEvent`, which owns their field names) and carried
//! here as [`EventBody::Ai`], already serialised; the envelope and the
//! ordering rules are the same for them.

use serde::{Deserialize, Serialize};

// ------------------------------------------------------------------ errors

/// The wire shape of `AppError` (`code`, `message`, `detail?`). The code is a
/// plain string so it passes through the command layer unchanged; the values
/// used here are all members of the `ErrorCode` union.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventError {
    pub code: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl EventError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.to_owned(),
            message: message.into(),
            detail: None,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }
}

impl std::fmt::Display for EventError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EventError {}

// ------------------------------------------------------- request and plan

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportChoice {
    Auto,
    Browser,
    Http,
}

impl TransportChoice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Browser => "browser",
            Self::Http => "http",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "auto" => Some(Self::Auto),
            "browser" => Some(Self::Browser),
            "http" => Some(Self::Http),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    #[default]
    Resume,
    Fresh,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Anchor {
    pub field: String,
    pub value: String,
}

/// Every one optional: absent means config, then default. `proxy: null` is a
/// value ("no proxy, whatever the config says"), absent is not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Overrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transport: Option<TransportChoice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concurrency: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<f64>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub proxy: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nsfw: Option<bool>,
}

/// `Option<Option<T>>` where a present `null` is `Some(None)`.
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(
        value: &Option<Option<String>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<String>>, D::Error> {
        Option::<String>::deserialize(d).map(Some)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanRequest {
    pub username: String,
    #[serde(default)]
    pub mode: ScanMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sites: Option<Vec<String>>,
    #[serde(default)]
    pub analyse: bool,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    #[serde(default)]
    pub force_synthesis: bool,
    #[serde(default)]
    pub diagnostics: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Overrides>,
}

/// `build_profile`'s input (4.3, Profile): the synthesis-only run.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ProfileRequest {
    #[serde(default)]
    pub username: String,
    /// Build this person's profile, across every username linked to them,
    /// instead of `username`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    #[serde(default)]
    pub anchors: Vec<Anchor>,
    /// Rebuild (`force`): bypass and overwrite the stored profile.
    #[serde(default)]
    pub rebuild: bool,
    /// Read stored pages still waiting before synthesising.
    #[serde(default)]
    pub analyse_pending: bool,
    #[serde(default)]
    pub diagnostics: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingSource {
    Request,
    Config,
    Default,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sourced<T> {
    pub value: T,
    pub source: SettingSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSettings {
    pub transport: Sourced<TransportChoice>,
    pub concurrency: Sourced<i64>,
    pub timeout: Sourced<f64>,
    pub proxy: Sourced<Option<String>>,
    pub nsfw: Sourced<bool>,
    pub model: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanPlan {
    pub username: String,
    pub known: bool,
    pub total_sites: u64,
    pub stored: u64,
    pub to_check: u64,
    /// Stored found pages not yet read under the current Pass 1 contract;
    /// null when the database cannot say.
    pub pending_analysis: Option<u64>,
    pub retired: u64,
    pub resolved: ResolvedSettings,
    pub browser_needed: bool,
}

// ------------------------------------------------------------------ events

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SiteStatus {
    Claimed,
    Available,
    Unknown,
    Illegal,
    Waf,
}

impl From<sift_core::result::QueryStatus> for SiteStatus {
    fn from(status: sift_core::result::QueryStatus) -> Self {
        use sift_core::result::QueryStatus as Q;
        match status {
            Q::Claimed => Self::Claimed,
            Q::Available => Self::Available,
            Q::Unknown => Self::Unknown,
            Q::Illegal => Self::Illegal,
            Q::Waf => Self::Waf,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Confirmed,
    Probable,
    Ambiguous,
}

impl From<sift_core::detection::QueryConfidence> for Confidence {
    fn from(confidence: sift_core::detection::QueryConfidence) -> Self {
        use sift_core::detection::QueryConfidence as C;
        match confidence {
            C::Confirmed => Self::Confirmed,
            C::Probable => Self::Probable,
            C::Ambiguous => Self::Ambiguous,
        }
    }
}

/// What a found page gives about its owner (`sift_extract::page_preview`):
/// words of the page for the user to judge, not facts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageWords {
    pub name: Option<String>,
    pub about: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SiteResult {
    pub site_name: String,
    pub url_main: Option<String>,
    pub url_user: Option<String>,
    pub status: SiteStatus,
    pub confidence: Option<Confidence>,
    pub context: Option<String>,
    pub http_status: Option<i64>,
    pub elapsed_ms: Option<u64>,
    /// An open string ("http", "browser", "api", ...), never a closed set.
    pub transport: Option<String>,
    pub restored: bool,
    pub site_id: Option<i64>,
    pub scanned_at: Option<String>,
    /// Only on a found site whose page gives a name or a bio.
    #[serde(default)]
    pub page: Option<PageWords>,
}

/// `AutoScanStats` (auto_transport.py), every field.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransportSummary {
    pub routed_http: u64,
    pub routed_browser: u64,
    pub calibrated_browser: u64,
    pub unverified: u64,
    pub uncalibrated: u64,
    pub stale: u64,
    pub escalated: u64,
    pub escalated_unusable: u64,
    pub escalated_canary: u64,
    pub demoted: Vec<String>,
    pub escalation_failed: u64,
    pub browser_error: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanCounts {
    pub found: u64,
    pub absent: u64,
    pub inconclusive: u64,
    pub blocked: u64,
    pub rejected: u64,
}

impl ScanCounts {
    pub fn add(&mut self, status: SiteStatus) {
        match status {
            SiteStatus::Claimed => self.found += 1,
            SiteStatus::Available => self.absent += 1,
            SiteStatus::Unknown => self.inconclusive += 1,
            SiteStatus::Waf => self.blocked += 1,
            SiteStatus::Illegal => self.rejected += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunKind {
    Scan,
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageLevel {
    Debug,
    Info,
    Warning,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserState {
    Installing,
    Starting,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    NotInstalled,
    ConsentRequired,
    Blocked,
    LaunchFailed,
    Unsupported,
    /// It started, then stopped answering part-way through the scan.
    Crashed,
}

/// What a run does instead when the browser is gone (`browser_unavailable`
/// with `fatal: false`). Only one value today: the rest of the scan is
/// checked over plain HTTP, and every such row says `transport: "http"`, so
/// the next browser run re-checks whatever it did not confirm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fallback {
    FastMode,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FastModeReason {
    Configured,
    Requested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunOutcomeKind {
    Completed,
    Interrupted,
    Failed,
}

/// The AI configuration a run uses (`run_started.ai`); null without
/// `analyse` or without a configured model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunAiConfig {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub temperature: f64,
    pub context_length: i64,
}

/// Why a site that was already being checked is waiting again
/// (`site_waiting`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// It did not answer in time and gets one more try.
    Timeout,
    /// It answered, and needs one more request before the verdict stands: the
    /// profile page itself, or the same question asked in the browser.
    SecondLook,
}

/// One row of the 4.4 table each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum EventBody {
    RunStarted {
        kind: RunKind,
        /// The person's name when `person` is set.
        username: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        person: Option<String>,
        mode: ScanMode,
        analyse: bool,
        targeted: bool,
        resolved: ResolvedSettings,
        anchors: Vec<Anchor>,
        ai: Option<RunAiConfig>,
    },
    Message {
        level: MessageLevel,
        code: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hint: Option<String>,
    },
    RetiredSitesRemoved {
        count: u64,
    },
    /// Stored extractions a different model made (only on a mismatch).
    ExtractionsFromOtherModels {
        models: Vec<ModelCount>,
        configured_model: String,
    },
    RestoredResults {
        results: Vec<SiteResult>,
        to_check: u64,
    },
    NothingToCheck {
        stored: u64,
    },
    BrowserStatus {
        state: BrowserState,
    },
    BrowserUnavailable {
        reason: UnavailableReason,
        fatal: bool,
        /// Set when the run carries on without the browser (never with
        /// `fatal: true`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fallback: Option<Fallback>,
        error: EventError,
    },
    ScanStarted {
        total: u64,
    },
    /// The engine has started on this site: a place is free and a request is
    /// going out, for at most `limit_ms`. Sent again for every further request
    /// the same site needs. Always before the site's `site_result`.
    SiteStarted {
        site_name: String,
        limit_ms: u64,
    },
    /// The site gave its place up and queues for another one (after the sites
    /// already waiting). The next `site_started` says when it got it.
    SiteWaiting {
        site_name: String,
        reason: WaitReason,
    },
    SiteResult {
        result: SiteResult,
    },
    TransportSummary(TransportSummary),
    FastMode {
        reason: FastModeReason,
    },
    ScanFinished {
        counts: ScanCounts,
        elapsed_ms: u64,
        /// Sites checked over plain HTTP only because the browser failed to
        /// start or stopped mid-scan (`browser_unavailable { fallback }`).
        #[serde(default)]
        fast_fallback: u64,
    },
    /// A targeted (`sites` + `analyse`) run's Pass 1 is done; it has no
    /// Pass 2.
    TargetedFinished,
    RunFinished {
        outcome: RunOutcomeKind,
        exit_code: i32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<EventError>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cleanup_errors: Option<Vec<String>>,
    },
    /// One `sift-ai` row (`ai_model`, `ai_job_*`, `ai_scheduling_closed`,
    /// `ai_pass_finished`, `ai_trace`, `synthesis_*`): its own `type` and
    /// fields, as `AiEvent` serialises them.
    #[serde(untagged)]
    Ai(serde_json::Value),
}

/// `extractions_from_other_models.models[]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCount {
    pub model: Option<String>,
    pub count: i64,
}

/// The `type` of every AI row, as the wire spells it.
pub const AI_EVENT_TYPES: &[&str] = &[
    "ai_model",
    "ai_cached_evidence",
    "ai_job_scheduled",
    "ai_job_started",
    "ai_job_finished",
    "ai_job_failed",
    "ai_job_deferred",
    "ai_scheduling_closed",
    "ai_pass_finished",
    "ai_trace",
    "synthesis_started",
    "synthesis_decision",
    "synthesis_finished",
    "synthesis_failed",
];

impl EventBody {
    /// The `type` tag, as the wire spells it.
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::RunStarted { .. } => "run_started",
            Self::Message { .. } => "message",
            Self::RetiredSitesRemoved { .. } => "retired_sites_removed",
            Self::ExtractionsFromOtherModels { .. } => "extractions_from_other_models",
            Self::RestoredResults { .. } => "restored_results",
            Self::NothingToCheck { .. } => "nothing_to_check",
            Self::BrowserStatus { .. } => "browser_status",
            Self::BrowserUnavailable { .. } => "browser_unavailable",
            Self::ScanStarted { .. } => "scan_started",
            Self::SiteStarted { .. } => "site_started",
            Self::SiteWaiting { .. } => "site_waiting",
            Self::SiteResult { .. } => "site_result",
            Self::TransportSummary(_) => "transport_summary",
            Self::FastMode { .. } => "fast_mode",
            Self::ScanFinished { .. } => "scan_finished",
            Self::TargetedFinished => "targeted_finished",
            Self::RunFinished { .. } => "run_finished",
            Self::Ai(body) => body
                .get("type")
                .and_then(serde_json::Value::as_str)
                .and_then(|name| AI_EVENT_TYPES.iter().find(|known| **known == name))
                .copied()
                .unwrap_or("ai"),
        }
    }
}

/// The envelope: `{ seq, job_id, at, type, ...fields }`. `seq` starts at 1
/// and rises by exactly 1; `at` is milliseconds since the run started.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScanEvent {
    pub seq: u64,
    pub job_id: String,
    pub at: u64,
    #[serde(flatten)]
    pub body: EventBody,
}

// --------------------------------------------------------------- progress

/// What a consumer counts (4.7). Both consumers count the same way, through
/// [`reduce`]: the CLI's printer here, and a TypeScript reducer generated
/// against the same fixtures.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    /// `scan_started.total + restored_results.results.length`.
    pub total: u64,
    /// `site_result` events plus restored rows.
    pub completed: u64,
    pub counts: ScanCounts,
    pub finished: Option<RunOutcomeKind>,
    pub exit_code: Option<i32>,
    /// The last `seq` seen; a gap means the run is lost (4.5 rule 2).
    pub last_seq: u64,
    pub gap: bool,
}

/// The shared reducer: pure, one event at a time.
pub fn reduce(mut state: Progress, event: &ScanEvent) -> Progress {
    if event.seq != state.last_seq + 1 {
        state.gap = true;
    }
    state.last_seq = event.seq;
    match &event.body {
        EventBody::RestoredResults { results, .. } => {
            state.total += results.len() as u64;
            state.completed += results.len() as u64;
            for result in results {
                state.counts.add(result.status);
            }
        }
        EventBody::ScanStarted { total } => state.total += total,
        EventBody::SiteResult { result } => {
            state.completed += 1;
            state.counts.add(result.status);
        }
        EventBody::RunFinished {
            outcome, exit_code, ..
        } => {
            state.finished = Some(*outcome);
            state.exit_code = Some(*exit_code);
        }
        _ => {}
    }
    state
}
