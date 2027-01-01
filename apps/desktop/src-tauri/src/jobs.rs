//! The one long job the app runs at a time: a live scan, a profile build, a
//! calibration or a browser download (`TAURI_UI_PLAN.md` 4.3, 4.5, 4.6). No Tauri types
//! here either; the window's channel is one [`EventSink`], and tests pass a
//! plain collector.
//!
//! - One job at a time, whichever kind: a second one is refused with `busy`
//!   until the first has sent its last event (`run_finished`, or an
//!   install's `finished`).
//! - Every event of the current run is kept, so a window that reloaded
//!   mid-scan can `attach_job` and get the whole run replayed, then live,
//!   with no gap (the replay and the subscription happen under one lock).
//! - Cancel is idempotent; the run still ends with its own `run_finished`.
//! - Quitting waits for that `run_finished`, at most [`QUIT_WAIT`].

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Serialize;
use sift_app::{AppError, ErrorCode};
use sift_scan::calibrate::{CalibrationEvent, CalibrationRequest};
use sift_scan::events::{EventError, Progress, reduce};
use sift_scan::{CancelToken, EventBody, ScanEnvironment, ScanEvent, ScanRequest};

use crate::alert::ScanEnd;
use crate::browser::InstallEvent;

/// How long quitting waits for a cancelled scan to close its engines and
/// the database before the process exits anyway (plan 4.6 suggests 10 s).
/// The browser's process tree is tied to a Job Object, so it dies with us.
pub const QUIT_WAIT: Duration = Duration::from_secs(10);

/// `app_status.active_job`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ActiveJob {
    pub job_id: String,
    pub kind: &'static str,
    /// The person's name when `person` is set.
    pub username: Option<String>,
    /// A profile build for a person rather than one username.
    pub person: bool,
    /// ISO 8601, UTC.
    pub started_at: String,
}

/// `start_scan`'s answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JobStarted {
    pub job_id: String,
}

/// One event of whichever job runs: a scan or profile event, or a browser
/// install event. Serialised as the inner event.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum JobEvent {
    /// Boxed: a scan event is several times the size of an install event.
    Scan(Box<ScanEvent>),
    Install(InstallEvent),
    Calibration(CalibrationEvent),
}

impl JobEvent {
    /// The job's last event: the slot is free after it.
    fn is_last(&self) -> bool {
        match self {
            Self::Scan(event) => matches!(event.body, EventBody::RunFinished { .. }),
            Self::Install(event) => matches!(event, InstallEvent::Finished { .. }),
            Self::Calibration(event) => event.is_finished(),
        }
    }
}

impl From<CalibrationEvent> for JobEvent {
    fn from(event: CalibrationEvent) -> Self {
        Self::Calibration(event)
    }
}

impl From<ScanEvent> for JobEvent {
    fn from(event: ScanEvent) -> Self {
        Self::Scan(Box::new(event))
    }
}

impl From<InstallEvent> for JobEvent {
    fn from(event: InstallEvent) -> Self {
        Self::Install(event)
    }
}

/// Where a run's events go: the window's channel, in the app.
pub trait EventSink: Send {
    /// False when the receiver is gone; that sink is then dropped.
    fn send(&self, event: &JobEvent) -> bool;
}

/// A scan's channel takes scan events; anything else is not for it.
impl EventSink for tauri::ipc::Channel<ScanEvent> {
    fn send(&self, event: &JobEvent) -> bool {
        match event {
            JobEvent::Scan(event) => tauri::ipc::Channel::send(self, (**event).clone()).is_ok(),
            JobEvent::Install(_) | JobEvent::Calibration(_) => true,
        }
    }
}

impl EventSink for tauri::ipc::Channel<InstallEvent> {
    fn send(&self, event: &JobEvent) -> bool {
        match event {
            JobEvent::Install(event) => tauri::ipc::Channel::send(self, event.clone()).is_ok(),
            JobEvent::Scan(_) | JobEvent::Calibration(_) => true,
        }
    }
}

