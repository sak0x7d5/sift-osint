//! The Field Desk reads: `list_cases`, `shared_facts`, `list_sites`,
//! `get_settings` and `get_calibrations`, against `tests/golden/sample.sqlite`
//! and against scratch databases for the cases the golden file lacks. Every
//! read goes through a read-only connection; nothing here touches a real
//! per-user file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use serde_json::json;
use sift_app::{
    CALIBRATION_TTL_SECONDS, Confidence, ProfileState, StatusCounts, get_calibrations,
    get_settings, list_cases, list_sites, parse_iso_seconds, shared_facts,
};
use sift_store::db::{Calibration, SaveResult, SiftDb};

fn golden_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/golden/sample.sqlite")
}

/// A private, per-process copy of the golden database. SQLite leaves
/// `-shm`/`-wal` files beside whatever it opens in WAL mode, and those beside
/// the fixture break the Python golden-baseline tests, so nothing here ever
/// opens `tests/golden/sample.sqlite` itself.
fn sample() -> PathBuf {
    static COPY: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    COPY.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("sift-golden-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir for the golden copy");
        let path = dir.join("sample.sqlite");
        std::fs::copy(golden_source(), &path).expect("copy sample.sqlite");
        path
    })
    .clone()
}

fn golden() -> SiftDb {
    SiftDb::open_read_only(&sample().to_string_lossy()).expect("golden opens read-only")
}

fn profile(strong: serde_json::Value, unsure: serde_json::Value) -> String {
    json!({
        "schema_version": 8,
        "username": "u",
        "input_hash": "h",
        "mode": "aggregate",
        "resolution_status": "aggregated",
        "completeness": "complete",
        "strong_profile": strong,
        "unsure_profile": unsure
    })
    .to_string()
}

/// A scratch database: each username gets one Claimed result and the given
/// stored profile (None: no profile). Returned reopened READ-ONLY.
fn scratch(dir: &tempfile::TempDir, cases: &[(&str, Option<String>)]) -> SiftDb {
    let path = dir.path().join("scratch.db");
    let db = SiftDb::open(&path.to_string_lossy()).expect("scratch db");
    for (username, summary) in cases {
        let mut result = SaveResult::new(username, "ExampleSite");
        result.status = Value::Text("Claimed".to_owned());
        db.save_result(&result).expect("save");
        if let Some(summary) = summary {
            db.update_username_profile_summary(username, summary, None)
                .expect("profile");
        }
    }
    db.close().expect("close");
    SiftDb::open_read_only(&path.to_string_lossy()).expect("read-only")
}

// ---------------------------------------------------------------- list_cases

#[test]
fn golden_cases_count_every_stored_status() {
    let cases = list_cases(&golden(), None).expect("cases");
    let names: Vec<&str> = cases.iter().map(|case| case.username.as_str()).collect();
    // Most recently scanned first, as list_usernames orders them.
    assert_eq!(names, ["zo\u{eb}_\u{674e}\u{96f7}", "golden_user"]);

    let golden_user = &cases[1];
    assert_eq!(golden_user.sites_checked, 8);
    assert_eq!(
        golden_user.counts,
        StatusCounts {
            found: 4,
            absent: 1,
            inconclusive: 1,
            blocked: 1,
            rejected: 1
        }
    );
    assert_eq!(golden_user.fetched_without_browser, 2);
    assert_eq!(golden_user.profile, ProfileState::Built);
    assert!(golden_user.profile_updated_at.is_some());
    assert_eq!(golden_user.confident_facts, 4);
    assert_eq!(golden_user.pending_analysis, None);
    assert_eq!(
        golden_user.last_scanned_at.as_deref(),
        Some("2026-03-01 12:08:00")
    );

    let nonascii = &cases[0];
    assert_eq!(nonascii.sites_checked, 5);
    assert_eq!(
        nonascii.counts,
        StatusCounts {
            found: 2,
            absent: 2,
            inconclusive: 1,
            blocked: 0,
            rejected: 0
        }
    );
    assert_eq!(nonascii.fetched_without_browser, 2);
    assert_eq!(nonascii.profile, ProfileState::None);
    assert_eq!(nonascii.profile_updated_at, None);
    assert_eq!(nonascii.confident_facts, 0);

    // Counts add up to the rows stored.
    for case in &cases {
        let c = case.counts;
        assert_eq!(
            c.found + c.absent + c.inconclusive + c.blocked + c.rejected,
            case.sites_checked
        );
    }
}

#[test]
fn pending_analysis_is_counted_only_with_a_contract_hash() {
    let cases = list_cases(&golden(), Some("no-such-hash")).expect("cases");
    // Under a hash nothing matches, every claimed page is pending.
    assert_eq!(cases[1].pending_analysis, Some(4));
    assert!(cases.iter().all(|case| case.pending_analysis.is_some()));
}

