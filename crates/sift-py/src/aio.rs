//! Rust futures awaited from Python: the one helper both fetch bridges use.
//!
//! WHY HAND-ROLLED. `pyo3-async-runtimes` would do this, but it pins the PyO3
//! version it supports and lags PyO3 releases; this bridge is on PyO3 0.30
//! and would be held back (or blocked) by it, for roughly sixty lines of code.
//! The mechanism is the one asyncio documents for foreign threads:
//!
//! 1. `loop.create_future()` on the caller's running loop, returned at once;
//! 2. the Rust future runs on this extension's own tokio runtime, never
//!    holding the GIL while it waits;
//! 3. when it ends, the GIL is taken just long enough to hand the outcome to
//!    `loop.call_soon_threadsafe`, which settles the asyncio future on the
//!    loop's own thread (unless it was already cancelled);
//! 4. a done-callback on the asyncio future aborts the tokio task when the
//!    future is cancelled, so cancelling the awaiting Python task drops the
//!    Rust future -- and with it whatever it held (a tab, a connection).
//!
//! A panic inside the Rust future arrives in Python as `RuntimeError("sift_rs
//! panicked: ...")`, as in the database bridge: one failed fetch, never a dead
//! scan.

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Mutex, OnceLock};

use futures::FutureExt as _;
use pyo3::BoundObject as _;
use pyo3::exceptions::PyRuntimeError;
use pyo3::prelude::*;
use tokio::runtime::Runtime;
use tokio::task::AbortHandle;

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

/// The extension's tokio runtime, started on first use and never stopped:
/// its worker threads end with the process. (Engines are closed explicitly
/// by their Python owners; nothing relies on the runtime shutting down.)
pub fn runtime() -> PyResult<&'static Runtime> {
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("sift-rs-io")
                .build()
                .map_err(|e| e.to_string())
        })
        .as_ref()
        .map_err(|e| PyRuntimeError::new_err(format!("sift_rs could not start its runtime: {e}")))
}

/// A panic's payload as text.
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Run a synchronous bridge body with a panic turned into `RuntimeError`.
pub fn contain<T>(body: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
    std::panic::catch_unwind(AssertUnwindSafe(body)).unwrap_or_else(|payload| {
        Err(PyRuntimeError::new_err(format!(
            "sift_rs panicked: {}",
            panic_message(payload.as_ref())
        )))
    })
}

/// Settle an asyncio future, unless it is already done (cancelled).
#[pyfunction]
fn settle(future: &Bound<'_, PyAny>, ok: bool, value: &Bound<'_, PyAny>) -> PyResult<()> {
    if future.call_method0("done")?.is_truthy()? {
        return Ok(());
    }
    if ok {
        future.call_method1("set_result", (value,))?;
    } else {
        future.call_method1("set_exception", (value,))?;
    }
    Ok(())
}

/// The done-callback: a cancelled asyncio future aborts its tokio task.
#[pyclass(frozen)]
struct Canceller {
    handle: Mutex<Option<AbortHandle>>,
}

#[pymethods]
impl Canceller {
    fn __call__(&self, future: &Bound<'_, PyAny>) -> PyResult<()> {
        let cancelled = future.call_method0("cancelled")?.is_truthy()?;
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
        if cancelled && let Some(handle) = handle {
            handle.abort();
        }
        Ok(())
    }
}

fn panic_error(py: Python<'_>, payload: &(dyn std::any::Any + Send)) -> Py<PyAny> {
    PyRuntimeError::new_err(format!("sift_rs panicked: {}", panic_message(payload)))
        .into_value(py)
        .into_any()
}

