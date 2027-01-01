//! The Pass 1 pipeline that runs alongside a scan, Pass 2 over what is
//! stored, and the synthesis-only `build_profile` run (ports of `ai_worker`,
//! `run_ai_pipeline`, `_drain_deferred_ai_jobs`, `synthesize_username_profile`
//! and `run_synthesis_only`).
//!
//! The ordered shutdown CLAUDE.md calls load-bearing maps onto this API:
//!
//! ```text
//! Python                          Rust
//! ai_queue.shutdown()             PassOneScheduler::close        -> ai_scheduling_closed
//! await ai_pipeline_task          (await the run_pass_one_pipeline task)
//! ai_queue.join()                 implied: the pipeline returns only once the
//!                                 queue is closed AND drained  -> ai_pass_finished
//! synthesis                       run_synthesis(&session, ...)  -> synthesis_*
//! _close_ai_service_and_db        AiSession::close (both closers attempted)
//! ```
//!
//! Interrupting is aborting the pipeline task (the `_cancel_ai_pipeline_now`
//! analogue): a dropped [`ManagedLlamaServer`] stops its process tree, so
//! nothing is left resident.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rusqlite::types::Value as SqlValue;
use serde_json::Value;
use sha2::{Digest, Sha256};
use sift_core::investigation_context::InvestigationContext;
use sift_core::pass_one_runtime::{EvidenceRecord, hydrate_pass_one_key_registry};
use sift_store::config::AiSettings;
use sift_store::corrections::Corrections;
use sift_store::db::{AiExtractionJob, AiProfileEvidenceRecord, ProfileSummaryCache, SiftDb};
use sift_store::people::PeopleError;
use tokio::sync::mpsc;

use crate::cloud::CloudAccess;
use crate::events::{AiEvent, AiEventSink, DeferReason, EventError, JobOutcome, ModelState};
use crate::provider::{ProviderError, QuotaCause};
use crate::sanitize::{Hydrated, PassOneKeyRegistry};
use crate::server::{LlamaServerError, ManagedLlamaServer};
use crate::service::{AiError, AiService, fact_count, stored_extraction_json};
use crate::synthesis::{
    InvalidExtraction, ProfileSynthesis, SiteExtraction, SynthesisEvidence, UserDecisions,
    compute_synthesis_input_hash, person_input_hash,
};
use crate::validate::{Extraction, extraction_value, validate_pass_one_extraction_payload};

/// Whose profile Pass 2 builds: one username's, or a person's across every
/// username linked to them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileTarget {
    Username(String),
    Person(String),
}

impl ProfileTarget {
    /// The username, or the person's name: what the profile is filed under.
    pub fn label(&self) -> &str {
        match self {
            Self::Username(name) | Self::Person(name) => name,
        }
    }
}

/// What the AI passes read from and write to the results database.
/// Implemented for `Mutex<SiftDb>`, so a scan and the pipeline can share one
/// connection behind an `Arc`.
pub trait AiStore: Send + Sync {
    fn get_ai_extraction_job(
        &self,
        site_id: i64,
        contract_hash: &str,
    ) -> sift_store::Result<Option<AiExtractionJob>>;
    fn update_result_ai_extraction(
        &self,
        site_id: i64,
        ai_extraction: &str,
        contract_hash: &str,
        model_key: &str,
        reasoning: Option<&str>,
    ) -> sift_store::Result<()>;
    fn get_ai_profile_evidence(
        &self,
        username: &str,
    ) -> sift_store::Result<Vec<AiProfileEvidenceRecord>>;
    fn get_pending_ai_extraction_ids(
        &self,
        username: &str,
        contract_hash: &str,
    ) -> sift_store::Result<Vec<i64>>;
    /// The usernames linked to a person, in link order; None when there is no
    /// such person.
    fn get_person_usernames(&self, person: &str) -> Result<Option<Vec<String>>, PeopleError>;
    /// Pass 2's input: the claimed pages of the username, or of every
    /// username linked to the person.
    fn profile_evidence(
        &self,
        target: &ProfileTarget,
    ) -> Result<Vec<AiProfileEvidenceRecord>, PeopleError>;
    fn profile_cache(
        &self,
        target: &ProfileTarget,
    ) -> Result<Option<ProfileSummaryCache>, PeopleError>;
    fn invalidate_profile(&self, target: &ProfileTarget) -> Result<(), PeopleError>;
    fn store_profile(
        &self,
        target: &ProfileTarget,
        profile_summary: &str,
        input_hash: &str,
    ) -> Result<(), PeopleError>;
    /// What the user corrected on a username.
    fn corrections(&self, username: &str) -> sift_store::Result<Corrections>;
    /// The row's site name, for events about a job that needed no work.
    fn site_name(&self, site_id: i64) -> Option<String>;
}

