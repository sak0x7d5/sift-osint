//! WhatsMyName manifest adapter (port of `wmn_adapter.py`).
//!
//! Normalises the WhatsMyName (WMN) dataset into the internal site record
//! shape used throughout the scan pipeline.
//!
//! WMN is a two-sided dataset: every entry describes both what a *hit* looks
//! like (`e_code` + `e_string`) and what a *miss* looks like (`m_code` +
//! `m_string`). That is the property this project adopted it for. The legacy
//! manifest could only describe absence, so "the user exists" and "our rule is
//! stale" produced identical output; with both sides recorded, a response
//! matching neither is an honest UNKNOWN rather than a silent false positive.
//!
//! The adapter is deliberately total: a malformed or structurally undecidable
//! entry is rejected and reported, never raised. One bad site rule must not
//! cost the caller all the others.
//!
//! # Exactness, and the `Unsupported` outcome
//!
//! The Python adapter runs on whatever `json.load` produced, and Python's
//! operators are defined for every type -- `"{account}" in some_list` is a
//! membership test, `list("abc")` splits a string into characters, `True` is
//! an `int`. Reproducing all of that would mean porting Python's object model.
//! Instead [`adapt_entry`] is exact for the shapes the WMN schema allows
//! (strings, integer codes, string arrays, string-to-string header objects)
//! and returns [`EntryOutcome::Unsupported`] for anything else. The Python
//! bridge hands such an entry back to the Python adapter, so behaviour is
//! identical everywhere; a pure-Rust caller gets a rejection that names the
//! odd field instead. The bundled manifest has no such entry (a test checks).
//!
//! Upstream dataset: <https://github.com/WebBreacher/WhatsMyName>, licensed
//! CC BY-SA 4.0 (c) Micah Hoffman. The vendored copy in the Python package's
//! `resources/` is kept byte-for-byte intact, license block included -- see
//! NOTICE.md. It is read from there, never copied into this crate.

use std::fmt;
use std::path::Path;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::detection::{Rule, RuleSide};
use crate::pyurl;

/// The raw dataset, for the scheduled refresh workflow. Nothing in the scan
/// path reaches for the network.
pub const WMN_MANIFEST_URL: &str =
    "https://raw.githubusercontent.com/WebBreacher/WhatsMyName/main/wmn-data.json";

/// WMN spells its username placeholder differently to the legacy manifest.
/// No entry in the dataset contains a bare "{}", so the substitution is
/// unambiguous.
pub const WMN_PLACEHOLDER: &str = "{account}";
/// The placeholder the rest of the pipeline substitutes.
pub const INTERNAL_PLACEHOLDER: &str = "{}";

/// WMN carries NSFW as a category value rather than a boolean flag.
pub const NSFW_CATEGORY: &str = "xx NSFW xx";

/// Keys every entry must have, in the order a rejection lists them.
pub const REQUIRED_KEYS: [&str; 8] = [
    "name",
    "uri_check",
    "e_code",
    "e_string",
    "m_string",
    "m_code",
    "known",
    "cat",
];

/// The bundled manifest, compiled in from the Python package's copy so there
/// is still exactly one file on disk.
#[cfg(feature = "bundled-manifest")]
pub const BUNDLED_WMN_MANIFEST: &str = include_str!("../../../sift_osint/resources/wmn-data.json");

/// A site rule that could not be adapted, and why.
///
/// Collected rather than raised so that callers can surface dataset rot
/// without losing the entries that are still good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WmnRejection {
    /// The entry's name, `<unnamed>` or `<malformed>`.
    pub name: String,
    /// Why it was rejected, in Python's words.
    pub reason: String,
}

impl WmnRejection {
    fn new(name: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            reason: reason.into(),
        }
    }
}

impl fmt::Display for WmnRejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.reason)
    }
}

/// How a site is probed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RequestMethod {
    /// Probe with a GET of the check URL.
    #[serde(rename = "GET")]
    Get,
    /// Probe with a POST of `request_payload`.
    #[serde(rename = "POST")]
    Post,
}

/// Which fetch path a site wants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// A plain HTTP request.
    Api,
    /// The stealth browser.
    Browser,
}

