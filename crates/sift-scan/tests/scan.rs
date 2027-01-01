//! The orchestrator against fake engines (no network, no browser) and a temp
//! copy of `tests/golden/sample.sqlite`, plus one run of the real HTTP engine
//! against a local server.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use indexmap::IndexMap;
use rusqlite::types::Value;
use sift_core::wmn::SiteRecord;
use sift_scan::events::{
    BrowserState, Fallback, FastModeReason, RunOutcomeKind, UnavailableReason,
};
use sift_scan::{
    BrowserFailure, CancelToken, EngineProvider, EngineSettings, EventBody, FetchFail, FetchResult,
    Fetcher, Manifest, Overrides, RealEngines, Resp, ScanEnvironment, ScanEvent, ScanMode,
    ScanRequest, SiteStatus, StatusSink, TransportChoice, WaitReason, plan_scan, reduce, run_scan,
};
use sift_store::config::SiftSettings;
use sift_store::db::{Calibration, SaveResult, SiftDb};

const CLAIMED: &str = "<html>PROFILE_MARKER</html>";
const ABSENT: &str = "NOT_FOUND_MARKER";

// ------------------------------------------------------------ fixtures

fn record(slug: &str, nsfw: bool) -> SiteRecord {
    serde_json::from_value(serde_json::json!({
        "url": format!("https://{slug}.test/{{}}"),
        "urlProfile": format!("https://{slug}.test/{{}}"),
        "urlMain": format!("https://{slug}.test/"),
        "username_claimed": "known",
        "known": ["known"],
        "category": if nsfw { "xx NSFW xx" } else { "social" },
        "isNSFW": nsfw,
        "request_method": "GET",
        "detection": {
            "exists": {"code": 200, "string": "PROFILE_MARKER"},
            "missing": {"code": 404, "string": "NOT_FOUND_MARKER"}
        }
    }))
    .expect("record")
}

fn slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// The golden sites minus Eta (so Eta is retired), plus one new site.
fn manifest(extra: &[&str]) -> Arc<Manifest> {
    let mut sites = IndexMap::new();
    for name in [
        "ExampleSite Alpha",
        "ExampleSite Beta",
        "ExampleSite Gamma",
        "ExampleSite Delta",
        "ExampleSite Epsilon",
        "ExampleSite Zeta",
        "ExampleSite Theta",
        "NewSite One",
    ]
    .iter()
    .chain(extra)
    {
        sites.insert((*name).to_owned(), record(&slug(name), false));
    }
    Arc::new(sites)
}

fn golden_copy(dir: &Path) -> PathBuf {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/sample.sqlite");
    let target = dir.join("sample.sqlite");
    std::fs::copy(source, &target).expect("copy golden db");
    target
}

#[derive(Clone)]
enum Behaviour {
    Respond(u16, &'static str),
    Fail(&'static str),
    Panic,
    Hang,
    /// The browser dies on this fetch: it fails, and so does every later one.
    Crash,
}

struct FakeFetcher {
    fixed: Option<&'static str>,
    /// By URL; anything else is CLAIMED.
    pages: HashMap<String, Behaviour>,
    closed: AtomicUsize,
    calls: Mutex<Vec<String>>,
    /// The timeout each fetch was given, by URL, in call order.
    timeouts: Mutex<Vec<(String, Duration)>>,
    gone: AtomicBool,
    /// How long each fetch takes, how many are out now, and the most at once.
    delay: Duration,
    out: Arc<AtomicUsize>,
    peak: Arc<AtomicUsize>,
}

impl FakeFetcher {
    fn new(fixed: Option<&'static str>, pages: &[(&str, Behaviour)]) -> Arc<Self> {
        Self::taking(Duration::ZERO, fixed, pages)
    }

    fn taking(
        delay: Duration,
        fixed: Option<&'static str>,
        pages: &[(&str, Behaviour)],
    ) -> Arc<Self> {
        Arc::new(Self {
            fixed,
            pages: pages
                .iter()
                .map(|(url, b)| ((*url).to_owned(), b.clone()))
                .collect(),
            closed: AtomicUsize::new(0),
            calls: Mutex::new(Vec::new()),
            timeouts: Mutex::new(Vec::new()),
            gone: AtomicBool::new(false),
            delay,
            out: Arc::new(AtomicUsize::new(0)),
            peak: Arc::new(AtomicUsize::new(0)),
        })
    }

    fn answer(&self, url: &str) -> BoxFuture<'static, FetchResult> {
        self.calls.lock().unwrap().push(url.to_owned());
        let behaviour = self
            .pages
            .get(url)
            .cloned()
            .unwrap_or(Behaviour::Respond(200, CLAIMED));
        let behaviour = if self.gone.load(Ordering::SeqCst) {
            Behaviour::Fail("Playwright Error")
        } else {
            behaviour
        };
        if matches!(behaviour, Behaviour::Crash) {
            self.gone.store(true, Ordering::SeqCst);
        }
        let (delay, out, peak) = (self.delay, self.out.clone(), self.peak.clone());
        Box::pin(async move {
            if !delay.is_zero() {
                peak.fetch_max(out.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                tokio::time::sleep(delay).await;
                out.fetch_sub(1, Ordering::SeqCst);
            }
            match behaviour {
                Behaviour::Respond(status, text) => Ok(Some(Resp {
                    status,
                    text: text.to_owned(),
                    elapsed: Duration::from_millis(5),
                    ..Resp::default()
                })),
                Behaviour::Fail(label) => Err(FetchFail::new(label, "fake")),
                Behaviour::Crash => Err(FetchFail::new(
                    "Network / TLS Error",
                    "page.goto: Target page, context or browser has been closed",
                )),
                Behaviour::Panic => panic!("fake site panicked"),
                Behaviour::Hang => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    Ok(None)
                }
            }
        })
    }
}

impl Fetcher for FakeFetcher {
    fn fixed_transport(&self) -> Option<&'static str> {
        self.fixed
    }

    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        _: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        self.timeouts
            .lock()
            .unwrap()
            .push((url.to_owned(), timeout));
        self.answer(url)
    }

    fn fetch_api<'a>(
        &'a self,
        _: &'a str,
        url: &'a str,
        _: &'a [(String, String)],
        timeout: Duration,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        self.timeouts
            .lock()
            .unwrap()
            .push((url.to_owned(), timeout));
        self.answer(url)
    }

    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        self.closed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }

    fn is_gone(&self) -> BoxFuture<'_, bool> {
        let gone = self.gone.load(Ordering::SeqCst);
        Box::pin(async move { gone })
    }
}

struct FakeEngines {
    http: Arc<FakeFetcher>,
    browser: Result<Arc<FakeFetcher>, BrowserFailure>,
    started: Mutex<Vec<&'static str>>,
}

impl FakeEngines {
    fn new(http: Arc<FakeFetcher>, browser: Result<Arc<FakeFetcher>, BrowserFailure>) -> Arc<Self> {
        Arc::new(Self {
            http,
            browser,
            started: Mutex::new(Vec::new()),
        })
    }

    fn started(&self) -> Vec<&'static str> {
        self.started.lock().unwrap().clone()
    }
}

