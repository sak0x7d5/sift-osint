//! The Library reads: the username list, one username's record, and its
//! per-site extractions.
//!
//! [`get_record`] is `show._collect`, ported field for field, so the record
//! the window draws and the file `show --json` writes are the same object.
//! Status and confidence keep the database's spelling ("Claimed", "WAF",
//! "Probable") for that reason.
//!
//! Failure isolation follows the CLI's rule for restored rows: a row that
//! cannot be interpreted is skipped, never raised, so one bad row does not cost
//! the user the rest of the record. A query that fails outright is an error.

use indexmap::IndexMap;
use rusqlite::types::Value;
use serde::Serialize;
use serde_json::Value as Json;
use sift_store::db::{ProfileSummaryCache, Row, SiftDb, SiteExtractionRecord};
use sift_store::pyfmt::{float_repr, optional_str, str_repr, value_str};

use crate::corrections::{CorrectionsView, Overlay};
use crate::error::AppError;
use crate::levels::LevelFact;
use crate::profile::load_profile;

/// `str(QueryStatus.CLAIMED)`.
const CLAIMED: &str = "Claimed";

/// Stored statuses that mean "no answer", with the reason a reader needs
/// (`show._UNRESOLVED_REASONS`). Available and Claimed are real answers.
const UNRESOLVED_REASONS: &[(&str, &str)] = &[
    ("Unknown", "inconclusive"),
    ("WAF", "blocked by bot protection"),
    ("Illegal", "username format rejected"),
];

/// One line of the username list (`StoredUsernameListing`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UsernameListing {
    pub username: String,
    pub total_sites: i64,
    pub claimed_sites: i64,
    pub last_scanned_at: Option<String>,
    pub has_profile: bool,
}

/// One element of the array `show --json` prints.
///
/// An unknown username serialises as ONLY `{"username", "known": false}`;
/// [`crate::export_json`] adds the `"profile": null` Python's export appends.
#[derive(Debug, Clone, PartialEq)]
pub enum UsernameRecord {
    Unknown { username: String },
    Known(Box<KnownRecord>),
}

impl UsernameRecord {
    pub fn username(&self) -> &str {
        match self {
            Self::Unknown { username } => username,
            Self::Known(record) => &record.username,
        }
    }

    pub fn is_known(&self) -> bool {
        matches!(self, Self::Known(_))
    }
}

impl Serialize for UsernameRecord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Unknown<'a> {
            username: &'a str,
            known: bool,
        }
        #[derive(Serialize)]
        struct Known<'a> {
            known: bool,
            #[serde(flatten)]
            record: &'a KnownRecord,
        }
        match self {
            Self::Unknown { username } => Unknown {
                username,
                known: false,
            }
            .serialize(serializer),
            Self::Known(record) => Known {
                known: true,
                record,
            }
            .serialize(serializer),
        }
    }
}

/// What is stored for a username that has results (`show._collect`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct KnownRecord {
    pub username: String,
    pub last_scanned_at: Option<String>,
    pub sites_checked: i64,
    pub accounts_found: i64,
    pub accounts: Vec<Account>,
    pub unresolved: Vec<UnresolvedSite>,
    pub extraction_models: Vec<ExtractionModelCount>,
    /// Stored hits Pass 1 has not read under the current contract. 0 when the
    /// contract hash was not supplied; see [`RecordView::analysis_counts_known`].
    pub pending_analysis: i64,
    /// Sites a profile build would merge facts from. Same caveat.
    pub usable_evidence: i64,
    pub profile_updated_at: Option<String>,
    pub profile: Option<ProfileSynthesis>,
    pub profile_unreadable: bool,
}

/// A site where the username was found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Account {
    pub site_name: String,
    /// "" when absent, never null.
    pub url: String,
    /// As stored: "Confirmed", "Probable", ...
    pub confidence: Option<String>,
    pub transport: Option<String>,
    pub scanned_at: Option<String>,
    /// The username it was found under; only in a person's record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// A site that gave no answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UnresolvedSite {
    pub site_name: String,
    pub url: String,
    /// As stored: "Unknown", "WAF", "Illegal".
    pub status: String,
    pub reason: String,
    pub transport: Option<String>,
    pub context: Option<String>,
    /// The username it was asked about; only in a person's record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ExtractionModelCount {
    /// None: rows written before the model was recorded.
    pub model: Option<String>,
    pub count: i64,
}