impl EventSink for tauri::ipc::Channel<CalibrationEvent> {
    fn send(&self, event: &JobEvent) -> bool {
        match event {
            JobEvent::Calibration(event) => tauri::ipc::Channel::send(self, event.clone()).is_ok(),
            JobEvent::Scan(_) | JobEvent::Install(_) => true,
        }
    }
}

/// `attach_job`'s channel: whichever kind the running job sends.
impl EventSink for tauri::ipc::Channel<serde_json::Value> {
    fn send(&self, event: &JobEvent) -> bool {
        match serde_json::to_value(event) {
            Ok(value) => tauri::ipc::Channel::send(self, value).is_ok(),
            Err(_) => true,
        }
    }
}

struct Run {
    job: ActiveJob,
    cancel: CancelToken,
    events: Vec<JobEvent>,
    sinks: Vec<Box<dyn EventSink>>,
    finished: bool,
}

/// The app's job slot. Managed state.
#[derive(Default)]
pub struct Jobs {
    current: Mutex<Option<Run>>,
    idle: Condvar,
}

/// An engine error as the command layer's `AppError`. Every code the scan
/// uses is an `ErrorCode`; anything else is `internal`.
pub fn app_error(error: EventError) -> AppError {
    let code = serde_json::from_value::<ErrorCode>(serde_json::Value::String(error.code))
        .unwrap_or(ErrorCode::Internal);
    let app = AppError::new(code, error.message);
    match error.detail {
        Some(detail) => app.with_detail(detail),
        None => app,
    }
}

/// Everything `start_scan` refuses before accepting a run (plan 4.3):
/// `invalid_input`, `proxy_invalid` and `manifest_unavailable`. The same checks
/// run again inside the run; doing them here first means a refused request
/// is an error answer, not a run that starts and fails.
pub fn precheck(request: &ScanRequest, scan_env: &ScanEnvironment) -> Result<(), AppError> {
    let resolved = sift_scan::resolve_settings(&scan_env.stored, request.overrides.as_ref());
    sift_scan::validate_request(request, &resolved).map_err(app_error)?;
    if request.analyse {
        sift_scan::ai::anchors_context(&request.anchors).map_err(app_error)?;
    }
    scan_env.load_manifest().map_err(app_error)?;
    Ok(())
}

impl Jobs {
    fn lock(&self) -> MutexGuard<'_, Option<Run>> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The running job, if one is running.
    pub fn active(&self) -> Option<ActiveJob> {
        self.lock()
            .as_ref()
            .filter(|run| !run.finished)
            .map(|run| run.job.clone())
    }

    pub fn is_busy(&self) -> bool {
        self.active().is_some()
    }

    /// Take the slot for a new scan, or refuse with `busy`.
    pub fn begin(&self, job: ActiveJob, sink: Box<dyn EventSink>) -> Result<CancelToken, AppError> {
        let mut current = self.lock();
        if current.as_ref().is_some_and(|run| !run.finished) {
            return Err(AppError::new(
                ErrorCode::Busy,
                "Something is already running (a scan, a profile build, a calibration or \
                 the browser download). Stop it first, or wait for it to finish.",
            ));
        }
        let cancel = CancelToken::new();
        *current = Some(Run {
            job,
            cancel: cancel.clone(),
            events: Vec::new(),
            sinks: vec![sink],
            finished: false,
        });
        Ok(cancel)
    }

    /// One event of the current run: kept, and sent to every attached sink.
    pub fn publish(&self, job_id: &str, event: impl Into<JobEvent>) {
        let event = event.into();
        let mut current = self.lock();
        let Some(run) = current.as_mut().filter(|run| run.job.job_id == job_id) else {
            return;
        };
        run.sinks.retain(|sink| sink.send(&event));
        let last = event.is_last();
        run.events.push(event);
        if last {
            run.finished = true;
            // The replay buffer is only for a running job.
            run.events = Vec::new();
            run.sinks.clear();
            self.idle.notify_all();
        }
    }

    /// Idempotent. A finished or unknown job is not an error: cancelling
    /// twice, or after the end, is the same as once.
    pub fn cancel(&self, job_id: &str) {
        if let Some(run) = self.lock().as_ref().filter(|run| run.job.job_id == job_id) {
            run.cancel.cancel();
        }
    }

