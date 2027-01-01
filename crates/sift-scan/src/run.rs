//! `run_scan`: one live scan, start to finish, reported as events
//! (`sherlock.main` + `sherlock.sherlock` + `TieredEngines`, without AI).
//!
//! The order of a run, and the rules from `TAURI_UI_PLAN.md` 4.5 it keeps:
//!
//! 1. `run_started` first, always; `run_finished` last, exactly once, on
//!    every path (validation failure, fatal error, cancel, a caught panic).
//! 2. Validation, the manifest, the database. `--fresh` without `sites`
//!    prunes retired rows against the manifest as loaded, before the NSFW
//!    filter and before `sites` (an empty name set prunes nothing).
//! 3. Resume (no `sites`, not fresh): stored rows that still stand are
//!    skipped and sent once as `restored_results`; the rest are checked.
//!    Nothing left: `nothing_to_check`, and no browser is started.
//! 4. Engines: `http` starts plain HTTP; `browser` starts the browser before
//!    `scan_started`; `auto` sends `scan_started` and then starts what the
//!    routes need. A browser that cannot start, or that dies mid-scan, is
//!    NEVER fatal (owner decision, 2026-11-22): the run says so once, as
//!    `browser_unavailable { fatal: false, fallback: "fast_mode" }`, and keeps
//!    going over plain HTTP. Every site checked that way is saved with
//!    `transport: "http"`, so the next browser run re-checks it unless it was
//!    found (`is_resumable`), and `scan_finished.fast_fallback` counts them.
//!    A site whose browser escalation fails keeps its HTTP answer, and counts.
//! 5. Every site is its own task, and `concurrency` of them are let in at a
//!    time (`crate::places`): `site_started` when a site's request goes out,
//!    `site_waiting` when it needs another one and has to queue for it. A
//!    site whose task panics is recorded as an inconclusive result; it never
//!    stops the scan. Each result is saved BEFORE its `site_result` is sent.
//! 6. `transport_summary` (auto), `scan_finished`, then the closers: every
//!    engine and the database, each attempted whatever the others did.
//!
//! Cancel: running site tasks are aborted, the engines and the database are
//! closed, and the run ends `interrupted` with exit code 130; no
//! `scan_finished` or `transport_summary` is sent.
//!
//! With `analyse`, the AI step (`crate::ai`) runs alongside: the model starts
//! loading before any engine, each saved CLAIMED row with a page is
//! scheduled for Pass 1 right after its `site_result`, and after
//! `scan_finished` the queue is closed, the pipeline awaited and synthesis
//! run, before the closers (`CLAUDE.md`, "Async lifecycle"). A cancel aborts
//! the AI task at once; queued jobs stay pending.

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::FutureExt as _;
use rusqlite::types::Value;
use sift_core::wmn::{SiteRecord, normalize_username};
use sift_store::db::{SaveResult, SiftDb};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::task::JoinSet;

use crate::ai::{
    AiFinish, AiRun, anchors_context, configured_model_key, other_models, run_ai_config,
};
use crate::auto::{
    AUTO_HTTP_TIMEOUT, CalibrationRow, Escalation, RouteReason, calibrations_from_rows,
    count_route, route_for,
};
use crate::events::{
    BrowserState, EventBody, EventError, Fallback, FastModeReason, MessageLevel, ResolvedSettings,
    RunKind, RunOutcomeKind, ScanCounts, ScanEvent, ScanMode, ScanRequest, SettingSource,
    SiteResult, SiteStatus, TransportChoice, TransportSummary, UnavailableReason,
};
use crate::fetch::{
    BrowserFailure, EngineProvider, EngineSettings, FetchFail, Fetcher, StatusSink,
};
use crate::places::{Engine, Placed, SiteStep, SiteWatch, StepSender};
use crate::plan::{ScanEnvironment, http_routed, resolve_settings, select_sites, validate_request};
use crate::probe::{
    CanaryVerdict, ProbeResponse, build_probe, canary, classify, probe_site, profile_url,
};
use crate::resume::{
    add_page_words, is_resumable, is_resumable_auto, page_words, restore, saved_rows,
};

// ------------------------------------------------------------ cancellation

/// Cancels a run. Cloneable; cancelling twice is the same as once.
#[derive(Debug, Clone)]
pub struct CancelToken(Arc<watch::Sender<bool>>);

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self(Arc::new(watch::channel(false).0))
    }

    pub fn cancel(&self) {
        self.0.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }

    pub async fn cancelled(&self) {
        let mut rx = self.0.subscribe();
        let _ = rx.wait_for(|cancelled| *cancelled).await;
    }
}

// ------------------------------------------------------------ outcome

/// How a run ended; the same facts as its `run_finished` event.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutcome {
    pub outcome: RunOutcomeKind,
    pub exit_code: i32,
    pub error: Option<EventError>,
    pub cleanup_errors: Vec<String>,
}

impl RunOutcome {
    fn completed() -> Self {
        Self {
            outcome: RunOutcomeKind::Completed,
            exit_code: 0,
            error: None,
            cleanup_errors: Vec::new(),
        }
    }

    fn interrupted() -> Self {
        Self {
            outcome: RunOutcomeKind::Interrupted,
            exit_code: 130,
            error: None,
            cleanup_errors: Vec::new(),
        }
    }

    fn failed(error: EventError, exit_code: i32) -> Self {
        Self {
            outcome: RunOutcomeKind::Failed,
            exit_code,
            error: Some(error),
            cleanup_errors: Vec::new(),
        }
    }
}

// ------------------------------------------------------------ emitter

struct Emitter<F: FnMut(ScanEvent)> {
    sink: F,
    job_id: String,
    seq: u64,
    start: Instant,
    finished: bool,
    browser_state: Option<BrowserState>,
    unavailable_sent: bool,
}

impl<F: FnMut(ScanEvent)> Emitter<F> {
    fn emit(&mut self, body: EventBody) {
        if self.finished {
            return;
        }
        if matches!(body, EventBody::RunFinished { .. }) {
            self.finished = true;
        }
        self.seq += 1;
        let event = ScanEvent {
            seq: self.seq,
            job_id: self.job_id.clone(),
            at: self.start.elapsed().as_millis() as u64,
            body,
        };
        (self.sink)(event);
    }

