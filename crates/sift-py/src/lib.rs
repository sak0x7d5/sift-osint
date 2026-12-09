//! The temporary bridge that lets the Python package call the Rust port, built
//! by maturin into an extension module named `sift_rs`.
//!
//! The port moves one module at a time while Python keeps running the app, so
//! this crate is how a ported module gets used before the rest has caught up.
//! It is a separate, optional Python distribution (`sift-rs`), never a
//! dependency of `sift-osint`: without it, Python runs its own copy exactly as
//! before. The only Python code that imports it is `sift_osint/_rs.py`. It is
//! deleted once the Rust CLI and desktop app no longer need Python at all.

use pyo3::prelude::*;

mod aio;
mod browser;
mod core;
mod extract;
mod net;
mod store;

/// Names of the Python modules that have a Rust replacement in this build.
///
/// THE ONE PLACE A PORT IS ANNOUNCED. `sift_osint._rs.rust_enabled(name)`
/// switches a module to Rust only if its name is listed here, so a module is
/// added in the same change that makes its Rust version pass the existing
/// Python tests -- not earlier, or `SIFT_RS=all` would route callers to code
/// that is not there yet. Names match the Python module they replace, without
/// `.py` (for example `"detection"`).
pub const FEATURES: &[&str] = &[
    "detection",
    "wmn_adapter",
    "database",
    "http_engine",
    "playwright_engine",
];

#[pymodule]
mod sift_rs {
    use pyo3::prelude::*;

    #[pymodule_init]
    fn init(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add("__version__", env!("CARGO_PKG_VERSION"))
    }

    /// Names of the Python modules this build replaces. A fresh list each
    /// call, so a caller mutating it cannot change what the next caller sees.
    #[pyfunction]
    fn features() -> Vec<&'static str> {
        super::FEATURES.to_vec()
    }

    // sift-core: detection, the WMN adapter, and regexCheck translation.
    #[pymodule_export]
    use super::core::{
        detection_evaluate, pyregex_search_many, wmn_adapt_manifest, wmn_adapt_site,
    };

    // sift-store: the results database.
    #[pymodule_export]
    use super::store::{PyStore, store_default_paths};

    // The async bridge's test hook (a panic during result delivery).
    #[pymodule_export]
    use super::aio::_debug_delivery_panic;

    // sift-net: the browser-free engine.
    #[pymodule_export]
    use super::net::{NetError, PyHttpClient};

    // sift-browser: the CloakBrowser engine.
    #[pymodule_export]
    use super::browser::{BrowserError, PyBrowserEngine};

    // sift-extract: page text for the model. NOT in FEATURES: the Phase 5
    // corpus comparison found it short of parity, so `content_extraction`
    // stays on Python and these are reachable only by calling them directly.
    #[pymodule_export]
    use super::extract::{
        content_extraction_has_backend, content_extraction_inspect,
        content_extraction_inspect_supplied, content_extraction_strip_site_branding,
    };
}

#[cfg(test)]
mod tests {
    use super::FEATURES;

    #[test]
    fn feature_names_are_unique_module_names() {
        for (index, name) in FEATURES.iter().enumerate() {
            assert!(!name.is_empty(), "empty feature name");
            assert!(
                !name.contains(',') && name.trim() == *name && *name != "all",
                "{name:?} could not be named in SIFT_RS"
            );
            assert!(
                !FEATURES[..index].contains(name),
                "{name:?} is listed twice"
            );
        }
    }
}
