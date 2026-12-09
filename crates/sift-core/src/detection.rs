//! Two-sided detection (port of `detection.py`).
//!
//! Decides whether a username exists on a site from a two-sided rule: what a
//! hit looks like (`exists`) and what a miss looks like (`missing`), each a
//! status code plus an optional response marker.
//!
//! The legacy manifest could only describe absence, so CLAIMED was the default
//! and any 2xx counted as a hit. That makes a soft-404 -- a "no such user" page
//! served with 200 -- indistinguishable from a real profile, and makes a stale
//! rule indistinguishable from a found account. Both sides being recorded is
//! what lets this module refuse to guess: a response matching neither side is
//! reported as undecided, not quietly upgraded to a hit.
//!
//! Two ranking decisions are load-bearing:
//!
//! * **A marker outranks a status code.** Codes are noisy in ways unrelated to
//!   the account -- CDNs, rate limiters, and WAFs all rewrite them -- while a
//!   marker is chosen to be specific to the site's profile page.
//! * **Contradiction is not evidence.** When the two sides disagree, or when
//!   nothing matches at all, the answer is undecided. Signals that cancel out
//!   must not average into a verdict.
//!
//! One asymmetry follows from those and is worth stating outright, because the
//! two cases look alike and resolve differently. A missing hit-marker means
//! *absence* when the rule's two codes are identical -- the author recorded
//! that the code carries no information, so the marker is the only
//! discriminator. The same missing marker means *undecided* when the code
//! matched `exists`, because there the code is a real second signal and it
//! disagrees. That second case is the soft-404 the legacy model reported as a
//! hit.
//!
//! Pure: no I/O. Everything decided here is reproducible from a status code
//! and a response body. The `reason` strings are stored in the database and
//! asserted on by tests, so they match the Python text byte for byte --
//! including `None` where Python formats a missing code.

use std::fmt;

use serde::{Deserialize, Serialize};

/// How much of the rule actually matched.
///
/// Orthogonal to the status: the status says what was decided, the confidence
/// says how much agreed. Downstream consumers use it to weight evidence rather
/// than treating every CLAIMED as equally true.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QueryConfidence {
    /// Code and marker agree.
    #[serde(rename = "Confirmed")]
    Confirmed,
    /// One signal matched, nothing contradicted it.
    #[serde(rename = "Probable")]
    Probable,
    /// Signals disagree, or nothing matched.
    #[serde(rename = "Ambiguous")]
    Ambiguous,
}

impl QueryConfidence {
    /// Every confidence, in the order Python's enum declares them. The bridge
    /// passes the index into this array, not the string.
    pub const ALL: [Self; 3] = [Self::Confirmed, Self::Probable, Self::Ambiguous];

    /// The stored value, identical to Python's `QueryConfidence.X.value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "Confirmed",
            Self::Probable => "Probable",
            Self::Ambiguous => "Ambiguous",
        }
    }

    /// Position in [`Self::ALL`].
    pub const fn index(self) -> u8 {
        match self {
            Self::Confirmed => 0,
            Self::Probable => 1,
            Self::Ambiguous => 2,
        }
    }
}

impl fmt::Display for QueryConfidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The outcome of evaluating one rule against one response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    /// `None` means undecided.
    pub exists: Option<bool>,
    /// How much of the rule agreed.
    pub confidence: QueryConfidence,
    /// Why, in the exact words Python uses.
    pub reason: String,
}

impl Verdict {
    fn new(exists: Option<bool>, confidence: QueryConfidence, reason: impl Into<String>) -> Self {
        Self {
            exists,
            confidence,
            reason: reason.into(),
        }
    }

    /// Whether a decision was reached at all.
    pub const fn is_decided(&self) -> bool {
        self.exists.is_some()
    }
}

