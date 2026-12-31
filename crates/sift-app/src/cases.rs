//! The case list and the facts several cases share.
//!
//! [`list_cases`] is the Library's richer list: every username with stored
//! results, its counts per stored status and the state of its profile.
//! [`shared_facts`] reads every stored profile and finds values two or more
//! usernames hold.
//!
//! Same failure rule as the record reader: a username or profile that cannot
//! be interpreted is skipped (or reported as `unreadable`), never raised. A
//! query that fails outright is an error.

use std::collections::{BTreeMap, HashMap, HashSet};

use rusqlite::types::Value;
use serde::Serialize;
use serde_json::Value as Json;
use sift_store::corrections::Corrections;
use sift_store::db::SiftDb;
use sift_store::pyfmt::{optional_str, value_str};

use crate::corrections::Overlay;
use crate::error::AppError;
use crate::library::ProfileSynthesis;
use crate::profile::{load_profile, py_strip};

/// Results per stored status, in the window's words: Claimed = found,
/// Available = absent, Unknown = inconclusive, WAF = blocked, Illegal =
/// rejected. Any other stored status counts as inconclusive.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct StatusCounts {
    pub found: i64,
    pub absent: i64,
    pub inconclusive: i64,
    pub blocked: i64,
    pub rejected: i64,
}

impl StatusCounts {
    fn add(&mut self, status: &str, count: i64) {
        let slot = match status {
            "Claimed" => &mut self.found,
            "Available" => &mut self.absent,
            "WAF" => &mut self.blocked,
            "Illegal" => &mut self.rejected,
            _ => &mut self.inconclusive,
        };
        *slot += count;
    }
}

/// The state of a username's stored Pass 2 profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileState {
    Built,
    None,
    /// Stored, but it no longer validates (`profile_unreadable` in a record).
    Unreadable,
}

/// One line of the case list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaseSummary {
    pub username: String,
    /// `MAX(results.scanned_at)`, as `list_usernames` reports it.
    pub last_scanned_at: Option<String>,
    /// Rows stored for this username.
    pub sites_checked: i64,
    pub counts: StatusCounts,
    /// Rows fetched over plain http (the "no browser" tag).
    pub fetched_without_browser: i64,
    pub profile: ProfileState,
    pub profile_updated_at: Option<String>,
    /// CONFIDENT values in the stored profile; 0 without a readable one.
    pub confident_facts: i64,
    /// Stored hits Pass 1 has not read under the current contract; None while
    /// the contract hash is unknown.
    pub pending_analysis: Option<i64>,
    /// The person this username is linked to, if any.
    pub person: Option<String>,
}

/// A username as text, the way `list_usernames` converts it; None for a value
/// that is not a name at all.
fn username_text(value: &Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text.clone()),
        Value::Integer(_) | Value::Real(_) => Some(value_str(value)),
        Value::Null | Value::Blob(_) => None,
    }
}

