//! Run-only identity anchors from the command line (port of
//! `investigation_context.py`).
//!
//! Not bridged. Its inputs are a handful of `--anchor` arguments, parsed once
//! per run in microseconds, and its outputs are pydantic models owned by
//! `profile_synthesis.py`; a bridge would cost more than it could save. It is
//! ported natively for the Rust CLI, with tests that mirror the Python ones,
//! and the error texts are argparse's `ArgumentTypeError` messages verbatim.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::profile_fields::{canonical_field, normalize_value};
use crate::pyunicode;
use crate::pyurl::UrlError;

/// How far an anchor is trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnchorTrust {
    /// Background only; never creates a target by itself.
    Context,
    /// Trusted enough to create a target.
    Strong,
    /// Confirmed by the investigator.
    Verified,
}

impl AnchorTrust {
    /// The CLI and stored spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Context => "context",
            Self::Strong => "strong",
            Self::Verified => "verified",
        }
    }

    /// Rank used to pick between duplicate anchors; higher wins.
    const fn order(self) -> u8 {
        match self {
            Self::Context => 0,
            Self::Strong => 1,
            Self::Verified => 2,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Context, Self::Strong, Self::Verified]
            .into_iter()
            .find(|trust| trust.as_str() == text)
    }
}

impl fmt::Display for AnchorTrust {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// An anchor whose field or value is blank after stripping, which
/// `IdentityAnchor`'s validator refuses.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{which} must not be empty")]
pub struct EmptyAnchorText {
    /// `field` or `value`.
    pub which: &'static str,
}

/// One identity anchor (`profile_synthesis.IdentityAnchor`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityAnchor {
    /// The fact's field, stripped.
    pub field: String,
    /// The fact's value, stripped.
    pub value: String,
    /// How far it is trusted.
    pub trust: AnchorTrust,
    /// Where it came from, e.g. `command_line`.
    pub source: Option<String>,
}

impl IdentityAnchor {
    /// Validate as pydantic does: field and value stripped, neither empty.
    pub fn new(
        field: &str,
        value: &str,
        trust: AnchorTrust,
        source: Option<String>,
    ) -> Result<Self, EmptyAnchorText> {
        let field = pyunicode::strip(field);
        let value = pyunicode::strip(value);
        if field.is_empty() {
            return Err(EmptyAnchorText { which: "field" });
        }
        if value.is_empty() {
            return Err(EmptyAnchorText { which: "value" });
        }
        Ok(Self {
            field: field.to_owned(),
            value: value.to_owned(),
            trust,
            source,
        })
    }
}

/// The anchors a run was given (`profile_synthesis.InvestigationContext`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvestigationContext {
    /// Deduplicated, in deterministic order.
    pub anchors: Vec<IdentityAnchor>,
}

impl InvestigationContext {
    /// Whether any anchor is strong or verified.
    pub fn has_trusted_anchor(&self) -> bool {
        self.anchors
            .iter()
            .any(|anchor| matches!(anchor.trust, AnchorTrust::Verified | AnchorTrust::Strong))
    }

    /// Whether there are any anchors at all.
    pub fn has_anchors(&self) -> bool {
        !self.anchors.is_empty()
    }
}

/// A malformed `--anchor`, with argparse's message.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ArgumentTypeError(pub String);

fn reject(message: impl Into<String>) -> ArgumentTypeError {
    ArgumentTypeError(message.into())
}

/// Parse one repeatable CLI anchor in `[TRUST:]FIELD=VALUE` form.
pub fn parse_inline_anchor(argument: &str) -> Result<IdentityAnchor, ArgumentTypeError> {
    let Some((key, value)) = argument.split_once('=') else {
        return Err(reject(
            "anchor must use [TRUST:]FIELD=VALUE syntax; for multiple values, repeat --anchor",
        ));
    };
    let key = pyunicode::strip(key);
    let value = pyunicode::strip(value);
    if key.is_empty() {
        return Err(reject("anchor field must not be empty"));
    }
    if value.is_empty() {
        return Err(reject("anchor value must not be empty"));
    }
    if value.starts_with('[') && value.ends_with(']') {
        return Err(reject(
            "anchor lists are not supported; repeat --anchor for each value",
        ));
    }

    let mut trust = AnchorTrust::Context;
    let mut field = key;
    if let Some((trust_text, rest)) = key.split_once(':') {
        let trust_text = pyunicode::casefold(pyunicode::strip(trust_text));
        field = pyunicode::strip(rest);
        trust = AnchorTrust::parse(&trust_text).ok_or_else(|| {
            reject(format!(
                "unsupported anchor trust {}; choose one of: context, strong, verified",
                pyunicode::repr(&trust_text)
            ))
        })?;
    }
    if field.is_empty() {
        return Err(reject("anchor field must not be empty"));
    }
    IdentityAnchor::new(field, value, trust, Some("command_line".into()))
        .map_err(|error| reject(error.to_string()))
}

type Preference = (u8, u8, String, String, String, String, String);