impl AiStore for Mutex<SiftDb> {
    fn get_ai_extraction_job(
        &self,
        site_id: i64,
        contract_hash: &str,
    ) -> sift_store::Result<Option<AiExtractionJob>> {
        self.lock()
            .expect("not poisoned")
            .get_ai_extraction_job(site_id, contract_hash)
    }
    fn update_result_ai_extraction(
        &self,
        site_id: i64,
        ai_extraction: &str,
        contract_hash: &str,
        model_key: &str,
        reasoning: Option<&str>,
    ) -> sift_store::Result<()> {
        self.lock()
            .expect("not poisoned")
            .update_result_ai_extraction(
                site_id,
                ai_extraction,
                contract_hash,
                model_key,
                reasoning,
            )
    }
    fn get_ai_profile_evidence(
        &self,
        username: &str,
    ) -> sift_store::Result<Vec<AiProfileEvidenceRecord>> {
        self.lock()
            .expect("not poisoned")
            .get_ai_profile_evidence(username)
    }
    fn get_pending_ai_extraction_ids(
        &self,
        username: &str,
        contract_hash: &str,
    ) -> sift_store::Result<Vec<i64>> {
        self.lock()
            .expect("not poisoned")
            .get_pending_ai_extraction_ids(username, contract_hash)
    }
    fn get_person_usernames(&self, person: &str) -> Result<Option<Vec<String>>, PeopleError> {
        self.lock()
            .expect("not poisoned")
            .get_person_usernames(person)
    }
    fn profile_evidence(
        &self,
        target: &ProfileTarget,
    ) -> Result<Vec<AiProfileEvidenceRecord>, PeopleError> {
        let db = self.lock().expect("not poisoned");
        match target {
            ProfileTarget::Username(username) => Ok(db.get_ai_profile_evidence(username)?),
            ProfileTarget::Person(person) => db.get_person_profile_evidence(person),
        }
    }
    fn profile_cache(
        &self,
        target: &ProfileTarget,
    ) -> Result<Option<ProfileSummaryCache>, PeopleError> {
        let db = self.lock().expect("not poisoned");
        match target {
            ProfileTarget::Username(username) => Ok(db.get_profile_summary_cache(username)?),
            ProfileTarget::Person(person) => db.get_person_profile_cache(person),
        }
    }
    fn invalidate_profile(&self, target: &ProfileTarget) -> Result<(), PeopleError> {
        let db = self.lock().expect("not poisoned");
        match target {
            ProfileTarget::Username(username) => {
                Ok(db.invalidate_username_profile_summary(username)?)
            }
            ProfileTarget::Person(person) => db.invalidate_person_profile_summary(person),
        }
    }
    fn store_profile(
        &self,
        target: &ProfileTarget,
        profile_summary: &str,
        input_hash: &str,
    ) -> Result<(), PeopleError> {
        let db = self.lock().expect("not poisoned");
        let hash = Some(input_hash);
        match target {
            ProfileTarget::Username(username) => {
                Ok(db.update_username_profile_summary(username, profile_summary, hash)?)
            }
            ProfileTarget::Person(person) => {
                db.update_person_profile_summary(person, profile_summary, hash)
            }
        }
    }
    fn corrections(&self, username: &str) -> sift_store::Result<Corrections> {
        self.lock().expect("not poisoned").get_corrections(username)
    }
    fn site_name(&self, site_id: i64) -> Option<String> {
        let db = self.lock().ok()?;
        let result = db
            .store()
            .execute_raw(
                "SELECT site_name FROM results WHERE id = ?",
                &[SqlValue::Integer(site_id)],
            )
            .ok()?;
        match result.rows.first()?.first()? {
            SqlValue::Text(text) => Some(text.clone()),
            _ => None,
        }
    }
}

/// Reduces a stored page to the bounded text the model sees
/// (`extract_profile_content`). `Err` leaves the job pending.
pub trait ContentExtractor: Send + Sync {
    fn extract(
        &self,
        response_text: &str,
        searched_username: &str,
        site_name: &str,
        site_url: Option<&str>,
    ) -> Result<String, String>;
}

