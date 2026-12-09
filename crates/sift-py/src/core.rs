//! The `sift-core` functions Python reaches: detection and the WMN adapter,
//! plus the `regexCheck` translation for parity tests.
//!
//! Every entry point returns `None` (Python `None`) when its input is outside
//! the exact shape the Rust side models -- a dict subclass, a bool where an
//! int belongs, a string with a lone surrogate, an int wider than 64 bits.
//! The Python caller then runs its own implementation, so the answer is
//! always Python's answer: Rust handles the canonical shape, which is every
//! call a real scan makes, and never guesses at the rest.

use pyo3::exceptions::{PyException, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString};
use serde_json::{Map, Number, Value};
use sift_core::detection::{self, Rule, RuleSide};
use sift_core::pyregex::{PyRegex, PyRegexError};
use sift_core::wmn::{self, EntryOutcome, RequestMethod, SiteRecord};

/// An exact `int` that fits in i64, or `None`.
fn exact_i64(value: &Bound<'_, PyAny>) -> Option<i64> {
    if value.is_exact_instance_of::<PyInt>() {
        value.extract::<i64>().ok()
    } else {
        None
    }
}

/// An exact `str` as UTF-8 without copying (CPython caches the UTF-8 form on
/// the string object), or `None`.
fn exact_str<'a>(value: &'a Bound<'_, PyAny>) -> Option<&'a str> {
    value.cast_exact::<PyString>().ok()?.to_str().ok()
}

/// One side of a rule, as `rule.get(key) or {}` then `.get("code")` and
/// `.get("string", "")` read it.
fn rule_side(rule: &Bound<'_, PyDict>, key: &str) -> Option<RuleSide> {
    let Some(side) = rule.get_item(key).ok()? else {
        return Some(RuleSide::default());
    };
    if side.is_none() {
        return Some(RuleSide::default());
    }
    let side = side.cast_exact::<PyDict>().ok()?;
    let code = match side.get_item("code").ok()? {
        None => None,
        Some(code) if code.is_none() => None,
        Some(code) => Some(exact_i64(&code)?),
    };
    // A `None` marker behaves exactly as an empty one in Python: both are
    // "no marker", and the only code reading the text needs both non-empty.
    let string = match side.get_item("string").ok()? {
        None => String::new(),
        Some(string) if string.is_none() => String::new(),
        Some(string) => exact_str(&string)?.to_owned(),
    };
    Some(RuleSide { code, string })
}

/// `detection.evaluate(rule, status_code, body)` as
/// `(exists, confidence_index, reason)`, or `None` to use Python.
///
/// The rule is re-read on every call. It is four small fields, which costs
/// far less than the substring search, and a cache keyed on the dict could
/// silently serve a rule that was edited in place.
#[pyfunction]
#[pyo3(signature = (rule, status_code, body))]
pub fn detection_evaluate(
    rule: &Bound<'_, PyAny>,
    status_code: &Bound<'_, PyAny>,
    body: &Bound<'_, PyAny>,
) -> Option<(Option<bool>, u8, String)> {
    let rule = rule.cast_exact::<PyDict>().ok()?;
    let rule = Rule {
        exists: rule_side(rule, "exists")?,
        missing: rule_side(rule, "missing")?,
    };
    let status_code = if status_code.is_none() {
        None
    } else {
        Some(exact_i64(status_code)?)
    };
    let body = if body.is_none() {
        None
    } else {
        Some(exact_str(body)?)
    };
    let verdict = detection::evaluate(&rule, status_code, body);
    Some((verdict.exists, verdict.confidence.index(), verdict.reason))
}