/// One side of a rule: the status code and the marker that side expects.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleSide {
    /// Expected status code. `None` when the rule does not give one.
    #[serde(default)]
    pub code: Option<i64>,
    /// Expected marker, a plain substring. Empty means the side is code-only.
    #[serde(default)]
    pub string: String,
}

/// A two-sided detection rule: the `detection` block the WMN adapter writes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    /// What a hit looks like.
    #[serde(default)]
    pub exists: RuleSide,
    /// What a miss looks like.
    #[serde(default)]
    pub missing: RuleSide,
}

/// Codes whose response did not deliver the resource, so nothing in the body
/// describes the account -- a block page, challenge, or auth wall can still
/// contain a string the rule treats as a hit marker. Never read a hit out of
/// one unless the rule explicitly expects that code.
pub const NON_CONTENT_CODES: [i64; 9] = [401, 403, 407, 429, 451, 500, 502, 503, 504];

/// 404 and 410 are the web's unambiguous statement that a resource is not
/// there, and no entry in the dataset treats either as a hit. They outrank a
/// marker match, unlike an ordinary code disagreement: a generic marker such
/// as 'username' or 'Timeline' will match somewhere in a large 404 page, which
/// is how a site that correctly reports nothing still gets read as a hit.
pub const ABSENCE_CODES: [i64; 2] = [404, 410];

/// A code the way Python's f-strings print `int | None`.
struct PyCode(Option<i64>);

impl fmt::Display for PyCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(code) => write!(f, "{code}"),
            None => f.write_str("None"),
        }
    }
}

fn is_in(code: Option<i64>, set: &[i64]) -> bool {
    code.is_some_and(|code| set.contains(&code))
}

/// Whether a marker is present in a body.
///
/// `None` when the check could not be run -- an empty marker (the rule is
/// code-only) or a body that could not be read. Callers must distinguish
/// "marker absent" from "could not look", because only the first is evidence,
/// and must further distinguish "rule has no marker" from "marker unchecked":
/// trusting a status code is right in the first case and wrong in the second.
fn signature_matches(marker: &str, body: Option<&str>) -> Option<bool> {
    if marker.is_empty() {
        return None;
    }
    match body {
        None | Some("") => None,
        // memmem rather than `str::contains`: bodies run to megabytes and
        // std's Two-Way search measured ~3x slower than CPython's `in` there.
        // Byte search is exact for UTF-8: a valid needle can only match at a
        // character boundary.
        Some(body) => Some(memchr::memmem::find(body.as_bytes(), marker.as_bytes()).is_some()),
    }
}