impl EngineProvider for FakeEngines {
    fn start_http(
        &self,
        _: &EngineSettings,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, String>> {
        self.started.lock().unwrap().push("http");
        let engine = self.http.clone();
        Box::pin(async move { Ok(engine as Arc<dyn Fetcher>) })
    }

    fn start_browser(
        &self,
        _: &EngineSettings,
        status: StatusSink,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, BrowserFailure>> {
        self.started.lock().unwrap().push("browser");
        let browser = self.browser.clone();
        Box::pin(async move {
            status(BrowserState::Starting);
            let engine = browser?;
            status(BrowserState::Ready);
            Ok(engine as Arc<dyn Fetcher>)
        })
    }
}

fn not_installed() -> BrowserFailure {
    BrowserFailure {
        reason: UnavailableReason::NotInstalled,
        code: "browser_not_installed",
        message: "CloakBrowser is not installed".to_owned(),
    }
}

fn env(db: &Path, manifest: Arc<Manifest>, engines: Arc<FakeEngines>) -> ScanEnvironment {
    ScanEnvironment {
        db_path: db.to_path_buf(),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(manifest),
        engines,
        ai: sift_scan::AiEnvironment::none(),
        now: None,
    }
}

fn request(username: &str, transport: TransportChoice) -> ScanRequest {
    ScanRequest {
        username: username.to_owned(),
        overrides: Some(Overrides {
            transport: Some(transport),
            ..Overrides::default()
        }),
        ..ScanRequest::default()
    }
}

async fn run(
    request: &ScanRequest,
    env: &ScanEnvironment,
) -> (Vec<ScanEvent>, sift_scan::RunOutcome) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let outcome = run_scan(
        "job-1",
        request,
        env,
        move |event| sink.lock().unwrap().push(event),
        CancelToken::new(),
    )
    .await;
    let events = events.lock().unwrap().clone();
    (events, outcome)
}

fn types(events: &[ScanEvent]) -> Vec<&'static str> {
    events.iter().map(|e| e.body.type_name()).collect()
}

/// 4.5 rules 1 and 2 on any run.
fn assert_envelope(events: &[ScanEvent]) {
    assert!(!events.is_empty());
    for (index, event) in events.iter().enumerate() {
        assert_eq!(event.seq, index as u64 + 1, "seq has no gaps");
        assert_eq!(event.job_id, "job-1");
    }
    assert_eq!(events[0].body.type_name(), "run_started");
    assert_eq!(events.last().unwrap().body.type_name(), "run_finished");
    assert_eq!(
        events
            .iter()
            .filter(|e| e.body.type_name() == "run_finished")
            .count(),
        1
    );
    let mut ats: Vec<u64> = events.iter().map(|e| e.at).collect();
    let sorted = {
        ats.sort_unstable();
        ats.clone()
    };
    assert_eq!(ats, sorted);
}

fn site_results(events: &[ScanEvent]) -> Vec<sift_scan::SiteResult> {
    events
        .iter()
        .filter_map(|e| match &e.body {
            EventBody::SiteResult { result } => Some(result.clone()),
            _ => None,
        })
        .collect()
}

fn restored(events: &[ScanEvent]) -> Option<(Vec<sift_scan::SiteResult>, u64)> {
    events.iter().find_map(|e| match &e.body {
        EventBody::RestoredResults { results, to_check } => Some((results.clone(), *to_check)),
        _ => None,
    })
}

fn stored_sites(db: &Path, username: &str) -> HashMap<String, (String, Option<String>)> {
    let db = SiftDb::open_read_only(&db.to_string_lossy()).expect("open");
    db.get_saved_results(username)
        .expect("rows")
        .into_iter()
        .map(|row| {
            let text = |c: &str| match row.get(c) {
                Some(Value::Text(t)) => Some(t.clone()),
                _ => None,
            };
            (
                text("site_name").unwrap(),
                (text("status").unwrap(), text("transport")),
            )
        })
        .collect()
}

// ------------------------------------------------------------ tests

#[tokio::test]
async fn browser_resume_rechecks_what_http_did_not_confirm() {
    let dir = tempfile::tempdir().unwrap();
    let db = golden_copy(dir.path());
    let browser = FakeFetcher::new(None, &[]);
    let engines = FakeEngines::new(FakeFetcher::new(Some("http"), &[]), Ok(browser.clone()));
    let env = env(&db, manifest(&[]), engines.clone());

    let (events, outcome) = run(&request("golden_user", TransportChoice::Browser), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    assert_eq!(outcome.exit_code, 0);

    // Delta (http, Available) is re-checked; Beta (http, Claimed) stands;
    // Eta is retired from the manifest but still stored, so still restored.
    let (restored, to_check) = restored(&events).expect("restored_results");
    let names: Vec<&str> = restored.iter().map(|r| r.site_name.as_str()).collect();
    assert_eq!(to_check, 2);
    assert_eq!(restored.len(), 7);
    assert!(!names.contains(&"ExampleSite Delta"));
    assert!(names.contains(&"ExampleSite Beta"));
    assert!(
        restored
            .iter()
            .all(|r| r.restored && r.elapsed_ms.is_none())
    );
    let eta = restored
        .iter()
        .find(|r| r.site_name == "ExampleSite Eta")
        .unwrap();
    assert_eq!(eta.url_main, None);
    assert_eq!(eta.status, SiteStatus::Illegal);
    let alpha = restored
        .iter()
        .find(|r| r.site_name == "ExampleSite Alpha")
        .unwrap();
    assert_eq!(alpha.site_id, Some(1));
    assert_eq!(alpha.http_status, Some(200));
    assert_eq!(alpha.transport.as_deref(), Some("browser"));
    assert_eq!(alpha.scanned_at.as_deref(), Some("2026-03-01 12:01:00"));

    // The browser starts before scan_started, and after restored_results.
    let order = types(&events);
    let pos = |t: &str| order.iter().position(|x| *x == t).unwrap();
    assert!(pos("restored_results") < pos("browser_status"));
    assert!(pos("browser_status") < pos("scan_started"));
    assert!(!order.contains(&"transport_summary"));

    let live = site_results(&events);
    let mut checked: Vec<&str> = live.iter().map(|r| r.site_name.as_str()).collect();
    checked.sort_unstable();
    assert_eq!(checked, ["ExampleSite Delta", "NewSite One"]);
    assert!(
        live.iter()
            .all(|r| r.transport.as_deref() == Some("browser") && r.site_id.is_some())
    );
    assert_eq!(
        browser.closed.load(Ordering::SeqCst),
        1,
        "the browser is closed"
    );

    let stored = stored_sites(&db, "golden_user");
    assert_eq!(
        stored["ExampleSite Delta"],
        ("Claimed".to_owned(), Some("browser".to_owned()))
    );
    assert_eq!(stored["NewSite One"].0, "Claimed");

    // The shared reducer counts restored rows into the total.
    let progress = events.iter().fold(sift_scan::Progress::default(), reduce);
    assert_eq!(progress.total, 9);
    assert_eq!(progress.completed, 9);
    assert!(!progress.gap);
    assert_eq!(progress.exit_code, Some(0));
}

#[tokio::test]
async fn http_resume_skips_everything_stored_and_never_starts_the_browser() {
    let dir = tempfile::tempdir().unwrap();
    let db = golden_copy(dir.path());
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db, manifest(&[]), engines.clone());

    let (events, outcome) = run(&request("golden_user", TransportChoice::Http), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.exit_code, 0);
    assert!(events.iter().any(|e| matches!(
        e.body,
        EventBody::FastMode {
            reason: FastModeReason::Requested
        }
    )));
    assert_eq!(restored(&events).unwrap().1, 1);
    let live = site_results(&events);
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].site_name, "NewSite One");
    assert_eq!(live[0].transport.as_deref(), Some("http"));
    assert_eq!(engines.started(), ["http"]);
    assert!(!types(&events).contains(&"browser_status"));
}