/// `sift-extract` with the backend this build has. Without the
/// `extract-html` feature an HTML page answers an error (JSON pages work).
pub struct SiftExtractor;

impl ContentExtractor for SiftExtractor {
    fn extract(
        &self,
        response_text: &str,
        searched_username: &str,
        site_name: &str,
        site_url: Option<&str>,
    ) -> Result<String, String> {
        let site = sift_extract::SiteIdentity {
            name: site_name.to_owned(),
            url: site_url.map(str::to_owned),
        };
        sift_extract::inspect_profile_content(response_text, searched_username, &site)
            .map(|diagnostics| diagnostics.content)
            .map_err(|error| match error {
                sift_extract::Error::Value(message) => message,
                sift_extract::Error::Unsupported(reason) => {
                    format!("Page text could not be extracted in this build: {reason}")
                }
            })
    }
}

/// One queued Pass 1 job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PassOneJob {
    pub site_id: i64,
    pub site_name: Option<String>,
}

/// The scan's end of the Pass 1 queue. Dropping it without [`close`] also
/// ends the pipeline, but sends no `ai_scheduling_closed`.
///
/// [`close`]: PassOneScheduler::close
pub struct PassOneScheduler {
    sender: mpsc::UnboundedSender<PassOneJob>,
    sink: Arc<dyn AiEventSink>,
    scheduled: usize,
}

/// The pipeline's end of the Pass 1 queue.
pub struct PassOneReceiver {
    receiver: mpsc::UnboundedReceiver<PassOneJob>,
}

/// A new Pass 1 queue.
pub fn pass_one_queue(sink: Arc<dyn AiEventSink>) -> (PassOneScheduler, PassOneReceiver) {
    let (sender, receiver) = mpsc::unbounded_channel();
    (
        PassOneScheduler {
            sender,
            sink,
            scheduled: 0,
        },
        PassOneReceiver { receiver },
    )
}

impl PassOneScheduler {
    /// Enqueue a site (sends `ai_job_scheduled`). Call after its
    /// `site_result`, so AI events never precede the site's result.
    pub fn schedule(&mut self, site_id: i64, site_name: Option<String>) {
        self.sink.emit(AiEvent::JobScheduled {
            site_id,
            site_name: site_name.clone(),
        });
        self.scheduled += 1;
        // A pipeline that already returned (cancelled) leaves the row pending.
        let _ = self.sender.send(PassOneJob { site_id, site_name });
    }

    pub fn scheduled(&self) -> usize {
        self.scheduled
    }

    /// `ai_queue.shutdown()`: no more jobs. Sends `ai_scheduling_closed`;
    /// the pipeline drains what is queued and returns.
    pub fn close(self) -> usize {
        self.sink.emit(AiEvent::SchedulingClosed {
            scheduled_total: self.scheduled,
        });
        self.scheduled
    }
}

/// The `ai_pass_finished` counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PassCounts {
    pub with_facts: usize,
    pub no_facts: usize,
    pub skipped: usize,
    pub failed: usize,
    pub deferred: usize,
}

/// A model session that outlives Pass 1, for Pass 2. Close it last.
pub struct AiSession {
    pub service: Option<AiService>,
    pub server: Option<ManagedLlamaServer>,
}

impl AiSession {
    /// No model at all.
    pub fn empty() -> Self {
        Self {
            service: None,
            server: None,
        }
    }

    /// `_close_ai_service_and_db`'s AI half: every closer is attempted. The
    /// server is stopped only if this process started it.
    pub async fn close(&mut self) {
        if let Some(service) = self.service.as_mut() {
            service.close();
        }
        self.service = None;
        if let Some(mut server) = self.server.take() {
            server.stop().await;
        }
    }
}

/// How the pipeline runs.
#[derive(Clone)]
pub struct PipelineOptions {
    /// Gates `ai_trace` events, as the request's `diagnostics` does.
    pub diagnostics: bool,
    pub extractor: Arc<dyn ContentExtractor>,
    /// Where a managed server's preset goes (`llama-models.ini` beside the
    /// config file).
    pub preset_path: PathBuf,
    /// Consent, key store and retry policy for a hosted provider. The
    /// default carries no consent, so a cloud configuration is refused with
    /// `ai_consent_required` until the UI supplies one.
    pub cloud: CloudAccess,
}

/// What a pipeline run leaves behind.
pub struct PipelineOutcome {
    pub session: AiSession,
    pub counts: PassCounts,
    pub model_available: bool,
}