/// A Python value as JSON, for exactly the types `json.load` produces.
fn to_value(value: &Bound<'_, PyAny>) -> Option<Value> {
    if value.is_none() {
        return Some(Value::Null);
    }
    if value.is_exact_instance_of::<PyBool>() {
        return Some(Value::Bool(value.extract::<bool>().ok()?));
    }
    if value.is_exact_instance_of::<PyInt>() {
        return Some(Value::Number(value.extract::<i64>().ok()?.into()));
    }
    if value.is_exact_instance_of::<PyFloat>() {
        return Number::from_f64(value.extract::<f64>().ok()?).map(Value::Number);
    }
    if let Some(text) = exact_str(value) {
        return Some(Value::String(text.to_owned()));
    }
    if let Ok(list) = value.cast_exact::<PyList>() {
        return list
            .iter()
            .map(|item| to_value(&item))
            .collect::<Option<Vec<_>>>()
            .map(Value::Array);
    }
    if let Ok(dict) = value.cast_exact::<PyDict>() {
        let mut map = Map::with_capacity(dict.len());
        for (key, item) in dict.iter() {
            map.insert(exact_str(&key)?.to_owned(), to_value(&item)?);
        }
        return Some(Value::Object(map));
    }
    None
}

/// A site record as the dict `adapt_wmn_site` builds, key for key, in order.
fn record_to_dict<'py>(py: Python<'py>, record: &SiteRecord) -> PyResult<Bound<'py, PyDict>> {
    let side = |side: &RuleSide| -> PyResult<Bound<'py, PyDict>> {
        let dict = PyDict::new(py);
        dict.set_item("code", side.code)?;
        dict.set_item("string", &side.string)?;
        Ok(dict)
    };
    let detection = PyDict::new(py);
    detection.set_item("exists", side(&record.detection.exists)?)?;
    detection.set_item("missing", side(&record.detection.missing)?)?;

    let dict = PyDict::new(py);
    dict.set_item("url", &record.url)?;
    dict.set_item("urlProfile", &record.url_profile)?;
    dict.set_item("urlMain", &record.url_main)?;
    dict.set_item("username_claimed", &record.username_claimed)?;
    dict.set_item("known", &record.known)?;
    dict.set_item("category", &record.category)?;
    dict.set_item("isNSFW", record.is_nsfw)?;
    dict.set_item(
        "request_method",
        match record.request_method {
            RequestMethod::Get => "GET",
            RequestMethod::Post => "POST",
        },
    )?;
    dict.set_item("detection", detection)?;
    if let Some(payload) = &record.request_payload {
        dict.set_item("request_payload", payload)?;
    }
    if let Some(headers) = &record.headers {
        let header_dict = PyDict::new(py);
        for (key, value) in headers {
            header_dict.set_item(key, value)?;
        }
        dict.set_item("headers", header_dict)?;
    }
    if let Some(strip) = &record.strip_bad_char {
        dict.set_item("strip_bad_char", strip)?;
    }
    if let Some(protection) = &record.protection {
        dict.set_item("protection", protection)?;
    }
    Ok(dict)
}

fn entry_outcome(entry: &Bound<'_, PyAny>) -> Option<EntryOutcome> {
    match to_value(entry)? {
        Value::Object(map) => match wmn::adapt_entry(&map) {
            EntryOutcome::Unsupported(_) => None,
            outcome => Some(outcome),
        },
        _ => None,
    }
}

/// `wmn_adapter.adapt_wmn_site(entry)`: the record, `ValueError` for a
/// rejection, or `None` to use Python.
#[pyfunction]
pub fn wmn_adapt_site<'py>(
    py: Python<'py>,
    entry: &Bound<'py, PyAny>,
) -> PyResult<Option<Bound<'py, PyDict>>> {
    match entry_outcome(entry) {
        Some(EntryOutcome::Adapted(record)) => Ok(Some(record_to_dict(py, &record)?)),
        Some(EntryOutcome::Rejected(reason)) => Err(PyValueError::new_err(reason)),
        _ => Ok(None),
    }
}