#[tokio::test]
async fn timeouts_are_never_resumable() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    {
        let db = SiftDb::open(&db_path.to_string_lossy()).unwrap();
        let mut row = SaveResult::new("golden_user", "ExampleSite Alpha");
        row.status = Value::Text("Unknown".into());
        row.error_context = Value::Text("Timeout Error".into());
        row.transport = Value::Text("browser".into());
        db.save_result(&row).unwrap();
        db.close().unwrap();
    }
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);
    let (events, _) = run(&request("golden_user", TransportChoice::Http), &env).await;
    let mut checked: Vec<String> = site_results(&events)
        .into_iter()
        .map(|r| r.site_name)
        .collect();
    checked.sort();
    assert_eq!(checked, ["ExampleSite Alpha", "NewSite One"]);
}

#[tokio::test]
async fn fresh_prunes_retired_rows_but_never_nsfw_ones() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    // A stored row for an NSFW site that is in the manifest.
    let mut sites = (*manifest(&[])).clone();
    sites.insert("Night Site".to_owned(), record("night-site", true));
    {
        let db = SiftDb::open(&db_path.to_string_lossy()).unwrap();
        let mut row = SaveResult::new("golden_user", "Night Site");
        row.status = Value::Text("Claimed".into());
        db.save_result(&row).unwrap();
        db.close().unwrap();
    }
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, Arc::new(sites), engines);
    let mut req = request("golden_user", TransportChoice::Http);
    req.mode = ScanMode::Fresh;

    let (events, outcome) = run(&req, &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.exit_code, 0);
    assert!(
        events
            .iter()
            .any(|e| matches!(e.body, EventBody::RetiredSitesRemoved { count: 1 }))
    );
    assert!(restored(&events).is_none(), "fresh restores nothing");
    // NSFW filtered out of the scan (8 SFW sites), but not pruned.
    assert!(
        events
            .iter()
            .any(|e| matches!(e.body, EventBody::ScanStarted { total: 8 }))
    );
    let stored = stored_sites(&db_path, "golden_user");
    assert!(
        !stored.contains_key("ExampleSite Eta"),
        "retired row pruned"
    );
    assert!(stored.contains_key("Night Site"), "NSFW row kept");
}

#[tokio::test]
async fn fresh_with_sites_checks_only_those_and_prunes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);
    let mut req = request("golden_user", TransportChoice::Http);
    req.mode = ScanMode::Fresh;
    req.sites = Some(vec!["examplesite alpha".into(), "Nope".into()]);

    let (events, outcome) = run(&req, &env).await;
    assert_eq!(outcome.exit_code, 0);
    assert!(!types(&events).contains(&"retired_sites_removed"));
    assert!(restored(&events).is_none());
    let live = site_results(&events);
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].site_name, "ExampleSite Alpha");
    assert!(
        events.iter().any(
            |e| matches!(&e.body, EventBody::Message { code, .. } if code == "sites_not_found")
        )
    );
    assert!(stored_sites(&db_path, "golden_user").contains_key("ExampleSite Eta"));
}

#[tokio::test]
async fn unmatched_sites_fail_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);
    let mut req = request("golden_user", TransportChoice::Http);
    req.sites = Some(vec!["Nope".into()]);
    let (events, outcome) = run(&req, &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Failed);
    assert_eq!(outcome.error.unwrap().code, "invalid_input");
}

#[tokio::test]
async fn nothing_to_check_replaces_the_scan_and_starts_no_engine() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    let mut sites = IndexMap::new();
    sites.insert(
        "ExampleSite Alpha".to_owned(),
        record("examplesite-alpha", false),
    );
    sites.insert(
        "ExampleSite Beta".to_owned(),
        record("examplesite-beta", false),
    );
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, Arc::new(sites), engines.clone());

    let (events, outcome) = run(&request("golden_user", TransportChoice::Browser), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(
        types(&events),
        [
            "run_started",
            "restored_results",
            "nothing_to_check",
            "run_finished"
        ]
    );
    assert!(
        events
            .iter()
            .any(|e| matches!(e.body, EventBody::NothingToCheck { stored: 7 }))
    );
    assert!(
        engines.started().is_empty(),
        "no engine for a run with no work"
    );
}

#[tokio::test]
async fn a_panicking_site_is_isolated() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let http = FakeFetcher::new(
        Some("http"),
        &[
            ("https://examplesite-beta.test/someone", Behaviour::Panic),
            (
                "https://examplesite-gamma.test/someone",
                Behaviour::Respond(404, ABSENT),
            ),
            (
                "https://examplesite-delta.test/someone",
                Behaviour::Fail("DNS Error"),
            ),
        ],
    );
    let engines = FakeEngines::new(http, Ok(FakeFetcher::new(None, &[])));
    let env = env(&db_path, manifest(&[]), engines);
    let (events, outcome) = run(&request("someone", TransportChoice::Http), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    let live = site_results(&events);
    assert_eq!(live.len(), 8, "every site reported");
    let by_name: HashMap<_, _> = live.iter().map(|r| (r.site_name.as_str(), r)).collect();
    assert_eq!(by_name["ExampleSite Beta"].status, SiteStatus::Unknown);
    assert_eq!(
        by_name["ExampleSite Beta"].context.as_deref(),
        Some("Unknown Error")
    );
    assert_eq!(by_name["ExampleSite Gamma"].status, SiteStatus::Available);
    assert_eq!(
        by_name["ExampleSite Delta"].context.as_deref(),
        Some("DNS Error")
    );
    assert_eq!(by_name["ExampleSite Alpha"].status, SiteStatus::Claimed);
    assert!(events.iter().any(|e| matches!(
        e.body,
        EventBody::ScanFinished { counts, .. } if counts.found == 5 && counts.absent == 1 && counts.inconclusive == 2
    )));
    // Every fetched row is stored with its transport; a failure stores "?".
    let db = SiftDb::open_read_only(&db_path.to_string_lossy()).unwrap();
    let rows = db.get_saved_results("someone").unwrap();
    assert_eq!(rows.len(), 8);
    let delta = rows
        .iter()
        .find(|r| r.get("site_name") == Some(&Value::Text("ExampleSite Delta".into())))
        .unwrap();
    assert_eq!(delta.get("status_code"), Some(&Value::Text("?".into())));
    assert_eq!(delta.get("transport"), Some(&Value::Text("http".into())));
}

