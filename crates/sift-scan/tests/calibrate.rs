//! Calibration against fake engines (no network, no browser): the tiers and
//! reasons Python's `calibration.py` decides, the rows it saves, a stopped
//! run keeping what it saved, a browser that will not start, and one site
//! failing (by panicking) without costing the others.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::future::BoxFuture;
use indexmap::IndexMap;
use rusqlite::types::Value;
use sift_core::wmn::SiteRecord;
use sift_scan::calibrate::{
    CalibrationBrowserState, CalibrationEvent, CalibrationOutcome, CalibrationOutcomeKind,
    CalibrationRequest, NameRng, iso_utc, run_calibration_seeded,
};
use sift_scan::events::{BrowserState, UnavailableReason};
use sift_scan::{
    BrowserFailure, CancelToken, EngineProvider, EngineSettings, FetchFail, FetchResult, Fetcher,
    Manifest, Resp, ScanEnvironment, StatusSink,
};
use sift_store::config::SiftSettings;
use sift_store::db::SiftDb;

const NOW: i64 = 1_795_000_000;

#[derive(Clone, Copy, Debug)]
enum Answer {
    Claimed,
    Absent,
    Forbidden,
    Fail,
    Hang,
    Panic,
}

/// How one site answers on one engine: `(username, call number for that
/// URL)` to an answer. Anything not listed answers truthfully: the known
/// user claimed, everyone else absent.
type Rule = Arc<dyn Fn(&str, usize) -> Answer + Send + Sync>;

struct FakeFetcher {
    rules: HashMap<String, Rule>,
    calls: Mutex<HashMap<String, usize>>,
    closed: AtomicUsize,
}

impl FakeFetcher {
    fn new(rules: Vec<(&str, Rule)>) -> Arc<Self> {
        Arc::new(Self {
            rules: rules.into_iter().map(|(s, r)| (s.to_owned(), r)).collect(),
            calls: Mutex::new(HashMap::new()),
            closed: AtomicUsize::new(0),
        })
    }

    fn answer(&self, url: &str) -> BoxFuture<'static, FetchResult> {
        // https://<slug>.test/<user>
        let rest = url.trim_start_matches("https://");
        let (host, user) = rest.split_once('/').unwrap_or((rest, ""));
        let slug = host.trim_end_matches(".test").to_owned();
        let user = user.to_owned();
        let call = {
            let mut calls = self.calls.lock().unwrap();
            let n = calls.entry(url.to_owned()).or_default();
            *n += 1;
            *n
        };
        let answer = match self.rules.get(&slug) {
            Some(rule) => rule(&user, call),
            None if user.starts_with("known") || user == "alive" => Answer::Claimed,
            None => Answer::Absent,
        };
        Box::pin(async move {
            let respond = |status: u16, text: &str| {
                Ok(Some(Resp {
                    status,
                    text: text.to_owned(),
                    elapsed: Duration::from_millis(1),
                    ..Resp::default()
                }))
            };
            match answer {
                Answer::Claimed => respond(200, "<html>PROFILE_MARKER</html>"),
                Answer::Absent => respond(404, "NOT_FOUND_MARKER"),
                Answer::Forbidden => respond(403, "denied"),
                Answer::Fail => Err(FetchFail::new("Timeout Error", "fake")),
                Answer::Hang => {
                    tokio::time::sleep(Duration::from_secs(3600)).await;
                    Ok(None)
                }
                Answer::Panic => panic!("fake site panicked"),
            }
        })
    }
}

impl Fetcher for FakeFetcher {
    fn fixed_transport(&self) -> Option<&'static str> {
        None
    }

    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        _: &'a [(String, String)],
        _: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        self.answer(url)
    }

    fn fetch_api<'a>(
        &'a self,
        _: &'a str,
        url: &'a str,
        _: &'a [(String, String)],
        _: Duration,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        self.answer(url)
    }

    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        self.closed.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
}

