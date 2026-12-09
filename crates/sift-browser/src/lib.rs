//! The stealth-browser fetch engine: downloading CloakBrowser from its official
//! channel on first use, launching it with the same flags the Python package
//! passes, and driving pages over the DevTools protocol.
//!
//! It replaces the Python module `playwright_engine.py` and the slice of the
//! `cloakbrowser` package that module relies on. The browser binary is never
//! bundled (its license forbids redistribution), and the path to it stays
//! overridable (`CLOAKBROWSER_BINARY_PATH`) so the tool is not locked to one
//! vendor.
//!
//! - [`platform`]: platform tags and the pinned version.
//! - [`install`]: cache layout, consent-gated download, signature + checksum
//!   verification before unpacking, atomic unpack.
//! - [`args`]: the command line, matched against the one Playwright uses.
//! - [`process`]: launching the browser so that its whole process tree dies
//!   with us (Job Object on Windows, process group on Unix).
//! - [`engine`]: [`BrowserEngine`], the `PlaywrightEngine` surface.
//!
//! Known gap against the Python engine: Playwright's API request context uses
//! the browser context's own cookie jar (measured both ways: a cookie the API
//! receives is sent by a later page fetch, and the reverse).
//! [`BrowserEngine::fetch_with_api`] keeps a per-engine jar of its own, so a
//! set-cookie-then-redirect check works, but the API and page transports do
//! not see each other's cookies. Sharing is feasible (`Storage.getCookies` /
//! `Storage.setCookies` around each API request) and not yet done.

pub mod args;
pub mod engine;
pub mod install;
pub mod platform;
pub mod process;

pub use engine::{
    BrowserEngine, BrowserStatus, BrowserUnavailable, EngineConfig, FetchError, FetchResponse,
    RequestMethod, RequestPayload, WaitUntil,
};
pub use install::{InstallConfig, LicenseConsent, LicenseNotice};