#[test]
fn an_unparseable_profile_is_unreadable_and_an_unknown_status_inconclusive() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("scratch.db");
    let db = SiftDb::open(&path.to_string_lossy()).expect("db");
    let mut odd = SaveResult::new("broken", "Odd");
    odd.status = Value::Text("Something new".to_owned());
    odd.transport = Value::Text("http".to_owned());
    db.save_result(&odd).expect("save");
    db.update_username_profile_summary("broken", "{not json", None)
        .expect("profile");
    let mut wrong = SaveResult::new("wrong_schema", "Odd");
    wrong.status = Value::Text("Claimed".to_owned());
    db.save_result(&wrong).expect("save");
    db.update_username_profile_summary("wrong_schema", r#"{"schema_version": 7}"#, None)
        .expect("profile");
    db.close().expect("close");
    let db = SiftDb::open_read_only(&path.to_string_lossy()).expect("ro");

    let cases = list_cases(&db, None).expect("cases");
    let broken = cases.iter().find(|c| c.username == "broken").expect("row");
    assert_eq!(broken.profile, ProfileState::Unreadable);
    assert_eq!(broken.confident_facts, 0);
    assert_eq!(broken.counts.inconclusive, 1);
    assert_eq!(broken.fetched_without_browser, 1);
    let wrong = cases
        .iter()
        .find(|c| c.username == "wrong_schema")
        .expect("row");
    assert_eq!(wrong.profile, ProfileState::Unreadable);
    assert_eq!(wrong.counts.found, 1);

    let wire = serde_json::to_value(broken).expect("json");
    assert_eq!(wire["profile"], "unreadable");
    assert_eq!(wire["pending_analysis"], serde_json::Value::Null);
    assert_eq!(
        wire["counts"],
        json!({"found": 0, "absent": 0, "inconclusive": 1, "blocked": 0, "rejected": 0})
    );
}

// -------------------------------------------------------------- shared_facts

#[test]
fn the_golden_database_shares_nothing() {
    // Only one username there has a profile.
    assert_eq!(shared_facts(&golden()).expect("facts"), Vec::new());
}

#[test]
fn shared_facts_match_exactly_and_never_fuzzily() {
    let dir = tempfile::tempdir().expect("tempdir");
    let db = scratch(
        &dir,
        &[
            (
                "alpha",
                Some(profile(
                    json!({"email": ["x@y.com"], "name": "Alice Smith", "location": ["Paris"]}),
                    json!({}),
                )),
            ),
            (
                "bravo",
                Some(profile(
                    // Inner whitespace differs: NOT the same value.
                    json!({"name": ["Alice  Smith"], "count": 3}),
                    // Surrounding whitespace is stripped: the same value.
                    json!({"email": ["  x@y.com\n"], "location": "Paris"}),
                )),
            ),
            (
                "charlie",
                Some(profile(
                    // Different case: NOT the same value.
                    json!({"email": ["X@Y.com"], "location": ["Paris", 7, null]}),
                    // Also UNSURE: shown once, as CONFIDENT.
                    json!({"location": ["Paris"], "name": ["alice smith"]}),
                )),
            ),
            ("delta", Some("{\"unreadable\": true".to_owned())),
            ("echo", None),
        ],
    );

    let facts = shared_facts(&db).expect("facts");
    let wire = serde_json::to_value(&facts).expect("json");
    assert_eq!(
        wire,
        json!([
            {"field": "location", "value": "Paris", "holders": [
                {"username": "alpha", "confidence": "confident"},
                {"username": "bravo", "confidence": "unsure"},
                {"username": "charlie", "confidence": "confident"}
            ]},
            {"field": "email", "value": "x@y.com", "holders": [
                {"username": "alpha", "confidence": "confident"},
                {"username": "bravo", "confidence": "unsure"}
            ]}
        ])
    );
    assert_eq!(facts[0].holders[1].confidence, Confidence::Unsure);

    // The case list agrees on what counts as a CONFIDENT value.
    let cases = list_cases(&db, None).expect("cases");
    let confident: HashMap<&str, i64> = cases
        .iter()
        .map(|case| (case.username.as_str(), case.confident_facts))
        .collect();
    assert_eq!(confident["alpha"], 3);
    assert_eq!(confident["bravo"], 1, "a number is not a displayable value");
    assert_eq!(confident["charlie"], 2);
    assert_eq!(confident["delta"], 0);
    assert_eq!(confident["echo"], 0);
}

// ---------------------------------------------------------------- list_sites

