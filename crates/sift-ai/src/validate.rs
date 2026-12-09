//! What pydantic checks on a model's reply, without pydantic.
//!
//! The grammar llama.cpp compiles from `response_format` already makes a
//! non-conforming reply unrepresentable, so in practice this only ever sees
//! valid JSON; it still validates everything the Python models validate,
//! because a cached extraction is read back through the same contract and a
//! hosted provider (or a router that ignored the schema) gives no such
//! guarantee.
//!
//! Error codes are pydantic's `type` strings for the first error
//! (`missing`, `string_type`, `extra_forbidden`, ...). They reach the trace
//! and the `StructuredResponseError` diagnostics. The long human message of a
//! `ValidationError` is approximated, not reproduced: it only ever appears in
//! a stored profile's warning text, never in a hash.

use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value};

/// A validated extraction: snake_case key -> nonempty list of nonempty,
/// deduplicated values, in reply order.
pub type Extraction = IndexMap<String, Vec<String>>;

/// `SAFE_EXTRACTION_KEY`.
static SAFE_EXTRACTION_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z][a-z0-9_]{0,63}$").expect("valid regex"));

pub(crate) fn is_safe_extraction_key(key: &str) -> bool {
    SAFE_EXTRACTION_KEY.is_match(key)
}

/// One validation failure: pydantic's error `type` and the field path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationFailure {
    pub code: &'static str,
    pub loc: String,
    pub model: &'static str,
}

impl ValidationFailure {
    fn new(model: &'static str, code: &'static str, loc: impl Into<String>) -> Self {
        Self {
            code,
            loc: loc.into(),
            model,
        }
    }
}

impl std::fmt::Display for ValidationFailure {
    /// The shape of `str(ValidationError)`, without pydantic's input echo.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "1 validation error for {}\n{}\n  [type={}]",
            self.model,
            if self.loc.is_empty() {
                "(root)"
            } else {
                &self.loc
            },
            self.code
        )
    }
}

/// Which Pass 1 response model a reply is validated against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PassOneShape {
    /// `OSINTResponse`: `reasoning` + `extraction`, extra fields forbidden.
    Canonical,
    /// `NativeReasoningOSINTResponse`: `extraction` only, extras allowed.
    NativeReasoning,
}

impl PassOneShape {
    pub(crate) const fn model_name(self) -> &'static str {
        match self {
            Self::Canonical => "OSINTResponse",
            Self::NativeReasoning => "NativeReasoningOSINTResponse",
        }
    }
}

/// A validated Pass 1 reply.
#[derive(Debug, Clone, PartialEq)]
pub struct PassOneResponse {
    pub shape: PassOneShape,
    /// The canonical model's `reasoning` (stripped). `None` on the variant.
    pub reasoning: Option<String>,
    pub extraction: Extraction,
    /// Fields the variant allowed through, in reply order (never `extraction`).
    pub extras: Map<String, Value>,
}

impl PassOneResponse {
    /// `getattr(response, "reasoning", None)` when it is a string: what the
    /// worker stores. The variant's stray field counts only if it is text.
    pub fn stored_reasoning(&self) -> Option<&str> {
        match self.shape {
            PassOneShape::Canonical => self.reasoning.as_deref(),
            PassOneShape::NativeReasoning => self.extras.get("reasoning").and_then(Value::as_str),
        }
    }

    /// `_render_structured_reasoning`: the reasoning as the trace shows it.
    pub fn structured_reasoning(&self) -> String {
        match self.shape {
            PassOneShape::Canonical => self.reasoning.clone().unwrap_or_default(),
            PassOneShape::NativeReasoning => match self.extras.get("reasoning") {
                Some(Value::String(text)) => text.clone(),
                Some(value @ (Value::Object(_) | Value::Array(_))) => compact(value),
                _ => String::new(),
            },
        }
    }

    /// `model_dump(mode="json")`: declared fields first, then extras.
    pub fn dump(&self) -> Value {
        let mut out = Map::new();
        if let Some(reasoning) = &self.reasoning {
            out.insert("reasoning".into(), Value::String(reasoning.clone()));
        }
        out.insert("extraction".into(), extraction_value(&self.extraction));
        for (key, value) in &self.extras {
            out.insert(key.clone(), value.clone());
        }
        Value::Object(out)
    }
}

pub(crate) fn compact(value: &Value) -> String {
    sift_store::pyjson::dumps(
        value,
        sift_store::pyjson::DumpOptions {
            indent: None,
            sort_keys: false,
            ensure_ascii: false,
            separators: Some((",", ":")),
        },
    )
}

