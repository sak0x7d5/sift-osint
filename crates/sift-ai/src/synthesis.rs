//! Pass 2's data model and its deterministic half (`profile_synthesis.py`):
//! the schema-v8 `ProfileSynthesis`, merging with per-value provenance, the
//! unanchored aggregate, and `compute_synthesis_input_hash`.
//!
//! Profile values are `serde_json::Value`s because Python types them
//! `dict[str, Any]`; in practice every value is a list of strings.

use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sift_core::investigation_context::{IdentityAnchor, InvestigationContext};
use sift_core::pyunicode;
use sift_store::pyjson::{DumpOptions, dumps};

pub use crate::validate::IdentityStatus;

/// `ProfileSynthesis.schema_version`.
pub const PROFILE_SCHEMA_VERSION: u32 = 8;

/// `AGGREGATE_ANCHOR_WARNING`, as stored on the profile.
pub const AGGREGATE_ANCHOR_WARNING: &str = "No anchor was supplied. Values may describe different people \
     who use the same username.";

/// `SiteExtraction`: one site's validated Pass 1 facts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SiteExtraction {
    pub site_id: i64,
    pub site_name: String,
    #[serde(default)]
    pub site_url: Option<String>,
    #[serde(default)]
    pub scanned_at: Option<String>,
    pub extraction: Map<String, Value>,
}

/// `InvalidExtraction`: a stored extraction that no longer validates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InvalidExtraction {
    pub site_id: i64,
    pub site_name: String,
    pub payload_hash: String,
    pub error: String,
}

/// `SynthesisEvidence`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SynthesisEvidence {
    #[serde(default)]
    pub extractions: Vec<SiteExtraction>,
    #[serde(default)]
    pub pending_site_ids: Vec<i64>,
    #[serde(default)]
    pub invalid_extractions: Vec<InvalidExtraction>,
}

impl SynthesisEvidence {
    pub fn completeness(&self) -> &'static str {
        if self.pending_site_ids.is_empty() && self.invalid_extractions.is_empty() {
            "complete"
        } else {
            "partial"
        }
    }
}

/// `ProfileValue`: one shown value and the sites that stated it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileValue {
    pub field: String,
    pub value: String,
    #[serde(default)]
    pub source_site_ids: Vec<i64>,
    #[serde(default)]
    pub origins: Vec<String>,
}

/// `SourceDecision`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceDecision {
    pub site_id: i64,
    pub site_name: String,
    #[serde(default)]
    pub site_url: Option<String>,
    /// `aggregated | included | excluded | ignored | failed`.
    pub disposition: String,
    #[serde(default)]
    pub identity_status: Option<IdentityStatus>,
}

impl SourceDecision {
    fn new(extraction: &SiteExtraction, disposition: &str) -> Self {
        Self {
            site_id: extraction.site_id,
            site_name: extraction.site_name.clone(),
            site_url: extraction.site_url.clone(),
            disposition: disposition.to_owned(),
            identity_status: None,
        }
    }
}

/// `ProfileSynthesis`, schema version 8: the object stored in
/// `usernames.profile_summary` and sent as `synthesis_finished.profile`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSynthesis {
    #[serde(default = "schema_version")]
    pub schema_version: u32,
    pub username: String,
    pub input_hash: String,
    /// `aggregate | anchored`.
    pub mode: String,
    /// `aggregated | resolved | insufficient_evidence | no_evidence`.
    pub resolution_status: String,
    /// `complete | partial`.
    pub completeness: String,
    #[serde(default)]
    pub strong_profile: Map<String, Value>,
    #[serde(default)]
    pub unsure_profile: Map<String, Value>,
    #[serde(default)]
    pub provenance: Vec<ProfileValue>,
    #[serde(default)]
    pub source_decisions: Vec<SourceDecision>,
    #[serde(default)]
    pub anchors: Vec<IdentityAnchor>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

const fn schema_version() -> u32 {
    PROFILE_SCHEMA_VERSION
}