#[test]
fn sites_come_from_the_bundled_manifest_by_category_then_name() {
    let sites = list_sites().expect("sites");
    assert!(sites.len() > 100, "{}", sites.len());
    let mut categories: Vec<&str> = sites
        .iter()
        .filter_map(|site| site.category.as_deref())
        .collect();
    categories.dedup();
    let mut distinct = categories.clone();
    distinct.sort_unstable();
    distinct.dedup();
    assert_eq!(
        categories.len(),
        distinct.len(),
        "categories are contiguous"
    );
    assert!(distinct.len() >= 5, "{distinct:?}");
    for pair in sites.windows(2) {
        let key = |site: &sift_app::SiteInfo| {
            (
                site.category.is_none(),
                site.category.clone(),
                site.name.to_lowercase(),
            )
        };
        assert!(key(&pair[0]) <= key(&pair[1]), "{pair:?}");
    }
    assert!(sites.iter().any(|site| site.nsfw));
    assert!(sites.iter().all(|site| !site.name.is_empty()));
    assert!(
        sites
            .iter()
            .filter_map(|site| site.url_main.as_deref())
            .all(|url| url.starts_with("http"))
    );
}

// -------------------------------------------------------------- get_settings

fn env(config: &Path) -> HashMap<String, String> {
    HashMap::from([(
        "SIFT_CONFIG".to_owned(),
        config.to_string_lossy().into_owned(),
    )])
}

#[test]
fn settings_missing_ok_unreadable_and_newer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let config = dir.path().join("nested").join("config.toml");

    let view = get_settings(&env(&config));
    let wire = serde_json::to_value(&view).expect("json");
    assert_eq!(wire["state"], "missing");
    assert_eq!(wire["path"], config.to_string_lossy().as_ref());
    assert_eq!(wire["values"]["ai"], serde_json::Value::Null);
    assert_eq!(wire["defaults"]["ai"]["base_url"], "http://127.0.0.1:8080");
    assert_eq!(wire["defaults"]["ai"]["model"], "");
    assert_eq!(wire["values"]["scan"]["transport"], "auto");
    assert_eq!(wire["values"]["output"]["theme"], "sift");
    assert_eq!(wire["values"]["output"]["density"], "comfortable");
    assert_eq!(wire["env_overrides"], json!({}));
    assert_eq!(
        wire["choices"]["concurrency"],
        json!([1, 5, 10, 20, 30, 50, 75, 100])
    );
    assert_eq!(
        wire["choices"]["theme"].as_array().expect("themes").len(),
        10
    );
    assert!(
        !config.parent().expect("parent").exists(),
        "created a folder"
    );

    std::fs::create_dir_all(config.parent().expect("parent")).expect("dir");
    std::fs::write(
        &config,
        "version = 9\n\n[ai]\nprovider = \"llamacpp\"\nbase_url = \"http://127.0.0.1:9090\"\n\
         model = \"m.gguf\"\n\n[scan]\nconcurrency = 50\n\n[output]\ntheme = \"nord\"\n",
    )
    .expect("config");
    let before = std::fs::read(&config).expect("bytes");
    let mut environment = env(&config);
    environment.insert(
        "LLAMA_SERVER_BASE_URL".to_owned(),
        "http://127.0.0.1:7070".to_owned(),
    );
    let wire = serde_json::to_value(get_settings(&environment)).expect("json");
    assert_eq!(wire["state"], "ok");
    assert_eq!(wire["values"]["ai"]["model"], "m.gguf");
    assert_eq!(wire["values"]["ai"]["base_url"], "http://127.0.0.1:9090");
    assert_eq!(wire["values"]["scan"]["concurrency"], 50);
    assert_eq!(wire["values"]["scan"]["timeout"], 60, "default filled in");
    assert_eq!(wire["values"]["output"]["theme"], "nord");
    assert_eq!(wire["defaults"]["output"]["theme"], "sift");
    assert_eq!(
        wire["env_overrides"],
        json!({"base_url": "http://127.0.0.1:7070"})
    );
    assert_eq!(
        std::fs::read(&config).expect("bytes"),
        before,
        "never written"
    );

    std::fs::write(&config, "this is = = not toml").expect("w");
    let wire = serde_json::to_value(get_settings(&env(&config))).expect("json");
    assert_eq!(wire["state"], "unreadable");
    assert_eq!(wire["values"]["scan"]["concurrency"], 30, "defaults shown");

    // `density` is a config key now: read, not refused.
    std::fs::write(&config, "[output]\ndensity = \"compact\"\n").expect("w");
    let wire = serde_json::to_value(get_settings(&env(&config))).expect("json");
    assert_eq!(wire["state"], "ok");
    assert_eq!(wire["values"]["output"]["density"], "compact");
    // The shared loader still refuses keys it does not know.
    std::fs::write(&config, "[output]\nbogus = 1\n").expect("w");
    assert_eq!(
        serde_json::to_value(get_settings(&env(&config))).expect("json")["state"],
        "unreadable"
    );

    std::fs::write(&config, "version = 99\n").expect("w");
    assert_eq!(
        serde_json::to_value(get_settings(&env(&config))).expect("json")["state"],
        "newer_version"
    );
}

