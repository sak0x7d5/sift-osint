//! `analyse: true` runs: Pass 1 alongside the scan against a FAKE
//! llama-server (axum on a loopback port), the ordered shutdown, Pass 2,
//! model-startup failure, targeted runs, fresh re-extraction and cancel.
//! No network, no browser, no model.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::routing::{get, post};
use axum::{Json, Router};
use futures::future::BoxFuture;
use indexmap::IndexMap;
use rusqlite::types::Value as Sql;
use serde_json::{Value, json};
use sift_ai::pipeline::ContentExtractor;
use sift_core::wmn::SiteRecord;
use sift_scan::{
    AiEnvironment, BrowserFailure, CancelToken, EngineProvider, EngineSettings, EventBody,
    FetchResult, Fetcher, Overrides, Resp, ScanEnvironment, ScanEvent, ScanMode, ScanRequest,
    StatusSink, TransportChoice, plan_scan, run_scan,
};
use sift_store::config::{AiSettings, SiftSettings};
use sift_store::db::SiftDb;

const USER: &str = "golden_user";
const PAGE: &str = "- Title: Ada Example (@golden_user)\n- Description: Ada Example, Zurich\n## Main content\nhello";

// ------------------------------------------------------------ fake model

async fn chat(Json(body): Json<Value>) -> Json<Value> {
    let content = if body["max_tokens"] == 16 {
        "ok".to_owned()
    } else {
        json!({
            "reasoning": "include Ada Example as full_name; include Zurich as location",
            "extraction": {"full_name": ["Ada Example"], "location": ["Zurich"]},
        })
        .to_string()
    };
    Json(json!({
        "choices": [{"message": {"content": content, "reasoning_content": ""}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 5},
    }))
}

async fn fake_model() -> String {
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route(
            "/props",
            get(|| async {
                Json(json!({
                    "model_path": "C:\\models\\Qwen3-8B-Q4_K_M.gguf",
                    "default_generation_settings": {"n_ctx": 8192},
                }))
            }),
        )
        .route(
            "/v1/models",
            get(|| async {
                Json(json!({"data": [{"id": "Qwen3-8B-Q4_K_M.gguf",
                    "status": {"value": "loaded"}}]}))
            }),
        )
        .route("/v1/chat/completions", post(chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

fn closed_port_url() -> String {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    format!("http://127.0.0.1:{port}")
}

struct FixedText;

impl ContentExtractor for FixedText {
    fn extract(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Result<String, String> {
        Ok(PAGE.to_owned())
    }
}

fn ai_env(base_url: &str, dir: &Path) -> AiEnvironment {
    let mut settings = AiSettings::new(base_url, "Qwen3-8B-Q4_K_M.gguf").unwrap();
    // Never start a real llama-server from PATH.
    settings.server_binary = Some("Z:/no/such/llama-server.exe".into());
    let mut ai = AiEnvironment::none();
    ai.settings = Some(settings);
    ai.options.extractor = Arc::new(FixedText);
    ai.options.preset_path = dir.join("llama-models.ini");
    ai
}

// ------------------------------------------------------------ fake sites

fn record(slug: &str) -> SiteRecord {
    serde_json::from_value(json!({
        "url": format!("https://{slug}.test/{{}}"),
        "urlProfile": format!("https://{slug}.test/{{}}"),
        "urlMain": format!("https://{slug}.test/"),
        "username_claimed": "known",
        "known": ["known"],
        "category": "social",
        "isNSFW": false,
        "request_method": "GET",
        "detection": {
            "exists": {"code": 200, "string": "PROFILE_MARKER"},
            "missing": {"code": 404, "string": "NOT_FOUND_MARKER"}
        }
    }))
    .unwrap()
}

/// `found-*` answer CLAIMED, `gone-*` answer absent, `hang-*` never answer.
struct Sites;

impl Fetcher for Sites {
    fn fixed_transport(&self) -> Option<&'static str> {
        Some("http")
    }
    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        _: &'a [(String, String)],
        _: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        let url = url.to_owned();
        Box::pin(async move {
            if url.contains("hang-") {
                tokio::time::sleep(Duration::from_secs(3600)).await;
            }
            let (status, text) = if url.contains("gone-") {
                (404, "NOT_FOUND_MARKER")
            } else {
                (200, "<html>PROFILE_MARKER</html>")
            };
            Ok(Some(Resp {
                status,
                text: text.to_owned(),
                elapsed: Duration::from_millis(1),
                ..Resp::default()
            }))
        })
    }
    fn fetch_api<'a>(
        &'a self,
        _: &'a str,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
        _: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        self.fetch_page(url, headers, timeout)
    }
    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
    fn is_gone(&self) -> BoxFuture<'_, bool> {
        Box::pin(async { false })
    }
}

struct Engines;

impl EngineProvider for Engines {
    fn start_http(
        &self,
        _: &EngineSettings,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, String>> {
        Box::pin(async { Ok(Arc::new(Sites) as Arc<dyn Fetcher>) })
    }
    fn start_browser(
        &self,
        _: &EngineSettings,
        _: StatusSink,
    ) -> BoxFuture<'static, Result<Arc<dyn Fetcher>, BrowserFailure>> {
        Box::pin(async { Ok(Arc::new(Sites) as Arc<dyn Fetcher>) })
    }
}

fn env(db: &Path, names: &[&str], ai: AiEnvironment) -> ScanEnvironment {
    let mut sites = IndexMap::new();
    for name in names {
        sites.insert((*name).to_owned(), record(name));
    }
    ScanEnvironment {
        db_path: db.to_path_buf(),
        stored: SiftSettings::default(),
        stored_error: None,
        manifest: Some(Arc::new(sites)),
        engines: Arc::new(Engines),
        ai,
        now: None,
    }
}

fn request() -> ScanRequest {
    ScanRequest {
        username: USER.to_owned(),
        analyse: true,
        overrides: Some(Overrides {
            transport: Some(TransportChoice::Http),
            ..Overrides::default()
        }),
        ..ScanRequest::default()
    }
}

async fn run(req: &ScanRequest, env: &ScanEnvironment) -> Vec<ScanEvent> {
    run_with(req, env, CancelToken::new()).await
}

async fn run_with(req: &ScanRequest, env: &ScanEnvironment, cancel: CancelToken) -> Vec<ScanEvent> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    run_scan(
        "job",
        req,
        env,
        move |event| sink.lock().unwrap().push(event),
        cancel,
    )
    .await;
    let events = events.lock().unwrap().clone();
    for (i, event) in events.iter().enumerate() {
        assert_eq!(event.seq, i as u64 + 1, "seq has no gaps");
    }
    events
}

