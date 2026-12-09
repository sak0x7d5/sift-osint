//! The `sift-browser` engine as `sift_rs.BrowserEngine`.
//!
//! Python wraps it in `sift_osint._rs_engines`, as the handful of Playwright
//! objects `PlaywrightEngine` touches (browser, context, page, request
//! context), so the engine's own lifecycle, cancellation and cleanup code runs
//! unchanged on either backend. Failures arrive as [`BrowserError`] and are
//! turned there into the Playwright exceptions, in Playwright's words, that
//! `await_response` labels.
//!
//! CONSENT. [`PyBrowserEngine::launch`] starts an ALREADY-INSTALLED pinned
//! CloakBrowser and never downloads: the download is gated on the user
//! accepting the binary's license, and a scan is not the place to ask or to
//! assume the answer. A missing binary is an error (kind `unavailable`) that
//! says how to install it.
//!
//! `close()` fails fetches still in flight (kind `closed`), lets their tabs
//! close, then shuts the browser down; anything still holding the engine
//! after that is cut loose and the last holder's drop kills the process tree.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use sift_browser::install::{InstallConfig, resolve_installed};
use sift_browser::{BrowserEngine, EngineConfig, FetchError, RequestPayload, WaitUntil};
use tokio::sync::watch;

use crate::aio;

create_exception!(
    sift_rs,
    BrowserError,
    PyException,
    "A browser failure: args are (kind, message)."
);

fn fetch_error(error: FetchError) -> PyErr {
    let kind = match &error {
        FetchError::Timeout(_) => "timeout",
        FetchError::Navigation(_) => "navigation",
        FetchError::Crashed => "crashed",
        FetchError::Detached => "detached",
        FetchError::Closed => "closed",
        FetchError::UnsupportedMethod(_) => "unsupported_method",
        FetchError::Request(_) => "request",
        FetchError::Cdp(_) => "cdp",
    };
    let message = match error {
        FetchError::Timeout(after) => after.as_millis().to_string(),
        FetchError::Navigation(message)
        | FetchError::Request(message)
        | FetchError::Cdp(message) => message,
        FetchError::UnsupportedMethod(method) => format!("Unsupported request_method: {method}"),
        other => other.to_string(),
    };
    BrowserError::new_err((kind, message))
}

fn closed_error() -> PyErr {
    fetch_error(FetchError::Closed)
}

fn timeout_from_millis(millis: Option<f64>) -> PyResult<Duration> {
    match millis {
        // Playwright: 0 (or none given here) means no timeout.
        None => Ok(Duration::from_secs(24 * 60 * 60)),
        Some(0.0) => Ok(Duration::from_secs(24 * 60 * 60)),
        Some(ms) if ms.is_nan() || ms < 0.0 => {
            Err(PyValueError::new_err(format!("invalid timeout: {ms}")))
        }
        Some(ms) => Ok(Duration::try_from_secs_f64(ms / 1000.0).unwrap_or(Duration::MAX / 4)),
    }
}

fn install_config() -> PyResult<InstallConfig> {
    InstallConfig::from_env().map_err(|e| PyRuntimeError::new_err(e.to_string()))
}

/// How long `close()` waits for cancelled fetches to let go of the engine.
const RELEASE_WAIT: Duration = Duration::from_secs(10);

#[pyclass(name = "BrowserEngine", module = "sift_rs", frozen)]
pub struct PyBrowserEngine {
    engine: Mutex<Option<Arc<BrowserEngine>>>,
    closed: watch::Sender<bool>,
}

impl PyBrowserEngine {
    fn engine(&self) -> PyResult<Arc<BrowserEngine>> {
        self.engine
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(closed_error)
    }

    fn run<'py, T, F>(
        &self,
        py: Python<'py>,
        work: impl FnOnce(Arc<BrowserEngine>) -> F,
    ) -> PyResult<Bound<'py, PyAny>>
    where
        F: std::future::Future<Output = PyResult<T>> + Send + 'static,
        T: for<'a> IntoPyObject<'a> + Send + 'static,
    {
        let engine = self.engine()?;
        let mut closed = self.closed.subscribe();
        let future = work(engine);
        aio::spawn(py, async move {
            tokio::select! {
                biased;
                _ = closed.wait_for(|closed| *closed) => Err(closed_error()),
                result = future => result,
            }
        })
    }
}

#[pymethods]
impl PyBrowserEngine {
    /// The pinned CloakBrowser version this build launches.
    #[staticmethod]
    fn pinned_version() -> PyResult<String> {
        aio::contain(|| Ok(install_config()?.pinned_version().to_string()))
    }

    /// The installed executable this build would launch, or None.
    #[staticmethod]
    fn installed_executable() -> PyResult<Option<String>> {
        aio::contain(|| {
            let config = install_config()?;
            let path =
                resolve_installed(&config).map_err(|e| PyRuntimeError::new_err(e.to_string()))?;
            Ok(path.map(|p| p.display().to_string()))
        })
    }