impl Transport {
    /// `"api"` or `"browser"`, as Python returns them.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Browser => "browser",
        }
    }
}

/// One adapted site, in the internal record shape.
///
/// Field order is the order Python builds the dict in, so serialising one
/// gives the same JSON the Python adapter's record does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SiteRecord {
    /// The URL detection fetches, with `{}` for the username.
    pub url: String,
    /// The human-facing profile URL. Detection uses `url`, content extraction
    /// this one -- keeping them apart is what lets an expensive page render
    /// happen only on a confirmed hit.
    #[serde(rename = "urlProfile")]
    pub url_profile: String,
    /// The site's home URL.
    #[serde(rename = "urlMain")]
    pub url_main: String,
    /// A username known to exist, the first of `known`.
    pub username_claimed: String,
    /// Every username known to exist.
    pub known: Vec<String>,
    /// WMN's category.
    pub category: String,
    /// Whether the category is the NSFW one.
    #[serde(rename = "isNSFW")]
    pub is_nsfw: bool,
    /// GET, or POST when the entry has a body.
    pub request_method: RequestMethod,
    /// The two-sided rule `detection::evaluate` reads.
    pub detection: Rule,
    /// The POST body, with `{}` for the username.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_payload: Option<String>,
    /// Request headers the site needs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub headers: Option<IndexMap<String, String>>,
    /// Characters the site silently drops from usernames.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_bad_char: Option<String>,
    /// Anti-automation measures the dataset knows about up front. Lets the
    /// engine reserve the stealth browser for targets that need it instead of
    /// discovering the block after the fact via response fingerprinting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub protection: Option<Vec<String>>,
}

/// What adapting one entry produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EntryOutcome {
    /// A usable site.
    Adapted(Box<SiteRecord>),
    /// Rejected, with Python's reason text.
    Rejected(String),
    /// The entry uses a value shape this port does not model; the text says
    /// which. The Python bridge re-runs such an entry through Python.
    Unsupported(String),
}

/// A manifest-level failure: the input is not a WMN manifest at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    /// No `sites` array.
    #[error("WMN manifest has no 'sites' array")]
    NoSitesArray,
    /// The file is not there.
    #[error("Problem while attempting to access data file '{0}'.")]
    NotFound(String),
    /// The file is not valid JSON. The parser's message is serde's, not
    /// Python's `json` module's.
    #[error("Problem parsing json contents at '{path}':  {message}.")]
    Parse {
        /// The file.
        path: String,
        /// What the parser said.
        message: String,
    },
    /// Any other I/O failure reading the file.
    #[error("{0}")]
    Io(String),
}

/// The usable sites, in manifest order, and what was rejected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdaptedManifest {
    /// `{site_name: record}`.
    pub sites: IndexMap<String, SiteRecord>,
    /// Entries that could not be adapted.
    pub rejected: Vec<WmnRejection>,
}

/// Python truthiness of an optional JSON value (`None` is a missing key).
pub(crate) fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|n| n != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(items)) => !items.is_empty(),
        Some(Value::Object(map)) => !map.is_empty(),
    }
}

fn to_internal_placeholder(template: &str) -> String {
    template.replace(WMN_PLACEHOLDER, INTERNAL_PLACEHOLDER)
}

/// Derive a site home URL from a check or profile URL.
///
/// A URL without both a scheme and a netloc comes back unchanged. A netloc
/// Python's `urlsplit` would refuse is reported as `Err` for the caller to
/// treat as unsupported.
fn site_origin(url: &str) -> Result<String, pyurl::UrlError> {
    let parts = pyurl::urlsplit(url)?;
    if parts.scheme.is_empty() || parts.netloc.is_empty() {
        return Ok(url.to_owned());
    }
    Ok(format!("{}://{}/", parts.scheme, parts.netloc))
}

/// Drop characters a site refuses to accept in a username.
///
/// WMN records these per site (`strip_bad_char`) because the site itself
/// silently discards them -- "john.doe" and "johndoe" are the same account on
/// those targets, so probing the literal string yields a false negative.
pub fn normalize_username(username: &str, strip_bad_char: Option<&str>) -> String {
    match strip_bad_char {
        None | Some("") => username.to_owned(),
        Some(bad) => username.chars().filter(|c| !bad.contains(*c)).collect(),
    }
}

