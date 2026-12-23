//! The stored Pass 2 profile, read the way `show._load_profile` reads it.
//!
//! Python runs `ProfileSynthesis.model_validate_json(raw)` and, for
//! `--json`, `model_dump(mode="json")`. A stored profile that no longer
//! validates is reported as unreadable rather than shown. This module is the
//! same gate over a `serde_json::Value`, so `profile_unreadable` agrees with
//! Python and the record carries what Python's export would print.
//!
//! The profile is NOT re-modelled as Rust structs: it is passed through as the
//! stored JSON. Validation only decides "readable or not" and applies what
//! pydantic's dump would change, in place:
//!
//! - A field the stored object lacks but the model defaults is appended
//!   (pydantic dumps every field). Keys already present keep their order.
//! - `IdentityAnchor.field` / `.value` are stripped, as its validator does.
//! - Integers given as a whole float, a numeric string or a boolean become
//!   integers, as pydantic's lax mode coerces them.
//!
//! The models are `extra="forbid"` throughout, so an unknown key anywhere in
//! the typed part makes the profile unreadable. `strong_profile` and
//! `unsure_profile` are `dict[str, Any]` and pass through untouched.
//!
//! Mirrors `sift_osint/profile_synthesis.py`, `ProfileSynthesis` schema
//! version 8. Python's lax-mode coercion table is reproduced for the cases
//! above only; a stored profile was always written by `model_dump_json`, so
//! anything more exotic is a hand edit, and reads as unreadable here where
//! pydantic might have coerced it.

use serde_json::{Map, Value};

const MODES: &[&str] = &["aggregate", "anchored"];
const RESOLUTION_STATUSES: &[&str] = &[
    "aggregated",
    "resolved",
    "insufficient_evidence",
    "no_evidence",
];
const COMPLETENESS: &[&str] = &["complete", "partial"];
const ORIGINS: &[&str] = &["anchor", "extraction"];
const DISPOSITIONS: &[&str] = &["aggregated", "included", "excluded", "ignored", "failed"];
const IDENTITY_STATUSES: &[&str] = &["strong_match", "unsure", "reject"];
const TRUSTS: &[&str] = &["verified", "strong", "context"];
const SCHEMA_VERSION: i64 = 8;

/// Not readable under the current model. The reason is for tests and logs;
/// the record only says `profile_unreadable: true`, as Python's does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unreadable(pub(crate) String);

type Check<T> = Result<T, Unreadable>;

fn fail<T>(reason: impl Into<String>) -> Check<T> {
    Err(Unreadable(reason.into()))
}

/// `_load_profile`'s parse: the dumped profile, or why it is unreadable.
pub(crate) fn load_profile(raw: &str) -> Check<Value> {
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(value) => value,
        Err(error) => return fail(format!("not JSON: {error}")),
    };
    let Value::Object(map) = parsed else {
        return fail("not an object");
    };
    validate_object(map, PROFILE_SYNTHESIS).map(Value::Object)
}

/// `ProfileSynthesis`, in model field order.
const PROFILE_SYNTHESIS: Fields = &[
    (
        "schema_version",
        Kind::SchemaVersion,
        Some(Fallback::Version),
    ),
    ("username", Kind::Str, None),
    ("input_hash", Kind::Str, None),
    ("mode", Kind::Literal(MODES), None),
    (
        "resolution_status",
        Kind::Literal(RESOLUTION_STATUSES),
        None,
    ),
    ("completeness", Kind::Literal(COMPLETENESS), None),
    ("strong_profile", Kind::AnyDict, Some(Fallback::EmptyDict)),
    ("unsure_profile", Kind::AnyDict, Some(Fallback::EmptyDict)),
    (
        "provenance",
        Kind::List(&Kind::Model(PROFILE_VALUE)),
        Some(Fallback::EmptyList),
    ),
    (
        "source_decisions",
        Kind::List(&Kind::Model(SOURCE_DECISION)),
        Some(Fallback::EmptyList),
    ),
    (
        "anchors",
        Kind::List(&Kind::Model(IDENTITY_ANCHOR)),
        Some(Fallback::EmptyList),
    ),
    (
        "warnings",
        Kind::List(&Kind::Str),
        Some(Fallback::EmptyList),
    ),
    // A person's profile only; Python leaves both out of the dump when unset.
    ("person", Kind::Optional(&Kind::Str), Some(Fallback::Omit)),
    (
        "usernames",
        Kind::Optional(&Kind::List(&Kind::Str)),
        Some(Fallback::Omit),
    ),
];