/// The stored Pass 2 profile, passed through as JSON.
///
/// Not modelled field by field: Phase 6 owns the type. What is carried is what
/// `ProfileSynthesis.model_validate_json(stored).model_dump(mode="json")`
/// yields -- the stored object with its key order kept, any defaulted field it
/// lacked appended, anchors stripped (see `profile.rs`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ProfileSynthesis(pub Json);

/// What `get_record` returns: the record, plus what this build could compute.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecordView {
    pub record: UsernameRecord,
    /// False when no Pass 1 contract hash was supplied: `pending_analysis` and
    /// `usable_evidence` are then 0 placeholders, not counts, and an export of
    /// this record would be wrong.
    pub analysis_counts_known: bool,
    /// The person this username is linked to, if any. Beside the record, not
    /// in it: the record is what `show --json` prints.
    pub person: Option<String>,
    /// What the user corrected by hand. The profile in the record already
    /// carries it.
    pub corrections: CorrectionsView,
    /// Every fact of the profile with how strong it is, and the ones left out
    /// of it. Empty without a profile.
    pub facts: Vec<LevelFact>,
}

/// Whether an extraction was written under the current Pass 1 contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Contract {
    Current,
    Superseded,
    /// No contract hash was supplied, or the site was never analysed.
    Unknown,
}

/// One claimed site and what Pass 1 made of it (`SiteExtractionRecord`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteExtraction {
    pub site_id: i64,
    pub site_name: String,
    pub site_url: Option<String>,
    pub scanned_at: Option<String>,
    /// None: never analysed. Some(empty): analysed, nothing readable found
    /// (including a stored extraction that no longer parses, as Python's
    /// `SiteExtractionRecord.facts` degrades it).
    pub facts: Option<Facts>,
    /// Individual values, not keys.
    pub fact_count: usize,
    pub contract: Contract,
    pub model: Option<String>,
    pub reasoning: Option<String>,
    /// The username the page was found under; only in a person's evidence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// Fact name -> its values, in the stored extraction's key order (Python's
/// dict order).
pub type Facts = IndexMap<String, Vec<String>>;

/// Stored rows keyed by site name, first position kept and last value
/// winning, as `{row["site_name"]: row for row in rows}` builds them.
type OrderedRows = IndexMap<String, Row>;

fn ordered_rows(rows: Vec<Row>) -> OrderedRows {
    let mut ordered = OrderedRows::with_capacity(rows.len());
    for row in rows {
        // A site name that is not text cannot be sorted by `.lower()` in
        // Python either; skip the row rather than fail the record.
        let Some(Value::Text(name)) = row.get("site_name").cloned() else {
            continue;
        };
        ordered.insert(name, row);
    }
    ordered
}

fn column(row: &Row, name: &str) -> Value {
    row.get(name).cloned().unwrap_or(Value::Null)
}

/// Python's truthiness of a column value.
fn truthy(value: &Value) -> bool {
    sift_store::db::py_truthy(value)
}

/// `value or ""`.
fn text_or_empty(value: &Value) -> String {
    if truthy(value) {
        value_str(value)
    } else {
        String::new()
    }
}

/// `value or None`.
fn text_or_none(value: &Value) -> Option<String> {
    truthy(value).then(|| value_str(value))
}

pub(crate) fn sort_by_lowercase_name<T>(items: &mut [T], name: impl Fn(&T) -> &str) {
    // `sorted(..., key=lambda item: item["site_name"].lower())`: stable, by
    // code point of the lower-cased name.
    items.sort_by_cached_key(|item| name(item).to_lowercase());
}

/// `show._claimed_accounts`.
fn claimed_accounts(rows: &OrderedRows) -> Vec<Account> {
    let mut accounts: Vec<Account> = rows
        .iter()
        .filter(
            |(_, row)| matches!(row.get("status"), Some(Value::Text(status)) if status == CLAIMED),
        )
        .map(|(site_name, row)| Account {
            site_name: site_name.clone(),
            url: text_or_empty(&column(row, "site_url")),
            confidence: optional_str(&column(row, "confidence")),
            transport: optional_str(&column(row, "transport")),
            scanned_at: optional_str(&column(row, "scanned_at")),
            username: None,
        })
        .collect();
    sort_by_lowercase_name(&mut accounts, |account| &account.site_name);
    accounts
}