    /// One `sift-ai` row, numbered like every other event.
    fn ai(&mut self, event: sift_ai::AiEvent) {
        if let Ok(body) = serde_json::to_value(event) {
            self.emit(EventBody::Ai(body));
        }
    }

    fn message(
        &mut self,
        level: MessageLevel,
        code: &str,
        text: String,
        detail: Option<String>,
        hint: Option<String>,
    ) {
        self.emit(EventBody::Message {
            level,
            code: code.to_owned(),
            text,
            detail,
            hint,
        });
    }

    /// Repeated states are never sent (4.5 rule 11).
    fn browser_status(&mut self, state: BrowserState) {
        if self.browser_state == Some(state) {
            return;
        }
        self.browser_state = Some(state);
        self.emit(EventBody::BrowserStatus { state });
    }

    fn site_step(&mut self, step: SiteStep) {
        self.emit(match step {
            SiteStep::Started { site, limit } => EventBody::SiteStarted {
                site_name: site,
                limit_ms: limit.as_millis() as u64,
            },
            SiteStep::Waiting { site, reason } => EventBody::SiteWaiting {
                site_name: site,
                reason,
            },
        });
    }

    /// Once per run. `fallback` is set when the run carries on without it.
    fn browser_unavailable(
        &mut self,
        failure: &BrowserFailure,
        fatal: bool,
        fallback: Option<Fallback>,
    ) {
        if self.unavailable_sent {
            return;
        }
        self.unavailable_sent = true;
        self.emit(EventBody::BrowserUnavailable {
            reason: failure.reason,
            fatal,
            fallback,
            error: browser_error(failure),
        });
    }
}

fn browser_error(failure: &BrowserFailure) -> EventError {
    let message = if failure.reason == UnavailableReason::Crashed {
        "The stealth browser stopped during the scan"
    } else {
        "The stealth browser could not be started"
    };
    EventError::new(failure.code, message).with_detail(failure.message.clone())
}

/// The failure recorded when a started browser stops answering mid-scan.
fn crashed(response: &ProbeResponse) -> BrowserFailure {
    let detail = match &response.result {
        Err(fail) => format!("{}: {}", fail.label, fail.detail),
        Ok(_) => "no response".to_owned(),
    };
    BrowserFailure {
        reason: UnavailableReason::Crashed,
        code: "browser_crashed",
        message: format!("The browser stopped answering after a failed fetch ({detail})"),
    }
}

// ------------------------------------------------------------ engines

/// The browser, started at most once per run; a failed start is remembered
/// and returned again (`TieredEngines.browser`).
struct LazyBrowser {
    provider: Arc<dyn EngineProvider>,
    settings: EngineSettings,
    status: StatusSink,
    cell: Mutex<Option<Result<Engine, BrowserFailure>>>,
}

impl LazyBrowser {
    async fn get(&self) -> Result<Engine, BrowserFailure> {
        let mut cell = self.cell.lock().await;
        if let Some(result) = cell.as_ref() {
            return result.clone();
        }
        let result = self
            .provider
            .start_browser(&self.settings, self.status.clone())
            .await
            .map(|fetcher| Engine::new(fetcher, self.settings.concurrency));
        *cell = Some(result.clone());
        result
    }

    async fn take_started(&self) -> Option<Arc<dyn Fetcher>> {
        match self.cell.lock().await.take() {
            Some(Ok(engine)) => Some(engine.fetcher),
            _ => None,
        }
    }
}

/// Plain HTTP, started at most once per run: for the `http` transport, for
/// auto's calibrated sites, and for the fast-mode fallback.
struct LazyHttp {
    provider: Arc<dyn EngineProvider>,
    settings: EngineSettings,
    cell: Mutex<Option<Result<Engine, String>>>,
}

impl LazyHttp {
    async fn get(&self) -> Result<Engine, String> {
        let mut cell = self.cell.lock().await;
        if let Some(result) = cell.as_ref() {
            return result.clone();
        }
        let result = self
            .provider
            .start_http(&self.settings)
            .await
            .map(|fetcher| Engine::new(fetcher, self.settings.concurrency));
        *cell = Some(result.clone());
        result
    }

    async fn take_started(&self) -> Option<Arc<dyn Fetcher>> {
        match self.cell.lock().await.take() {
            Some(Ok(engine)) => Some(engine.fetcher),
            _ => None,
        }
    }
}

/// The fast-mode fallback. Once the browser has failed (to start, or by
/// dying mid-scan), every site the browser would still have checked goes
/// over plain HTTP instead. The first failure is the one reported.
struct FastFallback {
    http: Arc<LazyHttp>,
    failure: std::sync::Mutex<Option<BrowserFailure>>,
}

impl FastFallback {
    fn failure(&self) -> Option<BrowserFailure> {
        self.failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn activate(&self, failure: BrowserFailure) {
        let mut slot = self
            .failure
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(failure);
        }
    }
}

/// Everything a run opens, so every path can close all of it.
struct Resources {
    db: Option<SiftDb>,
    http: Arc<LazyHttp>,
    browser: Arc<LazyBrowser>,
}

impl Resources {
    /// Every closer attempted; their failures collected, never raised.
    async fn close(&mut self) -> Vec<String> {
        let mut errors = Vec::new();
        if let Some(engine) = self.browser.take_started().await
            && let Err(error) = engine.close().await
        {
            errors.push(format!("browser: {error}"));
        }
        if let Some(engine) = self.http.take_started().await
            && let Err(error) = engine.close().await
        {
            errors.push(format!("http engine: {error}"));
        }
        if let Some(db) = self.db.take()
            && let Err(error) = db.close()
        {
            errors.push(format!("database: {error}"));
        }
        errors
    }
}

// ------------------------------------------------------------ site tasks

/// One site, as its task needs it.
#[derive(Clone)]
struct SiteJob {
    name: String,
    record: SiteRecord,
    site_username: String,
    url_user: String,
    route: Option<RouteReason>,
    known_user: Option<String>,
}