fn anchor_preference(anchor: &IdentityAnchor) -> Preference {
    (
        anchor.trust.order(),
        u8::from(anchor.source.as_deref() == Some("command_line")),
        pyunicode::casefold(&anchor.field),
        pyunicode::casefold(&anchor.value),
        anchor.source.clone().unwrap_or_default(),
        anchor.field.clone(),
        anchor.value.clone(),
    )
}

/// A deterministic context built from run-only CLI anchors.
///
/// Anchors naming the same fact (same canonical field, same normalised value)
/// collapse into the most trusted one, and the result is ordered by that key,
/// so the same anchors in any order give the same context -- and the same
/// synthesis input hash.
pub fn build_investigation_context(
    inline_anchors: &[IdentityAnchor],
) -> Result<InvestigationContext, UrlError> {
    let mut selected: BTreeMap<(String, String), (Preference, &IdentityAnchor)> = BTreeMap::new();
    for anchor in inline_anchors {
        let key = (
            canonical_field(&anchor.field),
            normalize_value(&anchor.field, &anchor.value)?,
        );
        let preference = anchor_preference(anchor);
        match selected.get(&key) {
            // `max` keeps the first of equal candidates.
            Some((best, _)) if preference.cmp(best) != Ordering::Greater => {}
            _ => {
                selected.insert(key, (preference, anchor));
            }
        }
    }
    Ok(InvestigationContext {
        anchors: selected.into_values().map(|(_, a)| a.clone()).collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(argument: &str) -> (String, String, AnchorTrust) {
        let anchor = parse_inline_anchor(argument);
        assert_eq!(
            anchor.as_ref().ok().and_then(|a| a.source.as_deref()),
            Some("command_line")
        );
        anchor.map_or_else(
            |e| (e.0, String::new(), AnchorTrust::Context),
            |a| (a.field, a.value, a.trust),
        )
    }

    #[test]
    fn parses_inline_anchors() {
        use AnchorTrust::*;
        let cases = [
            ("full_name=Avery Stone", "full_name", "Avery Stone", Context),
            ("strong:domain=example.com", "domain", "example.com", Strong),
            ("context:location=Lisbon", "location", "Lisbon", Context),
            (
                "VERIFIED:email=Avery@Example.com",
                "email",
                "Avery@Example.com",
                Verified,
            ),
            ("roles=Éthical Hacker", "roles", "Éthical Hacker", Context),
            (
                "description=Founder, researcher = builder",
                "description",
                "Founder, researcher = builder",
                Context,
            ),
        ];
        for (argument, field, value, trust) in cases {
            assert_eq!(
                parsed(argument),
                (field.into(), value.into(), trust),
                "{argument}"
            );
        }
    }

    #[test]
    fn rejects_malformed_anchors() {
        let cases = [
            ("full_name", "FIELD=VALUE"),
            ("=Avery", "field must not be empty"),
            ("roles=", "value must not be empty"),
            (
                "trusted:email=avery@example.com",
                "unsupported anchor trust 'trusted'",
            ),
            ("roles=[Ethical Hacker, Pentester]", "repeat --anchor"),
            (":email=x", "unsupported anchor trust ''"),
            ("strong: =x", "anchor field must not be empty"),
        ];
        for (argument, message) in cases {
            let error = parse_inline_anchor(argument)
                .err()
                .map(|e| e.0)
                .unwrap_or_default();
            assert!(error.contains(message), "{argument}: {error}");
        }
    }

    #[test]
    fn deduplicates_promotes_and_is_deterministic() {
        let anchor = |field: &str, value: &str, trust| {
            IdentityAnchor::new(field, value, trust, Some("command_line".into()))
                .unwrap_or_else(|_| unreachable!())
        };
        let parse =
            |argument: &str| parse_inline_anchor(argument).unwrap_or_else(|_| unreachable!());
        let anchors = vec![
            anchor("email", "Avery@Example.com", AnchorTrust::Verified),
            anchor("role", "Pentester", AnchorTrust::Context),
            parse("email=avery@example.COM"),
            parse("strong:roles=Pentester"),
            parse("roles=Wildlife Rescue Volunteer"),
        ];
        let first = build_investigation_context(&anchors).unwrap_or_default();
        let reversed: Vec<_> = anchors.iter().rev().cloned().collect();
        let second = build_investigation_context(&reversed).unwrap_or_default();
        assert_eq!(first, second);
        assert_eq!(first.anchors.len(), 3);
        let find = |field: &str, value: &str| {
            first
                .anchors
                .iter()
                .find(|a| a.field == field && a.value == value)
                .map(|a| a.trust)
        };
        assert_eq!(
            find("email", "Avery@Example.com"),
            Some(AnchorTrust::Verified)
        );
        assert_eq!(find("roles", "Pentester"), Some(AnchorTrust::Strong));
    }

    #[test]
    fn trust_decides_whether_an_anchor_can_create_a_target() {
        let context = |argument: &str| InvestigationContext {
            anchors: parse_inline_anchor(argument).into_iter().collect(),
        };
        let plain = context("roles=Pentester");
        assert!(!plain.has_trusted_anchor());
        assert!(plain.has_anchors());
        for trust in ["strong", "verified"] {
            assert!(context(&format!("{trust}:email=avery@example.com")).has_trusted_anchor());
        }
    }
}
