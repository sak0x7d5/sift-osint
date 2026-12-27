//! `BrowserEngine`: the Rust counterpart of `playwright_engine.PlaywrightEngine`.
//!
//! Same surface, so the later wiring phase can stay transport-agnostic:
//! [`BrowserEngine::FIXED_TRANSPORT`] (None: the scan decides per site),
//! [`BrowserEngine::get_request_fn`], [`BrowserEngine::fetch_with_page`] and
//! [`BrowserEngine::fetch_with_api`].
//!
//! What it does to the browser is limited to what Playwright measurably does
//! for the Python engine; nothing is added for "stealth". The stealth lives in
//! the patched binary, and extra CDP domains or injected scripts can
//! themselves be detection signals. Per tab, on top of chromiumoxide's own
//! attach sequence (Page, Runtime, Network, Log, Performance, lifecycle events,
//! auto-attach, and a utility world -- the same set Playwright enables apart
//! from Performance), this sends exactly:
//!
//! - `Emulation.setDeviceMetricsOverride` 1280x720 -- Playwright's default
//!   context viewport (measured: `innerWidth/innerHeight` = 1280x720, while
//!   `screen` stays what the binary reports, 1920x1080), orientation
//!   `landscape-primary`/0; plus `Browser.setWindowBounds` to viewport + frame,
//!   which Playwright also does (measured `outerWidth/Height` 1296x808).
//! - `Emulation.setFocusEmulationEnabled(true)` -- Playwright does this; it is
//!   why `document.hasFocus()` is true under the Python engine.
//! - `Network.setExtraHTTPHeaders`, only when the site rule has headers.
//!
//! chromiumoxide's own viewport emulation is switched off because it also
//! forces touch emulation on (`maxTouchPoints > 0` on a "Windows desktop"),
//! which Playwright never does.
//!
//! The user agent is never overridden, as the Python engine never overrides it.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use chromiumoxide::Page;
use chromiumoxide::browser::Browser;
use chromiumoxide::cdp::browser_protocol::browser::{
    Bounds, BrowserContextId, CloseParams as BrowserCloseParams, EventDownloadWillBegin,
    GetVersionParams, GetWindowForTargetParams, SetDownloadBehaviorBehavior,
    SetDownloadBehaviorParams, SetWindowBoundsParams,
};
use chromiumoxide::cdp::browser_protocol::emulation::{
    ScreenOrientation, ScreenOrientationType, SetDeviceMetricsOverrideParams,
    SetFocusEmulationEnabledParams,
};
use chromiumoxide::cdp::browser_protocol::network::LoaderId;
use chromiumoxide::cdp::browser_protocol::network::{
    EventLoadingFailed, EventRequestWillBeSent, EventResponseReceived, Headers, ResourceType,
    SetExtraHttpHeadersParams,
};
use chromiumoxide::cdp::browser_protocol::page::{
    EventFrameNavigated, EventLifecycleEvent, EventNavigatedWithinDocument, FrameId,
    NavigateParams, NavigateReturns,
};
use chromiumoxide::cdp::browser_protocol::target::{
    CloseTargetParams, CreateBrowserContextParams, CreateTargetParams, DisposeBrowserContextParams,
    EventTargetCrashed, EventTargetDestroyed, TargetId,
};
use chromiumoxide::cdp::js_protocol::runtime::EvaluateParams;
use chromiumoxide::handler::HandlerConfig;
use futures::StreamExt as _;
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;

use crate::args::{launch_args, random_seed};
use crate::install::{self, DownloadProgress, InstallConfig, LicenseConsent};
use crate::process::BrowserProcess;

/// Startup states, as `BrowserStatus` in the Python engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrowserStatus {
    Installing,
    Starting,
    Ready,
}

pub type StatusCallback = Arc<dyn Fn(BrowserStatus) + Send + Sync>;

/// The browser could not be obtained or started. Distinct from every other
/// failure for the same reason as Python's `BrowserUnavailable`: it is the one
/// the user can act on (the scan has a browser-free transport).
#[derive(Debug, thiserror::Error)]
#[error("browser unavailable: {0}")]
pub struct BrowserUnavailable(pub String);

/// One fetch failed. Always a value: a failed page never takes the browser or
/// any other fetch down with it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("timeout after {0:?}")]
    Timeout(Duration),
    /// Chromium's own navigation error, e.g. `net::ERR_NAME_NOT_RESOLVED`, or
    /// `net::ERR_HTTP_RESPONSE_CODE_FAILURE` for an error status with an empty
    /// body (Playwright raises the same error for it).
    #[error("navigation failed: {0}")]
    Navigation(String),
    #[error("the tab crashed")]
    Crashed,
    #[error("the tab was closed or detached")]
    Detached,
    #[error("the engine is closed")]
    Closed,
    #[error("Unsupported request_method: {0}")]
    UnsupportedMethod(String),
    #[error("request failed: {0}")]
    Request(String),
    #[error("DevTools protocol error: {0}")]
    Cdp(String),
}

/// What the scan reads off a response (the fields `HttpFetchResponse` keeps on
/// the Python side, plus the final URL, which the probe reports).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResponse {
    /// HTTP status of the main document's final response, after redirects.
    pub status: u16,
    pub final_url: String,
    /// Status and URL of every redirect followed, oldest first.
    pub redirects: Vec<(u16, String)>,
    /// For a page fetch: the DOM serialised after `load`, as Playwright's
    /// `page.content()` returns it -- not the raw response body. Empty if the
    /// DOM could not be read, as the Python engine falls back to "".
    pub text: String,
    /// Navigation (or request) time, excluding reading the DOM, as in Python.
    pub elapsed: Duration,
}

/// When a page fetch counts as done: Playwright's `wait_until`. The scan uses
/// `DomContentLoaded` (`PAGE_WAIT_UNTIL` in `sherlock.py`); Playwright's
/// default, and [`BrowserEngine::fetch_with_page`]'s, is `Load`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WaitUntil {
    /// The main document's response arrived and the navigation committed.
    Commit,
    DomContentLoaded,
    #[default]
    Load,
    /// Chromium's own `networkIdle` lifecycle event (no requests for 500ms).
    /// Playwright computes its own from network events; the two agree on
    /// what "idle" means but not on every edge case.
    NetworkIdle,
}

