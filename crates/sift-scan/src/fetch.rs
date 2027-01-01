//! One seam between the orchestrator and the two fetch engines.
//!
//! [`Fetcher`] is the surface both engines share (`fetch_with_page`,
//! `fetch_with_api`, `fixed_transport`), as `PlaywrightEngine` and
//! `HttpEngine` share it on the Python side. Every failure arrives already
//! labelled the way `sherlock.await_response` labels it ("Timeout Error",
//! "DNS Error", ...): those strings are stored in `results.error_context` and
//! read by `show --unresolved`, so they must be Python's, word for word.
//!
//! [`EngineProvider`] starts engines. The real one ([`RealEngines`]) builds
//! `sift_net::HttpEngine` and `sift_browser::BrowserEngine`; tests pass a fake
//! so the orchestrator runs with no network and no browser.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::sync::RwLock;

use crate::events::{BrowserState, UnavailableReason};

/// `"Timeout Error"`: the one label the retry and the resume rule key on.
pub const TIMEOUT_LABEL: &str = "Timeout Error";

/// What the scan reads off a response.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Resp {
    /// The final page's, after redirects.
    pub status: u16,
    pub text: String,
    /// Where the redirects ended.
    pub url: String,
    /// Status and URL of every redirect followed, oldest first.
    pub redirects: Vec<(u16, String)>,
    pub elapsed: Duration,
}

/// A fetch that raised, labelled as `await_response` labels it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchFail {
    pub label: String,
    /// The exception text, for diagnostics only.
    pub detail: String,
}

impl FetchFail {
    pub fn new(label: &str, detail: impl Into<String>) -> Self {
        Self {
            label: label.to_owned(),
            detail: detail.into(),
        }
    }

    /// `sherlock._is_timeout`, which agrees with the stored label by design.
    pub fn is_timeout(&self) -> bool {
        self.label == TIMEOUT_LABEL
    }
}

/// `Ok(None)` is Python's `None` response (a same-document navigation): the
/// scan stores it as "General Unknown Error".
pub type FetchResult = Result<Option<Resp>, FetchFail>;

/// The engine surface the scan uses.
pub trait Fetcher: Send + Sync {
    /// `"http"` for the browser-free engine; None when the transport is
    /// decided per site (the browser engine).
    fn fixed_transport(&self) -> Option<&'static str>;

    /// A GET of what a person would open (`wait_until="domcontentloaded"`).
    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, FetchResult>;

    /// A request with an explicit method and an optional raw body.
    fn fetch_api<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
        payload: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult>;

    /// Orderly shutdown. Called once, after every task using it has ended.
    fn close(&self) -> BoxFuture<'_, Result<(), String>>;

    /// Asked after a fetch FAILED: is this engine itself gone (the browser
    /// exited or crashed), rather than the one site failing? True switches
    /// the rest of the run to fast mode. The HTTP engine never goes away.
    fn is_gone(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }
}

/// Why the browser could not be had, for `browser_unavailable`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserFailure {
    pub reason: UnavailableReason,
    /// An `ErrorCode` (`browser_not_installed`, `browser_launch_failed`, ...).
    pub code: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineSettings {
    pub concurrency: usize,
    /// Already normalised by `proxy_check`.
    pub proxy: Option<String>,
}

pub type StatusSink = Arc<dyn Fn(BrowserState) + Send + Sync>;

