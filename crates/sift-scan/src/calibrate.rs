//! Calibration: prove, per site, which fetch method answers it correctly
//! (`calibration.py`, `sift-osint calibrate`).
//!
//! Every site is asked two questions whose answers are known: does a username
//! the manifest lists as existing come back CLAIMED, and does a random name
//! that cannot exist come back ABSENT? A tier (plain HTTP, then the browser)
//! is trusted for a site only when it gets both right in
//! [`STABILITY_ROUNDS`] rounds in a row, each with a fresh random name. The
//! cheapest passing tier is stored; a site no tier passes is stored as
//! `unverified` with a machine-readable reason.
//!
//! Every probe goes through the scan's own request building and judgement
//! ([`build_probe`], [`probe_site`], [`classify`]), so a tier that passes
//! here passed on the exact question the scan asks.
//!
//! The run: every site over plain HTTP; only the ones that fail go to the
//! browser, which is started only if there is at least one. Each site is
//! saved the moment its result is final, BEFORE its `site` event, so a
//! stopped run keeps everything decided before the stop. A browser that will
//! not start leaves those sites not calibrated (not stored at all: an
//! untested site must stay uncalibrated, never be recorded as unverified),
//! and the run still completes. One site failing, even by panicking, never
//! costs the run its other sites.
//!
//! WMN records have no `regexCheck`, so no probe is ever ILLEGAL here and the
//! random names are never filtered by a site rule.

use std::collections::{BTreeMap, HashMap};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;

use futures::FutureExt as _;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sift_core::result::QueryStatus;
use sift_core::wmn::{SiteRecord, normalize_username};
use sift_store::db::{Calibration, SiftDb};
use sift_store::pyjson::{DumpOptions, dumps};
use tokio::sync::mpsc;
use tokio::task::JoinSet;

use crate::auto::{TIER_BROWSER, TIER_HTTP, manifest_fingerprint};
use crate::events::{BrowserState, EventError, MessageLevel, Overrides, SettingSource};
use crate::fetch::{BrowserFailure, EngineSettings, Fetcher, StatusSink};
use crate::plan::{Manifest, ScanEnvironment, proxy_check, resolve_settings, select_sites};
use crate::probe::{NO_RESPONSE_LABEL, build_probe, classify, probe_site};
use crate::run::CancelToken;

/// How many consecutive clean rounds a tier needs. Two is the minimum that
/// catches a rule which flips between runs.
pub const STABILITY_ROUNDS: usize = 2;

pub const ABSENT_PREFIX: &str = "zq";
pub const ABSENT_SUFFIX_LENGTH: usize = 10;

/// An undecided answer with one of these statuses is a block, not a rule
/// problem: the site refused to answer at all.
pub const BLOCKING_STATUSES: [u16; 4] = [401, 403, 429, 503];

pub const TIER_UNVERIFIED: &str = "unverified";

/// The tier-level reason a known user was decided ABSENT. On its own it may
/// be a cheap tier lying; it becomes `absent_everywhere` only when every tier
/// tried says so.
pub const TIER_REASON_ABSENT: &str = "absent";

/// Marks an ERROR raised by calibration's own code rather than by the fetch.
pub const PROBE_FAILED_PREFIX: &str = "probe failed: ";

/// `DEFAULT_CALIBRATION_TIMEOUT_S`. Not the scan's timeout setting: Python's
/// `--timeout` defaults to 30 whatever the config says.
pub const DEFAULT_CALIBRATION_TIMEOUT_S: f64 = 30.0;

// ------------------------------------------------------------ verdicts

/// What one probe concluded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Claimed,
    Absent,
    Undecided,
    Waf,
    Error,
    /// The username fails the site's own `regexCheck` (legacy rules only).
    Illegal,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "claimed",
            Self::Absent => "absent",
            Self::Undecided => "undecided",
            Self::Waf => "waf",
            Self::Error => "error",
            Self::Illegal => "illegal",
        }
    }
}

/// Why no tier earned a site. Stable strings: they are stored and emitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnverifiedReason {
    /// WAF fingerprint, or an undecided response with a blocking status.
    Blocked,
    /// Every tier decided every known user ABSENT.
    AbsentEverywhere,
    Undecided,
    NetworkError,
    /// A tier passed one round and failed the next.
    Unstable,
    /// The random absent name came back CLAIMED.
    ClaimedBoth,
}

impl UnverifiedReason {
    /// In Python's declaration order, which the rule-health report follows.
    pub const ALL: [Self; 6] = [
        Self::Blocked,
        Self::AbsentEverywhere,
        Self::Undecided,
        Self::NetworkError,
        Self::Unstable,
        Self::ClaimedBoth,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Blocked => "blocked",
            Self::AbsentEverywhere => "absent_everywhere",
            Self::Undecided => "undecided",
            Self::NetworkError => "network_error",
            Self::Unstable => "unstable",
            Self::ClaimedBoth => "claimed_both",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeVerdict {
    pub verdict: Verdict,
    pub username: String,
    pub reason: Option<String>,
    pub http_status: Option<u16>,
}

impl ProbeVerdict {
    fn new(verdict: Verdict, username: &str, reason: Option<String>, status: Option<u16>) -> Self {
        Self {
            verdict,
            username: username.to_owned(),
            reason,
            http_status: status,
        }
    }

    fn as_json(&self) -> serde_json::Value {
        json!({
            "verdict": self.verdict.as_str(),
            "username": self.username,
            "reason": self.reason,
            "http_status": self.http_status,
        })
    }
}

/// One site on one tier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TierOutcome {
    pub tier: &'static str,
    pub passed: bool,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub known_user: Option<String>,
    pub probes: Vec<ProbeVerdict>,
}

impl TierOutcome {
    fn new(tier: &'static str) -> Self {
        Self {
            tier,
            passed: false,
            reason: None,
            detail: None,
            known_user: None,
            probes: Vec::new(),
        }
    }

    fn failed(tier: &'static str, reason: UnverifiedReason, detail: String) -> Self {
        Self {
            reason: Some(reason.as_str().to_owned()),
            detail: Some(detail),
            ..Self::new(tier)
        }
    }

