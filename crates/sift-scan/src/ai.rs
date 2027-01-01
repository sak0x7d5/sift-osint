//! The AI step of a scan (`analyse: true`): Pass 1 alongside the scan, then
//! the ordered shutdown and Pass 2 (`sherlock.main`'s `--ai` half).
//!
//! ```text
//! Python                              here
//! run_ai_pipeline task (before the    AiRun::start: model loading begins
//!   browser starts)                     before any engine does
//! enqueue_ai(site_id) after the save  AiRun::schedule, after `site_result`
//! pending sweep (not targeted)        AiRun::finish: stored pending rows
//! ai_queue.shutdown()                 PassOneScheduler::close -> ai_scheduling_closed
//! await ai_pipeline_task + join()     the pipeline task (drained) -> ai_pass_finished
//! synthesize_profiles                 run_synthesis -> synthesis_* (targeted: targeted_finished)
//! _close_ai_service_and_db            AiSession::close, then the scan's closers
//! _cancel_ai_pipeline_now             AiRun::cancel: the task is aborted at once
//! ```
//!
//! The pipeline has its own connection to the results database (WAL, a
//! 5-second busy timeout): the scan keeps its own for saving rows, and the
//! two never wait on each other for more than one statement. AI events go
//! through a channel and are numbered by the scan's emitter, so `seq` keeps
//! no gaps whichever task produced them.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use sift_ai::events::AiEvent;
use sift_ai::pipeline::{
    AiStore, PassOneScheduler, PipelineOptions, PipelineOutcome, ProfileTarget, SiftExtractor,
    pass_one_queue, run_pass_one_pipeline, run_synthesis,
};
use sift_ai::{AiEventSink, CloudAccess};
use sift_core::investigation_context::{
    InvestigationContext, build_investigation_context, parse_inline_anchor,
};
use sift_store::config::AiSettings;
use sift_store::db::SiftDb;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::events::{Anchor, EventError, ModelCount, RunAiConfig};
use crate::run::CancelToken;

/// What an `analyse` run needs from outside the request.
#[derive(Clone)]
pub struct AiEnvironment {
    /// `load_ai_settings` (with `LLAMA_SERVER_BASE_URL` for llama-server
    /// only); None = no model configured.
    pub settings: Option<AiSettings>,
    /// The extractor, the managed server's preset path, and the hosted
    /// provider access (consent, key store). `diagnostics` is set per run
    /// from the request.
    pub options: PipelineOptions,
}

impl AiEnvironment {
    /// The process's own: the stored `[ai]` section, the real extractor, the
    /// preset beside the config file, and NO cloud consent (a hosted model is
    /// refused with `ai_consent_required` until a caller supplies one).
    pub fn from_environment(environment: &dyn sift_store::legacy::Environment) -> Self {
        let config = sift_store::paths::ai_config_path(environment);
        Self {
            settings: sift_store::config::load_ai_settings(None, environment).ok(),
            options: default_options(preset_beside(&config)),
        }
    }

    /// No model at all (tests, and builds without a config).
    pub fn none() -> Self {
        Self {
            settings: None,
            options: default_options(std::env::temp_dir().join("llama-models.ini")),
        }
    }
}

fn preset_beside(config: &std::path::Path) -> PathBuf {
    config.parent().map_or_else(
        || PathBuf::from("llama-models.ini"),
        |dir| dir.join("llama-models.ini"),
    )
}

fn default_options(preset_path: PathBuf) -> PipelineOptions {
    PipelineOptions {
        diagnostics: false,
        extractor: Arc::new(SiftExtractor),
        preset_path,
        cloud: CloudAccess::default(),
    }
}

/// `run_started.ai`.
pub fn run_ai_config(settings: Option<&AiSettings>) -> Option<RunAiConfig> {
    settings.map(|s| RunAiConfig {
        provider: s.provider.clone(),
        model: s.model.clone(),
        base_url: s.base_url.clone(),
        temperature: s.temperature,
        context_length: s.context_length,
    })
}

/// The request's anchors as the investigation context Pass 2 reads. A field
/// may carry a trust prefix (`strong:email`), as the CLI's `--anchor` does;
/// without one an anchor is `context`.
pub fn anchors_context(anchors: &[Anchor]) -> Result<InvestigationContext, EventError> {
    let parsed = anchors
        .iter()
        .map(|anchor| {
            parse_inline_anchor(&format!("{}={}", anchor.field, anchor.value))
                .map_err(|error| EventError::new("invalid_input", format!("anchors: {error}")))
        })
        .collect::<Result<Vec<_>, _>>()?;
    build_investigation_context(&parsed)
        .map_err(|error| EventError::new("invalid_input", format!("anchors: {error}")))
}