#[tokio::test]
async fn cancel_ends_interrupted_with_130_and_closes_everything() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let browser = FakeFetcher::new(
        None,
        &[("https://examplesite-alpha.test/someone", Behaviour::Hang)],
    );
    let engines = FakeEngines::new(FakeFetcher::new(Some("http"), &[]), Ok(browser.clone()));
    let env = env(&db_path, manifest(&[]), engines);
    let cancel = CancelToken::new();
    let events = Arc::new(Mutex::new(Vec::<ScanEvent>::new()));
    let sink = events.clone();
    let canceller = cancel.clone();
    let outcome = tokio::time::timeout(
        Duration::from_secs(20),
        run_scan(
            "job-1",
            &request("someone", TransportChoice::Browser),
            &env,
            move |event| {
                // Seven sites answer at once; the eighth hangs. Cancel once
                // all seven are in.
                let done = matches!(event.body, EventBody::SiteResult { .. });
                let mut list = sink.lock().unwrap();
                list.push(event);
                if done
                    && list
                        .iter()
                        .filter(|e| e.body.type_name() == "site_result")
                        .count()
                        == 7
                {
                    canceller.cancel();
                }
            },
            cancel,
        ),
    )
    .await
    .expect("cancel is prompt");
    let events = events.lock().unwrap().clone();
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Interrupted);
    assert_eq!(outcome.exit_code, 130);
    let order = types(&events);
    assert!(!order.contains(&"scan_finished"));
    assert!(matches!(
        events.last().unwrap().body,
        EventBody::RunFinished { exit_code: 130, .. }
    ));
    assert_eq!(browser.closed.load(Ordering::SeqCst), 1);
    // Partial results are saved.
    assert_eq!(stored_sites(&db_path, "someone").len(), 7);
}

/// The fallback event: once, not fatal, fast mode.
fn fallback_event(events: &[ScanEvent]) -> (UnavailableReason, usize) {
    let found: Vec<(usize, UnavailableReason)> = events
        .iter()
        .enumerate()
        .filter_map(|(i, e)| match &e.body {
            EventBody::BrowserUnavailable {
                reason,
                fatal,
                fallback,
                error,
            } => {
                assert!(!fatal, "a browser failure never ends the scan");
                assert_eq!(*fallback, Some(Fallback::FastMode));
                assert!(!error.message.is_empty());
                Some((i, *reason))
            }
            _ => None,
        })
        .collect();
    assert_eq!(found.len(), 1, "said exactly once");
    (found[0].1, found[0].0)
}

fn fast_fallback(events: &[ScanEvent]) -> u64 {
    events
        .iter()
        .find_map(|e| match &e.body {
            EventBody::ScanFinished { fast_fallback, .. } => Some(*fast_fallback),
            _ => None,
        })
        .expect("scan_finished")
}

#[tokio::test]
async fn a_browser_that_cannot_start_continues_in_fast_mode() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let http = FakeFetcher::new(Some("http"), &[]);
    let engines = FakeEngines::new(http.clone(), Err(not_installed()));
    let env = env(&db_path, manifest(&[]), engines.clone());
    let (events, outcome) = run(&request("someone", TransportChoice::Browser), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    assert_eq!(outcome.exit_code, 0);
    let (reason, at) = fallback_event(&events);
    assert_eq!(reason, UnavailableReason::NotInstalled);
    // With transport browser it comes before scan_started.
    let order = types(&events);
    let pos = |t: &str| order.iter().position(|x| *x == t).unwrap();
    assert!(at < pos("scan_started"));
    assert_eq!(engines.started(), ["browser", "http"]);
    let live = site_results(&events);
    assert_eq!(live.len(), 8);
    assert!(live.iter().all(|r| r.transport.as_deref() == Some("http")));
    assert_eq!(fast_fallback(&events), 8);
    assert!(
        stored_sites(&db_path, "someone")
            .values()
            .all(|(_, transport)| transport.as_deref() == Some("http"))
    );
    assert_eq!(http.closed.load(Ordering::SeqCst), 1, "http engine closed");
}

#[tokio::test]
async fn auto_without_calibrations_continues_in_fast_mode_when_the_browser_cannot_start() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let engines = FakeEngines::new(FakeFetcher::new(Some("http"), &[]), Err(not_installed()));
    let env = env(&db_path, manifest(&[]), engines.clone());
    let (events, outcome) = run(&request("someone", TransportChoice::Auto), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    assert_eq!(outcome.exit_code, 0);
    let (_, at) = fallback_event(&events);
    let order = types(&events);
    let pos = |t: &str| order.iter().position(|x| *x == t).unwrap();
    // With auto the browser starts after scan_started.
    assert!(pos("scan_started") < at);
    assert_eq!(engines.started(), ["browser", "http"]);
    assert!(
        site_results(&events)
            .iter()
            .all(|r| r.transport.as_deref() == Some("http"))
    );
    assert_eq!(fast_fallback(&events), 8);
    assert!(pos("transport_summary") < pos("scan_finished"));
}

#[tokio::test]
async fn a_browser_that_dies_mid_scan_continues_in_fast_mode_and_is_rechecked_later() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    // Over HTTP every site answers "absent": weaker evidence, so a later
    // browser run must re-check those rows.
    let http_pages: Vec<(String, Behaviour)> = sites
        .keys()
        .map(|name| {
            (
                format!("https://{}.test/someone", slug(name)),
                Behaviour::Respond(404, ABSENT),
            )
        })
        .collect();
    let http_pages: Vec<(&str, Behaviour)> = http_pages
        .iter()
        .map(|(url, b)| (url.as_str(), b.clone()))
        .collect();
    let http = FakeFetcher::new(Some("http"), &http_pages);
    // The fourth site's fetch kills the browser.
    let crash_url = "https://examplesite-delta.test/someone";
    let browser = FakeFetcher::new(None, &[(crash_url, Behaviour::Crash)]);
    let engines = FakeEngines::new(http, Ok(browser.clone()));
    let env = env(&db_path, sites, engines.clone());

    let (events, outcome) = run(&request("someone", TransportChoice::Browser), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    assert_eq!(outcome.exit_code, 0);
    let (reason, at) = fallback_event(&events);
    assert_eq!(reason, UnavailableReason::Crashed);
    let order = types(&events);
    let pos = |t: &str| order.iter().position(|x| *x == t).unwrap();
    assert!(pos("scan_started") < at, "mid-scan, after scan_started");

    let live = site_results(&events);
    assert_eq!(live.len(), 8, "every site still answered");
    let fast: Vec<&sift_scan::SiteResult> = live
        .iter()
        .filter(|r| r.transport.as_deref() == Some("http"))
        .collect();
    let in_browser = live
        .iter()
        .filter(|r| r.transport.as_deref() == Some("browser"))
        .count();
    assert_eq!(fast.len() + in_browser, 8);
    assert!(
        fast.iter().any(|r| r.site_name == "ExampleSite Delta"),
        "the site the browser died on is re-asked over HTTP"
    );
    assert!(fast.iter().all(|r| r.status == SiteStatus::Available));
    assert_eq!(fast_fallback(&events), fast.len() as u64);
    // The fallback event comes before the first fast row.
    let first_fast = events
        .iter()
        .position(|e| {
            matches!(&e.body, EventBody::SiteResult { result }
                if result.transport.as_deref() == Some("http"))
        })
        .unwrap();
    assert!(at < first_fast);
    // The dead browser is still closed.
    assert_eq!(browser.closed.load(Ordering::SeqCst), 1);

    // The next browser run re-checks every fast row (none was found), and
    // keeps the browser's own answers.
    let healthy = FakeFetcher::new(None, &[]);
    let engines = FakeEngines::new(FakeFetcher::new(Some("http"), &[]), Ok(healthy.clone()));
    let env2 = ScanEnvironment {
        engines,
        ..env.clone()
    };
    let (events, outcome) = run(&request("someone", TransportChoice::Browser), &env2).await;
    assert_eq!(outcome.exit_code, 0);
    let (restored, to_check) = restored(&events).expect("restored_results");
    assert_eq!(to_check, fast.len() as u64);
    assert_eq!(restored.len(), in_browser);
    let mut rechecked: Vec<String> = site_results(&events)
        .into_iter()
        .map(|r| r.site_name)
        .collect();
    rechecked.sort_unstable();
    let mut expected: Vec<String> = fast.iter().map(|r| r.site_name.clone()).collect();
    expected.sort_unstable();
    assert_eq!(rechecked, expected);
    assert_eq!(fast_fallback(&events), 0);
    let stored = stored_sites(&db_path, "someone");
    assert!(
        stored
            .values()
            .all(|(_, transport)| transport.as_deref() == Some("browser"))
    );

    // A fast run after that keeps everything (a browser row is never
    // re-checked by a fast run).
    let (events, _) = run(&request("someone", TransportChoice::Http), &env2).await;
    assert!(types(&events).contains(&"nothing_to_check"));
}