    fn as_json(&self) -> serde_json::Value {
        json!({
            "passed": self.passed,
            "reason": self.reason,
            "detail": self.detail,
            "known_user": self.known_user,
            "probes": self.probes.iter().map(ProbeVerdict::as_json).collect::<Vec<_>>(),
        })
    }
}

/// One site's stored result, plus what each tier saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SiteCalibration {
    pub site_name: String,
    pub tier: String,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub known_user: Option<String>,
    pub known_primary: Option<String>,
    pub calibrated_at: String,
    pub manifest_fingerprint: String,
    pub tiers: Vec<TierOutcome>,
}

impl SiteCalibration {
    /// A later known user earned the site because the first did not answer.
    pub fn alternate_rescued(&self) -> bool {
        self.tier != TIER_UNVERIFIED
            && self.known_user.is_some()
            && self.known_user != self.known_primary
    }

    /// The row as the app reads it back: just calibrated, so never stale.
    pub fn row(&self) -> CalibrationRowView {
        CalibrationRowView {
            site_name: self.site_name.clone(),
            tier: self.tier.clone(),
            reason: self.reason.clone(),
            detail: self.detail.clone(),
            known_user: self.known_user.clone(),
            calibrated_at: Some(self.calibrated_at.clone()),
            stale: false,
        }
    }

    fn as_json(&self) -> serde_json::Value {
        let tiers: serde_json::Map<String, serde_json::Value> = self
            .tiers
            .iter()
            .map(|t| (t.tier.to_owned(), t.as_json()))
            .collect();
        json!({
            "site": self.site_name,
            "tier": self.tier,
            "reason": self.reason,
            "detail": self.detail,
            "known_user": self.known_user,
            "known_primary": self.known_primary,
            "alternate_rescued": self.alternate_rescued(),
            "calibrated_at": self.calibrated_at,
            "manifest_fingerprint": self.manifest_fingerprint,
            "tiers": tiers,
        })
    }
}

// ------------------------------------------------------------ pure helpers

/// The manifest's known users in order, falling back to `username_claimed`.
pub fn known_usernames(record: &SiteRecord) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for name in &record.known {
        if !name.is_empty() && !seen.contains(name) {
            seen.push(name.clone());
        }
    }
    if seen.is_empty() && !record.username_claimed.is_empty() {
        seen.push(record.username_claimed.clone());
    }
    seen
}

/// A small seedable generator for the random absent names (splitmix64).
/// Seeded from the OS for a real run; a negative control needs names nobody
/// registered, not cryptographic strength.
#[derive(Debug, Clone)]
pub struct NameRng(u64);

impl NameRng {
    pub fn from_seed(seed: u64) -> Self {
        Self(seed)
    }

    pub fn from_os() -> Self {
        let mut bytes = [0u8; 8];
        if getrandom::getrandom(&mut bytes).is_err() {
            use std::hash::{BuildHasher, RandomState};
            bytes = RandomState::new().hash_one(0u8).to_le_bytes();
        }
        Self(u64::from_le_bytes(bytes))
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }

    /// An independent generator for one site's task.
    pub fn split(&mut self) -> Self {
        Self(self.next_u64())
    }
}

const ABSENT_ALPHABETS: [&str; 3] = [
    "abcdefghijklmnopqrstuvwxyz0123456789",
    "abcdefghijklmnopqrstuvwxyz",
    "0123456789",
];
const ABSENT_ATTEMPTS_PER_ALPHABET: usize = 32;

/// A random username that cannot plausibly exist: `zq` + 10 of `[a-z0-9]`,
/// never one already used. (Python also honours a legacy `regexCheck`,
/// falling back to letters-only and digits-only; WMN records have none, so
/// the first alphabet always serves.)
pub fn absent_username(rng: &mut NameRng, avoid: &[String]) -> Option<String> {
    for alphabet in ABSENT_ALPHABETS {
        let chars: Vec<char> = alphabet.chars().collect();
        for _ in 0..ABSENT_ATTEMPTS_PER_ALPHABET {
            let mut name = String::from(ABSENT_PREFIX);
            for _ in 0..ABSENT_SUFFIX_LENGTH {
                name.push(chars[rng.below(chars.len())]);
            }
            if !avoid.contains(&name) {
                return Some(name);
            }
        }
    }
    None
}

/// Collapse one probe into the reason vocabulary (`_probe_class`).
fn probe_class(probe: &ProbeVerdict) -> &'static str {
    match probe.verdict {
        Verdict::Absent => TIER_REASON_ABSENT,
        Verdict::Claimed => UnverifiedReason::ClaimedBoth.as_str(),
        Verdict::Waf => UnverifiedReason::Blocked.as_str(),
        // A probe that could not even be built failed before the network.
        Verdict::Error
            if probe
                .reason
                .as_deref()
                .unwrap_or_default()
                .starts_with(PROBE_FAILED_PREFIX) =>
        {
            UnverifiedReason::Undecided.as_str()
        }
        Verdict::Error => UnverifiedReason::NetworkError.as_str(),
        Verdict::Undecided
            if probe
                .http_status
                .is_some_and(|s| BLOCKING_STATUSES.contains(&s)) =>
        {
            UnverifiedReason::Blocked.as_str()
        }
        _ => UnverifiedReason::Undecided.as_str(),
    }
}

/// Why no known user came back CLAIMED on one tier: one class when every
/// known user agrees; mixed answers mean a block if one was seen, else
/// undecided.
fn known_failure_reason(probes: &[ProbeVerdict]) -> &'static str {
    let mut classes: Vec<&'static str> = probes.iter().map(probe_class).collect();
    classes.sort_unstable();
    classes.dedup();
    match classes.as_slice() {
        [only] => only,
        _ if classes.contains(&UnverifiedReason::Blocked.as_str()) => {
            UnverifiedReason::Blocked.as_str()
        }
        _ => UnverifiedReason::Undecided.as_str(),
    }
}