struct FakeEngines {
    http: Arc<FakeFetcher>,
    browser: Result<Arc<FakeFetcher>, BrowserFailure>,
    started: Mutex<Vec<&'static str>>,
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

fn record(slug: &str, known: &[&str]) -> SiteRecord {
    serde_json::from_value(serde_json::json!({
        "url": format!("https://{slug}.test/{{}}"),
        "urlProfile": format!("https://{slug}.test/{{}}"),
        "urlMain": format!("https://{slug}.test/"),
        "username_claimed": known[0],
        "known": known,
        "category": "social",
        "isNSFW": false,
        "request_method": "GET",
        "detection": {
            "exists": {"code": 200, "string": "PROFILE_MARKER"},
            "missing": {"code": 404, "string": "NOT_FOUND_MARKER"}
        }
    }))
    .expect("record")
}

fn manifest(sites: &[(&str, &[&str])]) -> Arc<Manifest> {
    let mut map = IndexMap::new();
    for (name, known) in sites {
        map.insert((*name).to_owned(), record(&name.to_lowercase(), known));
    }
    Arc::new(map)
}

fn env(db: &Path, manifest: Arc<Manifest>, engines: Arc<FakeEngines>) -> ScanEnvironment {
    ScanEnvironment {
        db_path: db.to_path_buf(),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(manifest),
        engines,
        ai: sift_scan::AiEnvironment::none(),
        now: Some(NOW),
    }
}

fn rule(f: impl Fn(&str, usize) -> Answer + Send + Sync + 'static) -> Rule {
    Arc::new(f)
}

async fn calibrate(
    env: &ScanEnvironment,
    request: &CalibrationRequest,
    cancel_after_sites: Option<usize>,
) -> (Vec<CalibrationEvent>, CalibrationOutcome) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    let outcome = run_calibration_seeded(
        "cal-1",
        request,
        env,
        move |event| {
            let mut list = sink.lock().unwrap();
            list.push(event);
            let sites = list
                .iter()
                .filter(|e| matches!(e, CalibrationEvent::Site { .. }))
                .count();
            if cancel_after_sites.is_some_and(|n| sites >= n) {
                trigger.cancel();
            }
        },
        cancel,
        NameRng::from_seed(42),
    )
    .await;
    let events = events.lock().unwrap().clone();
    (events, outcome)
}

/// `site -> (tier, reason, known_user, calibrated_at, fingerprint)`.
fn stored(db: &Path) -> HashMap<String, Vec<Value>> {
    let db = SiftDb::open(&db.to_string_lossy()).expect("db");
    let rows = db.get_calibrations().expect("rows");
    let mut out = HashMap::new();
    for row in rows {
        let Some(Value::Text(name)) = row.get("site_name").cloned() else {
            continue;
        };
        let get = |c: &str| row.get(c).cloned().unwrap_or(Value::Null);
        out.insert(
            name,
            vec![
                get("tier"),
                get("reason"),
                get("known_user"),
                get("calibrated_at"),
                get("manifest_fingerprint"),
            ],
        );
    }
    let _ = db.close();
    out
}

fn text(value: &str) -> Value {
    Value::Text(value.to_owned())
}

