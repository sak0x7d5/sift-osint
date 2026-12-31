//! Hosted providers against a FAKE OpenAI-compatible / Anthropic server
//! (axum on a loopback port). No real keys, no real cloud calls: the key
//! below exists only in an in-memory store, and every test checks it never
//! reaches an event, a trace or an error.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};
use sift_ai::cloud::{CloudAccess, CloudConsent, CloudProvider, RetryPolicy};
use sift_ai::contract::{self, OSINT_RESPONSE_SCHEMA, TARGET_DECISION_SCHEMA};
use sift_ai::events::{AiEvent, AiEventSink, NoEvents};
use sift_ai::pipeline::{
    AiStore, ContentExtractor, PipelineOptions, ai_event_error, pass_one_queue,
    run_pass_one_pipeline,
};
use sift_ai::provider::ProviderError;
use sift_ai::service::{AiError, AiService};
use sift_ai::{ApiKey, KeyStore, MemoryKeyStore};
use sift_secrets::SecretError;
use sift_store::config::AiSettings;
use sift_store::db::{SaveResult, SiftDb};

const KEY: &str = "sk-test-SECRET-7f3a9c";
const PAGE: &str = "- Title: Ada Example (@golden_user)\n- Description: Ada Example, Zurich\n## Main content\nhello";

fn good_reply() -> String {
    json!({
        "reasoning": "include Ada Example as full_name; include Zurich as location",
        "extraction": {"full_name": ["Ada Example"], "location": ["Zurich"]},
    })
    .to_string()
}

/// One scripted answer from the fake.
#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: Value,
}

impl Reply {
    fn chat(content: &str) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: json!({
                "choices": [{"finish_reason": "stop",
                             "message": {"role": "assistant", "content": content}}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 20},
            }),
        }
    }

    fn anthropic_tool(input: Value) -> Self {
        Self {
            status: 200,
            headers: Vec::new(),
            body: json!({
                "type": "message",
                "stop_reason": "tool_use",
                "content": [{"type": "tool_use", "id": "t1", "name": "sherlock_response",
                             "input": input}],
                "usage": {"input_tokens": 90, "output_tokens": 30},
            }),
        }
    }

    fn error(status: u16, body: Value) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
        }
    }

    fn with_header(mut self, name: &'static str, value: &str) -> Self {
        self.headers.push((name, value.to_owned()));
        self
    }
}

#[derive(Clone, Default)]
struct Fake {
    script: Arc<Mutex<VecDeque<Reply>>>,
    /// (path, auth header, x-api-key header, anthropic-version, body)
    requests: Arc<Mutex<Vec<Recorded>>>,
}

#[derive(Clone, Debug)]
struct Recorded {
    path: String,
    authorization: Option<String>,
    x_api_key: Option<String>,
    anthropic_version: Option<String>,
    body: Value,
}

impl Fake {
    fn script(&self, replies: impl IntoIterator<Item = Reply>) {
        self.script.lock().unwrap().extend(replies);
    }

    fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    fn work(&self) -> Vec<Recorded> {
        self.requests()
            .into_iter()
            .filter(|r| !r.path.ends_with("/models"))
            .collect()
    }

    fn record(&self, path: &str, headers: &HeaderMap, body: Value) {
        let header = |name: &str| {
            headers
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned)
        };
        self.requests.lock().unwrap().push(Recorded {
            path: path.to_owned(),
            authorization: header("authorization"),
            x_api_key: header("x-api-key"),
            anthropic_version: header("anthropic-version"),
            body,
        });
    }

    fn respond(&self, default: Reply) -> Response {
        let reply = self.script.lock().unwrap().pop_front().unwrap_or(default);
        let mut response = (
            StatusCode::from_u16(reply.status).unwrap(),
            axum::Json(reply.body),
        )
            .into_response();
        for (name, value) in reply.headers {
            response.headers_mut().insert(name, value.parse().unwrap());
        }
        response
    }
}

async fn openai_models(State(fake): State<Fake>, headers: HeaderMap) -> axum::Json<Value> {
    fake.record("/v1/models", &headers, Value::Null);
    axum::Json(json!({"object": "list", "data": [
        {"id": "gpt-test", "object": "model"},
        {"id": "models/gemini-test", "object": "model"},
    ]}))
}