#[derive(Clone, Copy)]
enum Fallback {
    Version,
    EmptyDict,
    EmptyList,
    Null,
    Str(&'static str),
    /// Absent stays absent, and a stored null is dropped.
    Omit,
}

impl Fallback {
    fn value(self) -> Option<Value> {
        Some(match self {
            Self::Version => Value::from(SCHEMA_VERSION),
            Self::EmptyDict => Value::Object(Map::new()),
            Self::EmptyList => Value::Array(Vec::new()),
            Self::Null => Value::Null,
            Self::Str(text) => Value::from(text),
            Self::Omit => return None,
        })
    }
}

type Fields = &'static [(&'static str, Kind, Option<Fallback>)];

#[derive(Clone, Copy)]
enum Kind {
    /// `Literal[8]`.
    SchemaVersion,
    Str,
    /// `str`, stripped and refused when empty (`validate_nonempty_text`).
    StrippedStr,
    Int,
    Literal(&'static [&'static str]),
    Optional(&'static Kind),
    AnyDict,
    List(&'static Kind),
    Model(Fields),
}

/// `ProfileValue`.
const PROFILE_VALUE: Fields = &[
    ("field", Kind::Str, None),
    ("value", Kind::Str, None),
    (
        "source_site_ids",
        Kind::List(&Kind::Int),
        Some(Fallback::EmptyList),
    ),
    (
        "origins",
        Kind::List(&Kind::Literal(ORIGINS)),
        Some(Fallback::EmptyList),
    ),
];

/// `SourceDecision`.
const SOURCE_DECISION: Fields = &[
    ("site_id", Kind::Int, None),
    ("site_name", Kind::Str, None),
    ("site_url", Kind::Optional(&Kind::Str), Some(Fallback::Null)),
    ("disposition", Kind::Literal(DISPOSITIONS), None),
    (
        "identity_status",
        Kind::Optional(&Kind::Literal(IDENTITY_STATUSES)),
        Some(Fallback::Null),
    ),
    // The username the page was found under, in a person's profile.
    ("username", Kind::Optional(&Kind::Str), Some(Fallback::Omit)),
];

/// `IdentityAnchor`.
const IDENTITY_ANCHOR: Fields = &[
    ("field", Kind::StrippedStr, None),
    ("value", Kind::StrippedStr, None),
    (
        "trust",
        Kind::Literal(TRUSTS),
        Some(Fallback::Str("strong")),
    ),
    ("source", Kind::Optional(&Kind::Str), Some(Fallback::Null)),
];

/// A model: no unknown keys, every required field present, defaults appended
/// after the stored keys, stored keys left where they were.
fn validate_object(mut map: Map<String, Value>, fields: Fields) -> Check<Map<String, Value>> {
    if let Some(extra) = map
        .keys()
        .find(|key| !fields.iter().any(|(name, _, _)| name == key))
    {
        return fail(format!("unexpected field {extra:?}"));
    }
    for (name, kind, default) in fields {
        match map.get_mut(*name) {
            Some(slot) => {
                let checked = validate(std::mem::take(slot), *kind)
                    .map_err(|Unreadable(reason)| Unreadable(format!("{name}: {reason}")))?;
                *slot = checked;
                if slot.is_null() && matches!(default, Some(Fallback::Omit)) {
                    map.shift_remove(*name);
                }
            }
            None => match default {
                Some(default) => {
                    if let Some(value) = default.value() {
                        map.insert((*name).to_owned(), value);
                    }
                }
                None => return fail(format!("missing field {name:?}")),
            },
        }
    }
    Ok(map)
}

fn validate(value: Value, kind: Kind) -> Check<Value> {
    match kind {
        // Measured against pydantic 2.13.4: `Literal[8]` takes 8 and 8.0, and
        // refuses "8" and true, unlike a plain `int` field.
        Kind::SchemaVersion => match &value {
            Value::Number(number) if number.as_f64() == Some(SCHEMA_VERSION as f64) => {
                Ok(Value::from(SCHEMA_VERSION))
            }
            _ => fail(format!("schema_version must be {SCHEMA_VERSION}")),
        },
        Kind::Str => match value {
            Value::String(_) => Ok(value),
            _ => fail("not a string"),
        },
        Kind::StrippedStr => match value {
            Value::String(text) => {
                let stripped = py_strip(&text);
                if stripped.is_empty() {
                    fail("must not be empty")
                } else {
                    Ok(Value::from(stripped))
                }
            }
            _ => fail("not a string"),
        },
        Kind::Int => match lax_int(&value) {
            Some(number) => Ok(Value::from(number)),
            None => fail("not an integer"),
        },
        Kind::Literal(allowed) => match &value {
            Value::String(text) if allowed.contains(&text.as_str()) => Ok(value),
            _ => fail(format!("not one of {allowed:?}")),
        },
        Kind::Optional(inner) => match value {
            Value::Null => Ok(Value::Null),
            other => validate(other, *inner),
        },
        Kind::AnyDict => match value {
            Value::Object(_) => Ok(value),
            _ => fail("not an object"),
        },
        Kind::List(inner) => match value {
            Value::Array(items) => items
                .into_iter()
                .map(|item| validate(item, *inner))
                .collect::<Check<Vec<Value>>>()
                .map(Value::Array),
            _ => fail("not a list"),
        },
        Kind::Model(fields) => match value {
            Value::Object(map) => validate_object(map, fields).map(Value::Object),
            _ => fail("not an object"),
        },
    }
}

/// pydantic's lax `int`: an integer, a float with no fractional part, a
/// boolean, or a string holding either (whitespace and digit-separating
/// underscores allowed). Measured against pydantic 2.13.4: `[1.0, "2", true,
/// " 3 ", "1.0", "+4", "1_0"]` -> `[1, 2, 1, 3, 1, 4, 10]`; `1.5` is refused.
fn lax_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(number) => number
            .as_i64()
            .or_else(|| number.as_f64().and_then(whole_float)),
        Value::Bool(flag) => Some(i64::from(*flag)),
        Value::String(text) => {
            let text = py_strip(text);
            let separated = !text.starts_with('_') && !text.ends_with('_') && !text.contains("__");
            let digits = if separated {
                text.replace('_', "")
            } else {
                text.to_owned()
            };
            digits
                .parse()
                .ok()
                .or_else(|| text.parse::<f64>().ok().and_then(whole_float))
        }
        _ => None,
    }
}