/// Choose the API or the browser transport for a site record.
///
/// The browser is the default because it is the thing that actually works. A
/// plain HTTP request runs no JavaScript, so a client-rendered profile arrives
/// without the marker the rule looks for, and a site that answers with a
/// login wall can serve the rule's *miss* marker inside it -- Instagram
/// reports a confident absence for a real account that way, and Threads
/// reports nothing at all.
///
/// A POST is the one case the browser genuinely cannot cover, because
/// `page.goto` only issues GETs. Those 22 entries, and only those, take the
/// API transport.
///
/// An earlier version routed on `uri_pretty`, treating its presence as proof
/// that `uri_check` was a JSON API worth fetching cheaply. That heuristic was
/// wrong often enough to matter: plenty of entries set `uri_pretty` on what is
/// still a client-rendered HTML page. Trading the stealth browser -- the whole
/// point of this fetch layer -- for a faster request on 170 sites was buying
/// throughput with accuracy.
pub fn preferred_transport(record: &SiteRecord) -> Transport {
    match record.request_method {
        RequestMethod::Post => Transport::Api,
        RequestMethod::Get => Transport::Browser,
    }
}

/// [`preferred_transport`] for a record held as JSON, as Python's
/// `record.get("request_method") == "POST"` reads it.
pub fn preferred_transport_for_value(record: &Value) -> Transport {
    match record.get("request_method") {
        Some(Value::String(method)) if method == "POST" => Transport::Api,
        _ => Transport::Browser,
    }
}

/// How `isinstance(value, int)` would see a status code.
enum CodeKind {
    Int(i64),
    NotInt,
    /// A bool (an `int` in Python) or an integer too wide for i64.
    Unsupported,
}

fn code_kind(value: &Value) -> CodeKind {
    match value {
        Value::Number(number) if number.is_i64() => {
            number.as_i64().map_or(CodeKind::Unsupported, CodeKind::Int)
        }
        Value::Number(number) if number.is_u64() => CodeKind::Unsupported,
        Value::Bool(_) => CodeKind::Unsupported,
        _ => CodeKind::NotInt,
    }
}

fn string_field(value: &Value, field: &str) -> Result<String, String> {
    match value {
        Value::String(text) => Ok(text.clone()),
        _ => Err(format!("{field} is not a string")),
    }
}

fn string_list(value: &Value, field: &str) -> Result<Vec<String>, String> {
    let Value::Array(items) = value else {
        return Err(format!("{field} is not an array"));
    };
    items
        .iter()
        .map(|item| match item {
            Value::String(text) => Ok(text.clone()),
            _ => Err(format!("{field} holds a non-string")),
        })
        .collect()
}

/// The validation half of [`adapt_entry`]: a rejection reason, an
/// unsupported shape, or the two integer codes when the entry is usable.
fn validate(entry: &Map<String, Value>) -> Result<(i64, i64), EntryOutcome> {
    let missing: Vec<&str> = REQUIRED_KEYS
        .into_iter()
        .filter(|key| !entry.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        return Err(EntryOutcome::Rejected(format!(
            "missing required field(s): {}",
            missing.join(", ")
        )));
    }

    if entry.get("valid") == Some(&Value::Bool(false)) {
        return Err(EntryOutcome::Rejected("marked valid=false upstream".into()));
    }

    let unsupported = |detail: String| EntryOutcome::Unsupported(detail);
    let post_body = entry.get("post_body");
    let has_post_body = truthy(post_body);
    let uri_check = string_field(&entry["uri_check"], "uri_check").map_err(unsupported)?;
    if !uri_check.contains(WMN_PLACEHOLDER) && !has_post_body {
        return Err(EntryOutcome::Rejected(format!(
            "no {WMN_PLACEHOLDER} placeholder in uri_check and no post_body"
        )));
    }

    if has_post_body {
        let body = post_body
            .map(|body| string_field(body, "post_body"))
            .transpose()
            .map_err(unsupported)?
            .unwrap_or_default();
        if !body.contains(WMN_PLACEHOLDER) {
            return Err(EntryOutcome::Rejected(format!(
                "post_body has no {WMN_PLACEHOLDER} placeholder"
            )));
        }
        if !truthy(entry.get("headers")) {
            return Err(EntryOutcome::Rejected("post_body without headers".into()));
        }
    }

    // `not isinstance(e_code, int) or not isinstance(m_code, int)`, left to
    // right: a non-integer e_code rejects whatever m_code is.
    let non_integer = || EntryOutcome::Rejected("non-integer status code".into());
    let e_code = match code_kind(&entry["e_code"]) {
        CodeKind::Int(code) => code,
        CodeKind::NotInt => return Err(non_integer()),
        CodeKind::Unsupported => return Err(unsupported("e_code is a bool or too wide".into())),
    };
    let m_code = match code_kind(&entry["m_code"]) {
        CodeKind::Int(code) => code,
        CodeKind::NotInt => return Err(non_integer()),
        CodeKind::Unsupported => return Err(unsupported("m_code is a bool or too wide".into())),
    };

    if !truthy(entry.get("known")) {
        return Err(EntryOutcome::Rejected(
            "no known usernames to validate against".into(),
        ));
    }

    // The whole point of the migration: a rule must be able to tell a hit from
    // a miss. Identical codes with no distinguishing string can only guess.
    if !truthy(entry.get("e_string")) && e_code == m_code {
        return Err(EntryOutcome::Rejected(
            "undecidable: no e_string and e_code == m_code".into(),
        ));
    }

    Ok((e_code, m_code))
}