impl ProfileSynthesis {
    /// `model_dump(mode="json")`, declared field order.
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("profile serialises")
    }

    /// What is stored: `json.dumps(model_dump, ensure_ascii=False,
    /// sort_keys=True)`.
    pub fn to_stored_json(&self) -> String {
        dumps(
            &self.to_value(),
            DumpOptions {
                indent: None,
                sort_keys: true,
                ensure_ascii: false,
                separators: None,
            },
        )
    }

    /// `ProfileSynthesis.model_validate_json`: `None` when the stored text is
    /// not a valid schema-8 profile.
    pub fn from_stored_json(text: &str) -> Option<Self> {
        let profile: Self = serde_json::from_str(text).ok()?;
        let valid = profile.schema_version == PROFILE_SCHEMA_VERSION
            && matches!(profile.mode.as_str(), "aggregate" | "anchored")
            && matches!(
                profile.resolution_status.as_str(),
                "aggregated" | "resolved" | "insufficient_evidence" | "no_evidence"
            )
            && matches!(profile.completeness.as_str(), "complete" | "partial")
            && profile.source_decisions.iter().all(|decision| {
                matches!(
                    decision.disposition.as_str(),
                    "aggregated" | "included" | "excluded" | "ignored" | "failed"
                )
            });
        valid.then_some(profile)
    }
}

/// `is_username_variant`.
fn is_username_variant(value: &Value, username: &str) -> bool {
    let Value::String(value) = value else {
        return false;
    };
    let norm = |text: &str| {
        pyunicode::casefold(
            &pyunicode::strip(text)
                .trim_start_matches('@')
                .replace(' ', ""),
        )
    };
    norm(value) == norm(username)
}

/// `merge_extraction(profile, extraction, username)`.
pub fn merge_extraction(
    profile: &mut Map<String, Value>,
    extraction: &Map<String, Value>,
    username: Option<&str>,
) {
    for (key, new_value) in extraction {
        let mut new_value = new_value.clone();
        if let Some(username) = username
            && matches!(key.as_str(), "full_name" | "aliases" | "usernames" | "name")
        {
            if let Value::Array(items) = &new_value {
                let kept: Vec<Value> = items
                    .iter()
                    .filter(|item| !is_username_variant(item, username))
                    .cloned()
                    .collect();
                if kept.is_empty() {
                    continue;
                }
                new_value = Value::Array(kept);
            } else if is_username_variant(&new_value, username) {
                continue;
            }
        }

        let Some(existing) = profile.get_mut(key) else {
            profile.insert(key.clone(), new_value);
            continue;
        };
        if *existing == new_value {
            continue;
        }
        if let (Value::Object(existing_map), Value::Object(new_map)) = (&mut *existing, &new_value)
        {
            merge_extraction(existing_map, new_map, username);
            continue;
        }
        let mut merged = match &*existing {
            Value::Array(items) => items.clone(),
            other => vec![other.clone()],
        };
        let new_items = match new_value {
            Value::Array(items) => items,
            other => vec![other],
        };
        for item in new_items {
            if !merged.contains(&item) {
                merged.push(item);
            }
        }
        *existing = Value::Array(merged);
    }
}

fn as_list(value: &Value) -> Vec<&Value> {
    match value {
        Value::Array(items) => items.iter().collect(),
        other => vec![other],
    }
}

/// `build_profile_provenance`: the accepted source ids of every shown value.
pub fn build_profile_provenance(
    profile: &Map<String, Value>,
    extractions: &[&SiteExtraction],
) -> Vec<ProfileValue> {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut states: HashMap<(String, String), BTreeSet<i64>> = HashMap::new();
    let mut fields: Vec<&String> = profile.keys().collect();
    fields.sort();
    for field in fields {
        for value in as_list(&profile[field.as_str()]) {
            let Value::String(text) = value else { continue };
            if pyunicode::strip(text).is_empty() {
                continue;
            }
            let key = (field.clone(), text.clone());
            if !states.contains_key(&key) {
                states.insert(key.clone(), BTreeSet::new());
                order.push(key);
            }
        }
    }
    let mut sorted: Vec<&&SiteExtraction> = extractions.iter().collect();
    sorted.sort_by_key(|extraction| extraction.site_id);
    for extraction in sorted {
        for (field, raw) in &extraction.extraction {
            for value in as_list(raw) {
                let Value::String(text) = value else { continue };
                if let Some(ids) = states.get_mut(&(field.clone(), text.clone())) {
                    ids.insert(extraction.site_id);
                }
            }
        }
    }
    order
        .into_iter()
        .filter_map(|key| {
            let ids = states.remove(&key)?;
            (!ids.is_empty()).then(|| ProfileValue {
                field: key.0,
                value: key.1,
                source_site_ids: ids.into_iter().collect(),
                origins: vec!["extraction".into()],
            })
        })
        .collect()
}

/// `pending_pages_warning`.
pub fn pending_pages_warning(count: usize) -> String {
    if count == 1 {
        "1 stored page has not been analysed yet, so this profile leaves it out. \
         Analysing it re-fetches nothing."
            .into()
    } else {
        format!(
            "{count} stored pages have not been analysed yet, so this profile leaves them out. \
             Analysing them re-fetches nothing."
        )
    }
}