fn model_name(settings: Option<&AiSettings>) -> String {
    settings.map_or_else(String::new, |s| s.model.clone())
}

fn server_error(error: &LlamaServerError, output: &[String]) -> EventError {
    let code = match error {
        LlamaServerError::BinaryNotFound => "ai_server_not_found",
        LlamaServerError::NoModels(_) => "ai_no_models",
        LlamaServerError::Start(_) => "ai_model_failed",
    };
    let event = EventError::new(code, error.to_string());
    if output.is_empty() {
        event
    } else {
        event.with_detail(output.join("\n"))
    }
}

/// The wire error for a failed AI call. The local path's codes are as
/// before; the `ai_consent_required`, `ai_key_*`, `ai_quota_exhausted` and
/// `ai_rate_limited` codes only ever come from a hosted provider.
pub fn ai_event_error(error: &AiError) -> EventError {
    let code = match error {
        AiError::Provider(ProviderError::Unavailable(_)) => "ai_endpoint_unreachable",
        AiError::Provider(ProviderError::ModelNotFound(_)) => "ai_no_models",
        AiError::Provider(ProviderError::KeyMissing(_)) => "ai_key_missing",
        AiError::Provider(ProviderError::KeyRejected(_)) => "ai_key_rejected",
        AiError::Provider(ProviderError::QuotaExhausted(..)) => "ai_quota_exhausted",
        AiError::Provider(ProviderError::RateLimited(_)) => "ai_rate_limited",
        AiError::ConsentRequired { .. } => "ai_consent_required",
        AiError::NotPorted(_) => "ai_not_configured",
        _ => "ai_model_failed",
    };
    EventError::new(code, error.to_string()).with_detail(error.python_name())
}

/// Start the model session: adopt or start a server, then connect. Emits
/// `ai_model` (`starting`, maybe `server_failed`, then `ready` or `failed`).
pub async fn start_session(
    settings: Option<&AiSettings>,
    sink: &Arc<dyn AiEventSink>,
    options: &PipelineOptions,
) -> Result<AiSession, AiError> {
    let model = model_name(settings);
    sink.emit(AiEvent::Model {
        state: ModelState::Starting,
        model: model.clone(),
        error: None,
    });
    let Some(settings) = settings else {
        let error = AiError::NotPorted("No AI model is configured. Run model setup first.".into());
        sink.emit(AiEvent::Model {
            state: ModelState::Failed,
            model,
            error: Some(EventError::new("ai_not_configured", error.to_string())),
        });
        return Err(error);
    };
    let mut server = None;
    if !crate::cloud::is_cloud(settings) {
        let mut managed = ManagedLlamaServer::new(settings.clone(), options.preset_path.clone());
        if let Err(error) = managed.ensure_running().await {
            // Not final: the endpoint may still answer (rule 9).
            sink.emit(AiEvent::Model {
                state: ModelState::ServerFailed,
                model: model.clone(),
                error: Some(server_error(&error, &managed.last_output())),
            });
        }
        server = Some(managed);
    }
    match AiService::create_with_access(
        settings.clone(),
        Arc::clone(sink),
        options.diagnostics,
        &options.cloud,
    )
    .await
    {
        Ok(service) => {
            sink.emit(AiEvent::Model {
                state: ModelState::Ready,
                model,
                error: None,
            });
            Ok(AiSession {
                service: Some(service),
                server,
            })
        }
        Err(error) => {
            sink.emit(AiEvent::Model {
                state: ModelState::Failed,
                model,
                error: Some(ai_event_error(&error)),
            });
            if let Some(mut server) = server {
                server.stop().await;
            }
            Err(error)
        }
    }
}

/// `run_ai_pipeline`: start the model (before the browser, so it loads in
/// parallel with the scan), then own Pass 1 until the queue is closed and
/// drained, then send `ai_pass_finished`. If the model cannot start, every
/// job ends `ai_job_deferred` and the rows stay pending.
pub async fn run_pass_one_pipeline(
    receiver: PassOneReceiver,
    store: Arc<dyn AiStore>,
    settings: Option<AiSettings>,
    sink: Arc<dyn AiEventSink>,
    options: PipelineOptions,
) -> PipelineOutcome {
    let mut receiver = receiver;
    let session = match start_session(settings.as_ref(), &sink, &options).await {
        Ok(session) => session,
        Err(_) => {
            let deferred = drain_deferred(&mut receiver, store.as_ref(), &sink).await;
            let counts = PassCounts {
                deferred,
                ..PassCounts::default()
            };
            emit_pass_finished(&sink, counts, false);
            return PipelineOutcome {
                session: AiSession::empty(),
                counts,
                model_available: false,
            };
        }
    };
    let service = session
        .service
        .as_ref()
        .expect("a started session has a service");
    let counts = pass_one_worker(&mut receiver, store, service, &sink, &options).await;
    emit_pass_finished(&sink, counts, true);
    PipelineOutcome {
        session,
        counts,
        model_available: true,
    }
}