    /// Replay every event of the running job to `sink`, then keep it
    /// attached. `not_found` when that job is not running.
    pub fn attach(&self, job_id: &str, sink: Box<dyn EventSink>) -> Result<(), AppError> {
        let mut current = self.lock();
        let Some(run) = current
            .as_mut()
            .filter(|run| run.job.job_id == job_id && !run.finished)
        else {
            return Err(
                AppError::new(ErrorCode::NotFound, "That job is not running any more.")
                    .with_detail(job_id.to_owned()),
            );
        };
        for event in &run.events {
            if !sink.send(event) {
                return Ok(());
            }
        }
        run.sinks.push(sink);
        Ok(())
    }

    /// Cancel whatever runs and wait for its `run_finished`, at most
    /// `timeout`. True when nothing is running any more.
    pub fn cancel_and_wait(&self, timeout: Duration) -> bool {
        let current = self.lock();
        if let Some(run) = current.as_ref().filter(|run| !run.finished) {
            run.cancel.cancel();
        }
        let (current, _) = self
            .idle
            .wait_timeout_while(current, timeout, |current| {
                current.as_ref().is_some_and(|run| !run.finished)
            })
            .unwrap_or_else(PoisonError::into_inner);
        current.as_ref().is_none_or(|run| run.finished)
    }
}

/// A job id: unique within the process, and readable in a log.
pub fn new_job_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    format!("scan-{millis}-{}", NEXT.fetch_add(1, Ordering::SeqCst))
}

/// Accept a scan and return its id plus the future that runs it; the caller
/// spawns the future (on Tauri's runtime in the app, on a test runtime in
/// tests). The future publishes every event through `jobs`, and resolves to
/// how the scan ended.
pub fn accept(
    jobs: std::sync::Arc<Jobs>,
    scan_env: ScanEnvironment,
    request: ScanRequest,
    sink: Box<dyn EventSink>,
    started_at: String,
) -> Result<
    (
        JobStarted,
        impl std::future::Future<Output = ScanEnd> + Send + 'static,
    ),
    AppError,
> {
    precheck(&request, &scan_env)?;
    let job_id = new_job_id();
    let cancel = jobs.begin(
        ActiveJob {
            job_id: job_id.clone(),
            kind: "scan",
            username: Some(request.username.clone()),
            person: false,
            started_at,
        },
        sink,
    )?;
    let id = job_id.clone();
    let run = async move {
        let mut progress = Progress::default();
        let ended = sift_scan::run_scan(
            &id,
            &request,
            &scan_env,
            |event| {
                progress = reduce(std::mem::take(&mut progress), &event);
                jobs.publish(&id, event);
            },
            cancel,
        )
        .await;
        ScanEnd::new(ended.outcome, &progress, request.sites.is_some())
    };
    Ok((JobStarted { job_id }, run))
}

/// Accept a `build_profile` run: the same slot, replay and cancel as a scan
/// (one job at a time, whichever kind), events through `jobs`.
pub fn accept_profile(
    jobs: std::sync::Arc<Jobs>,
    scan_env: ScanEnvironment,
    request: sift_scan::ProfileRequest,
    sink: Box<dyn EventSink>,
    started_at: String,
) -> Result<
    (
        JobStarted,
        impl std::future::Future<Output = ()> + Send + 'static,
    ),
    AppError,
> {
    let subject = request.person.as_ref().unwrap_or(&request.username);
    if subject.trim().is_empty() {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "username: a username is required",
        ));
    }
    sift_scan::ai::anchors_context(&request.anchors).map_err(app_error)?;
    let job_id = new_job_id().replacen("scan-", "profile-", 1);
    let cancel = jobs.begin(
        ActiveJob {
            job_id: job_id.clone(),
            kind: "profile",
            username: Some(subject.clone()),
            person: request.person.is_some(),
            started_at,
        },
        sink,
    )?;
    let id = job_id.clone();
    let run = async move {
        let publisher = jobs.clone();
        let event_job = id.clone();
        let _ = sift_scan::run_profile(
            &id,
            &request,
            &scan_env,
            move |event| publisher.publish(&event_job, event),
            cancel,
        )
        .await;
    };
    Ok((JobStarted { job_id }, run))
}

