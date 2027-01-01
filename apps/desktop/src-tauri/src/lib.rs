//! The Tauri command layer: a thin adapter with no scan logic. Each command
//! here forwards to a plain function in [`commands`] (which forwards to
//! `crates/sift-app`), runs blocking SQLite and file work on Tauri's blocking
//! pool so the window never waits on the main thread, and returns failures as
//! `AppError` values.
//!
//! Milestone M1, the read-only Viewer: `app_status`, the three Library reads,
//! `export_record`, `open_external` and `reveal_path`; then the Field Desk
//! reads `list_cases`, `list_sites`, `shared_facts`, `get_settings` and
//! `get_calibrations`. Every read opens the database read-only.
//!
//! Stage 2, the writes that need no engine: `save_settings` and `ai_save`
//! (a true merge into config.toml) and `delete_username` (one locked
//! transaction).
//!
//! People, usernames grouped by hand into one human: `list_people`,
//! `get_person`, `get_person_extractions`, `suggest_links`, and the writes
//! `create_person`, `rename_person`, `delete_person`, `link_usernames` and
//! `unlink_username`. `build_profile` takes a `person` for the combined one.
//! Corrections by hand: `set_account_state`, `remove_fact`, `restore_fact`.
//!
//! Stage 2, the live scan (sift-scan, no AI yet): `plan_scan`, `start_scan`
//! (events over a `Channel`, the run on a background task, one job at a
//! time), `cancel_job` and `attach_job` (a reloaded window re-attaches,
//! plan 4.6). Closing the window while a scan runs is held back and the
//! window asked first, through `watch_quit` / `quit_app` (two app commands,
//! so no event or window permission is granted).
//!
//! A scan that ends while another program is in use says so in a Windows
//! notification ([`alert`]); `watch_alert` is where its click arrives.
//!
//! Stage 2, the AI: `analyse` scans, `build_profile` (a profile job through
//! the same slot), Model setup (`ai_discover`, `ai_setup_close`,
//! `pick_folder`, `pick_file`), and hosted providers (`set_api_key`,
//! `has_api_key`, `delete_api_key`, `cloud_state`, `grant_cloud_consent`,
//! `revoke_cloud_consent`, `list_cloud_models`, `cloud_quota`). A key goes in
//! and never comes back out.
//!
//! Stage 2, the stealth browser: `app_status.browser` and `reveal_path
//! { browser }` read the disk; `browser_license_notice`, `install_browser`
//! (a `browser_install` job in the same slot, cancelled with `cancel_job`)
//! and `remove_browser` download, verify and delete the pinned build.
//!
//! Stage 2, calibration: `start_calibration` (a `calibration` job in the
//! same slot, cancelled with `cancel_job`, replayed by `attach_job`).
//!
//! `check_update` asks GitHub which release is newest ([`update`]); the
//! download page opens in the browser, and nothing installs itself.
//!
//! The window cannot reach the network or the disk itself. Opening a link,
//! showing a file in Explorer and the Save dialog all happen here in Rust,
//! after the input is checked; no plugin is registered and no plugin
//! permission is granted to the window (capabilities/main.json).

pub mod ai;
pub mod alert;
pub mod browser;
pub mod commands;
pub mod jobs;
pub mod title_bar;
pub mod update;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use commands::{ExportFormat, ExportResult, RevealAction, RevealTarget, SharedEnvironment};
use jobs::{JobStarted, Jobs};
use sift_app::{
    AccountState, AiSaveRequest, AppError, CalibrationRow, CaseSummary, DeleteResult, ErrorCode,
    LinkSuggestion, PersonSummary, PersonView, RecordView, SettingsView, SharedFact,
    SiteExtraction, SiteInfo, UsernameListing,
};
use sift_scan::{ScanEvent, ScanPlan, ScanRequest};
use sift_store::legacy::ProcessEnvironment;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager, Runtime, State, WebviewWindow};

/// The environment the commands resolve paths from (`SIFT_DB`, `SIFT_CONFIG`,
/// the `SHERLOCK_*` fallbacks, `LLAMA_SERVER_BASE_URL`). Managed state rather
/// than a direct read so tests can substitute a map.
pub struct AppEnvironment(pub SharedEnvironment);

impl AppEnvironment {
    pub fn process() -> Self {
        Self(Arc::new(ProcessEnvironment))
    }
}

/// Run blocking work off the async runtime. A panic inside becomes an
/// `internal` error value rather than crossing the boundary.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, AppError> + Send + 'static,
) -> Result<T, AppError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|error| {
            AppError::new(ErrorCode::Internal, "Something went wrong in the engine.")
                .with_detail(error.to_string())
        })?
}

/// The job slot, shared by the scan commands and the close handler.
pub struct AppJobs(pub Arc<Jobs>);

/// Who to ask before the window closes on a running scan, and whether the
/// window already said yes.
#[derive(Default)]
pub struct QuitGate {
    watcher: Mutex<Option<Channel<QuitRequest>>>,
    confirmed: AtomicBool,
}

/// Sent to the window when it is being closed during a scan.
#[derive(Debug, Clone, serde::Serialize)]
pub struct QuitRequest {
    pub username: Option<String>,
}

/// Called at start-up and after any job. Problems are fields, not failures;
/// only a panic in the engine ends up as an error.
#[tauri::command(rename_all = "snake_case")]
async fn app_status(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
) -> Result<commands::DesktopStatus, AppError> {
    let environment = environment.0.clone();
    let active = jobs.0.active();
    blocking(move || Ok(commands::status_with(environment.as_ref(), active))).await
}

/// Whether a later version has been published. `manual` is the button; the
/// start-up check asks only when it is switched on, at most every six hours,
/// and says "nothing new" otherwise. Errors: `update_failed`, `proxy_invalid`,
/// and the config codes.
#[tauri::command(rename_all = "snake_case")]
async fn check_update(
    environment: State<'_, AppEnvironment>,
    manual: bool,
) -> Result<update::UpdateCheck, AppError> {
    let environment = environment.0.clone();
    let now = chrono::Utc::now().timestamp();
    let Some(plan) = blocking(move || {
        update::plan(
            environment.as_ref(),
            manual,
            now,
            sift_net::system_release_proxy,
        )
    })
    .await?
    else {
        return Ok(update::nothing_new());
    };
    let answer = sift_net::latest_release(plan.proxy.as_deref(), update::TIMEOUT).await;
    blocking(move || update::conclude(&plan, answer, now)).await
}