async fn openai_chat(
    State(fake): State<Fake>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    fake.record("/v1/chat/completions", &headers, body);
    fake.respond(Reply::chat(&good_reply()))
}

async fn anthropic_models(State(fake): State<Fake>, headers: HeaderMap) -> axum::Json<Value> {
    fake.record("/anthropic/v1/models", &headers, Value::Null);
    axum::Json(json!({"data": [{"id": "claude-test", "display_name": "Claude Test"}]}))
}

async fn anthropic_messages(
    State(fake): State<Fake>,
    headers: HeaderMap,
    axum::Json(body): axum::Json<Value>,
) -> Response {
    fake.record("/anthropic/v1/messages", &headers, body);
    fake.respond(Reply::anthropic_tool(
        serde_json::from_str(&good_reply()).unwrap(),
    ))
}

async fn openrouter_models(State(fake): State<Fake>, headers: HeaderMap) -> Response {
    fake.record("/openrouter/v1/models", &headers, Value::Null);
    fake.respond(Reply::error(
        200,
        json!({"data": [
            {"id": "meta-llama/llama-3.3-70b-instruct:free", "name": "Llama 3.3 70B (free)",
             "context_length": 65536, "pricing": {"prompt": "0", "completion": "0"},
             "supported_parameters": ["response_format", "structured_outputs"]},
            {"id": "openai/gpt-4o-mini", "name": "GPT-4o-mini", "context_length": 128000,
             "pricing": {"prompt": "0.00000015", "completion": "0.0000006"},
             "supported_parameters": ["tools"]},
        ]}),
    ))
}

async fn openrouter_key(State(fake): State<Fake>, headers: HeaderMap) -> Response {
    fake.record("/openrouter/v1/key", &headers, Value::Null);
    fake.respond(Reply::error(
        200,
        json!({"data": {"label": "sk-or-v1-abc...", "usage": 0, "is_free_tier": true,
            "free_model_daily_requests": {"used": 13, "limit": 50, "remaining": 37}}}),
    ))
}

async fn serve(fake: Fake) -> String {
    let app = Router::new()
        .route("/v1/models", get(openai_models))
        .route("/v1/chat/completions", post(openai_chat))
        .route("/anthropic/v1/models", get(anthropic_models))
        .route("/anthropic/v1/messages", post(anthropic_messages))
        .route("/openrouter/v1/models", get(openrouter_models))
        .route("/openrouter/v1/key", get(openrouter_key))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

fn cloud_settings(provider: &str, base_url: &str, model: &str) -> AiSettings {
    let mut settings = AiSettings::new(base_url, model).unwrap();
    settings.provider = provider.into();
    settings.requests_per_minute = Some(1000);
    settings
}

fn fast_policy() -> RetryPolicy {
    RetryPolicy {
        max_attempts: 3,
        backoff_base: Duration::from_millis(1),
        backoff_cap: Duration::from_millis(5),
        max_retry_after: Duration::from_secs(5),
        ..RetryPolicy::default()
    }
}

/// Access with consent for `settings`, the key in memory, no environment.
fn access(settings: &AiSettings) -> CloudAccess {
    CloudAccess {
        consent: Some(CloudConsent::for_settings(settings)),
        keys: Arc::new(MemoryKeyStore::with(&settings.provider, KEY)),
        env: Arc::new(|_| None),
        policy: fast_policy(),
    }
}

#[derive(Default)]
struct Events(Mutex<Vec<AiEvent>>);

impl AiEventSink for Events {
    fn emit(&self, event: AiEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn all(&self) -> Vec<Value> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|e| serde_json::to_value(e).unwrap())
            .collect()
    }

    fn of(&self, kind: &str) -> Vec<Value> {
        self.all()
            .into_iter()
            .filter(|e| e["type"] == kind)
            .collect()
    }

    /// Every event, serialised and as Debug, for the leak check.
    fn dump(&self) -> String {
        let events = self.0.lock().unwrap();
        format!("{} {:?}", serde_json::to_string(&*events).unwrap(), *events)
    }
}