#[tokio::test]
async fn tiers_and_reasons_are_python_s_and_every_row_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let sites: &[(&str, &[&str])] = &[
        ("Good", &["known"]),
        ("Lying", &["known"]),
        ("Dead", &["known"]),
        ("Echo", &["known"]),
        ("Walled", &["known"]),
        ("Flaky", &["known"]),
        ("Rescued", &["gone", "alive"]),
    ];
    let manifest = manifest(sites);
    let http = FakeFetcher::new(vec![
        // A cheap tier lying confidently: the real account reads absent.
        ("lying", rule(|_, _| Answer::Absent)),
        ("dead", rule(|_, _| Answer::Absent)),
        ("echo", rule(|_, _| Answer::Claimed)),
        ("walled", rule(|_, _| Answer::Forbidden)),
        // Passes round 1, then the known user reads absent.
        (
            "flaky",
            rule(|user, call| {
                if user == "known" && call == 1 {
                    Answer::Claimed
                } else {
                    Answer::Absent
                }
            }),
        ),
    ]);
    let browser = FakeFetcher::new(vec![
        ("dead", rule(|_, _| Answer::Absent)),
        ("echo", rule(|_, _| Answer::Claimed)),
        ("walled", rule(|_, _| Answer::Forbidden)),
        ("flaky", rule(|_, _| Answer::Fail)),
    ]);
    let engines = Arc::new(FakeEngines {
        http: http.clone(),
        browser: Ok(browser.clone()),
        started: Mutex::new(Vec::new()),
    });
    let env = env(&db, manifest.clone(), engines.clone());
    let (events, outcome) = calibrate(&env, &CalibrationRequest::default(), None).await;

    assert_eq!(outcome.outcome, CalibrationOutcomeKind::Completed);
    assert_eq!(outcome.exit_code, 0);
    assert_eq!(*engines.started.lock().unwrap(), ["http", "browser"]);
    assert_eq!(http.closed.load(Ordering::SeqCst), 1);
    assert_eq!(browser.closed.load(Ordering::SeqCst), 1);

    let rows = stored(&db);
    let at = text(&iso_utc(NOW));
    let expect = |site: &str, tier: &str, reason: Option<&str>, known: Option<&str>| {
        let row = rows.get(site).unwrap_or_else(|| panic!("{site} saved"));
        assert_eq!(row[0], text(tier), "{site} tier");
        assert_eq!(row[1], reason.map_or(Value::Null, text), "{site} reason");
        assert_eq!(row[2], known.map_or(Value::Null, text), "{site} known user");
        assert_eq!(row[3], at, "{site} calibrated_at");
        assert_eq!(
            row[4],
            text(&sift_scan::auto::manifest_fingerprint(&manifest[site])),
            "{site} fingerprint"
        );
    };
    expect("Good", "http", None, Some("known"));
    expect("Lying", "browser", None, Some("known"));
    expect("Dead", "unverified", Some("absent_everywhere"), None);
    expect("Echo", "unverified", Some("claimed_both"), None);
    expect("Walled", "unverified", Some("blocked"), None);
    expect("Flaky", "unverified", Some("unstable"), None);
    expect("Rescued", "http", None, Some("alive"));
    assert_eq!(rows.len(), 7);

    // The stored rows are exactly the ones announced, and they read back as
    // the stale-free view.
    let site_rows: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CalibrationEvent::Site { row } => Some(row.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(site_rows.len(), 7);
    assert!(site_rows.iter().all(|r| !r.stale));
    let echo = site_rows.iter().find(|r| r.site_name == "Echo").unwrap();
    assert!(
        echo.detail
            .as_deref()
            .unwrap()
            .starts_with("http: known user 'known' claimed, but the absent control 'zq"),
        "{:?}",
        echo.detail
    );
    assert!(matches!(
        events.first(),
        Some(CalibrationEvent::Started { total: 7, .. })
    ));
    let browser_states: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            CalibrationEvent::BrowserStatus { state, .. } => Some(*state),
            _ => None,
        })
        .collect();
    assert_eq!(
        browser_states,
        [
            CalibrationBrowserState::Starting,
            CalibrationBrowserState::Ready
        ]
    );
    match events.last() {
        Some(CalibrationEvent::Finished { outcome, tiers, .. }) => {
            assert_eq!(*outcome, CalibrationOutcomeKind::Completed);
            assert_eq!(
                (
                    tiers.http,
                    tiers.browser,
                    tiers.unverified,
                    tiers.not_calibrated
                ),
                (2, 1, 4, 0)
            );
        }
        other => panic!("last event: {other:?}"),
    }
}

#[tokio::test]
async fn http_proving_everything_never_starts_the_browser() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let engines = Arc::new(FakeEngines {
        http: FakeFetcher::new(vec![]),
        browser: Ok(FakeFetcher::new(vec![])),
        started: Mutex::new(Vec::new()),
    });
    let env = env(
        &db,
        manifest(&[("A", &["known"]), ("B", &["known"])]),
        engines.clone(),
    );
    let (_, outcome) = calibrate(&env, &CalibrationRequest::default(), None).await;
    assert_eq!(outcome.run.tiers().http, 2);
    assert_eq!(*engines.started.lock().unwrap(), ["http"]);
}

#[tokio::test]
async fn a_missing_browser_leaves_its_sites_uncalibrated_and_the_run_completes() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let engines = Arc::new(FakeEngines {
        http: FakeFetcher::new(vec![
            ("zeta", rule(|_, _| Answer::Absent)),
            ("alpha", rule(|_, _| Answer::Forbidden)),
        ]),
        browser: Err(BrowserFailure {
            reason: UnavailableReason::NotInstalled,
            code: "browser_not_installed",
            message: "CloakBrowser is not installed".to_owned(),
        }),
        started: Mutex::new(Vec::new()),
    });
    let env = env(
        &db,
        manifest(&[
            ("Zeta", &["known"]),
            ("Fine", &["known"]),
            ("alpha", &["known"]),
        ]),
        engines,
    );
    let (events, outcome) = calibrate(&env, &CalibrationRequest::default(), None).await;
    assert_eq!(outcome.outcome, CalibrationOutcomeKind::Completed);
    assert_eq!(outcome.run.not_calibrated, ["alpha", "Zeta"]);
    let rows = stored(&db);
    assert_eq!(
        rows.keys().collect::<Vec<_>>(),
        ["Fine"],
        "untested sites are not stored"
    );
    assert!(events.iter().any(|e| matches!(
        e,
        CalibrationEvent::BrowserStatus {
            state: CalibrationBrowserState::Unavailable,
            error: Some(error),
        } if error.code == "browser_not_installed"
    )));
    match events.last() {
        Some(CalibrationEvent::Finished {
            tiers,
            not_calibrated_sites,
            ..
        }) => {
            assert_eq!((tiers.http, tiers.not_calibrated), (1, 2));
            assert_eq!(not_calibrated_sites, &["alpha", "Zeta"]);
        }
        other => panic!("last event: {other:?}"),
    }
}

