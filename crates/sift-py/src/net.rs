//! The `sift-net` engine as `sift_rs.HttpClient`.
//!
//! Python wraps it in `sift_osint._rs_engines.RustHttpClient`, which has the
//! slice of `httpx.AsyncClient` that `HttpEngine` calls (`request`, `aclose`)
//! and turns [`NetError`] into the httpx exception the Python engine would
//! have raised, so `await_response` labels it the same way.
//!
//! Requests are awaitable (see [`crate::aio`]); cancelling the awaiting task
//! drops the request. `aclose()` fails every request still in flight with
//! kind `closed` instead of leaving it to finish against a closed engine.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use pyo3::create_exception;
use pyo3::exceptions::{PyException, PyValueError};
use pyo3::prelude::*;
use sift_net::{Body, EngineConfig, ErrorKind, HttpEngine, ProxyRoute, ProxySetting, Request};
use tokio::sync::watch;

use crate::aio;

create_exception!(
    sift_rs,
    NetError,
    PyException,
    "A failed request: args are (kind, message); kind is sift_net::ErrorKind::as_str."
);

fn to_py(error: sift_net::NetError) -> PyErr {
    NetError::new_err((error.kind.as_str(), error.message))
}

fn closed_error() -> PyErr {
    to_py(sift_net::NetError::new(
        ErrorKind::Closed,
        "the HTTP engine was closed while this request was in flight",
    ))
}

fn timeout_from_seconds(seconds: f64) -> PyResult<Duration> {
    if seconds.is_nan() || seconds < 0.0 {
        return Err(PyValueError::new_err(format!("invalid timeout: {seconds}")));
    }
    // httpx has no upper bound; neither does this, beyond what Duration holds.
    Ok(Duration::try_from_secs_f64(seconds).unwrap_or(Duration::MAX / 4))
}

/// (status, final URL, response headers, decoded text)
type HttpResult = (u16, String, Vec<(String, String)>, String);

#[pyclass(name = "HttpClient", module = "sift_rs", frozen)]
pub struct PyHttpClient {
    engine: Mutex<Option<Arc<HttpEngine>>>,
    closed: watch::Sender<bool>,
}

impl PyHttpClient {
    fn engine(&self) -> PyResult<Arc<HttpEngine>> {
        self.engine
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
            .ok_or_else(closed_error)
    }
}

#[pymethods]
impl PyHttpClient {
    /// `headers`: the engine's own (layered over httpx's defaults).
    /// `routes`: httpx's proxy mount table as Python resolved it -- ordered
    /// `(scheme, host, port, proxy-or-None)`, first match wins, no match is
    /// direct. Empty: always direct. Rust never consults the environment.
    #[new]
    #[pyo3(signature = (headers, routes, max_idle=30))]
    #[allow(clippy::type_complexity)]
    fn new(
        headers: Vec<(String, String)>,
        routes: Vec<(String, String, Option<u16>, Option<String>)>,
        max_idle: usize,
    ) -> PyResult<Self> {
        aio::contain(|| {
            let proxy = if routes.is_empty() {
                ProxySetting::Direct
            } else {
                ProxySetting::Routes(
                    routes
                        .into_iter()
                        .map(|(scheme, host, port, proxy)| ProxyRoute {
                            scheme,
                            host,
                            port,
                            proxy,
                        })
                        .collect(),
                )
            };
            let engine = HttpEngine::new(EngineConfig {
                headers,
                proxy,
                // Python's HttpEngine holds its own semaphore around every
                // fetch; a second one here could only ever be uncontended.
                concurrency: None,
                max_idle,
                ..EngineConfig::default()
            })
            .map_err(to_py)?;
            Ok(Self {
                engine: Mutex::new(Some(Arc::new(engine))),
                closed: watch::channel(false).0,
            })
        })
    }

    /// One request, redirects followed. Resolves to `(status, url, headers,
    /// text)`; raises `NetError(kind, message)`.
    #[pyo3(signature = (method, url, headers, body, json, timeout))]
    #[allow(clippy::too_many_arguments)]
    fn request<'py>(
        &self,
        py: Python<'py>,
        method: String,
        url: String,
        headers: Vec<(String, String)>,
        body: Option<Vec<u8>>,
        json: bool,
        timeout: f64,
    ) -> PyResult<Bound<'py, PyAny>> {
        aio::contain(|| {
            let engine = self.engine()?;
            let timeout = timeout_from_seconds(timeout)?;
            let mut closed = self.closed.subscribe();
            let body = body.map(|bytes| {
                if json {
                    Body::Json(bytes)
                } else {
                    Body::Content(bytes)
                }
            });
            let request = Request {
                method,
                url,
                headers,
                body,
                timeout,
            };
            aio::spawn(py, async move {
                tokio::select! {
                    biased;
                    _ = closed.wait_for(|closed| *closed) => Err(closed_error()),
                    result = engine.request(request) => {
                        let response = result.map_err(to_py)?;
                        Ok::<HttpResult, PyErr>((response.status, response.url, response.headers, response.text))
                    }
                }
            })
        })
    }

    /// Close: refuse new requests, fail the ones in flight. Idempotent.
    fn aclose<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        aio::contain(|| {
            self.closed.send_replace(true);
            let engine = self
                .engine
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            aio::spawn(py, async move {
                if let Some(engine) = engine {
                    engine.close();
                }
                Ok(())
            })
        })
    }

    fn is_closed(&self) -> bool {
        *self.closed.borrow()
    }
}