fn assert_no_key(text: &str) {
    assert!(!text.contains(KEY), "the API key leaked: {text}");
    assert!(
        !text.contains("SECRET"),
        "part of the API key leaked: {text}"
    );
}

async fn service(settings: &AiSettings, access: &CloudAccess, sink: Arc<Events>) -> AiService {
    AiService::create_with_access(settings.clone(), sink, true, access)
        .await
        .unwrap()
}

async fn extract(service: &AiService) -> Result<sift_ai::validate::PassOneResponse, AiError> {
    service
        .extract_profile("golden_user", "Alpha", Some(1), PAGE, &["full_name".into()])
        .await
}

#[tokio::test]
async fn openai_compatible_success_sends_the_schema_and_no_llama_switches() {
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let events = Arc::new(Events::default());
    let service = service(&settings, &access(&settings), events.clone()).await;
    assert!(service.is_cloud());
    assert_eq!(service.model_key(), "openai:gpt-test");
    // The Pass 1 contract hash is model- and provider-independent.
    assert_eq!(
        service.pass_one_contract_hash(),
        contract::pass_one_contract_hash()
    );

    let response = extract(&service).await.unwrap();
    assert_eq!(response.extraction["full_name"], ["Ada Example"]);

    let models = &fake.requests()[0];
    assert_eq!(models.path, "/v1/models");
    let work = fake.work();
    assert_eq!(work.len(), 1);
    let request = &work[0];
    assert_eq!(
        request.authorization.as_deref(),
        Some(&*format!("Bearer {KEY}"))
    );
    let body = &request.body;
    assert_eq!(body["model"], "gpt-test");
    assert_eq!(body["stream"], false);
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(
        body["response_format"]["json_schema"]["schema"],
        contract::schema_value(OSINT_RESPONSE_SCHEMA)
    );
    // Open-keyed `extraction` cannot be strict; asking would be a sure 400.
    assert_eq!(body["response_format"]["json_schema"]["strict"], false);
    for forbidden in [
        "chat_template_kwargs",
        "reasoning",
        "reasoning_budget",
        "reasoning_format",
        "reasoning_effort",
    ] {
        assert!(body.get(forbidden).is_none(), "{forbidden} sent to a cloud");
    }
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(!system.contains("additionalProperties"), "schema in prompt");

    // A schema that CAN be strict is sent strict.
    let provider = CloudProvider::new(settings.clone(), &access(&settings)).unwrap();
    let strict = provider.openai_request_body(
        "s",
        &json!({}),
        16,
        true,
        Some(&contract::schema_value(TARGET_DECISION_SCHEMA)),
        None,
    );
    assert_eq!(strict["response_format"]["json_schema"]["strict"], true);

    let traces = events.of("ai_trace");
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0]["provider"], "openai");
    assert_eq!(traces[0]["model"], "openai:gpt-test");
    assert_no_key(&events.dump());
    assert_no_key(&format!("{provider:?} {:?}", access(&settings)));
}