/// Evaluate a two-sided detection rule against a response.
pub fn evaluate(rule: &Rule, status_code: Option<i64>, body: Option<&str>) -> Verdict {
    use QueryConfidence::{Ambiguous, Confirmed, Probable};

    let exists_code = rule.exists.code;
    let missing_code = rule.missing.code;
    let status = PyCode(status_code);

    // `status_code is not None and status_code == exists_code`.
    let code_says_exists = status_code.is_some() && status_code == exists_code;
    let code_says_missing = status_code.is_some() && status_code == missing_code;

    // Checked before any marker, because the point is that the body is not
    // evidence at all: a response that did not deliver the resource is a block
    // page, challenge or auth wall, and those can contain the very string the
    // rule treats as a hit marker. A rule that expects the code is honoured --
    // some APIs genuinely answer 403 or 400 for a name that is taken.
    if is_in(status_code, &NON_CONTENT_CODES)
        && status_code != exists_code
        && status_code != missing_code
    {
        return Verdict::new(
            None,
            Ambiguous,
            format!("status {status} did not deliver the resource; body is not evidence"),
        );
    }

    let hit_marker = rule.exists.string.as_str();
    let miss_marker = rule.missing.string.as_str();
    let marker_says_exists = signature_matches(hit_marker, body);
    let marker_says_missing = signature_matches(miss_marker, body);

    // The one place a status code outranks a marker. It earns the exception by
    // being unambiguous where other codes are not: a 500 or a 403 says nothing
    // about whether the account exists, but a 404 says exactly that it does
    // not. Unlike the non-content codes above, the body here is the site's
    // real not-found page, so its miss marker is still worth reading -- it is
    // what separates a confirmed absence from a merely probable one.
    if is_in(status_code, &ABSENCE_CODES) && !is_in(exists_code, &ABSENCE_CODES) {
        // CONFIRMED means the same thing here as everywhere else: the code and
        // the marker both said so. An unread body is not agreement.
        let confirmed = code_says_missing && marker_says_missing == Some(true);
        return Verdict::new(
            Some(false),
            if confirmed { Confirmed } else { Probable },
            format!("status {status} means the resource is not there"),
        );
    }

    // Both markers present. Usually a stale rule -- but when one marker is a
    // substring of the other, the shorter match is an artifact of the longer
    // one, not independent evidence. Three dataset entries are written this
    // way (Udemy, Taringa, Independent academia), and reading them as
    // contradictory would make those sites permanently undecidable. The longer
    // marker is strictly more specific, so it wins.
    if marker_says_exists == Some(true) && marker_says_missing == Some(true) {
        if miss_marker.contains(hit_marker) {
            return Verdict::new(
                Some(false),
                Probable,
                "miss marker subsumes the hit marker; the longer match is more specific",
            );
        }
        if hit_marker.contains(miss_marker) {
            return Verdict::new(
                Some(true),
                Probable,
                "hit marker subsumes the miss marker; the longer match is more specific",
            );
        }
        return Verdict::new(
            None,
            Ambiguous,
            "both the hit and miss markers matched; the rule is stale",
        );
    }

    // Marker evidence first: it is specific to the site, codes are not.
    if marker_says_exists == Some(true) {
        if code_says_exists {
            return Verdict::new(Some(true), Confirmed, "marker and status code agree");
        }
        return Verdict::new(
            Some(true),
            Probable,
            format!(
                "hit marker matched but status was {status}, not {}",
                PyCode(exists_code)
            ),
        );
    }

    if marker_says_missing == Some(true) {
        if code_says_missing {
            return Verdict::new(Some(false), Confirmed, "marker and status code agree");
        }
        return Verdict::new(
            Some(false),
            Probable,
            format!(
                "miss marker matched but status was {status}, not {}",
                PyCode(missing_code)
            ),
        );
    }

    // No marker matched. Either the rule is code-only, the body was unreadable,
    // or the markers are genuinely absent -- and those mean different things.
    let hit_marker_checked = marker_says_exists.is_some();
    let miss_marker_checked = marker_says_missing.is_some();

    // "The rule defines a marker" is not the same as "the marker was checked".
    // When a rule has a hit marker but the body never arrived, the
    // discriminating test did not run, and the status code alone must not
    // stand in for it.
    let rule_defines_hit_marker = !hit_marker.is_empty();

    if code_says_exists && code_says_missing {
        // The rule's own author recorded that the status code carries no
        // information here (176 dataset entries look like this). The hit
        // marker is therefore the sole discriminator, and its checked absence
        // is evidence of absence -- not the two-signal contradiction below.
        if hit_marker_checked {
            return Verdict::new(
                Some(false),
                Probable,
                "status code cannot discriminate; the hit marker is absent",
            );
        }
        return Verdict::new(
            None,
            Ambiguous,
            "hit and miss share a status code with no distinguishing marker",
        );
    }

    if code_says_exists {
        if hit_marker_checked {
            // The exact false positive the legacy model produced: the status
            // says yes, the page does not. A soft-404 looks precisely like this.
            return Verdict::new(
                None,
                Ambiguous,
                format!("status {status} matched but the hit marker was absent"),
            );
        }
        if rule_defines_hit_marker {
            // The rule has a discriminator and it never got to run. Reddit
            // returns 200 with an empty body for names that do not exist, so
            // trusting the code here manufactures a hit out of nothing.
            return Verdict::new(
                None,
                Ambiguous,
                format!(
                    "status {status} matched but the body was empty, \
                     so the hit marker could not be checked"
                ),
            );
        }
        return Verdict::new(
            Some(true),
            Probable,
            "status code matched; rule has no marker to confirm",
        );
    }

    if code_says_missing {
        // Deliberately more permissive than the hit side. A miss code is
        // almost always a 404 or a redirect, which is strong evidence on its
        // own, and the two errors are not equally costly: a fabricated account
        // in an investigation is far worse than a missed one.
        if miss_marker_checked {
            return Verdict::new(
                Some(false),
                Probable,
                format!("status {status} matched but the miss marker was absent"),
            );
        }
        return Verdict::new(
            Some(false),
            Probable,
            "status code matched; rule has no marker to confirm",
        );
    }

    Verdict::new(
        None,
        Ambiguous,
        format!(
            "status {status} matched neither {} nor {}, and no marker matched",
            PyCode(exists_code),
            PyCode(missing_code)
        ),
    )
}