/// What a resume would do, read-only. Errors: `manifest_unavailable`,
/// `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn plan_scan(
    environment: State<'_, AppEnvironment>,
    username: String,
    analyse: Option<bool>,
) -> Result<ScanPlan, AppError> {
    let environment = environment.0.clone();
    blocking(move || {
        let scan_env = sift_scan::ScanEnvironment::from_environment(environment.as_ref());
        sift_scan::plan_scan(&username, analyse.unwrap_or(false), None, &scan_env)
            .map_err(jobs::app_error)
    })
    .await
}

/// Accepts a scan and returns its id at once; every result arrives on
/// `on_event`. Refused with `busy` while another runs, and with the run's
/// own validation codes (`invalid_input`, `proxy_invalid`,
/// `manifest_unavailable`) before anything starts.
#[tauri::command(rename_all = "snake_case")]
async fn start_scan<R: Runtime>(
    app: AppHandle<R>,
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    request: ScanRequest,
    on_event: Channel<ScanEvent>,
) -> Result<JobStarted, AppError> {
    let environment = environment.0.clone();
    let jobs = jobs.0.clone();
    let started_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    // Settings are read now, once per run (the run echoes where each came from).
    let scan_env = blocking(move || Ok(ai::scan_environment(environment.as_ref()))).await?;
    let (started, run) = jobs::accept(jobs, scan_env, request, Box::new(on_event), started_at)?;
    tauri::async_runtime::spawn(async move { alert::scan_ended(&app, &run.await) });
    Ok(started)
}

/// The synthesis-only run for a username, or for `person` across all of
/// theirs, as a `profile` job in the same slot as a scan:
/// `busy` while anything runs, cancelled with `cancel_job`, replayed by
/// `attach_job`. Errors before it starts: `invalid_input`, `busy`.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
async fn build_profile(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    username: String,
    person: Option<String>,
    anchors: Option<Vec<sift_scan::Anchor>>,
    rebuild: Option<bool>,
    analyse_pending: Option<bool>,
    diagnostics: Option<bool>,
    on_event: Channel<ScanEvent>,
) -> Result<JobStarted, AppError> {
    let environment = environment.0.clone();
    let jobs = jobs.0.clone();
    let started_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let scan_env = blocking(move || Ok(ai::scan_environment(environment.as_ref()))).await?;
    let request = sift_scan::ProfileRequest {
        username,
        person,
        anchors: anchors.unwrap_or_default(),
        rebuild: rebuild.unwrap_or(false),
        analyse_pending: analyse_pending.unwrap_or(true),
        diagnostics: diagnostics.unwrap_or(false),
    };
    let (started, run) =
        jobs::accept_profile(jobs, scan_env, request, Box::new(on_event), started_at)?;
    tauri::async_runtime::spawn(run);
    Ok(started)
}

fn ai_app_error(error: sift_ai::events::EventError) -> AppError {
    let event = sift_scan::events::EventError::new(error.code, error.message);
    jobs::app_error(match error.detail {
        Some(detail) => event.with_detail(detail),
        None => event,
    })
}

/// Model setup: adopt a running llama-server or start a managed one (up to
/// 90 s), then list its models. A server started here keeps running until
/// `ai_setup_close`, the next discovery, or quitting. Errors:
/// `ai_server_not_found`, `ai_no_models`, `ai_model_failed`,
/// `ai_endpoint_unreachable`, `invalid_input`.
#[tauri::command(rename_all = "snake_case")]
async fn ai_discover(
    environment: State<'_, AppEnvironment>,
    setup: State<'_, ai::SetupServer>,
    base_url: Option<String>,
    models_dir: Option<String>,
    server_binary: Option<String>,
    on_event: Channel<sift_ai::events::SetupEvent>,
) -> Result<sift_ai::events::AiDiscovery, AppError> {
    let environment = environment.0.clone();
    let (settings, preset) = blocking(move || {
        let settings = ai::discover_settings(
            environment.as_ref(),
            base_url.as_deref(),
            models_dir.as_deref(),
            server_binary.as_deref(),
        )?;
        Ok((settings, ai::preset_path(environment.as_ref())))
    })
    .await?;
    // One setup server at a time; the lock is not held while discovering. A
    // new discovery cancels one still in flight.
    let ticket = setup.begin_discovery();
    let previous = setup.server.lock().await.take();
    if let Some(mut previous) = previous {
        previous.stop().await;
    }
    let events: Arc<dyn Fn(sift_ai::events::SetupEvent) + Send + Sync> = Arc::new(move |event| {
        let _ = on_event.send(event);
    });
    let finished = Arc::clone(&events);
    // Cancelled (`ai_setup_close`, the next discovery, quitting): the
    // discovery's future is dropped here, which kills a server it was starting.
    let outcome = tokio::select! {
        result = sift_ai::setup::discover(settings, preset, events) => Some(result),
        _ = ticket.cancelled => None,
    };
    setup.end_discovery(ticket.id);
    match outcome {
        Some(Ok(found)) => {
            *setup.server.lock().await = found.server;
            Ok(found.discovery)
        }
        Some(Err(error)) => Err(ai_app_error(error)),
        None => {
            finished(sift_ai::events::SetupEvent::Finished {
                outcome: "cancelled",
                error: None,
            });
            Err(AppError::new(
                ErrorCode::Cancelled,
                "Model setup was cancelled.",
            ))
        }
    }
}

/// Cancels a discovery still in flight (stopping the server it was starting)
/// and stops a server this setup started (one the user started is never
/// touched). Idempotent.
#[tauri::command(rename_all = "snake_case")]
async fn ai_setup_close(setup: State<'_, ai::SetupServer>) -> Result<(), AppError> {
    setup.cancel_discovery();
    let server = setup.server.lock().await.take();
    if let Some(mut server) = server {
        server.stop().await;
    }
    Ok(())
}

/// Quitting: cancel a Model setup discovery and stop the server setup started.
/// Managed state is never dropped when the process exits, so without this a
/// llama-server started from Model setup would outlive the app.
fn stop_setup_server<R: Runtime>(app: &AppHandle<R>) {
    let setup = app.state::<ai::SetupServer>();
    if setup.cancel_discovery() {
        // The cancelled future is dropped on the runtime; give it a moment.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while setup.discovering() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    let server = tauri::async_runtime::block_on(async { setup.server.lock().await.take() });
    if let Some(mut server) = server {
        tauri::async_runtime::block_on(server.stop());
    }
}

/// `pick_folder` / `pick_file`'s answer.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(untagged)]
enum PickResult {
    Picked { path: String },
    Cancelled { cancelled: bool },
}

fn pick_purpose(purpose: &str) -> Result<&'static str, AppError> {
    match purpose {
        "models_dir" => Ok("Choose your models folder"),
        "server_binary" => Ok("Choose llama-server"),
        _ => Err(AppError::new(
            ErrorCode::InvalidInput,
            "purpose: one of models_dir, server_binary",
        )),
    }
}