/// The displayable values of one profile map entry, as the record reader
/// draws them: a string or the strings of a list, stripped, empties dropped.
fn displayable(raw: &Json) -> Vec<String> {
    let items: Vec<&Json> = match raw {
        Json::Array(items) => items.iter().collect(),
        other => vec![other],
    };
    items
        .into_iter()
        .filter_map(Json::as_str)
        .map(py_strip)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Every distinct (field, value) of a loaded profile with the section it is
/// shown in. A value in both maps is shown once, as CONFIDENT, as the record
/// reader shows it.
fn profile_facts(profile: &Json) -> Vec<(String, String, Confidence)> {
    let mut seen = HashSet::new();
    let mut facts = Vec::new();
    for (key, confidence) in [
        ("strong_profile", Confidence::Confident),
        ("unsure_profile", Confidence::Unsure),
    ] {
        let Some(Json::Object(map)) = profile.get(key) else {
            continue;
        };
        for (field, raw) in map {
            for value in displayable(raw) {
                if seen.insert((field.clone(), value.clone())) {
                    facts.push((field.clone(), value, confidence));
                }
            }
        }
    }
    facts
}

/// The state of a stored profile, and how many CONFIDENT values it holds with
/// the corrections laid over it.
pub(crate) fn profile_state(
    db: &SiftDb,
    raw: Option<&str>,
    overlay: &Overlay<'_>,
) -> Result<(ProfileState, i64), AppError> {
    Ok(match raw.filter(|raw| !raw.is_empty()).map(load_profile) {
        None => (ProfileState::None, 0),
        Some(Err(_)) => (ProfileState::Unreadable, 0),
        Some(Ok(loaded)) => {
            let shown = overlay.apply(db, ProfileSynthesis(loaded))?;
            let confident = profile_facts(&shown.0)
                .iter()
                .filter(|(_, _, confidence)| *confidence == Confidence::Confident)
                .count();
            (ProfileState::Built, confident as i64)
        }
    })
}

/// The Library's case list, most recently scanned first, then by username.
///
/// `contract_hash` is the current Pass 1 contract hash; without it
/// `pending_analysis` is None for every case.
pub fn list_cases(db: &SiftDb, contract_hash: Option<&str>) -> Result<Vec<CaseSummary>, AppError> {
    let mut groups: HashMap<String, (StatusCounts, i64)> = HashMap::new();
    for group in db.get_status_counts()? {
        let Some(username) = username_text(&group.username) else {
            continue;
        };
        let entry = groups.entry(username).or_default();
        entry.0.add(&value_str(&group.status), group.count);
        entry.1 += group.http_count;
    }

    let mut profiles: HashMap<String, (Option<String>, Option<String>)> = HashMap::new();
    for stored in db.get_profile_summaries()? {
        if let Some(username) = username_text(&stored.username) {
            profiles.insert(username, (stored.profile_summary, stored.updated_at));
        }
    }

    let mut people: HashMap<String, String> = db.get_person_map()?.into_iter().collect();
    let corrections = db.get_all_corrections()?;
    let none = Corrections::default();

    let mut cases = Vec::new();
    for listing in db.list_usernames()? {
        let Some(username) = username_text(&listing.username) else {
            continue;
        };
        let (counts, http) = groups.get(&username).copied().unwrap_or_default();
        let (raw, updated_at) = profiles.remove(&username).unwrap_or_default();
        let made = corrections.get(&username).unwrap_or(&none);
        let (profile, confident_facts) =
            profile_state(db, raw.as_deref(), &Overlay::username(&username, made))?;
        let pending_analysis = match contract_hash {
            Some(hash) => Some(db.get_pending_ai_extraction_ids(&username, hash)?.len() as i64),
            None => None,
        };
        cases.push(CaseSummary {
            last_scanned_at: optional_str(&listing.last_scanned_at),
            sites_checked: listing.total_sites,
            counts,
            fetched_without_browser: http,
            profile,
            profile_updated_at: updated_at,
            confident_facts,
            pending_analysis,
            person: people.remove(&username),
            username,
        });
    }
    Ok(cases)
}

/// Which section of a profile a shared value is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Confident,
    Unsure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactHolder {
    pub username: String,
    pub confidence: Confidence,
}

/// A (field, value) two or more usernames' profiles hold.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SharedFact {
    pub field: String,
    pub value: String,
    /// By username.
    pub holders: Vec<FactHolder>,
}

/// Values held by 2+ distinct usernames, matched EXACTLY: byte-equal after
/// stripping surrounding whitespace, never case-folded, nothing fuzzier. Both
/// sections count. Unreadable profiles are skipped.
///
/// Most holders first, then by field, then by value.
pub fn shared_facts(db: &SiftDb) -> Result<Vec<SharedFact>, AppError> {
    let mut groups: BTreeMap<(String, String), BTreeMap<String, Confidence>> = BTreeMap::new();
    let corrections = db.get_all_corrections()?;
    let none = Corrections::default();
    for stored in db.get_profile_summaries()? {
        let Some(username) = username_text(&stored.username) else {
            continue;
        };
        let Some(raw) = stored.profile_summary.filter(|raw| !raw.is_empty()) else {
            continue;
        };
        let Ok(profile) = load_profile(&raw) else {
            continue;
        };
        let made = corrections.get(&username).unwrap_or(&none);
        let shown = Overlay::username(&username, made).apply(db, ProfileSynthesis(profile))?;
        for (field, value, confidence) in profile_facts(&shown.0) {
            groups
                .entry((field, value))
                .or_default()
                .insert(username.clone(), confidence);
        }
    }
    let mut shared: Vec<SharedFact> = groups
        .into_iter()
        .filter(|(_, holders)| holders.len() >= 2)
        .map(|((field, value), holders)| SharedFact {
            field,
            value,
            holders: holders
                .into_iter()
                .map(|(username, confidence)| FactHolder {
                    username,
                    confidence,
                })
                .collect(),
        })
        .collect();
    // The BTreeMap already ordered by (field, value); a stable sort keeps that
    // within each holder count.
    shared.sort_by_key(|fact| std::cmp::Reverse(fact.holders.len()));
    Ok(shared)
}