/// Accept a calibration run into the same slot (`busy` while anything else
/// runs, and the reverse). Refused before it starts with what the run would
/// refuse (`invalid_input`, `proxy_invalid`, `manifest_unavailable`, a site
/// list that matches nothing). The future publishes every
/// `CalibrationEvent`; each site is saved before its event, so a cancel
/// keeps what was saved.
pub fn accept_calibration(
    jobs: std::sync::Arc<Jobs>,
    scan_env: ScanEnvironment,
    request: CalibrationRequest,
    sink: Box<dyn EventSink>,
    started_at: String,
) -> Result<
    (
        JobStarted,
        impl std::future::Future<Output = ()> + Send + 'static,
    ),
    AppError,
> {
    sift_scan::calibrate::plan_calibration(&request, &scan_env)
        .map_err(|(error, _)| app_error(error))?;
    let job_id = new_job_id().replacen("scan-", "calibration-", 1);
    let cancel = jobs.begin(
        ActiveJob {
            job_id: job_id.clone(),
            kind: "calibration",
            username: None,
            person: false,
            started_at,
        },
        sink,
    )?;
    let id = job_id.clone();
    let run = async move {
        let publisher = jobs.clone();
        let event_job = id.clone();
        let _ = sift_scan::calibrate::run_calibration(
            &id,
            &request,
            &scan_env,
            move |event| publisher.publish(&event_job, event),
            cancel,
        )
        .await;
    };
    Ok((JobStarted { job_id }, run))
}

/// Accept a browser download into the same slot (`busy` while a scan or a
/// profile build runs, and the reverse). Returns the future that downloads,
/// verifies and unpacks, publishing every `InstallEvent` through `jobs`; it
/// resolves to the browser's state, or the error its `finished` event
/// carried.
pub fn accept_install(
    jobs: std::sync::Arc<Jobs>,
    config: sift_browser::install::InstallConfig,
    consent: crate::browser::Accepted,
    sink: Box<dyn EventSink>,
    started_at: String,
) -> Result<
    impl std::future::Future<Output = Result<crate::browser::BrowserState, AppError>> + Send + 'static,
    AppError,