fn calibrate_http(db_path: &Path, name: &str, record: &SiteRecord, known_user: &str) {
    let db = SiftDb::open(&db_path.to_string_lossy()).unwrap();
    db.save_calibration(&Calibration {
        site_name: Value::Text(name.into()),
        tier: Value::Text("http".into()),
        manifest_fingerprint: Value::Text(sift_scan::auto::manifest_fingerprint(record)),
        calibrated_at: Value::Text("2026-11-20T10:00:00+00:00".into()),
        reason: Value::Null,
        detail: Value::Null,
        known_user: Value::Text(known_user.into()),
    })
    .unwrap();
    db.close().unwrap();
}

#[tokio::test]
async fn auto_routes_escalates_demotes_and_summarises() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    // Alpha: calibrated http, answers cleanly, canary CLAIMED -> stays http.
    // Beta: calibrated http, answers 503 -> escalated (unusable).
    // Gamma: calibrated http, canary ABSENT -> escalated and demoted.
    for name in ["ExampleSite Alpha", "ExampleSite Beta", "ExampleSite Gamma"] {
        calibrate_http(&db_path, name, &sites[name], "known");
    }
    let http = FakeFetcher::new(
        Some("http"),
        &[
            (
                "https://examplesite-beta.test/someone",
                Behaviour::Respond(503, "busy"),
            ),
            (
                "https://examplesite-gamma.test/known",
                Behaviour::Respond(404, ABSENT),
            ),
        ],
    );
    let browser = FakeFetcher::new(None, &[]);
    let engines = FakeEngines::new(http, Ok(browser.clone()));
    let mut env = env(&db_path, sites, engines.clone());
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    let (events, outcome) = run(&request("someone", TransportChoice::Auto), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(engines.started(), ["http", "browser"]);
    let by_name: HashMap<_, _> = site_results(&events)
        .into_iter()
        .map(|r| (r.site_name.clone(), r))
        .collect();
    assert_eq!(
        by_name["ExampleSite Alpha"].transport.as_deref(),
        Some("http")
    );
    assert_eq!(
        by_name["ExampleSite Beta"].transport.as_deref(),
        Some("browser")
    );
    assert_eq!(by_name["ExampleSite Beta"].status, SiteStatus::Claimed);
    assert_eq!(
        by_name["ExampleSite Gamma"].transport.as_deref(),
        Some("browser")
    );
    assert_eq!(by_name["NewSite One"].transport.as_deref(), Some("browser"));
    let summary = events
        .iter()
        .find_map(|e| match &e.body {
            EventBody::TransportSummary(s) => Some(s.clone()),
            _ => None,
        })
        .expect("transport_summary");
    assert_eq!(summary.routed_http, 3);
    assert_eq!(summary.routed_browser, 5);
    assert_eq!(summary.uncalibrated, 5);
    assert_eq!(summary.escalated, 2);
    assert_eq!(summary.escalated_unusable, 1);
    assert_eq!(summary.escalated_canary, 1);
    assert_eq!(summary.demoted, ["ExampleSite Gamma"]);
    let order = types(&events);
    let pos = |t: &str| order.iter().position(|x| *x == t).unwrap();
    assert!(pos("transport_summary") < pos("scan_finished"));
    // Gamma's calibration is gone from the database.
    let db = SiftDb::open_read_only(&db_path.to_string_lossy()).unwrap();
    let left: Vec<Value> = db
        .get_calibrations()
        .unwrap()
        .into_iter()
        .map(|r| r.get("site_name").unwrap().clone())
        .collect();
    assert_eq!(left.len(), 2);
    assert!(!left.contains(&Value::Text("ExampleSite Gamma".into())));
}

#[tokio::test]
async fn a_failed_escalation_keeps_the_http_answer_and_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let mut sites = IndexMap::new();
    for name in ["ExampleSite Alpha", "ExampleSite Beta"] {
        sites.insert(name.to_owned(), record(&slug(name), false));
    }
    for name in ["ExampleSite Alpha", "ExampleSite Beta"] {
        calibrate_http(&db_path, name, &sites[name], "known");
    }
    let http = FakeFetcher::new(
        Some("http"),
        &[(
            "https://examplesite-beta.test/someone",
            Behaviour::Respond(503, "busy"),
        )],
    );
    let engines = FakeEngines::new(http, Err(not_installed()));
    let mut env = env(&db_path, Arc::new(sites), engines.clone());
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    let (events, outcome) = run(&request("someone", TransportChoice::Auto), &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.outcome, RunOutcomeKind::Completed);
    let (reason, _) = fallback_event(&events);
    assert_eq!(reason, UnavailableReason::NotInstalled);
    // Only Beta needed the browser; it kept its HTTP answer.
    assert_eq!(fast_fallback(&events), 1);
    let beta = site_results(&events)
        .into_iter()
        .find(|r| r.site_name == "ExampleSite Beta")
        .unwrap();
    assert_eq!(beta.transport.as_deref(), Some("http"));
    assert_eq!(beta.status, SiteStatus::Unknown);
    let summary = events
        .iter()
        .find_map(|e| match &e.body {
            EventBody::TransportSummary(s) => Some(s.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(summary.escalation_failed, 1);
    assert!(
        summary
            .browser_error
            .unwrap()
            .starts_with("BrowserUnavailable: ")
    );
}

#[tokio::test]
async fn validation_failures_still_start_and_finish_the_run() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);

    let mut req = request("someone", TransportChoice::Http);
    req.analyse = true;
    req.anchors = vec![sift_scan::Anchor {
        field: "email".into(),
        value: "  ".into(),
    }];
    let (events, outcome) = run(&req, &env).await;
    assert_eq!(types(&events), ["run_started", "run_finished"]);
    assert_eq!(outcome.error.unwrap().code, "invalid_input");
    assert_eq!(outcome.exit_code, 2);

    let mut req = request("someone", TransportChoice::Http);
    req.force_synthesis = true;
    assert_eq!(run(&req, &env).await.1.error.unwrap().code, "invalid_input");

    let mut req = request("someone", TransportChoice::Http);
    req.overrides.as_mut().unwrap().proxy = Some(Some("ftp://x:1".into()));
    assert_eq!(run(&req, &env).await.1.error.unwrap().code, "proxy_invalid");

    let mut req = request("someone", TransportChoice::Http);
    req.overrides.as_mut().unwrap().concurrency = Some(0);
    assert_eq!(run(&req, &env).await.1.error.unwrap().code, "invalid_input");
}