/// What a site task hands back to the consumer.
struct SiteOutcome {
    response: ProbeResponse,
    transport: String,
    escalated: Option<Escalation>,
    escalation_failed: Option<BrowserFailure>,
    demote: bool,
    /// Checked (or kept) over HTTP only because the browser had failed.
    fell_back: bool,
}

#[derive(Clone)]
enum TaskEngines {
    /// The `http` transport: plain HTTP for every site, by choice.
    Fixed(Engine),
    /// The `browser` transport, with the fast-mode fallback.
    Browser {
        browser: Arc<LazyBrowser>,
        fallback: Arc<FastFallback>,
    },
    Tiered {
        http: Option<Engine>,
        browser: Arc<LazyBrowser>,
        fallback: Arc<FastFallback>,
    },
}

fn no_engine(message: String) -> ProbeResponse {
    ProbeResponse {
        result: Err(FetchFail::new("Unknown Error", message)),
        profile_text: None,
    }
}

async fn on_engine(
    engine: &Engine,
    watch: &SiteWatch,
    job: &SiteJob,
    timeout: Duration,
    wants_body: bool,
) -> (ProbeResponse, String) {
    let engine = watch.on(engine);
    let spec = build_probe(engine.fixed_transport(), &job.record, &job.site_username);
    let response = probe_site(
        &engine,
        &job.record,
        &job.site_username,
        &spec,
        timeout,
        wants_body,
    )
    .await;
    (response, spec.transport)
}

fn plain((response, transport): (ProbeResponse, String)) -> SiteOutcome {
    SiteOutcome {
        response,
        transport,
        escalated: None,
        escalation_failed: None,
        demote: false,
        fell_back: false,
    }
}

async fn run_site(
    job: SiteJob,
    engines: TaskEngines,
    steps: StepSender,
    timeout: Duration,
    wants_body: bool,
) -> SiteOutcome {
    let watch = SiteWatch::new(job.name.clone(), steps);
    match engines {
        TaskEngines::Fixed(engine) => {
            plain(on_engine(&engine, &watch, &job, timeout, wants_body).await)
        }
        TaskEngines::Browser { browser, fallback } => {
            via_browser(&job, &watch, &browser, &fallback, timeout, wants_body).await
        }
        TaskEngines::Tiered {
            http,
            browser,
            fallback,
        } => {
            let http = match (job.route, http) {
                (Some(RouteReason::CalibratedHttp), Some(http)) => http,
                _ => {
                    return via_browser(&job, &watch, &browser, &fallback, timeout, wants_body)
                        .await;
                }
            };
            http_first(job, &watch, http, browser, fallback, timeout, wants_body).await
        }
    }
}

/// One site in the browser, unless the browser has failed: then, and also
/// when this very fetch finds it gone, over plain HTTP.
async fn via_browser(
    job: &SiteJob,
    watch: &SiteWatch,
    browser: &LazyBrowser,
    fallback: &FastFallback,
    timeout: Duration,
    wants_body: bool,
) -> SiteOutcome {
    if fallback.failure().is_none() {
        match browser.get().await {
            Ok(engine) => {
                let (response, transport) =
                    on_engine(&engine, watch, job, timeout, wants_body).await;
                if response.result.is_ok() || !engine.fetcher.is_gone().await {
                    return plain((response, transport));
                }
                fallback.activate(crashed(&response));
            }
            Err(failure) => fallback.activate(failure),
        }
    }
    match fallback.http.get().await {
        Ok(http) => {
            let mut outcome = plain(on_engine(&http, watch, job, timeout, wants_body).await);
            outcome.fell_back = true;
            outcome
        }
        // No browser and no HTTP either: the site gets no answer, and the
        // row says which engine it was meant for.
        Err(error) => {
            let reason = fallback.failure().map(|f| f.message).unwrap_or_default();
            plain((
                no_engine(format!(
                    "BrowserUnavailable: {reason}; the HTTP engine could not start: {error}"
                )),
                "browser".to_owned(),
            ))
        }
    }
}

/// `TieredEngines._http_first`: HTTP, watched by the canary, re-asked in the
/// browser when its answer does not stand.
async fn http_first(
    job: SiteJob,
    watch: &SiteWatch,
    http: Engine,
    browser: Arc<LazyBrowser>,
    fallback: Arc<FastFallback>,
    timeout: Duration,
    wants_body: bool,
) -> SiteOutcome {
    let canary_user = job.known_user.clone().filter(|known| {
        normalize_username(known, job.record.strip_bad_char.as_deref()) != job.site_username
    });
    // The HTTP leg and its canary run on their own short clock (see
    // `AUTO_HTTP_TIMEOUT`); the browser escalation below keeps `timeout`.
    let http_timeout = timeout.min(AUTO_HTTP_TIMEOUT);
    let (real, canary_verdict) = tokio::join!(
        on_engine(&http, watch, &job, http_timeout, wants_body),
        async {
            match &canary_user {
                // It asks about another username, so it is not announced.
                Some(user) => {
                    let http = Placed::unannounced(&http);
                    Some(canary(&http, &job.record, user, http_timeout).await)
                }
                None => None,
            }
        }
    );
    let (real, real_transport) = real;
    let status = SiteStatus::from(classify(&job.record, &job.site_username, &real.result).0);
    let mut demote = false;
    let escalate = if canary_verdict == Some(CanaryVerdict::Absent) {
        demote = true;
        Some(Escalation::CanaryAbsent)
    } else if !matches!(status, SiteStatus::Claimed | SiteStatus::Available) {
        Some(Escalation::Unusable)
    } else if canary_verdict.is_some_and(|v| v != CanaryVerdict::Claimed) {
        Some(Escalation::CanaryInconclusive)
    } else {
        None
    };
    let Some(escalate) = escalate else {
        return SiteOutcome {
            response: real,
            transport: real_transport,
            escalated: None,
            escalation_failed: None,
            demote,
            fell_back: false,
        };
    };
    // The browser cannot re-ask: the site keeps its HTTP answer.
    let keep_http =
        |failure: BrowserFailure, real: ProbeResponse, real_transport: String| SiteOutcome {
            response: real,
            transport: real_transport,
            escalated: None,
            escalation_failed: Some(failure),
            demote,
            fell_back: true,
        };
    if let Some(failure) = fallback.failure() {
        return keep_http(failure, real, real_transport);
    }
    match browser.get().await {
        Err(failure) => {
            fallback.activate(failure.clone());
            keep_http(failure, real, real_transport)
        }
        Ok(engine) => {
            let (response, transport) = on_engine(&engine, watch, &job, timeout, wants_body).await;
            if response.result.is_err() && engine.fetcher.is_gone().await {
                let failure = crashed(&response);
                fallback.activate(failure.clone());
                return keep_http(failure, real, real_transport);
            }
            SiteOutcome {
                response,
                transport,
                escalated: Some(escalate),
                escalation_failed: None,
                demote,
                fell_back: false,
            }
        }
    }
}

