//! `get_record` + `export_json` against `tests/golden/show`: the bytes
//! `sift-osint show <username> --json` printed over `sample.sqlite`.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::Value as Json;
use sift_app::{
    AppError, Contract, ErrorCode, UsernameRecord, export_json, get_extractions, get_record,
    list_usernames,
};
use sift_store::db::SiftDb;

fn golden(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(relative)
}

fn read_json(relative: &str) -> Json {
    let text = std::fs::read_to_string(golden(relative)).expect("golden file");
    serde_json::from_str(&text).expect("golden json")
}

/// The Pass 1 contract hash the goldens were made under. Read from the
/// fixture, never hard-coded: the library takes it as a parameter for exactly
/// this reason.
fn contract_hash() -> String {
    read_json("hashes.json")["pass_one_contract"]["contract_hash"]
        .as_str()
        .expect("contract_hash")
        .to_owned()
}

/// Each `show <username> --json` case in commands.json: (username, golden).
fn json_cases() -> Vec<(String, String)> {
    let commands = read_json("show/commands.json");
    let cases: Vec<(String, String)> = commands["commands"]
        .as_array()
        .expect("commands")
        .iter()
        .filter_map(|command| {
            let argv: Vec<&str> = command["argv"]
                .as_array()?
                .iter()
                .filter_map(Json::as_str)
                .collect();
            match argv.as_slice() {
                ["show", username, "--json"] => Some((
                    (*username).to_owned(),
                    command["stdout_file"].as_str()?.to_owned(),
                )),
                _ => None,
            }
        })
        .collect();
    // The unknown user and the non-ASCII user are both among them.
    assert!(cases.iter().any(|(user, _)| user == "nobody_here"));
    assert!(cases.iter().any(|(user, _)| !user.is_ascii()));
    cases
}

/// A private copy of the golden database, opened read-only.
fn open_copy(dir: &tempfile::TempDir) -> (SiftDb, PathBuf) {
    let path = dir.path().join("sample.sqlite");
    std::fs::copy(golden("sample.sqlite"), &path).expect("copy");
    let db = SiftDb::open_read_only(path.to_str().expect("utf-8 path")).expect("open read-only");
    (db, path)
}

#[test]
fn export_matches_show_json_byte_for_byte() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);
    let hash = contract_hash();

    for (username, stdout_file) in json_cases() {
        let view = get_record(&db, &username, Some(&hash)).expect("record");
        assert!(view.analysis_counts_known);
        let expected = std::fs::read_to_string(golden(&stdout_file)).expect("golden output");
        let actual = export_json(&[view.record]);
        assert_eq!(actual, expected, "{username} ({stdout_file})");
    }
}

#[test]
fn without_the_hash_only_the_two_counts_are_unknown() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);

    for (username, stdout_file) in json_cases() {
        let view = get_record(&db, &username, None).expect("record");
        assert!(!view.analysis_counts_known, "{username}");

        let actual: Json = serde_json::from_str(&export_json(std::slice::from_ref(&view.record)))
            .expect("export parses");
        let mut expected = read_json(&stdout_file);
        if let UsernameRecord::Known(record) = &view.record {
            assert_eq!(record.pending_analysis, 0);
            assert_eq!(record.usable_evidence, 0);
            // Everything else equals the golden: put the placeholders back
            // to the golden's values and compare the whole record.
            let entry = &mut expected[0];
            entry["pending_analysis"] = Json::from(0);
            entry["usable_evidence"] = Json::from(0);
        }
        assert_eq!(actual, expected, "{username}");
    }
}

#[test]
fn an_unknown_username_is_only_its_name_and_known_false() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);

    let view = get_record(&db, "nobody_here", None).expect("record");
    assert_eq!(
        serde_json::to_value(&view.record).expect("json"),
        serde_json::json!({"username": "nobody_here", "known": false})
    );
}

#[test]
fn reading_records_leaves_the_database_unchanged() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("sample.sqlite");
    std::fs::copy(golden("sample.sqlite"), &path).expect("copy");
    let fingerprint = |path: &Path| -> (Vec<u8>, SystemTime) {
        (
            std::fs::read(path).expect("bytes"),
            std::fs::metadata(path)
                .and_then(|meta| meta.modified())
                .expect("mtime"),
        )
    };
    let before = fingerprint(&path);

    let db = SiftDb::open_read_only(path.to_str().expect("utf-8 path")).expect("open");
    let hash = contract_hash();
    for listing in list_usernames(&db).expect("list") {
        get_record(&db, &listing.username, Some(&hash)).expect("record");
        get_extractions(&db, &listing.username, Some(&hash)).expect("extractions");
    }
    get_record(&db, "nobody_here", Some(&hash)).expect("unknown");
    db.close().expect("close");

    assert_eq!(fingerprint(&path), before);
}