fn build(entry: &Map<String, Value>, e_code: i64, m_code: i64) -> Result<SiteRecord, String> {
    let uri_check = string_field(&entry["uri_check"], "uri_check")?;
    let check_url = to_internal_placeholder(&uri_check);

    // uri_pretty is the human-facing profile; uri_check may be an API endpoint.
    let pretty = if truthy(entry.get("uri_pretty")) {
        Some(string_field(&entry["uri_pretty"], "uri_pretty")?)
    } else {
        None
    };
    let url_profile = pretty
        .as_deref()
        .map_or_else(|| check_url.clone(), to_internal_placeholder);
    let url_main = site_origin(pretty.as_deref().unwrap_or(&uri_check))
        .map_err(|error| format!("urlsplit refused the URL: {error}"))?;

    let known = string_list(&entry["known"], "known")?;
    let username_claimed = known.first().cloned().ok_or("known is empty")?;
    let category = string_field(&entry["cat"], "cat")?;
    let has_post_body = truthy(entry.get("post_body"));

    let request_payload = if has_post_body {
        Some(to_internal_placeholder(&string_field(
            &entry["post_body"],
            "post_body",
        )?))
    } else {
        None
    };
    let headers = if truthy(entry.get("headers")) {
        let Value::Object(map) = &entry["headers"] else {
            return Err("headers is not an object".into());
        };
        let mut headers = IndexMap::with_capacity(map.len());
        for (key, value) in map {
            headers.insert(key.clone(), string_field(value, "a header value")?);
        }
        Some(headers)
    } else {
        None
    };
    let strip_bad_char = if truthy(entry.get("strip_bad_char")) {
        Some(string_field(&entry["strip_bad_char"], "strip_bad_char")?)
    } else {
        None
    };
    let protection = if truthy(entry.get("protection")) {
        Some(string_list(&entry["protection"], "protection")?)
    } else {
        None
    };

    Ok(SiteRecord {
        url: check_url,
        url_profile,
        url_main,
        username_claimed,
        known,
        is_nsfw: category == NSFW_CATEGORY,
        category,
        request_method: if has_post_body {
            RequestMethod::Post
        } else {
            RequestMethod::Get
        },
        detection: Rule {
            exists: RuleSide {
                code: Some(e_code),
                string: string_field(&entry["e_string"], "e_string")?,
            },
            missing: RuleSide {
                code: Some(m_code),
                string: string_field(&entry["m_string"], "m_string")?,
            },
        },
        request_payload,
        headers,
        strip_bad_char,
        protection,
    })
}

/// Convert one WMN entry into an internal site record (`adapt_wmn_site`).
pub fn adapt_entry(entry: &Map<String, Value>) -> EntryOutcome {
    match validate(entry) {
        Err(outcome) => outcome,
        Ok((e_code, m_code)) => match build(entry, e_code, m_code) {
            Ok(record) => EntryOutcome::Adapted(Box::new(record)),
            Err(detail) => EntryOutcome::Unsupported(detail),
        },
    }
}