// ---------------------------------------------------------- get_calibrations

fn at(text: &str) -> i64 {
    parse_iso_seconds(text).expect("timestamp")
}

#[test]
fn golden_calibrations_are_fresh_for_14_days_then_stale() {
    let db = golden();
    let fresh = get_calibrations(&db, at("2026-03-05T00:00:00Z"), None).expect("rows");
    let names: Vec<&str> = fresh.iter().map(|row| row.site_name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Caf\u{e9} M\u{fc}nch",
            "ExampleSite Alpha",
            "ExampleSite Beta",
            "ExampleSite Zeta"
        ]
    );
    assert!(fresh.iter().all(|row| !row.stale));
    let tiers: Vec<&str> = fresh.iter().map(|row| row.tier.as_str()).collect();
    assert_eq!(tiers, ["http", "http", "browser", "unverified"]);

    let calibrated = at("2026-03-01T10:00:00+00:00");
    let edge = get_calibrations(&db, calibrated + CALIBRATION_TTL_SECONDS, None).expect("rows");
    assert!(
        edge.iter().all(|row| !row.stale),
        "exactly 14 days is fresh"
    );
    let late = get_calibrations(&db, calibrated + CALIBRATION_TTL_SECONDS + 1, None).expect("rows");
    assert!(late.iter().all(|row| row.stale));
    let early = get_calibrations(&db, calibrated - 1, None).expect("rows");
    assert!(early.iter().all(|row| row.stale), "a future date is stale");
}

#[test]
fn calibrations_skip_bad_rows_and_a_missing_table_is_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("cal.db");
    let db = SiftDb::open(&path.to_string_lossy()).expect("db");
    for (site, tier, when) in [
        ("good", "browser", "2026-03-01T10:00:00+00:00"),
        ("odd tier", "warp", "2026-03-01T10:00:00+00:00"),
        ("bad date", "http", "last tuesday"),
    ] {
        db.save_calibration(&Calibration {
            site_name: Value::Text(site.to_owned()),
            tier: Value::Text(tier.to_owned()),
            manifest_fingerprint: Value::Text("f".to_owned()),
            calibrated_at: Value::Text(when.to_owned()),
            reason: Value::Null,
            detail: Value::Null,
            known_user: Value::Text("someone".to_owned()),
        })
        .expect("save");
    }
    db.close().expect("close");
    let db = SiftDb::open_read_only(&path.to_string_lossy()).expect("ro");
    let rows = get_calibrations(&db, at("2026-03-02T00:00:00Z"), None).expect("rows");
    let summary: Vec<(&str, bool)> = rows
        .iter()
        .map(|row| (row.site_name.as_str(), row.stale))
        .collect();
    assert_eq!(summary, [("bad date", true), ("good", false)]);
    assert_eq!(rows[1].known_user.as_deref(), Some("someone"));

    // With the current rule fingerprints: a row made against another rule,
    // or for a site the manifest no longer has, is stale however recent.
    let current: std::collections::HashMap<String, String> = [
        ("good".to_owned(), "f".to_owned()),
        ("bad date".to_owned(), "f".to_owned()),
    ]
    .into_iter()
    .collect();
    let rows = get_calibrations(&db, at("2026-03-02T00:00:00Z"), Some(&current)).expect("rows");
    assert!(!rows[1].stale, "same rule, fresh date");
    let changed: std::collections::HashMap<String, String> =
        [("good".to_owned(), "g".to_owned())].into_iter().collect();
    let rows = get_calibrations(&db, at("2026-03-02T00:00:00Z"), Some(&changed)).expect("rows");
    assert!(rows[1].stale, "the rule changed");
    let rows =
        get_calibrations(&db, at("2026-03-02T00:00:00Z"), Some(&Default::default())).expect("rows");
    assert!(rows.iter().all(|row| row.stale), "retired sites are stale");
    db.close().expect("close");

    // A database that predates calibration has no table at all.
    let connection = rusqlite::Connection::open(&path).expect("raw");
    connection
        .execute_batch("DROP TABLE site_calibration")
        .expect("drop");
    drop(connection);
    let db = SiftDb::open_read_only(&path.to_string_lossy()).expect("ro");
    assert_eq!(get_calibrations(&db, 0, None).expect("rows"), Vec::new());
}