/// Python's `repr()` of a string.
pub fn py_repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() => {
                let n = c as u32;
                if n < 0x100 {
                    out.push_str(&format!("\\x{n:02x}"));
                } else if n < 0x10000 {
                    out.push_str(&format!("\\u{n:04x}"));
                } else {
                    out.push_str(&format!("\\U{n:08x}"));
                }
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

fn describe(probe: &ProbeVerdict) -> String {
    let mut text = format!("{} {}", py_repr(&probe.username), probe.verdict.as_str());
    if let Some(status) = probe.http_status {
        text = format!("{text} (HTTP {status})");
    }
    if let Some(reason) = probe.reason.as_deref().filter(|r| !r.is_empty()) {
        text = format!("{text}: {reason}");
    }
    text
}

/// `(tier, reason, detail, known_user)` for a site from its tier outcomes:
/// the cheapest passing tier wins; with no pass, `unstable`, then
/// `claimed_both`, then `absent_everywhere` only if EVERY tier said absent,
/// otherwise the most capable tier's reason unless it was "absent".
pub fn combine_tiers(
    http: &TierOutcome,
    browser: Option<&TierOutcome>,
) -> (String, Option<String>, Option<String>, Option<String>) {
    if http.passed {
        return (
            TIER_HTTP.to_owned(),
            None,
            http.detail.clone(),
            http.known_user.clone(),
        );
    }
    if let Some(browser) = browser.filter(|b| b.passed) {
        return (
            TIER_BROWSER.to_owned(),
            None,
            browser.detail.clone(),
            browser.known_user.clone(),
        );
    }
    // Python's `tried` is [browser, http]; the detail lists them reversed.
    let tried: Vec<&TierOutcome> = browser.into_iter().chain([http]).collect();
    let detail = tried
        .iter()
        .rev()
        .map(|o| format!("{}: {}", o.tier, o.detail.as_deref().unwrap_or("None")))
        .collect::<Vec<_>>()
        .join("; ");
    let reasons: Vec<Option<&str>> = tried.iter().map(|o| o.reason.as_deref()).collect();
    let unverified = |reason: &str| {
        (
            TIER_UNVERIFIED.to_owned(),
            Some(reason.to_owned()),
            Some(detail.clone()),
            None,
        )
    };
    for priority in [UnverifiedReason::Unstable, UnverifiedReason::ClaimedBoth] {
        if reasons.contains(&Some(priority.as_str())) {
            return unverified(priority.as_str());
        }
    }
    if reasons.iter().all(|r| *r == Some(TIER_REASON_ABSENT)) {
        return unverified(UnverifiedReason::AbsentEverywhere.as_str());
    }
    for reason in &reasons {
        if *reason != Some(TIER_REASON_ABSENT) {
            // Python would store a None reason as null here; it never is.
            return (
                TIER_UNVERIFIED.to_owned(),
                reason.map(str::to_owned),
                Some(detail.clone()),
                None,
            );
        }
    }
    unverified(UnverifiedReason::Undecided.as_str())
}

// ------------------------------------------------------------ probing

/// One probe of one site for one username, judged exactly as the scan
/// would. Never fails.
pub async fn probe(
    engine: &dyn Fetcher,
    record: &SiteRecord,
    username: &str,
    timeout: Duration,
) -> ProbeVerdict {
    let site_username = normalize_username(username, record.strip_bad_char.as_deref());
    let spec = build_probe(engine.fixed_transport(), record, &site_username);
    let response = probe_site(engine, record, &site_username, &spec, timeout, false).await;
    let status = match &response.result {
        Err(fail) => {
            return ProbeVerdict::new(Verdict::Error, username, Some(fail.label.clone()), None);
        }
        Ok(None) => {
            return ProbeVerdict::new(
                Verdict::Error,
                username,
                Some(NO_RESPONSE_LABEL.to_owned()),
                None,
            );
        }
        Ok(Some(response)) => Some(response.status),
    };
    let (query, _confidence, context) = classify(record, &site_username, &response.result);
    match query {
        QueryStatus::Claimed => ProbeVerdict::new(Verdict::Claimed, username, None, status),
        QueryStatus::Available => ProbeVerdict::new(Verdict::Absent, username, None, status),
        QueryStatus::Waf => ProbeVerdict::new(
            Verdict::Waf,
            username,
            Some("WAF fingerprint matched".to_owned()),
            status,
        ),
        _ => ProbeVerdict::new(Verdict::Undecided, username, context, status),
    }
}

/// The pass/fail test for one site on one tier. Round 1: known users in
/// manifest order until one is CLAIMED, alongside the first random name.
/// Later rounds: the user that worked and a fresh random name, concurrently.
/// Every round must be CLAIMED + ABSENT.
pub async fn calibrate_tier(
    engine: &dyn Fetcher,
    tier: &'static str,
    record: &SiteRecord,
    timeout: Duration,
    rng: &mut NameRng,
) -> TierOutcome {
    let knowns = known_usernames(record);
    if knowns.is_empty() {
        return TierOutcome::failed(
            tier,
            UnverifiedReason::Undecided,
            "the manifest lists no known username".to_owned(),
        );
    }
    let mut used: Vec<String> = Vec::new();
    let mut next_absent = |rng: &mut NameRng| {
        let name = absent_username(rng, &used);
        if let Some(name) = &name {
            used.push(name.clone());
        }
        name
    };
    let Some(first_absent) = next_absent(rng) else {
        return TierOutcome::failed(
            tier,
            UnverifiedReason::Undecided,
            "no random username satisfies the site's regexCheck".to_owned(),
        );
    };

    let mut outcome = TierOutcome::new(tier);
    let knowns_round = async {
        let mut probes = Vec::new();
        let mut working = None;
        for username in &knowns {
            let result = probe(engine, record, username, timeout).await;
            let claimed = result.verdict == Verdict::Claimed;
            probes.push(result);
            if claimed {
                working = Some(username.clone());
                break;
            }
        }
        (probes, working)
    };
    let ((known_probes, working), absent_result) =
        futures::join!(knowns_round, probe(engine, record, &first_absent, timeout));
    outcome.probes.extend(known_probes.iter().cloned());
    outcome.probes.push(absent_result.clone());

    let Some(working) = working else {
        outcome.reason = Some(known_failure_reason(&known_probes).to_owned());
        outcome.detail = Some(format!(
            "no known user came back claimed: {}",
            known_probes
                .iter()
                .map(describe)
                .collect::<Vec<_>>()
                .join(", ")
        ));
        return outcome;
    };
    outcome.known_user = Some(working.clone());
    if absent_result.verdict != Verdict::Absent {
        outcome.reason = Some(probe_class(&absent_result).to_owned());
        outcome.detail = Some(format!(
            "known user {} claimed, but the absent control {}",
            py_repr(&working),
            describe(&absent_result)
        ));
        return outcome;
    }

    for round in 2..=STABILITY_ROUNDS {
        let Some(absent_name) = next_absent(rng) else {
            outcome.reason = Some(UnverifiedReason::Undecided.as_str().to_owned());
            outcome.detail =
                Some("no second random username satisfies the site's regexCheck".to_owned());
            return outcome;
        };
        let (known_result, absent_result) = futures::join!(
            probe(engine, record, &working, timeout),
            probe(engine, record, &absent_name, timeout)
        );
        outcome
            .probes
            .extend([known_result.clone(), absent_result.clone()]);
        if known_result.verdict != Verdict::Claimed || absent_result.verdict != Verdict::Absent {
            outcome.reason = Some(UnverifiedReason::Unstable.as_str().to_owned());
            outcome.detail = Some(format!(
                "passed round 1, then round {round} gave {} and {}",
                describe(&known_result),
                describe(&absent_result)
            ));
            return outcome;
        }
    }
    outcome.passed = true;
    outcome.detail = Some(format!(
        "known user {} claimed and random names absent in {STABILITY_ROUNDS} rounds",
        py_repr(&working)
    ));
    outcome
}

// ------------------------------------------------------------ wire types

/// `start_calibration`'s input (`TAURI_UI_PLAN.md` 4.3). Absent means
/// "not asked": concurrency and nsfw then come from config, the timeout is
/// [`DEFAULT_CALIBRATION_TIMEOUT_S`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalibrationRequest {
    #[serde(default)]
    pub sites: Option<Vec<String>>,
    #[serde(default)]
    pub concurrency: Option<i64>,
    #[serde(default)]
    pub timeout: Option<f64>,
    #[serde(default)]
    pub nsfw: Option<bool>,
}