/// `synthesis_warnings`.
pub fn synthesis_warnings(evidence: &SynthesisEvidence) -> Vec<String> {
    let mut warnings = Vec::new();
    if !evidence.pending_site_ids.is_empty() {
        warnings.push(pending_pages_warning(evidence.pending_site_ids.len()));
    }
    for invalid in &evidence.invalid_extractions {
        warnings.push(format!(
            "Ignored invalid pass-one JSON for site id {}: {}",
            invalid.site_id, invalid.error
        ));
    }
    warnings
}

/// `aggregate_synthesis`: the unanchored, model-free merge.
pub fn aggregate_synthesis(
    username: &str,
    input_hash: &str,
    context: &InvestigationContext,
    evidence: &SynthesisEvidence,
) -> ProfileSynthesis {
    let mut strong = Map::new();
    let mut decisions = Vec::new();
    let mut sorted: Vec<&SiteExtraction> = evidence.extractions.iter().collect();
    sorted.sort_by_key(|extraction| extraction.site_id);
    for extraction in sorted {
        if extraction.extraction.is_empty() {
            decisions.push(SourceDecision::new(extraction, "ignored"));
            continue;
        }
        merge_extraction(&mut strong, &extraction.extraction, Some(username));
        decisions.push(SourceDecision::new(extraction, "aggregated"));
    }
    let mut warnings = synthesis_warnings(evidence);
    if !strong.is_empty() {
        warnings.insert(0, AGGREGATE_ANCHOR_WARNING.to_owned());
    }
    let with_facts: Vec<&SiteExtraction> = evidence
        .extractions
        .iter()
        .filter(|extraction| !extraction.extraction.is_empty())
        .collect();
    ProfileSynthesis {
        schema_version: PROFILE_SCHEMA_VERSION,
        username: username.to_owned(),
        input_hash: input_hash.to_owned(),
        mode: "aggregate".into(),
        resolution_status: if strong.is_empty() {
            "no_evidence"
        } else {
            "aggregated"
        }
        .into(),
        completeness: evidence.completeness().into(),
        provenance: build_profile_provenance(&strong, &with_facts),
        strong_profile: strong,
        unsure_profile: Map::new(),
        source_decisions: decisions,
        anchors: context.anchors.clone(),
        warnings,
    }
}

/// `_assemble_anchored_profile`: the anchored profile from final decisions.
pub(crate) fn assemble_anchored_profile(
    username: &str,
    input_hash: &str,
    context: &InvestigationContext,
    evidence: &SynthesisEvidence,
    decisions: &std::collections::BTreeMap<i64, SourceDecision>,
    warnings: Vec<String>,
) -> ProfileSynthesis {
    let by_id: HashMap<i64, &SiteExtraction> = evidence
        .extractions
        .iter()
        .map(|extraction| (extraction.site_id, extraction))
        .collect();
    let mut strong = Map::new();
    let mut unsure = Map::new();
    for (site_id, decision) in decisions {
        let extraction = by_id[site_id];
        match decision.identity_status {
            Some(IdentityStatus::StrongMatch) => {
                merge_extraction(&mut strong, &extraction.extraction, Some(username));
            }
            Some(IdentityStatus::Unsure) => {
                merge_extraction(&mut unsure, &extraction.extraction, Some(username));
            }
            _ => {}
        }
    }
    let mut visible = Map::new();
    merge_extraction(&mut visible, &strong, Some(username));
    merge_extraction(&mut visible, &unsure, Some(username));
    let included: Vec<&SiteExtraction> = decisions
        .values()
        .filter(|decision| {
            matches!(
                decision.identity_status,
                Some(IdentityStatus::StrongMatch | IdentityStatus::Unsure)
            )
        })
        .map(|decision| by_id[&decision.site_id])
        .collect();
    let any_included = decisions.values().any(|d| d.disposition == "included");
    let any_failed = decisions.values().any(|d| d.disposition == "failed");
    ProfileSynthesis {
        schema_version: PROFILE_SCHEMA_VERSION,
        username: username.to_owned(),
        input_hash: input_hash.to_owned(),
        mode: "anchored".into(),
        resolution_status: if any_included {
            "resolved"
        } else {
            "insufficient_evidence"
        }
        .into(),
        completeness: if any_failed {
            "partial"
        } else {
            evidence.completeness()
        }
        .into(),
        provenance: build_profile_provenance(&visible, &included),
        strong_profile: strong,
        unsure_profile: unsure,
        source_decisions: decisions.values().cloned().collect(),
        anchors: context.anchors.clone(),
        warnings,
    }
}

