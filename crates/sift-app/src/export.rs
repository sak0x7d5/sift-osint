//! `show --json`, byte for byte (`show._as_json` plus `print`).

use serde_json::Value as Json;
use sift_store::pyjson::{DumpOptions, dumps};

use crate::library::UsernameRecord;

/// What `sift-osint show <usernames...> --json` prints for these records: a
/// JSON array, `indent=2`, `sort_keys=True`, `ensure_ascii=True` (redirected
/// stdout on Windows is cp1252, so raw non-ASCII would crash a `> file`), with
/// `print`'s trailing newline.
///
/// `_as_json` pops `profile` and sets it back on EVERY record, so an unknown
/// username is written as `{"known": false, "profile": null, "username": ...}`
/// here even though the record itself carries only `username` and `known`.
///
/// Callers must only export records built with the Pass 1 contract hash
/// ([`crate::RecordView::analysis_counts_known`]); otherwise the two analysis
/// counts in the file are placeholders, not counts.
pub fn export_json(records: &[UsernameRecord]) -> String {
    let payload: Vec<Json> = records.iter().map(record_payload).collect();
    let mut text = dumps(
        &Json::Array(payload),
        DumpOptions {
            indent: Some(2),
            sort_keys: true,
            ensure_ascii: true,
            separators: None,
        },
    );
    text.push('\n');
    text
}

fn record_payload(record: &UsernameRecord) -> Json {
    // Serialising these types cannot fail (string keys, no non-finite floats
    // reach a `Value`), but a failure must not panic across the boundary:
    // it degrades to the bare identity of the record.
    let mut value = serde_json::to_value(record).unwrap_or_else(
        |_| serde_json::json!({"username": record.username(), "known": record.is_known()}),
    );
    if let Json::Object(map) = &mut value {
        map.entry("profile").or_insert(Json::Null);
    }
    value
}
