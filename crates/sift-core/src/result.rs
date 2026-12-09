//! What one site check concluded (port of `result.py`).
//!
//! Not bridged: these are plain data types with no logic worth crossing the
//! FFI for. Python keeps its own `QueryStatus` and `QueryResult` classes until
//! the code that builds them is ported; this is the Rust side of the same
//! vocabulary, and its string forms are the ones the database stores.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::detection::QueryConfidence;

/// Whether a username was found on a site.
///
/// The string forms (`"Claimed"`, `"WAF"`, ...) are persisted in the
/// `results.status` column, so they are part of the storage format and must
/// never change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QueryStatus {
    /// Username detected.
    #[serde(rename = "Claimed")]
    Claimed,
    /// Username not detected.
    #[serde(rename = "Available")]
    Available,
    /// An error occurred while trying to detect the username.
    #[serde(rename = "Unknown")]
    Unknown,
    /// The username is not allowable on this site.
    #[serde(rename = "Illegal")]
    Illegal,
    /// The request was blocked by a WAF (e.g. Cloudflare).
    #[serde(rename = "WAF")]
    Waf,
}

impl QueryStatus {
    /// Every status, in the order Python's enum declares them.
    pub const ALL: [Self; 5] = [
        Self::Claimed,
        Self::Available,
        Self::Unknown,
        Self::Illegal,
        Self::Waf,
    ];

    /// The stored value, identical to Python's `QueryStatus.X.value`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claimed => "Claimed",
            Self::Available => "Available",
            Self::Unknown => "Unknown",
            Self::Illegal => "Illegal",
            Self::Waf => "WAF",
        }
    }
}

impl fmt::Display for QueryStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the stored status values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0:?} is not a valid QueryStatus")]
pub struct UnknownStatus(pub String);

impl FromStr for QueryStatus {
    type Err = UnknownStatus;

    /// Exact match on the stored value, as `QueryStatus(value)` is in Python.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == value)
            .ok_or_else(|| UnknownStatus(value.to_owned()))
    }
}

/// The result of checking one username on one site.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryResult {
    /// The username the query was about.
    pub username: String,
    /// Which site was checked.
    pub site_name: String,
    /// Where the username's profile would be. The account may not exist; this
    /// is only what the URL would be if it did.
    pub site_url_user: String,
    /// What was decided.
    pub status: QueryStatus,
    /// Seconds the query took.
    pub query_time: Option<f64>,
    /// Extra context, for example which error occurred.
    pub context: Option<String>,
    /// How much of the site rule actually matched. Orthogonal to `status`: the
    /// status is what was decided, the confidence is how much agreed, which
    /// lets consumers weight evidence rather than treating every hit as
    /// equally true.
    pub confidence: Option<QueryConfidence>,
}

impl fmt::Display for QueryResult {
    /// The status, with the context in parentheses when there is one.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.context {
            Some(context) => write!(f, "{} ({context})", self.status),
            None => write!(f, "{}", self.status),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(context: Option<&str>) -> QueryResult {
        QueryResult {
            username: "alice".into(),
            site_name: "Example".into(),
            site_url_user: "https://example.com/alice".into(),
            status: QueryStatus::Claimed,
            query_time: None,
            context: context.map(str::to_owned),
            confidence: None,
        }
    }

    #[test]
    fn stored_values_match_python() {
        let values: Vec<_> = QueryStatus::ALL.iter().map(|s| s.to_string()).collect();
        assert_eq!(
            values,
            ["Claimed", "Available", "Unknown", "Illegal", "WAF"]
        );
        for status in QueryStatus::ALL {
            assert_eq!(status.as_str().parse::<QueryStatus>(), Ok(status));
        }
        assert!("claimed".parse::<QueryStatus>().is_err());
        assert_eq!(
            serde_json::to_string(&QueryStatus::Waf).ok().as_deref(),
            Some("\"WAF\"")
        );
    }

    #[test]
    fn display_appends_context() {
        assert_eq!(result(None).to_string(), "Claimed");
        assert_eq!(result(Some("timed out")).to_string(), "Claimed (timed out)");
        // An empty context is still context: Python checks `is not None`.
        assert_eq!(result(Some("")).to_string(), "Claimed ()");
    }
}
