//! The `sift-store` database, as `sift_rs.Store`: one SQLite connection.
//!
//! Python wraps it in `sift_osint._rs_database.RustConnection`, which gives
//! `SiftDB` the aiosqlite surface it already uses (`execute`, `commit`,
//! `rollback`, `close`, awaitable cursors) plus one method per `SiftDB`
//! operation. Operations run the SQL here and leave the transaction open;
//! `SiftDB` keeps its own commit/rollback structure around them, so a cancelled
//! write still rolls back and nothing about its locking changes.
//!
//! Every method releases the GIL for the database work (`py.detach`), and is
//! called by Python from that connection's own single worker thread -- the
//! same one-thread-per-connection serialisation aiosqlite gives. The mutex
//! here is what makes the connection safe to share at all; it is never
//! contended in normal use.
//!
//! Values cross as Python's `sqlite3` would bind and return them: None, int,
//! float, str and bytes, with bool bound as an integer. SQLite failures raise
//! the `sqlite3` exception class Python's own driver raises for that result
//! code, so `except sqlite3.OperationalError` keeps working.

use std::collections::HashSet;
use std::sync::Mutex;

use pyo3::exceptions::PyDeprecationWarning;
use pyo3::exceptions::{PyOverflowError, PyRuntimeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyByteArray, PyBytes, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple,
};
use rusqlite::types::Value;
use sift_store::db::{Calibration, Row, SaveResult, Store};
use sift_store::error::{SqliteErrorClass, StoreError};

fn primary_code_name(code: i32) -> &'static str {
    match code & 0xff {
        1 => "SQLITE_ERROR",
        2 => "SQLITE_INTERNAL",
        3 => "SQLITE_PERM",
        4 => "SQLITE_ABORT",
        5 => "SQLITE_BUSY",
        6 => "SQLITE_LOCKED",
        7 => "SQLITE_NOMEM",
        8 => "SQLITE_READONLY",
        9 => "SQLITE_INTERRUPT",
        10 => "SQLITE_IOERR",
        11 => "SQLITE_CORRUPT",
        12 => "SQLITE_NOTFOUND",
        13 => "SQLITE_FULL",
        14 => "SQLITE_CANTOPEN",
        15 => "SQLITE_PROTOCOL",
        16 => "SQLITE_EMPTY",
        17 => "SQLITE_SCHEMA",
        18 => "SQLITE_TOOBIG",
        19 => "SQLITE_CONSTRAINT",
        20 => "SQLITE_MISMATCH",
        21 => "SQLITE_MISUSE",
        25 => "SQLITE_RANGE",
        26 => "SQLITE_NOTADB",
        _ => "SQLITE_UNKNOWN",
    }
}

fn sqlite3_exception(py: Python<'_>, class: &str, message: &str, code: Option<i32>) -> PyErr {
    let built = (|| -> PyResult<PyErr> {
        let module = py.import("sqlite3")?;
        let error = module.getattr(class)?.call1((message,))?;
        if let Some(code) = code {
            error.setattr("sqlite_errorcode", code)?;
            error.setattr("sqlite_errorname", primary_code_name(code))?;
        }
        Ok(PyErr::from_value(error))
    })();
    built.unwrap_or_else(|error| error)
}

fn to_pyerr(py: Python<'_>, error: StoreError) -> PyErr {
    match error {
        StoreError::Sqlite {
            extended_code,
            message,
        } => sqlite3_exception(
            py,
            SqliteErrorClass::for_code(extended_code).python_name(),
            &message,
            Some(extended_code),
        ),
        StoreError::Programming(message) => {
            sqlite3_exception(py, "ProgrammingError", &message, None)
        }
        // No result code: CPython raises this one with PyErr_Format.
        StoreError::Decode(message) => sqlite3_exception(py, "OperationalError", &message, None),
        StoreError::Runtime(message) => PyRuntimeError::new_err(message),
        // Python looks at the version itself before it gets here, and raises
        // its own `NewerDatabaseError`, which is a RuntimeError.
        error @ StoreError::NewerDatabase { .. } => PyRuntimeError::new_err(error.to_string()),
        StoreError::Closed => PyValueError::new_err("no active connection"),
        StoreError::Io(error) => PyErr::from(error),
    }
}