/// Rust opens the native folder dialog; the window gets only the path.
#[tauri::command(rename_all = "snake_case")]
async fn pick_folder<R: Runtime>(
    window: WebviewWindow<R>,
    purpose: String,
) -> Result<PickResult, AppError> {
    let title = pick_purpose(&purpose)?;
    blocking(move || {
        let chosen = rfd::FileDialog::new()
            .set_title(title)
            .set_parent(&window)
            .pick_folder();
        Ok(match chosen {
            Some(path) => PickResult::Picked {
                path: path.to_string_lossy().into_owned(),
            },
            None => PickResult::Cancelled { cancelled: true },
        })
    })
    .await
}

/// Rust opens the native file dialog; the window gets only the path.
#[tauri::command(rename_all = "snake_case")]
async fn pick_file<R: Runtime>(
    window: WebviewWindow<R>,
    purpose: String,
) -> Result<PickResult, AppError> {
    let title = pick_purpose(&purpose)?;
    let binary = purpose == "server_binary";
    blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(title).set_parent(&window);
        if binary && cfg!(windows) {
            dialog = dialog.add_filter("Programs", &["exe"]);
        }
        Ok(match dialog.pick_file() {
            Some(path) => PickResult::Picked {
                path: path.to_string_lossy().into_owned(),
            },
            None => PickResult::Cancelled { cancelled: true },
        })
    })
    .await
}

/// Stores a hosted provider's API key in the OS credential store. The key
/// is never returned, logged or written anywhere else.
#[tauri::command(rename_all = "snake_case")]
async fn set_api_key(
    keys: State<'_, ai::AppKeys>,
    provider: String,
    api_key: String,
) -> Result<(), AppError> {
    let keys = keys.0.clone();
    blocking(move || ai::set_api_key(keys.as_ref(), &provider, &api_key)).await
}

/// Whether a key is stored: a boolean, never the key.
#[tauri::command(rename_all = "snake_case")]
async fn has_api_key(keys: State<'_, ai::AppKeys>, provider: String) -> Result<bool, AppError> {
    let keys = keys.0.clone();
    blocking(move || ai::has_api_key(keys.as_ref(), &provider)).await
}

/// Removes a stored key; true when there was one.
#[tauri::command(rename_all = "snake_case")]
async fn delete_api_key(keys: State<'_, ai::AppKeys>, provider: String) -> Result<bool, AppError> {
    let keys = keys.0.clone();
    blocking(move || ai::delete_api_key(keys.as_ref(), &provider)).await
}

/// For one hosted provider and endpoint: is a key stored, is consent on file.
#[tauri::command(rename_all = "snake_case")]
async fn cloud_state(
    environment: State<'_, AppEnvironment>,
    keys: State<'_, ai::AppKeys>,
    provider: String,
    base_url: String,
) -> Result<ai::CloudState, AppError> {
    let environment = environment.0.clone();
    let keys = keys.0.clone();
    blocking(move || ai::cloud_state(environment.as_ref(), keys.as_ref(), &provider, &base_url))
        .await
}

/// The user accepted the consent screen: page text may go to `provider` at
/// `base_url`. Kept in the app's own file beside config.toml, never in it.
#[tauri::command(rename_all = "snake_case")]
async fn grant_cloud_consent(
    environment: State<'_, AppEnvironment>,
    keys: State<'_, ai::AppKeys>,
    provider: String,
    base_url: String,
) -> Result<ai::CloudState, AppError> {
    let environment = environment.0.clone();
    let keys = keys.0.clone();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    blocking(move || {
        ai::grant(
            &ai::consent_path(environment.as_ref()),
            &provider,
            &base_url,
            &now,
        )?;
        ai::cloud_state(environment.as_ref(), keys.as_ref(), &provider, &base_url)
    })
    .await
}

/// Withdraws that consent; nothing more is sent until it is given again.
#[tauri::command(rename_all = "snake_case")]
async fn revoke_cloud_consent(
    environment: State<'_, AppEnvironment>,
    keys: State<'_, ai::AppKeys>,
    provider: String,
    base_url: String,
) -> Result<ai::CloudState, AppError> {
    let environment = environment.0.clone();
    let keys = keys.0.clone();
    blocking(move || {
        ai::revoke(
            &ai::consent_path(environment.as_ref()),
            &provider,
            &base_url,
        )?;
        ai::cloud_state(environment.as_ref(), keys.as_ref(), &provider, &base_url)
    })
    .await
}

/// The model picker's list for one hosted provider and endpoint, read with
/// the key already in the credential store. The key itself never comes back,
/// and is sent only to the provider's own address or an endpoint the user
/// agreed to. Errors: `invalid_input`, `ai_key_missing`, `ai_key_rejected`,
/// `ai_consent_required`, `ai_endpoint_unreachable`, `ai_model_failed`.
#[tauri::command(rename_all = "snake_case")]
async fn list_cloud_models(
    environment: State<'_, AppEnvironment>,
    keys: State<'_, ai::AppKeys>,
    provider: String,
    base_url: String,
) -> Result<Vec<sift_ai::cloud::CloudModelListing>, AppError> {
    let environment = environment.0.clone();
    let keys = keys.0.clone();
    let provider = blocking(move || {
        ai::picker_provider(
            keys,
            &ai::consent_path(environment.as_ref()),
            &provider,
            &base_url,
        )
    })
    .await?;
    ai::list_cloud_models(provider).await
}

/// What the configured hosted model allows today: `daily_free` (an
/// OpenRouter `:free` model, from its key route), `paid`, or `unknown`.
/// Never an error a scan has to handle.
#[tauri::command(rename_all = "snake_case")]
async fn cloud_quota(
    environment: State<'_, AppEnvironment>,
    keys: State<'_, ai::AppKeys>,
) -> Result<ai::CloudQuota, AppError> {
    let environment = environment.0.clone();
    let keys = keys.0.clone();
    let step = blocking(move || {
        let settings = sift_store::config::load_settings_or_default(None, environment.as_ref())
            .0
            .ai;
        Ok(ai::prepare_quota(
            settings.as_ref(),
            keys,
            &ai::consent_path(environment.as_ref()),
        ))
    })
    .await?;
    Ok(ai::finish_quota(step, chrono::Utc::now()).await)
}

/// Idempotent; the run still ends with `run_finished { interrupted }`.
#[tauri::command(rename_all = "snake_case")]
fn cancel_job(jobs: State<'_, AppJobs>, job_id: String) -> Result<(), AppError> {
    jobs.0.cancel(&job_id);
    Ok(())
}