fn emit_pass_finished(sink: &Arc<dyn AiEventSink>, counts: PassCounts, model_available: bool) {
    sink.emit(AiEvent::PassFinished {
        with_facts: counts.with_facts,
        no_facts: counts.no_facts,
        skipped: counts.skipped,
        failed: counts.failed,
        deferred: counts.deferred,
        model_available,
        metrics: None,
    });
}

/// `_drain_deferred_ai_jobs`.
async fn drain_deferred(
    receiver: &mut PassOneReceiver,
    store: &dyn AiStore,
    sink: &Arc<dyn AiEventSink>,
) -> usize {
    let mut deferred = 0;
    while let Some(job) = receiver.receiver.recv().await {
        deferred += 1;
        sink.emit(AiEvent::JobDeferred {
            site_id: job.site_id,
            site_name: job.site_name.or_else(|| store.site_name(job.site_id)),
            reason: DeferReason::ModelUnavailable,
            cause: None,
        });
    }
    deferred
}

fn evidence_records(records: &[AiProfileEvidenceRecord]) -> Vec<EvidenceRecord> {
    records
        .iter()
        .map(|record| EvidenceRecord {
            site_id: record.site_id,
            ai_extraction: record.ai_extraction.clone(),
            ai_extraction_contract_hash: record.ai_extraction_contract_hash.clone(),
        })
        .collect()
}

/// `ai_worker`: one job at a time until the queue is closed and empty. One
/// failing site never stops the worker; its row stays pending.
async fn pass_one_worker(
    receiver: &mut PassOneReceiver,
    store: Arc<dyn AiStore>,
    service: &AiService,
    sink: &Arc<dyn AiEventSink>,
    options: &PipelineOptions,
) -> PassCounts {
    let contract_hash = service.pass_one_contract_hash();
    let mut registry = PassOneKeyRegistry::new();
    let mut hydrated = Hydrated::new();
    let mut counts = PassCounts::default();
    // Set by the first `quota_exhausted`: nothing sent before the allowance
    // resets would be answered, so every later job is deferred unsent.
    let mut quota_exhausted: Option<QuotaCause> = None;

    while let Some(queued) = receiver.receiver.recv().await {
        let site_id = queued.site_id;
        if let Some(cause) = quota_exhausted {
            counts.deferred += 1;
            sink.emit(AiEvent::JobDeferred {
                site_id,
                site_name: queued.site_name.or_else(|| store.site_name(site_id)),
                reason: DeferReason::QuotaExhausted,
                cause: Some(cause),
            });
            continue;
        }
        let job = match store.get_ai_extraction_job(site_id, &contract_hash) {
            Ok(Some(job)) => job,
            Ok(None) => {
                counts.skipped += 1;
                sink.emit(AiEvent::JobFinished {
                    site_id,
                    site_name: queued.site_name.or_else(|| store.site_name(site_id)),
                    outcome: JobOutcome::Skipped,
                    fact_count: 0,
                    elapsed_ms: 0,
                    model: None,
                    facts: None,
                    username: None,
                });
                continue;
            }
            Err(error) => {
                counts.failed += 1;
                sink.emit(AiEvent::JobFailed {
                    site_id,
                    site_name: queued
                        .site_name
                        .unwrap_or_else(|| format!("site id {site_id}")),
                    error: EventError::new(
                        "database_unavailable",
                        "The database could not be read.",
                    )
                    .with_detail(error.to_string()),
                });
                continue;
            }
        };
        let started = Instant::now();
        sink.emit(AiEvent::JobStarted {
            site_id,
            site_name: job.site_name.clone(),
            username: Some(job.username.clone()),
        });
        match run_job(
            &job,
            &store,
            service,
            &contract_hash,
            &mut registry,
            &mut hydrated,
            options,
        )
        .await
        {
            Ok(extraction) => {
                let facts = fact_count(&extraction);
                if facts == 0 {
                    counts.no_facts += 1;
                } else {
                    counts.with_facts += 1;
                }
                sink.emit(AiEvent::JobFinished {
                    site_id,
                    site_name: Some(job.site_name.clone()),
                    outcome: if facts == 0 {
                        JobOutcome::NoFacts
                    } else {
                        JobOutcome::WithFacts
                    },
                    fact_count: facts,
                    elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
                    model: Some(service.model_key()),
                    facts: Some(extraction_value(&extraction)),
                    username: Some(job.username.clone()),
                });
            }
            Err(JobError::QuotaExhausted(cause)) => {
                quota_exhausted = Some(cause);
                counts.deferred += 1;
                sink.emit(AiEvent::JobDeferred {
                    site_id,
                    site_name: Some(job.site_name.clone()),
                    reason: DeferReason::QuotaExhausted,
                    cause: Some(cause),
                });
            }
            Err(JobError::Failed(error)) => {
                counts.failed += 1;
                sink.emit(AiEvent::JobFailed {
                    site_id,
                    site_name: job.site_name.clone(),
                    error,
                });
            }
        }
    }
    counts
}