fn types(events: &[ScanEvent]) -> Vec<&'static str> {
    events.iter().map(|e| e.body.type_name()).collect()
}

fn position(events: &[ScanEvent], name: &str) -> usize {
    types(events)
        .iter()
        .position(|t| *t == name)
        .unwrap_or_else(|| panic!("no {name} in {:?}", types(events)))
}

fn ai_body<'a>(events: &'a [ScanEvent], name: &str) -> Vec<&'a Value> {
    events
        .iter()
        .filter_map(|e| match &e.body {
            EventBody::Ai(body) if body["type"] == name => Some(body),
            _ => None,
        })
        .collect()
}

/// `(site_name, ai_extraction, ai_extraction_contract_hash, force flag)`.
fn extractions(db: &Path) -> Vec<(String, Option<String>, Option<String>)> {
    let db = SiftDb::open_read_only(&db.to_string_lossy()).unwrap();
    let raw = db
        .store()
        .execute_raw(
            "SELECT site_name, ai_extraction, ai_extraction_contract_hash FROM results \
             WHERE status = 'Claimed' ORDER BY site_name",
            &[],
        )
        .unwrap();
    raw.rows
        .into_iter()
        .map(|row| {
            let text = |v: &Sql| match v {
                Sql::Text(t) => Some(t.clone()),
                _ => None,
            };
            (text(&row[0]).unwrap(), text(&row[1]), text(&row[2]))
        })
        .collect()
}

// ------------------------------------------------------------ tests