/// For a window that reloaded mid-job: every event so far, then live, of
/// whichever kind the job sends (scan events, or install events).
/// Errors: `not_found`.
#[tauri::command(rename_all = "snake_case")]
fn attach_job(
    jobs: State<'_, AppJobs>,
    job_id: String,
    on_event: Channel<serde_json::Value>,
) -> Result<(), AppError> {
    jobs.0.attach(&job_id, Box::new(on_event))
}

/// The license notice to show before a download. Its `notice_id` is a new
/// random token each call; only the latest one can start a download.
#[tauri::command(rename_all = "snake_case")]
async fn browser_license_notice(
    environment: State<'_, AppEnvironment>,
    notices: State<'_, browser::Notices>,
) -> Result<browser::LicenseNoticeView, AppError> {
    let environment = environment.0.clone();
    let config = blocking(move || {
        browser::install_config(environment.as_ref()).map_err(browser::install_error)
    })
    .await?;
    notices.issue(&config)
}

/// Download, verify and unpack the pinned browser as a `browser_install`
/// job, streaming `InstallEvent`s; resolves when it ends. Errors:
/// `browser_consent_required` (not the last notice shown, which each attempt
/// uses up), `browser_download_failed`, `browser_verification_failed`
/// (possible tampering: deleted, not retried elsewhere),
/// `browser_unsupported_platform`, `cancelled`, `busy`, and `invalid_input`
/// while `CLOAKBROWSER_BINARY_PATH` is set.
#[tauri::command(rename_all = "snake_case")]
async fn install_browser(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    notices: State<'_, browser::Notices>,
    accepted_notice_id: String,
    on_event: Channel<browser::InstallEvent>,
) -> Result<browser::BrowserState, AppError> {
    let (config, accepted) =
        browser::precheck_install(environment.0.as_ref(), &notices, &accepted_notice_id)?;
    let current = browser::state_of(&config);
    if current.state == browser::BrowserStateKind::Installed {
        return Ok(current);
    }
    let started_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let run = jobs::accept_install(
        jobs.0.clone(),
        config,
        accepted,
        Box::new(on_event),
        started_at,
    )?;
    tauri::async_runtime::spawn(run).await.map_err(|error| {
        AppError::new(ErrorCode::Internal, "Something went wrong in the engine.")
            .with_detail(error.to_string())
    })?
}

/// Calibrate the named sites (all of them when none are named) as a
/// `calibration` job in the one slot, streaming `CalibrationEvent`s; answers
/// with the job id at once. Absent values come from config (concurrency,
/// nsfw) or the 30-second default (timeout). Refused before anything
/// starts: `busy`, `invalid_input`, `proxy_invalid`, `manifest_unavailable`.
/// Stopped with `cancel_job`; every site saved before the stop is kept.
#[tauri::command(rename_all = "snake_case")]
async fn start_calibration(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    sites: Option<Vec<String>>,
    concurrency: Option<i64>,
    timeout: Option<f64>,
    nsfw: Option<bool>,
    on_event: Channel<sift_scan::calibrate::CalibrationEvent>,
) -> Result<JobStarted, AppError> {
    let environment = environment.0.clone();
    let jobs = jobs.0.clone();
    let started_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    let scan_env = blocking(move || Ok(ai::scan_environment(environment.as_ref()))).await?;
    let request = sift_scan::calibrate::CalibrationRequest {
        sites,
        concurrency,
        timeout,
        nsfw,
    };
    let (started, run) =
        jobs::accept_calibration(jobs, scan_env, request, Box::new(on_event), started_at)?;
    tauri::async_runtime::spawn(run);
    Ok(started)
}

/// Delete the downloaded browser (the UI confirms first; the copy is
/// shared with the Python install). Refused while a job runs and while
/// `CLOAKBROWSER_BINARY_PATH` is set.
#[tauri::command(rename_all = "snake_case")]
async fn remove_browser(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
) -> Result<browser::BrowserState, AppError> {
    if jobs.0.is_busy() {
        return Err(AppError::new(
            ErrorCode::Busy,
            "Something is running that may use the browser. Remove it after it finishes.",
        ));
    }
    let environment = environment.0.clone();
    blocking(move || browser::remove(environment.as_ref())).await
}

/// The window registers here once; closing it during a scan then sends one
/// `QuitRequest` instead of closing. The latest registration wins (a
/// reloaded window registers again).
#[tauri::command(rename_all = "snake_case")]
fn watch_quit(gate: State<'_, QuitGate>, on_event: Channel<QuitRequest>) -> Result<(), AppError> {
    *gate
        .watcher
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(on_event);
    Ok(())
}

/// The window registers here once; clicking the "Scan finished" notification
/// then sends one message, and the window goes to the Scan screen.
#[tauri::command(rename_all = "snake_case")]
fn watch_alert(alerts: State<'_, alert::Alerts>, on_event: Channel<()>) -> Result<(), AppError> {
    alerts.watch(on_event);
    Ok(())
}

/// The window said "Stop and quit": cancel the scan, wait for its
/// `run_finished` (at most `jobs::QUIT_WAIT`), then exit.
#[tauri::command(rename_all = "snake_case")]
fn quit_app<R: Runtime>(
    app: AppHandle<R>,
    gate: State<'_, QuitGate>,
    jobs: State<'_, AppJobs>,
) -> Result<(), AppError> {
    gate.confirmed.store(true, Ordering::SeqCst);
    stop_then_exit(app, jobs.0.clone());
    Ok(())
}

fn stop_then_exit<R: Runtime>(app: AppHandle<R>, jobs: Arc<Jobs>) {
    std::thread::spawn(move || {
        let _ = jobs.cancel_and_wait(jobs::QUIT_WAIT);
        app.exit(0);
    });
}

/// `CloseRequested` during a scan: hold the close and ask the window. With
/// no window listening (it never registered), stop the scan and quit, as
/// the window's "Stop and quit" would.
fn on_close_requested<R: Runtime>(window: &tauri::Window<R>, api: &tauri::CloseRequestApi) {
    let jobs = window.state::<AppJobs>().0.clone();
    let gate = window.state::<QuitGate>();
    let Some(active) = jobs.active() else {
        return;
    };
    if gate.confirmed.load(Ordering::SeqCst) {
        return;
    }
    api.prevent_close();
    let asked = gate
        .watcher
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|watcher| {
            watcher
                .send(QuitRequest {
                    username: active.username.clone(),
                })
                .is_ok()
        });
    if !asked {
        gate.confirmed.store(true, Ordering::SeqCst);
        stop_then_exit(window.app_handle().clone(), jobs);
    }
}