/// Whether a verdict indicates the site rule needs updating.
///
/// An undecided verdict means the response looked like neither branch of the
/// rule. Counted per site across scans, that is how dataset rot surfaces -- a
/// distinction the legacy negative-only model could not draw, because a broken
/// rule and a found account produced the same output.
pub const fn is_rule_stale(verdict: &Verdict) -> bool {
    !verdict.is_decided()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(e_code: i64, e_string: &str, m_code: i64, m_string: &str) -> Rule {
        Rule {
            exists: RuleSide {
                code: Some(e_code),
                string: e_string.into(),
            },
            missing: RuleSide {
                code: Some(m_code),
                string: m_string.into(),
            },
        }
    }

    #[test]
    fn marker_and_code_agree() {
        let verdict = evaluate(&rule(200, "hit", 404, "miss"), Some(200), Some("a hit"));
        assert_eq!(verdict.exists, Some(true));
        assert_eq!(verdict.confidence, QueryConfidence::Confirmed);
        assert_eq!(verdict.reason, "marker and status code agree");
    }

    #[test]
    fn missing_codes_print_as_python_none() {
        let verdict = evaluate(&Rule::default(), None, None);
        assert_eq!(
            verdict.reason,
            "status None matched neither None nor None, and no marker matched"
        );
        assert!(is_rule_stale(&verdict));
    }

    #[test]
    fn non_content_code_is_not_evidence_unless_expected() {
        let verdict = evaluate(&rule(200, "hit", 404, ""), Some(403), Some("hit"));
        assert_eq!(verdict.exists, None);
        let expected = evaluate(&rule(403, "", 404, ""), Some(403), None);
        assert_eq!(expected.exists, Some(true));
    }

    #[test]
    fn absence_code_outranks_a_marker() {
        let verdict = evaluate(
            &rule(200, "user", 404, "gone"),
            Some(404),
            Some("user gone"),
        );
        assert_eq!(verdict.exists, Some(false));
        assert_eq!(verdict.confidence, QueryConfidence::Confirmed);
        assert_eq!(verdict.reason, "status 404 means the resource is not there");
    }

    #[test]
    fn empty_body_never_confirms_a_marker_rule() {
        let verdict = evaluate(&rule(200, "hit", 404, ""), Some(200), Some(""));
        assert_eq!(verdict.exists, None);
        assert_eq!(
            verdict.reason,
            "status 200 matched but the body was empty, so the hit marker could not be checked"
        );
    }

    #[test]
    fn rule_deserialises_from_the_adapter_shape() {
        let parsed: Result<Rule, _> = serde_json::from_str(
            r#"{"exists": {"code": 200, "string": "x"}, "missing": {"code": 404, "string": ""}}"#,
        );
        assert_eq!(parsed.ok(), Some(rule(200, "x", 404, "")));
    }
}
