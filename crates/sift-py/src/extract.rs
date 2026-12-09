//! The `sift-extract` functions Python reaches: `content_extraction.py`'s
//! `inspect_profile_content`, and `strip_site_branding` for parity tests.
//!
//! Same contract as `core.rs`: `None` means "Python decides". It is returned
//! for input the port does not model (a `str` with a lone surrogate, JSON
//! nested deeper than the Rust reader goes), for every HTML page when this
//! build has no trafilatura backend (the `extract-html` feature), and for a
//! Rust panic, which is contained here rather than surfacing as
//! `PanicException`: the Python copy is always there, and an extraction that
//! raised would be retried as pending on every later run. Where Python itself
//! raises `ValueError` for an input, so does this.
//!
//! The extraction runs with the GIL released; Python calls it from
//! `asyncio.to_thread` today, and other threads keep running meanwhile.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::{PyString, PyTuple};
use sift_extract::{Backend, Diagnostics, Error, PageMetadata, SiteIdentity};

fn exact_str<'a>(value: &'a Bound<'_, PyAny>) -> Option<&'a str> {
    value.cast_exact::<PyString>().ok()?.to_str().ok()
}

fn optional_str(value: &Bound<'_, PyAny>) -> Option<Option<String>> {
    if value.is_none() {
        Some(None)
    } else {
        Some(Some(exact_str(value)?.to_owned()))
    }
}

/// `(content, outcome, response_chars, saw_markup, metadata_fields,
/// main_content_method, main_content_chars, prepared_content_chars,
/// truncated)`, the fields of `ProfileContentDiagnostics` in order.
type DiagnosticsTuple<'py> = (
    String,
    &'static str,
    usize,
    bool,
    Bound<'py, PyTuple>,
    &'static str,
    usize,
    usize,
    bool,
);

fn to_tuple(py: Python<'_>, diagnostics: Diagnostics) -> PyResult<DiagnosticsTuple<'_>> {
    Ok((
        diagnostics.content,
        diagnostics.outcome,
        diagnostics.response_chars,
        diagnostics.saw_markup,
        PyTuple::new(py, diagnostics.metadata_fields)?,
        diagnostics.main_content_method,
        diagnostics.main_content_chars,
        diagnostics.prepared_content_chars,
        diagnostics.truncated,
    ))
}

/// Run `operation`, with a panic turned into "Python decides".
fn contain<T>(operation: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation))
        .unwrap_or(Err(Error::Unsupported("sift_rs panicked")))
}

/// `inspect_profile_content(response_text, searched_username=..., site_name=...,
/// site_url=...)` as a tuple, or `None` to run Python.
#[pyfunction]
#[pyo3(signature = (response_text, searched_username, site_name, site_url))]
pub fn content_extraction_inspect<'py>(
    py: Python<'py>,
    response_text: &Bound<'py, PyAny>,
    searched_username: &Bound<'py, PyAny>,
    site_name: &Bound<'py, PyAny>,
    site_url: &Bound<'py, PyAny>,
) -> PyResult<Option<DiagnosticsTuple<'py>>> {
    let (Some(text), Some(username), Some(name), Some(url)) = (
        exact_str(response_text),
        exact_str(searched_username),
        exact_str(site_name),
        optional_str(site_url),
    ) else {
        return Ok(None);
    };
    let site = SiteIdentity {
        name: name.to_owned(),
        url,
    };
    let result =
        py.detach(|| contain(|| sift_extract::inspect_profile_content(text, username, &site)));
    match result {
        Ok(diagnostics) => Ok(Some(to_tuple(py, diagnostics)?)),
        Err(Error::Value(message)) => Err(PyValueError::new_err(message)),
        Err(Error::Unsupported(_)) => Ok(None),
    }
}

/// The trafilatura results a caller already has, as a backend.
struct Supplied {
    extract: Option<String>,
    html2txt: Option<String>,
    metadata: Option<PageMetadata>,
}

