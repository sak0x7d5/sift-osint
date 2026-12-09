//! The prompts, the response schemas, and the two cache hashes' Pass 1 half.
//!
//! The prompts are compiled in from the Python package's own resource files
//! (one copy on disk, as `sift-core` does for the WMN manifest) and read the
//! way Python's `Path.read_text` reads them: universal newlines, so a CRLF
//! checkout hashes exactly like an LF one.
//!
//! The schemas are pydantic's `model_json_schema()` output, frozen as compact
//! JSON in `resources/`. They cannot be regenerated in Rust, and they do not
//! need to be: the bytes ARE the contract. A test checks each against the
//! golden fixtures and the fingerprints Python publishes.

use std::sync::LazyLock;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sift_store::config::AiSettings;
use sift_store::pyfmt::float_repr;
use sift_store::pyjson::{DumpOptions, dumps};

/// `PASS_ONE_VALIDATION_POLICY_VERSION`.
pub const PASS_ONE_VALIDATION_POLICY_VERSION: &str = "open-dynamic-profile-keys-v5";
/// `PROFILE_CONTENT_EXTRACTION_POLICY_VERSION`.
pub const PROFILE_CONTENT_EXTRACTION_POLICY_VERSION: &str = "profile-content-v5";
/// `DEFAULT_STRUCTURED_RESPONSE_MAX_TOKENS`.
pub const DEFAULT_STRUCTURED_RESPONSE_MAX_TOKENS: u32 = 1024;
/// Extra Pass 1 output budget for models that cannot stop thinking. Applied
/// to those models only, and deliberately NOT part of the contract hash: the
/// budget may vary by model precisely because the cache contract must not.
pub const NATIVE_REASONING_TOKEN_ALLOWANCE: u32 = 2048;
/// `PASS_TWO_MAX_INPUT_BYTES`.
pub const PASS_TWO_MAX_INPUT_BYTES: usize = 12_000;
/// `PASS_TWO_MAX_OUTPUT_TOKENS`.
pub const PASS_TWO_MAX_OUTPUT_TOKENS: u32 = 2_048;
/// `GLOBAL_SYNTHESIS_STRATEGY`: only ever in a hosted model's fingerprints.
pub const GLOBAL_SYNTHESIS_STRATEGY: &str = "global-rounds-v1";

const PASS_ONE_RAW: &str = include_str!("../../../sift_osint/resources/pass_one.md");
const PASS_ONE_NATIVE_RAW: &str =
    include_str!("../../../sift_osint/resources/pass_one_native_reasoning.md");
const PASS_TWO_RAW: &str = include_str!("../../../sift_osint/resources/pass_two.md");
const PASS_TWO_GLOBAL_RAW: &str = include_str!("../../../sift_osint/resources/pass_two_global.md");

/// `OSINTResponse.model_json_schema()`, compact (`separators=(",", ":")`,
/// `ensure_ascii=False`).
pub const OSINT_RESPONSE_SCHEMA: &str = include_str!("../resources/OSINTResponse.schema.json");
/// `NativeReasoningOSINTResponse.model_json_schema()`, compact.
pub const NATIVE_REASONING_SCHEMA: &str =
    include_str!("../resources/NativeReasoningOSINTResponse.schema.json");
/// `TargetDecision.model_json_schema()`, compact.
pub const TARGET_DECISION_SCHEMA: &str = include_str!("../resources/TargetDecision.schema.json");
/// `GlobalDecisions.model_json_schema()`, compact. Only fingerprinted: the
/// global (hosted-model) Pass 2 itself is not ported.
pub const GLOBAL_DECISIONS_SCHEMA: &str = include_str!("../resources/GlobalDecisions.schema.json");

/// `str.splitlines`-free universal newlines: what `read_text` returns.
fn universal_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

static PASS_ONE: LazyLock<String> = LazyLock::new(|| universal_newlines(PASS_ONE_RAW));
static PASS_ONE_NATIVE: LazyLock<String> =
    LazyLock::new(|| universal_newlines(PASS_ONE_NATIVE_RAW));
