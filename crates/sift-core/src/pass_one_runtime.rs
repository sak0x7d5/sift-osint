//! Seeding the Pass 1 key vocabulary from what is already stored (port of
//! `pass_one_runtime.py`).
//!
//! Not bridged. The Python function is an async glue step between the
//! database and `ai_engine`'s key registry and validator, none of which are
//! ported yet, so there is no pure-function boundary to cross. What it
//! decides -- which stored extractions count -- is ported here as a pure
//! function over the records and the validator, for `sift-ai` to call once
//! those pieces exist.

use std::collections::HashSet;

use indexmap::IndexMap;
use serde_json::Value;

/// A validated Pass 1 extraction: key -> nonempty list of values.
pub type Extraction = IndexMap<String, Vec<String>>;

/// The fields of a stored result this step reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceRecord {
    /// The result row's site id.
    pub site_id: i64,
    /// The stored extraction JSON, if any.
    pub ai_extraction: Option<String>,
    /// The contract hash the extraction was made under.
    pub ai_extraction_contract_hash: Option<String>,
}

/// Something that learns key names per username (`PassOneKeyRegistry`).
pub trait KeyRegistry {
    /// Replace what is known for `username` with the keys of `extractions`.
    fn seed(&mut self, username: &str, extractions: &[Extraction]);
}

/// The extractions that count, in the records' order (deterministic
/// result-id order, as the database returns them).
///
/// A record is skipped when its site is excluded, when it has no extraction,
/// when the extraction was made under another contract, when it does not
/// parse or validate, or when it validates to nothing. A stale or broken row
/// must not teach the vocabulary, and must not stop the others from doing so.
pub fn current_contract_extractions<E>(
    records: &[EvidenceRecord],
    contract_hash: &str,
    exclude_site_ids: &[i64],
    validate: impl Fn(&Value) -> Result<Extraction, E>,
) -> Vec<Extraction> {
    let excluded: HashSet<i64> = exclude_site_ids.iter().copied().collect();
    records
        .iter()
        .filter(|record| !excluded.contains(&record.site_id))
        .filter(|record| record.ai_extraction_contract_hash.as_deref() == Some(contract_hash))
        .filter_map(|record| record.ai_extraction.as_deref())
        .filter_map(|text| serde_json::from_str::<Value>(text).ok())
        .filter_map(|parsed| validate(&parsed).ok())
        .filter(|validated| !validated.is_empty())
        .collect()
}

/// Seed current-contract key names for `username` into `registry`.
pub fn hydrate_pass_one_key_registry<E>(
    registry: &mut impl KeyRegistry,
    records: &[EvidenceRecord],
    username: &str,
    contract_hash: &str,
    exclude_site_ids: &[i64],
    validate: impl Fn(&Value) -> Result<Extraction, E>,
) {
    let extractions =
        current_contract_extractions(records, contract_hash, exclude_site_ids, validate);
    registry.seed(username, &extractions);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Vec<(String, Vec<Extraction>)>);

    impl KeyRegistry for Recorder {
        fn seed(&mut self, username: &str, extractions: &[Extraction]) {
            self.0.push((username.to_owned(), extractions.to_vec()));
        }
    }

    fn record(site_id: i64, extraction: Option<&str>, hash: Option<&str>) -> EvidenceRecord {
        EvidenceRecord {
            site_id,
            ai_extraction: extraction.map(str::to_owned),
            ai_extraction_contract_hash: hash.map(str::to_owned),
        }
    }

    /// Accepts `{key: [str, ...]}` and nothing else.
    fn validate(value: &Value) -> Result<Extraction, ()> {
        let object = value.as_object().ok_or(())?;
        object
            .iter()
            .map(|(key, values)| {
                let list = values.as_array().ok_or(())?;
                let strings = list
                    .iter()
                    .map(|v| v.as_str().map(str::to_owned).ok_or(()))
                    .collect::<Result<Vec<_>, ()>>()?;
                Ok((key.clone(), strings))
            })
            .collect()
    }

    #[test]
    fn seeds_only_current_valid_nonempty_extractions_in_order() {
        let records = [
            record(1, Some(r#"{"bio": ["b"]}"#), Some("h")),
            record(2, Some(r#"{"full_name": ["x"]}"#), Some("old")),
            record(3, None, Some("h")),
            record(4, Some("not json"), Some("h")),
            record(5, Some(r#"{"bio": "not a list"}"#), Some("h")),
            record(6, Some("{}"), Some("h")),
            record(7, Some(r#"{"skills": ["rust"]}"#), Some("h")),
            record(8, Some(r#"{"excluded": ["y"]}"#), Some("h")),
        ];
        let mut registry = Recorder::default();
        hydrate_pass_one_key_registry(&mut registry, &records, "alice", "h", &[8], validate);
        let keys: Vec<Vec<&str>> = registry.0[0]
            .1
            .iter()
            .map(|e| e.keys().map(String::as_str).collect())
            .collect();
        assert_eq!(registry.0[0].0, "alice");
        assert_eq!(keys, [vec!["bio"], vec!["skills"]]);
    }
}
