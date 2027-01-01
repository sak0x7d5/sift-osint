//! Against a FAKE llama-server (axum on a loopback port) returning canned
//! `/health`, `/props`, `/v1/models` and `/v1/chat/completions`. Nothing
//! here needs a model, a binary, or the network.

use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{Value, json};
use sift_ai::contract::{self, NATIVE_REASONING_SCHEMA, OSINT_RESPONSE_SCHEMA};
use sift_ai::events::{AiEvent, AiEventSink, ModelState};
use sift_ai::pipeline::{
    AiStore, BuildProfileRequest, ContentExtractor, PipelineOptions, ProfileTarget, build_profile,
    pass_one_queue, run_pass_one_pipeline,
};
use sift_ai::provider::{LlamaCppProvider, ProviderError};
use sift_ai::service::AiService;
use sift_core::investigation_context::{AnchorTrust, IdentityAnchor, InvestigationContext};
use sift_store::config::AiSettings;
use sift_store::corrections::AccountState;
use sift_store::db::{SaveResult, SiftDb};

/// How the fake behaves.
#[derive(Clone)]
struct Fake {
    router: bool,
    /// The probe gets `reasoning_content` back: a model that cannot stop.
    always_thinks: bool,
    /// What a Pass 1 request answers with (the `content` string).
    pass_one_reply: String,
    /// What a Pass 2 request answers with.
    pass_two_reply: String,
    bodies: Arc<Mutex<Vec<Value>>>,
}

impl Fake {
    fn new() -> Self {
        Self {
            router: false,
            always_thinks: false,
            pass_one_reply: json!({
                "reasoning": "include Ada Example as full_name; include Zurich as location",
                "extraction": {"full_name": ["Ada Example"], "location": ["Zurich"]},
            })
            .to_string(),
            pass_two_reply: json!({"identity_status": "strong_match"}).to_string(),
            bodies: Arc::default(),
        }
    }

    fn bodies(&self) -> Vec<Value> {
        self.bodies.lock().unwrap().clone()
    }

    /// The chat bodies that were not the reasoning probe.
    fn work_bodies(&self) -> Vec<Value> {
        self.bodies()
            .into_iter()
            .filter(|b| b["max_tokens"] != 16)
            .collect()
    }
}

async fn props(State(fake): State<Fake>) -> Json<Value> {
    Json(if fake.router {
        json!({"role": "router", "model_path": "none"})
    } else {
        json!({
            "model_path": "C:\\models\\Qwen3-8B-Q4_K_M.gguf",
            "default_generation_settings": {"n_ctx": 8192},
        })
    })
}

async fn models() -> Json<Value> {
    Json(json!({"data": [
        {"id": "Qwen3-8B-GGUF", "status": {"value": "loaded",
            "args": ["llama-server", "-m", "D:/m/Qwen3-8B-GGUF/Qwen3-8B-Q4_K_M.gguf"]}},
        {"id": "gemma-3-4b-it-GGUF", "status": {"value": "unloaded"}},
        {"not": "a model"},
    ]}))
}

async fn chat(State(fake): State<Fake>, Json(body): Json<Value>) -> Json<Value> {
    fake.bodies.lock().unwrap().push(body.clone());
    let probe = body["max_tokens"] == 16;
    let pass_two = body["response_format"]["json_schema"]["schema"]["title"] == "TargetDecision";
    let (content, reasoning) = if probe {
        (
            "ok".to_owned(),
            if fake.always_thinks { "hmm, ok" } else { "" },
        )
    } else if pass_two {
        (fake.pass_two_reply.clone(), "")
    } else {
        // Thinking returned beside the answer must never reach validation.
        (
            fake.pass_one_reply.clone(),
            "<think>this is not JSON {</think>",
        )
    };
    Json(json!({
        "choices": [{"message": {"content": content, "reasoning_content": reasoning}}],
        "usage": {"prompt_tokens": 100, "completion_tokens": 20},
        "timings": {"predicted_ms": 400.0, "prompt_ms": 50.0, "predicted_per_second": 50.0},
    }))
}

async fn serve(fake: Fake) -> String {
    let app = Router::new()
        .route("/health", get(|| async { "ok" }))
        .route("/props", get(props))
        .route("/v1/models", get(models))
        .route("/v1/chat/completions", post(chat))
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{address}")
}