/// One calibration as the app shows it (`CalibrationRow` in types.ts).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CalibrationRowView {
    pub site_name: String,
    pub tier: String,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub known_user: Option<String>,
    pub calibrated_at: Option<String>,
    pub stale: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationBrowserState {
    Installing,
    Starting,
    Ready,
    Unavailable,
}

impl From<BrowserState> for CalibrationBrowserState {
    fn from(state: BrowserState) -> Self {
        match state {
            BrowserState::Installing => Self::Installing,
            BrowserState::Starting => Self::Starting,
            BrowserState::Ready => Self::Ready,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalibrationOutcomeKind {
    Completed,
    Interrupted,
    Failed,
}

/// Sites decided this run, per tier, and how many were left untested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierCounts {
    pub http: u64,
    pub browser: u64,
    pub unverified: u64,
    pub not_calibrated: u64,
}

/// The calibration stream (`CalibrationEvent` in types.ts). `finished` is
/// always the last event, sent exactly once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CalibrationEvent {
    Started {
        job_id: String,
        total: u64,
    },
    BrowserStatus {
        state: CalibrationBrowserState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<EventError>,
    },
    /// Sent after the row is saved.
    Site {
        row: CalibrationRowView,
    },
    Message {
        level: MessageLevel,
        code: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Finished {
        outcome: CalibrationOutcomeKind,
        tiers: TierCounts,
        /// The sites that needed the browser when it could not be had, by
        /// name (case-insensitive). Not in plan 4.3's sketch; the caution
        /// callout lists them.
        not_calibrated_sites: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<EventError>,
    },
}

impl CalibrationEvent {
    pub fn is_finished(&self) -> bool {
        matches!(self, Self::Finished { .. })
    }
}

// ------------------------------------------------------------ the run

/// What a run decided, kept even when it is stopped part-way.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CalibrationRun {
    /// Every site saved this run, in the order they finished.
    pub results: Vec<SiteCalibration>,
    /// Sites that needed the browser when it could not be started; not
    /// stored.
    pub not_calibrated: Vec<String>,
    pub browser_error: Option<String>,
    pub interrupted: bool,
}

impl CalibrationRun {
    pub fn tiers(&self) -> TierCounts {
        let mut counts = TierCounts {
            not_calibrated: self.not_calibrated.len() as u64,
            ..TierCounts::default()
        };
        for result in &self.results {
            match result.tier.as_str() {
                TIER_HTTP => counts.http += 1,
                TIER_BROWSER => counts.browser += 1,
                _ => counts.unverified += 1,
            }
        }
        counts
    }
}

/// How a run ended; the same facts as its `finished` event.
#[derive(Debug, Clone, PartialEq)]
pub struct CalibrationOutcome {
    pub outcome: CalibrationOutcomeKind,
    pub exit_code: i32,
    pub error: Option<EventError>,
    pub run: CalibrationRun,
    pub cleanup_errors: Vec<String>,
}

struct Emitter<F: FnMut(CalibrationEvent)> {
    sink: F,
    finished: bool,
    browser_state: Option<CalibrationBrowserState>,
}

impl<F: FnMut(CalibrationEvent)> Emitter<F> {
    fn emit(&mut self, event: CalibrationEvent) {
        if self.finished {
            return;
        }
        self.finished = event.is_finished();
        (self.sink)(event);
    }

    fn message(&mut self, level: MessageLevel, code: &str, text: String, detail: Option<String>) {
        self.emit(CalibrationEvent::Message {
            level,
            code: code.to_owned(),
            text,
            detail,
        });
    }