/// Starts engines. Each call starts a new one; the orchestrator calls each at
/// most once per run.
pub trait EngineProvider: Send + Sync {
    fn start_http(
        &self,
        settings: &EngineSettings,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, String>>;

    fn start_browser(
        &self,
        settings: &EngineSettings,
        status: StatusSink,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, BrowserFailure>>;
}

// ------------------------------------------------------------ labelling

/// `await_response`'s httpx branch, for a `sift_net` failure. The kind maps to
/// the httpx class the Python bridge raises for it (`_rs_engines._HTTPX_ERRORS`),
/// and the class decides the label.
pub fn http_label(error: &sift_net::NetError) -> &'static str {
    use sift_net::ErrorKind as K;
    match error.kind {
        K::Timeout | K::ConnectTimeout => TIMEOUT_LABEL,
        K::TooManyRedirects => "Redirect Loop",
        K::Proxy => "Proxy Error",
        // httpx.ConnectError: sorted by the message.
        K::Dns | K::Tls | K::Connect => {
            let message = error.message.to_lowercase();
            if ["getaddrinfo", "name or service not known", "nodename"]
                .iter()
                .any(|x| message.contains(x))
            {
                "DNS Error"
            } else if ["ssl", "tls", "certificate"]
                .iter()
                .any(|x| message.contains(x))
            {
                "Network / TLS Error"
            } else {
                "Connection Error"
            }
        }
        // httpx.RemoteProtocolError is a ProtocolError.
        K::Protocol => "Protocol Error",
        K::InvalidUrl => "Invalid URL",
        // ValueError and RuntimeError: the safety net.
        K::InvalidProxy | K::Closed => "Unknown Error",
        // ReadError, DecodingError, UnsupportedProtocol, TransportError.
        K::Read | K::Decode | K::UnsupportedProtocol | K::Other => "HTTP Error",
    }
}

/// `await_response`'s Playwright branch: matched on the lower-cased text.
pub fn playwright_label(text: &str) -> &'static str {
    let message = text.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| message.contains(w));
    if message.contains("timeout") {
        TIMEOUT_LABEL
    } else if any(&["econnreset", "connection reset"]) {
        "Connection Reset Error"
    } else if any(&["enotfound", "getaddrinfo", "name or service not known"]) {
        "DNS Error"
    } else if any(&["socket hang up", "disconnected", "tls", "secure connection"]) {
        "Network / TLS Error"
    } else if message.contains("parse error") {
        "Parse Error (WAF?)"
    } else {
        "Playwright Error"
    }
}

/// A browser fetch failure as the Playwright exception the bridge raises
/// (`_rs_engines._playwright_error`), then labelled.
pub fn browser_fail(error: &sift_browser::FetchError, api: &str, url: &str) -> FetchFail {
    use sift_browser::FetchError as E;
    let text = match error {
        E::Timeout(after) => format!("{api}: Timeout {}ms exceeded.", after.as_millis()),
        E::Navigation(message) => {
            let suffix = if message.starts_with("net::") {
                format!(" at {url}")
            } else {
                String::new()
            };
            format!("{api}: {message}{suffix}")
        }
        E::Crashed => format!("{api}: Navigation failed because page crashed!"),
        E::Detached | E::Closed => {
            format!("{api}: Target page, context or browser has been closed")
        }
        // A RuntimeError in Python: the safety net.
        E::UnsupportedMethod(method) => {
            return FetchFail::new(
                "Unknown Error",
                format!("RuntimeError: Unsupported request_method: {method}"),
            );
        }
        E::Cdp(message) => format!("{api}: Protocol error: {message}"),
        E::Request(message) => format!("{api}: {message}"),
    };
    FetchFail::new(playwright_label(&text), text)
}

fn http_fail(error: &sift_net::NetError) -> FetchFail {
    FetchFail::new(http_label(error), error.message.clone())
}

// ------------------------------------------------------------ adapters

/// `sift_net::HttpEngine` behind [`Fetcher`].
pub struct HttpFetcher {
    engine: sift_net::HttpEngine,
}

impl HttpFetcher {
    pub fn new(engine: sift_net::HttpEngine) -> Self {
        Self { engine }
    }
}

fn http_resp(response: sift_net::FetchResponse) -> Resp {
    Resp {
        status: response.status,
        text: response.text,
        url: response.url,
        redirects: response.history,
        elapsed: response.elapsed,
    }
}

impl Fetcher for HttpFetcher {
    fn fixed_transport(&self) -> Option<&'static str> {
        Some(sift_net::FIXED_TRANSPORT)
    }

    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            self.engine
                .fetch_with_page(url, headers, timeout)
                .await
                .map(|r| Some(http_resp(r)))
                .map_err(|e| http_fail(&e))
        })
    }

    fn fetch_api<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
        payload: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            // A string payload is a raw body (`content=`), as `get_request_fn`
            // sends anything that is not a dict.
            let body = payload.map(|p| sift_net::Body::Content(p.as_bytes().to_vec()));
            self.engine
                .fetch_with_api(method, url, headers, timeout, body)
                .await
                .map(|r| Some(http_resp(r)))
                .map_err(|e| {
                    if e.message.starts_with("Unsupported request_method") {
                        FetchFail::new("Unknown Error", format!("RuntimeError: {}", e.message))
                    } else {
                        http_fail(&e)
                    }
                })
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            self.engine.close();
            Ok(())
        })
    }
}