// ------------------------------------------------------------ the run

/// Run one scan. Events go to `sink` as they happen; the returned outcome is
/// the same as the `run_finished` event, which is always the last one sent.
///
/// The future is `Send`, so a command layer can spawn it. `job_id` is the
/// envelope's `job_id`.
pub async fn run_scan<F>(
    job_id: &str,
    request: &ScanRequest,
    env: &ScanEnvironment,
    sink: F,
    cancel: CancelToken,
) -> RunOutcome
where
    F: FnMut(ScanEvent) + Send,
{
    let mut em = Emitter {
        sink,
        job_id: job_id.to_owned(),
        seq: 0,
        start: Instant::now(),
        finished: false,
        browser_state: None,
        unavailable_sent: false,
    };
    let resolved = resolve_settings(&env.stored, request.overrides.as_ref());
    let targeted = request.analyse && request.sites.as_ref().is_some_and(|s| !s.is_empty());
    em.emit(EventBody::RunStarted {
        kind: RunKind::Scan,
        username: request.username.clone(),
        person: None,
        mode: request.mode,
        analyse: request.analyse,
        targeted,
        resolved: resolved.clone(),
        anchors: request.anchors.clone(),
        ai: if request.analyse {
            run_ai_config(env.ai.settings.as_ref())
        } else {
            None
        },
    });

    let body = AssertUnwindSafe(scan_body(request, env, &resolved, &mut em, &cancel))
        .catch_unwind()
        .await;
    let outcome = body.unwrap_or_else(|panic| {
        let detail = panic
            .downcast_ref::<&str>()
            .map(|s| (*s).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "panic".to_owned());
        RunOutcome::failed(
            EventError::new("internal", "The scan stopped on an internal error")
                .with_detail(detail),
            1,
        )
    });
    em.emit(EventBody::RunFinished {
        outcome: outcome.outcome,
        exit_code: outcome.exit_code,
        error: outcome.error.clone(),
        cleanup_errors: (!outcome.cleanup_errors.is_empty())
            .then(|| outcome.cleanup_errors.clone()),
    });
    outcome
}

async fn scan_body<F: FnMut(ScanEvent) + Send>(
    request: &ScanRequest,
    env: &ScanEnvironment,
    resolved: &ResolvedSettings,
    em: &mut Emitter<F>,
    cancel: &CancelToken,
) -> RunOutcome {
    let proxy = match validate_request(request, resolved) {
        Ok(proxy) => proxy,
        Err(error) => return RunOutcome::failed(error, 2),
    };
    if let Some(error) = &env.stored_error {
        em.message(
            MessageLevel::Warning,
            "config_unreadable",
            format!("Stored settings could not be read: {error}"),
            None,
            Some(
                "This run uses built-in defaults for every setting, including the transport."
                    .to_owned(),
            ),
        );
    }
    if let Some(proxy) = &proxy {
        em.message(
            MessageLevel::Info,
            "proxy_in_use",
            format!("Using proxy {proxy}"),
            None,
            None,
        );
    }
    let manifest = match env.load_manifest() {
        Ok(manifest) => manifest,
        Err(error) => return RunOutcome::failed(error, 1),
    };
    let context = if request.analyse {
        match anchors_context(&request.anchors) {
            Ok(context) => context,
            Err(error) => return RunOutcome::failed(error, 2),
        }
    } else {
        Default::default()
    };
    let sites = request.sites.as_deref().filter(|s| !s.is_empty());
    let selection = select_sites(&manifest, resolved.nsfw.value, sites);
    if !selection.missing.is_empty() {
        em.message(
            MessageLevel::Warning,
            "sites_not_found",
            format!(
                "Requested sites were not found: {}",
                selection.missing.join(", ")
            ),
            None,
            None,
        );
    }
    if sites.is_some() && selection.selected.is_empty() {
        return RunOutcome::failed(
            EventError::new("invalid_input", "None of the requested sites are available"),
            1,
        );
    }
    let db = match SiftDb::open(&env.db_path.to_string_lossy()) {
        Ok(db) => db,
        Err(error) => {
            return RunOutcome::failed(
                EventError::new(
                    "database_unavailable",
                    "The results database could not be opened",
                )
                .with_detail(error.to_string()),
                1,
            );
        }
    };

    let engine_settings = EngineSettings {
        concurrency: resolved.concurrency.value.max(1) as usize,
        proxy,
    };
    let (status_tx, mut status_rx) = mpsc::unbounded_channel::<BrowserState>();
    let status: StatusSink = Arc::new(move |state| {
        let _ = status_tx.send(state);
    });
    let mut resources = Resources {
        db: Some(db),
        http: Arc::new(LazyHttp {
            provider: env.engines.clone(),
            settings: engine_settings.clone(),
            cell: Mutex::new(None),
        }),
        browser: Arc::new(LazyBrowser {
            provider: env.engines.clone(),
            settings: engine_settings.clone(),
            status,
            cell: Mutex::new(None),
        }),
    };
    let targeted = request.analyse && sites.is_some();
    // Before any engine: the model loads while the browser starts and the
    // scan runs (`asyncio.sleep(0)` after creating the task, in Python).
    let mut ai = None;
    if request.analyse {
        match AiRun::start(
            &env.db_path,
            &env.ai,
            request.diagnostics,
            &request.username,
            targeted,
            context,
            request.force_synthesis,
        ) {
            Ok(run) => ai = Some(run),
            Err(error) => {
                let mut outcome = RunOutcome::failed(error, 1);
                outcome.cleanup_errors = resources.close().await;
                return outcome;
            }
        }
        tokio::task::yield_now().await;
    }
    let ctx = RunCtx {
        request,
        env,
        resolved,
        selection: &selection,
        timeout: Duration::from_secs_f64(resolved.timeout.value),
        targeted,
    };
    let mut outcome = scan_inner(&ctx, em, cancel, &mut resources, &mut status_rx, &mut ai).await;

    // The ordered shutdown: queue closed, pipeline awaited, synthesis -- all
    // after `scan_finished`, all before the closers. Any other ending (a
    // cancel, a fatal error) aborts the AI task instead.
    let mut cleanup = Vec::new();
    if let Some(run) = ai.take() {
        if outcome.outcome == RunOutcomeKind::Completed {
            let hash = sift_ai::pass_one_contract_hash();
            let mut targeted_done = false;
            let (finish, errors) = {
                let mut forward = |event| em.ai(event);
                let mut on_targeted = || targeted_done = true;
                run.finish(&hash, cancel, &mut forward, &mut on_targeted)
                    .await
            };
            // `targeted_finished` comes after the pass, where synthesis would.
            if targeted_done && matches!(finish, AiFinish::Done) {
                em.emit(EventBody::TargetedFinished);
            }
            cleanup = errors;
            if matches!(finish, AiFinish::Interrupted) {
                outcome = RunOutcome::interrupted();
            }
        } else {
            let (events, errors) = run.cancel().await;
            for event in events {
                em.ai(event);
            }
            cleanup = errors;
        }
    }
    cleanup.extend(resources.close().await);
    if !cleanup.is_empty() {
        em.message(
            MessageLevel::Warning,
            "cleanup_failed",
            "Something could not be closed cleanly after the scan".to_owned(),
            Some(cleanup.join("; ")),
            None,
        );
    }
    outcome.cleanup_errors = cleanup;
    outcome
}