/// The model key stored extractions are compared against: the bare model
/// locally, `provider:model` for a hosted one (`ai_extraction_model`).
pub fn configured_model_key(settings: &AiSettings) -> String {
    if sift_ai::cloud::is_cloud(settings) {
        sift_ai::cloud::cloud_model_key(settings)
    } else {
        settings.model.clone()
    }
}

/// `ai_extractions_from_other_models`' filter: only the models that are not
/// the configured one; empty = say nothing.
pub fn other_models(counts: Vec<(Option<String>, i64)>, configured: &str) -> Vec<ModelCount> {
    let mut models: Vec<ModelCount> = counts
        .into_iter()
        .filter(|(model, _)| model.as_deref() != Some(configured))
        .map(|(model, count)| ModelCount { model, count })
        .collect();
    models.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.model.cmp(&b.model)));
    models
}

/// The sink the pipeline emits into: a channel the scan drains.
struct ChannelSink(mpsc::UnboundedSender<AiEvent>);

impl AiEventSink for ChannelSink {
    fn emit(&self, event: AiEvent) {
        let _ = self.0.send(event);
    }
}

/// How the AI half of a run ended.
pub(crate) enum AiFinish {
    Done,
    Interrupted,
}

/// One run's AI half.
pub(crate) struct AiRun {
    scheduler: Option<PassOneScheduler>,
    task: Option<JoinHandle<PipelineOutcome>>,
    events: mpsc::UnboundedReceiver<AiEvent>,
    sink: Arc<dyn AiEventSink>,
    store: Arc<Mutex<SiftDb>>,
    scheduled: HashSet<i64>,
    username: String,
    targeted: bool,
    context: InvestigationContext,
    force_synthesis: bool,
}

impl AiRun {
    /// Open the pipeline's connection and start the model loading.
    pub(crate) fn start(
        db_path: &std::path::Path,
        ai: &AiEnvironment,
        diagnostics: bool,
        username: &str,
        targeted: bool,
        context: InvestigationContext,
        force_synthesis: bool,
    ) -> Result<Self, EventError> {
        let db = SiftDb::open(&db_path.to_string_lossy()).map_err(|error| {
            EventError::new(
                "database_unavailable",
                "The results database could not be opened",
            )
            .with_detail(error.to_string())
        })?;
        let store = Arc::new(Mutex::new(db));
        let (tx, events) = mpsc::unbounded_channel();
        let sink: Arc<dyn AiEventSink> = Arc::new(ChannelSink(tx));
        let (scheduler, receiver) = pass_one_queue(Arc::clone(&sink));
        let mut options = ai.options.clone();
        options.diagnostics = diagnostics;
        let task = tokio::spawn(run_pass_one_pipeline(
            receiver,
            Arc::clone(&store) as Arc<dyn AiStore>,
            ai.settings.clone(),
            Arc::clone(&sink),
            options,
        ));
        Ok(Self {
            scheduler: Some(scheduler),
            task: Some(task),
            events,
            sink,
            store,
            scheduled: HashSet::new(),
            username: username.to_owned(),
            targeted,
            context,
            force_synthesis,
        })
    }

    /// `enqueue_ai_result`: once per row per run.
    pub(crate) fn schedule(&mut self, site_id: i64, site_name: Option<String>) {
        if !self.scheduled.insert(site_id) {
            return;
        }
        if let Some(scheduler) = self.scheduler.as_mut() {
            scheduler.schedule(site_id, site_name);
        }
    }

    /// The next AI event, waiting for one. Never resolves once the pipeline
    /// and every sink are gone, so it can sit in a `select!` for the whole
    /// scan.
    pub(crate) async fn next_event(&mut self) -> AiEvent {
        match self.events.recv().await {
            Some(event) => event,
            None => std::future::pending().await,
        }
    }