/// `sift_browser::BrowserEngine` behind [`Fetcher`]. The engine sits in a
/// lock only so [`Fetcher::close`] can take it by value; fetches share it.
pub struct BrowserFetcher {
    engine: RwLock<Option<sift_browser::BrowserEngine>>,
    /// Remembered once a liveness probe failed: a dead browser stays dead.
    gone: std::sync::atomic::AtomicBool,
}

impl BrowserFetcher {
    pub fn new(engine: sift_browser::BrowserEngine) -> Self {
        Self {
            engine: RwLock::new(Some(engine)),
            gone: std::sync::atomic::AtomicBool::new(false),
        }
    }
}

fn header_map(headers: &[(String, String)]) -> HashMap<String, String> {
    headers.iter().cloned().collect()
}

fn browser_resp(response: sift_browser::FetchResponse) -> Resp {
    Resp {
        status: response.status,
        text: response.text,
        url: response.final_url,
        redirects: response.redirects,
        elapsed: response.elapsed,
    }
}

impl Fetcher for BrowserFetcher {
    fn fixed_transport(&self) -> Option<&'static str> {
        sift_browser::BrowserEngine::FIXED_TRANSPORT
    }

    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            let guard = self.engine.read().await;
            let Some(engine) = guard.as_ref() else {
                return Err(browser_fail(
                    &sift_browser::FetchError::Closed,
                    "page.goto",
                    url,
                ));
            };
            engine
                .fetch_with_page_until(
                    url,
                    &header_map(headers),
                    timeout,
                    sift_browser::WaitUntil::DomContentLoaded,
                )
                .await
                .map(|r| r.map(browser_resp))
                .map_err(|e| browser_fail(&e, "page.goto", url))
        })
    }

    fn fetch_api<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
        payload: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            let api = format!("apiRequestContext.{}", method.to_lowercase());
            let method = match sift_browser::BrowserEngine::get_request_fn(method) {
                Ok(method) => method,
                Err(error) => return Err(browser_fail(&error, &api, url)),
            };
            let guard = self.engine.read().await;
            let Some(engine) = guard.as_ref() else {
                return Err(browser_fail(&sift_browser::FetchError::Closed, &api, url));
            };
            let payload = payload.map(|p| sift_browser::RequestPayload::Text(p.to_owned()));
            engine
                .fetch_with_api(method, url, &header_map(headers), timeout, payload.as_ref())
                .await
                .map(|r| Some(browser_resp(r)))
                .map_err(|e| browser_fail(&e, &api, url))
        })
    }

    fn is_gone(&self) -> BoxFuture<'_, bool> {
        Box::pin(async move {
            if self.gone.load(std::sync::atomic::Ordering::SeqCst) {
                return true;
            }
            let gone = match self.engine.read().await.as_ref() {
                Some(engine) => !engine.is_responsive().await,
                None => true,
            };
            if gone {
                self.gone.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            gone
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async move {
            let engine = self.engine.write().await.take();
            if let Some(engine) = engine {
                engine.close().await;
            }
            Ok(())
        })
    }
}

/// The real engines: `sift_net` for plain HTTP, CloakBrowser for the browser.
///
/// The browser is never downloaded here, as the Python engine never downloads
/// when Rust runs it (`rust.require_installed()`): installing is its own job
/// (`install_browser`), behind the license consent.
#[derive(Debug, Clone, Copy, Default)]
pub struct RealEngines;