#[tokio::test]
async fn results_are_saved_before_their_event() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);
    let path = db_path.clone();
    let missing = Arc::new(AtomicUsize::new(0));
    let seen = missing.clone();
    let outcome = run_scan(
        "job-1",
        &request("someone", TransportChoice::Http),
        &env,
        move |event| {
            if let EventBody::SiteResult { result } = &event.body
                && !stored_sites(&path, "someone").contains_key(&result.site_name)
            {
                seen.fetch_add(1, Ordering::SeqCst);
            }
        },
        CancelToken::new(),
    )
    .await;
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(missing.load(Ordering::SeqCst), 0);
}

#[test]
fn events_serialise_to_the_wire_shape() {
    let event = ScanEvent {
        seq: 3,
        job_id: "j".into(),
        at: 12,
        body: EventBody::ScanStarted { total: 680 },
    };
    let json = serde_json::to_value(&event).unwrap();
    assert_eq!(
        json,
        serde_json::json!({"seq": 3, "job_id": "j", "at": 12, "type": "scan_started", "total": 680})
    );
    assert_eq!(
        serde_json::to_value(EventBody::SiteStarted {
            site_name: "GitHub".into(),
            limit_ms: 25_000,
        })
        .unwrap(),
        serde_json::json!({"type": "site_started", "site_name": "GitHub", "limit_ms": 25_000})
    );
    assert_eq!(
        serde_json::to_value(EventBody::SiteWaiting {
            site_name: "GitHub".into(),
            reason: WaitReason::SecondLook,
        })
        .unwrap(),
        serde_json::json!({
            "type": "site_waiting", "site_name": "GitHub", "reason": "second_look"
        })
    );
    let summary = ScanEvent {
        seq: 1,
        job_id: "j".into(),
        at: 0,
        body: EventBody::TransportSummary(sift_scan::TransportSummary::default()),
    };
    let json = serde_json::to_value(&summary).unwrap();
    assert_eq!(json["type"], "transport_summary");
    assert_eq!(json["routed_http"], 0);
    assert_eq!(json["browser_error"], serde_json::Value::Null);
    let back: ScanEvent = serde_json::from_value(json).unwrap();
    assert_eq!(back, summary);
    let finished = serde_json::to_value(EventBody::RunFinished {
        outcome: RunOutcomeKind::Interrupted,
        exit_code: 130,
        error: None,
        cleanup_errors: None,
    })
    .unwrap();
    assert_eq!(
        finished,
        serde_json::json!({"type": "run_finished", "outcome": "interrupted", "exit_code": 130})
    );
}

#[test]
fn plan_scan_reads_without_writing() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = golden_copy(dir.path());
    let before = std::fs::read(&db_path).unwrap();
    let engines = FakeEngines::new(
        FakeFetcher::new(Some("http"), &[]),
        Ok(FakeFetcher::new(None, &[])),
    );
    let env = env(&db_path, manifest(&[]), engines);

    let browser = Overrides {
        transport: Some(TransportChoice::Browser),
        ..Overrides::default()
    };
    let plan = plan_scan("golden_user", false, Some(&browser), &env).unwrap();
    assert!(plan.known);
    assert_eq!(plan.total_sites, 8);
    assert_eq!(plan.stored, 8);
    assert_eq!(plan.retired, 1);
    assert_eq!(plan.to_check, 2);
    assert!(plan.browser_needed);
    // The golden user's found pages not yet read under the current contract.
    assert_eq!(plan.pending_analysis, Some(2));

    let http = Overrides {
        transport: Some(TransportChoice::Http),
        ..Overrides::default()
    };
    let plan = plan_scan("golden_user", false, Some(&http), &env).unwrap();
    assert_eq!(plan.to_check, 1);
    assert!(!plan.browser_needed);

    let plan = plan_scan("nobody", false, None, &env).unwrap();
    assert!(!plan.known);
    assert_eq!(plan.to_check, 8);
    assert_eq!(plan.resolved.transport.value, TransportChoice::Auto);

    assert_eq!(
        std::fs::read(&db_path).unwrap(),
        before,
        "plan_scan never writes"
    );
    // A missing database is a new username, not an error.
    let none = ScanEnvironment {
        db_path: dir.path().join("absent.sqlite"),
        ..env
    };
    assert!(!plan_scan("x", false, None, &none).unwrap().known);
    assert!(!dir.path().join("absent.sqlite").exists());
}

#[test]
fn run_scan_is_send() {
    fn assert_send<T: Send>(_: &T) {}
    let env = ScanEnvironment {
        db_path: PathBuf::from(":memory:"),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(manifest(&[])),
        engines: Arc::new(RealEngines),
        ai: sift_scan::AiEnvironment::none(),
        now: None,
    };
    let request = ScanRequest::default();
    let future = run_scan("j", &request, &env, |_| {}, CancelToken::new());
    assert_send(&future);
}

