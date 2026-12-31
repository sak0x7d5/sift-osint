//! Pass 2's data model and its deterministic half (`profile_synthesis.py`):
//! the schema-v8 `ProfileSynthesis`, merging with per-value provenance, the
//! unanchored aggregate, and `compute_synthesis_input_hash`.
//!
//! Profile values are `serde_json::Value`s because Python types them
//! `dict[str, Any]`; in practice every value is a list of strings.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sift_core::investigation_context::{IdentityAnchor, InvestigationContext};
use sift_core::profile_fields;
use sift_core::pyunicode;
use sift_store::corrections::{AccountState, Corrections, fact_key};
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
    /// The username the page was found under. Set only for a person's
    /// profile, which spans several; a username profile leaves it out, so its
    /// hash and stored form stay byte for byte what they were.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// `owner_of`: the handle to filter out of this page's facts. The page's own
/// when it has one, else the searched username. NEVER the person's name: a
/// person called "Alice Smith" used as the filter would drop the full name
/// "Alice Smith" from every page, the one fact most likely to be right.
pub fn owner_of<'a>(extraction: &'a SiteExtraction, username: &'a str) -> &'a str {
    extraction.username.as_deref().unwrap_or(username)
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
    /// The username the page was found under; a person's profile only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

impl SourceDecision {
    pub(crate) fn new(
        extraction: &SiteExtraction,
        disposition: &str,
        identity_status: Option<IdentityStatus>,
    ) -> Self {
        Self {
            site_id: extraction.site_id,
            site_name: extraction.site_name.clone(),
            site_url: extraction.site_url.clone(),
            disposition: disposition.to_owned(),
            identity_status,
            username: extraction.username.clone(),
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
    /// Set for a person's profile, whose `username` is the person's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub person: Option<String>,
    /// The usernames it was built from, in the order they were linked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usernames: Option<Vec<String>>,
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

/// What the user already decided, for an anchored build to work from: an
/// account that is not theirs is never evidence, one that is theirs is
/// trusted before any other is judged, and a removed fact is not shown to the
/// model.
///
/// The stored profile stays the AUTOMATIC one, so that undoing a correction
/// after a rebuild still has something to go back to: an account the user
/// decided keeps the decision it had, and none when it never had one.
#[derive(Debug, Clone, Default)]
pub struct UserDecisions {
    accounts: BTreeMap<i64, AccountState>,
    removed: BTreeSet<(String, String)>,
    before: HashMap<i64, SourceDecision>,
}

impl UserDecisions {
    /// The corrections on `owner`, applied to its pages. `person`: the
    /// evidence spans several usernames, and each page names its own.
    pub fn add(
        &mut self,
        owner: &str,
        corrections: &Corrections,
        person: bool,
        evidence: &SynthesisEvidence,
    ) {
        if corrections.is_empty() {
            return;
        }
        for page in &evidence.extractions {
            if person && page.username.as_deref() != Some(owner) {
                continue;
            }
            if let Some(state) = corrections.state_of(&page.site_name) {
                self.accounts.insert(page.site_id, state);
            }
        }
        self.removed.extend(
            corrections
                .removed
                .iter()
                .map(|fact| (fact.field.clone(), fact_key(&fact.value))),
        );
    }

    /// The automatic decisions of the profile this build replaces, if they
    /// answer the same question.
    pub fn remember(&mut self, previous: &ProfileSynthesis, context: &InvestigationContext) {
        if previous.mode != "anchored" || previous.anchors != context.anchors {
            return;
        }
        for decision in &previous.source_decisions {
            if self.accounts.contains_key(&decision.site_id) {
                self.before.insert(decision.site_id, decision.clone());
            }
        }
    }

    /// `base`, or with decisions to work from a hash of both. `base` alone is
    /// the one Python computes.
    pub fn input_hash(&self, base: String) -> String {
        if self.accounts.is_empty() && self.removed.is_empty() {
            return base;
        }
        let accounts: Vec<(i64, &str)> = self
            .accounts
            .iter()
            .map(|(site_id, state)| (*site_id, state.as_str()))
            .collect();
        let payload = json!({"base": base, "accounts": accounts, "removed": self.removed});
        hex::encode(Sha256::digest(payload.to_string().as_bytes()))
    }

    pub(crate) fn state_of(&self, extraction: &SiteExtraction) -> Option<AccountState> {
        self.accounts.get(&extraction.site_id).copied()
    }

    /// The page as the model may see it.
    pub(crate) fn without_removed(&self, extraction: &SiteExtraction) -> SiteExtraction {
        let mut page = extraction.clone();
        if self.removed.is_empty() {
            return page;
        }
        page.extraction.retain(|field, raw| {
            let gone = |value: &Value| {
                value
                    .as_str()
                    .is_some_and(|text| self.removed.contains(&(field.clone(), fact_key(text))))
            };
            if let Value::Array(items) = raw {
                items.retain(|item| !gone(item));
                !items.is_empty()
            } else {
                !gone(raw)
            }
        });
        page
    }

    /// The automatic decision an unjudged page keeps.
    pub(crate) fn unjudged(&self, extraction: &SiteExtraction) -> SourceDecision {
        match self.before.get(&extraction.site_id) {
            Some(before) if before.disposition != "failed" => {
                SourceDecision::new(extraction, &before.disposition, before.identity_status)
            }
            _ => SourceDecision::new(extraction, "ignored", None),
        }
    }
}

fn is_username_variant(value: &Value, username: &str) -> bool {
    value
        .as_str()
        .is_some_and(|text| profile_fields::is_username_variant(text, username))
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
            decisions.push(SourceDecision::new(extraction, "ignored", None));
            continue;
        }
        merge_extraction(
            &mut strong,
            &extraction.extraction,
            Some(owner_of(extraction, username)),
        );
        decisions.push(SourceDecision::new(extraction, "aggregated", None));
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
        person: None,
        usernames: None,
    }
}

/// `_assemble_anchored_profile`: the anchored profile from final decisions.
pub(crate) fn assemble_anchored_profile(
    username: &str,
    input_hash: &str,
    context: &InvestigationContext,
    evidence: &SynthesisEvidence,
    decisions: &BTreeMap<i64, SourceDecision>,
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
        let profile = match decision.identity_status {
            Some(IdentityStatus::StrongMatch) => &mut strong,
            Some(IdentityStatus::Unsure) => &mut unsure,
            _ => continue,
        };
        merge_extraction(
            profile,
            &extraction.extraction,
            Some(owner_of(extraction, username)),
        );
    }
    // No filter here: both were filtered page by page above, and a person's
    // name must never be one (see `owner_of`).
    let mut visible = Map::new();
    merge_extraction(&mut visible, &strong, None);
    merge_extraction(&mut visible, &unsure, None);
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
        person: None,
        usernames: None,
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
    let mut payload = json!({
        "schema_version": PROFILE_SCHEMA_VERSION,
        "username": username,
        "mode": if anchored { "anchored" } else { "aggregate" },
        "model_key": if anchored { Value::String(model_key.to_owned()) } else { Value::Null },
        "context": serde_json::to_value(context).expect("context serialises"),
        "evidence": {
            "extractions": extractions.iter().map(|e| {
                let mut site = json!({
                    "site_id": e.site_id,
                    "site_name": e.site_name,
                    "site_url": e.site_url,
                    "extraction": e.extraction,
                });
                if let Some(username) = &e.username {
                    site["username"] = json!(username);
                }
                site
            }).collect::<Vec<_>>(),
            "pending_site_ids": pending,
            "invalid_extractions": invalid.iter().map(|i| json!({
                "site_id": i.site_id,
                "site_name": i.site_name,
                "payload_hash": i.payload_hash,
            })).collect::<Vec<_>>(),
        },
        "prompts": if anchored { Value::Object(prompt_fingerprints.clone()) } else { json!({}) },
    });
    if evidence.extractions.iter().any(|e| e.username.is_some()) {
        payload["person"] = json!(true);
    }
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

/// A person's hash: `base` is [`compute_synthesis_input_hash`] under the
/// person's name. Without this a person with no analysed pages yet would hash
/// like a USERNAME of the same name, and the linked set is part of what the
/// profile describes even before any of them has evidence.
pub fn person_input_hash(person: &str, usernames: &[String], base: &str) -> String {
    let mut sorted = usernames.to_vec();
    sorted.sort();
    let payload = json!({"person": person, "usernames": sorted, "base": base});
    let bytes = dumps(
        &payload,
        DumpOptions {
            indent: None,
            sort_keys: true,
            ensure_ascii: true,
            separators: None,
        },
    );
    hex::encode(Sha256::digest(bytes.as_bytes()))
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
            username: None,
        }
    }

    fn page_of(username: &str, id: i64, extraction: Value) -> SiteExtraction {
        SiteExtraction {
            username: Some(username.to_owned()),
            ..site(id, extraction)
        }
    }

    #[test]
    fn each_page_filters_its_own_username_and_never_the_persons_name() {
        let evidence = SynthesisEvidence {
            extractions: vec![
                page_of("alice", 1, json!({"full_name": ["Alice", "Alice Smith"]})),
                page_of(
                    "asmith",
                    2,
                    json!({"full_name": ["Alice"], "usernames": ["asmith"]}),
                ),
            ],
            ..SynthesisEvidence::default()
        };
        let context = InvestigationContext::default();
        let profile = aggregate_synthesis("Alice Smith", "h", &context, &evidence);
        assert_eq!(
            Value::Object(profile.strong_profile),
            // "Alice" is a handle on page 1 and a name on page 2.
            json!({"full_name": ["Alice Smith", "Alice"]})
        );
        assert_eq!(
            profile.source_decisions[1].username.as_deref(),
            Some("asmith")
        );

        let decisions = [
            (1, IdentityStatus::StrongMatch),
            (2, IdentityStatus::Unsure),
        ]
        .into_iter()
        .zip(&evidence.extractions)
        .map(|((id, status), page)| (id, SourceDecision::new(page, "included", Some(status))))
        .collect();
        let anchored =
            assemble_anchored_profile("Alice Smith", "h", &context, &evidence, &decisions, vec![]);
        let shown: Vec<&str> = anchored
            .provenance
            .iter()
            .map(|p| p.value.as_str())
            .collect();
        assert_eq!(shown, ["Alice Smith", "Alice"]);
    }

    #[test]
    fn a_username_profile_never_mentions_the_person_fields() {
        let evidence = SynthesisEvidence {
            extractions: vec![site(1, json!({"bio": ["x"]}))],
            ..SynthesisEvidence::default()
        };
        let stored = aggregate_synthesis("u", "h", &InvestigationContext::default(), &evidence)
            .to_stored_json();
        assert!(!stored.contains("person"));
        assert!(!stored.contains("usernames"));
        let bytes = synthesis_input_bytes(
            "u",
            "m",
            &InvestigationContext::default(),
            &evidence,
            &Map::new(),
        );
        assert!(!String::from_utf8(bytes).unwrap().contains("person"));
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