    fn browser(&mut self, state: CalibrationBrowserState, error: Option<EventError>) {
        if self.browser_state == Some(state) && error.is_none() {
            return;
        }
        self.browser_state = Some(state);
        self.emit(CalibrationEvent::BrowserStatus { state, error });
    }
}

/// What a run checks, once everything it needs from outside is resolved.
#[derive(Debug, Clone)]
pub struct CalibrationPlan {
    pub selected: Manifest,
    pub missing: Vec<String>,
    pub concurrency: usize,
    pub timeout: Duration,
    pub proxy: Option<String>,
    /// Values that came from the config file, for the run to echo.
    pub from_config: Vec<(String, String)>,
}

/// Everything `start_calibration` refuses before a run starts:
/// `invalid_input`, `proxy_invalid`, `manifest_unavailable`, and a site
/// list that matches nothing. The run does the same checks again.
pub fn plan_calibration(
    request: &CalibrationRequest,
    env: &ScanEnvironment,
) -> Result<CalibrationPlan, (EventError, i32)> {
    let overrides = Overrides {
        concurrency: request.concurrency,
        nsfw: request.nsfw,
        ..Overrides::default()
    };
    let resolved = resolve_settings(&env.stored, Some(&overrides));
    if resolved.concurrency.value < 1 {
        return Err((
            EventError::new(
                "invalid_input",
                format!(
                    "concurrency: Invalid concurrency value: {}. Concurrency must be at least 1.",
                    resolved.concurrency.value
                ),
            ),
            2,
        ));
    }
    let timeout = request.timeout.unwrap_or(DEFAULT_CALIBRATION_TIMEOUT_S);
    if !timeout.is_finite() || timeout <= 0.0 {
        return Err((
            EventError::new(
                "invalid_input",
                format!(
                    "timeout: Invalid timeout value: {timeout}. Timeout must be a positive number."
                ),
            ),
            2,
        ));
    }
    let proxy = match &resolved.proxy.value {
        Some(proxy) => proxy_check(proxy).map_err(|e| (e, 2))?,
        None => None,
    };
    let manifest = env.load_manifest().map_err(|e| (e, 1))?;
    let sites = request.sites.as_deref().filter(|s| !s.is_empty());
    let selection = select_sites(&manifest, resolved.nsfw.value, sites);
    if selection.selected.is_empty() {
        return Err((
            EventError::new("invalid_input", "None of the requested sites are available"),
            1,
        ));
    }
    let mut from_config = Vec::new();
    if resolved.concurrency.source == SettingSource::Config {
        from_config.push((
            "concurrency".to_owned(),
            resolved.concurrency.value.to_string(),
        ));
    }
    if resolved.nsfw.source == SettingSource::Config {
        from_config.push(("nsfw sites".to_owned(), resolved.nsfw.value.to_string()));
    }
    if resolved.proxy.source == SettingSource::Config
        && let Some(proxy) = &resolved.proxy.value
    {
        from_config.push(("proxy".to_owned(), proxy.clone()));
    }
    Ok(CalibrationPlan {
        selected: selection.selected,
        missing: selection.missing,
        concurrency: resolved.concurrency.value.max(1) as usize,
        timeout: Duration::from_secs_f64(timeout),
        proxy,
        from_config,
    })
}

/// `_now_iso`: Python's `isoformat(timespec="seconds")` in UTC.
pub fn iso_utc(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn panic_text(panic: &(dyn std::any::Any + Send)) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".to_owned())
}

/// Calibrate the sites a request names (all of them when it names none).
/// Events go to `sink` as they happen; `finished` is always the last.
pub async fn run_calibration<F>(
    job_id: &str,
    request: &CalibrationRequest,
    env: &ScanEnvironment,
    sink: F,
    cancel: CancelToken,
) -> CalibrationOutcome
where
    F: FnMut(CalibrationEvent) + Send,
{
    run_calibration_seeded(job_id, request, env, sink, cancel, NameRng::from_os()).await
}

/// [`run_calibration`] with the random names drawn from `rng`.
pub async fn run_calibration_seeded<F>(
    job_id: &str,
    request: &CalibrationRequest,
    env: &ScanEnvironment,
    sink: F,
    cancel: CancelToken,
    rng: NameRng,
) -> CalibrationOutcome
where
    F: FnMut(CalibrationEvent) + Send,
{
    let mut em = Emitter {
        sink,
        finished: false,
        browser_state: None,
    };
    let mut run = CalibrationRun::default();
    let mut cleanup = Vec::new();
    let body = AssertUnwindSafe(body(
        job_id,
        request,
        env,
        &mut em,
        &cancel,
        rng,
        &mut run,
        &mut cleanup,
    ))
    .catch_unwind()
    .await;
    let (outcome, exit_code, error) = match body {
        Ok(Ok(())) if run.interrupted => (CalibrationOutcomeKind::Interrupted, 130, None),
        Ok(Ok(())) => (CalibrationOutcomeKind::Completed, 0, None),
        Ok(Err((error, code))) => (CalibrationOutcomeKind::Failed, code, Some(error)),
        Err(panic) => (
            CalibrationOutcomeKind::Failed,
            1,
            Some(
                EventError::new("internal", "Calibration stopped on an internal error")
                    .with_detail(panic_text(panic.as_ref())),
            ),
        ),
    };
    if !cleanup.is_empty() {
        em.message(
            MessageLevel::Warning,
            "cleanup_failed",
            "Something could not be closed cleanly after calibration".to_owned(),
            Some(cleanup.join("; ")),
        );
    }
    em.emit(CalibrationEvent::Finished {
        outcome,
        tiers: run.tiers(),
        not_calibrated_sites: run.not_calibrated.clone(),
        error: error.clone(),
    });
    CalibrationOutcome {
        outcome,
        exit_code,
        error,
        run,
        cleanup_errors: cleanup,
    }
}

/// Everything one site's result needs, to save and report it.
struct Finisher<'a> {
    db: &'a mut SiftDb,
    selected: &'a Manifest,
    env: &'a ScanEnvironment,
}