/// Hand a finished future's outcome to the asyncio future, on its loop.
///
/// The asyncio future must ALWAYS end up settled, or whoever awaits it waits
/// forever. So every step that can panic is contained: turning the value into
/// a Python object (a panic there becomes the `RuntimeError` the future is
/// settled with), and the hand-over itself (a panic there falls back to
/// cancelling the future, so the awaiter at least wakes up). Only if even that
/// cannot run -- the interpreter is shutting down -- is the failure written to
/// stderr instead.
fn deliver<T>(
    outcome: Result<PyResult<T>, Box<dyn std::any::Any + Send>>,
    loop_ref: Py<PyAny>,
    future_ref: Py<PyAny>,
) where
    T: for<'a> IntoPyObject<'a> + Send + 'static,
{
    let handed_over = std::panic::catch_unwind(AssertUnwindSafe(|| {
        Python::attach(|py| {
            let converted = std::panic::catch_unwind(AssertUnwindSafe(|| -> (bool, Py<PyAny>) {
                match outcome {
                    Ok(Ok(value)) => match value.into_pyobject(py) {
                        Ok(object) => (true, object.into_bound().into_any().unbind()),
                        Err(error) => (false, Into::<PyErr>::into(error).into_value(py).into_any()),
                    },
                    Ok(Err(error)) => (false, error.into_value(py).into_any()),
                    Err(payload) => (false, panic_error(py, payload.as_ref())),
                }
            }));
            let (ok, value) =
                converted.unwrap_or_else(|payload| (false, panic_error(py, payload.as_ref())));
            let settle = wrap_pyfunction!(settle, py)?;
            loop_ref.bind(py).call_method1(
                "call_soon_threadsafe",
                (settle, future_ref.bind(py), ok, value),
            )?;
            Ok::<(), PyErr>(())
        })
    }));
    // `Ok(Err(_))` is a closed loop: whoever awaited this is gone.
    if handed_over.is_ok() {
        return;
    }
    let cancelled = std::panic::catch_unwind(AssertUnwindSafe(|| {
        Python::attach(|py| {
            let cancel = future_ref.bind(py).getattr("cancel")?;
            loop_ref
                .bind(py)
                .call_method1("call_soon_threadsafe", (cancel,))?;
            Ok::<(), PyErr>(())
        })
    }));
    if !matches!(cancelled, Ok(Ok(()))) {
        eprintln!("sift_rs: could not deliver a result to Python; an awaiting task may never wake");
    }
}

/// TEST-ONLY: a value whose conversion to Python panics, so the suite can
/// prove a panic DURING DELIVERY still settles the awaited future.
pub struct PanicsOnConversion;

impl<'py> IntoPyObject<'py> for PanicsOnConversion {
    type Target = PyAny;
    type Output = Bound<'py, PyAny>;
    type Error = PyErr;

    fn into_pyobject(self, _py: Python<'py>) -> Result<Self::Output, Self::Error> {
        panic!("deliberate panic while converting a result")
    }
}

/// TEST-ONLY: resolves (on the runtime) to a value that panics on delivery.
#[pyfunction]
pub fn _debug_delivery_panic(py: Python<'_>) -> PyResult<Bound<'_, PyAny>> {
    spawn(py, async { Ok(PanicsOnConversion) })
}

/// Run `future` on the runtime; return an asyncio future for its result.
///
/// Must be called from a thread running an asyncio loop (any coroutine is).
pub fn spawn<'py, F, T>(py: Python<'py>, future: F) -> PyResult<Bound<'py, PyAny>>
where
    F: Future<Output = PyResult<T>> + Send + 'static,
    T: for<'a> IntoPyObject<'a> + Send + 'static,
{
    let event_loop = py.import("asyncio")?.call_method0("get_running_loop")?;
    let awaitable = event_loop.call_method0("create_future")?;
    let loop_ref: Py<PyAny> = event_loop.unbind();
    let future_ref: Py<PyAny> = awaitable.clone().unbind();

    let task = runtime()?.spawn(async move {
        let outcome = AssertUnwindSafe(future).catch_unwind().await;
        deliver(outcome, loop_ref, future_ref);
    });

    let canceller = Bound::new(
        py,
        Canceller {
            handle: Mutex::new(Some(task.abort_handle())),
        },
    )?;
    awaitable.call_method1("add_done_callback", (canceller,))?;
    Ok(awaitable)
}
