//! THE GATE: both cache hashes, byte-equal to the Python goldens in
//! `tests/golden/` (written by `devel/rs_port/make_golden.py`). If one of
//! these fails, every cached extraction or profile on disk would be treated
//! as stale -- do not "fix" the golden.

use std::path::PathBuf;

use serde_json::Value;
use sift_ai::contract::{
    self, NATIVE_REASONING_SCHEMA, OSINT_RESPONSE_SCHEMA, pass_one_contract_bytes,
    synthesis_prompt_fingerprints,
};
use sift_ai::provider::LlamaCppProvider;
use sift_ai::synthesis::{SynthesisEvidence, compute_synthesis_input_hash, synthesis_input_bytes};
use sift_core::investigation_context::InvestigationContext;
use sift_store::config::AiSettings;
use sift_store::pyjson::{DumpOptions, dumps};

fn golden(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(path)
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(golden(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn hashes() -> Value {
    serde_json::from_slice(&read("hashes.json")).unwrap()
}

/// The golden text files as Python reads them (universal newlines), so a
/// CRLF checkout compares like an LF one.
fn read_text(path: &str) -> String {
    String::from_utf8(read(path)).unwrap().replace("\r\n", "\n")
}

#[test]
fn pass_one_contract_hash_equals_golden() {
    let expected = hashes()["pass_one_contract"].clone();
    assert_eq!(
        contract::pass_one_contract_hash(),
        expected["contract_hash"].as_str().unwrap()
    );
    assert_eq!(
        contract::PASS_ONE_VALIDATION_POLICY_VERSION,
        expected["validation_policy_version"]
    );
    assert_eq!(
        contract::PROFILE_CONTENT_EXTRACTION_POLICY_VERSION,
        expected["content_extraction_policy_version"]
    );
}

#[test]
fn pass_one_contract_bytes_equal_golden_bytes() {
    let bytes = pass_one_contract_bytes(contract::pass_one_prompt());
    assert_eq!(bytes, read("pass_one/contract.bytes"));
    assert_eq!(contract::pass_one_prompt(), read_text("pass_one/prompt.md"));
}

#[test]
fn bundled_schemas_equal_golden_schemas() {
    assert_eq!(
        OSINT_RESPONSE_SCHEMA.as_bytes(),
        read("pass_one/schema.OSINTResponse.compact.json")
    );
    assert_eq!(
        NATIVE_REASONING_SCHEMA.as_bytes(),
        read("pass_one/schema.NativeReasoningOSINTResponse.compact.json")
    );
}

#[test]
fn contract_hash_does_not_depend_on_the_variant_prompt() {
    // The variant prompt exists and differs, but the hash is pinned.
    assert_ne!(
        contract::pass_one_prompt(),
        contract::pass_one_native_reasoning_prompt()
    );
    assert_eq!(
        contract::pass_one_contract_hash(),
        hashes()["pass_one_contract"]["contract_hash"]
            .as_str()
            .unwrap()
    );
}

fn settings(provider: &str) -> AiSettings {
    let mut settings = AiSettings::new("http://127.0.0.1:8080", "golden-model").unwrap();
    settings.provider = provider.to_owned();
    settings
}

#[test]
fn synthesis_prompt_fingerprints_equal_golden() {
    let expected = hashes()["synthesis_prompt_fingerprints"].clone();
    for provider in ["llamacpp", "gemini"] {
        let ours = Value::Object(synthesis_prompt_fingerprints(Some(&settings(provider))));
        assert_eq!(ours, expected[provider], "{provider}");
    }
}

/// The hosted providers added after the goldens were cut: Gemini's
/// fingerprints above stay golden; each new one differs from Gemini's only
/// in its `provider` value (same global strategy), so no stored profile of
/// an existing provider moves.
#[test]
fn new_hosted_providers_fingerprint_like_gemini_but_for_the_name() {
    let gemini = synthesis_prompt_fingerprints(Some(&settings("gemini")));
    for provider in [
        "openai",
        "openrouter",
        "groq",
        "openai_compatible",
        "anthropic",
    ] {
        let mut ours = synthesis_prompt_fingerprints(Some(&settings(provider)));
        assert_eq!(ours["provider"], provider);
        assert!(ours.contains_key("strategy"), "{provider}");
        ours.insert("provider".into(), Value::String("gemini".into()));
        assert_eq!(ours, gemini, "{provider}");
    }
}

#[test]
fn synthesis_input_hash_equals_golden_for_every_case() {
    let expected = hashes()["synthesis_input_hash"].clone();
    assert_eq!(expected["schema_version_in_payload"], 8);
    let cases = expected["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let inputs = &case["inputs"];
        let context: InvestigationContext =
            serde_json::from_value(inputs["context"].clone()).unwrap();
        let evidence: SynthesisEvidence =
            serde_json::from_value(inputs["evidence"].clone()).unwrap();
        let fingerprints = inputs["prompt_fingerprints"].as_object().unwrap().clone();
        let username = inputs["username"].as_str().unwrap();
        let model_key = inputs["model_key"].as_str().unwrap();
        let bytes = synthesis_input_bytes(username, model_key, &context, &evidence, &fingerprints);
        assert_eq!(
            String::from_utf8(bytes).unwrap(),
            String::from_utf8(read(case["hashed_bytes_file"].as_str().unwrap())).unwrap(),
            "{name}: hashed bytes"
        );
        assert_eq!(
            compute_synthesis_input_hash(username, model_key, &context, &evidence, &fingerprints),
            case["hash"].as_str().unwrap(),
            "{name}: hash"
        );
    }
}

fn ordered(value: &Value) -> String {
    dumps(
        value,
        DumpOptions {
            indent: None,
            sort_keys: false,
            ensure_ascii: false,
            separators: Some((",", ":")),
        },
    )
}

/// The request body, key order included, equals what Python's provider put
/// on the wire for the same inputs (both shapes, as make_golden captures
/// them: reasoning_off=True, max_tokens=1024).
#[test]
fn request_bodies_equal_golden() {
    let provider = LlamaCppProvider::new(
        AiSettings::new("http://127.0.0.1:8080", "golden-model").unwrap(),
        Some(String::new()),
    )
    .unwrap();
    let payload = serde_json::json!({
        "searched_username_do_not_extract": "golden_user",
        "site_name": "ExampleSite Alpha",
        "known_profile_keys": [],
        "site_content": "Zoë Ångström writes about 日本語 at https://example.com/golden_user",
    });
    for (name, prompt, schema) in [
        (
            "OSINTResponse",
            contract::pass_one_prompt(),
            OSINT_RESPONSE_SCHEMA,
        ),
        (
            "NativeReasoningOSINTResponse",
            contract::pass_one_native_reasoning_prompt(),
            NATIVE_REASONING_SCHEMA,
        ),
    ] {
        let body = provider.request_body(
            "golden-model",
            &contract::structured_system_prompt(prompt),
            &payload,
            1024,
            true,
            Some(&contract::schema_value(schema)),
        );
        let golden: Value =
            serde_json::from_slice(&read(&format!("pass_one/request_body.{name}.json"))).unwrap();
        assert_eq!(ordered(&body), ordered(&golden), "{name}");
    }
}
