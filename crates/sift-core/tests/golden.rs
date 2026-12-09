//! Parity against the Phase 0 golden files in `tests/golden/`, which
//! `devel/rs_port/make_golden.py` writes from the Python implementation.

use std::path::PathBuf;

use serde_json::Value;
use sift_core::detection::{Rule, evaluate};
use sift_core::pyregex::PyRegex;
use sift_core::wmn::{self, EntryOutcome};

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn golden(relative: &str) -> Value {
    let path = repo_root().join("tests").join("golden").join(relative);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

#[test]
fn every_detection_case_gives_the_python_verdict() {
    let cases = golden("detection/cases.json");
    let cases = cases["cases"].as_array().expect("cases array");
    assert!(cases.len() > 1000);
    for case in cases {
        let rule: Rule = serde_json::from_value(case["rule"].clone()).expect("rule");
        let status = case["status"].as_i64();
        let body = case["body"].as_str();
        let verdict = evaluate(&rule, status, body);
        let expected = &case["verdict"];
        assert_eq!(verdict.exists, expected["exists"].as_bool(), "{case}");
        assert_eq!(
            verdict.confidence.as_str(),
            expected["confidence"],
            "{case}"
        );
        assert_eq!(
            verdict.reason,
            expected["reason"].as_str().unwrap_or_default(),
            "{case}"
        );
    }
}

#[test]
fn bundled_manifest_adapts_to_the_golden_output() {
    let manifest = wmn::adapt_wmn_text(wmn::BUNDLED_WMN_MANIFEST, "bundled").expect("adapts");
    let expected = golden("manifest.adapted.json");
    let expected = expected.as_object().expect("object");
    // The golden file is written with sorted keys, so order is compared by the
    // Python-side parity test (tests/test_rs_parity_core.py), not here.
    let mut names: Vec<&String> = manifest.sites.keys().collect();
    names.sort();
    let mut expected_names: Vec<&String> = expected.keys().collect();
    expected_names.sort();
    assert_eq!(names, expected_names);
    for (name, record) in &manifest.sites {
        let actual = serde_json::to_value(record).expect("serialises");
        assert_eq!(&actual, &expected[name], "{name}");
    }
    let rejected = golden("manifest.rejected.json");
    let rejected: Vec<wmn::WmnRejection> = serde_json::from_value(rejected).expect("rejections");
    assert_eq!(manifest.rejected, rejected);
}

#[test]
fn no_bundled_entry_needs_the_python_fallback() {
    let raw: Value = serde_json::from_str(wmn::BUNDLED_WMN_MANIFEST).expect("parses");
    for entry in raw["sites"].as_array().expect("sites") {
        let entry = entry.as_object().expect("object");
        assert!(
            !matches!(wmn::adapt_entry(entry), EntryOutcome::Unsupported(_)),
            "{:?} would fall back to Python",
            entry.get("name")
        );
        assert!(wmn::entry_name(entry).is_some());
    }
}

#[test]
fn every_legacy_regex_compiles_and_agrees_on_the_known_username() {
    let regexes = golden("regexes.json");
    let patterns = regexes["patterns"].as_array().expect("patterns");
    assert_eq!(patterns.len(), 57);
    for entry in patterns {
        let pattern = entry["pattern"].as_str().expect("pattern");
        let compiled = PyRegex::new(pattern).unwrap_or_else(|e| panic!("{pattern}: {e}"));
        for site in entry["sites"].as_array().expect("sites") {
            let username = site["username_claimed"].as_str().expect("username");
            let expected = site["python_re_search_matches"].as_bool().expect("bool");
            assert_eq!(
                compiled.search(username),
                expected,
                "{pattern} on {username:?}"
            );
        }
    }
}