#[tokio::test]
async fn analyse_runs_pass_one_alongside_and_shuts_down_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let url = fake_model().await;
    let env = env(
        &db,
        &["found-a", "found-b", "gone-c"],
        ai_env(&url, dir.path()),
    );
    let events = run(&request(), &env).await;

    // Every event, AI rows included, round-trips through the wire shape.
    for event in &events {
        let wire = serde_json::to_string(event).unwrap();
        let back: ScanEvent = serde_json::from_str(&wire).unwrap();
        assert_eq!(&back, event, "{wire}");
    }

    // run_started carries the AI configuration.
    let EventBody::RunStarted { ai, analyse, .. } = &events[0].body else {
        panic!("first event");
    };
    assert!(*analyse);
    assert_eq!(ai.as_ref().unwrap().base_url, url);

    // 4.5 rule 7: each site's scheduling after its own result.
    for site in ["found-a", "found-b"] {
        let result = events
            .iter()
            .position(
                |e| matches!(&e.body, EventBody::SiteResult { result } if result.site_name == site),
            )
            .unwrap();
        let scheduled = events
            .iter()
            .position(|e| {
                matches!(&e.body, EventBody::Ai(b)
                    if b["type"] == "ai_job_scheduled" && b["site_name"] == site)
            })
            .unwrap();
        assert!(result < scheduled, "{site}");
    }
    assert_eq!(
        ai_body(&events, "ai_job_scheduled").len(),
        2,
        "absent sites are never analysed"
    );

    // Rule 10: the load-bearing shutdown order.
    let order = [
        "scan_finished",
        "ai_scheduling_closed",
        "ai_pass_finished",
        "synthesis_started",
        "synthesis_finished",
        "run_finished",
    ];
    let positions: Vec<usize> = order.iter().map(|n| position(&events, n)).collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "{:?}",
        types(&events)
    );
    let last_job = types(&events)
        .iter()
        .rposition(|t| t.starts_with("ai_job_"))
        .unwrap();
    assert!(last_job < position(&events, "ai_pass_finished"));

    let model_states: Vec<&Value> = ai_body(&events, "ai_model")
        .into_iter()
        .map(|b| &b["state"])
        .collect();
    assert_eq!(model_states.first().unwrap().as_str(), Some("starting"));
    assert_eq!(model_states.last().unwrap().as_str(), Some("ready"));
    let pass = ai_body(&events, "ai_pass_finished")[0];
    assert_eq!(pass["with_facts"], 2);
    assert_eq!(pass["model_available"], true);
    let profile = &ai_body(&events, "synthesis_finished")[0]["profile"];
    assert!(profile.is_object());

    // Every claimed row is extracted under the current contract.
    let hash = sift_ai::pass_one_contract_hash();
    let rows = extractions(&db);
    assert_eq!(rows.len(), 2);
    for (site, extraction, contract) in rows {
        assert!(extraction.unwrap().contains("Ada Example"), "{site}");
        assert_eq!(contract.as_deref(), Some(hash.as_str()));
    }

    // plan_scan now counts what is waiting: nothing.
    let plan = plan_scan(USER, true, None, &env).unwrap();
    assert_eq!(plan.pending_analysis, Some(0));

    // A resume with nothing to check still closes the queue and synthesises
    // (from the cache this time), and fetches nothing.
    let events = run(&request(), &env).await;
    assert!(types(&events).contains(&"nothing_to_check"));
    let finished = ai_body(&events, "synthesis_finished");
    assert_eq!(finished[0]["cache_hit"], true);
    assert_eq!(ai_body(&events, "ai_job_scheduled").len(), 0);
}

#[tokio::test]
async fn model_that_cannot_start_defers_every_job_and_leaves_rows_pending() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let env = env(
        &db,
        &["found-a", "gone-c"],
        ai_env(&closed_port_url(), dir.path()),
    );
    let events = run(&request(), &env).await;

    let states: Vec<String> = ai_body(&events, "ai_model")
        .into_iter()
        .map(|b| b["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states.last().map(String::as_str), Some("failed"));
    let deferred = ai_body(&events, "ai_job_deferred");
    assert_eq!(deferred.len(), 1);
    assert_eq!(deferred[0]["reason"], "model_unavailable");
    assert!(ai_body(&events, "ai_job_started").is_empty());
    // No model: no Pass 2 at all, and the scan itself completed.
    assert!(!types(&events).iter().any(|t| t.starts_with("synthesis")));
    let EventBody::RunFinished { outcome, .. } = &events.last().unwrap().body else {
        panic!()
    };
    assert_eq!(format!("{outcome:?}"), "Completed");
    // The row stays retryable.
    let rows = extractions(&db);
    assert_eq!(rows[0].1, None);
    let plan = plan_scan(USER, true, None, &env).unwrap();
    assert_eq!(plan.pending_analysis, Some(1));
}

#[tokio::test]
async fn targeted_runs_pass_one_only_and_fresh_re_extracts() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let url = fake_model().await;
    let env = env(&db, &["found-a", "found-b"], ai_env(&url, dir.path()));
    run(&request(), &env).await;

    // `--site --ai`: forced Pass 1 for the named site, no sweep, no Pass 2.
    let mut req = request();
    req.sites = Some(vec!["found-a".into()]);
    let events = run(&req, &env).await;
    let EventBody::RunStarted { targeted, .. } = &events[0].body else {
        panic!()
    };
    assert!(*targeted);
    let scheduled = ai_body(&events, "ai_job_scheduled");
    assert_eq!(scheduled.len(), 1);
    assert_eq!(
        ai_body(&events, "ai_job_finished")[0]["outcome"],
        "with_facts"
    );
    assert!(position(&events, "ai_pass_finished") < position(&events, "targeted_finished"));
    assert!(!types(&events).iter().any(|t| t.starts_with("synthesis")));

    // `--fresh`: every hit re-extracted, none skipped from the cache.
    let mut req = request();
    req.mode = ScanMode::Fresh;
    let events = run(&req, &env).await;
    let outcomes: Vec<&Value> = ai_body(&events, "ai_job_finished")
        .into_iter()
        .map(|b| &b["outcome"])
        .collect();
    assert_eq!(outcomes, [&json!("with_facts"), &json!("with_facts")]);
}

