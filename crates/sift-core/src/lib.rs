//! The shared vocabulary of a scan: result types, the per-site detection
//! rules, and the site manifest they are read from.
//!
//! Every other crate depends on this one and it depends on none of them, so it
//! holds only pure logic with no I/O beyond reading a local manifest file. It
//! replaces the Python modules `result.py`, `detection.py`, `wmn_adapter.py`,
//! `sites.py`, `investigation_context.py`, `ai_rate_limit.py` and
//! `pass_one_runtime.py`.
//!
//! Behaviour matches the Python copies exactly, including every reason and
//! error string a caller can see -- those are stored in the database and
//! asserted on by tests. Where that needs CPython's own string semantics
//! (`casefold`, `str.split()`, `repr`, `urlsplit`, `re.search`), the
//! [`pyunicode`], [`pyurl`] and [`pyregex`] modules provide them.

pub mod detection;
pub mod investigation_context;
pub mod pass_one_runtime;
pub mod profile_fields;
pub mod pyregex;
pub mod pyunicode;
pub mod pyurl;
pub mod rate_limit;
pub mod result;
pub mod sites;
pub mod wmn;