fn whole_float(float: f64) -> Option<i64> {
    (float.is_finite() && float.fract() == 0.0 && float.abs() < 9.2e18).then_some(float as i64)
}

/// `str.strip()`: Unicode whitespace, plus the four separators (U+001C..1F)
/// Python counts as whitespace and Rust does not.
pub(crate) fn py_strip(text: &str) -> &str {
    text.trim_matches(|ch: char| ch.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&ch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn minimal() -> Value {
        json!({
            "username": "u",
            "input_hash": "h",
            "mode": "aggregate",
            "resolution_status": "aggregated",
            "completeness": "complete"
        })
    }

    #[test]
    fn defaults_are_appended_after_stored_keys() {
        let loaded = load_profile(&minimal().to_string()).expect("readable");
        let keys: Vec<&str> = loaded
            .as_object()
            .expect("object")
            .keys()
            .map(String::as_str)
            .collect();
        // Present keys first, in stored order; then the defaults in model order.
        assert_eq!(keys[..5].len(), 5);
        for key in [
            "schema_version",
            "strong_profile",
            "unsure_profile",
            "provenance",
            "source_decisions",
            "anchors",
            "warnings",
        ] {
            assert!(keys.contains(&key), "{key}");
        }
        assert_eq!(loaded["schema_version"], json!(8));
    }

    #[test]
    fn the_person_fields_are_read_when_set_and_never_added() {
        let loaded = load_profile(&minimal().to_string()).expect("readable");
        assert_eq!(loaded.get("person"), None);
        assert_eq!(loaded.get("usernames"), None);

        let mut person = minimal();
        person["person"] = json!("Ada Example");
        person["usernames"] = json!(["ada", "ada_l"]);
        person["source_decisions"] = json!([{
            "site_id": 1, "site_name": "GitHub", "disposition": "aggregated", "username": "ada"
        }, {
            "site_id": 2, "site_name": "GitLab", "disposition": "aggregated", "username": null
        }]);
        let loaded = load_profile(&person.to_string()).expect("readable");
        assert_eq!(loaded["person"], json!("Ada Example"));
        assert_eq!(loaded["usernames"], json!(["ada", "ada_l"]));
        assert_eq!(loaded["source_decisions"][0]["username"], json!("ada"));
        assert_eq!(loaded["source_decisions"][1].get("username"), None);
    }

    #[test]
    fn unknown_keys_and_wrong_literals_are_unreadable() {
        let mut extra = minimal();
        extra["surprise"] = json!(1);
        assert!(load_profile(&extra.to_string()).is_err());

        let mut old = minimal();
        old["schema_version"] = json!(7);
        assert!(load_profile(&old.to_string()).is_err());

        let mut nested = minimal();
        nested["anchors"] = json!([{"field": "email", "value": "x", "extra": 1}]);
        assert!(load_profile(&nested.to_string()).is_err());

        assert!(load_profile("not json").is_err());
        assert!(load_profile("[]").is_err());
        let mut missing = minimal();
        missing.as_object_mut().expect("object").remove("mode");
        assert!(load_profile(&missing.to_string()).is_err());
    }

    #[test]
    fn anchors_are_stripped_and_defaulted_ints_coerced() {
        let mut profile = minimal();
        profile["anchors"] = json!([{"field": " email ", "value": "a@b"}]);
        profile["provenance"] = json!([{
            "field": "f",
            "value": "v",
            "source_site_ids": [1.0, "2", true, " 3 ", "1.0", "+4", "1_0"]
        }]);
        profile["schema_version"] = json!(8.0);
        let loaded = load_profile(&profile.to_string()).expect("readable");
        assert_eq!(
            loaded["anchors"],
            json!([{"field": "email", "value": "a@b", "trust": "strong", "source": null}])
        );
        assert_eq!(
            loaded["provenance"][0]["source_site_ids"],
            json!([1, 2, 1, 3, 1, 4, 10])
        );
        assert_eq!(loaded["schema_version"], json!(8));
        for refused in [json!("8"), json!(true)] {
            let mut version = minimal();
            version["schema_version"] = refused;
            assert!(load_profile(&version.to_string()).is_err());
        }
        let mut fraction = minimal();
        fraction["provenance"] = json!([{"field": "f", "value": "v", "source_site_ids": [1.5]}]);
        assert!(load_profile(&fraction.to_string()).is_err());
        assert_eq!(loaded["provenance"][0]["origins"], json!([]));

        let mut blank = minimal();
        blank["anchors"] = json!([{"field": "  ", "value": "a"}]);
        assert!(load_profile(&blank.to_string()).is_err());
    }
}