impl Backend for Supplied {
    fn extract_markdown(&self, _html: &str) -> Option<String> {
        self.extract.clone()
    }
    fn html2txt(&self, _html: &str) -> Option<String> {
        self.html2txt.clone()
    }
    fn metadata(&self, _html: &str) -> Option<PageMetadata> {
        self.metadata.clone()
    }
}

/// [`content_extraction_inspect`] with Python trafilatura's own results
/// supplied (`extract(...)`, `html2txt(...)`, and `extract_metadata(...)` as
/// `(title, description, author)` or `None`), instead of trafilatura-rust's.
///
/// A parity hook, not a production path: it separates the module's own logic,
/// which must match Python exactly on every page, from the trafilatura port
/// underneath it, which is measured separately.
#[pyfunction]
#[pyo3(signature = (response_text, searched_username, site_name, site_url, extracted, html2txt, metadata))]
#[allow(clippy::too_many_arguments)]
pub fn content_extraction_inspect_supplied<'py>(
    py: Python<'py>,
    response_text: &Bound<'py, PyAny>,
    searched_username: &Bound<'py, PyAny>,
    site_name: &Bound<'py, PyAny>,
    site_url: &Bound<'py, PyAny>,
    extracted: &Bound<'py, PyAny>,
    html2txt: &Bound<'py, PyAny>,
    metadata: &Bound<'py, PyAny>,
) -> PyResult<Option<DiagnosticsTuple<'py>>> {
    let (Some(text), Some(username), Some(name), Some(url), Some(extracted), Some(html2txt)) = (
        exact_str(response_text),
        exact_str(searched_username),
        exact_str(site_name),
        optional_str(site_url),
        optional_str(extracted),
        optional_str(html2txt),
    ) else {
        return Ok(None);
    };
    let metadata = if metadata.is_none() {
        None
    } else {
        let Ok((title, description, author)) =
            metadata.extract::<(Bound<'py, PyAny>, Bound<'py, PyAny>, Bound<'py, PyAny>)>()
        else {
            return Ok(None);
        };
        let (Some(title), Some(description), Some(author)) = (
            optional_str(&title),
            optional_str(&description),
            optional_str(&author),
        ) else {
            return Ok(None);
        };
        Some(PageMetadata {
            title,
            description,
            author,
        })
    };
    let backend = Supplied {
        extract: extracted,
        html2txt,
        metadata,
    };
    let site = SiteIdentity {
        name: name.to_owned(),
        url,
    };
    let result = py.detach(|| {
        contain(|| {
            sift_extract::inspect_profile_content_with(Some(&backend), text, username, &site)
        })
    });
    match result {
        Ok(diagnostics) => Ok(Some(to_tuple(py, diagnostics)?)),
        Err(Error::Value(message)) => Err(PyValueError::new_err(message)),
        Err(Error::Unsupported(_)) => Ok(None),
    }
}

/// `strip_site_branding(title, site_name=..., site_url=...)`, or `None` to run
/// Python.
#[pyfunction]
#[pyo3(signature = (title, site_name, site_url))]
pub fn content_extraction_strip_site_branding(
    title: &Bound<'_, PyAny>,
    site_name: &Bound<'_, PyAny>,
    site_url: &Bound<'_, PyAny>,
) -> PyResult<Option<String>> {
    let (Some(title), Some(name), Some(url)) = (
        exact_str(title),
        exact_str(site_name),
        optional_str(site_url),
    ) else {
        return Ok(None);
    };
    match contain(|| sift_extract::strip_site_branding(title, name, url.as_deref())) {
        Ok(stripped) => Ok(Some(stripped)),
        Err(Error::Value(message)) => Err(PyValueError::new_err(message)),
        Err(Error::Unsupported(_)) => Ok(None),
    }
}

/// Whether this build carries the trafilatura backend, i.e. whether HTML
/// pages can be answered at all.
#[pyfunction]
pub fn content_extraction_has_backend() -> bool {
    sift_extract::default_backend().is_some()
}