/// `show._unresolved_sites`.
fn unresolved_sites(rows: &OrderedRows) -> Vec<UnresolvedSite> {
    let mut unresolved: Vec<UnresolvedSite> = rows
        .iter()
        .filter_map(|(site_name, row)| {
            let status = value_str(&column(row, "status"));
            let (_, reason) = UNRESOLVED_REASONS
                .iter()
                .find(|(stored, _)| *stored == status)?;
            Some(UnresolvedSite {
                site_name: site_name.clone(),
                url: text_or_empty(&column(row, "site_url")),
                reason: (*reason).to_owned(),
                status,
                transport: optional_str(&column(row, "transport")),
                context: text_or_none(&column(row, "error_context")),
                username: None,
            })
        })
        .collect();
    sort_by_lowercase_name(&mut unresolved, |site| &site.site_name);
    unresolved
}

/// `show._extraction_models`: largest share first, then by model name, a
/// null model sorting as "".
pub(crate) fn extraction_models(counts: Vec<(Option<String>, i64)>) -> Vec<ExtractionModelCount> {
    let mut entries: Vec<ExtractionModelCount> = counts
        .into_iter()
        .map(|(model, count)| ExtractionModelCount { model, count })
        .collect();
    entries.sort_by(|left, right| {
        right.count.cmp(&left.count).then_with(|| {
            let name = |entry: &ExtractionModelCount| entry.model.clone().unwrap_or_default();
            name(left).cmp(&name(right))
        })
    });
    entries
}

/// Python's `bool()` of a parsed JSON value.
fn json_truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(number) => number.as_f64().is_some_and(|float| float != 0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}

/// `show._usable_evidence`: current contract, parseable, at least one fact.
fn usable_evidence(db: &SiftDb, username: &str, contract_hash: &str) -> Result<i64, AppError> {
    let usable = db
        .get_ai_profile_evidence(username)?
        .into_iter()
        .filter(|record| record.ai_extraction_contract_hash.as_deref() == Some(contract_hash))
        .filter_map(|record| record.ai_extraction)
        .filter(|raw| match serde_json::from_str::<Json>(raw) {
            Ok(Json::Object(map)) => map.values().any(json_truthy),
            _ => false,
        })
        .count();
    Ok(usable as i64)
}

/// The Library list: every username with stored results, most recently
/// scanned first. A username that is not text is skipped.
pub fn list_usernames(db: &SiftDb) -> Result<Vec<UsernameListing>, AppError> {
    Ok(db
        .list_usernames()?
        .into_iter()
        .filter_map(|listing| {
            let username = match listing.username {
                Value::Text(text) => text,
                Value::Integer(_) | Value::Real(_) => value_str(&listing.username),
                Value::Null | Value::Blob(_) => return None,
            };
            Some(UsernameListing {
                username,
                total_sites: listing.total_sites,
                claimed_sites: listing.claimed_sites,
                last_scanned_at: optional_str(&listing.last_scanned_at),
                has_profile: listing.has_profile,
            })
        })
        .collect())
}

/// The stored profile, if it reads, and whether one is stored that does not.
pub(crate) fn stored_profile(
    cache: Option<&ProfileSummaryCache>,
) -> (Option<ProfileSynthesis>, bool) {
    let raw = cache
        .and_then(|cache| cache.profile_summary.as_deref())
        .filter(|raw| !raw.is_empty());
    match raw.map(load_profile) {
        None => (None, false),
        Some(Ok(profile)) => (Some(ProfileSynthesis(profile)), false),
        Some(Err(_)) => (None, true),
    }
}

/// `show._collect` for one username.
///
/// `contract_hash` is the current Pass 1 contract hash (`sift-ai`, Phase 6).
/// Without it `pending_analysis` and `usable_evidence` are 0 and
/// `analysis_counts_known` is false; every other field is computed in full.
pub fn get_record(
    db: &SiftDb,
    username: &str,
    contract_hash: Option<&str>,
) -> Result<RecordView, AppError> {
    read_record(db, username, contract_hash, true)
}