impl WaitUntil {
    /// Playwright's spelling; None (Python's `wait_until=None`) means `Load`.
    pub fn parse(value: Option<&str>) -> Result<Self, String> {
        match value {
            None | Some("load") => Ok(Self::Load),
            Some("domcontentloaded") => Ok(Self::DomContentLoaded),
            Some("networkidle") => Ok(Self::NetworkIdle),
            Some("commit") => Ok(Self::Commit),
            Some(other) => Err(format!(
                "waitUntil: expected one of (load|domcontentloaded|networkidle|commit), got {other}"
            )),
        }
    }

    /// The CDP lifecycle event name, or None for `Commit`.
    fn lifecycle_event(self) -> Option<&'static str> {
        match self {
            Self::Commit => None,
            Self::DomContentLoaded => Some("DOMContentLoaded"),
            Self::Load => Some("load"),
            Self::NetworkIdle => Some("networkIdle"),
        }
    }
}

/// The methods the Python engine maps in `_fn_mapping`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestMethod {
    Get,
    Head,
    Post,
    Put,
}

impl RequestMethod {
    fn as_reqwest(self) -> reqwest::Method {
        match self {
            Self::Get => reqwest::Method::GET,
            Self::Head => reqwest::Method::HEAD,
            Self::Post => reqwest::Method::POST,
            Self::Put => reqwest::Method::PUT,
        }
    }
}

/// A request body, shaped by what Playwright's `data=` accepts. Measured: a
/// string goes out as `application/octet-stream`, a dict JSON-encoded as
/// `application/json`, unless the rule's headers set a content type.
#[derive(Debug, Clone, PartialEq)]
pub enum RequestPayload {
    Text(String),
    Json(serde_json::Value),
    Bytes(Vec<u8>),
}

#[derive(Clone)]
pub struct EngineConfig {
    pub concurrency: usize,
    pub headless: bool,
    /// The proxy *server* string; the Python callers pass `{"server": url}`.
    pub proxy: Option<String>,
    /// Launch this executable instead of resolving the installed one.
    pub executable: Option<PathBuf>,
    pub launch_timeout: Duration,
    /// Extra switches, merged by the wrapper's dedupe-by-key rule.
    pub extra_args: Vec<String>,
    /// The context viewport. Playwright's default is 1280x720.
    pub viewport: Option<(u32, u32)>,
    pub status_callback: Option<StatusCallback>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            concurrency: 30,
            headless: true,
            proxy: None,
            executable: None,
            launch_timeout: Duration::from_secs(30),
            extra_args: Vec::new(),
            viewport: Some((1280, 720)),
            status_callback: None,
        }
    }
}

/// Upper bound on any single protocol call that is not the navigation itself,
/// so a wedged or crashed tab is reported instead of waited on forever.
const CDP_STEP_TIMEOUT: Duration = Duration::from_secs(30);
/// One liveness probe ([`BrowserEngine::is_responsive`]).
const ALIVE_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

/// Window frame around the viewport, as Playwright adds it when it resizes
/// the window. Windows is measured (1296x808 around 1280x720); the Linux and
/// macOS values are Playwright's constants as recalled, not yet measured.
#[cfg(windows)]
const WINDOW_INSETS: (i64, i64) = (16, 88);
#[cfg(target_os = "macos")]
const WINDOW_INSETS: (i64, i64) = (2, 80);
#[cfg(not(any(windows, target_os = "macos")))]
const WINDOW_INSETS: (i64, i64) = (8, 85);

/// Playwright's `page.content()` expression, evaluated (like Playwright) in an
/// isolated world so a page that overrides `XMLSerializer` cannot interfere.
const CONTENT_JS: &str = "(() => { let retVal = ''; \
    if (document.doctype) retVal = new XMLSerializer().serializeToString(document.doctype); \
    if (document.documentElement) retVal += document.documentElement.outerHTML; \
    return retVal; })()";

pub struct BrowserEngine {
    browser: Arc<Browser>,
    handler: JoinHandle<()>,
    context_id: Option<BrowserContextId>,
    sem: Arc<Semaphore>,
    api: reqwest::Client,
    viewport: Option<(u32, u32)>,
    process: Option<BrowserProcess>,
    /// The throwaway profile. Removed only after the browser has exited --
    /// on Windows its files are locked until then.
    profile: Option<ProfileDir>,
    open_tabs: Arc<AtomicUsize>,
    peak_tabs: Arc<AtomicUsize>,
}

impl BrowserEngine {
    /// None: the transport is decided per site, as in `PlaywrightEngine`.
    pub const FIXED_TRANSPORT: Option<&'static str> = None;

    /// Launch with an already-installed binary. Never downloads.
    pub async fn launch(config: EngineConfig) -> Result<Self, BrowserUnavailable> {
        let executable = match &config.executable {
            Some(path) => path.clone(),
            None => {
                let install =
                    InstallConfig::from_env().map_err(|e| BrowserUnavailable(e.to_string()))?;
                install::resolve_installed(&install)
                    .map_err(|e| BrowserUnavailable(e.to_string()))?
                    .ok_or_else(|| {
                        BrowserUnavailable(format!(
                            "CloakBrowser {} is not installed in {}",
                            install.pinned_version(),
                            install.cache_dir.display()
                        ))
                    })?
            }
        };
        Self::start(config, executable).await
    }

    /// Launch, downloading the binary first if it is missing -- which only
    /// happens if `consent` agrees to the license.
    pub async fn launch_with_install(
        config: EngineConfig,
        consent: &dyn LicenseConsent,
        progress: &dyn DownloadProgress,
    ) -> Result<Self, BrowserUnavailable> {
        if config.executable.is_some() {
            return Self::start(config.clone(), config.executable.clone().unwrap()).await;
        }
        let install = InstallConfig::from_env().map_err(|e| BrowserUnavailable(e.to_string()))?;
        if install::resolve_installed(&install)
            .map_err(|e| BrowserUnavailable(e.to_string()))?
            .is_none()
        {
            notify(&config, BrowserStatus::Installing);
        }
        let executable = install::ensure_installed(&install, consent, progress)
            .await
            .map_err(|e| BrowserUnavailable(e.to_string()))?;
        Self::start(config, executable).await
    }