impl Finisher<'_> {
    fn finish<F: FnMut(CalibrationEvent)>(
        &mut self,
        em: &mut Emitter<F>,
        run: &mut CalibrationRun,
        name: &str,
        http: TierOutcome,
        browser: Option<TierOutcome>,
    ) {
        let Some(record) = self.selected.get(name) else {
            return;
        };
        let (tier, reason, detail, known_user) = combine_tiers(&http, browser.as_ref());
        let result = SiteCalibration {
            site_name: name.to_owned(),
            tier,
            reason,
            detail,
            known_user,
            known_primary: known_usernames(record).into_iter().next(),
            calibrated_at: iso_utc(self.env.clock()),
            manifest_fingerprint: manifest_fingerprint(record),
            tiers: [Some(http), browser].into_iter().flatten().collect(),
        };
        let text = |value: &Option<String>| value.clone().map_or(Value::Null, Value::Text);
        let saved = self.db.save_calibration(&Calibration {
            site_name: Value::Text(result.site_name.clone()),
            tier: Value::Text(result.tier.clone()),
            manifest_fingerprint: Value::Text(result.manifest_fingerprint.clone()),
            calibrated_at: Value::Text(result.calibrated_at.clone()),
            reason: text(&result.reason),
            detail: text(&result.detail),
            known_user: text(&result.known_user),
        });
        // One row the database refused costs that site, not the run.
        if let Err(error) = saved {
            em.message(
                MessageLevel::Error,
                "generic",
                format!("{name}: the calibration could not be saved"),
                Some(error.to_string()),
            );
            return;
        }
        em.emit(CalibrationEvent::Site { row: result.row() });
        run.results.push(result);
    }
}

type TierTasks = (JoinSet<TierOutcome>, HashMap<tokio::task::Id, String>);

fn spawn_tier(
    engine: &Arc<dyn Fetcher>,
    tier: &'static str,
    sites: &[(String, SiteRecord)],
    timeout: Duration,
    rng: &mut NameRng,
) -> TierTasks {
    let mut tasks = JoinSet::new();
    let mut names = HashMap::new();
    for (name, record) in sites {
        let engine = engine.clone();
        let record = record.clone();
        let mut site_rng = rng.split();
        let handle = tasks.spawn(async move {
            calibrate_tier(engine.as_ref(), tier, &record, timeout, &mut site_rng).await
        });
        names.insert(handle.id(), name.clone());
    }
    (tasks, names)
}

/// The next finished site, or None when all are done. A task that panicked
/// is that site's failure (`calibration failed: ...`), never the run's.
async fn next_site(
    tier: &'static str,
    tasks: &mut JoinSet<TierOutcome>,
    names: &mut HashMap<tokio::task::Id, String>,
) -> Option<(String, TierOutcome)> {
    loop {
        match tasks.join_next_with_id().await? {
            Ok((id, outcome)) => {
                if let Some(name) = names.remove(&id) {
                    return Some((name, outcome));
                }
            }
            Err(error) => {
                let Some(name) = names.remove(&error.id()) else {
                    continue;
                };
                let detail = if error.is_panic() {
                    format!(
                        "calibration failed: panic: {}",
                        panic_text(&*error.into_panic())
                    )
                } else {
                    format!("calibration failed: {error}")
                };
                return Some((
                    name,
                    TierOutcome::failed(tier, UnverifiedReason::Undecided, detail),
                ));
            }
        }
    }
}

async fn close_engine(engine: Arc<dyn Fetcher>, label: &str, cleanup: &mut Vec<String>) {
    if let Err(error) = engine.close().await {
        cleanup.push(format!("{label}: {error}"));
    }
}

#[allow(clippy::too_many_arguments)]
async fn body<F: FnMut(CalibrationEvent) + Send>(
    job_id: &str,
    request: &CalibrationRequest,
    env: &ScanEnvironment,
    em: &mut Emitter<F>,
    cancel: &CancelToken,
    mut rng: NameRng,
    run: &mut CalibrationRun,
    cleanup: &mut Vec<String>,
) -> Result<(), (EventError, i32)> {
    if let Some(error) = &env.stored_error {
        em.message(
            MessageLevel::Warning,
            "config_unreadable",
            format!("Saved settings could not be read; using defaults: {error}"),
            None,
        );
    }
    let plan = plan_calibration(request, env);
    if let Ok(plan) = &plan {
        if !plan.from_config.is_empty() {
            em.message(
                MessageLevel::Info,
                "settings_from_config",
                format!(
                    "From saved settings: {}",
                    plan.from_config
                        .iter()
                        .map(|(k, v)| format!("{k} {v}"))
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None,
            );
        }
        if !plan.missing.is_empty() {
            em.message(
                MessageLevel::Warning,
                "sites_not_found",
                format!(
                    "Requested sites were not found: {}",
                    plan.missing.join(", ")
                ),
                None,
            );
        }
        if let Some(proxy) = &plan.proxy {
            em.message(
                MessageLevel::Info,
                "proxy_in_use",
                format!("Using proxy {proxy}"),
                None,
            );
        }
    }
    let plan = plan?;
    let mut db = SiftDb::open(&env.db_path.to_string_lossy()).map_err(|error| {
        (
            EventError::new(
                "database_unavailable",
                "The results database could not be opened",
            )
            .with_detail(error.to_string()),
            1,
        )
    })?;
    let result = calibrate_sites(
        job_id, &plan, env, em, cancel, &mut rng, run, cleanup, &mut db,
    )
    .await;
    if let Err(error) = db.close() {
        cleanup.push(format!("database: {error}"));
    }
    result
}

#[allow(clippy::too_many_arguments)]
async fn calibrate_sites<F: FnMut(CalibrationEvent) + Send>(
    job_id: &str,
    plan: &CalibrationPlan,
    env: &ScanEnvironment,
    em: &mut Emitter<F>,
    cancel: &CancelToken,
    rng: &mut NameRng,
    run: &mut CalibrationRun,
    cleanup: &mut Vec<String>,
    db: &mut SiftDb,
) -> Result<(), (EventError, i32)> {
    let mut finisher = Finisher {
        db,
        selected: &plan.selected,
        env,
    };
    em.emit(CalibrationEvent::Started {
        job_id: job_id.to_owned(),
        total: plan.selected.len() as u64,
    });
    let settings = EngineSettings {
        concurrency: plan.concurrency,
        proxy: plan.proxy.clone(),
    };

    // Plain HTTP for every site.
    let http = tokio::select! {
        biased;
        () = cancel.cancelled() => {
            run.interrupted = true;
            return Ok(());
        }
        http = env.engines.start_http(&settings) => http,
    }
    .map_err(|error| {
        (
            EventError::new("internal", "The HTTP engine could not start").with_detail(error),
            1,
        )
    })?;
    let sites: Vec<(String, SiteRecord)> = plan
        .selected
        .iter()
        .map(|(n, r)| (n.clone(), r.clone()))
        .collect();
    let (mut tasks, mut names) = spawn_tier(&http, TIER_HTTP, &sites, plan.timeout, rng);
    let mut escalate: BTreeMap<String, TierOutcome> = BTreeMap::new();
    loop {
        let next = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            next = next_site(TIER_HTTP, &mut tasks, &mut names) => Some(next),
        };
        match next {
            None => {
                tasks.abort_all();
                while tasks.join_next().await.is_some() {}
                close_engine(http, "http engine", cleanup).await;
                run.interrupted = true;
                return Ok(());
            }
            Some(None) => break,
            Some(Some((name, outcome))) if outcome.passed => {
                finisher.finish(em, run, &name, outcome, None);
            }
            Some(Some((name, outcome))) => {
                escalate.insert(name, outcome);
            }
        }
    }
    close_engine(http, "http engine", cleanup).await;
    if escalate.is_empty() {
        return Ok(());
    }

    em.message(
        MessageLevel::Info,
        "generic",
        format!("Escalating {} sites to the browser", escalate.len()),
        Some("plain HTTP could not prove them".to_owned()),
    );
    let (status_tx, mut status_rx) = mpsc::unbounded_channel::<BrowserState>();
    let status: StatusSink = Arc::new(move |state| {
        let _ = status_tx.send(state);
    });
    let start = env.engines.start_browser(&settings, status);
    tokio::pin!(start);
    let started = loop {
        tokio::select! {
            biased;
            () = cancel.cancelled() => {
                run.interrupted = true;
                return Ok(());
            }
            Some(state) = status_rx.recv() => em.browser(state.into(), None),
            result = &mut start => break result,
        }
    };
    while let Ok(state) = status_rx.try_recv() {
        em.browser(state.into(), None);
    }
    let browser = match started {
        Ok(browser) => browser,
        Err(failure) => {
            browser_unavailable(em, run, &failure, escalate.into_keys().collect());
            return Ok(());
        }
    };

    let sites: Vec<(String, SiteRecord)> = escalate
        .keys()
        .filter_map(|n| plan.selected.get(n).map(|r| (n.clone(), r.clone())))
        .collect();
    let (mut tasks, mut names) = spawn_tier(&browser, TIER_BROWSER, &sites, plan.timeout, rng);
    loop {
        let next = tokio::select! {
            biased;
            () = cancel.cancelled() => None,
            Some(state) = status_rx.recv() => {
                em.browser(state.into(), None);
                continue;
            }
            next = next_site(TIER_BROWSER, &mut tasks, &mut names) => Some(next),
        };
        match next {
            None => {
                tasks.abort_all();
                while tasks.join_next().await.is_some() {}
                run.interrupted = true;
                break;
            }
            Some(None) => break,
            Some(Some((name, outcome))) => {
                if let Some(http) = escalate.remove(&name) {
                    finisher.finish(em, run, &name, http, Some(outcome));
                }
            }
        }
    }
    close_engine(browser, "browser", cleanup).await;
    Ok(())
}