impl EngineProvider for RealEngines {
    fn start_http(
        &self,
        settings: &EngineSettings,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, String>> {
        let settings = settings.clone();
        Box::pin(async move {
            let config = sift_net::EngineConfig {
                // No proxy set: the environment's and the system's, as the
                // Python engine's httpx client uses them (`trust_env`).
                proxy: match &settings.proxy {
                    Some(proxy) => sift_net::ProxySetting::Url(proxy.clone()),
                    None => sift_net::system_proxy_setting(),
                },
                concurrency: Some(settings.concurrency.max(1)),
                max_idle: settings.concurrency.max(10),
                ..sift_net::EngineConfig::default()
            };
            let engine = sift_net::HttpEngine::new(config).map_err(|e| e.message)?;
            Ok(Arc::new(HttpFetcher::new(engine)) as Arc<dyn Fetcher>)
        })
    }

    fn start_browser(
        &self,
        settings: &EngineSettings,
        status: StatusSink,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, BrowserFailure>> {
        let settings = settings.clone();
        Box::pin(async move {
            use sift_browser::install::{self, InstallConfig, InstallError};
            let not_installed = |code: &'static str, message: String| BrowserFailure {
                reason: UnavailableReason::NotInstalled,
                code,
                message,
            };
            let install = match InstallConfig::from_env() {
                Ok(install) => install,
                Err(InstallError::UnsupportedPlatform(error)) => {
                    return Err(BrowserFailure {
                        reason: UnavailableReason::Unsupported,
                        code: "browser_unsupported_platform",
                        message: error.to_string(),
                    });
                }
                Err(error) => {
                    return Err(not_installed("browser_not_installed", error.to_string()));
                }
            };
            let executable = match install::resolve_installed(&install) {
                Ok(Some(path)) => path,
                Ok(None) => {
                    return Err(not_installed(
                        "browser_not_installed",
                        format!(
                            "CloakBrowser {} is not installed in {}",
                            install.pinned_version(),
                            install.cache_dir.display()
                        ),
                    ));
                }
                Err(InstallError::OverrideMissing(path)) => {
                    return Err(not_installed(
                        "browser_override_missing",
                        InstallError::OverrideMissing(path).to_string(),
                    ));
                }
                Err(error) => {
                    return Err(not_installed("browser_not_installed", error.to_string()));
                }
            };
            let callback: sift_browser::engine::StatusCallback = Arc::new(move |state| {
                status(match state {
                    sift_browser::BrowserStatus::Installing => BrowserState::Installing,
                    sift_browser::BrowserStatus::Starting => BrowserState::Starting,
                    sift_browser::BrowserStatus::Ready => BrowserState::Ready,
                });
            });
            let config = sift_browser::EngineConfig {
                concurrency: settings.concurrency.max(1),
                headless: true,
                proxy: settings.proxy.clone(),
                executable: Some(executable),
                status_callback: Some(callback),
                ..sift_browser::EngineConfig::default()
            };
            // Which launch error a Smart App Control block produces is not
            // measured yet (TAURI_UI_PLAN 3.6), so every launch failure is
            // `launch_failed` with the raw reason; `blocked` is never guessed.
            match sift_browser::BrowserEngine::launch(config).await {
                Ok(engine) => Ok(Arc::new(BrowserFetcher::new(engine)) as Arc<dyn Fetcher>),
                Err(error) => Err(BrowserFailure {
                    reason: UnavailableReason::LaunchFailed,
                    code: "browser_launch_failed",
                    message: error.0,
                }),
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playwright_labels_follow_await_response() {
        assert_eq!(
            playwright_label("page.goto: Timeout 60000ms exceeded."),
            TIMEOUT_LABEL
        );
        assert_eq!(
            playwright_label("apiRequestContext.get: getaddrinfo ENOTFOUND x.invalid"),
            "DNS Error"
        );
        assert_eq!(
            playwright_label("page.goto: net::ERR_NAME_NOT_RESOLVED at https://x"),
            "Playwright Error"
        );
        assert_eq!(
            playwright_label("apiRequestContext.get: read ECONNRESET"),
            "Connection Reset Error"
        );
        assert_eq!(
            playwright_label("apiRequestContext.get: socket hang up"),
            "Network / TLS Error"
        );
        assert_eq!(
            playwright_label("x: Parse Error: bad"),
            "Parse Error (WAF?)"
        );
    }

    #[test]
    fn http_labels_follow_the_httpx_classes() {
        use sift_net::{ErrorKind as K, NetError};
        let label = |kind, message: &str| http_label(&NetError::new(kind, message));
        assert_eq!(label(K::Timeout, ""), TIMEOUT_LABEL);
        assert_eq!(label(K::ConnectTimeout, ""), TIMEOUT_LABEL);
        assert_eq!(label(K::Dns, "getaddrinfo failed: x"), "DNS Error");
        assert_eq!(label(K::Tls, "TLS error: bad cert"), "Network / TLS Error");
        assert_eq!(label(K::Connect, "connection refused"), "Connection Error");
        assert_eq!(label(K::TooManyRedirects, ""), "Redirect Loop");
        assert_eq!(label(K::Protocol, ""), "Protocol Error");
        assert_eq!(label(K::Read, ""), "HTTP Error");
        assert_eq!(label(K::InvalidUrl, ""), "Invalid URL");
        assert_eq!(label(K::Closed, ""), "Unknown Error");
    }
}