/// An extraction as the JSON object Python would dump.
pub fn extraction_value(extraction: &Extraction) -> Value {
    Value::Object(
        extraction
            .iter()
            .map(|(key, values)| {
                (
                    key.clone(),
                    Value::Array(values.iter().cloned().map(Value::String).collect()),
                )
            })
            .collect(),
    )
}

/// pydantic-core's `strip_whitespace` is Rust's `str::trim`.
fn constrained_text(value: &Value) -> Result<String, &'static str> {
    let Value::String(text) = value else {
        return Err("string_type");
    };
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("string_too_short");
    }
    Ok(trimmed.to_owned())
}

/// `dict[str, ProfileFactList]` then `_clean_extraction`.
fn validate_extraction(
    model: &'static str,
    value: &Value,
) -> Result<Extraction, ValidationFailure> {
    let Value::Object(object) = value else {
        return Err(ValidationFailure::new(model, "dict_type", "extraction"));
    };
    let mut validated = Extraction::new();
    for (key, raw) in object {
        let loc = format!("extraction.{key}");
        let Value::Array(items) = raw else {
            return Err(ValidationFailure::new(model, "list_type", loc));
        };
        let mut values = Vec::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            match constrained_text(item) {
                Ok(text) => values.push(text),
                Err(code) => {
                    return Err(ValidationFailure::new(
                        model,
                        code,
                        format!("{loc}.{index}"),
                    ));
                }
            }
        }
        if values.is_empty() {
            return Err(ValidationFailure::new(model, "too_short", loc));
        }
        validated.insert(key.clone(), values);
    }
    Ok(clean_extraction(validated))
}

/// `_clean_extraction`: deduplicate values, drop keys the schema cannot
/// constrain (a grammar cannot hold the snake_case rule; see the Python
/// docstring for what enforcing it in the schema did).
fn clean_extraction(extraction: Extraction) -> Extraction {
    extraction
        .into_iter()
        .filter(|(key, _)| is_safe_extraction_key(key))
        .map(|(key, values)| {
            let mut seen = Vec::with_capacity(values.len());
            for value in values {
                if !seen.contains(&value) {
                    seen.push(value);
                }
            }
            (key, seen)
        })
        .collect()
}

/// `model_validate(object)` for a Pass 1 shape.
pub fn validate_pass_one_value(
    shape: PassOneShape,
    value: &Value,
) -> Result<PassOneResponse, ValidationFailure> {
    let model = shape.model_name();
    let Value::Object(object) = value else {
        return Err(ValidationFailure::new(model, "model_type", ""));
    };
    let reasoning = match shape {
        PassOneShape::Canonical => {
            let raw = object
                .get("reasoning")
                .ok_or_else(|| ValidationFailure::new(model, "missing", "reasoning"))?;
            let text = constrained_text(raw)
                .map_err(|code| ValidationFailure::new(model, code, "reasoning"))?;
            if text.chars().count() > 1200 {
                return Err(ValidationFailure::new(
                    model,
                    "string_too_long",
                    "reasoning",
                ));
            }
            Some(text)
        }
        PassOneShape::NativeReasoning => None,
    };
    let raw_extraction = object
        .get("extraction")
        .ok_or_else(|| ValidationFailure::new(model, "missing", "extraction"))?;
    let extraction = validate_extraction(model, raw_extraction)?;
    let mut extras = Map::new();
    for (key, value) in object {
        if key == "extraction" || (shape == PassOneShape::Canonical && key == "reasoning") {
            continue;
        }
        if shape == PassOneShape::Canonical {
            return Err(ValidationFailure::new(
                model,
                "extra_forbidden",
                key.clone(),
            ));
        }
        extras.insert(key.clone(), value.clone());
    }
    Ok(PassOneResponse {
        shape,
        reasoning,
        extraction,
        extras,
    })
}

/// `model_validate_json(text)` for a Pass 1 shape.
pub fn validate_pass_one_json(
    shape: PassOneShape,
    text: &str,
) -> Result<PassOneResponse, ValidationFailure> {
    let value: Value = serde_json::from_str(text)
        .map_err(|_| ValidationFailure::new(shape.model_name(), "json_invalid", ""))?;
    validate_pass_one_value(shape, &value)
}