> {
    let job_id = new_job_id().replacen("scan-", "browser-", 1);
    let cancel = jobs.begin(
        ActiveJob {
            job_id: job_id.clone(),
            kind: "browser_install",
            username: None,
            person: false,
            started_at,
        },
        sink,
    )?;
    Ok(async move {
        let publisher = jobs.clone();
        let event_job = job_id.clone();
        crate::browser::run_install(&job_id, &config, &consent, cancel, move |event| {
            publisher.publish(&event_job, event);
        })
        .await
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Collect(Arc<Mutex<Vec<ScanEvent>>>);

    impl EventSink for Collect {
        fn send(&self, event: &JobEvent) -> bool {
            if let JobEvent::Scan(event) = event {
                self.0.lock().unwrap().push((**event).clone());
            }
            true
        }
    }

    impl Collect {
        fn types(&self) -> Vec<&'static str> {
            self.0
                .lock()
                .unwrap()
                .iter()
                .map(|e| e.body.type_name())
                .collect()
        }
    }

    fn event(seq: u64, job_id: &str, body: EventBody) -> ScanEvent {
        ScanEvent {
            seq,
            job_id: job_id.to_owned(),
            at: seq,
            body,
        }
    }

    fn job(id: &str) -> ActiveJob {
        ActiveJob {
            job_id: id.to_owned(),
            kind: "scan",
            username: Some("someone".to_owned()),
            person: false,
            started_at: "2026-11-22T00:00:00Z".to_owned(),
        }
    }

    fn finished() -> EventBody {
        EventBody::RunFinished {
            outcome: sift_scan::events::RunOutcomeKind::Completed,
            exit_code: 0,
            error: None,
            cleanup_errors: None,
        }
    }

    #[test]
    fn one_job_at_a_time_and_attach_replays_without_a_gap() {
        let jobs = Jobs::default();
        let first = Collect::default();
        let cancel = jobs.begin(job("a"), Box::new(first.clone())).unwrap();
        assert_eq!(jobs.active().unwrap().job_id, "a");
        let busy = jobs
            .begin(job("b"), Box::new(Collect::default()))
            .expect_err("busy");
        assert_eq!(busy.code, ErrorCode::Busy);

        jobs.publish("a", event(1, "a", EventBody::ScanStarted { total: 3 }));
        // A reloaded window attaches mid-run and sees everything so far.
        let second = Collect::default();
        jobs.attach("a", Box::new(second.clone())).unwrap();
        assert_eq!(second.types(), ["scan_started"]);
        jobs.publish("a", event(2, "a", EventBody::NothingToCheck { stored: 0 }));
        assert_eq!(second.types(), ["scan_started", "nothing_to_check"]);
        // Another job's events are not this one's.
        jobs.publish("zzz", event(3, "zzz", finished()));
        assert!(jobs.is_busy());

        jobs.cancel("a");
        assert!(cancel.is_cancelled());
        jobs.cancel("a"); // idempotent
        jobs.publish("a", event(3, "a", finished()));
        assert!(!jobs.is_busy());
        assert_eq!(first.types().last(), Some(&"run_finished"));
        assert_eq!(second.types().len(), 3);
        // Finished: nothing left to attach to, and the slot is free.
        let gone = jobs
            .attach("a", Box::new(Collect::default()))
            .expect_err("not running");
        assert_eq!(gone.code, ErrorCode::NotFound);
        jobs.begin(job("b"), Box::new(Collect::default())).unwrap();
    }

    #[test]
    fn quitting_cancels_and_waits_for_the_end() {
        let jobs = Arc::new(Jobs::default());
        assert!(jobs.cancel_and_wait(Duration::from_millis(1)), "idle");
        let cancel = jobs.begin(job("a"), Box::new(Collect::default())).unwrap();
        let ender = jobs.clone();
        let watcher = std::thread::spawn(move || {
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            ender.publish("a", event(1, "a", finished()));
        });
        assert!(jobs.cancel_and_wait(Duration::from_secs(5)));
        watcher.join().unwrap();
        // A run that never ends is given up on after the limit.
        jobs.begin(job("b"), Box::new(Collect::default())).unwrap();
        assert!(!jobs.cancel_and_wait(Duration::from_millis(20)));
    }

    type Boxed<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

    /// Engines that cannot start: a calibration then fails fast, offline.
    struct NoEngines;

    impl sift_scan::EngineProvider for NoEngines {
        fn start_http(
            &self,
            _: &sift_scan::EngineSettings,
        ) -> Boxed<'static, Result<Arc<dyn sift_scan::Fetcher>, String>> {
            Box::pin(async { Err("no network in tests".to_owned()) })
        }

        fn start_browser(
            &self,
            _: &sift_scan::EngineSettings,
            _: sift_scan::StatusSink,
        ) -> Boxed<'static, Result<Arc<dyn sift_scan::Fetcher>, sift_scan::BrowserFailure>>
        {
            Box::pin(async {
                Err(sift_scan::BrowserFailure {
                    reason: sift_scan::events::UnavailableReason::NotInstalled,
                    code: "browser_not_installed",
                    message: "none".to_owned(),
                })
            })
        }
    }

    fn calibration_env(dir: &std::path::Path) -> ScanEnvironment {
        ScanEnvironment {
            db_path: dir.join("cal.db"),
            stored: sift_store::config::SiftSettings::default(),
            stored_error: None,
            manifest: None,
            engines: Arc::new(NoEngines),
            ai: sift_scan::AiEnvironment::none(),
            now: None,
        }
    }

    #[derive(Clone, Default)]
    struct CollectCalibration(Arc<Mutex<Vec<CalibrationEvent>>>);

    impl EventSink for CollectCalibration {
        fn send(&self, event: &JobEvent) -> bool {
            if let JobEvent::Calibration(event) = event {
                self.0.lock().unwrap().push(event.clone());
            }
            true
        }
    }

    /// What the alert is made from: `accept`'s future resolves to the run's
    /// own outcome, and knows a second look at some sites from a whole scan.
    #[test]
    fn a_scan_resolves_to_how_it_ended() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Arc::new(Jobs::default());
        let sink = Collect::default();
        let request: ScanRequest = serde_json::from_value(serde_json::json!({
            "username": "someone",
            "sites": ["GitLab"],
        }))
        .unwrap();
        let (_, run) = accept(
            jobs.clone(),
            calibration_env(dir.path()),
            request,
            Box::new(sink.clone()),
            "t".to_owned(),
        )
        .expect("accepted");
        let end = tauri::async_runtime::block_on(run);
        assert!(!jobs.is_busy());
        let last = sink.0.lock().unwrap().last().cloned().expect("events");
        let EventBody::RunFinished { outcome, .. } = last.body else {
            panic!("run_finished comes last: {last:?}");
        };
        assert_eq!(end.outcome, outcome);
        assert_eq!(outcome, sift_scan::events::RunOutcomeKind::Failed);
        assert!(end.again);
    }

    #[test]
    fn calibration_shares_the_slot_and_frees_it_on_finished() {
        let dir = tempfile::tempdir().unwrap();
        let jobs = Arc::new(Jobs::default());
        let request = CalibrationRequest {
            sites: Some(vec!["GitLab".to_owned()]),
            ..CalibrationRequest::default()
        };

        // Refused before taking the slot: nothing it could run.
        let bad = CalibrationRequest {
            timeout: Some(0.0),
            ..request.clone()
        };
        let refused = accept_calibration(
            jobs.clone(),
            calibration_env(dir.path()),
            bad,
            Box::new(CollectCalibration::default()),
            "t".to_owned(),
        )
        .err()
        .expect("invalid");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        let nowhere = CalibrationRequest {
            sites: Some(vec!["No Such Site".to_owned()]),
            ..request.clone()
        };
        let refused = accept_calibration(
            jobs.clone(),
            calibration_env(dir.path()),
            nowhere,
            Box::new(CollectCalibration::default()),
            "t".to_owned(),
        )
        .err()
        .expect("no sites");
        assert_eq!(refused.code, ErrorCode::InvalidInput);
        assert!(!jobs.is_busy());

        // Busy while a scan holds the slot.
        jobs.begin(job("scan-a"), Box::new(Collect::default()))
            .unwrap();
        let busy = accept_calibration(
            jobs.clone(),
            calibration_env(dir.path()),
            request.clone(),
            Box::new(CollectCalibration::default()),
            "t".to_owned(),
        )
        .err()
        .expect("busy");
        assert_eq!(busy.code, ErrorCode::Busy);
        jobs.publish("scan-a", event(1, "scan-a", finished()));

        // Accepted: a `calibration` job, ended by its `finished` event.
        let sink = CollectCalibration::default();
        let (started, run) = accept_calibration(
            jobs.clone(),
            calibration_env(dir.path()),
            request,
            Box::new(sink.clone()),
            "t".to_owned(),
        )
        .expect("accepted");
        let active = jobs.active().expect("running");
        assert_eq!(active.kind, "calibration");
        assert_eq!(active.job_id, started.job_id);
        assert!(started.job_id.starts_with("calibration-"));
        tauri::async_runtime::block_on(run);
        assert!(!jobs.is_busy(), "finished frees the slot");
        let events = sink.0.lock().unwrap().clone();
        assert!(matches!(
            events.first(),
            Some(CalibrationEvent::Started { total: 1, .. })
        ));
        assert!(matches!(
            events.last(),
            Some(CalibrationEvent::Finished {
                outcome: sift_scan::calibrate::CalibrationOutcomeKind::Failed,
                ..
            })
        ));
    }

    #[test]
    fn engine_errors_keep_their_code() {
        let error = app_error(EventError::new("proxy_invalid", "bad").with_detail("x"));
        assert_eq!(error.code, ErrorCode::ProxyInvalid);
        assert_eq!(error.detail.as_deref(), Some("x"));
        let error = app_error(EventError::new("something_new", "?"));
        assert_eq!(error.code, ErrorCode::Internal);
    }
}