#[tokio::test]
async fn stopping_keeps_every_row_saved_before_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let http = FakeFetcher::new(vec![("slow", rule(|_, _| Answer::Hang))]);
    let engines = Arc::new(FakeEngines {
        http: http.clone(),
        browser: Ok(FakeFetcher::new(vec![])),
        started: Mutex::new(Vec::new()),
    });
    let env = env(
        &db,
        manifest(&[("Slow", &["known"]), ("Quick", &["known"])]),
        engines.clone(),
    );
    let (events, outcome) = tokio::time::timeout(
        Duration::from_secs(20),
        calibrate(&env, &CalibrationRequest::default(), Some(1)),
    )
    .await
    .expect("a stop ends the run");
    assert_eq!(outcome.outcome, CalibrationOutcomeKind::Interrupted);
    assert_eq!(outcome.exit_code, 130);
    let rows = stored(&db);
    assert_eq!(rows.keys().collect::<Vec<_>>(), ["Quick"]);
    assert_eq!(http.closed.load(Ordering::SeqCst), 1, "closed on stop");
    assert_eq!(*engines.started.lock().unwrap(), ["http"]);
    assert!(matches!(
        events.last(),
        Some(CalibrationEvent::Finished {
            outcome: CalibrationOutcomeKind::Interrupted,
            ..
        })
    ));
}

#[tokio::test]
async fn one_site_panicking_costs_only_that_site() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let engines = Arc::new(FakeEngines {
        http: FakeFetcher::new(vec![("broken", rule(|_, _| Answer::Panic))]),
        browser: Ok(FakeFetcher::new(vec![(
            "broken",
            rule(|_, _| Answer::Panic),
        )])),
        started: Mutex::new(Vec::new()),
    });
    let env = env(
        &db,
        manifest(&[
            ("Broken", &["known"]),
            ("One", &["known"]),
            ("Two", &["known"]),
        ]),
        engines,
    );
    let (events, outcome) = calibrate(&env, &CalibrationRequest::default(), None).await;
    assert_eq!(outcome.outcome, CalibrationOutcomeKind::Completed);
    let rows = stored(&db);
    assert_eq!(rows["One"][0], text("http"));
    assert_eq!(rows["Two"][0], text("http"));
    assert_eq!(rows["Broken"][0], text("unverified"));
    assert_eq!(rows["Broken"][1], text("undecided"));
    let broken = events
        .iter()
        .find_map(|e| match e {
            CalibrationEvent::Site { row } if row.site_name == "Broken" => Some(row.clone()),
            _ => None,
        })
        .unwrap();
    assert!(
        broken
            .detail
            .as_deref()
            .unwrap()
            .contains("calibration failed: panic: fake site panicked"),
        "{:?}",
        broken.detail
    );
}

#[tokio::test]
async fn named_sites_only_and_unknown_names_are_reported() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("cal.db");
    let engines = Arc::new(FakeEngines {
        http: FakeFetcher::new(vec![]),
        browser: Ok(FakeFetcher::new(vec![])),
        started: Mutex::new(Vec::new()),
    });
    let env = env(
        &db,
        manifest(&[("GitHub", &["known"]), ("Other", &["known"])]),
        engines,
    );
    let request = CalibrationRequest {
        sites: Some(vec!["github".to_owned(), "Nowhere".to_owned()]),
        ..CalibrationRequest::default()
    };
    let (events, outcome) = calibrate(&env, &request, None).await;
    assert_eq!(outcome.run.results.len(), 1);
    assert_eq!(outcome.run.results[0].site_name, "GitHub");
    assert!(events.iter().any(|e| matches!(
        e,
        CalibrationEvent::Message { code, text, .. }
            if code == "sites_not_found" && text.contains("'Nowhere'")
    )));

    let none = CalibrationRequest {
        sites: Some(vec!["Nowhere".to_owned()]),
        ..CalibrationRequest::default()
    };
    let (events, outcome) = calibrate(&env, &none, None).await;
    assert_eq!(outcome.outcome, CalibrationOutcomeKind::Failed);
    assert_eq!(outcome.exit_code, 1);
    assert!(matches!(
        events.last(),
        Some(CalibrationEvent::Finished { error: Some(e), .. }) if e.code == "invalid_input"
    ));

    let bad = CalibrationRequest {
        timeout: Some(0.0),
        ..CalibrationRequest::default()
    };
    let (_, outcome) = calibrate(&env, &bad, None).await;
    assert_eq!(
        (outcome.outcome, outcome.exit_code),
        (CalibrationOutcomeKind::Failed, 2)
    );
}