/// `validate_pass_one_extraction_payload`: one bare cached extraction,
/// checked against the live (canonical) value contract.
pub fn validate_pass_one_extraction_payload(
    extraction: &Value,
) -> Result<Extraction, ValidationFailure> {
    validate_extraction(PassOneShape::Canonical.model_name(), extraction)
}

/// `IdentityStatus`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdentityStatus {
    StrongMatch,
    Unsure,
    Reject,
}

impl IdentityStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StrongMatch => "strong_match",
            Self::Unsure => "unsure",
            Self::Reject => "reject",
        }
    }
}

/// `TargetDecision.model_validate_json(text)`.
pub fn validate_target_decision(text: &str) -> Result<IdentityStatus, ValidationFailure> {
    const MODEL: &str = "TargetDecision";
    let value: Value = serde_json::from_str(text)
        .map_err(|_| ValidationFailure::new(MODEL, "json_invalid", ""))?;
    let Value::Object(object) = value else {
        return Err(ValidationFailure::new(MODEL, "model_type", ""));
    };
    let raw = object
        .get("identity_status")
        .ok_or_else(|| ValidationFailure::new(MODEL, "missing", "identity_status"))?;
    let status = match raw {
        Value::String(text) => match text.as_str() {
            "strong_match" => IdentityStatus::StrongMatch,
            "unsure" => IdentityStatus::Unsure,
            "reject" => IdentityStatus::Reject,
            _ => {
                return Err(ValidationFailure::new(
                    MODEL,
                    "literal_error",
                    "identity_status",
                ));
            }
        },
        _ => {
            return Err(ValidationFailure::new(
                MODEL,
                "literal_error",
                "identity_status",
            ));
        }
    };
    if let Some(extra) = object.keys().find(|key| *key != "identity_status") {
        return Err(ValidationFailure::new(
            MODEL,
            "extra_forbidden",
            extra.clone(),
        ));
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canonical_strips_dedupes_and_drops_unsafe_keys() {
        let reply = json!({
            "reasoning": "  include Ada as full_name ",
            "extraction": {"full_name": [" Ada ", "Ada"], "Full Name": ["x"], "bio": ["b"]}
        });
        let parsed = validate_pass_one_value(PassOneShape::Canonical, &reply).unwrap();
        assert_eq!(
            parsed.reasoning.as_deref(),
            Some("include Ada as full_name")
        );
        assert_eq!(
            parsed.extraction.keys().collect::<Vec<_>>(),
            ["full_name", "bio"]
        );
        assert_eq!(parsed.extraction["full_name"], ["Ada"]);
    }

    #[test]
    fn canonical_forbids_extras_variant_allows_them() {
        let reply = json!({"reasoning": "r", "extraction": {}, "note": 1});
        let error = validate_pass_one_value(PassOneShape::Canonical, &reply).unwrap_err();
        assert_eq!(error.code, "extra_forbidden");
        let reply = json!({"extraction": {"bio": ["b"]}, "reasoning": {"steps": [1]}});
        let parsed = validate_pass_one_value(PassOneShape::NativeReasoning, &reply).unwrap();
        assert_eq!(parsed.structured_reasoning(), r#"{"steps":[1]}"#);
        assert_eq!(parsed.stored_reasoning(), None);
    }

    #[test]
    fn error_codes_match_pydantic_types() {
        let code = |v: Value| {
            validate_pass_one_value(PassOneShape::Canonical, &v)
                .unwrap_err()
                .code
        };
        assert_eq!(code(json!({"extraction": {}})), "missing");
        assert_eq!(
            code(json!({"reasoning": " ", "extraction": {}})),
            "string_too_short"
        );
        assert_eq!(
            code(json!({"reasoning": "r", "extraction": []})),
            "dict_type"
        );
        assert_eq!(
            code(json!({"reasoning": "r", "extraction": {"a": []}})),
            "too_short"
        );
        assert_eq!(
            code(json!({"reasoning": "r", "extraction": {"a": [1]}})),
            "string_type"
        );
        assert_eq!(
            validate_pass_one_json(PassOneShape::Canonical, "{nope")
                .unwrap_err()
                .code,
            "json_invalid"
        );
    }

    #[test]
    fn target_decision() {
        assert_eq!(
            validate_target_decision(r#"{"identity_status":"unsure"}"#).unwrap(),
            IdentityStatus::Unsure
        );
        assert_eq!(
            validate_target_decision(r#"{"identity_status":"maybe"}"#)
                .unwrap_err()
                .code,
            "literal_error"
        );
    }
}