static PASS_TWO: LazyLock<String> = LazyLock::new(|| universal_newlines(PASS_TWO_RAW));
static PASS_TWO_GLOBAL: LazyLock<String> =
    LazyLock::new(|| universal_newlines(PASS_TWO_GLOBAL_RAW));

/// `pass_one.md`, as Python reads it.
pub fn pass_one_prompt() -> &'static str {
    &PASS_ONE
}
/// `pass_one_native_reasoning.md`, as Python reads it.
pub fn pass_one_native_reasoning_prompt() -> &'static str {
    &PASS_ONE_NATIVE
}
/// `pass_two.md`, as Python reads it.
pub fn pass_two_prompt() -> &'static str {
    &PASS_TWO
}
/// `pass_two_global.md`, as Python reads it.
pub fn pass_two_global_prompt() -> &'static str {
    &PASS_TWO_GLOBAL
}

/// A compact schema string as the `Value` pydantic's dict would be, key order
/// kept (the workspace's `preserve_order`), for `response_format`.
pub fn schema_value(compact: &str) -> Value {
    serde_json::from_str(compact).expect("bundled schema is valid JSON")
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// The exact bytes `_pass_one_contract_hash(prompt)` hashes.
pub fn pass_one_contract_bytes(prompt: &str) -> Vec<u8> {
    let contract = json!({
        "content_extraction_policy_version": PROFILE_CONTENT_EXTRACTION_POLICY_VERSION,
        "prompt": prompt,
        "schema": OSINT_RESPONSE_SCHEMA,
        "validation_policy_version": PASS_ONE_VALIDATION_POLICY_VERSION,
    });
    dumps(
        &contract,
        DumpOptions {
            indent: None,
            sort_keys: true,
            ensure_ascii: false,
            separators: Some((",", ":")),
        },
    )
    .into_bytes()
}

/// `pass_one_contract_hash()`: model-independent, and pinned to the canonical
/// prompt + `OSINTResponse` whichever variant a model is actually sent.
pub fn pass_one_contract_hash() -> String {
    sha256_hex(&pass_one_contract_bytes(pass_one_prompt()))
}

/// `AIService.synthesis_prompt_fingerprints` for these settings (`None` =
/// a service built without settings, as an unanchored rebuild uses).
///
/// The global-strategy keys appear only for a hosted provider; adding them
/// for the local path would change the input hash of every profile cached.
pub fn synthesis_prompt_fingerprints(settings: Option<&AiSettings>) -> Map<String, Value> {
    let mut fingerprints = Map::new();
    let mut put = |key: &str, value: String| {
        fingerprints.insert(key.to_owned(), Value::String(value));
    };
    put("identity", sha256_hex(pass_two_prompt().as_bytes()));
    put(
        "target_schema",
        sha256_hex(TARGET_DECISION_SCHEMA.as_bytes()),
    );
    put("max_output_tokens", PASS_TWO_MAX_OUTPUT_TOKENS.to_string());
    if settings.is_some_and(AiSettings::is_cloud) {
        put("strategy", GLOBAL_SYNTHESIS_STRATEGY.to_owned());
        put(
            "global_identity",
            sha256_hex(pass_two_global_prompt().as_bytes()),
        );
        put(
            "global_schema",
            sha256_hex(GLOBAL_DECISIONS_SCHEMA.as_bytes()),
        );
    }
    if let Some(settings) = settings {
        put("provider", settings.provider.clone());
        put("native_reasoning", "on".to_owned());
        put("temperature", float_repr(settings.temperature));
        put("context_length", settings.context_length.to_string());
    }
    fingerprints
}

/// `AIService._structured_system_prompt`: say what shape is wanted, never
/// paste the schema (it is enforced through `response_format`).
pub fn structured_system_prompt(system_prompt: &str) -> String {
    let trimmed = system_prompt.trim_end_matches(sift_core::pyunicode::is_space);
    format!(
        "{trimmed}\n\nReturn exactly one JSON object. \
         Do not use Markdown fences or add text outside the object."
    )
}