/// The real HTTP engine against a local server: labels and transport come
/// from the real adapter, not a fake.
#[tokio::test]
async fn real_http_engine_against_a_local_server() {
    use axum::Router;
    use axum::http::StatusCode;
    use axum::routing::get;

    let app = Router::new()
        .route("/found/{name}", get(|| async { (StatusCode::OK, CLAIMED) }))
        .route(
            "/named/{name}",
            get(|| async {
                axum::response::Html(
                    "<html><head><title>Avery Stone (@someone) | Named</title>\
                     <meta name='description' content='Film photographer in Leeds.'>\
                     </head>PROFILE_MARKER</html>",
                )
            }),
        )
        .route(
            "/gone/{name}",
            get(|| async { (StatusCode::NOT_FOUND, ABSENT) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // A port nothing listens on.
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let closed_port = closed.local_addr().unwrap().port();
    drop(closed);

    let site = |url: String| -> SiteRecord {
        let mut r = record("x", false);
        r.url = url.clone();
        r.url_profile = url;
        r
    };
    let mut sites = IndexMap::new();
    sites.insert(
        "Found".to_owned(),
        site(format!("http://{addr}/found/{{}}")),
    );
    sites.insert(
        "Named".to_owned(),
        site(format!("http://{addr}/named/{{}}")),
    );
    sites.insert("Gone".to_owned(), site(format!("http://{addr}/gone/{{}}")));
    sites.insert(
        "Refused".to_owned(),
        site(format!("http://127.0.0.1:{closed_port}/{{}}")),
    );

    let dir = tempfile::tempdir().unwrap();
    let env = ScanEnvironment {
        db_path: dir.path().join("live.sqlite"),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(Arc::new(sites)),
        engines: Arc::new(RealEngines),
        ai: sift_scan::AiEnvironment::none(),
        now: None,
    };
    let mut req = request("someone", TransportChoice::Http);
    req.overrides.as_mut().unwrap().timeout = Some(10.0);
    let (events, outcome) = run(&req, &env).await;
    assert_envelope(&events);
    assert_eq!(outcome.exit_code, 0, "{outcome:?}");
    let by_name: HashMap<_, _> = site_results(&events)
        .into_iter()
        .map(|r| (r.site_name.clone(), r))
        .collect();
    assert_eq!(by_name["Found"].status, SiteStatus::Claimed);
    assert_eq!(by_name["Found"].http_status, Some(200));
    assert_eq!(by_name["Found"].transport.as_deref(), Some("http"));
    assert_eq!(by_name["Gone"].status, SiteStatus::Available);
    assert_eq!(by_name["Refused"].status, SiteStatus::Unknown);
    assert_eq!(
        by_name["Refused"].context.as_deref(),
        Some("Connection Error")
    );

    // What the page says of its owner comes with the result, and again from the
    // stored page when the scan is resumed.
    let words = Some(sift_scan::PageWords {
        name: Some("Avery Stone".to_owned()),
        about: Some("Film photographer in Leeds.".to_owned()),
    });
    assert_eq!(by_name["Named"].page, words);
    assert_eq!(by_name["Found"].page, None);
    let (events, _) = run(&req, &env).await;
    let (stored, _) = restored(&events).expect("restored_results");
    for result in stored {
        let expected = (result.site_name == "Named").then(|| words.clone().unwrap());
        assert_eq!(result.page, expected, "{}", result.site_name);
    }
}

/// Sites that send a missing account somewhere else, over the real HTTP
/// engine: the rule is about the redirect, the page after it is a 200.
#[tokio::test]
async fn a_redirect_away_from_the_username_is_part_of_the_answer() {
    use axum::Router;
    use axum::response::Redirect;
    use axum::routing::get;

    let app = Router::new()
        .route("/", get(|| async { format!("home page, {CLAIMED}") }))
        .route("/explore", get(|| async { "pick someone" }))
        .route("/sent/{name}", get(|| async { Redirect::to("/explore") }))
        .route("/home/{name}", get(|| async { Redirect::to("/") }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let mut sites = IndexMap::new();
    for (name, path, missing) in [("Sent", "sent", 303), ("Home", "home", 404)] {
        let mut site = record("x", false);
        site.url = format!("http://{addr}/{path}/{{}}");
        site.url_profile = site.url.clone();
        site.detection.missing.code = Some(missing);
        sites.insert(name.to_owned(), site);
    }

    let dir = tempfile::tempdir().unwrap();
    let env = ScanEnvironment {
        db_path: dir.path().join("live.sqlite"),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(Arc::new(sites)),
        engines: Arc::new(RealEngines),
        ai: sift_scan::AiEnvironment::none(),
        now: None,
    };
    let (events, outcome) = run(&request("someone", TransportChoice::Http), &env).await;
    assert_eq!(outcome.exit_code, 0, "{outcome:?}");
    let by_name: HashMap<_, _> = site_results(&events)
        .into_iter()
        .map(|r| (r.site_name.clone(), r))
        .collect();
    assert_eq!(by_name["Sent"].status, SiteStatus::Available);
    // The home page has the hit marker, and is still nobody's page.
    assert_eq!(by_name["Home"].status, SiteStatus::Unknown);
    assert_eq!(
        by_name["Home"].context.as_deref(),
        Some(sift_scan::redirect::HOME_PAGE_REASON)
    );
}

// ------------------------------------------------- the HTTP leg's own clock

#[test]
fn the_http_clock_is_short_enough_to_skip_the_retry() {
    assert!(sift_scan::auto::AUTO_HTTP_TIMEOUT <= sift_scan::probe::FIRST_ATTEMPT_TIMEOUT);
}

fn timeouts_for(fetcher: &FakeFetcher, url: &str) -> Vec<Duration> {
    fetcher
        .timeouts
        .lock()
        .unwrap()
        .iter()
        .filter(|(u, _)| u == url)
        .map(|(_, t)| *t)
        .collect()
}

fn auto_at_timeout(username: &str, seconds: f64) -> ScanRequest {
    let mut req = request(username, TransportChoice::Auto);
    req.overrides.as_mut().unwrap().timeout = Some(seconds);
    req
}

/// The stall this fixes: 25s first try + retry at the full clock, all before
/// the browser was asked.
#[tokio::test]
async fn a_stalled_http_site_escalates_after_one_short_attempt() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    calibrate_http(
        &db_path,
        "ExampleSite Alpha",
        &sites["ExampleSite Alpha"],
        "known",
    );
    let target = "https://examplesite-alpha.test/someone";
    let http = FakeFetcher::new(Some("http"), &[(target, Behaviour::Fail("Timeout Error"))]);
    let browser = FakeFetcher::new(None, &[]);
    let engines = FakeEngines::new(http.clone(), Ok(browser.clone()));
    let mut env = env(&db_path, sites, engines);
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    let (events, _) = run(&auto_at_timeout("someone", 60.0), &env).await;

    let short = sift_scan::auto::AUTO_HTTP_TIMEOUT;
    // One HTTP attempt, no retry; the canary on the same clock.
    assert_eq!(timeouts_for(&http, target), [short]);
    assert_eq!(
        timeouts_for(&http, "https://examplesite-alpha.test/known"),
        [short]
    );
    // The browser keeps the scan's clock (the first of its retry pair).
    assert_eq!(
        timeouts_for(&browser, target),
        [sift_scan::probe::FIRST_ATTEMPT_TIMEOUT]
    );
    let alpha = site_results(&events)
        .into_iter()
        .find(|r| r.site_name == "ExampleSite Alpha")
        .unwrap();
    assert_eq!(alpha.transport.as_deref(), Some("browser"));
    assert_eq!(alpha.status, SiteStatus::Claimed);
}

#[tokio::test]
async fn a_stalled_canary_escalates_on_the_short_clock() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    calibrate_http(
        &db_path,
        "ExampleSite Alpha",
        &sites["ExampleSite Alpha"],
        "known",
    );
    let known = "https://examplesite-alpha.test/known";
    let http = FakeFetcher::new(Some("http"), &[(known, Behaviour::Fail("Timeout Error"))]);
    let browser = FakeFetcher::new(None, &[]);
    let engines = FakeEngines::new(http.clone(), Ok(browser));
    let mut env = env(&db_path, sites, engines);
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    let (events, _) = run(&auto_at_timeout("someone", 60.0), &env).await;

    assert_eq!(
        timeouts_for(&http, known),
        [sift_scan::auto::AUTO_HTTP_TIMEOUT]
    );
    let alpha = site_results(&events)
        .into_iter()
        .find(|r| r.site_name == "ExampleSite Alpha")
        .unwrap();
    assert_eq!(alpha.transport.as_deref(), Some("browser"));
}

#[tokio::test]
async fn a_scan_timeout_below_the_http_clock_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    calibrate_http(
        &db_path,
        "ExampleSite Alpha",
        &sites["ExampleSite Alpha"],
        "known",
    );
    let http = FakeFetcher::new(Some("http"), &[]);
    let engines = FakeEngines::new(http.clone(), Ok(FakeFetcher::new(None, &[])));
    let mut env = env(&db_path, sites, engines);
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    run(&auto_at_timeout("someone", 5.0), &env).await;

    assert_eq!(
        timeouts_for(&http, "https://examplesite-alpha.test/someone"),
        [Duration::from_secs(5)]
    );
}

/// Only auto has a browser to fall back on: explicit http keeps clock and retry.
#[tokio::test]
async fn explicit_http_mode_keeps_the_full_clock_and_retry() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let target = "https://examplesite-alpha.test/someone";
    let http = FakeFetcher::new(Some("http"), &[(target, Behaviour::Fail("Timeout Error"))]);
    let engines = FakeEngines::new(http.clone(), Ok(FakeFetcher::new(None, &[])));
    let env = env(&db_path, manifest(&[]), engines);
    let mut req = request("someone", TransportChoice::Http);
    req.overrides.as_mut().unwrap().timeout = Some(60.0);

    run(&req, &env).await;

    assert_eq!(
        timeouts_for(&http, target),
        [
            sift_scan::probe::FIRST_ATTEMPT_TIMEOUT,
            Duration::from_secs(60)
        ]
    );
}

// ------------------------------------------------------------ who is being checked

/// One site's own events, in order.
fn steps_of(events: &[ScanEvent], site: &str) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match &e.body {
            EventBody::SiteStarted {
                site_name,
                limit_ms,
            } if site_name == site => Some(format!("started {limit_ms}")),
            EventBody::SiteWaiting { site_name, reason } if site_name == site => {
                Some(format!("waiting {reason:?}"))
            }
            EventBody::SiteResult { result } if result.site_name == site => {
                Some("result".to_owned())
            }
            _ => None,
        })
        .collect()
}