    /// Where the binary is looked for (for the "not installed" message).
    #[staticmethod]
    fn cache_dir() -> PyResult<String> {
        aio::contain(|| Ok(install_config()?.cache_dir.display().to_string()))
    }

    /// Start the installed browser. Resolves to a `BrowserEngine`; raises
    /// `BrowserError("unavailable", message)`. Never downloads.
    #[staticmethod]
    #[pyo3(signature = (headless=true, concurrency=30, proxy=None))]
    fn launch(
        py: Python<'_>,
        headless: bool,
        concurrency: usize,
        proxy: Option<String>,
    ) -> PyResult<Bound<'_, PyAny>> {
        aio::contain(|| {
            let config = EngineConfig {
                concurrency: concurrency.max(1),
                headless,
                proxy,
                ..EngineConfig::default()
            };
            aio::spawn(py, async move {
                let engine = BrowserEngine::launch(config)
                    .await
                    .map_err(|e| BrowserError::new_err(("unavailable", e.0)))?;
                Ok(PyBrowserEngine {
                    engine: Mutex::new(Some(Arc::new(engine))),
                    closed: watch::channel(false).0,
                })
            })
        })
    }

    /// One page fetch. Resolves to `None` (no document response) or
    /// `(status, final_url, rendered_html)`.
    #[pyo3(signature = (url, headers, timeout=None, wait_until=None))]
    fn fetch_with_page<'py>(
        &self,
        py: Python<'py>,
        url: String,
        headers: HashMap<String, String>,
        timeout: Option<f64>,
        wait_until: Option<String>,
    ) -> PyResult<Bound<'py, PyAny>> {
        aio::contain(|| {
            let timeout = timeout_from_millis(timeout)?;
            let wait_until = WaitUntil::parse(wait_until.as_deref())
                .map_err(|message| BrowserError::new_err(("invalid_argument", message)))?;
            self.run(py, move |engine| async move {
                let response = engine
                    .fetch_with_page_until(&url, &headers, timeout, wait_until)
                    .await
                    .map_err(fetch_error)?;
                Ok(response.map(|r| (r.status, r.final_url, r.text)))
            })
        })
    }

    /// One request on the API transport. `body_kind` is `"bytes"` (sent as
    /// is, `application/octet-stream` unless the rule sets a type) or
    /// `"json"` (already encoded, `application/json` unless set). Resolves to
    /// `(status, final_url, text)`.
    #[pyo3(signature = (method, url, headers, timeout=None, body=None, body_kind="bytes"))]
    #[allow(clippy::too_many_arguments)]
    fn fetch_with_api<'py>(
        &self,
        py: Python<'py>,
        method: String,
        url: String,
        mut headers: HashMap<String, String>,
        timeout: Option<f64>,
        body: Option<Vec<u8>>,
        body_kind: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        aio::contain(|| {
            let method = BrowserEngine::get_request_fn(&method).map_err(fetch_error)?;
            let timeout = timeout_from_millis(timeout)?;
            if body.is_some()
                && body_kind == "json"
                && !headers
                    .keys()
                    .any(|k| k.eq_ignore_ascii_case("content-type"))
            {
                headers.insert("content-type".into(), "application/json".into());
            }
            let payload = body.map(RequestPayload::Bytes);
            self.run(py, move |engine| async move {
                let response = engine
                    .fetch_with_api(method, &url, &headers, timeout, payload.as_ref())
                    .await
                    .map_err(fetch_error)?;
                Ok((response.status, response.final_url, response.text))
            })
        })
    }

    /// Close the browser. Idempotent; safe with fetches in flight.
    fn close<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        aio::contain(|| {
            self.closed.send_replace(true);
            let engine = self
                .engine
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            aio::spawn(py, async move {
                let Some(mut engine) = engine else {
                    return Ok(());
                };
                // In-flight fetches were told to stop; each drops its handle
                // (and closes its tab) as it unwinds.
                let deadline = tokio::time::Instant::now() + RELEASE_WAIT;
                loop {
                    match Arc::try_unwrap(engine) {
                        Ok(owned) => {
                            owned.close().await;
                            return Ok(());
                        }
                        Err(shared) if tokio::time::Instant::now() < deadline => {
                            engine = shared;
                            tokio::time::sleep(Duration::from_millis(20)).await;
                        }
                        // Still shared: the last holder's Drop kills the tree.
                        Err(_shared) => return Ok(()),
                    }
                }
            })
        })
    }

    fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }

    /// Every live process in the browser's tree (for leak checks).
    fn process_ids(&self) -> Vec<u32> {
        self.engine
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_ref()
            .map(|e| e.process_ids())
            .unwrap_or_default()
    }
}