fn browser_unavailable<F: FnMut(CalibrationEvent)>(
    em: &mut Emitter<F>,
    run: &mut CalibrationRun,
    failure: &BrowserFailure,
    mut names: Vec<String>,
) {
    names.sort_by_cached_key(|n| (n.to_lowercase(), n.clone()));
    run.browser_error = Some(failure.message.clone());
    run.not_calibrated = names;
    em.browser(
        CalibrationBrowserState::Unavailable,
        Some(
            EventError::new(failure.code, "The stealth browser could not be started")
                .with_detail(failure.message.clone()),
        ),
    );
    em.message(
        MessageLevel::Warning,
        "not_calibrated",
        format!(
            "{} sites not calibrated: the browser was unavailable",
            run.not_calibrated.len()
        ),
        Some(run.not_calibrated.join(", ")),
    );
}

// ------------------------------------------------------------ reporting

/// `calibration.as_json`: the rule-health summary plus every site, sorted
/// keys, ASCII only, indented by two, as Python prints it.
pub fn as_json(run: &CalibrationRun) -> String {
    let mut results: Vec<&SiteCalibration> = run.results.iter().collect();
    results.sort_by_cached_key(|r| r.site_name.to_lowercase());
    let counts = run.tiers();
    let mut unverified: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
    let mut alternates = Vec::new();
    for result in &results {
        if result.tier == TIER_UNVERIFIED {
            let reason = result
                .reason
                .clone()
                .unwrap_or_else(|| "undecided".to_owned());
            let entry = unverified.entry(reason).or_insert_with(|| json!([]));
            if let Some(list) = entry.as_array_mut() {
                list.push(json!(result.site_name));
            }
        } else if result.alternate_rescued() {
            alternates.push(json!({
                "site": result.site_name,
                "known_primary": result.known_primary,
                "known_user": result.known_user,
            }));
        }
    }
    let by_reason: serde_json::Map<String, serde_json::Value> = unverified
        .iter()
        .map(|(k, v)| (k.clone(), json!(v.as_array().map_or(0, Vec::len))))
        .collect();
    let payload = json!({
        "calibrated": results.len(),
        "counts": {"http": counts.http, "browser": counts.browser, "unverified": counts.unverified},
        "unverified_by_reason": by_reason,
        "unverified": unverified,
        "alternate_known_user": alternates,
        "not_calibrated": run.not_calibrated,
        "browser_error": run.browser_error,
        "interrupted": run.interrupted,
        "sites": results.iter().map(|r| r.as_json()).collect::<Vec<_>>(),
    });
    dumps(
        &payload,
        DumpOptions {
            indent: Some(2),
            sort_keys: true,
            ensure_ascii: true,
            separators: None,
        },
    )
}