/// Bind a Python object the way `sqlite3` would.
fn to_value(object: &Bound<'_, PyAny>, index: usize) -> PyResult<Value> {
    if object.is_none() {
        return Ok(Value::Null);
    }
    if let Ok(flag) = object.cast::<PyBool>() {
        return Ok(Value::Integer(i64::from(flag.is_true())));
    }
    if object.is_instance_of::<PyInt>() {
        return object.extract::<i64>().map(Value::Integer).map_err(|_| {
            PyOverflowError::new_err("Python int too large to convert to SQLite INTEGER")
        });
    }
    if object.is_instance_of::<PyFloat>() {
        return Ok(Value::Real(object.extract::<f64>()?));
    }
    if let Ok(text) = object.cast::<PyString>() {
        return Ok(Value::Text(text.to_str()?.to_owned()));
    }
    if let Ok(bytes) = object.cast::<PyBytes>() {
        return Ok(Value::Blob(bytes.as_bytes().to_vec()));
    }
    if let Ok(bytes) = object.cast::<PyByteArray>() {
        return Ok(Value::Blob(bytes.to_vec()));
    }
    let type_name = object.get_type().name()?.to_string();
    Err(sqlite3_exception(
        object.py(),
        "ProgrammingError",
        &format!(
            "Error binding parameter {}: type '{type_name}' is not supported",
            index + 1
        ),
        None,
    ))
}

fn to_py(py: Python<'_>, value: &Value) -> PyResult<Py<PyAny>> {
    Ok(match value {
        Value::Null => py.None(),
        Value::Integer(number) => number.into_pyobject(py)?.into_any().unbind(),
        Value::Real(number) => number.into_pyobject(py)?.into_any().unbind(),
        Value::Text(text) => text.into_pyobject(py)?.into_any().unbind(),
        Value::Blob(bytes) => PyBytes::new(py, bytes).into_any().unbind(),
    })
}

fn optional_text(py: Python<'_>, value: &Option<String>) -> PyResult<Py<PyAny>> {
    Ok(match value {
        Some(text) => text.into_pyobject(py)?.into_any().unbind(),
        None => py.None(),
    })
}

fn row_dict<'py>(py: Python<'py>, row: &Row) -> PyResult<Bound<'py, PyDict>> {
    let dict = PyDict::new(py);
    for (column, value) in row.columns.iter().zip(&row.values) {
        dict.set_item(column, to_py(py, value)?)?;
    }
    Ok(dict)
}

fn programming_error(py: Python<'_>, message: &str) -> PyErr {
    sqlite3_exception(py, "ProgrammingError", message, None)
}