#[tokio::test]
async fn gemini_preset_strips_models_prefix_and_sends_its_effort() {
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("gemini", &base, "models/gemini-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    assert_eq!(service.model_key(), "gemini:gemini-test");
    extract(&service).await.unwrap();
    let body = &fake.work()[0].body;
    assert_eq!(body["model"], "gemini-test");
    assert_eq!(body["reasoning_effort"], "none");
    assert!(body.get("chat_template_kwargs").is_none());
}

#[tokio::test]
async fn invalid_json_gets_one_repair_retry_then_succeeds() {
    let fake = Fake::default();
    fake.script([Reply::chat("Sure! Here is the JSON: {oops")]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let events = Arc::new(Events::default());
    let service = service(&settings, &access(&settings), events.clone()).await;

    let response = extract(&service).await.unwrap();
    assert_eq!(response.extraction["location"], ["Zurich"]);
    let work = fake.work();
    assert_eq!(work.len(), 2, "exactly one repair attempt");
    let messages = work[1].body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 4);
    assert_eq!(messages[2]["role"], "assistant");
    assert_eq!(messages[2]["content"], "Sure! Here is the JSON: {oops");
    assert_eq!(messages[3]["role"], "user");
    let repair = messages[3]["content"].as_str().unwrap();
    assert!(repair.contains("could not be used"), "{repair}");
    assert!(repair.contains("OSINTResponse"), "{repair}");
    // Same schema both times.
    assert_eq!(
        work[0].body["response_format"],
        work[1].body["response_format"]
    );

    let traces = events.of("ai_trace");
    assert_eq!(traces.len(), 2);
    assert_eq!(traces[0]["attempt"], 1);
    assert!(traces[0]["validation_error"].is_string());
    assert_eq!(traces[1]["attempt"], 2);
    assert!(traces[1]["validation_error"].is_null());
}

#[tokio::test]
async fn still_invalid_after_the_repair_fails_cleanly() {
    let fake = Fake::default();
    fake.script([
        Reply::chat("not json"),
        Reply::chat(r#"{"reasoning": "x", "extraction": {"Bad Key": ["v"]}, "extra": 1}"#),
        Reply::chat(&good_reply()), // must never be asked for
    ]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;

    let error = extract(&service).await.unwrap_err();
    let AiError::Structured(structured) = &error else {
        panic!("expected a structured-response error, got {error:?}");
    };
    assert!(!structured.validation_error.is_empty());
    assert_eq!(fake.work().len(), 2, "one repair, no more");
    assert!(!error.is_provider_wide());
    assert_eq!(ai_event_error(&error).code, "ai_model_failed");
}

#[tokio::test]
async fn rate_limit_429_backs_off_and_retries() {
    let fake = Fake::default();
    fake.script([
        Reply::error(
            429,
            json!({"error": {"message": "Rate limit reached, slow down"}}),
        )
        .with_header("retry-after", "0"),
        Reply::error(503, json!({"error": {"message": "overloaded"}})),
    ]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    extract(&service).await.unwrap();
    assert_eq!(fake.work().len(), 3, "429, 503, then success");
}

#[tokio::test]
async fn persistent_429_is_rate_limited_not_provider_wide() {
    let fake = Fake::default();
    let pace = || {
        Reply::error(429, json!({"error": {"message": "Rate limit reached"}}))
            .with_header("retry-after", "0")
    };
    fake.script([pace(), pace(), pace()]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    let error = extract(&service).await.unwrap_err();
    assert!(
        matches!(error, AiError::Provider(ProviderError::RateLimited(_))),
        "{error:?}"
    );
    assert!(!error.is_provider_wide());
    assert_eq!(ai_event_error(&error).code, "ai_rate_limited");
    assert_eq!(fake.work().len(), 3, "max_attempts requests");
}

#[tokio::test]
async fn schema_400_steps_the_response_format_down_once() {
    let fake = Fake::default();
    fake.script([Reply::error(
        400,
        json!({"error": {"message": "Invalid parameter: response_format json_schema is not supported"}}),
    )]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    extract(&service).await.unwrap();
    extract(&service).await.unwrap();
    let work = fake.work();
    assert_eq!(work.len(), 3);
    assert_eq!(work[0].body["response_format"]["type"], "json_schema");
    // Not strict already, so the next step is plain JSON mode -- remembered.
    assert_eq!(work[1].body["response_format"]["type"], "json_object");
    assert_eq!(work[2].body["response_format"]["type"], "json_object");
}

fn seeded_db(sites: &[&str]) -> (Arc<Mutex<SiftDb>>, Vec<i64>) {
    let db = SiftDb::open(":memory:").unwrap();
    let mut ids = Vec::new();
    for site in sites {
        let mut row = SaveResult::new("golden_user", site);
        row.status = rusqlite::types::Value::Text("Claimed".into());
        row.site_url = rusqlite::types::Value::Text(format!("https://{site}.example/golden_user"));
        row.response_text = rusqlite::types::Value::Text("<html>page</html>".into());
        ids.push(db.save_result(&row).unwrap());
    }
    (Arc::new(Mutex::new(db)), ids)
}

struct FixedText;

impl ContentExtractor for FixedText {
    fn extract(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Result<String, String> {
        Ok(PAGE.to_owned())
    }
}

fn options(cloud: CloudAccess, dir: &std::path::Path) -> PipelineOptions {
    PipelineOptions {
        diagnostics: true,
        extractor: Arc::new(FixedText),
        preset_path: dir.join("llama-models.ini"),
        cloud,
    }
}

async fn run_pipeline(
    settings: &AiSettings,
    cloud: CloudAccess,
    sites: &[&str],
) -> (Arc<Events>, Arc<Mutex<SiftDb>>, sift_ai::PipelineOutcome) {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db(sites);
    let events = Arc::new(Events::default());
    let sink: Arc<dyn AiEventSink> = events.clone();
    let (mut scheduler, receiver) = pass_one_queue(Arc::clone(&sink));
    let store: Arc<dyn AiStore> = db.clone();
    let task = tokio::spawn(run_pass_one_pipeline(
        receiver,
        store,
        Some(settings.clone()),
        Arc::clone(&sink),
        options(cloud, dir.path()),
    ));
    for (id, site) in ids.iter().zip(sites) {
        scheduler.schedule(*id, Some((*site).into()));
    }
    scheduler.close();
    let outcome = task.await.unwrap();
    (events, db, outcome)
}

#[tokio::test]
async fn pipeline_records_provider_and_model_and_keeps_the_hash() {
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let (events, db, mut outcome) = run_pipeline(&settings, access(&settings), &["alpha"]).await;
    assert!(outcome.model_available);
    assert_eq!(outcome.counts.with_facts, 1);
    // No llama-server is started for a hosted provider.
    assert!(outcome.session.server.is_none());
    let finished = events.of("ai_job_finished");
    assert_eq!(finished[0]["model"], "openai:gpt-test");
    let stored = db
        .lock()
        .unwrap()
        .get_site_extractions("golden_user")
        .unwrap();
    assert_eq!(
        stored[0].ai_extraction_model.as_deref(),
        Some("openai:gpt-test")
    );
    assert_eq!(
        stored[0].ai_extraction_contract_hash.as_deref(),
        Some(contract::pass_one_contract_hash().as_str())
    );
    assert_no_key(&events.dump());
    outcome.session.close().await;
}

#[tokio::test]
async fn quota_exhausted_defers_this_job_and_every_later_one() {
    let fake = Fake::default();
    fake.script([Reply::error(
        429,
        json!({"error": {"message": "You exceeded your current quota", "type": "insufficient_quota",
                         "code": "insufficient_quota"}}),
    )]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let (events, db, mut outcome) =
        run_pipeline(&settings, access(&settings), &["alpha", "beta", "gamma"]).await;
    assert_eq!(outcome.counts.deferred, 3);
    assert_eq!(outcome.counts.failed, 0);
    let deferred = events.of("ai_job_deferred");
    assert_eq!(deferred.len(), 3);
    assert!(deferred.iter().all(|e| e["reason"] == "quota_exhausted"));
    // insufficient_quota is OpenAI's "no credit": the pause says to top up.
    assert!(deferred.iter().all(|e| e["cause"] == "no_credit"));
    assert_eq!(deferred[1]["site_name"], "beta");
    assert_eq!(fake.work().len(), 1, "nothing sent after the quota ran out");
    // Rows stay pending.
    let stored = db
        .lock()
        .unwrap()
        .get_site_extractions("golden_user")
        .unwrap();
    assert!(stored.iter().all(|r| r.ai_extraction.is_none()));
    outcome.session.close().await;
}

#[tokio::test]
async fn retry_delay_longer_than_the_cap_counts_as_quota() {
    let fake = Fake::default();
    fake.script([
        Reply::error(429, json!({"error": {"message": "Too many requests"}}))
            .with_header("retry-after", "3600"),
    ]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("groq", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    let error = extract(&service).await.unwrap_err();
    assert!(
        matches!(
            error,
            AiError::Provider(ProviderError::QuotaExhausted(
                _,
                sift_ai::provider::QuotaCause::LongWait
            ))
        ),
        "{error:?}"
    );
    assert!(error.is_provider_wide());
    assert_eq!(ai_event_error(&error).code, "ai_quota_exhausted");
}

#[tokio::test]
async fn anthropic_uses_a_forced_tool_call() {
    let fake = Fake::default();
    let base = format!("{}/anthropic/v1", serve(fake.clone()).await);
    let settings = cloud_settings("anthropic", &base, "claude-test");
    let events = Arc::new(Events::default());
    let service = service(&settings, &access(&settings), events.clone()).await;
    assert_eq!(service.model_key(), "anthropic:claude-test");
    let response = extract(&service).await.unwrap();
    assert_eq!(response.extraction["full_name"], ["Ada Example"]);

    let work = fake.work();
    assert_eq!(work.len(), 1);
    let request = &work[0];
    assert_eq!(request.path, "/anthropic/v1/messages");
    assert_eq!(request.x_api_key.as_deref(), Some(KEY));
    assert!(request.authorization.is_none());
    assert_eq!(request.anthropic_version.as_deref(), Some("2023-06-01"));
    let body = &request.body;
    assert_eq!(body["model"], "claude-test");
    assert!(
        body["system"]
            .as_str()
            .unwrap()
            .starts_with("Extract facts")
    );
    assert_eq!(body["messages"][0]["role"], "user");
    assert_eq!(body["tools"][0]["name"], "sherlock_response");
    assert_eq!(
        body["tools"][0]["input_schema"],
        contract::schema_value(OSINT_RESPONSE_SCHEMA)
    );
    assert_eq!(
        body["tool_choice"],
        json!({"type": "tool", "name": "sherlock_response"})
    );
    for forbidden in [
        "response_format",
        "chat_template_kwargs",
        "reasoning_effort",
    ] {
        assert!(
            body.get(forbidden).is_none(),
            "{forbidden} sent to Anthropic"
        );
    }
    assert_no_key(&events.dump());
}

#[tokio::test]
async fn anthropic_invalid_tool_input_is_repaired_once() {
    let fake = Fake::default();
    fake.script([Reply::anthropic_tool(json!({"extraction": "nope"}))]);
    let base = format!("{}/anthropic/v1", serve(fake.clone()).await);
    let settings = cloud_settings("anthropic", &base, "claude-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    extract(&service).await.unwrap();
    let work = fake.work();
    assert_eq!(work.len(), 2);
    let messages = work[1].body["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[1]["role"], "assistant");
    assert_eq!(messages[1]["content"], r#"{"extraction":"nope"}"#);
    assert_eq!(work[1].body["tool_choice"]["name"], "sherlock_response");
}

/// A key store that counts lookups, to prove consent is checked first.
#[derive(Default)]
struct CountingStore(AtomicUsize);

impl KeyStore for CountingStore {
    fn get(&self, _: &str) -> Result<Option<ApiKey>, SecretError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ApiKey::new(KEY))
    }
    fn set(&self, _: &str, _: &ApiKey) -> Result<(), SecretError> {
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<bool, SecretError> {
        Ok(false)
    }
}

#[tokio::test]
async fn no_consent_sends_nothing_and_says_why() {
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let store = Arc::new(CountingStore::default());

    for consent in [
        None,
        Some(CloudConsent::granted(
            "openai",
            "https://elsewhere.example/v1",
        )),
        Some(CloudConsent::granted("groq", &base)),
    ] {
        let access = CloudAccess {
            consent,
            keys: store.clone(),
            ..access(&settings)
        };
        let error =
            AiService::create_with_access(settings.clone(), Arc::new(NoEvents), true, &access)
                .await
                .err()
                .expect("refused");
        assert!(
            matches!(error, AiError::ConsentRequired { .. }),
            "{error:?}"
        );
        assert_eq!(ai_event_error(&error).code, "ai_consent_required");
    }
    // The plain constructor never has consent.
    let error = AiService::create(settings.clone(), Arc::new(NoEvents), false)
        .await
        .err()
        .expect("refused");
    assert!(matches!(error, AiError::ConsentRequired { .. }));
    assert!(
        fake.requests().is_empty(),
        "nothing may be sent without consent"
    );
    assert_eq!(
        store.0.load(Ordering::SeqCst),
        0,
        "key looked up before consent"
    );

    // Through the pipeline: ai_model failed with the consent code, jobs deferred.
    let no_consent = CloudAccess {
        consent: None,
        ..access(&settings)
    };
    let (events, _db, outcome) = run_pipeline(&settings, no_consent, &["alpha"]).await;
    assert!(!outcome.model_available);
    let models = events.of("ai_model");
    assert_eq!(models.last().unwrap()["state"], "failed");
    assert_eq!(
        models.last().unwrap()["error"]["code"],
        "ai_consent_required"
    );
    assert_eq!(
        events.of("ai_job_deferred")[0]["reason"],
        "model_unavailable"
    );
    assert!(fake.requests().is_empty());
}

#[tokio::test]
async fn missing_key_and_env_fallback() {
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let mut settings = cloud_settings("openrouter", &base, "gpt-test");
    let empty = CloudAccess {
        keys: Arc::new(MemoryKeyStore::new()),
        ..access(&settings)
    };
    let error = AiService::create_with_access(settings.clone(), Arc::new(NoEvents), false, &empty)
        .await
        .err()
        .expect("no key");
    assert_eq!(ai_event_error(&error).code, "ai_key_missing");
    assert!(error.to_string().contains("OPENROUTER_API_KEY"), "{error}");
    assert!(fake.requests().is_empty());

    // `api_key_env` names the variable; the store is empty.
    settings.api_key_env = Some("MY_ROUTER_KEY".into());
    let from_env = CloudAccess {
        env: Arc::new(|name| (name == "MY_ROUTER_KEY").then(|| KEY.to_owned())),
        ..empty.clone()
    };
    let service =
        AiService::create_with_access(settings.clone(), Arc::new(NoEvents), false, &from_env)
            .await
            .unwrap();
    extract(&service).await.unwrap();
    assert_eq!(
        fake.work()[0].authorization.as_deref(),
        Some(&*format!("Bearer {KEY}"))
    );
}

#[tokio::test]
async fn the_key_never_leaks_into_errors_events_or_traces() {
    let fake = Fake::default();
    // A provider that echoes the key back in its error text, then refuses it.
    fake.script([
        Reply::error(
            400,
            json!({"error": {"message": format!("Unknown field 'foo' for key {KEY}")}}),
        ),
        Reply::error(
            401,
            json!({"error": {"message": format!("Incorrect API key {KEY}")}}),
        ),
    ]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let events = Arc::new(Events::default());
    let service = service(&settings, &access(&settings), events.clone()).await;

    let first = extract(&service).await.unwrap_err();
    let second = extract(&service).await.unwrap_err();
    assert!(
        matches!(second, AiError::Provider(ProviderError::KeyRejected(_))),
        "{second:?}"
    );
    assert_eq!(ai_event_error(&second).code, "ai_key_rejected");
    for error in [&first, &second] {
        let wire = serde_json::to_string(&ai_event_error(error)).unwrap();
        assert_no_key(&format!("{error} {error:?} {wire}"));
    }
    assert!(first.to_string().contains("[redacted]"), "{first}");

    // And through a whole pipeline run with diagnostics on.
    let (pipeline_events, _db, mut outcome) =
        run_pipeline(&settings, access(&settings), &["alpha", "beta"]).await;
    assert_eq!(outcome.counts.with_facts, 2);
    assert_no_key(&pipeline_events.dump());
    assert_no_key(&events.dump());
    outcome.session.close().await;
}

#[tokio::test]
async fn anchored_pass_two_on_a_hosted_model_is_still_refused() {
    use sift_core::investigation_context::{AnchorTrust, IdentityAnchor, InvestigationContext};
    let fake = Fake::default();
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openai", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    let context = InvestigationContext {
        anchors: vec![IdentityAnchor {
            field: "full_name".into(),
            value: "Ada Example".into(),
            trust: AnchorTrust::Verified,
            source: None,
        }],
    };
    let error = service
        .synthesize(
            "golden_user",
            &context,
            &sift_ai::synthesis::SynthesisEvidence::default(),
            &sift_ai::synthesis::UserDecisions::default(),
            "h",
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AiError::NotPorted(_)), "{error:?}");
    assert!(fake.work().is_empty());
}

/// A provider for the settings screen's reads: the key from memory, one
/// attempt, no environment.
fn picker_provider(settings: &AiSettings) -> CloudProvider {
    let mut access = access(settings);
    access.consent = None;
    access.policy.max_attempts = 1;
    CloudProvider::new(settings.clone(), &access).unwrap()
}

#[tokio::test]
async fn model_listings_carry_price_and_free_and_send_the_key_only_as_a_header() {
    let fake = Fake::default();
    let base = format!("{}/openrouter/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openrouter", &base, "unset");
    let listings = picker_provider(&settings)
        .list_model_listings()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listings.len(), 2);
    assert!(listings[0].free);
    assert_eq!(listings[0].structured_output, Some(true));
    assert_eq!(listings[0].context_length, Some(65536));
    assert!(!listings[1].free);
    assert_eq!(listings[1].prompt_price_per_million, Some(0.15));
    assert_eq!(listings[1].completion_price_per_million, Some(0.6));
    assert_eq!(listings[1].structured_output, Some(false));
    let requests = fake.requests();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );
    assert_no_key(&format!("{listings:?}"));

    // A provider whose listing states no price: nothing is claimed free.
    let base = format!("{}/v1", serve(Fake::default()).await);
    let listings = picker_provider(&cloud_settings("openai", &base, "unset"))
        .list_model_listings()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(listings[1].id, "gemini-test");
    assert!(
        listings
            .iter()
            .all(|l| !l.free && l.prompt_price_per_million.is_none())
    );
}

#[tokio::test]
async fn listing_errors_never_carry_the_key() {
    let fake = Fake::default();
    fake.script([Reply::error(
        401,
        json!({"error": {"message": format!("invalid key {KEY}")}}),
    )]);
    let base = format!("{}/openrouter/v1", serve(fake.clone()).await);
    let error = picker_provider(&cloud_settings("openrouter", &base, "unset"))
        .list_model_listings()
        .await
        .unwrap_err();
    assert!(matches!(error, ProviderError::KeyRejected(_)), "{error:?}");
    assert_no_key(&format!("{error} {error:?}"));

    fake.script([Reply::error(
        500,
        json!({"error": {"message": format!("boom {KEY}")}}),
    )]);
    let error = picker_provider(&cloud_settings("openrouter", &base, "unset"))
        .list_model_listings()
        .await
        .unwrap_err();
    assert_no_key(&format!("{error} {error:?}"));
}

#[tokio::test]
async fn free_daily_requests_are_read_from_the_key_route() {
    let fake = Fake::default();
    let base = format!("{}/openrouter/v1", serve(fake.clone()).await);
    let provider = picker_provider(&cloud_settings("openrouter", &base, "x:free"));
    let counts = provider.free_daily_requests().await.unwrap().unwrap();
    assert_eq!((counts.used, counts.limit, counts.remaining), (13, 50, 37));
    assert_eq!(counts.is_free_tier, Some(true));
    let requests = fake.requests();
    assert_eq!(requests[0].path, "/openrouter/v1/key");
    assert_eq!(
        requests[0].authorization.as_deref(),
        Some(format!("Bearer {KEY}").as_str())
    );

    // An answer without the allowance is "cannot say", not an error.
    fake.script([Reply::error(200, json!({"data": {"usage": 1}}))]);
    assert_eq!(provider.free_daily_requests().await.unwrap(), None);
    // A refusal is an error the caller turns into "unknown"; no key in it.
    fake.script([Reply::error(
        403,
        json!({"error": {"message": format!("nope {KEY}")}}),
    )]);
    let error = provider.free_daily_requests().await.unwrap_err();
    assert_no_key(&format!("{error} {error:?}"));
}

#[tokio::test]
async fn a_402_is_a_spent_allowance_that_needs_credit() {
    let fake = Fake::default();
    fake.script([Reply::error(
        402,
        json!({"error": {"message": "Insufficient credits"}}),
    )]);
    let base = format!("{}/v1", serve(fake.clone()).await);
    let settings = cloud_settings("openrouter", &base, "gpt-test");
    let service = service(&settings, &access(&settings), Arc::default()).await;
    let error = extract(&service).await.unwrap_err();
    assert!(
        matches!(
            error,
            AiError::Provider(ProviderError::QuotaExhausted(
                _,
                sift_ai::provider::QuotaCause::NoCredit
            ))
        ),
        "{error:?}"
    );
    assert_eq!(ai_event_error(&error).code, "ai_quota_exhausted");
}