/// The name a rejection is filed under: `entry.get("name") or "<unnamed>"`.
/// `None` when the name is truthy but not a string, which only Python can
/// file faithfully.
pub fn entry_name(entry: &Map<String, Value>) -> Option<String> {
    let name = entry.get("name");
    if !truthy(name) {
        return Some("<unnamed>".into());
    }
    match name {
        Some(Value::String(name)) => Some(name.clone()),
        _ => None,
    }
}

/// Adapt a parsed WMN manifest into `{site_name: record}`.
///
/// Returns the usable sites alongside the entries that were rejected, so a
/// caller can report dataset rot without failing the scan. An entry this port
/// cannot model exactly (see the module docs) is rejected with a reason
/// starting `unsupported entry shape:`.
pub fn adapt_wmn_manifest(raw: &Value) -> Result<AdaptedManifest, ManifestError> {
    let Some(Value::Array(entries)) = raw.get("sites") else {
        return Err(ManifestError::NoSitesArray);
    };
    let mut manifest = AdaptedManifest::default();
    for entry in entries {
        let Value::Object(entry) = entry else {
            manifest
                .rejected
                .push(WmnRejection::new("<malformed>", "entry is not an object"));
            continue;
        };
        let name = entry_name(entry).unwrap_or_else(|| {
            entry
                .get("name")
                .map_or_else(String::new, ToString::to_string)
        });
        match adapt_entry(entry) {
            EntryOutcome::Adapted(record) => {
                if manifest.sites.contains_key(&name) {
                    manifest
                        .rejected
                        .push(WmnRejection::new(name, "duplicate site name"));
                } else {
                    manifest.sites.insert(name, *record);
                }
            }
            EntryOutcome::Rejected(reason) => {
                manifest.rejected.push(WmnRejection::new(name, reason));
            }
            EntryOutcome::Unsupported(detail) => {
                manifest.rejected.push(WmnRejection::new(
                    name,
                    format!("unsupported entry shape: {detail}"),
                ));
            }
        }
    }
    Ok(manifest)
}

/// Parse and adapt WMN manifest text. `label` names the source in errors.
pub fn adapt_wmn_text(text: &str, label: &str) -> Result<AdaptedManifest, ManifestError> {
    let raw: Value = serde_json::from_str(text).map_err(|error| ManifestError::Parse {
        path: label.to_owned(),
        message: error.to_string(),
    })?;
    adapt_wmn_manifest(&raw)
}