/// How one started job can end badly.
enum JobError {
    /// `ai_job_failed`: the row stays pending.
    Failed(EventError),
    /// `ai_job_deferred` (`quota_exhausted`), and so is everything after it.
    QuotaExhausted(QuotaCause),
}

impl From<EventError> for JobError {
    fn from(error: EventError) -> Self {
        Self::Failed(error)
    }
}

/// One job's work after it started: the facts stored, or the error.
async fn run_job(
    job: &AiExtractionJob,
    store: &Arc<dyn AiStore>,
    service: &AiService,
    contract_hash: &str,
    registry: &mut PassOneKeyRegistry,
    hydrated: &mut Hydrated,
    options: &PipelineOptions,
) -> Result<Extraction, JobError> {
    let db_error = |error: sift_store::StoreError| {
        EventError::new("database_unavailable", "The database could not be written.")
            .with_detail(error.to_string())
    };
    if !hydrated.contains(&job.username) {
        let records = store
            .get_ai_profile_evidence(&job.username)
            .map_err(db_error)?;
        hydrate_pass_one_key_registry(
            registry,
            &evidence_records(&records),
            &job.username,
            contract_hash,
            &[],
            validate_pass_one_extraction_payload,
        );
        hydrated.insert(job.username.clone());
    }

    let extractor = Arc::clone(&options.extractor);
    let (text, username, site_name, site_url) = (
        job.response_text.clone(),
        job.username.clone(),
        job.site_name.clone(),
        job.site_url.clone(),
    );
    let content = tokio::task::spawn_blocking(move || {
        extractor.extract(&text, &username, &site_name, site_url.as_deref())
    })
    .await
    .map_err(|error| {
        EventError::new("internal", "Page text extraction crashed.").with_detail(error.to_string())
    })?
    .map_err(|error| {
        EventError::new("internal", "The stored page could not be read.").with_detail(error)
    })?;

    if content.is_empty() {
        store
            .update_result_ai_extraction(
                job.site_id,
                "{}",
                contract_hash,
                &service.model_key(),
                None,
            )
            .map_err(db_error)?;
        return Ok(Extraction::default());
    }

    let response = service
        .extract_profile(
            &job.username,
            &job.site_name,
            Some(job.site_id),
            &content,
            &registry.names(&job.username),
        )
        .await
        .map_err(|error| match error {
            AiError::Provider(ProviderError::QuotaExhausted(_, cause)) => {
                JobError::QuotaExhausted(cause)
            }
            error => JobError::Failed(ai_event_error(&error)),
        })?;
    store
        .update_result_ai_extraction(
            job.site_id,
            &stored_extraction_json(&response.extraction),
            contract_hash,
            &service.model_key(),
            response.stored_reasoning(),
        )
        .map_err(db_error)?;
    registry.add(&job.username, response.extraction.keys());
    Ok(response.extraction)
}

/// `SynthesisRunResult`.
#[derive(Debug, Clone, PartialEq)]
pub struct SynthesisRunResult {
    pub profile: ProfileSynthesis,
    pub cache_hit: bool,
}