/// [`get_record`], with or without `facts`, which have to read pages.
pub(crate) fn read_record(
    db: &SiftDb,
    username: &str,
    contract_hash: Option<&str>,
    with_facts: bool,
) -> Result<RecordView, AppError> {
    let analysis_counts_known = contract_hash.is_some();
    let Some(overview) = db.get_username_overview(username)? else {
        return Ok(RecordView {
            record: UsernameRecord::Unknown {
                username: username.to_owned(),
            },
            analysis_counts_known,
            person: None,
            corrections: CorrectionsView::default(),
            facts: Vec::new(),
        });
    };

    let rows = ordered_rows(db.get_saved_results(username)?);
    let cache = db.get_profile_summary_cache(username)?;
    let model_counts = db.get_extraction_model_counts(username)?;
    let (pending_analysis, usable_evidence) = match contract_hash {
        Some(hash) => (
            db.get_pending_ai_extraction_ids(username, hash)?.len() as i64,
            usable_evidence(db, username, hash)?,
        ),
        None => (0, 0),
    };

    let (stored, profile_unreadable) = stored_profile(cache.as_ref());
    let made = db.get_corrections(username)?;
    let overlay = Overlay::username(username, &made);
    let corrections = overlay.view(stored.as_ref());
    let facts = match &stored {
        Some(stored) if with_facts => overlay.facts(db, stored)?,
        _ => Vec::new(),
    };
    let profile = stored
        .map(|profile| overlay.apply(db, profile))
        .transpose()?;

    Ok(RecordView {
        record: UsernameRecord::Known(Box::new(KnownRecord {
            username: username.to_owned(),
            last_scanned_at: optional_str(&overview.last_scanned_at),
            sites_checked: overview.total_sites,
            accounts_found: overview.claimed_sites,
            accounts: claimed_accounts(&rows),
            unresolved: unresolved_sites(&rows),
            extraction_models: extraction_models(model_counts),
            pending_analysis,
            usable_evidence,
            profile_updated_at: cache.and_then(|cache| cache.updated_at),
            profile,
            profile_unreadable,
        })),
        analysis_counts_known,
        person: db.get_person_of(username)?,
        corrections,
        facts,
    })
}

/// Python's `str()` of a parsed JSON value, for fact items that are not
/// strings (`[str(item) for item in value]`).
fn py_str(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => py_repr(other),
    }
}

fn py_repr(value: &Json) -> String {
    match value {
        Json::Null => "None".to_owned(),
        Json::Bool(true) => "True".to_owned(),
        Json::Bool(false) => "False".to_owned(),
        Json::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(integer), _) => integer.to_string(),
            (None, Some(integer)) => integer.to_string(),
            _ => float_repr(number.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(text) => str_repr(text),
        Json::Array(items) => format!(
            "[{}]",
            items.iter().map(py_repr).collect::<Vec<_>>().join(", ")
        ),
        Json::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(key, item)| format!("{}: {}", str_repr(key), py_repr(item)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `SiteExtractionRecord.facts`: keys whose value is a non-empty list, items
/// as `str()`; anything unreadable degrades to no facts.
pub(crate) fn parse_facts(raw: &str) -> Facts {
    let mut facts = Facts::new();
    if raw.is_empty() {
        return facts;
    }
    let Ok(Json::Object(map)) = serde_json::from_str::<Json>(raw) else {
        return facts;
    };
    for (key, value) in map {
        if let Json::Array(items) = value
            && !items.is_empty()
        {
            facts.insert(key, items.iter().map(py_str).collect());
        }
    }
    facts
}

fn site_extraction(record: SiteExtractionRecord, contract_hash: Option<&str>) -> SiteExtraction {
    let facts = record.ai_extraction.as_deref().map(parse_facts);
    let fact_count = facts
        .as_ref()
        .map_or(0, |facts| facts.values().map(Vec::len).sum());
    let contract = match (contract_hash, &record.ai_extraction) {
        (Some(hash), Some(_)) => {
            if record.ai_extraction_contract_hash.as_deref() == Some(hash) {
                Contract::Current
            } else {
                Contract::Superseded
            }
        }
        _ => Contract::Unknown,
    };
    SiteExtraction {
        site_id: record.site_id,
        site_name: record.site_name,
        site_url: record.site_url,
        scanned_at: record.scanned_at,
        facts,
        fact_count,
        contract,
        model: record.ai_extraction_model,
        reasoning: record.ai_extraction_reasoning,
        username: None,
    }
}

/// Every claimed site for a username with its extraction, if any, in the
/// store's order (site name, case-insensitive). Sorting for display is the
/// window's job.
pub fn get_extractions(
    db: &SiftDb,
    username: &str,
    contract_hash: Option<&str>,
) -> Result<Vec<SiteExtraction>, AppError> {
    Ok(db
        .get_site_extractions(username)?
        .into_iter()
        .map(|record| site_extraction(record, contract_hash))
        .collect())
}