fn settings(base_url: &str, model: &str) -> AiSettings {
    let mut settings = AiSettings::new(base_url, model).unwrap();
    // Never fall back to a real llama-server on PATH.
    settings.server_binary = Some("Z:/no/such/llama-server.exe".into());
    settings
}

#[derive(Default)]
struct Events(Mutex<Vec<AiEvent>>);

impl AiEventSink for Events {
    fn emit(&self, event: AiEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Events {
    fn types(&self) -> Vec<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|e| {
                serde_json::to_value(e).unwrap()["type"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }
    fn all(&self) -> Vec<Value> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .map(|e| serde_json::to_value(e).unwrap())
            .collect()
    }
}

struct FixedText(&'static str);

impl ContentExtractor for FixedText {
    fn extract(&self, _: &str, _: &str, _: &str, _: Option<&str>) -> Result<String, String> {
        Ok(self.0.to_owned())
    }
}

fn options(extractor: Arc<dyn ContentExtractor>, dir: &std::path::Path) -> PipelineOptions {
    PipelineOptions {
        diagnostics: true,
        extractor,
        preset_path: dir.join("llama-models.ini"),
        cloud: sift_ai::CloudAccess::default(),
    }
}

// The owner is named in the metadata, so the sanitiser treats the body as a
// feed: every fact must also appear before "## Main content".
const PAGE: &str = "- Title: Ada Example (@golden_user)\n- Description: Ada Example, Zurich\n## Main content\nhello";

#[tokio::test]
async fn single_model_server_is_adopted_and_request_is_exact() {
    let fake = Fake::new();
    let url = serve(fake.clone()).await;
    // A stale configured name with one model on offer: adopted, not refused.
    let provider =
        LlamaCppProvider::new(settings(&url, "stale-name"), Some(String::new())).unwrap();
    let models = provider.server_models().await.unwrap();
    assert!(!models.router);
    let info = provider.ensure_model_loaded().await.unwrap();
    assert_eq!(info.key, "Qwen3-8B-Q4_K_M.gguf");
    assert_eq!(info.quantization.as_deref(), Some("Q4_K_M"));
    assert_eq!(info.max_context_length, Some(8192));
    assert!(!info.requires_native_reasoning());

    let service = AiService::create(
        settings(&url, "stale-name"),
        Arc::new(sift_ai::events::NoEvents),
        false,
    )
    .await
    .unwrap();
    let response = service
        .extract_profile("golden_user", "Alpha", Some(1), PAGE, &["full_name".into()])
        .await
        .unwrap();
    assert_eq!(response.extraction["full_name"], ["Ada Example"]);
    assert_eq!(response.extraction["location"], ["Zurich"]);

    let body = fake.work_bodies().pop().unwrap();
    assert_eq!(body["model"], "Qwen3-8B-Q4_K_M.gguf");
    assert_eq!(
        body["chat_template_kwargs"],
        json!({"enable_thinking": false})
    );
    assert_eq!(body["max_tokens"], 1024);
    assert_eq!(body["stream"], false);
    assert_eq!(body["response_format"]["type"], "json_schema");
    assert_eq!(body["response_format"]["json_schema"]["strict"], true);
    assert_eq!(
        body["response_format"]["json_schema"]["schema"],
        contract::schema_value(OSINT_RESPONSE_SCHEMA)
    );
    for forbidden in ["reasoning", "reasoning_budget", "reasoning_format"] {
        assert!(
            body.get(forbidden).is_none(),
            "{forbidden} must never be sent"
        );
    }
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with("Extract facts about one website profile's owner."));
    assert!(
        !system.contains("additionalProperties"),
        "schema pasted into the prompt"
    );
    let user: Value =
        serde_json::from_str(body["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(user["searched_username_do_not_extract"], "golden_user");
}

#[tokio::test]
async fn router_mode_lists_the_catalogue_and_names_the_model() {
    let fake = Fake {
        router: true,
        ..Fake::new()
    };
    let url = serve(fake.clone()).await;
    let provider =
        LlamaCppProvider::new(settings(&url, "gemma-3-4b-it-GGUF"), Some(String::new())).unwrap();
    let listing = provider.server_models().await.unwrap();
    assert!(listing.router);
    let keys: Vec<_> = listing.models.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(keys, ["Qwen3-8B-GGUF", "gemma-3-4b-it-GGUF"]);
    assert_eq!(listing.models[0].quantization.as_deref(), Some("Q4_K_M"));
    assert!(listing.models[0].loaded && !listing.models[1].loaded);

    let info = provider.ensure_model_loaded().await.unwrap();
    assert_eq!(info.key, "gemma-3-4b-it-GGUF");
    // Naming the model on the request is what loads it on demand.
    assert_eq!(fake.bodies()[0]["model"], "gemma-3-4b-it-GGUF");

    // Several on offer and the configured one is not there: refused, listed.
    let provider = LlamaCppProvider::new(settings(&url, "missing"), Some(String::new())).unwrap();
    match provider.ensure_model_loaded().await {
        Err(ProviderError::ModelNotFound(message)) => {
            assert_eq!(
                message,
                "llama-server is not serving 'missing'. Available: Qwen3-8B-GGUF, gemma-3-4b-it-GGUF"
            );
        }
        other => panic!("expected ModelNotFound, got {other:?}"),
    }
}

#[tokio::test]
async fn always_thinking_model_gets_the_variant_pair_and_a_wider_budget() {
    let fake = Fake {
        always_thinks: true,
        // Emits `reasoning` from habit: allowed on the variant.
        pass_one_reply: json!({
            "reasoning": "habit",
            "extraction": {"full_name": ["Ada Example"]},
        })
        .to_string(),
        ..Fake::new()
    };
    let url = serve(fake.clone()).await;
    let events = Arc::new(Events::default());
    let service = AiService::create(settings(&url, "x"), events.clone(), true)
        .await
        .unwrap();
    assert!(service.uses_native_reasoning());
    assert_eq!(service.pass_one_max_tokens(), 1024 + 2048);
    let response = service
        .extract_profile("golden_user", "Alpha", Some(1), PAGE, &[])
        .await
        .unwrap();
    assert_eq!(response.extraction["full_name"], ["Ada Example"]);
    assert_eq!(response.stored_reasoning(), Some("habit"));

    let body = fake.work_bodies().pop().unwrap();
    assert_eq!(body["max_tokens"], 3072);
    assert_eq!(
        body["response_format"]["json_schema"]["schema"],
        contract::schema_value(NATIVE_REASONING_SCHEMA)
    );
    assert!(body.get("chat_template_kwargs").is_none());
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.starts_with(contract::pass_one_native_reasoning_prompt().trim_end()));
    // The hash is still the canonical pair's.
    assert_eq!(
        service.pass_one_contract_hash(),
        contract::pass_one_contract_hash()
    );

    let trace = events
        .all()
        .into_iter()
        .find(|e| e["type"] == "ai_trace")
        .unwrap();
    assert_eq!(trace["native_reasoning_expected"], true);
    assert_eq!(trace["structured_reasoning"], "habit");
    assert_eq!(trace["stats"]["generation_ms"], 400.0);
}

#[tokio::test]
async fn reasoning_content_never_reaches_validation_and_bad_json_fails_cleanly() {
    let fake = Fake {
        pass_one_reply: "not json at all".into(),
        ..Fake::new()
    };
    let url = serve(fake.clone()).await;
    let events = Arc::new(Events::default());
    let service = AiService::create(settings(&url, "x"), events.clone(), true)
        .await
        .unwrap();
    let error = service
        .extract_profile("golden_user", "Alpha", Some(1), PAGE, &[])
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("validation=json_invalid"),
        "{error}"
    );
    let trace = events
        .all()
        .into_iter()
        .find(|e| e["type"] == "ai_trace")
        .unwrap();
    assert_eq!(trace["validation_error"], "json_invalid");
    assert_eq!(trace["final_text"], "not json at all");
    assert_eq!(
        trace["native_reasoning"],
        "<think>this is not JSON {</think>"
    );
}

fn seeded_db(rows: &[(&str, &str)]) -> (Arc<Mutex<SiftDb>>, Vec<i64>) {
    let db = SiftDb::open(":memory:").unwrap();
    let mut ids = Vec::new();
    for (site, page) in rows {
        let mut row = SaveResult::new("golden_user", site);
        row.status = rusqlite::types::Value::Text("Claimed".into());
        row.site_url = rusqlite::types::Value::Text(format!("https://{site}.example/golden_user"));
        row.response_text = rusqlite::types::Value::Text((*page).into());
        ids.push(db.save_result(&row).unwrap());
    }
    (Arc::new(Mutex::new(db)), ids)
}

#[tokio::test]
async fn pipeline_runs_pass_one_in_order_and_stores_the_extraction() {
    let fake = Fake::new();
    let url = serve(fake.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db(&[("alpha", "<html>page</html>"), ("beta", "   ")]);
    let events = Arc::new(Events::default());
    let sink: Arc<dyn AiEventSink> = events.clone();
    let (mut scheduler, receiver) = pass_one_queue(Arc::clone(&sink));
    let store: Arc<dyn AiStore> = db.clone();
    let task = tokio::spawn(run_pass_one_pipeline(
        receiver,
        store,
        Some(settings(&url, "x")),
        Arc::clone(&sink),
        options(Arc::new(FixedText(PAGE)), dir.path()),
    ));
    scheduler.schedule(ids[0], Some("alpha".into()));
    scheduler.schedule(ids[1], Some("beta".into())); // blank page: skipped
    scheduler.close();
    let mut outcome = task.await.unwrap();
    assert!(outcome.model_available);
    assert_eq!(outcome.counts.with_facts, 1);
    assert_eq!(outcome.counts.skipped, 1);

    let types: Vec<String> = events
        .types()
        .into_iter()
        .filter(|t| t != "ai_trace")
        .collect();
    assert_eq!(
        types,
        [
            "ai_job_scheduled",
            "ai_job_scheduled",
            "ai_scheduling_closed",
            "ai_model",
            "ai_model",
            "ai_job_started",
            "ai_job_finished",
            "ai_job_finished",
            "ai_pass_finished",
        ]
    );
    let all = events.all();
    let finished: Vec<&Value> = all
        .iter()
        .filter(|e| e["type"] == "ai_job_finished")
        .collect();
    assert_eq!(finished[0]["outcome"], "with_facts");
    assert_eq!(finished[0]["fact_count"], 2);
    assert_eq!(finished[0]["model"], "x");
    assert_eq!(finished[1]["outcome"], "skipped");
    assert_eq!(finished[1]["site_name"], "beta");

    let stored = db
        .lock()
        .unwrap()
        .get_site_extractions("golden_user")
        .unwrap();
    let alpha = stored.iter().find(|r| r.site_name == "alpha").unwrap();
    assert_eq!(
        alpha.ai_extraction.as_deref(),
        Some(r#"{"full_name": ["Ada Example"], "location": ["Zurich"]}"#)
    );
    assert_eq!(
        alpha.ai_extraction_contract_hash.as_deref(),
        Some(contract::pass_one_contract_hash().as_str())
    );
    assert_eq!(alpha.ai_extraction_model.as_deref(), Some("x"));

    // Pass 2 after the pass: unanchored is the deterministic merge.
    let service = outcome.session.service.as_ref().unwrap();
    let run = sift_ai::run_synthesis(
        db.as_ref(),
        service,
        &ProfileTarget::Username("golden_user".into()),
        &InvestigationContext::default(),
        false,
        &sink,
    )
    .await
    .unwrap();
    assert!(!run.cache_hit);
    assert_eq!(run.profile.mode, "aggregate");
    assert_eq!(
        run.profile.strong_profile["full_name"],
        json!(["Ada Example"])
    );
    assert_eq!(run.profile.provenance[0].source_site_ids, [ids[0]]);
    let again = sift_ai::run_synthesis(
        db.as_ref(),
        service,
        &ProfileTarget::Username("golden_user".into()),
        &InvestigationContext::default(),
        false,
        &sink,
    )
    .await
    .unwrap();
    assert!(
        again.cache_hit,
        "an unchanged input hash answers from the cache"
    );
    assert_eq!(again.profile, run.profile);
    outcome.session.close().await;
}

#[tokio::test]
async fn model_failure_defers_every_job_and_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db(&[("alpha", "<html>page</html>")]);
    let events = Arc::new(Events::default());
    let sink: Arc<dyn AiEventSink> = events.clone();
    let (mut scheduler, receiver) = pass_one_queue(Arc::clone(&sink));
    scheduler.schedule(ids[0], None);
    scheduler.close();
    // Port 9 (discard) on loopback: nothing answers.
    let outcome = run_pass_one_pipeline(
        receiver,
        db.clone(),
        Some(settings("http://127.0.0.1:9", "x")),
        Arc::clone(&sink),
        options(Arc::new(FixedText(PAGE)), dir.path()),
    )
    .await;
    assert!(!outcome.model_available);
    assert_eq!(outcome.counts.deferred, 1);
    let all = events.all();
    let states: Vec<&str> = all
        .iter()
        .filter(|e| e["type"] == "ai_model")
        .map(|e| e["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["starting", "server_failed", "failed"]);
    let server_failed = all.iter().find(|e| e["state"] == "server_failed").unwrap();
    assert_eq!(server_failed["error"]["code"], "ai_server_not_found");
    let failed = all.iter().find(|e| e["state"] == "failed").unwrap();
    assert_eq!(failed["error"]["code"], "ai_endpoint_unreachable");
    let deferred = all.iter().find(|e| e["type"] == "ai_job_deferred").unwrap();
    assert_eq!(
        deferred["site_name"], "alpha",
        "name looked up from the row"
    );
    assert_eq!(deferred["reason"], "model_unavailable");
    let last = all.last().unwrap();
    assert_eq!(last["type"], "ai_pass_finished");
    assert_eq!(last["model_available"], false);
    // The row is still pending.
    let pending = db
        .lock()
        .unwrap()
        .get_pending_ai_extraction_ids("golden_user", &contract::pass_one_contract_hash())
        .unwrap();
    assert_eq!(pending, ids);
    let _ = ModelState::Failed;
}

#[tokio::test]
async fn anchored_build_profile_extracts_pending_then_decides_per_site() {
    let fake = Fake::new();
    let url = serve(fake.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let (db, ids) = seeded_db(&[("alpha", "<html>a</html>")]);
    let events = Arc::new(Events::default());
    let context = InvestigationContext {
        anchors: vec![
            IdentityAnchor::new(
                "location",
                "Zurich",
                AnchorTrust::Strong,
                Some("command_line".into()),
            )
            .unwrap(),
        ],
    };
    let run = build_profile(
        db.clone(),
        Some(settings(&url, "x")),
        BuildProfileRequest {
            target: ProfileTarget::Username("golden_user".into()),
            context,
            rebuild: false,
            analyse_pending: true,
        },
        events.clone(),
        options(Arc::new(FixedText(PAGE)), dir.path()),
    )
    .await
    .unwrap();
    assert_eq!(run.profile.mode, "anchored");
    assert_eq!(run.profile.resolution_status, "resolved");
    assert_eq!(run.profile.source_decisions[0].site_id, ids[0]);
    assert_eq!(run.profile.source_decisions[0].disposition, "included");
    assert_eq!(run.profile.strong_profile["location"], json!(["Zurich"]));
    let types: Vec<String> = events
        .types()
        .into_iter()
        .filter(|t| t != "ai_trace")
        .collect();
    assert_eq!(
        types,
        [
            "ai_model",
            "ai_model",
            "ai_job_scheduled",
            "ai_scheduling_closed",
            "ai_job_started",
            "ai_job_finished",
            "ai_pass_finished",
            "synthesis_started",
            "synthesis_decision",
            "synthesis_finished",
        ]
    );
    // What was read and what was decided are told as they happen.
    let all = events.all();
    let told = |kind: &str| all.iter().find(|e| e["type"] == kind).unwrap().clone();
    assert_eq!(
        told("ai_job_finished")["facts"],
        json!({"full_name": ["Ada Example"], "location": ["Zurich"]})
    );
    assert_eq!(told("ai_job_finished")["username"], "golden_user");
    assert_eq!(
        told("synthesis_decision"),
        json!({"type": "synthesis_decision", "site_id": ids[0], "site_name": "alpha",
               "identity_status": "strong_match"})
    );
    // Pass 2 asked the model, with no enable_thinking switch and the
    // TargetDecision schema.
    let pass_two = fake
        .work_bodies()
        .into_iter()
        .find(|b| b["response_format"]["json_schema"]["schema"]["title"] == "TargetDecision")
        .unwrap();
    assert!(pass_two.get("chat_template_kwargs").is_none());
    assert_eq!(pass_two["max_tokens"], 2048);
    let user: Value =
        serde_json::from_str(pass_two["messages"][1]["content"].as_str().unwrap()).unwrap();
    assert_eq!(user["anchors"], json!({"location": ["Zurich"]}));
    // Stored, and the stored text is a valid schema-8 profile.
    let cache = db
        .lock()
        .unwrap()
        .get_profile_summary_cache("golden_user")
        .unwrap()
        .unwrap();
    assert_eq!(
        cache.input_hash.as_deref(),
        Some(run.profile.input_hash.as_str())
    );
    let stored =
        sift_ai::ProfileSynthesis::from_stored_json(cache.profile_summary.as_deref().unwrap());
    assert_eq!(stored.as_ref(), Some(&run.profile));
}

#[tokio::test]
async fn unanchored_build_without_a_model_merges_what_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    let (db, _) = seeded_db(&[("alpha", "<html>a</html>")]);
    let events = Arc::new(Events::default());
    let run = build_profile(
        db.clone(),
        Some(settings("http://127.0.0.1:9", "x")),
        BuildProfileRequest {
            target: ProfileTarget::Username("golden_user".into()),
            context: InvestigationContext::default(),
            rebuild: true,
            analyse_pending: false,
        },
        events.clone(),
        options(Arc::new(FixedText(PAGE)), dir.path()),
    )
    .await
    .unwrap();
    assert_eq!(run.profile.resolution_status, "no_evidence");
    assert_eq!(
        run.profile.completeness, "partial",
        "the unread page is counted"
    );
    assert_eq!(events.types(), ["synthesis_started", "synthesis_finished"]);
}

/// `synthesize_person_profile`: the pages of every linked username, tagged
/// with it; its own cache; and a link change is a different profile.
#[tokio::test]
async fn a_person_is_built_across_their_usernames_and_cached_apart() {
    let dir = tempfile::tempdir().unwrap();
    let hash = contract::pass_one_contract_hash();
    let db = SiftDb::open(":memory:").unwrap();
    for (username, site, facts) in [
        ("alice", "GitHub", r#"{"full_name": ["Alice Smith"]}"#),
        ("alice_dev", "GitLab", r#"{"roles": ["Engineer"]}"#),
    ] {
        let mut row = SaveResult::new(username, site);
        row.status = "Claimed".to_owned().into();
        row.response_text = "<html>x</html>".to_owned().into();
        row.ai_extraction = facts.to_owned().into();
        row.ai_extraction_contract_hash = hash.clone().into();
        db.save_result(&row).unwrap();
    }
    db.create_person("Alice Smith", &["alice".into(), "alice_dev".into()])
        .unwrap();
    let db = Arc::new(Mutex::new(db));
    let build = async |person: &str| {
        build_profile(
            db.clone(),
            None,
            BuildProfileRequest {
                target: ProfileTarget::Person(person.into()),
                context: InvestigationContext::default(),
                rebuild: false,
                analyse_pending: true,
            },
            Arc::new(Events::default()),
            options(Arc::new(FixedText(PAGE)), dir.path()),
        )
        .await
    };

    let first = build("Alice Smith").await.unwrap();
    assert!(!first.cache_hit);
    let profile = &first.profile;
    assert_eq!(profile.username, "Alice Smith");
    assert_eq!(profile.person.as_deref(), Some("Alice Smith"));
    assert_eq!(
        profile.usernames.as_deref(),
        Some(&["alice".to_owned(), "alice_dev".to_owned()][..])
    );
    assert_eq!(
        Value::Object(profile.strong_profile.clone()),
        json!({"full_name": ["Alice Smith"], "roles": ["Engineer"]})
    );
    let owners: Vec<_> = profile
        .source_decisions
        .iter()
        .map(|d| d.username.as_deref().unwrap())
        .collect();
    assert_eq!(owners, ["alice", "alice_dev"]);
    // What `sift_osint.synthesis_pipeline.synthesize_person_profile` stores
    // for the same rows, so either program reads the other's as current.
    assert_eq!(
        profile.input_hash,
        "ee2142328b0091c8a45d76417d31436cb5928d9a5ab74c7bf237642d072d06fc"
    );

    assert!(build("Alice Smith").await.unwrap().cache_hit);
    {
        let db = db.lock().unwrap();
        let own = db.get_profile_summary_cache("alice").unwrap().unwrap();
        assert_eq!(own.profile_summary, None, "the usernames keep their own");
        assert!(db.unlink_username("Alice Smith", "alice_dev").unwrap());
    }
    let third = build("Alice Smith").await.unwrap();
    assert!(!third.cache_hit);
    assert_eq!(
        Value::Object(third.profile.strong_profile),
        json!({"full_name": ["Alice Smith"]})
    );

    let error = build("Nobody").await.unwrap_err();
    assert_eq!(error.event_error().code, "not_found");
}

/// What the user corrected steers an anchored build: an account that is not
/// theirs is never sent, one that is theirs is known before the first
/// question, a removed fact is not shown, and the stored profile keeps the
/// automatic decision for the day the correction is undone.
#[tokio::test]
async fn an_anchored_build_works_from_the_corrections() {
    let fake = Fake::new();
    let url = serve(fake.clone()).await;
    let dir = tempfile::tempdir().unwrap();
    let hash = contract::pass_one_contract_hash();
    let db = SiftDb::open(":memory:").unwrap();
    for (site, facts) in [
        ("alpha", r#"{"bio": ["Chess"], "location": ["Oslo"]}"#),
        ("beta", r#"{"bio": ["Golf"]}"#),
        ("gamma", r#"{"employer": ["Lanternworks"]}"#),
    ] {
        let mut row = SaveResult::new("golden_user", site);
        row.status = "Claimed".to_owned().into();
        row.response_text = "<html>x</html>".to_owned().into();
        row.ai_extraction = facts.to_owned().into();
        row.ai_extraction_contract_hash = hash.clone().into();
        db.save_result(&row).unwrap();
    }
    let db = Arc::new(Mutex::new(db));
    let build = async || {
        build_profile(
            db.clone(),
            Some(settings(&url, "x")),
            BuildProfileRequest {
                target: ProfileTarget::Username("golden_user".into()),
                context: InvestigationContext {
                    anchors: vec![
                        IdentityAnchor::new("location", "Oslo", AnchorTrust::Strong, None).unwrap(),
                    ],
                },
                rebuild: false,
                analyse_pending: false,
            },
            Arc::new(Events::default()),
            options(Arc::new(FixedText(PAGE)), dir.path()),
        )
        .await
        .unwrap()
    };
    let asked = || -> Vec<Value> {
        fake.work_bodies()
            .iter()
            .map(|b| serde_json::from_str(b["messages"][1]["content"].as_str().unwrap()).unwrap())
            .collect()
    };

    let automatic = build().await;
    assert_eq!(asked().len(), 3);
    assert!(build().await.cache_hit);

    let one = ["golden_user".to_owned()];
    {
        let db = db.lock().unwrap();
        db.set_account_state("golden_user", "beta", Some(AccountState::NotThem))
            .unwrap();
        db.set_account_state("golden_user", "gamma", Some(AccountState::Theirs))
            .unwrap();
        db.remove_fact(&one, "location", " oslo ").unwrap();
    }
    let corrected = build().await;
    assert!(!corrected.cache_hit, "corrections are part of the question");
    let asked_again = asked()[3..].to_vec();
    assert_eq!(asked_again.len(), 1);
    assert_eq!(
        asked_again[0]["current_site"],
        json!({"site_name": "alpha", "extraction": {"bio": ["Chess"]}})
    );
    assert_eq!(
        asked_again[0]["strong_profile"],
        json!({"employer": ["Lanternworks"]})
    );
    // Stored: every automatic decision, and every fact, as before.
    assert_eq!(
        corrected.profile.source_decisions,
        automatic.profile.source_decisions
    );
    assert_eq!(
        corrected.profile.strong_profile,
        automatic.profile.strong_profile
    );
    assert!(build().await.cache_hit);

    {
        let db = db.lock().unwrap();
        for site in ["beta", "gamma"] {
            db.set_account_state("golden_user", site, None).unwrap();
        }
        db.restore_fact(&one, "location", "Oslo").unwrap();
    }
    let undone = build().await;
    assert_eq!(undone.profile, automatic.profile);
}