#[tokio::test]
async fn cancel_tears_the_ai_down_and_sends_no_endings() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let url = fake_model().await;
    let env = env(&db, &["found-a", "hang-b"], ai_env(&url, dir.path()));
    let cancel = CancelToken::new();
    let trigger = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(800)).await;
        trigger.cancel();
    });
    let events = tokio::time::timeout(Duration::from_secs(20), run_with(&request(), &env, cancel))
        .await
        .expect("a cancelled run ends promptly");
    let EventBody::RunFinished { exit_code, .. } = &events.last().unwrap().body else {
        panic!()
    };
    assert_eq!(*exit_code, 130);
    for never in [
        "scan_finished",
        "ai_scheduling_closed",
        "ai_pass_finished",
        "synthesis_started",
    ] {
        assert!(!types(&events).contains(&never), "{never}");
    }
}

async fn profile(
    req: &sift_scan::ProfileRequest,
    env: &ScanEnvironment,
) -> (Vec<ScanEvent>, sift_scan::RunOutcome) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    let outcome = sift_scan::run_profile(
        "job",
        req,
        env,
        move |event| sink.lock().unwrap().push(event),
        CancelToken::new(),
    )
    .await;
    let events = events.lock().unwrap().clone();
    for (i, event) in events.iter().enumerate() {
        assert_eq!(event.seq, i as u64 + 1, "seq has no gaps");
    }
    (events, outcome)
}

#[tokio::test]
async fn build_profile_runs_as_a_profile_job() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let url = fake_model().await;
    let env = env(&db, &["found-a", "found-b"], ai_env(&url, dir.path()));

    // Nothing stored: not_found, and no database is created.
    let req = sift_scan::ProfileRequest {
        username: USER.into(),
        rebuild: false,
        analyse_pending: true,
        ..Default::default()
    };
    let (events, outcome) = profile(&req, &env).await;
    assert_eq!(types(&events), ["run_started", "run_finished"]);
    assert_eq!(outcome.error.unwrap().code, "not_found");
    assert!(!db.exists());

    // Scan without AI, then build: the pending pages are read first, with
    // the queue closed so the progress has an end, then Pass 2.
    let mut req_scan = request();
    req_scan.analyse = false;
    run(&req_scan, &env).await;
    let (events, outcome) = profile(&req, &env).await;
    assert_eq!(outcome.exit_code, 0, "{:?}", types(&events));
    let EventBody::RunStarted { kind, .. } = &events[0].body else {
        panic!()
    };
    assert_eq!(format!("{kind:?}"), "Profile");
    let order = [
        "ai_scheduling_closed",
        "ai_pass_finished",
        "synthesis_started",
        "synthesis_finished",
        "run_finished",
    ];
    let positions: Vec<usize> = order.iter().map(|n| position(&events, n)).collect();
    assert!(
        positions.windows(2).all(|w| w[0] < w[1]),
        "{:?}",
        types(&events)
    );
    assert_eq!(ai_body(&events, "ai_pass_finished")[0]["with_facts"], 2);

    // Rebuild with nothing pending: no model is needed for an unanchored merge.
    let req = sift_scan::ProfileRequest {
        username: USER.into(),
        rebuild: true,
        analyse_pending: true,
        ..Default::default()
    };
    let (events, outcome) = profile(&req, &env).await;
    assert_eq!(outcome.exit_code, 0);
    assert!(ai_body(&events, "ai_model").is_empty());
    assert_eq!(
        ai_body(&events, "synthesis_finished")[0]["cache_hit"],
        false
    );
}