#[tauri::command(rename_all = "snake_case")]
async fn list_usernames(
    environment: State<'_, AppEnvironment>,
) -> Result<Vec<UsernameListing>, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::usernames(environment.as_ref())).await
}

#[tauri::command(rename_all = "snake_case")]
async fn get_record(
    environment: State<'_, AppEnvironment>,
    username: String,
) -> Result<RecordView, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    blocking(move || commands::record(environment.as_ref(), &username, hash.as_deref())).await
}

#[tauri::command(rename_all = "snake_case")]
async fn get_extractions(
    environment: State<'_, AppEnvironment>,
    username: String,
) -> Result<Vec<SiteExtraction>, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    blocking(move || commands::extractions(environment.as_ref(), &username, hash.as_deref())).await
}

/// Rust opens the Save dialog (Documents, `<user>-<timestamp>.<ext>`) and
/// writes the file; the window never gets file access. The dialog asks before
/// replacing an existing file. `format` is `json` (the default) or `txt`.
/// JSON carries the analysis counts under the current contract hash
/// (byte-equal to `show --json`); the text list needs no hash.
#[tauri::command(rename_all = "snake_case")]
async fn export_record<R: Runtime>(
    window: WebviewWindow<R>,
    environment: State<'_, AppEnvironment>,
    username: String,
    format: Option<ExportFormat>,
) -> Result<ExportResult, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    let format = format.unwrap_or_default();
    let record = blocking(move || {
        commands::export_record_for(environment.as_ref(), &username, format, hash.as_deref())
    })
    .await?;

    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let file_name = commands::export_file_name_as(record.username(), &stamp, format);
    let documents = window.path().document_dir().ok();
    let chosen = blocking(move || {
        let mut dialog = rfd::FileDialog::new()
            .set_title(format!("Export {}", format.filter_name()))
            .set_file_name(file_name)
            .add_filter(format.filter_name(), &[format.extension()])
            .set_parent(&window);
        if let Some(folder) = documents {
            dialog = dialog.set_directory(folder);
        }
        Ok(dialog.save_file())
    })
    .await?;

    let Some(path) = chosen else {
        return Ok(ExportResult::Cancelled { cancelled: true });
    };
    blocking(move || {
        commands::write_export_as(&path, &record, format)?;
        Ok(ExportResult::Written {
            path: path.to_string_lossy().into_owned(),
        })
    })
    .await
}

/// http/https only, checked by `commands::validate_external_url` (no
/// user-info, no control characters, length cap), then opened in the default
/// browser as the parsed URL's normalised string, never the raw input.
/// Errors: `invalid_input`.
#[tauri::command(rename_all = "snake_case")]
async fn open_external(url: String) -> Result<(), AppError> {
    let parsed = commands::validate_external_url(&url)?;
    blocking(move || {
        tauri_plugin_opener::open_url(parsed.as_str(), None::<&str>).map_err(|error| {
            AppError::new(
                ErrorCode::Internal,
                "The link could not be opened in your browser.",
            )
            .with_detail(error.to_string())
        })
    })
    .await
}

/// Shows the database or the settings file in Explorer. The window names
/// which; the path is the engine's.
#[tauri::command(rename_all = "snake_case")]
async fn reveal_path(
    environment: State<'_, AppEnvironment>,
    which: RevealTarget,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || {
        let opened = match commands::reveal_action(environment.as_ref(), which)? {
            RevealAction::Select(path) => tauri_plugin_opener::reveal_item_in_dir(&path),
            RevealAction::OpenFolder(folder) => {
                tauri_plugin_opener::open_path(&folder, None::<&str>)
            }
        };
        opened.map_err(|error| {
            AppError::new(ErrorCode::Internal, "Explorer could not be opened.")
                .with_detail(error.to_string())
        })
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
async fn list_cases(environment: State<'_, AppEnvironment>) -> Result<Vec<CaseSummary>, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    blocking(move || commands::cases(environment.as_ref(), hash.as_deref())).await
}

#[tauri::command(rename_all = "snake_case")]
async fn list_sites() -> Result<Vec<SiteInfo>, AppError> {
    blocking(commands::sites).await
}

#[tauri::command(rename_all = "snake_case")]
async fn shared_facts(environment: State<'_, AppEnvironment>) -> Result<Vec<SharedFact>, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::shared(environment.as_ref())).await
}

/// Reads the settings file; never writes or creates it.
#[tauri::command(rename_all = "snake_case")]
async fn get_settings(environment: State<'_, AppEnvironment>) -> Result<SettingsView, AppError> {
    let environment = environment.0.clone();
    blocking(move || Ok(commands::settings(environment.as_ref()))).await
}

/// Merges `patch` (dotted keys; `null` = default) into config.toml. Errors:
/// `invalid_input` (names the key), `config_unreadable`,
/// `config_newer_version`, `config_save_failed`.
#[tauri::command(rename_all = "snake_case")]
async fn save_settings(
    environment: State<'_, AppEnvironment>,
    patch: serde_json::Map<String, serde_json::Value>,
) -> Result<SettingsView, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::save_settings(environment.as_ref(), &patch)).await
}

/// Writes only `[ai]`, by the same merge.
#[tauri::command(rename_all = "snake_case")]
async fn ai_save(
    environment: State<'_, AppEnvironment>,
    model: String,
    base_url: String,
    models_dir: Option<String>,
    server_binary: Option<String>,
    temperature: Option<f64>,
    provider: Option<String>,
) -> Result<SettingsView, AppError> {
    let environment = environment.0.clone();
    let request = AiSaveRequest {
        model,
        base_url,
        models_dir,
        server_binary,
        temperature,
        provider,
    };
    blocking(move || commands::ai_save(environment.as_ref(), &request)).await
}

/// Deletes a username and all its rows in one transaction. Errors:
/// `not_found`, `database_unavailable`, `busy` while a scan runs.
#[tauri::command(rename_all = "snake_case")]
async fn delete_username(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    username: String,
) -> Result<DeleteResult, AppError> {
    if jobs.0.is_busy() {
        return Err(AppError::new(
            ErrorCode::Busy,
            "A scan is running. Delete the username after it finishes.",
        ));
    }
    let environment = environment.0.clone();
    blocking(move || commands::delete(environment.as_ref(), &username)).await
}

/// Everyone in the database: usernames grouped by hand into people.
#[tauri::command(rename_all = "snake_case")]
async fn list_people(
    environment: State<'_, AppEnvironment>,
) -> Result<Vec<PersonSummary>, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::people(environment.as_ref())).await
}