#[test]
fn list_matches_the_stored_usernames() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);
    let listing = list_usernames(&db).expect("list");
    let golden_user = listing
        .iter()
        .find(|entry| entry.username == "golden_user")
        .expect("golden_user listed");
    assert_eq!(golden_user.total_sites, 8);
    assert_eq!(golden_user.claimed_sites, 4);
    assert!(golden_user.has_profile);
    assert_eq!(
        golden_user.last_scanned_at.as_deref(),
        Some("2026-03-01 12:08:00")
    );
    // Most recently scanned first.
    let dates: Vec<_> = listing
        .iter()
        .map(|entry| entry.last_scanned_at.clone())
        .collect();
    let mut sorted = dates.clone();
    sorted.sort_by(|left, right| right.cmp(left));
    assert_eq!(dates, sorted);
}

#[test]
fn extractions_carry_facts_counts_and_contract() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);
    let hash = contract_hash();

    let extractions = get_extractions(&db, "golden_user", Some(&hash)).expect("extractions");
    // Every claimed site, analysed or not, in the store's order.
    let names: Vec<&str> = extractions.iter().map(|e| e.site_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "ExampleSite Alpha",
            "ExampleSite Beta",
            "ExampleSite Gamma",
            "ExampleSite Theta"
        ]
    );
    let alpha = &extractions[0];
    let facts = alpha.facts.as_ref().expect("analysed");
    assert_eq!(
        facts.keys().map(String::as_str).collect::<Vec<_>>(),
        ["full_name", "location", "bio"],
        "stored key order"
    );
    assert_eq!(facts["location"], ["Z\u{fc}rich"]);
    assert_eq!(alpha.fact_count, 3);
    assert_eq!(alpha.contract, Contract::Current);
    assert_eq!(alpha.model.as_deref(), Some("golden-model-q4"));

    let gamma = &extractions[2];
    assert_eq!(gamma.facts, None, "never analysed");
    assert_eq!(gamma.fact_count, 0);
    assert_eq!(gamma.contract, Contract::Unknown);

    // Without the hash, nothing claims to be current or superseded.
    for extraction in get_extractions(&db, "golden_user", None).expect("extractions") {
        assert_eq!(extraction.contract, Contract::Unknown);
    }

    // The wire shape: facts is an object of string lists.
    let wire = serde_json::to_value(alpha).expect("json");
    assert_eq!(
        wire["facts"]["full_name"],
        serde_json::json!(["Ada Example"])
    );
    assert_eq!(wire["contract"], "current");
}

#[test]
fn a_superseded_extraction_is_reported_as_such() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (db, _) = open_copy(&dir);
    let extractions =
        get_extractions(&db, "golden_user", Some("a-different-contract")).expect("extractions");
    assert_eq!(extractions[0].contract, Contract::Superseded);
}

#[test]
fn one_bad_row_or_profile_does_not_cost_the_record() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("damaged.sqlite");
    std::fs::copy(golden("sample.sqlite"), &path).expect("copy");
    {
        let connection = rusqlite::Connection::open(&path).expect("open rw");
        connection
            .execute_batch(
                "UPDATE usernames SET profile_summary = '{\"schema_version\": 7}'
                     WHERE username = 'golden_user';
                 INSERT INTO results (username_id, site_name, status)
                     SELECT id, X'00ff', X'00' FROM usernames WHERE username = 'golden_user';",
            )
            .expect("damage");
    }
    let db = SiftDb::open_read_only(path.to_str().expect("utf-8")).expect("open");
    let view = get_record(&db, "golden_user", Some(&contract_hash())).expect("record");
    let UsernameRecord::Known(record) = view.record else {
        panic!("golden_user is known");
    };
    assert!(record.profile_unreadable);
    assert_eq!(record.profile, None);
    // The undecodable row is counted by the overview, skipped by the lists.
    assert_eq!(record.sites_checked, 9);
    assert_eq!(record.accounts.len(), 4);
    assert_eq!(record.unresolved.len(), 3);
}

#[test]
fn a_missing_database_is_a_database_error_value() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("absent.db");
    let error: AppError = SiftDb::open_read_only(path.to_str().expect("utf-8"))
        .err()
        .expect("must fail")
        .into();
    assert_eq!(error.code, ErrorCode::DatabaseUnavailable);
    assert!(!path.exists());
}
