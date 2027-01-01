//! The scan orchestrator: running every site as its own task, choosing a
//! transport per site, resume, and the event stream the CLI and the desktop
//! app both render (`TAURI_UI_PLAN.md` section 4).
//!
//! It replaces the scan half of `sherlock.py` and `auto_transport.py`. One
//! site, or one cleanup step, failing never aborts the scan: every site is
//! its own task and every closer is attempted.
//!
//! - [`plan_scan`]: what a resume would do, read-only.
//! - [`run_scan`]: one run, as [`ScanEvent`]s, ending in a [`RunOutcome`].
//! - [`reduce`]: the shared progress reducer both consumers count with.
//!
//! With `analyse`, the AI passes (`sift-ai`) run inside the scan ([`ai`]).
//!
//! - [`calibrate::run_calibration`]: per-site tier calibration (`calibration.py`).
//!
//! Not here yet: the legacy `data.json` manifest and its `regexCheck`
//! (so no `illegal` results are produced: WMN records have no username
//! rule).

pub mod ai;
pub mod auto;
pub mod calibrate;
pub mod events;
pub mod fetch;
pub mod places;
pub mod plan;
pub mod probe;
pub mod redirect;
pub mod resume;
pub mod run;

pub use ai::AiEnvironment;
pub use events::ProfileRequest;
pub use events::{
    Anchor, EventBody, EventError, Fallback, Overrides, PageWords, Progress, ResolvedSettings,
    ScanCounts, ScanEvent, ScanMode, ScanPlan, ScanRequest, SiteResult, SiteStatus,
    TransportChoice, TransportSummary, WaitReason, reduce,
};
pub use fetch::{
    BrowserFailure, EngineProvider, EngineSettings, FetchFail, FetchResult, Fetcher, RealEngines,
    Resp, StatusSink,
};
pub use plan::{
    Manifest, ScanEnvironment, plan_scan, proxy_check, resolve_settings, validate_request,
};
pub use run::{CancelToken, RunOutcome, run_profile, run_scan};
/// The proxy fast mode falls back to when none is set (for `app_status`).
pub use sift_net::system_proxy_summary;