/// One person: their usernames, and those records put together. Errors:
/// `not_found`, `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn get_person(
    environment: State<'_, AppEnvironment>,
    name: String,
) -> Result<PersonView, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    blocking(move || commands::person(environment.as_ref(), &name, hash.as_deref())).await
}

/// `get_extractions` across a person's usernames, each page marked with its
/// username.
#[tauri::command(rename_all = "snake_case")]
async fn get_person_extractions(
    environment: State<'_, AppEnvironment>,
    name: String,
) -> Result<Vec<SiteExtraction>, AppError> {
    let environment = environment.0.clone();
    let hash = commands::contract_hash();
    blocking(move || commands::person_extractions(environment.as_ref(), &name, hash.as_deref()))
        .await
}

/// Pairs of usernames whose stored pages point at each other. Read-only:
/// nothing is ever linked without the user.
#[tauri::command(rename_all = "snake_case")]
async fn suggest_links(
    environment: State<'_, AppEnvironment>,
) -> Result<Vec<LinkSuggestion>, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::suggested_links(environment.as_ref())).await
}

/// Groups stored usernames into a new person, all or none, and answers the
/// name as stored. Allowed while a job runs, as every write on people is
/// (except below). Errors: `invalid_input` (the name, or a username that is
/// in another person), `not_found`, `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn create_person(
    environment: State<'_, AppEnvironment>,
    name: String,
    usernames: Vec<String>,
) -> Result<String, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::create_person(environment.as_ref(), &name, &usernames)).await
}

/// `busy` while this person's profile is being built: it would be stored
/// under a name that no longer exists.
fn refuse_while_building(jobs: &Jobs, name: &str) -> Result<(), AppError> {
    let building = jobs
        .active()
        .is_some_and(|job| job.person && job.username.as_deref() == Some(name));
    if building {
        return Err(AppError::new(
            ErrorCode::Busy,
            "This person's profile is being built. Wait for it to finish, or stop it first.",
        ));
    }
    Ok(())
}

/// Answers the new name as stored. Errors: `invalid_input`, `not_found`,
/// `busy`, `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn rename_person(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    name: String,
    new_name: String,
) -> Result<String, AppError> {
    refuse_while_building(&jobs.0, &name)?;
    let environment = environment.0.clone();
    blocking(move || commands::rename_person(environment.as_ref(), &name, &new_name)).await
}

/// Removes the group and its combined profile, never a username or a scan;
/// answers the usernames it held. Errors: `not_found`, `busy`,
/// `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn delete_person(
    environment: State<'_, AppEnvironment>,
    jobs: State<'_, AppJobs>,
    name: String,
) -> Result<Vec<String>, AppError> {
    refuse_while_building(&jobs.0, &name)?;
    let environment = environment.0.clone();
    blocking(move || commands::delete_person(environment.as_ref(), &name)).await
}

/// Adds stored usernames to a person, all or none. Errors as
/// `create_person`.
#[tauri::command(rename_all = "snake_case")]
async fn link_usernames(
    environment: State<'_, AppEnvironment>,
    name: String,
    usernames: Vec<String>,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::link_usernames(environment.as_ref(), &name, &usernames)).await
}

/// Takes a username out of a person. Its scans stay. Errors: `not_found`,
/// `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn unlink_username(
    environment: State<'_, AppEnvironment>,
    name: String,
    username: String,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::unlink_username(environment.as_ref(), &name, &username)).await
}

/// Says whose an account is (`theirs`, `unsure`, `not_them`), or with null
/// goes back to the automatic decision. As every correction it applies at
/// once, survives rebuilds and rescans, and is allowed while a job runs.
/// Errors: `not_found`, `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn set_account_state(
    environment: State<'_, AppEnvironment>,
    username: String,
    site_name: String,
    state: Option<AccountState>,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || {
        commands::set_account_state(environment.as_ref(), &username, &site_name, state)
    })
    .await
}

/// Leaves a fact out of these usernames' profiles, all or none. Errors:
/// `not_found`, `database_unavailable`.
#[tauri::command(rename_all = "snake_case")]
async fn remove_fact(
    environment: State<'_, AppEnvironment>,
    usernames: Vec<String>,
    field: String,
    value: String,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::remove_fact(environment.as_ref(), &usernames, &field, &value)).await
}

/// Puts a removed fact back. Errors as `remove_fact`.
#[tauri::command(rename_all = "snake_case")]
async fn restore_fact(
    environment: State<'_, AppEnvironment>,
    usernames: Vec<String>,
    field: String,
    value: String,
) -> Result<(), AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::restore_fact(environment.as_ref(), &usernames, &field, &value)).await
}

#[tauri::command(rename_all = "snake_case")]
async fn get_calibrations(
    environment: State<'_, AppEnvironment>,
) -> Result<Vec<CalibrationRow>, AppError> {
    let environment = environment.0.clone();
    blocking(move || commands::calibrations(environment.as_ref(), sift_app::unix_now())).await
}

/// Every command the window may call. Keep in step with `COMMANDS` in
/// build.rs, `capabilities/main.json` and `NATIVE_COMMANDS` in
/// src/lib/api/client.ts.
macro_rules! app_commands {
    ($($extra:ident),*) => {
        tauri::generate_handler![
            app_status,
            check_update,
            list_usernames,
            get_record,
            get_extractions,
            export_record,
            open_external,
            reveal_path,
            list_cases,
            list_sites,
            shared_facts,
            get_settings,
            get_calibrations,
            save_settings,
            ai_save,
            delete_username,
            plan_scan,
            start_scan,
            cancel_job,
            attach_job,
            watch_quit,
            watch_alert,
            title_bar::watch_window,
            title_bar::window_action,
            title_bar::place_maximize_button,
            quit_app,
            build_profile,
            ai_discover,
            ai_setup_close,
            pick_folder,
            pick_file,
            set_api_key,
            has_api_key,
            delete_api_key,
            cloud_state,
            grant_cloud_consent,
            revoke_cloud_consent,
            list_cloud_models,
            cloud_quota,
            browser_license_notice,
            install_browser,
            remove_browser,
            start_calibration,
            list_people,
            get_person,
            get_person_extractions,
            suggest_links,
            create_person,
            rename_person,
            delete_person,
            link_usernames,
            unlink_username,
            set_account_state,
            remove_fact,
            restore_fact
            $(, $extra)*
        ]
    };
}