/// Load and adapt a WMN manifest from a local path.
pub fn load_wmn_manifest(path: &Path) -> Result<AdaptedManifest, ManifestError> {
    let label = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ManifestError::NotFound(label.clone())
        } else {
            ManifestError::Io(error.to_string())
        }
    })?;
    adapt_wmn_text(&text, &label)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn entry() -> Map<String, Value> {
        match json!({
            "name": "ExampleSite",
            "uri_check": "https://example.com/user/{account}",
            "e_code": 200,
            "e_string": "profile-header",
            "m_string": "not found",
            "m_code": 404,
            "known": ["alice", "bob"],
            "cat": "social",
        }) {
            Value::Object(map) => map,
            _ => Map::new(),
        }
    }

    fn adapted(entry: &Map<String, Value>) -> Option<SiteRecord> {
        match adapt_entry(entry) {
            EntryOutcome::Adapted(record) => Some(*record),
            _ => None,
        }
    }

    fn rejected(entry: &Map<String, Value>) -> String {
        match adapt_entry(entry) {
            EntryOutcome::Rejected(reason) => reason,
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn maps_core_fields() {
        let record = adapted(&entry());
        let record = record.as_ref();
        assert_eq!(
            record.map(|r| r.url.as_str()),
            Some("https://example.com/user/{}")
        );
        assert_eq!(
            record.map(|r| r.url_main.as_str()),
            Some("https://example.com/")
        );
        assert_eq!(record.map(|r| r.username_claimed.as_str()), Some("alice"));
        assert_eq!(record.map(|r| r.request_method), Some(RequestMethod::Get));
        assert_eq!(record.map(|r| r.url_profile == r.url), Some(true));
        assert_eq!(record.map(preferred_transport), Some(Transport::Browser));
    }

    #[test]
    fn pretty_url_separates_detection_from_extraction() {
        let mut entry = entry();
        entry.insert(
            "uri_check".into(),
            json!("https://example.com/api/exists?u={account}"),
        );
        entry.insert("uri_pretty".into(), json!("https://example.com/@{account}"));
        let record = adapted(&entry);
        assert_eq!(
            record.as_ref().map(|r| r.url_profile.as_str()),
            Some("https://example.com/@{}")
        );
    }

    #[test]
    fn post_body_becomes_payload() {
        let mut entry = entry();
        entry.insert("uri_check".into(), json!("https://example.com/api/check"));
        entry.insert("post_body".into(), json!("{\"username\":\"{account}\"}"));
        entry.insert(
            "headers".into(),
            json!({"Content-Type": "application/json"}),
        );
        let record = adapted(&entry);
        assert_eq!(
            record.as_ref().and_then(|r| r.request_payload.as_deref()),
            Some("{\"username\":\"{}\"}")
        );
        assert_eq!(
            record.as_ref().map(preferred_transport),
            Some(Transport::Api)
        );
    }

    #[test]
    fn rejections_use_python_text() {
        let mut missing = entry();
        missing.remove("name");
        missing.remove("cat");
        assert_eq!(rejected(&missing), "missing required field(s): name, cat");

        let mut undecidable = entry();
        undecidable.insert("e_string".into(), json!(""));
        undecidable.insert("m_code".into(), json!(200));
        assert_eq!(
            rejected(&undecidable),
            "undecidable: no e_string and e_code == m_code"
        );

        let mut static_url = entry();
        static_url.insert("uri_check".into(), json!("https://example.com/static"));
        assert_eq!(
            rejected(&static_url),
            "no {account} placeholder in uri_check and no post_body"
        );

        let mut non_int = entry();
        non_int.insert("e_code".into(), json!("200"));
        assert_eq!(rejected(&non_int), "non-integer status code");

        let mut float = entry();
        float.insert("m_code".into(), json!(404.0));
        assert_eq!(rejected(&float), "non-integer status code");

        let mut empty_known = entry();
        empty_known.insert("known".into(), json!([]));
        assert_eq!(
            rejected(&empty_known),
            "no known usernames to validate against"
        );

        let mut invalid = entry();
        invalid.insert("valid".into(), json!(false));
        assert_eq!(rejected(&invalid), "marked valid=false upstream");
    }

    #[test]
    fn odd_shapes_are_unsupported_not_guessed() {
        let mut bool_code = entry();
        bool_code.insert("e_code".into(), json!(true));
        assert!(matches!(
            adapt_entry(&bool_code),
            EntryOutcome::Unsupported(_)
        ));

        let mut string_known = entry();
        string_known.insert("known".into(), json!("alice"));
        assert!(matches!(
            adapt_entry(&string_known),
            EntryOutcome::Unsupported(_)
        ));
    }

    #[test]
    fn manifest_collects_rejections_and_duplicates() {
        let good = Value::Object(entry());
        let raw = json!({"sites": [good.clone(), good, "not-an-object"]});
        let manifest = adapt_wmn_manifest(&raw);
        let manifest = manifest.unwrap_or_default();
        assert_eq!(manifest.sites.len(), 1);
        assert_eq!(
            manifest.rejected,
            vec![
                WmnRejection::new("ExampleSite", "duplicate site name"),
                WmnRejection::new("<malformed>", "entry is not an object"),
            ]
        );
        assert_eq!(
            adapt_wmn_manifest(&json!({"license": []})),
            Err(ManifestError::NoSitesArray)
        );
    }

    #[test]
    fn normalize_username_strips_listed_characters() {
        assert_eq!(normalize_username("john.doe", Some(".")), "johndoe");
        assert_eq!(normalize_username("j.o-hn", Some("-.")), "john");
        assert_eq!(normalize_username("john.doe", None), "john.doe");
        assert_eq!(normalize_username("john.doe", Some("")), "john.doe");
    }
}