/// The exact bytes `compute_synthesis_input_hash` hashes.
pub fn synthesis_input_bytes(
    username: &str,
    model_key: &str,
    context: &InvestigationContext,
    evidence: &SynthesisEvidence,
    prompt_fingerprints: &Map<String, Value>,
) -> Vec<u8> {
    let anchored = context.has_anchors();
    let mut extractions: Vec<&SiteExtraction> = evidence.extractions.iter().collect();
    extractions.sort_by_key(|extraction| extraction.site_id);
    let mut pending = evidence.pending_site_ids.clone();
    pending.sort_unstable();
    let mut invalid: Vec<&InvalidExtraction> = evidence.invalid_extractions.iter().collect();
    invalid.sort_by_key(|invalid| invalid.site_id);
    let payload = json!({
        "schema_version": PROFILE_SCHEMA_VERSION,
        "username": username,
        "mode": if anchored { "anchored" } else { "aggregate" },
        "model_key": if anchored { Value::String(model_key.to_owned()) } else { Value::Null },
        "context": serde_json::to_value(context).expect("context serialises"),
        "evidence": {
            "extractions": extractions.iter().map(|e| json!({
                "site_id": e.site_id,
                "site_name": e.site_name,
                "site_url": e.site_url,
                "extraction": e.extraction,
            })).collect::<Vec<_>>(),
            "pending_site_ids": pending,
            "invalid_extractions": invalid.iter().map(|i| json!({
                "site_id": i.site_id,
                "site_name": i.site_name,
                "payload_hash": i.payload_hash,
            })).collect::<Vec<_>>(),
        },
        "prompts": if anchored { Value::Object(prompt_fingerprints.clone()) } else { json!({}) },
    });
    dumps(
        &payload,
        DumpOptions {
            indent: None,
            sort_keys: true,
            ensure_ascii: false,
            separators: Some((",", ":")),
        },
    )
    .into_bytes()
}

/// `compute_synthesis_input_hash`.
pub fn compute_synthesis_input_hash(
    username: &str,
    model_key: &str,
    context: &InvestigationContext,
    evidence: &SynthesisEvidence,
    prompt_fingerprints: &Map<String, Value>,
) -> String {
    hex::encode(Sha256::digest(synthesis_input_bytes(
        username,
        model_key,
        context,
        evidence,
        prompt_fingerprints,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn site(id: i64, extraction: Value) -> SiteExtraction {
        SiteExtraction {
            site_id: id,
            site_name: format!("S{id}"),
            site_url: None,
            scanned_at: None,
            extraction: extraction.as_object().unwrap().clone(),
        }
    }

    #[test]
    fn merge_unions_lists_and_drops_username_variants() {
        let mut profile = Map::new();
        merge_extraction(
            &mut profile,
            json!({"full_name": ["Ada", "@Golden User"], "bio": ["x"]})
                .as_object()
                .unwrap(),
            Some("goldenuser"),
        );
        merge_extraction(
            &mut profile,
            json!({"full_name": ["Ada", "Ada L"], "usernames": ["GOLDENUSER"]})
                .as_object()
                .unwrap(),
            Some("goldenuser"),
        );
        assert_eq!(
            Value::Object(profile),
            json!({"full_name": ["Ada", "Ada L"], "bio": ["x"]})
        );
    }

    #[test]
    fn aggregate_orders_by_site_and_attaches_provenance() {
        let evidence = SynthesisEvidence {
            extractions: vec![
                site(2, json!({"full_name": ["Ada"], "bio": ["Chess"]})),
                site(1, json!({"full_name": ["Ada"], "location": ["Zurich"]})),
                site(3, json!({})),
            ],
            pending_site_ids: vec![9],
            invalid_extractions: vec![],
        };
        let profile = aggregate_synthesis("u", "h", &InvestigationContext::default(), &evidence);
        assert_eq!(profile.resolution_status, "aggregated");
        assert_eq!(profile.completeness, "partial");
        assert_eq!(
            profile.strong_profile.keys().collect::<Vec<_>>(),
            ["full_name", "location", "bio"]
        );
        let ada = profile
            .provenance
            .iter()
            .find(|p| p.value == "Ada")
            .unwrap();
        assert_eq!(ada.source_site_ids, [1, 2]);
        assert_eq!(profile.warnings[0], AGGREGATE_ANCHOR_WARNING);
        assert_eq!(profile.source_decisions[2].disposition, "ignored");
        let round = ProfileSynthesis::from_stored_json(&profile.to_stored_json()).unwrap();
        assert_eq!(round, profile);
    }
}