#[tokio::test]
async fn a_person_is_built_from_every_linked_usernames_pages() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let url = fake_model().await;
    let env = env(&db, &["found-a", "found-b"], ai_env(&url, dir.path()));
    for username in [USER, "ada_l"] {
        let mut scan = request();
        scan.username = username.into();
        scan.analyse = false;
        run(&scan, &env).await;
    }
    let req = sift_scan::ProfileRequest {
        person: Some("Ada Example".into()),
        analyse_pending: true,
        ..Default::default()
    };
    let (_, outcome) = profile(&req, &env).await;
    assert_eq!(outcome.error.unwrap().code, "not_found");

    SiftDb::open(db.to_str().unwrap())
        .unwrap()
        .create_person("Ada Example", &[USER.into(), "ada_l".into()])
        .unwrap();
    let (events, outcome) = profile(&req, &env).await;
    assert_eq!(outcome.exit_code, 0, "{:?}", types(&events));
    let EventBody::RunStarted {
        username, person, ..
    } = &events[0].body
    else {
        panic!()
    };
    assert_eq!(username, "Ada Example");
    assert_eq!(person.as_deref(), Some("Ada Example"));
    assert_eq!(ai_body(&events, "ai_pass_finished")[0]["with_facts"], 4);
    let built = &ai_body(&events, "synthesis_finished")[0]["profile"];
    assert_eq!(built["usernames"], json!([USER, "ada_l"]));
    assert_eq!(built["source_decisions"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn an_anchored_build_without_a_model_fails() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let env = env(&db, &["found-a"], ai_env(&closed_port_url(), dir.path()));
    let mut req_scan = request();
    req_scan.analyse = false;
    run(&req_scan, &env).await;
    let req = sift_scan::ProfileRequest {
        username: USER.into(),
        anchors: vec![sift_scan::Anchor {
            field: "email".into(),
            value: "ada@example.com".into(),
        }],
        rebuild: true,
        analyse_pending: true,
        ..Default::default()
    };
    let (events, outcome) = profile(&req, &env).await;
    assert_eq!(outcome.exit_code, 1);
    assert!(outcome.error.unwrap().code.starts_with("ai_"));
    assert!(!types(&events).contains(&"synthesis_finished"));
}

/// The desktop app's "Resume AI": after a run whose AI was deferred, a
/// `build_profile` with `analyse_pending` reads exactly the pages left
/// waiting, without fetching any site again. A quota deferral leaves rows
/// the same way (`quota_exhausted_defers_this_job_and_every_later_one` in
/// sift-ai's cloud tests); a model that never started is the case a
/// loopback test can stage here.
#[tokio::test]
async fn resume_ai_reads_the_pages_a_deferred_run_left_waiting() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("ai.sqlite");
    let down = env(
        &db,
        &["found-a", "found-b", "gone-c"],
        ai_env(&closed_port_url(), dir.path()),
    );
    let events = run(&request(), &down).await;
    assert_eq!(ai_body(&events, "ai_job_deferred").len(), 2);
    assert_eq!(
        plan_scan(USER, true, None, &down).unwrap().pending_analysis,
        Some(2)
    );

    let url = fake_model().await;
    let up = env(
        &db,
        &["found-a", "found-b", "gone-c"],
        ai_env(&url, dir.path()),
    );
    let req = sift_scan::ProfileRequest {
        username: USER.into(),
        analyse_pending: true,
        ..Default::default()
    };
    let (events, outcome) = profile(&req, &up).await;
    assert_eq!(outcome.exit_code, 0, "{:?}", types(&events));
    // Pages only: no site is checked again.
    assert!(!types(&events).contains(&"site_result"));
    assert!(!types(&events).contains(&"scan_started"));
    let scheduled: Vec<&Value> = ai_body(&events, "ai_job_scheduled")
        .into_iter()
        .map(|b| &b["site_name"])
        .collect();
    assert_eq!(scheduled, [&json!("found-a"), &json!("found-b")]);
    assert_eq!(ai_body(&events, "ai_pass_finished")[0]["with_facts"], 2);
    assert!(extractions(&db).iter().all(|row| row.1.is_some()));
    assert_eq!(
        plan_scan(USER, true, None, &up).unwrap().pending_analysis,
        Some(0)
    );
}