/// Bind `parameters` to a statement whose parameters are `names` (in binding
/// order), with CPython 3.13 `sqlite3` semantics, `Modules/_sqlite/cursor.c`:
///
/// - a `dict` (or subclass) binds BY NAME, looked up without the `:`/`@`/`$`
///   prefix; a `?` placeholder or a missing key is a `ProgrammingError`;
/// - a tuple, list or other sequence binds BY POSITION through `len()` and
///   `seq[i]` -- not iteration, which is why a non-dict Mapping is indexed
///   with 0, 1, ... exactly as Python indexes it;
/// - anything else is `ProgrammingError("parameters are of unsupported type")`.
fn bind_parameters(
    py: Python<'_>,
    names: &[Option<String>],
    parameters: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<Value>> {
    let parameters = match parameters {
        Some(parameters) if !parameters.is_none() => parameters,
        _ => {
            if !names.is_empty() {
                return Err(programming_error(
                    py,
                    &format!(
                        "Incorrect number of bindings supplied. The current statement uses {}, \
                         and there are 0 supplied.",
                        names.len()
                    ),
                ));
            }
            return Ok(Vec::new());
        }
    };

    if let Ok(mapping) = parameters.cast::<PyDict>() {
        let mut values = Vec::with_capacity(names.len());
        for (index, name) in names.iter().enumerate() {
            let Some(name) = name else {
                return Err(programming_error(
                    py,
                    &format!(
                        "Binding {} has no name, but you supplied a dictionary \
                         (which has only names).",
                        index + 1
                    ),
                ));
            };
            let key = name.get(1..).unwrap_or_default();
            // `PyDict_GetItemWithError` semantics: a subclass's __missing__ is
            // NOT consulted, a plain lookup is.
            match mapping.get_item(key)? {
                Some(value) => values.push(to_value(&value, index)?),
                None => {
                    return Err(programming_error(
                        py,
                        &format!("You did not supply a value for binding parameter {name}."),
                    ));
                }
            }
        }
        return Ok(values);
    }

    // `PySequence_Check`: the TYPE defines item access (and it is not a dict,
    // handled above). Not pyo3's `PySequence` cast, which asks the
    // `collections.abc.Sequence` registry and so refuses what sqlite3 accepts.
    if !parameters.get_type().hasattr("__getitem__")? {
        return Err(programming_error(py, "parameters are of unsupported type"));
    }
    let sequence = parameters;
    let supplied = sequence.len()?;
    if supplied != names.len() {
        return Err(programming_error(
            py,
            &format!(
                "Incorrect number of bindings supplied. The current statement uses {}, \
                 and there are {supplied} supplied.",
                names.len()
            ),
        ));
    }
    if let Some((index, Some(name))) = names.iter().enumerate().find(|(_, name)| name.is_some()) {
        let warning = py.get_type::<PyDeprecationWarning>();
        PyErr::warn(
            py,
            &warning,
            &std::ffi::CString::new(format!(
                "Binding {} ('{name}') is a named parameter, but you supplied a sequence which \
                 requires nameless (qmark) placeholders. Starting with Python 3.14 an \
                 sqlite3.ProgrammingError will be raised.",
                index + 1
            ))
            .unwrap_or_default(),
            1,
        )?;
    }
    (0..supplied)
        .map(|index| to_value(&sequence.get_item(index)?, index))
        .collect()
}

/// A panic's payload as text.
fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Run `operation` with a Rust panic turned into an ordinary error.
///
/// pyo3 would otherwise raise `PanicException`, which derives from
/// `BaseException`: the codebase's deliberate `except Exception` failure
/// isolation would not catch it, and one bad row could abort a whole scan.
fn contain<T>(operation: impl FnOnce() -> sift_store::Result<T>) -> sift_store::Result<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)).unwrap_or_else(|payload| {
        Err(StoreError::Runtime(format!(
            "sift_rs panicked: {}",
            panic_message(payload.as_ref())
        )))
    })
}

/// `(profile_summary, input_hash, updated_at)`.
type SummaryCache = (Option<String>, Option<String>, Option<String>);

/// One SQLite connection, opened by `Store(path)`.
#[pyclass(name = "Store", module = "sift_rs", frozen)]
pub struct PyStore {
    inner: Mutex<Option<Store>>,
}

impl PyStore {
    fn run<T: Send>(
        &self,
        py: Python<'_>,
        operation: impl FnOnce(&Store) -> sift_store::Result<T> + Send,
    ) -> PyResult<T> {
        let result = py.detach(|| {
            // A panic while the lock was held poisons it. The connection is
            // still a valid SQLite handle -- SQLite's own state is never left
            // half-updated by a Rust unwind -- so the poison is cleared rather
            // than turning every later call, `close()` included, into an error.
            // Any transaction the panic left open is rolled back by SiftDB's
            // own `except BaseException: rollback()`.
            let guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.as_ref() {
                Some(store) => contain(|| operation(store)),
                None => Err(StoreError::Closed),
            }
        });
        result.map_err(|error| to_pyerr(py, error))
    }
}

#[pymethods]
impl PyStore {
    #[new]
    fn new(py: Python<'_>, path: String) -> PyResult<Self> {
        let store = py
            .detach(|| contain(|| Store::open(&path)))
            .map_err(|error| to_pyerr(py, error))?;
        Ok(Self {
            inner: Mutex::new(Some(store)),
        })
    }

    /// Close the connection. Closing twice is a no-op.
    fn close(&self, py: Python<'_>) -> PyResult<()> {
        let result = py.detach(|| {
            // Recovered, never refused: close must work after a panic.
            let mut guard = self
                .inner
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            match guard.take() {
                Some(store) => contain(|| store.close()),
                None => Ok(()),
            }
        });
        result.map_err(|error| to_pyerr(py, error))
    }