    /// Every AI event already sent, without waiting.
    pub(crate) fn ready_events(&mut self) -> Vec<AiEvent> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            out.push(event);
        }
        out
    }

    /// `_cancel_ai_pipeline_now`: the task is aborted (a managed server it
    /// started is stopped as it drops), queued jobs are dropped and stay
    /// pending, and the pipeline's connection is closed. Events already
    /// produced are returned, minus the endings an interrupted run never
    /// sends (4.6).
    pub(crate) async fn cancel(mut self) -> (Vec<AiEvent>, Vec<String>) {
        if let Some(task) = self.task.take() {
            task.abort();
            let _ = task.await;
        }
        // Only after the abort: dropping the scheduler first would let the
        // pipeline drain and report a finished pass.
        drop(self.scheduler.take());
        let events = self
            .ready_events()
            .into_iter()
            .filter(|event| {
                !matches!(
                    event,
                    AiEvent::SchedulingClosed { .. }
                        | AiEvent::PassFinished { .. }
                        | AiEvent::SynthesisStarted
                        | AiEvent::SynthesisDecision { .. }
                        | AiEvent::SynthesisFinished { .. }
                        | AiEvent::SynthesisFailed { .. }
                )
            })
            .collect();
        (events, self.close_db())
    }

    fn close_db(self) -> Vec<String> {
        let mut errors = Vec::new();
        drop(self.sink);
        // Still shared (an aborted task not yet dropped): it closes when the
        // last holder lets go.
        if let Ok(mutex) = Arc::try_unwrap(self.store) {
            let db = mutex
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Err(error) = db.close() {
                errors.push(format!("ai database: {error}"));
            }
        }
        errors
    }

    /// The ordered shutdown, after `scan_finished`: sweep the stored pending
    /// rows (not targeted), close the queue, await the pipeline, then Pass 2
    /// (or `targeted_finished`), then close the session and the pipeline's
    /// connection. `emit` receives every AI event in order; `on_targeted`
    /// is called once where `targeted_finished` belongs.
    pub(crate) async fn finish(
        mut self,
        contract_hash: &str,
        cancel: &CancelToken,
        emit: &mut (dyn FnMut(AiEvent) + Send),
        on_targeted: &mut (dyn FnMut() + Send),
    ) -> (AiFinish, Vec<String>) {
        if !self.targeted {
            let pending: Vec<i64> = match self.store.lock() {
                Ok(db) => db
                    .get_pending_ai_extraction_ids(&self.username, contract_hash)
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            {
                for site_id in pending {
                    let name = self.store.site_name(site_id);
                    self.schedule(site_id, name);
                }
            }
        }
        if let Some(scheduler) = self.scheduler.take() {
            scheduler.close();
        }
        let Some(mut task) = self.task.take() else {
            return (AiFinish::Done, self.close_db());
        };
        let outcome = loop {
            let events = &mut self.events;
            tokio::select! {
                biased;
                () = cancel.cancelled() => break None,
                event = events.recv() => {
                    if let Some(event) = event {
                        emit(event);
                    }
                }
                joined = &mut task => break Some(joined),
            }
        };
        let Some(outcome) = outcome else {
            self.task = Some(task);
            return self.interrupted(emit).await;
        };
        for event in self.ready_events() {
            emit(event);
        }
        let mut session = match outcome {
            Ok(outcome) => outcome.session,
            // The pipeline panicked: its jobs stay pending; nothing to close.
            Err(_) => sift_ai::AiSession::empty(),
        };

        let mut cancelled = false;
        if let Some(service) = session.service.as_ref() {
            if self.targeted {
                on_targeted();
            } else {
                let store = Arc::clone(&self.store);
                let target = ProfileTarget::Username(self.username.clone());
                let synthesis = run_synthesis(
                    store.as_ref(),
                    service,
                    &target,
                    &self.context,
                    self.force_synthesis,
                    &self.sink,
                );
                tokio::pin!(synthesis);
                let events = &mut self.events;
                loop {
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => {
                            cancelled = true;
                            break;
                        }
                        event = events.recv() => {
                            if let Some(event) = event {
                                emit(event);
                            }
                        }
                        // A failure was already sent as `synthesis_failed`.
                        _ = &mut synthesis => break,
                    }
                }
            }
        }
        session.close().await;
        if cancelled {
            return self.interrupted(emit).await;
        }
        for event in self.ready_events() {
            emit(event);
        }
        (AiFinish::Done, self.close_db())
    }

    async fn interrupted(self, emit: &mut (dyn FnMut(AiEvent) + Send)) -> (AiFinish, Vec<String>) {
        let (events, errors) = self.cancel().await;
        for event in events {
            emit(event);
        }
        (AiFinish::Interrupted, errors)
    }
}