/// Copy the database and settings out of the old `sherlock` folder before
/// anything opens them (sift_store::migrate). A failure only means the old
/// files keep being read in place, so it is reported and never fatal.
fn migrate_legacy_data() {
    use sift_store::migrate::{Migration, migrate_legacy_data};
    let outcome = migrate_legacy_data(&ProcessEnvironment);
    for (what, result) in [("database", outcome.database), ("settings", outcome.config)] {
        match result {
            Ok(Migration::Copied { from, to }) => {
                eprintln!(
                    "sift-osint: copied {what} {} to {}",
                    from.display(),
                    to.display()
                );
            }
            Ok(Migration::NotNeeded) => {}
            Err(error) => {
                eprintln!(
                    "sift-osint: could not copy the old {what}, still using it in place: {error}"
                );
            }
        }
    }
}

pub fn run() {
    migrate_legacy_data();
    tauri::Builder::default()
        .manage(AppEnvironment::process())
        .manage(AppJobs(Arc::new(Jobs::default())))
        .manage(QuitGate::default())
        .manage(alert::Alerts::default())
        .manage(title_bar::TitleBar::default())
        .manage(ai::SetupServer::default())
        .manage(ai::AppKeys::os())
        .manage(browser::Notices::default())
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => on_close_requested(window, api),
            tauri::WindowEvent::Focused(focused) => {
                window.state::<alert::Alerts>().set_in_use(*focused);
                window.state::<title_bar::TitleBar>().set_focused(*focused);
                if *focused {
                    alert::clear(window.app_handle());
                }
            }
            tauri::WindowEvent::Resized(_) => title_bar::on_resized(window),
            _ => {}
        })
        .setup(|app| {
            // The page's own title bar can move the window on Windows only.
            #[cfg(not(windows))]
            if let Some(window) = app.get_webview_window("main") {
                window.set_decorations(true)?;
            }
            #[cfg(windows)]
            let _ = app;
            Ok(())
        })
        .invoke_handler(app_commands!())
        .build(tauri::generate_context!())
        .expect("error while building sift-osint")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                alert::clear(app);
                stop_setup_server(app);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use tauri::ipc::{CallbackFn, InvokeBody};
    use tauri::test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder};
    use tauri::webview::InvokeRequest;

    /// Registered with the handler but NOT listed in build.rs.
    #[tauri::command]
    fn probe_unlisted() -> &'static str {
        "this must never be reachable"
    }

    fn request(cmd: &str, body: serde_json::Value) -> InvokeRequest {
        InvokeRequest {
            cmd: cmd.into(),
            callback: CallbackFn(0),
            error: CallbackFn(1),
            // The app's own origin: WebView2 serves it over http on Windows,
            // the other platforms use the custom scheme.
            url: if cfg!(windows) {
                "http://tauri.localhost"
            } else {
                "tauri://localhost"
            }
            .parse()
            .expect("valid url"),
            body: InvokeBody::Json(body),
            headers: Default::default(),
            invoke_key: INVOKE_KEY.to_string(),
        }
    }

    /// A mock app whose commands see a scratch environment: no database and no
    /// config, never the user's real ones.
    fn mock_window(
        dir: &tempfile::TempDir,
    ) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
        let environment: HashMap<String, String> = HashMap::from([
            (
                "SIFT_DB".to_owned(),
                dir.path().join("absent.db").to_string_lossy().into_owned(),
            ),
            (
                "SIFT_CONFIG".to_owned(),
                dir.path()
                    .join("absent.toml")
                    .to_string_lossy()
                    .into_owned(),
            ),
            // A scratch browser cache, never the user's ~/.cloakbrowser.
            (
                "CLOAKBROWSER_CACHE_DIR".to_owned(),
                dir.path().join("browser").to_string_lossy().into_owned(),
            ),
        ]);
        let app = mock_builder()
            .manage(AppEnvironment(Arc::new(environment)))
            .manage(AppJobs(Arc::new(Jobs::default())))
            .manage(QuitGate::default())
            .manage(alert::Alerts::default())
            .manage(title_bar::TitleBar::default())
            .manage(ai::SetupServer::default())
            .manage(ai::AppKeys(Arc::new(sift_ai::MemoryKeyStore::new())))
            .manage(browser::Notices::default())
            .invoke_handler(app_commands!(probe_unlisted))
            .build(tauri::generate_context!())
            .expect("app builds");
        let webview = match app.get_webview_window("main") {
            Some(window) => window,
            None => tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
                .build()
                .expect("window builds"),
        };
        (app, webview)
    }

    fn refused_by_acl(error: &serde_json::Value) -> bool {
        let text = error.to_string();
        text.contains("not allowed") || text.contains("denied")
    }

    /// Listing commands in build.rs makes an unlisted one uncallable, through
    /// the app's real capabilities -- and the listed ones still answer.
    #[test]
    fn only_listed_commands_are_callable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_app, webview) = mock_window(&dir);

        for (cmd, body) in [
            ("app_status", json!({})),
            ("list_usernames", json!({})),
            ("get_record", json!({"username": "someone"})),
            ("get_extractions", json!({"username": "someone"})),
            ("list_cases", json!({})),
            ("list_sites", json!({})),
            ("shared_facts", json!({})),
            ("list_people", json!({})),
            ("suggest_links", json!({})),
            ("get_person_extractions", json!({"name": "Someone"})),
            ("get_settings", json!({})),
            ("get_calibrations", json!({})),
            // Writes into the scratch config, never the user's.
            ("save_settings", json!({"patch": {"output.theme": "nord"}})),
            (
                "ai_save",
                json!({"model": "m", "base_url": "http://127.0.0.1:8080"}),
            ),
            // Read-only: the scratch database does not exist and stays so.
            (
                "plan_scan",
                json!({"username": "someone", "analyse": false}),
            ),
            ("cancel_job", json!({"job_id": "nothing-running"})),
            ("watch_alert", json!({"on_event": "__CHANNEL__:6"})),
            ("watch_window", json!({"on_event": "__CHANNEL__:8"})),
            ("window_action", json!({"action": "toggle_maximize"})),
            (
                "place_maximize_button",
                json!({"place": {"right": 46, "top": 0, "width": 46, "height": 37.5}}),
            ),
            ("ai_setup_close", json!({})),
            // Off in the scratch settings, so nothing is asked.
            ("check_update", json!({"manual": false})),
            // The memory key store and the scratch config dir, never the real ones.
            ("set_api_key", json!({"provider": "groq", "api_key": "k"})),
            ("has_api_key", json!({"provider": "groq"})),
            ("delete_api_key", json!({"provider": "groq"})),
            (
                "cloud_state",
                json!({"provider": "groq", "base_url": "https://api.groq.com/openai/v1"}),
            ),
            (
                "grant_cloud_consent",
                json!({"provider": "groq", "base_url": "https://api.groq.com/openai/v1"}),
            ),
            (
                "revoke_cloud_consent",
                json!({"provider": "groq", "base_url": "https://api.groq.com/openai/v1"}),
            ),
            // No hosted model configured in the scratch config: no network.
            ("cloud_quota", json!({})),
            // No network: a notice is minted locally; nothing to remove.
            ("browser_license_notice", json!({})),
            ("remove_browser", json!({})),
        ] {
            let answer = get_ipc_response(&webview, request(cmd, body));
            assert!(answer.is_ok(), "{cmd} should be allowed: {answer:?}");
        }

        // Listed, and answered with the command's own error value -- proof it
        // ran, without opening a browser, Explorer or a dialog.
        let answer = get_ipc_response(
            &webview,
            request("open_external", json!({"url": "javascript:alert(1)"})),
        );
        let error = answer.expect_err("refused by validation");
        assert_eq!(error["code"], "invalid_input", "{error}");

        let answer = get_ipc_response(
            &webview,
            request("export_record", json!({"username": "someone"})),
        );
        let error = answer.expect_err("no database");
        assert_eq!(error["code"], "not_found", "{error}");

        let answer = get_ipc_response(
            &webview,
            request(
                "export_record",
                json!({"username": "someone", "format": "txt"}),
            ),
        );
        let error = answer.expect_err("no database");
        assert_eq!(error["code"], "not_found", "{error}");

        let answer = get_ipc_response(
            &webview,
            request("delete_username", json!({"username": "someone"})),
        );
        let error = answer.expect_err("no database");
        assert_eq!(error["code"], "not_found", "{error}");

        for (cmd, body) in [
            ("get_person", json!({"name": "Someone"})),
            (
                "create_person",
                json!({"name": "Someone", "usernames": ["someone"]}),
            ),
            (
                "rename_person",
                json!({"name": "Someone", "new_name": "Other"}),
            ),
            ("delete_person", json!({"name": "Someone"})),
            (
                "link_usernames",
                json!({"name": "Someone", "usernames": ["a"]}),
            ),
            (
                "unlink_username",
                json!({"name": "Someone", "username": "a"}),
            ),
            (
                "set_account_state",
                json!({"username": "a", "site_name": "GitHub", "state": "not_them"}),
            ),
            (
                "remove_fact",
                json!({"usernames": ["a"], "field": "bio", "value": "x"}),
            ),
            (
                "restore_fact",
                json!({"usernames": ["a"], "field": "bio", "value": "x"}),
            ),
        ] {
            let error = get_ipc_response(&webview, request(cmd, body)).expect_err("no database");
            assert_eq!(error["code"], "not_found", "{cmd}: {error}");
        }

        let answer = get_ipc_response(
            &webview,
            request("save_settings", json!({"patch": {"scan.timeout": 0}})),
        );
        let error = answer.expect_err("invalid");
        assert_eq!(error["code"], "invalid_input", "{error}");

        let answer = get_ipc_response(&webview, request("reveal_path", json!({"which": "C:/"})));
        let error = answer.expect_err("a path is not a target");
        assert!(
            !refused_by_acl(&error),
            "reveal_path must be allowed: {error}"
        );

        // Listed: answered with the command's own error, not the ACL's.
        let answer = get_ipc_response(
            &webview,
            request(
                "attach_job",
                json!({"job_id": "nothing-running", "on_event": "__CHANNEL__:7"}),
            ),
        );
        let error = answer.expect_err("no such job");
        assert!(
            !refused_by_acl(&error),
            "attach_job must be allowed: {error}"
        );
        let answer = get_ipc_response(
            &webview,
            request(
                "start_scan",
                json!({
                    "request": {"username": "someone", "anchors": [{"field": "email", "value": "a@b.c"}]},
                    "on_event": "__CHANNEL__:8"
                }),
            ),
        );
        let error = answer.expect_err("anchors need analyse");
        assert_eq!(error["code"], "invalid_input", "{error}");
        assert!(
            !dir.path().join("absent.db").exists(),
            "nothing was created"
        );

        // Listed; refused before any network: no key in the memory store.
        let error = get_ipc_response(
            &webview,
            request(
                "list_cloud_models",
                json!({"provider": "groq", "base_url": "https://api.groq.com/openai/v1"}),
            ),
        )
        .expect_err("no key stored");
        assert_eq!(error["code"], "ai_key_missing", "{error}");

        // Listed, refused by their own validation: no dialog opens, no job starts.
        for (cmd, body) in [
            ("pick_folder", json!({"purpose": "anything"})),
            ("pick_file", json!({"purpose": "anything"})),
            (
                "build_profile",
                json!({"username": " ", "on_event": "__CHANNEL__:9"}),
            ),
            (
                "start_calibration",
                json!({"timeout": 0, "on_event": "__CHANNEL__:11"}),
            ),
        ] {
            let error = get_ipc_response(&webview, request(cmd, body)).expect_err(cmd);
            assert_eq!(error["code"], "invalid_input", "{cmd}: {error}");
        }

        // Listed; refused by the consent check before any network.
        let error = get_ipc_response(
            &webview,
            request(
                "install_browser",
                json!({"accepted_notice_id": "made-up", "on_event": "__CHANNEL__:10"}),
            ),
        )
        .expect_err("not the notice shown");
        assert_eq!(error["code"], "browser_consent_required", "{error}");
        assert!(
            !dir.path().join("browser").exists(),
            "nothing was downloaded"
        );

        let denied = get_ipc_response(&webview, request("probe_unlisted", json!({})));
        let error = denied.expect_err("an unlisted command must be refused");
        println!("refusal for an unlisted command: {error}");
        assert!(refused_by_acl(&error), "unexpected refusal: {error}");

        // No plugin is registered or permitted: a plugin command is refused too.
        let denied = get_ipc_response(
            &webview,
            request(
                "plugin:opener|open_url",
                json!({"url": "https://example.com"}),
            ),
        );
        assert!(denied.is_err(), "plugin commands must be refused");
    }

    #[test]
    fn status_reads_the_managed_environment() {
        let dir = tempfile::tempdir().expect("tempdir");
        let (_app, webview) = mock_window(&dir);
        let body = get_ipc_response(&webview, request("app_status", json!({}))).expect("status");
        let status: serde_json::Value = body.deserialize().expect("json");
        assert_eq!(status["database"]["state"], "missing");
        assert_eq!(status["first_run"], true);
        assert_eq!(status["capabilities"]["ai"], true);
        assert_eq!(status["capabilities"]["scan"], true);
        assert_eq!(status["capabilities"]["calibration"], true);
        assert!(status["active_job"].is_null());
        assert!(
            status["paths"]["database"]
                .as_str()
                .is_some_and(|path| path.ends_with("absent.db"))
        );
    }
}