    async fn start(config: EngineConfig, executable: PathBuf) -> Result<Self, BrowserUnavailable> {
        notify(&config, BrowserStatus::Starting);
        let unavailable = |e: &dyn std::fmt::Display| BrowserUnavailable(e.to_string());

        let platform = crate::platform::PlatformTag::current().map_err(|e| unavailable(&e))?;
        // Declared before the process, so on an early return below the process
        // is dropped (killed) first and the directory is removable.
        let profile = ProfileDir(
            tempfile::Builder::new()
                .prefix(PROFILE_PREFIX)
                .tempdir()
                .map_err(|e| unavailable(&e))?
                .keep(),
        );
        let args = launch_args(
            config.headless,
            random_seed(),
            platform.os(),
            &profile.0,
            &config.extra_args,
        );
        let process = BrowserProcess::spawn(&executable, &args, config.launch_timeout)
            .await
            .map_err(|e| unavailable(&e))?;

        let handler_config = HandlerConfig {
            ignore_https_errors: true,
            viewport: None,
            request_timeout: CDP_STEP_TIMEOUT,
            ..HandlerConfig::default()
        };
        let (browser, mut handler) =
            Browser::connect_with_config(process.ws_url().to_string(), handler_config)
                .await
                .map_err(|e| unavailable(&e))?;
        // Individual message errors are logged by chromiumoxide and must not
        // stop the loop: it ends only when the connection does.
        let handler = tokio::spawn(async move { while handler.next().await.is_some() {} });

        let proxy = config.proxy.as_deref().map(normalize_proxy_server);
        let mut params = CreateBrowserContextParams::builder().dispose_on_detach(true);
        if let Some(server) = &proxy {
            // Playwright's rule (`<-loopback>`): Chromium on its own bypasses
            // the proxy for localhost, 127.0.0.1 and [::1]; Playwright removes
            // that implicit bypass so loopback goes through the proxy like
            // everything else. Without it, Rust connected to loopback
            // directly where the Python engine proxied it.
            //
            // SOCKS on this path: Chromium hands a `socks5://` proxy the
            // HOSTNAME (remote DNS) by default -- asserted against a SOCKS
            // stub in the browser test suite rather than assumed.
            params = params
                .proxy_server(server.clone())
                .proxy_bypass_list(PLAYWRIGHT_PROXY_BYPASS);
        }
        let context_id = match tokio::time::timeout(
            CDP_STEP_TIMEOUT,
            browser.create_browser_context(params.build()),
        )
        .await
        {
            Ok(Ok(id)) => id,
            Ok(Err(e)) => return Err(unavailable(&e)),
            Err(_) => {
                return Err(BrowserUnavailable(
                    "creating the browser context timed out".into(),
                ));
            }
        };

        // Downloads: denied (nothing is ever written to disk), but with events
        // on, so a fetch that turns into one can fail at once. Playwright sends
        // this call too, with `allowAndName` into a temp dir instead of `deny`;
        // the page cannot observe the difference.
        let downloads = SetDownloadBehaviorParams {
            behavior: SetDownloadBehaviorBehavior::Deny,
            browser_context_id: Some(context_id.clone()),
            download_path: None,
            events_enabled: Some(true),
        };
        let _ = tokio::time::timeout(CDP_STEP_TIMEOUT, browser.execute(downloads)).await;

        // The API transport reports the browser's own user agent, as
        // Playwright's request context does.
        let user_agent = browser.user_agent().await.map_err(|e| unavailable(&e))?;
        let api = build_api_client(&user_agent, proxy.as_deref()).map_err(|e| unavailable(&e))?;

        notify(&config, BrowserStatus::Ready);
        Ok(Self {
            browser: Arc::new(browser),
            handler,
            context_id: Some(context_id),
            sem: Arc::new(Semaphore::new(config.concurrency.max(1))),
            api,
            viewport: config.viewport,
            process: Some(process),
            profile: Some(profile),
            open_tabs: Arc::new(AtomicUsize::new(0)),
            peak_tabs: Arc::new(AtomicUsize::new(0)),
        })
    }

    /// `get_request_fn`: validate a site rule's method once, up front.
    pub fn get_request_fn(method: &str) -> Result<RequestMethod, FetchError> {
        match method {
            "GET" => Ok(RequestMethod::Get),
            "HEAD" => Ok(RequestMethod::Head),
            "POST" => Ok(RequestMethod::Post),
            "PUT" => Ok(RequestMethod::Put),
            other => Err(FetchError::UnsupportedMethod(other.to_string())),
        }
    }

    /// The most tabs that were ever open at once (for the concurrency test).
    pub fn peak_open_tabs(&self) -> usize {
        self.peak_tabs.load(Ordering::SeqCst)
    }

    /// Every process in the browser's tree that is still alive.
    pub fn process_ids(&self) -> Vec<u32> {
        self.process
            .as_ref()
            .map(|p| p.process_ids())
            .unwrap_or_default()
    }

    /// Whether the browser still answers over CDP: `Browser.getVersion`, twice
    /// at most, each bounded by [`ALIVE_PROBE_TIMEOUT`]. False means the
    /// browser exited or crashed (or stopped answering entirely); a slow
    /// first answer is given a second chance so a busy browser is not taken
    /// for a dead one. Meant for after a fetch failed, never per fetch.
    pub async fn is_responsive(&self) -> bool {
        for _ in 0..2 {
            let probe = self.browser.execute(GetVersionParams::default());
            if matches!(
                tokio::time::timeout(ALIVE_PROBE_TIMEOUT, probe).await,
                Ok(Ok(_))
            ) {
                return true;
            }
        }
        false
    }

    /// The throwaway profile directory; every browser process's command line
    /// names it, which is how the kill test finds escapees outside the job.
    pub fn profile_dir(&self) -> Option<&std::path::Path> {
        self.profile.as_ref().map(|p| p.0.as_path())
    }

    /// New tab, headers, navigate, wait for `load`, read the DOM, close the tab.
    ///
    /// `Ok(None)` mirrors Python's `None`: the navigation produced no document
    /// response (a same-document navigation). `timeout` covers navigation and
    /// load, as Playwright's `goto(timeout=)` does.
    pub async fn fetch_with_page(
        &self,
        url: &str,
        headers: &HashMap<String, String>,
        timeout: Duration,
    ) -> Result<Option<FetchResponse>, FetchError> {
        self.fetch_with_page_until(url, headers, timeout, WaitUntil::Load)
            .await
    }

    /// [`Self::fetch_with_page`], done when `wait_until` says, as
    /// Playwright's `page.goto(wait_until=)`.
    pub async fn fetch_with_page_until(
        &self,
        url: &str,
        headers: &HashMap<String, String>,
        timeout: Duration,
        wait_until: WaitUntil,
    ) -> Result<Option<FetchResponse>, FetchError> {
        let _permit = self.sem.acquire().await.map_err(|_| FetchError::Closed)?;
        let context_id = self.context_id.clone().ok_or(FetchError::Closed)?;

        let page = self.open_tab(context_id).await?;
        let mut tab = TabGuard::new(page.clone(), self.open_tabs.clone(), self.peak_tabs.clone());

        let result = self
            .navigate_and_read(&page, url, headers, timeout, wait_until)
            .await;

        // Closed by target id from the browser session: a crashed tab can no
        // longer answer a command on its own session.
        self.close_target(page.target_id().clone()).await;
        tab.closed();
        result
    }