fn at_once(username: &str, transport: TransportChoice, concurrency: i64) -> ScanRequest {
    let mut req = request(username, transport);
    let overrides = req.overrides.as_mut().unwrap();
    overrides.concurrency = Some(concurrency);
    overrides.timeout = Some(60.0);
    req
}

const SHORT_FETCH: Duration = Duration::from_millis(10);

#[tokio::test]
async fn every_site_is_announced_once_before_its_result() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let http = FakeFetcher::taking(SHORT_FETCH, Some("http"), &[]);
    let engines = FakeEngines::new(http.clone(), Ok(FakeFetcher::new(None, &[])));
    let env = env(&db_path, manifest(&[]), engines);

    let (events, _) = run(&at_once("someone", TransportChoice::Http, 3), &env).await;

    assert_envelope(&events);
    let results = site_results(&events);
    assert_eq!(results.len(), 8);
    for result in &results {
        assert_eq!(
            steps_of(&events, &result.site_name),
            ["started 25000", "result"]
        );
    }
    // The limit is what it was: three at once, and all three used.
    assert_eq!(http.peak.load(Ordering::SeqCst), 3);
    // They start in the order the scan checks them in, not all at once.
    let first_result = types(&events)
        .iter()
        .position(|t| *t == "site_result")
        .unwrap();
    let before = types(&events)[..first_result]
        .iter()
        .filter(|t| **t == "site_started")
        .count();
    assert!((3..8).contains(&before), "{before} started before a result");
}

#[tokio::test]
async fn a_timed_out_site_says_it_waits_for_its_second_try() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let http = FakeFetcher::taking(
        SHORT_FETCH,
        Some("http"),
        &[(
            "https://examplesite-alpha.test/someone",
            Behaviour::Fail("Timeout Error"),
        )],
    );
    let engines = FakeEngines::new(http, Ok(FakeFetcher::new(None, &[])));
    let env = env(&db_path, manifest(&[]), engines);

    let (events, _) = run(&at_once("someone", TransportChoice::Http, 2), &env).await;
    assert_eq!(
        steps_of(&events, "ExampleSite Alpha"),
        [
            "started 25000",
            "waiting Timeout",
            "started 60000",
            "result"
        ]
    );
    // Behind everyone who was already waiting: the last site to start.
    let last_started = events.iter().rev().find_map(|e| match &e.body {
        EventBody::SiteStarted { site_name, .. } => Some(site_name.clone()),
        _ => None,
    });
    assert_eq!(last_started.as_deref(), Some("ExampleSite Alpha"));

    // With a place free at once it never waits, so it does not say it does.
    let mut req = at_once("other", TransportChoice::Http, 2);
    req.sites = Some(vec!["ExampleSite Alpha".to_owned()]);
    let http = FakeFetcher::taking(
        SHORT_FETCH,
        Some("http"),
        &[(
            "https://examplesite-alpha.test/other",
            Behaviour::Fail("Timeout Error"),
        )],
    );
    let engines = FakeEngines::new(http, Ok(FakeFetcher::new(None, &[])));
    let (events, _) = run(&req, &self::env(&db_path, manifest(&[]), engines)).await;
    assert_eq!(
        steps_of(&events, "ExampleSite Alpha"),
        ["started 25000", "started 60000", "result"]
    );
}

/// Auto: the browser has its own places, and an escalated site queues there.
/// The canary asks about another username, so nothing is said about it.
#[tokio::test]
async fn an_escalated_site_says_it_needs_a_second_look() {
    let dir = tempfile::tempdir().unwrap();
    let db_path = dir.path().join("new.sqlite");
    let sites = manifest(&[]);
    for name in ["ExampleSite Alpha", "ExampleSite Beta"] {
        calibrate_http(&db_path, name, &sites[name], "known");
    }
    let http = FakeFetcher::taking(
        SHORT_FETCH,
        Some("http"),
        &[(
            "https://examplesite-beta.test/someone",
            Behaviour::Respond(503, "busy"),
        )],
    );
    let browser = FakeFetcher::taking(SHORT_FETCH * 5, None, &[]);
    let engines = FakeEngines::new(http.clone(), Ok(browser));
    let mut env = env(&db_path, sites, engines);
    env.now = sift_scan::auto::parse_iso_seconds("2026-11-22T10:00:00+00:00");

    let (events, _) = run(&at_once("someone", TransportChoice::Auto, 2), &env).await;

    assert_eq!(
        steps_of(&events, "ExampleSite Alpha"),
        ["started 10000", "result"]
    );
    assert_eq!(
        steps_of(&events, "ExampleSite Beta"),
        [
            "started 10000",
            "waiting SecondLook",
            "started 25000",
            "result"
        ]
    );
    // Both canaries went out, and took places like any other request.
    assert_eq!(http.calls.lock().unwrap().len(), 4);
    assert_eq!(http.peak.load(Ordering::SeqCst), 2);
}