/// `synthesize_username_profile` and `synthesize_person_profile`: read every
/// stored extraction, hash the inputs, answer from the cache when it matches
/// (unless `force`), else synthesise and store. One body for both, so the
/// cache rules cannot drift between them.
pub async fn synthesize_profile(
    store: &dyn AiStore,
    service: &AiService,
    target: &ProfileTarget,
    context: &InvestigationContext,
    force: bool,
) -> Result<SynthesisRunResult, SynthesisError> {
    let label = target.label();
    let linked = match target {
        ProfileTarget::Username(_) => None,
        ProfileTarget::Person(person) => Some(
            store
                .get_person_usernames(person)?
                .ok_or_else(|| PeopleError::NoSuchPerson(person.clone()))?,
        ),
    };
    let records = store.profile_evidence(target)?;
    let contract_hash = service.pass_one_contract_hash();
    let mut evidence = SynthesisEvidence::default();
    for record in records {
        let Some(raw) = record
            .ai_extraction
            .as_deref()
            .filter(|_| record.ai_extraction_contract_hash.as_deref() == Some(&contract_hash))
        else {
            evidence.pending_site_ids.push(record.site_id);
            continue;
        };
        let validated = serde_json::from_str::<Value>(raw)
            .map_err(|error| error.to_string())
            .and_then(|parsed| {
                validate_pass_one_extraction_payload(&parsed).map_err(|error| error.to_string())
            });
        match validated {
            Ok(extraction) => {
                let Value::Object(extraction) = extraction_value(&extraction) else {
                    unreachable!("an extraction is an object")
                };
                evidence.extractions.push(SiteExtraction {
                    site_id: record.site_id,
                    site_name: record.site_name,
                    site_url: record.site_url,
                    scanned_at: record.scanned_at,
                    extraction,
                    username: record.username,
                });
            }
            Err(error) => evidence.invalid_extractions.push(InvalidExtraction {
                site_id: record.site_id,
                site_name: record.site_name,
                payload_hash: hex::encode(Sha256::digest(raw.as_bytes())),
                error,
            }),
        }
    }
    evidence.pending_site_ids.sort_unstable();

    let mut input_hash = compute_synthesis_input_hash(
        label,
        &service.model_key(),
        context,
        &evidence,
        &service.synthesis_prompt_fingerprints(),
    );
    if let Some(usernames) = &linked {
        input_hash = person_input_hash(label, usernames, &input_hash);
    }

    let cached = store.profile_cache(target)?;
    let previous = cached
        .as_ref()
        .and_then(|cached| cached.profile_summary.as_deref())
        .and_then(ProfileSynthesis::from_stored_json);
    // Without anchors nothing is judged, so there is nothing to learn: the
    // corrections are laid over the finished profile like over any other.
    let mut decided = UserDecisions::default();
    if context.has_anchors() {
        let owners = linked.clone().unwrap_or_else(|| vec![label.to_owned()]);
        for owner in &owners {
            decided.add(
                owner,
                &store.corrections(owner)?,
                linked.is_some(),
                &evidence,
            );
        }
        if let Some(previous) = &previous {
            decided.remember(previous, context);
        }
        input_hash = decided.input_hash(input_hash);
    }

    if !force
        && let Some(profile) = previous
        && cached.and_then(|cached| cached.input_hash).as_ref() == Some(&input_hash)
        && profile.input_hash == input_hash
        && !profile
            .source_decisions
            .iter()
            .any(|d| d.disposition == "failed")
    {
        return Ok(SynthesisRunResult {
            profile,
            cache_hit: true,
        });
    }
    if force {
        store.invalidate_profile(target)?;
    }
    let mut profile = service
        .synthesize(label, context, &evidence, &decided, &input_hash)
        .await?;
    if linked.is_some() {
        profile.person = Some(label.to_owned());
        profile.usernames = linked;
    }
    store.store_profile(target, &profile.to_stored_json(), &input_hash)?;
    Ok(SynthesisRunResult {
        profile,
        cache_hit: false,
    })
}