/// The rejection text for an exception `adapt_wmn_site` raised, as
/// `adapt_wmn_manifest`'s two handlers word it. `None` for a
/// `BaseException` that is not an `Exception`, which Python lets through.
fn rejection_for(py: Python<'_>, error: &PyErr) -> Option<String> {
    let text = error
        .value(py)
        .str()
        .map_or_else(|_| String::new(), |s| s.to_string_lossy().into_owned());
    if error.is_instance_of::<PyValueError>(py) {
        Some(text)
    } else if error.is_instance_of::<PyException>(py) {
        Some(format!("unexpected adapter failure: {text}"))
    } else {
        None
    }
}

/// Sites and `(name, reason)` rejections, as `adapt_wmn_manifest` returns.
type AdaptedForPython<'py> = (Bound<'py, PyDict>, Vec<(String, String)>);

/// `wmn_adapter.adapt_wmn_manifest(raw)`, or `None` to use Python.
///
/// `fallback` is Python's `adapt_wmn_site`, called for an individual entry
/// whose shape Rust does not model, so one odd entry does not send the whole
/// manifest back to Python.
#[pyfunction]
pub fn wmn_adapt_manifest<'py>(
    py: Python<'py>,
    raw: &Bound<'py, PyAny>,
    fallback: &Bound<'py, PyAny>,
) -> PyResult<Option<AdaptedForPython<'py>>> {
    let Ok(raw) = raw.cast_exact::<PyDict>() else {
        return Ok(None);
    };
    let Some(entries) = raw.get_item("sites")? else {
        return Ok(None);
    };
    let Ok(entries) = entries.cast_exact::<PyList>() else {
        return Ok(None);
    };

    // Names first: a truthy non-string name, or a dict subclass whose `get`
    // may be overridden, is only filed faithfully by Python.
    let mut names = Vec::with_capacity(entries.len());
    for entry in entries.iter() {
        if entry.is_instance_of::<PyDict>() && !entry.is_exact_instance_of::<PyDict>() {
            return Ok(None);
        }
        let name = match entry.cast_exact::<PyDict>() {
            Err(_) => None,
            Ok(dict) => match dict.get_item("name")? {
                None => Some("<unnamed>".to_owned()),
                Some(name) if !name.is_truthy()? => Some("<unnamed>".to_owned()),
                Some(name) => match exact_str(&name) {
                    Some(name) => Some(name.to_owned()),
                    None => return Ok(None),
                },
            },
        };
        names.push(name);
    }

    let sites = PyDict::new(py);
    let mut rejected = Vec::new();
    for (entry, name) in entries.iter().zip(names) {
        let Some(name) = name else {
            rejected.push((
                "<malformed>".to_owned(),
                "entry is not an object".to_owned(),
            ));
            continue;
        };
        let record = match entry_outcome(&entry) {
            Some(EntryOutcome::Adapted(record)) => record_to_dict(py, &record)?.into_any(),
            Some(EntryOutcome::Rejected(reason)) => {
                rejected.push((name, reason));
                continue;
            }
            _ => match fallback.call1((&entry,)) {
                Ok(record) => record,
                Err(error) => match rejection_for(py, &error) {
                    Some(reason) => {
                        rejected.push((name, reason));
                        continue;
                    }
                    None => return Err(error),
                },
            },
        };
        if sites.contains(&name)? {
            rejected.push((name, "duplicate site name".to_owned()));
            continue;
        }
        sites.set_item(name, record)?;
    }
    Ok(Some((sites, rejected)))
}

/// `[re.search(pattern, text) is not None for text in texts]` through the
/// Rust translation. `None` when the pattern is not translatable (Python's
/// `re` must be used); `ValueError` when Python's `re` would reject it too.
///
/// For parity tests: the legacy `regexCheck` callers are not switched yet.
#[pyfunction]
pub fn pyregex_search_many(pattern: &str, texts: Vec<String>) -> PyResult<Option<Vec<bool>>> {
    match PyRegex::new(pattern) {
        Ok(regex) => Ok(Some(texts.iter().map(|text| regex.search(text)).collect())),
        Err(PyRegexError::Unsupported(_)) => Ok(None),
        Err(error @ PyRegexError::Invalid(_)) => Err(PyValueError::new_err(error.to_string())),
    }
}