/// `report_rule_health`, as plain lines for the CLI.
pub fn rule_health_lines(run: &CalibrationRun) -> Vec<String> {
    let counts = run.tiers();
    let mut lines = vec![
        format!(
            "RULE HEALTH: {} sites calibrated{}",
            run.results.len(),
            if run.interrupted {
                "; interrupted, results so far kept"
            } else {
                ""
            }
        ),
        format!(
            "http {} · browser {} · unverified {}",
            counts.http, counts.browser, counts.unverified
        ),
    ];
    let mut sorted: Vec<&SiteCalibration> = run.results.iter().collect();
    sorted.sort_by_cached_key(|r| r.site_name.to_lowercase());
    for reason in UnverifiedReason::ALL {
        let names: Vec<&str> = sorted
            .iter()
            .filter(|r| {
                r.tier == TIER_UNVERIFIED
                    && r.reason.as_deref().unwrap_or("undecided") == reason.as_str()
            })
            .map(|r| r.site_name.as_str())
            .collect();
        if !names.is_empty() {
            lines.push(format!("unverified, {}: {}", reason.as_str(), names.len()));
            lines.push(format!("  {}", names.join(", ")));
        }
    }
    let alternates: Vec<String> = sorted
        .iter()
        .filter(|r| r.tier != TIER_UNVERIFIED && r.alternate_rescued())
        .map(|r| {
            format!(
                "{} ({} instead of {})",
                r.site_name,
                r.known_user.as_deref().unwrap_or_default(),
                r.known_primary.as_deref().unwrap_or_default()
            )
        })
        .collect();
    if !alternates.is_empty() {
        lines.push(format!(
            "{} sites passed only with a later known user (the first listed did not answer)",
            alternates.len()
        ));
        lines.push(format!("  {}", alternates.join(", ")));
    }
    if !run.not_calibrated.is_empty() {
        lines.push(format!(
            "{} sites not calibrated: the browser was unavailable",
            run.not_calibrated.len()
        ));
        lines.push(format!("  {}", run.not_calibrated.join(", ")));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pv(verdict: Verdict, reason: Option<&str>, status: Option<u16>) -> ProbeVerdict {
        ProbeVerdict::new(verdict, "u", reason.map(str::to_owned), status)
    }

    fn tier(tier: &'static str, passed: bool, reason: Option<&str>) -> TierOutcome {
        TierOutcome {
            passed,
            reason: reason.map(str::to_owned),
            detail: Some(format!("{tier} detail")),
            known_user: passed.then(|| "known".to_owned()),
            ..TierOutcome::new(tier)
        }
    }

    #[test]
    fn probe_classes_follow_python() {
        assert_eq!(probe_class(&pv(Verdict::Absent, None, Some(404))), "absent");
        assert_eq!(
            probe_class(&pv(Verdict::Claimed, None, Some(200))),
            "claimed_both"
        );
        assert_eq!(probe_class(&pv(Verdict::Waf, None, Some(200))), "blocked");
        assert_eq!(
            probe_class(&pv(Verdict::Error, Some("Timeout Error"), None)),
            "network_error"
        );
        assert_eq!(
            probe_class(&pv(Verdict::Error, Some("probe failed: KeyError: x"), None)),
            "undecided"
        );
        assert_eq!(
            probe_class(&pv(Verdict::Undecided, None, Some(403))),
            "blocked"
        );
        assert_eq!(
            probe_class(&pv(Verdict::Undecided, None, Some(200))),
            "undecided"
        );
    }

    #[test]
    fn mixed_known_answers_prefer_a_block() {
        let absent = pv(Verdict::Absent, None, Some(404));
        let waf = pv(Verdict::Waf, None, Some(200));
        let error = pv(Verdict::Error, Some("DNS Error"), None);
        assert_eq!(
            known_failure_reason(&[absent.clone(), absent.clone()]),
            "absent"
        );
        assert_eq!(known_failure_reason(&[absent.clone(), waf]), "blocked");
        assert_eq!(known_failure_reason(&[absent, error]), "undecided");
    }

    #[test]
    fn tiers_combine_as_python_combines_them() {
        let http_ok = tier("http", true, None);
        assert_eq!(combine_tiers(&http_ok, None).0, "http");
        let http_bad = tier("http", false, Some("absent"));
        let browser_ok = tier("browser", true, None);
        let (t, r, d, k) = combine_tiers(&http_bad, Some(&browser_ok));
        assert_eq!(
            (t.as_str(), r, d.as_deref(), k.as_deref()),
            ("browser", None, Some("browser detail"), Some("known"))
        );
        let both = |h: Option<&str>, b: Option<&str>| {
            combine_tiers(&tier("http", false, h), Some(&tier("browser", false, b)))
        };
        let (t, r, d, _) = both(Some("absent"), Some("absent"));
        assert_eq!(t, "unverified");
        assert_eq!(r.as_deref(), Some("absent_everywhere"));
        assert_eq!(
            d.as_deref(),
            Some("http: http detail; browser: browser detail")
        );
        assert_eq!(
            both(Some("blocked"), Some("unstable")).1.as_deref(),
            Some("unstable")
        );
        assert_eq!(
            both(Some("claimed_both"), Some("blocked")).1.as_deref(),
            Some("claimed_both")
        );
        // The browser's reason first, unless it was "absent".
        assert_eq!(
            both(Some("network_error"), Some("blocked")).1.as_deref(),
            Some("blocked")
        );
        assert_eq!(
            both(Some("network_error"), Some("absent")).1.as_deref(),
            Some("network_error")
        );
    }

    #[test]
    fn absent_names_are_fresh_and_shaped() {
        let mut rng = NameRng::from_seed(7);
        let first = absent_username(&mut rng, &[]).unwrap();
        assert_eq!(first.len(), 12);
        assert!(first.starts_with("zq"));
        assert!(
            first[2..]
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        );
        let second = absent_username(&mut rng, std::slice::from_ref(&first)).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn repr_and_iso_match_python() {
        assert_eq!(py_repr("bob"), "'bob'");
        assert_eq!(py_repr("o'neil"), "\"o'neil\"");
        assert_eq!(py_repr("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(py_repr("tab\there"), "'tab\\there'");
        assert_eq!(py_repr("é"), "'é'");
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00+00:00");
        assert_eq!(iso_utc(1_772_359_200), "2026-03-01T10:00:00+00:00");
        assert_eq!(
            crate::auto::parse_iso_seconds(&iso_utc(1_795_000_123)),
            Some(1_795_000_123)
        );
    }
}