    /// Open a tab without ever leaking it. `Browser::new_page` creates the
    /// target and then waits for it to be attached and initialised; a timeout
    /// that dropped that future after creation would orphan a tab nobody can
    /// name. So it runs as its own task, and if we stop waiting (timeout, or
    /// this fetch being cancelled) [`PendingTab`] lets it finish and closes the
    /// tab it produced.
    async fn open_tab(&self, context_id: BrowserContextId) -> Result<Page, FetchError> {
        let mut params = CreateTargetParams::new("about:blank");
        params.browser_context_id = Some(context_id);
        let browser = self.browser.clone();
        let mut pending = PendingTab(Some(tokio::spawn(
            async move { browser.new_page(params).await },
        )));
        let handle = pending.0.as_mut().expect("just set");
        match tokio::time::timeout(CDP_STEP_TIMEOUT, handle).await {
            Ok(joined) => {
                pending.0 = None;
                match joined {
                    Ok(Ok(page)) => Ok(page),
                    Ok(Err(e)) => Err(FetchError::Cdp(e.to_string())),
                    Err(e) => Err(FetchError::Cdp(e.to_string())),
                }
            }
            // `pending` drops here with the task still running.
            Err(_) => Err(FetchError::Timeout(CDP_STEP_TIMEOUT)),
        }
    }