    /// TEST-ONLY: panics while holding the connection lock, so the suite can
    /// prove a panic arrives as `RuntimeError` and leaves the connection
    /// usable. `cfg(debug_assertions)`: present in `maturin develop` builds,
    /// absent from every release wheel.
    #[cfg(debug_assertions)]
    fn _debug_panic(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, |_| -> sift_store::Result<()> {
            panic!("deliberate test panic")
        })
    }

    fn configure(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, Store::configure)
    }

    fn initialize_tables(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, Store::initialize_tables)
    }

    fn commit(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, Store::commit)
    }

    fn rollback(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, Store::rollback)
    }

    /// `(column names, rows as tuples, rowcount, lastrowid)`.
    #[pyo3(signature = (sql, parameters=None))]
    fn execute<'py>(
        &self,
        py: Python<'py>,
        sql: String,
        parameters: Option<Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyTuple>> {
        // The statement's own parameter list decides how a dict or sequence
        // binds, so it is read first -- which is also Python's order.
        let statement = sql.clone();
        let names = self.run(py, move |store| store.parameter_names(&statement))?;
        let params = bind_parameters(py, &names, parameters.as_ref())?;
        let result = self.run(py, move |store| store.execute_raw(&sql, &params))?;
        let columns = PyTuple::new(py, &result.columns)?;
        let rows = PyList::empty(py);
        for row in &result.rows {
            let values: Vec<Py<PyAny>> = row
                .iter()
                .map(|value| to_py(py, value))
                .collect::<PyResult<_>>()?;
            rows.append(PyTuple::new(py, values)?)?;
        }
        PyTuple::new(
            py,
            [
                columns.into_any(),
                rows.into_any(),
                result.rowcount.into_pyobject(py)?.into_any(),
                result.lastrowid.into_pyobject(py)?.into_any(),
            ],
        )
    }

    fn clear_tables(&self, py: Python<'_>) -> PyResult<()> {
        self.run(py, Store::clear_tables)
    }

    fn get_or_create_username_id(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
    ) -> PyResult<i64> {
        let username = to_value(&username, 0)?;
        self.run(py, move |store| store.get_or_create_username_id(&username))
    }

    #[allow(clippy::too_many_arguments)]
    fn save_result(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
        site_name: Bound<'_, PyAny>,
        site_url: Bound<'_, PyAny>,
        status: Bound<'_, PyAny>,
        status_code: Bound<'_, PyAny>,
        query_time_ms: Bound<'_, PyAny>,
        error_context: Bound<'_, PyAny>,
        response_text: Bound<'_, PyAny>,
        ai_extraction: Bound<'_, PyAny>,
        ai_extraction_contract_hash: Bound<'_, PyAny>,
        force_ai_extraction: Bound<'_, PyAny>,
        confidence: Bound<'_, PyAny>,
        transport: Bound<'_, PyAny>,
    ) -> PyResult<i64> {
        let result = SaveResult {
            username: to_value(&username, 0)?,
            site_name: to_value(&site_name, 1)?,
            site_url: to_value(&site_url, 2)?,
            status: to_value(&status, 3)?,
            status_code: to_value(&status_code, 4)?,
            query_time_ms: to_value(&query_time_ms, 5)?,
            error_context: to_value(&error_context, 6)?,
            response_text: to_value(&response_text, 7)?,
            ai_extraction: to_value(&ai_extraction, 8)?,
            ai_extraction_contract_hash: to_value(&ai_extraction_contract_hash, 9)?,
            force_ai_extraction: to_value(&force_ai_extraction, 10)?,
            confidence: to_value(&confidence, 11)?,
            transport: to_value(&transport, 12)?,
        };
        self.run(py, move |store| store.save_result(&result))
    }

    fn get_pending_ai_extraction_ids(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
        contract_hash: Bound<'_, PyAny>,
    ) -> PyResult<Vec<i64>> {
        let (username, hash) = (to_value(&username, 0)?, to_value(&contract_hash, 1)?);
        self.run(py, move |store| {
            store.get_pending_ai_extraction_ids(&username, &hash)
        })
    }

    /// `(site_id, username, site_name, response_text, site_url)` or None.
    fn get_ai_extraction_job<'py>(
        &self,
        py: Python<'py>,
        site_id: Bound<'py, PyAny>,
        contract_hash: Bound<'py, PyAny>,
    ) -> PyResult<Option<Bound<'py, PyTuple>>> {
        let (site_id, hash) = (to_value(&site_id, 0)?, to_value(&contract_hash, 1)?);
        let job = self.run(py, move |store| {
            store.get_ai_extraction_job(&site_id, &hash)
        })?;
        job.map(|job| {
            PyTuple::new(
                py,
                [
                    job.site_id.into_pyobject(py)?.into_any().unbind(),
                    job.username.into_pyobject(py)?.into_any().unbind(),
                    job.site_name.into_pyobject(py)?.into_any().unbind(),
                    job.response_text.into_pyobject(py)?.into_any().unbind(),
                    optional_text(py, &job.site_url)?,
                ],
            )
        })
        .transpose()
    }

    fn update_result_ai_extraction(
        &self,
        py: Python<'_>,
        site_id: Bound<'_, PyAny>,
        ai_extraction: Bound<'_, PyAny>,
        contract_hash: Bound<'_, PyAny>,
        model_key: Bound<'_, PyAny>,
        reasoning: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let values = [
            to_value(&site_id, 0)?,
            to_value(&ai_extraction, 1)?,
            to_value(&contract_hash, 2)?,
            to_value(&model_key, 3)?,
            to_value(&reasoning, 4)?,
        ];
        self.run(py, move |store| {
            store.update_result_ai_extraction(
                &values[0], &values[1], &values[2], &values[3], &values[4],
            )
        })
    }

    fn update_username_profile_summary(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
        profile_summary: Bound<'_, PyAny>,
        input_hash: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let values = [
            to_value(&username, 0)?,
            to_value(&profile_summary, 1)?,
            to_value(&input_hash, 2)?,
        ];
        self.run(py, move |store| {
            store.update_username_profile_summary(&values[0], &values[1], &values[2])
        })
    }

    fn invalidate_username_profile_summary(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let username = to_value(&username, 0)?;
        self.run(py, move |store| {
            store.invalidate_username_profile_summary(&username)
        })
    }

    /// Rows of `(site_id, site_name, site_url, scanned_at, ai_extraction, hash)`.
    fn get_ai_profile_evidence<'py>(
        &self,
        py: Python<'py>,
        username: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyList>> {
        let username = to_value(&username, 0)?;
        let records = self.run(py, move |store| store.get_ai_profile_evidence(&username))?;
        let out = PyList::empty(py);
        for record in records {
            out.append(PyTuple::new(
                py,
                [
                    record.site_id.into_pyobject(py)?.into_any().unbind(),
                    record.site_name.into_pyobject(py)?.into_any().unbind(),
                    optional_text(py, &record.site_url)?,
                    optional_text(py, &record.scanned_at)?,
                    optional_text(py, &record.ai_extraction)?,
                    optional_text(py, &record.ai_extraction_contract_hash)?,
                ],
            )?)?;
        }
        Ok(out)
    }

    /// Rows in `SiteExtractionRecord` field order.
    fn get_site_extractions<'py>(
        &self,
        py: Python<'py>,
        username: Bound<'py, PyAny>,
    ) -> PyResult<Bound<'py, PyList>> {
        let username = to_value(&username, 0)?;
        let records = self.run(py, move |store| store.get_site_extractions(&username))?;
        let out = PyList::empty(py);
        for record in records {
            out.append(PyTuple::new(
                py,
                [
                    record.site_id.into_pyobject(py)?.into_any().unbind(),
                    record.site_name.into_pyobject(py)?.into_any().unbind(),
                    optional_text(py, &record.site_url)?,
                    optional_text(py, &record.scanned_at)?,
                    optional_text(py, &record.ai_extraction)?,
                    optional_text(py, &record.ai_extraction_contract_hash)?,
                    optional_text(py, &record.ai_extraction_model)?,
                    optional_text(py, &record.ai_extraction_reasoning)?,
                ],
            )?)?;
        }
        Ok(out)
    }

    fn get_extraction_model_counts(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
    ) -> PyResult<Vec<(Option<String>, i64)>> {
        let username = to_value(&username, 0)?;
        self.run(py, move |store| {
            store.get_extraction_model_counts(&username)
        })
    }

    fn get_profile_summary_cache(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
    ) -> PyResult<Option<SummaryCache>> {
        let username = to_value(&username, 0)?;
        let cache = self.run(py, move |store| store.get_profile_summary_cache(&username))?;
        Ok(cache.map(|cache| (cache.profile_summary, cache.input_hash, cache.updated_at)))
    }

    /// `(found, username)`: the stored value is returned raw, so "found" is
    /// separate from it.
    fn get_username_by_id(
        &self,
        py: Python<'_>,
        username_id: Bound<'_, PyAny>,
    ) -> PyResult<(bool, Py<PyAny>)> {
        let username_id = to_value(&username_id, 0)?;
        let found = self.run(py, move |store| store.get_username_by_id(&username_id))?;
        Ok(match found {
            Some(value) => (true, to_py(py, &value)?),
            None => (false, py.None()),
        })
    }

    fn get_username_overview(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
    ) -> PyResult<Option<(i64, i64, Py<PyAny>)>> {
        let username = to_value(&username, 0)?;
        let overview = self.run(py, move |store| store.get_username_overview(&username))?;
        overview
            .map(|o| {
                Ok((
                    o.total_sites,
                    o.claimed_sites,
                    to_py(py, &o.last_scanned_at)?,
                ))
            })
            .transpose()
    }

    #[allow(clippy::type_complexity)]
    fn list_usernames(
        &self,
        py: Python<'_>,
    ) -> PyResult<Vec<(Py<PyAny>, i64, i64, Py<PyAny>, bool)>> {
        let listing = self.run(py, Store::list_usernames)?;
        listing
            .into_iter()
            .map(|item| {
                Ok((
                    to_py(py, &item.username)?,
                    item.total_sites,
                    item.claimed_sites,
                    to_py(py, &item.last_scanned_at)?,
                    item.has_profile,
                ))
            })
            .collect()
    }

    fn delete_username(&self, py: Python<'_>, username: Bound<'_, PyAny>) -> PyResult<i64> {
        let username = to_value(&username, 0)?;
        self.run(py, move |store| store.delete_username(&username))
    }

    fn delete_retired_sites(
        &self,
        py: Python<'_>,
        username: Bound<'_, PyAny>,
        known_site_names: Vec<String>,
    ) -> PyResult<i64> {
        let username = to_value(&username, 0)?;
        let known: HashSet<String> = known_site_names.into_iter().collect();
        self.run(py, move |store| {
            store.delete_retired_sites(&username, &known)
        })
    }

    fn get_site_latencies(
        &self,
        py: Python<'_>,
        timeout_seconds: f64,
    ) -> PyResult<Vec<(Py<PyAny>, f64)>> {
        let latencies = self.run(py, move |store| store.get_site_latencies(timeout_seconds))?;
        latencies
            .into_iter()
            .map(|(name, mean)| Ok((to_py(py, &name)?, mean)))
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn save_calibration(
        &self,
        py: Python<'_>,
        site_name: Bound<'_, PyAny>,
        tier: Bound<'_, PyAny>,
        manifest_fingerprint: Bound<'_, PyAny>,
        calibrated_at: Bound<'_, PyAny>,
        reason: Bound<'_, PyAny>,
        detail: Bound<'_, PyAny>,
        known_user: Bound<'_, PyAny>,
    ) -> PyResult<()> {
        let calibration = Calibration {
            site_name: to_value(&site_name, 0)?,
            tier: to_value(&tier, 1)?,
            manifest_fingerprint: to_value(&manifest_fingerprint, 6)?,
            calibrated_at: to_value(&calibrated_at, 5)?,
            reason: to_value(&reason, 2)?,
            detail: to_value(&detail, 3)?,
            known_user: to_value(&known_user, 4)?,
        };
        self.run(py, move |store| store.save_calibration(&calibration))
    }

    fn delete_calibration(&self, py: Python<'_>, site_name: Bound<'_, PyAny>) -> PyResult<bool> {
        let site_name = to_value(&site_name, 0)?;
        self.run(py, move |store| store.delete_calibration(&site_name))
    }

    /// Rows as dicts in column order, like `dict(row)`.
    fn get_calibrations<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let rows = self.run(py, Store::get_calibrations)?;
        rows.iter().map(|row| row_dict(py, row)).collect()
    }

    fn get_saved_results<'py>(
        &self,
        py: Python<'py>,
        username: Bound<'py, PyAny>,
    ) -> PyResult<Vec<Bound<'py, PyDict>>> {
        let username = to_value(&username, 0)?;
        let rows = self.run(py, move |store| store.get_saved_results(&username))?;
        rows.iter().map(|row| row_dict(py, row)).collect()
    }
}

/// `default_database_path()` / `ai_config_path()` resolved by Rust against an
/// explicit environment, for the parity tests: Python resolves these itself.
#[pyfunction]
pub fn store_default_paths(environ: std::collections::HashMap<String, String>) -> (String, String) {
    (
        sift_store::paths::default_database_path(&environ)
            .to_string_lossy()
            .into_owned(),
        sift_store::paths::ai_config_path(&environ)
            .to_string_lossy()
            .into_owned(),
    )
}