struct RunCtx<'a> {
    request: &'a ScanRequest,
    env: &'a ScanEnvironment,
    resolved: &'a ResolvedSettings,
    selection: &'a crate::plan::SiteSelection,
    timeout: Duration,
    /// `sites` with `analyse`: Pass 1 only, forced, no pending sweep.
    targeted: bool,
}

/// Start the browser now, forwarding its status as it starts. None: cancelled.
async fn start_browser_now<F: FnMut(ScanEvent) + Send>(
    browser: &LazyBrowser,
    em: &mut Emitter<F>,
    status_rx: &mut mpsc::UnboundedReceiver<BrowserState>,
    cancel: &CancelToken,
) -> Option<Result<Engine, BrowserFailure>> {
    let start = browser.get();
    tokio::pin!(start);
    let result = loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => return None,
            Some(state) = status_rx.recv() => em.browser_status(state),
            result = &mut start => break result,
        }
    };
    while let Ok(state) = status_rx.try_recv() {
        em.browser_status(state);
    }
    Some(result)
}

async fn scan_inner<F: FnMut(ScanEvent) + Send>(
    ctx: &RunCtx<'_>,
    em: &mut Emitter<F>,
    cancel: &CancelToken,
    resources: &mut Resources,
    status_rx: &mut mpsc::UnboundedReceiver<BrowserState>,
    ai: &mut Option<AiRun>,
) -> RunOutcome {
    let request = ctx.request;
    let username = request.username.as_str();
    let transport = ctx.resolved.transport.value;
    let fresh = request.mode == ScanMode::Fresh;
    let sites_given = request.sites.as_ref().is_some_and(|s| !s.is_empty());
    let now = ctx.env.clock();
    let Some(db) = resources.db.as_mut() else {
        return RunOutcome::failed(EventError::new("internal", "database closed early"), 1);
    };

    if transport == TransportChoice::Http {
        em.emit(EventBody::FastMode {
            reason: if ctx.resolved.transport.source == SettingSource::Request {
                FastModeReason::Requested
            } else {
                FastModeReason::Configured
            },
        });
    }

    // Read once per run. Unreadable is no calibration: every site then
    // routes to the browser, and the run says why.
    let mut calibrations: HashMap<String, CalibrationRow> = HashMap::new();
    if transport == TransportChoice::Auto {
        match db.get_calibrations() {
            Ok(rows) => calibrations = calibrations_from_rows(&rows),
            Err(error) => em.message(
                MessageLevel::Warning,
                "calibration_unreadable",
                "Stored calibrations could not be read; every site uses the browser".to_owned(),
                Some(error.to_string()),
                None,
            ),
        }
    }

    // Before anything is scanned: explains why a scan after a model change
    // gives the same AI output. Not on fresh, which redoes them anyway.
    if ai.is_some()
        && !fresh
        && let Some(settings) = ctx.env.ai.settings.as_ref()
        && let Ok(counts) = db.get_extraction_model_counts(username)
    {
        let configured = configured_model_key(settings);
        let models = other_models(counts, &configured);
        if !models.is_empty() {
            em.emit(EventBody::ExtractionsFromOtherModels {
                models,
                configured_model: configured,
            });
        }
    }

    // A full re-scan is the one moment stale rows can be dropped safely. Not
    // on `sites`, where "the manifest" is a handful of names.
    if fresh && !sites_given {
        match db.delete_retired_sites(username, &ctx.selection.known_site_names) {
            Ok(count) => em.emit(EventBody::RetiredSitesRemoved {
                count: count.max(0) as u64,
            }),
            Err(error) => em.message(
                MessageLevel::Warning,
                "generic",
                "Retired sites could not be removed".to_owned(),
                Some(error.to_string()),
                None,
            ),
        }
    }

    let mut site_data = ctx.selection.selected.clone();
    let mut stored_count = 0u64;
    if !sites_given && !fresh {
        let stored = match saved_rows(db, username) {
            Ok(rows) => rows,
            Err(error) => {
                return RunOutcome::failed(
                    EventError::new("database_unavailable", "Stored results could not be read")
                        .with_detail(error.to_string()),
                    1,
                );
            }
        };
        let http_sites = http_routed(&calibrations, &ctx.selection.all, now);
        let saved: indexmap::IndexMap<_, _> = stored
            .into_iter()
            .filter(|(site, row)| match transport {
                TransportChoice::Auto => is_resumable_auto(row, http_sites.contains(site)),
                TransportChoice::Browser => is_resumable(row, true),
                TransportChoice::Http => is_resumable(row, false),
            })
            .collect();
        site_data = ctx
            .selection
            .all
            .iter()
            .filter(|(name, _)| !saved.contains_key(*name))
            .map(|(name, record)| (name.clone(), record.clone()))
            .collect();
        let mut restored = restore(&saved, &ctx.selection.all);
        add_page_words(db, username, &mut restored);
        stored_count = restored.len() as u64;
        em.emit(EventBody::RestoredResults {
            results: restored,
            to_check: site_data.len() as u64,
        });
    }

    if site_data.is_empty() {
        em.emit(EventBody::NothingToCheck {
            stored: stored_count,
        });
        return RunOutcome::completed();
    }
    if cancel.is_cancelled() {
        return RunOutcome::interrupted();
    }

    // Engines.
    let mut stats = TransportSummary::default();
    let mut routes: HashMap<String, RouteReason> = HashMap::new();
    let fallback = Arc::new(FastFallback {
        http: resources.http.clone(),
        failure: std::sync::Mutex::new(None),
    });
    let http_failed = |error: String| {
        RunOutcome::failed(
            EventError::new("internal", "The HTTP engine could not start").with_detail(error),
            1,
        )
    };
    let engines = match transport {
        TransportChoice::Http => match resources.http.get().await {
            Ok(engine) => TaskEngines::Fixed(engine),
            Err(error) => return http_failed(error),
        },
        TransportChoice::Browser => {
            match start_browser_now(&resources.browser, em, status_rx, cancel).await {
                None => return RunOutcome::interrupted(),
                Some(Ok(_)) => {}
                Some(Err(failure)) => {
                    if let Err(error) = resources.http.get().await {
                        em.browser_unavailable(&failure, true, None);
                        return http_failed(error);
                    }
                    em.browser_unavailable(&failure, false, Some(Fallback::FastMode));
                    fallback.activate(failure);
                }
            }
            TaskEngines::Browser {
                browser: resources.browser.clone(),
                fallback: fallback.clone(),
            }
        }
        TransportChoice::Auto => TaskEngines::Tiered {
            http: None,
            browser: resources.browser.clone(),
            fallback: fallback.clone(),
        },
    };

    em.emit(EventBody::ScanStarted {
        total: site_data.len() as u64,
    });
    let scan_started = Instant::now();

    let engines = match engines {
        TaskEngines::Tiered {
            browser, fallback, ..
        } => {
            for (name, record) in &site_data {
                let reason = route_for(calibrations.get(name), record, now);
                count_route(&mut stats, reason);
                routes.insert(name.clone(), reason);
            }
            let mut http = None;
            if routes.values().any(|r| *r == RouteReason::CalibratedHttp) {
                match resources.http.get().await {
                    Ok(engine) => http = Some(engine),
                    Err(error) => return http_failed(error),
                }
            }
            if routes.values().any(|r| *r != RouteReason::CalibratedHttp) {
                match start_browser_now(&browser, em, status_rx, cancel).await {
                    None => return RunOutcome::interrupted(),
                    Some(Ok(_)) => {}
                    Some(Err(failure)) => {
                        if let Err(error) = resources.http.get().await {
                            em.browser_unavailable(&failure, true, None);
                            return http_failed(error);
                        }
                        em.browser_unavailable(&failure, false, Some(Fallback::FastMode));
                        fallback.activate(failure);
                    }
                }
            }
            TaskEngines::Tiered {
                http,
                browser,
                fallback,
            }
        }
        fixed => fixed,
    };

    // Slowest first: a convenience; history that cannot be read is no order.
    let latencies: HashMap<String, f64> = db
        .get_site_latencies(ctx.resolved.timeout.value)
        .map(|rows| {
            rows.into_iter()
                .filter_map(|(name, mean)| match name {
                    Value::Text(name) => Some((name, mean)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let mut order: Vec<(&String, &SiteRecord)> = site_data.iter().collect();
    order.sort_by(|a, b| {
        let la = latencies.get(a.0).copied().unwrap_or(0.0);
        let lb = latencies.get(b.0).copied().unwrap_or(0.0);
        lb.partial_cmp(&la).unwrap_or(std::cmp::Ordering::Equal)
    });

    // Pass 1 reads the page (`wants_profile_body=enqueue_ai is not None`).
    let wants_body = ai.is_some();
    // `force_ai_extraction=targeted_ai_scan or args.fresh`.
    let force_ai = fresh || ctx.targeted;
    let (steps_tx, mut steps_rx) = mpsc::unbounded_channel::<SiteStep>();
    let mut tasks = JoinSet::new();
    let mut jobs: HashMap<tokio::task::Id, SiteJob> = HashMap::new();
    for (name, record) in order {
        let site_username = normalize_username(username, record.strip_bad_char.as_deref());
        let job = SiteJob {
            name: name.clone(),
            record: record.clone(),
            url_user: profile_url(record, &site_username),
            site_username,
            route: routes.get(name).copied(),
            known_user: calibrations.get(name).and_then(|c| c.known_user.clone()),
        };
        let handle = tasks.spawn(run_site(
            job.clone(),
            engines.clone(),
            steps_tx.clone(),
            ctx.timeout,
            wants_body,
        ));
        jobs.insert(handle.id(), job);
    }
    drop(engines);
    drop(steps_tx);

    let mut counts = ScanCounts::default();
    let mut fast_fallback = 0u64;
    loop {
        let joined = tokio::select! {
            biased;
            () = cancel.cancelled() => {
                tasks.abort_all();
                while tasks.join_next().await.is_some() {}
                return RunOutcome::interrupted();
            }
            Some(state) = status_rx.recv() => {
                em.browser_status(state);
                continue;
            }
            Some(step) = steps_rx.recv() => {
                em.site_step(step);
                continue;
            }
            event = next_ai(ai) => {
                em.ai(event);
                continue;
            }
            joined = tasks.join_next_with_id() => joined,
        };
        let (job, outcome) = match joined {
            None => break,
            Some(Ok((id, outcome))) => match jobs.remove(&id) {
                Some(job) => (job, outcome),
                None => continue,
            },
            Some(Err(error)) => {
                let Some(job) = jobs.remove(&error.id()) else {
                    continue;
                };
                let detail = if error.is_panic() {
                    "the site check panicked".to_owned()
                } else {
                    error.to_string()
                };
                let transport = match &job.route {
                    Some(RouteReason::CalibratedHttp) => "http",
                    _ => "browser",
                };
                let outcome = plain((no_engine(detail), transport.to_owned()));
                (job, outcome)
            }
        };
        while let Ok(state) = status_rx.try_recv() {
            em.browser_status(state);
        }
        // A finished task sent its steps before it finished: a site's
        // `site_started` always comes before its `site_result`.
        while let Ok(step) = steps_rx.try_recv() {
            em.site_step(step);
        }
        if outcome.demote {
            calibrations.remove(&job.name);
            stats.demoted.push(job.name.clone());
            // The in-memory copy is already gone; a database that refused the
            // delete costs the NEXT run one more canary, not this run its scan.
            let _ = db.delete_calibration(&job.name);
        }
        if let Some(reason) = outcome.escalated {
            stats.escalated += 1;
            if reason == Escalation::Unusable {
                stats.escalated_unusable += 1;
            } else {
                stats.escalated_canary += 1;
            }
        }
        if let Some(failure) = &outcome.escalation_failed {
            stats.escalation_failed += 1;
            if stats.browser_error.is_none() {
                stats.browser_error = Some(format!("BrowserUnavailable: {}", failure.message));
            }
        }
        if outcome.fell_back {
            fast_fallback += 1;
            // Said once, before the first row it changed.
            if let Some(failure) = fallback.failure() {
                em.browser_unavailable(&failure, false, Some(Fallback::FastMode));
            }
        }
        let (result, should_run_ai) =
            save_and_describe(db, em, username, &job, &outcome, ai.is_some(), force_ai);
        counts.add(result.status);
        let schedule = result.site_id.filter(|_| should_run_ai);
        em.emit(EventBody::SiteResult { result });
        // 4.5 rule 7: a site's AI events never come before its result.
        if let (Some(site_id), Some(run)) = (schedule, ai.as_mut()) {
            run.schedule(site_id, Some(job.name.clone()));
        }
    }

    if transport == TransportChoice::Auto {
        em.emit(EventBody::TransportSummary(stats));
    }
    em.emit(EventBody::ScanFinished {
        counts,
        elapsed_ms: scan_started.elapsed().as_millis() as u64,
        fast_fallback,
    });
    RunOutcome::completed()
}

/// Judge one site's answer, save it, and describe it for `site_result`.
fn save_and_describe<F: FnMut(ScanEvent) + Send>(
    db: &mut SiftDb,
    em: &mut Emitter<F>,
    username: &str,
    job: &SiteJob,
    outcome: &SiteOutcome,
    analyse: bool,
    force_ai: bool,
) -> (SiteResult, bool) {
    let (status, confidence, context) =
        classify(&job.record, &job.site_username, &outcome.response.result);
    let (status_code, http_status, elapsed, text) = match &outcome.response.result {
        Ok(Some(response)) => (
            Value::Integer(i64::from(response.status)),
            Some(i64::from(response.status)),
            Some(response.elapsed),
            response.text.as_str(),
        ),
        // `r.status` on a missing response: "?" is what Python stores.
        _ => (Value::Text("?".to_owned()), None, None, ""),
    };
    let response_text = outcome.response.profile_text.as_deref().unwrap_or(text);
    let page = (status == sift_core::result::QueryStatus::Claimed)
        .then(|| {
            page_words(
                response_text,
                username,
                &job.name,
                Some(&job.record.url_main),
            )
        })
        .flatten();
    let should_run_ai =
        analyse && status == sift_core::result::QueryStatus::Claimed && !response_text.is_empty();
    let mut save = SaveResult::new(username, &job.name);
    save.site_url = Value::Text(job.url_user.clone());
    save.status = Value::Text(status.as_str().to_owned());
    save.status_code = status_code;
    save.query_time_ms = elapsed.map_or(Value::Null, |e| Value::Real(e.as_secs_f64()));
    save.error_context = context.clone().map_or(Value::Null, Value::Text);
    save.response_text = Value::Text(response_text.to_owned());
    save.confidence = confidence.map_or(Value::Null, |c| Value::Text(c.as_str().to_owned()));
    save.force_ai_extraction = Value::Integer(i64::from(force_ai && should_run_ai));
    save.transport = Value::Text(outcome.transport.clone());
    let site_id = match db.save_result(&save) {
        Ok(id) => Some(id),
        Err(error) => {
            em.message(
                MessageLevel::Error,
                "generic",
                format!("The result for {} could not be saved", job.name),
                Some(error.to_string()),
                None,
            );
            None
        }
    };
    let scanned_at = site_id.and_then(|id| {
        db.store()
            .execute_raw(
                "SELECT scanned_at FROM results WHERE id = ?",
                &[Value::Integer(id)],
            )
            .ok()
            .and_then(|raw| raw.rows.into_iter().next())
            .and_then(|row| match row.into_iter().next() {
                Some(Value::Text(text)) => Some(text),
                _ => None,
            })
    });
    let result = SiteResult {
        site_name: job.name.clone(),
        url_main: Some(job.record.url_main.clone()),
        url_user: Some(job.url_user.clone()),
        status: SiteStatus::from(status),
        confidence: confidence.map(Into::into),
        context,
        http_status,
        elapsed_ms: elapsed.map(|e| e.as_millis() as u64),
        transport: Some(outcome.transport.clone()),
        restored: false,
        site_id,
        scanned_at,
        page,
    };
    (result, should_run_ai)
}

/// The next AI event, or never when the run has no AI.
async fn next_ai(ai: &mut Option<AiRun>) -> sift_ai::AiEvent {
    match ai.as_mut() {
        Some(run) => run.next_event().await,
        None => std::future::pending().await,
    }
}

// ------------------------------------------------------------ build_profile

/// `build_profile`: the synthesis-only run for one stored username or person
/// (`run_synthesis_only`), with the same envelope and guarantees as a scan:
/// `run_started { kind: "profile" }` first, `run_finished` last and once.
/// A model starts only for anchors or pending pages (`sift_ai::build_profile`
/// decides). A cancel aborts at once; the stored profile is only ever
/// replaced by a finished synthesis, so a stopped build leaves it unchanged.
pub async fn run_profile<F>(
    job_id: &str,
    request: &crate::events::ProfileRequest,
    env: &ScanEnvironment,
    sink: F,
    cancel: CancelToken,
) -> RunOutcome
where
    F: FnMut(ScanEvent) + Send,
{
    let mut em = Emitter {
        sink,
        job_id: job_id.to_owned(),
        seq: 0,
        start: Instant::now(),
        finished: false,
        browser_state: None,
        unavailable_sent: false,
    };
    em.emit(EventBody::RunStarted {
        kind: RunKind::Profile,
        username: request.person.as_ref().unwrap_or(&request.username).clone(),
        person: request.person.clone(),
        mode: ScanMode::Resume,
        analyse: true,
        targeted: false,
        resolved: resolve_settings(&env.stored, None),
        anchors: request.anchors.clone(),
        ai: run_ai_config(env.ai.settings.as_ref()),
    });
    let body = AssertUnwindSafe(profile_body(request, env, &mut em, &cancel))
        .catch_unwind()
        .await;
    let outcome = body.unwrap_or_else(|_| {
        RunOutcome::failed(
            EventError::new("internal", "The profile build stopped on an internal error"),
            1,
        )
    });
    em.emit(EventBody::RunFinished {
        outcome: outcome.outcome,
        exit_code: outcome.exit_code,
        error: outcome.error.clone(),
        cleanup_errors: (!outcome.cleanup_errors.is_empty())
            .then(|| outcome.cleanup_errors.clone()),
    });
    outcome
}

fn scan_error(error: &sift_ai::events::EventError) -> EventError {
    let event = EventError::new(error.code, error.message.clone());
    match &error.detail {
        Some(detail) => event.with_detail(detail.clone()),
        None => event,
    }
}

async fn profile_body<F: FnMut(ScanEvent) + Send>(
    request: &crate::events::ProfileRequest,
    env: &ScanEnvironment,
    em: &mut Emitter<F>,
    cancel: &CancelToken,
) -> RunOutcome {
    use sift_ai::{AiEvent, ProfileTarget};

    let target = match &request.person {
        Some(person) => ProfileTarget::Person(person.clone()),
        None => ProfileTarget::Username(request.username.clone()),
    };
    if target.label().trim().is_empty() {
        return RunOutcome::failed(
            EventError::new("invalid_input", "username: a username is required"),
            2,
        );
    }
    let context = match anchors_context(&request.anchors) {
        Ok(context) => context,
        Err(error) => return RunOutcome::failed(error, 2),
    };
    let not_found = || {
        RunOutcome::failed(
            EventError::new(
                "not_found",
                match &target {
                    ProfileTarget::Username(_) => "Nothing is stored for this username.",
                    ProfileTarget::Person(_) => "This person no longer exists.",
                },
            )
            .with_detail(target.label()),
            1,
        )
    };
    // Never create a database for a build: there is nothing to build from.
    if !env.db_path.is_file() {
        return not_found();
    }
    let db = match SiftDb::open(&env.db_path.to_string_lossy()) {
        Ok(db) => db,
        Err(error) => {
            return RunOutcome::failed(
                EventError::new(
                    "database_unavailable",
                    "The results database could not be opened",
                )
                .with_detail(error.to_string()),
                1,
            );
        }
    };
    let stored = match &target {
        ProfileTarget::Username(username) => db
            .get_saved_results(username)
            .is_ok_and(|rows| !rows.is_empty()),
        ProfileTarget::Person(person) => db
            .get_person_usernames(person)
            .is_ok_and(|usernames| usernames.is_some()),
    };
    if !stored {
        let _ = db.close();
        return not_found();
    }
    let store = Arc::new(std::sync::Mutex::new(db));
    let (tx, mut events) = mpsc::unbounded_channel::<AiEvent>();
    let ai_sink: Arc<dyn sift_ai::AiEventSink> = Arc::new(move |event: AiEvent| {
        let _ = tx.send(event);
    });
    let mut options = env.ai.options.clone();
    options.diagnostics = request.diagnostics;
    let mut task = tokio::spawn(sift_ai::build_profile(
        Arc::clone(&store) as Arc<dyn sift_ai::AiStore>,
        env.ai.settings.clone(),
        sift_ai::BuildProfileRequest {
            target,
            context,
            rebuild: request.rebuild,
            analyse_pending: request.analyse_pending,
        },
        ai_sink,
        options,
    ));
    let joined = loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => break None,
            Some(event) = events.recv() => em.ai(event),
            joined = &mut task => break Some(joined),
        }
    };
    let mut outcome = match joined {
        None => {
            task.abort();
            let _ = (&mut task).await;
            // What already happened is reported; the endings an interrupted
            // run never sends are not (4.6).
            while let Ok(event) = events.try_recv() {
                if !matches!(
                    event,
                    AiEvent::SchedulingClosed { .. }
                        | AiEvent::PassFinished { .. }
                        | AiEvent::SynthesisStarted
                        | AiEvent::SynthesisDecision { .. }
                        | AiEvent::SynthesisFinished { .. }
                        | AiEvent::SynthesisFailed { .. }
                ) {
                    em.ai(event);
                }
            }
            RunOutcome::interrupted()
        }
        Some(result) => {
            while let Ok(event) = events.try_recv() {
                em.ai(event);
            }
            match result {
                Ok(Ok(_)) => RunOutcome::completed(),
                Ok(Err(error)) => RunOutcome::failed(scan_error(&error.event_error()), 1),
                Err(_) => RunOutcome::failed(
                    EventError::new("internal", "The profile build stopped on an internal error"),
                    1,
                ),
            }
        }
    };
    if let Ok(mutex) = Arc::try_unwrap(store) {
        let db = mutex
            .into_inner()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(error) = db.close() {
            outcome.cleanup_errors.push(format!("database: {error}"));
        }
    }
    outcome
}