    async fn close_target(&self, target_id: TargetId) {
        let close = CloseTargetParams::new(target_id);
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, self.browser.execute(close)).await;
    }

    async fn navigate_and_read(
        &self,
        page: &Page,
        url: &str,
        headers: &HashMap<String, String>,
        timeout: Duration,
        wait_until: WaitUntil,
    ) -> Result<Option<FetchResponse>, FetchError> {
        let done_event = wait_until.lifecycle_event();
        if let Some((width, height)) = self.viewport {
            let metrics = SetDeviceMetricsOverrideParams::builder()
                .width(i64::from(width))
                .height(i64::from(height))
                .device_scale_factor(1.0)
                .mobile(false)
                // Measured under Playwright: ["landscape-primary", 0] for a
                // desktop viewport.
                .screen_orientation(ScreenOrientation::new(
                    ScreenOrientationType::LandscapePrimary,
                    0,
                ))
                .build()
                .map_err(FetchError::Cdp)?;
            step(page.execute(metrics)).await?;

            // Playwright also sizes the window to fit the viewport, which is what
            // `outerWidth/outerHeight` report (measured on Windows: 1296x808 for
            // 1280x720). Best effort: a failure here must not cost the fetch.
            let (dw, dh) = WINDOW_INSETS;
            let window = GetWindowForTargetParams {
                target_id: Some(page.target_id().clone()),
            };
            if let Ok(Ok(win)) =
                tokio::time::timeout(CDP_STEP_TIMEOUT, self.browser.execute(window)).await
            {
                let bounds = Bounds {
                    width: Some(i64::from(width) + dw),
                    height: Some(i64::from(height) + dh),
                    ..Bounds::default()
                };
                let set = SetWindowBoundsParams::new(win.result.window_id, bounds);
                let _ = tokio::time::timeout(CDP_STEP_TIMEOUT, self.browser.execute(set)).await;
            }
        }
        step(page.execute(SetFocusEmulationEnabledParams::new(true))).await?;
        if !headers.is_empty() {
            let value =
                serde_json::to_value(headers).map_err(|e| FetchError::Cdp(e.to_string()))?;
            step(page.execute(SetExtraHttpHeadersParams::new(Headers::new(value)))).await?;
        }

        // Subscribe before navigating: events that arrive while `navigate` is
        // in flight are buffered in these streams, not lost.
        let mut responses = step(page.event_listener::<EventResponseReceived>()).await?;
        let mut lifecycle = step(page.event_listener::<EventLifecycleEvent>()).await?;
        let mut navigated = step(page.event_listener::<EventFrameNavigated>()).await?;
        let mut within_document =
            step(page.event_listener::<EventNavigatedWithinDocument>()).await?;
        let mut crashed = step(self.browser.event_listener::<EventTargetCrashed>()).await?;
        let mut destroyed = step(self.browser.event_listener::<EventTargetDestroyed>()).await?;
        let mut downloads = step(self.browser.event_listener::<EventDownloadWillBegin>()).await?;
        let mut requests = step(page.event_listener::<EventRequestWillBeSent>()).await?;
        // A second subscription to the same event: the navigation reads its
        // own loader from it, the watch below reads failures against it.
        let mut doc_requests = step(page.event_listener::<EventRequestWillBeSent>()).await?;
        let mut failures = step(page.event_listener::<EventLoadingFailed>()).await?;
        // The watch's own view of document responses: which navigation
        // requests got one, and with what status (download vs abort).
        let mut answered = step(page.event_listener::<EventResponseReceived>()).await?;
        let target = page.target_id().clone();
        // A page target's main frame id is its target id.
        let main_frame = FrameId::new(target.inner().clone());

        let start = Instant::now();
        // WHY THE REPLY TO `Page.navigate` IS NOT WAITED FOR. chromiumoxide
        // routes every `Page.navigate` through its own navigation watcher and
        // answers it only once the frame has fired `load` (hard-coded:
        // `NavigationWatcher::until_page_load`). Waiting on it made every
        // fetch wait for `load` whatever `wait_until` said, so a page whose
        // `load` never comes -- an ad or tracker request that never finishes
        // (measured: ADVFN, Genius) -- timed out, where Playwright returns at
        // `DOMContentLoaded`. So the command is sent from its own task and
        // everything is read from events, as Playwright reads it: the loader
        // from the main frame's document request, the status from its
        // response, the commit from `frameNavigated`, and done from the
        // lifecycle event `wait_until` names. The reply still matters in two
        // cases events alone do not cover -- an immediate error, and a
        // same-document navigation -- so it is watched too, never required.
        let mut nav_task = NavTask(Some(tokio::spawn({
            let page = page.clone();
            let url = url.to_string();
            async move {
                page.execute(NavigateParams::new(url))
                    .await
                    .map(|r| r.result)
            }
        })));
        let navigation = async {
            let mut loader: Option<String> = None;
            let mut current_loader: Option<LoaderId> = None;
            let mut document: Option<(u16, String)> = None;
            let mut redirects: Vec<(u16, String)> = Vec::new();
            let mut reply_seen = false;
            let is_main_document = |ev: &EventResponseReceived, loader: &Option<String>| {
                ev.r#type == ResourceType::Document
                    && ev.frame_id.as_ref() == Some(&main_frame)
                    && loader.as_deref() == Some(ev.request_id.inner().as_str())
            };
            let record = |ev: &EventResponseReceived| {
                (
                    u16::try_from(ev.response.status).unwrap_or(0),
                    ev.response.url.clone(),
                )
            };
            loop {
                // `biased`: CDP delivers the request, the response, then the
                // commit, then the lifecycle events. Several can be buffered at
                // once, and an unbiased select picks at random -- it would
                // sometimes see the lifecycle event first and lose the status
                // (measured).
                tokio::select! {
                    biased;
                    Some(ev) = doc_requests.next() => {
                        // A navigation request's requestId equals its
                        // loaderId, and it keeps that id across redirects;
                        // responseReceived fires once, for the final hop.
                        // The first one in the main frame is ours.
                        if loader.is_none()
                            && ev.r#type == Some(ResourceType::Document)
                            && ev.frame_id.as_ref() == Some(&main_frame)
                            && ev.request_id.inner() == ev.loader_id.inner()
                        {
                            loader = Some(ev.request_id.inner().clone());
                        }
                        // The request that follows a redirect carries the
                        // answer that caused it.
                        if let Some(answer) = &ev.redirect_response
                            && loader.as_deref() == Some(ev.request_id.inner().as_str())
                        {
                            redirects.push((
                                u16::try_from(answer.status).unwrap_or(0),
                                answer.url.clone(),
                            ));
                        }
                    }
                    Some(ev) = responses.next() => {
                        trace(|| format!("response type={:?} frame={:?} req={:?} status={} url={}", ev.r#type, ev.frame_id, ev.request_id, ev.response.status, ev.response.url));
                        if is_main_document(&ev, &loader) {
                            document = Some(record(&ev));
                        }
                    }
                    Some(ev) = navigated.next() => {
                        trace(|| format!("navigated frame={:?} parent={:?} loader={:?} url={}", ev.frame.id, ev.frame.parent_id, ev.frame.loader_id, ev.frame.url));
                        // Chromium's own error page commits and fires `load`
                        // like any page. It is a failed navigation, not an
                        // answer: the error itself arrives from the watch
                        // (loadingFailed) or the reply, as Playwright raises it.
                        if ev.frame.id == main_frame
                            && ev.frame.parent_id.is_none()
                            && loader.is_some()
                            && !ev.frame.url.starts_with("chrome-error://")
                        {
                            current_loader = Some(ev.frame.loader_id.clone());
                            if done_event.is_none() {
                                break;
                            }
                        }
                    }
                    Some(ev) = lifecycle.next() => {
                        trace(|| format!("lifecycle frame={:?} name={} loader={:?}", ev.frame_id, ev.name, ev.loader_id));
                        if ev.frame_id == main_frame
                            && Some(ev.name.as_str()) == done_event
                            && current_loader.as_ref() == Some(&ev.loader_id)
                        {
                            break;
                        }
                    }
                    Some(ev) = within_document.next() => {
                        // A fragment-only navigation: no document request, no
                        // response. Playwright's goto returns null for it.
                        if ev.frame_id == main_frame && loader.is_none() {
                            return Ok(None);
                        }
                    }
                    joined = nav_task.wait(), if !reply_seen => {
                        reply_seen = true;
                        let Ok(Ok(nav)) = joined else {
                            // chromiumoxide's own watcher gave up (its fixed
                            // 30s, or the tab went away). Not our answer:
                            // the events and our own timeout decide.
                            continue;
                        };
                        trace(|| format!("navigate {url}: frame={:?} loader={:?} error={:?} download={:?}", nav.frame_id, nav.loader_id, nav.error_text, nav.is_download));
                        if let Some(error) = nav.error_text.filter(|e| !e.is_empty()) {
                            return Err(FetchError::Navigation(error));
                        }
                        // A response served as an attachment never commits a
                        // document. Playwright fails it at once with this
                        // message (measured on api.x.com).
                        if nav.is_download == Some(true) {
                            return Err(FetchError::Navigation("Download is starting".into()));
                        }
                        if nav.loader_id.is_none() && loader.is_none() {
                            return Ok(None);
                        }
                    }
                    else => return Err(FetchError::Detached),
                }
            }
            // Anything still buffered belongs to this navigation too.
            while let Some(Some(ev)) = futures::FutureExt::now_or_never(responses.next()) {
                if document.is_none() && is_main_document(&ev, &loader) {
                    document = Some(record(&ev));
                }
            }
            Ok(document.map(|(status, url)| (status, url, redirects)))
        };
        // Watched alongside the WHOLE navigation, not just the wait for load:
        // a tab that crashes mid-navigation never answers `Page.navigate`
        // (measured), so a watch that only started after it would never fire.
        let watch = async {
            // Main-frame navigation requests seen so far (requestId == loaderId),
            // and the ones that received a response.
            let mut nav_requests: Vec<String> = Vec::new();
            let mut responded: Vec<(String, i64)> = Vec::new();
            loop {
                tokio::select! {
                    biased;
                    // Before failures: on one session, events arrive in the
                    // order Chromium sent them, so a response that preceded
                    // the failure is always seen first.
                    Some(ev) = answered.next() => {
                        if ev.r#type == ResourceType::Document {
                            responded.push((ev.request_id.inner().clone(), ev.response.status));
                        }
                    }
                    Some(ev) = requests.next() => {
                        trace(|| format!("request type={:?} frame={:?} req={:?} loader={:?} url={} redirect={:?}", ev.r#type, ev.frame_id, ev.request_id, ev.loader_id, ev.request.url, ev.redirect_response.as_ref().map(|r| r.status)));
                        if ev.r#type == Some(ResourceType::Document)
                            && ev.frame_id.as_ref().map(|f| f.inner()) == Some(target.inner())
                            && ev.request_id.inner() == ev.loader_id.inner()
                        {
                            nav_requests.push(ev.request_id.inner().clone());
                        }
                    }
                    // A navigation that ends without committing a document --
                    // a 204/205, or a request the browser aborts -- never fires
                    // `load`, so without this it would hold its slot for the
                    // whole timeout. Playwright raises the same error at once
                    // (measured: 204 -> `net::ERR_ABORTED`).
                    Some(ev) = failures.next() => {
                        trace(|| format!("failed req={:?} type={:?} error={} canceled={:?} blocked={:?}", ev.request_id, ev.r#type, ev.error_text, ev.canceled, ev.blocked_reason));
                        if nav_requests.contains(ev.request_id.inner()) {
                            if ev.error_text != "net::ERR_ABORTED" {
                                return FetchError::Navigation(ev.error_text.clone());
                            }
                            // DOWNLOAD OR ABORT, decided from events on THIS
                            // session, which arrive in the order Chromium sent
                            // them -- never from a timer. A download and a
                            // 204 both end in ERR_ABORTED (measured, both
                            // `canceled`), and both are preceded by the
                            // document's response. They differ in it: a 204/205
                            // has no content to show, while a download is a
                            // response WITH content that Chromium handed to its
                            // download manager instead of rendering. No
                            // response at all is a plain abort (`window.stop()`,
                            // a navigation replaced before it was answered).
                            //
                            // This replaced a 300ms, then 2s, wait for the
                            // BROWSER-session download event, which is
                            // unordered against this session: under a loaded
                            // run it came later than any wait, and a download
                            // was reported as an abort.
                            while let Some(Some(r)) = futures::FutureExt::now_or_never(answered.next()) {
                                if r.r#type == ResourceType::Document {
                                    responded.push((r.request_id.inner().clone(), r.response.status));
                                }
                            }
                            let status = responded
                                .iter()
                                .rev()
                                .find(|(id, _)| id == ev.request_id.inner())
                                .map(|(_, status)| *status);
                            if matches!(status, Some(s) if s != 204 && s != 205) {
                                return FetchError::Navigation("Download is starting".into());
                            }
                            return FetchError::Navigation(ev.error_text.clone());
                        }
                    }
                    Some(ev) = crashed.next() => {
                        if ev.target_id == target { return FetchError::Crashed; }
                    }
                    Some(ev) = destroyed.next() => {
                        if ev.target_id == target { return FetchError::Detached; }
                    }
                    // The browser-session event, when it does come first. A
                    // page target's main frame id is its target id. The
                    // `Page.navigate` reply would say `isDownload`, but
                    // chromiumoxide holds that reply until `load`, which a
                    // download never fires -- so this event is the signal;
                    // Playwright reports the same thing with the same message.
                    Some(ev) = downloads.next() => {
                        if ev.frame_id.inner() == target.inner() {
                            return FetchError::Navigation("Download is starting".into());
                        }
                    }
                    // All streams ended: the connection is gone, and the
                    // navigation side will report it.
                    else => std::future::pending::<()>().await,
                }
            }
        };
        let raced = async {
            tokio::select! {
                result = navigation => result,
                error = watch => Err(error),
            }
        };
        let document = match tokio::time::timeout(timeout, raced).await {
            Ok(result) => result?,
            Err(_) => return Err(FetchError::Timeout(timeout)),
        };
        let elapsed = start.elapsed();
        let Some((status, final_url, redirects)) = document else {
            return Ok(None);
        };

        let text = match tokio::time::timeout(CDP_STEP_TIMEOUT, read_content(page)).await {
            Ok(Ok(text)) => text,
            _ => String::new(),
        };
        Ok(Some(FetchResponse {
            status,
            final_url,
            redirects,
            text,
            elapsed,
        }))
    }

    /// The API transport, used for status-code rules and explicit methods.
    ///
    /// Playwright's `context.request` is NOT in-browser: it is an HTTP client
    /// inside the Playwright driver that borrows the context's user agent and
    /// proxy. So this is too, with the defaults measured from it: browser UA,
    /// `accept: */*`, `accept-encoding: gzip,deflate,br`, up to 20 redirects,
    /// certificate errors ignored, its own cookie jar (per engine). Not
    /// reproduced: Playwright's jar IS the browser context's (measured: a
    /// cookie set via the API is sent by a later page fetch, and back); ours is
    /// separate from the browser's (see the crate docs).
    pub async fn fetch_with_api(
        &self,
        method: RequestMethod,
        url: &str,
        headers: &HashMap<String, String>,
        timeout: Duration,
        payload: Option<&RequestPayload>,
    ) -> Result<FetchResponse, FetchError> {
        let _permit = self.sem.acquire().await.map_err(|_| FetchError::Closed)?;
        api_request(&self.api, method, url, headers, timeout, payload).await
    }

    /// Orderly shutdown: dispose the context, close the browser, wait for it,
    /// then kill whatever is left. Both steps are attempted regardless.
    pub async fn close(mut self) {
        self.sem.close();
        if let Some(id) = self.context_id.take() {
            let _ = tokio::time::timeout(
                CLOSE_TIMEOUT,
                self.browser.execute(DisposeBrowserContextParams::new(id)),
            )
            .await;
        }
        let _ = tokio::time::timeout(
            CLOSE_TIMEOUT,
            self.browser.execute(BrowserCloseParams::default()),
        )
        .await;
        if let Some(mut process) = self.process.take()
            && !process.wait_exit(CLOSE_TIMEOUT).await
        {
            process.kill_tree();
            let _ = process.wait_exit(CLOSE_TIMEOUT).await;
        }
        self.handler.abort();
        // Drop's path does the rest, the profile removal included.
    }
}

impl Drop for BrowserEngine {
    fn drop(&mut self) {
        // The Ctrl-C / panic / early-return path. Kill the whole tree (Job
        // Object / process group), wait for the browser to exit, then remove
        // the profile, retrying while Windows still holds its files. Blocking,
        // and bounded: at most PROCESS_EXIT_WAIT + PROFILE_REMOVE_WAIT.
        self.handler.abort();
        if let Some(mut process) = self.process.take() {
            process.kill_tree();
            process.wait_exit_blocking(PROCESS_EXIT_WAIT);
        }
        self.profile.take();
    }
}

const PROCESS_EXIT_WAIT: Duration = Duration::from_secs(5);
const PROFILE_REMOVE_WAIT: Duration = Duration::from_secs(5);

/// Prefix of every profile directory this crate creates in the temp dir.
pub const PROFILE_PREFIX: &str = "sift_chromium_profile-";

/// A profile directory removed on drop, retrying while it is still locked.
struct ProfileDir(PathBuf);

impl Drop for ProfileDir {
    fn drop(&mut self) {
        let started = Instant::now();
        while self.0.exists() {
            if std::fs::remove_dir_all(&self.0).is_ok() || started.elapsed() > PROFILE_REMOVE_WAIT {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

fn notify(config: &EngineConfig, status: BrowserStatus) {
    if let Some(cb) = &config.status_callback {
        cb(status);
    }
}

/// `SIFT_BROWSER_TRACE=1`: every navigation event the page wait sees, on
/// stderr. A diagnosis aid for a page that never counts as loaded.
fn trace(message: impl FnOnce() -> String) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("SIFT_BROWSER_TRACE").is_some_and(|v| !v.is_empty())) {
        eprintln!("sift-browser: {}", message());
    }
}

async fn step<T, E: std::fmt::Display>(
    fut: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, FetchError> {
    match tokio::time::timeout(CDP_STEP_TIMEOUT, fut).await {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(FetchError::Cdp(e.to_string())),
        Err(_) => Err(FetchError::Timeout(CDP_STEP_TIMEOUT)),
    }
}

async fn read_content(page: &Page) -> Result<String, FetchError> {
    if let Ok(Some(context)) = page.secondary_execution_context().await {
        let params = EvaluateParams::builder()
            .expression(CONTENT_JS)
            .context_id(context)
            .return_by_value(true)
            .build()
            .map_err(FetchError::Cdp)?;
        if let Ok(resp) = page.execute(params).await
            && resp.result.exception_details.is_none()
            && let Some(serde_json::Value::String(html)) = resp.result.result.value.clone()
        {
            return Ok(html);
        }
    }
    // The utility world is recreated per document and can lag a navigation;
    // the main world gives the same serialisation.
    page.evaluate(CONTENT_JS)
        .await
        .map_err(|e| FetchError::Cdp(e.to_string()))?
        .into_value::<String>()
        .map_err(|e| FetchError::Cdp(e.to_string()))
}

/// The detached `Page.navigate`. Aborted when the fetch ends, however it
/// ends: closing the tab then settles chromiumoxide's pending navigation.
type NavReply = chromiumoxide::error::Result<NavigateReturns>;
struct NavTask(Option<JoinHandle<NavReply>>);

impl NavTask {
    async fn wait(&mut self) -> Result<NavReply, tokio::task::JoinError> {
        match self.0.as_mut() {
            Some(handle) => {
                let joined = handle.await;
                self.0 = None;
                joined
            }
            None => std::future::pending().await,
        }
    }
}

impl Drop for NavTask {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// A tab still being created when its fetch stopped waiting. On drop, lets the
/// creation finish (bounded) and closes whatever tab it produced.
struct PendingTab(Option<JoinHandle<chromiumoxide::error::Result<Page>>>);

impl Drop for PendingTab {
    fn drop(&mut self) {
        let Some(handle) = self.0.take() else { return };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                if let Ok(Ok(Ok(page))) =
                    tokio::time::timeout(Duration::from_secs(120), handle).await
                {
                    let _ = tokio::time::timeout(CLOSE_TIMEOUT, page.close()).await;
                }
            });
        }
    }
}

/// Tracks open tabs, and closes a tab whose fetch future was dropped mid-way
/// (cancellation), so cancelled work does not leak tabs.
struct TabGuard {
    page: Option<Page>,
    open: Arc<AtomicUsize>,
}

impl TabGuard {
    fn new(page: Page, open: Arc<AtomicUsize>, peak: Arc<AtomicUsize>) -> Self {
        let now = open.fetch_add(1, Ordering::SeqCst) + 1;
        peak.fetch_max(now, Ordering::SeqCst);
        Self {
            page: Some(page),
            open,
        }
    }

    fn closed(&mut self) {
        if self.page.take().is_some() {
            self.open.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

impl Drop for TabGuard {
    fn drop(&mut self) {
        if let Some(page) = self.page.take() {
            self.open.fetch_sub(1, Ordering::SeqCst);
            if let Ok(rt) = tokio::runtime::Handle::try_current() {
                rt.spawn(async move {
                    let _ = tokio::time::timeout(CLOSE_TIMEOUT, page.close()).await;
                });
            }
        }
    }
}

/// Playwright's `normalizeProxySettings`: `host:port` means http, and only
/// `scheme://host[:port]` reaches the browser -- inline credentials are
/// dropped, as they are for the Python engine (CDP's per-context proxy has no
/// credential field).
pub fn normalize_proxy_server(server: &str) -> String {
    let server = server.trim();
    let parsed = url::Url::parse(server)
        .ok()
        .filter(|u| u.host_str().is_some_and(|h| !h.is_empty()))
        .or_else(|| url::Url::parse(&format!("http://{server}")).ok());
    match parsed {
        Some(u) => {
            let host = u.host_str().unwrap_or_default();
            match u.port() {
                Some(port) => format!("{}://{host}:{port}", u.scheme()),
                None => format!("{}://{host}", u.scheme()),
            }
        }
        None => server.to_string(),
    }
}

/// The bypass list Playwright gives a proxied context when the caller gives
/// none: remove Chromium's implicit loopback bypass.
pub const PLAYWRIGHT_PROXY_BYPASS: &str = "<-loopback>";

/// The API transport's HTTP client.
///
/// The proxy goes through `sift_net::reqwest_proxy`, the ONE proxy builder
/// both engines use, so the two cannot drift: it refuses the schemes httpx
/// refuses and sends `socks5` as `socks5h`, so no hostname is ever resolved
/// on the user's own DNS when a SOCKS proxy is set (Playwright hands the
/// proxy the name). This client used to give reqwest `socks5://` unchanged,
/// which resolved every API-path hostname locally -- a DNS leak.
///
/// KNOWN DIFFERENCE, not fixable on reqwest: through an HTTP proxy,
/// Playwright's request client tunnels even an `http://` request with
/// CONNECT, while reqwest sends a plain proxy request (an absolute-URL GET).
/// reqwest decides that by the target's scheme and offers no switch. The
/// proxy sees the same target and the site the same request; what differs is
/// that the proxy can read the plain-HTTP request line and headers, which it
/// can read anyway for any proxied plain-HTTP page fetch.
pub fn build_api_client(
    user_agent: &str,
    proxy: Option<&str>,
) -> Result<reqwest::Client, sift_net::NetError> {
    let mut defaults = reqwest::header::HeaderMap::new();
    defaults.insert(
        reqwest::header::ACCEPT,
        reqwest::header::HeaderValue::from_static("*/*"),
    );
    let mut builder = reqwest::Client::builder()
        .user_agent(user_agent)
        .default_headers(defaults)
        .danger_accept_invalid_certs(true)
        .redirect(recording_redirects(20))
        // One jar per client, i.e. per engine: cookies set by a response are
        // sent on its redirects and on later API requests, as Playwright's
        // request context does.
        .cookie_store(true);
    if let Some(p) = proxy {
        builder = builder.proxy(sift_net::reqwest_proxy(p)?);
    } else {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|e| {
        sift_net::NetError::new(sift_net::ErrorKind::Other, sift_net::error::describe(&e))
    })
}

tokio::task_local! {
    /// The redirects followed by the request this task is sending. The policy
    /// belongs to the client, which many requests share, and runs inside the
    /// request's own future.
    static REDIRECTS: std::cell::RefCell<Vec<(u16, String)>>;
}

/// reqwest's own policy, with a note of every redirect it follows.
fn recording_redirects(max: usize) -> reqwest::redirect::Policy {
    let limited = reqwest::redirect::Policy::limited(max);
    reqwest::redirect::Policy::custom(move |attempt| {
        if let Some(from) = attempt.previous().last() {
            let hop = (attempt.status().as_u16(), from.to_string());
            let _ = REDIRECTS.try_with(|seen| seen.borrow_mut().push(hop));
        }
        limited.redirect(attempt)
    })
}

pub async fn api_request(
    client: &reqwest::Client,
    method: RequestMethod,
    url: &str,
    headers: &HashMap<String, String>,
    timeout: Duration,
    payload: Option<&RequestPayload>,
) -> Result<FetchResponse, FetchError> {
    let start = Instant::now();
    let mut request = client
        .request(method.as_reqwest(), url)
        .timeout(timeout)
        // reqwest would advertise zstd too if that feature were on; pin the
        // exact value Playwright sends.
        .header(reqwest::header::ACCEPT_ENCODING, "gzip,deflate,br");
    let has_content_type = headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("content-type"));
    for (name, value) in headers {
        request = request.header(name.to_ascii_lowercase(), value);
    }
    if let Some(payload) = payload {
        let (body, content_type) = match payload {
            RequestPayload::Text(s) => (s.clone().into_bytes(), "application/octet-stream"),
            RequestPayload::Bytes(b) => (b.clone(), "application/octet-stream"),
            RequestPayload::Json(v) => (
                serde_json::to_vec(v).map_err(|e| FetchError::Request(e.to_string()))?,
                "application/json",
            ),
        };
        if !has_content_type {
            request = request.header(reqwest::header::CONTENT_TYPE, content_type);
        }
        request = request.body(body);
    }
    let to_error = |e: reqwest::Error| {
        if e.is_timeout() {
            FetchError::Timeout(timeout)
        } else {
            FetchError::Request(node_style_message(&e, url))
        }
    };
    let (response, redirects) = REDIRECTS
        .scope(std::cell::RefCell::default(), async {
            let response = request.send().await;
            (response, REDIRECTS.with(std::cell::RefCell::take))
        })
        .await;
    let response = response.map_err(to_error)?;
    let status = response.status().as_u16();
    let final_url = response.url().to_string();
    // A body that cannot be read in full is an error, never an empty success:
    // an empty body reads as "marker absent", i.e. a false "not found".
    // Playwright buffers the body inside the request and raises (measured: a
    // truncated body -> `APIRequestContext.get: aborted`), so the Python
    // engine's `except: text = ''` never sees this case either.
    let bytes = response.bytes().await.map_err(to_error)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // Includes the body, as Playwright's timing around `request_fn` does.
    let elapsed = start.elapsed();
    Ok(FetchResponse {
        status,
        final_url,
        redirects,
        text,
        elapsed,
    })
}

/// A reqwest failure in the words Playwright's request client (Node) uses
/// for the same failure.
///
/// The scan labels a Playwright error by words in its message (`timeout`,
/// `econnreset`, `getaddrinfo`, `tls`, `socket hang up`, `parse error`, ...;
/// see `await_response` in `sherlock.py`), so these words decide which label
/// a site gets. Measured for Node: a truncated body is `aborted`.
pub fn node_style_message(error: &reqwest::Error, url: &str) -> String {
    use sift_net::ErrorKind;
    let net = sift_net::NetError::from_reqwest(error);
    let lower = net.message.to_ascii_lowercase();
    let parsed = url::Url::parse(url).ok();
    let host = parsed
        .as_ref()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_default();
    match net.kind {
        ErrorKind::Dns => format!("getaddrinfo ENOTFOUND {host}"),
        ErrorKind::Tls => {
            "Client network socket disconnected before secure TLS connection was established"
                .to_string()
        }
        ErrorKind::TooManyRedirects => "Max redirect count exceeded".to_string(),
        _ if lower.contains("reset") => "read ECONNRESET".to_string(),
        ErrorKind::Connect if lower.contains("refused") => {
            let port = parsed
                .as_ref()
                .and_then(|u| u.port_or_known_default())
                .unwrap_or_default();
            format!("connect ECONNREFUSED {host}:{port}")
        }
        ErrorKind::Protocol if lower.contains("end of file before message length") => {
            "aborted".to_string()
        }
        ErrorKind::Protocol if lower.contains("parse") || lower.contains("invalid http") => {
            format!("Parse Error: {}", net.message)
        }
        ErrorKind::Protocol => "socket hang up".to_string(),
        _ => net.message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_until_takes_playwrights_spellings() {
        assert_eq!(WaitUntil::parse(None), Ok(WaitUntil::Load));
        assert_eq!(
            WaitUntil::parse(Some("domcontentloaded")),
            Ok(WaitUntil::DomContentLoaded)
        );
        assert_eq!(WaitUntil::parse(Some("commit")), Ok(WaitUntil::Commit));
        assert!(WaitUntil::parse(Some("idle")).is_err());
        assert_eq!(WaitUntil::Load.lifecycle_event(), Some("load"));
        assert_eq!(WaitUntil::Commit.lifecycle_event(), None);
    }

    #[test]
    fn proxy_normalisation_matches_playwright() {
        assert_eq!(
            normalize_proxy_server("127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(
            normalize_proxy_server("localhost:3128"),
            "http://localhost:3128"
        );
        assert_eq!(normalize_proxy_server("socks5://h:1080"), "socks5://h:1080");
        assert_eq!(
            normalize_proxy_server("http://user:pw@proxy.example:8000/"),
            "http://proxy.example:8000"
        );
    }

    #[test]
    fn request_methods_match_the_python_mapping() {
        assert_eq!(BrowserEngine::get_request_fn("GET"), Ok(RequestMethod::Get));
        assert_eq!(BrowserEngine::get_request_fn("PUT"), Ok(RequestMethod::Put));
        let err = BrowserEngine::get_request_fn("PATCH").unwrap_err();
        assert_eq!(err.to_string(), "Unsupported request_method: PATCH");
        assert_eq!(BrowserEngine::FIXED_TRANSPORT, None);
    }
}