/// Why a synthesis failed.
#[derive(Debug, thiserror::Error)]
pub enum SynthesisError {
    #[error(transparent)]
    Store(#[from] sift_store::StoreError),
    #[error("no person called {0:?}")]
    NoSuchPerson(String),
    #[error(transparent)]
    Ai(#[from] AiError),
}

impl From<PeopleError> for SynthesisError {
    fn from(error: PeopleError) -> Self {
        match error {
            PeopleError::Store(error) => Self::Store(error),
            PeopleError::NoSuchPerson(name) => Self::NoSuchPerson(name),
            // Only a write to the people tables answers the others.
            other => Self::Store(sift_store::StoreError::Programming(other.to_string())),
        }
    }
}

impl SynthesisError {
    pub fn event_error(&self) -> EventError {
        match self {
            Self::Store(error) => {
                EventError::new("database_unavailable", "The database could not be read.")
                    .with_detail(error.to_string())
            }
            Self::NoSuchPerson(name) => {
                EventError::new("not_found", "This person no longer exists.")
                    .with_detail(name.clone())
            }
            Self::Ai(error) => ai_event_error(error),
        }
    }
}

/// Pass 2 with its events: `synthesis_started`, then `synthesis_finished`
/// or `synthesis_failed`. A failure is returned too, never raised past the
/// caller's other usernames.
pub async fn run_synthesis(
    store: &dyn AiStore,
    service: &AiService,
    target: &ProfileTarget,
    context: &InvestigationContext,
    force: bool,
    sink: &Arc<dyn AiEventSink>,
) -> Result<SynthesisRunResult, SynthesisError> {
    sink.emit(AiEvent::SynthesisStarted);
    let result = synthesize_profile(store, service, target, context, force).await;
    match &result {
        Ok(run) => sink.emit(AiEvent::SynthesisFinished {
            cache_hit: run.cache_hit,
            profile: run.profile.to_value(),
        }),
        Err(error) => sink.emit(AiEvent::SynthesisFailed {
            error: error.event_error(),
        }),
    }
    result
}

/// Stored pages not read yet, across every linked username for a person.
fn pending_page_ids(
    store: &dyn AiStore,
    target: &ProfileTarget,
    contract_hash: &str,
) -> Result<Vec<i64>, SynthesisError> {
    let usernames = match target {
        ProfileTarget::Username(username) => vec![username.clone()],
        ProfileTarget::Person(person) => store.get_person_usernames(person)?.unwrap_or_default(),
    };
    let mut pending = Vec::new();
    for username in &usernames {
        pending.extend(store.get_pending_ai_extraction_ids(username, contract_hash)?);
    }
    Ok(pending)
}

/// `build_profile`'s inputs (TAURI_UI_PLAN 4.3).
pub struct BuildProfileRequest {
    pub target: ProfileTarget,
    pub context: InvestigationContext,
    /// `true` = Rebuild (`force`): bypass and overwrite the stored profile.
    pub rebuild: bool,
    /// Read stored pages still waiting before synthesising.
    pub analyse_pending: bool,
}

/// `run_synthesis_only` for one username or person, without the run envelope
/// (`run_started` / `run_finished` belong to the caller). A model starts only
/// for anchors or pending pages; an unanchored build whose model will not
/// start merges what is stored. An anchored one fails (`Err`).
pub async fn build_profile(
    store: Arc<dyn AiStore>,
    settings: Option<AiSettings>,
    request: BuildProfileRequest,
    sink: Arc<dyn AiEventSink>,
    options: PipelineOptions,
) -> Result<SynthesisRunResult, SynthesisError> {
    let contract_hash = crate::contract::pass_one_contract_hash();
    let anchored = request.context.has_anchors();
    let mut pending = if request.analyse_pending {
        pending_page_ids(store.as_ref(), &request.target, &contract_hash)?
    } else {
        Vec::new()
    };
    let needs_model = anchored || !pending.is_empty();
    let mut session = AiSession::empty();
    if needs_model {
        match start_session(settings.as_ref(), &sink, &options).await {
            Ok(started) => session = started,
            Err(error) if anchored => return Err(error.into()),
            Err(_) => pending.clear(),
        }
    }
    if session.service.is_none() {
        // As Python's bare `AIService()`: no settings, so `model_key` is
        // "unconfigured" -- which only an anchored hash would read, and an
        // anchored build never gets here without a model.
        session.service = Some(AiService::without_model(
            None,
            Arc::clone(&sink),
            options.diagnostics,
        ));
    }

    let result = async {
        let service = session.service.as_ref().expect("set above");
        if !pending.is_empty() {
            let (mut scheduler, mut receiver) = pass_one_queue(Arc::clone(&sink));
            for site_id in &pending {
                scheduler.schedule(*site_id, store.site_name(*site_id));
            }
            scheduler.close();
            let counts =
                pass_one_worker(&mut receiver, Arc::clone(&store), service, &sink, &options).await;
            emit_pass_finished(&sink, counts, true);
        }
        run_synthesis(
            store.as_ref(),
            service,
            &request.target,
            &request.context,
            request.rebuild,
            &sink,
        )
        .await
    }
    .await;
    session.close().await;
    result
}
