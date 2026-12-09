//! The Phase 0 reference outputs in `tests/golden/`, reproduced by the Rust
//! port: the database schema and rows, the settings resolver and config
//! writer, and path resolution.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use rusqlite::types::Value;
use serde_json::{Map, Value as Json, json};
use sift_store::config::{load_settings_or_default, serialize};
use sift_store::db::{SaveResult, SiftDb, Store, text};
use sift_store::legacy::Environment;
use sift_store::paths::{
    PathContext, Platform, Resolution, config_resolution, database_resolution,
};
use sift_store::settings::{Flags, resolve_runtime_settings};

fn golden(relative: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/golden")
        .join(relative)
}

fn read_json(relative: &str) -> Json {
    let text = std::fs::read_to_string(golden(relative)).expect("golden file");
    serde_json::from_str(&text).expect("golden json")
}

/// `make_golden.dump_schema`, byte for byte.
fn dump_schema(store: &Store) -> String {
    let result = store
        .execute_raw(
            "SELECT type, name, tbl_name, sql FROM sqlite_master ORDER BY type, name",
            &[],
        )
        .expect("sqlite_master");
    let mut chunks =
        vec!["-- sqlite_master of sample.sqlite, sorted by (type, name).\n".to_owned()];
    for row in result.rows {
        let as_text = |value: &Value| match value {
            Value::Text(text) => text.clone(),
            other => format!("{other:?}"),
        };
        let (kind, name, table) = (as_text(&row[0]), as_text(&row[1]), as_text(&row[2]));
        match &row[3] {
            Value::Null => chunks.push(format!("-- {kind} {name} on {table}: implicit, no SQL\n")),
            sql => chunks.push(format!("-- {kind} {name}\n{};\n", as_text(sql))),
        }
    }
    chunks.join("\n")
}

fn json_value(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Integer(number) => json!(number),
        Value::Real(number) => json!(number),
        Value::Text(text) => json!(text),
        Value::Blob(bytes) => json!(format!("{bytes:?}")),
    }
}

/// `make_golden._row_order`: `site_name` for `site_calibration`, `id` where
/// there is one, else the primary key columns in key order, then every column.
fn row_order(store: &Store, table: &str) -> String {
    if table == "site_calibration" {
        return "site_name".to_owned();
    }
    let info = store
        .execute_raw(&format!("PRAGMA table_info({table})"), &[])
        .expect("table_info");
    let index = |name: &str| {
        info.columns
            .iter()
            .position(|column| column == name)
            .expect("table_info column")
    };
    let (name_at, pk_at) = (index("name"), index("pk"));
    let mut columns = Vec::new();
    let mut key = Vec::new();
    for row in &info.rows {
        let Value::Text(name) = &row[name_at] else {
            panic!("column name")
        };
        let Value::Integer(pk) = row[pk_at] else {
            panic!("pk")
        };
        if pk > 0 {
            key.push((pk, name.clone()));
        }
        columns.push(name.clone());
    }
    if columns.iter().any(|column| column == "id") {
        return "id".to_owned();
    }
    key.sort();
    let mut order: Vec<String> = key.into_iter().map(|(_, name)| name).collect();
    for column in columns {
        if !order.contains(&column) {
            order.push(column);
        }
    }
    order.join(", ")
}

/// `make_golden.dump_rows`, as JSON values (number formatting aside).
fn dump_rows(store: &Store) -> Json {
    let tables = store
        .execute_raw(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name",
            &[],
        )
        .expect("tables");
    let mut payload = Map::new();
    for row in tables.rows {
        let Value::Text(table) = &row[0] else {
            panic!("table name")
        };
        let order = row_order(store, table);
        let rows = store
            .execute_raw(&format!("SELECT * FROM {table} ORDER BY {order}"), &[])
            .expect("rows");
        let dumped: Vec<Json> = rows
            .rows
            .iter()
            .map(|values| {
                Json::Object(
                    rows.columns
                        .iter()
                        .zip(values)
                        .map(|(column, value)| (column.clone(), json_value(value)))
                        .collect(),
                )
            })
            .collect();
        payload.insert(table.clone(), Json::Array(dumped));
    }
    Json::Object(payload)
}

#[test]
fn a_new_database_has_the_python_schema_byte_for_byte() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested").join("fresh.db");
    let db = SiftDb::open(path.to_str().expect("utf-8")).expect("open");
    let expected = std::fs::read_to_string(golden("sample.schema.sql")).expect("golden schema");
    assert_eq!(dump_schema(db.store()), expected);

    // WAL, foreign keys and the busy timeout are what Python sets.
    let pragma = |sql: &str| db.store().execute_raw(sql, &[]).expect("pragma").rows[0][0].clone();
    assert_eq!(pragma("PRAGMA journal_mode"), text("wal"));
    assert_eq!(pragma("PRAGMA foreign_keys"), Value::Integer(1));
    assert_eq!(pragma("PRAGMA busy_timeout"), Value::Integer(5000));
}

#[test]
fn the_sample_database_reads_back_as_recorded() {
    let dir = tempfile::tempdir().expect("tempdir");
    let copy = dir.path().join("sample.sqlite");
    std::fs::copy(golden("sample.sqlite"), &copy).expect("copy");
    let db = SiftDb::open(copy.to_str().expect("utf-8")).expect("open");

    assert_eq!(
        dump_schema(db.store()),
        std::fs::read_to_string(golden("sample.schema.sql")).unwrap()
    );
    assert_eq!(dump_rows(db.store()), read_json("sample.rows.json"));

    // The reads `show` is built from.
    let listing = db.list_usernames().expect("list");
    assert_eq!(listing.len(), 2);
    let overview = db
        .get_username_overview("golden_user")
        .expect("overview")
        .expect("known");
    assert!(overview.total_sites > 0);
    assert!(
        db.get_username_overview("nobody_here")
            .expect("overview")
            .is_none()
    );
}

#[test]
fn an_old_database_is_migrated_and_stays_usable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("legacy.db");
    {
        let connection = rusqlite::Connection::open(&path).expect("open");
        connection
            .execute_batch(
                "CREATE TABLE usernames (id INTEGER PRIMARY KEY, username TEXT UNIQUE NOT NULL,
                     profile_summary TEXT, last_scanned_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP);
                 CREATE TABLE results (id INTEGER PRIMARY KEY, username_id INTEGER NOT NULL,
                     site_name TEXT NOT NULL, status TEXT NOT NULL, response_text TEXT,
                     ai_extraction TEXT);",
            )
            .expect("old schema");
    }
    let db = SiftDb::open(path.to_str().expect("utf-8")).expect("migrate");
    let columns = |table: &str| -> Vec<String> {
        db.store()
            .execute_raw(&format!("PRAGMA table_info({table})"), &[])
            .expect("info")
            .rows
            .into_iter()
            .map(|row| match &row[1] {
                Value::Text(name) => name.clone(),
                _ => String::new(),
            })
            .collect()
    };
    for column in ["profile_summary_input_hash", "profile_summary_updated_at"] {
        assert!(
            columns("usernames").contains(&column.to_owned()),
            "{column}"
        );
    }
    for column in [
        "ai_extraction_contract_hash",
        "ai_extraction_model",
        "ai_extraction_reasoning",
        "confidence",
        "transport",
    ] {
        assert!(columns("results").contains(&column.to_owned()), "{column}");
    }
    // Reopening is idempotent.
    db.close().expect("close");
    SiftDb::open(path.to_str().expect("utf-8")).expect("reopen");
}

#[test]
fn upsert_and_extraction_rules() {
    let db = SiftDb::open(":memory:").expect("open");
    let mut first = SaveResult::new("blue", "GitHub");
    first.status = text("Claimed");
    first.response_text = text("same profile");
    let id = db.save_result(&first).expect("save");
    db.update_result_ai_extraction(id, "{\"a\": [\"b\"]}", "h", "model", Some("why"))
        .expect("extract");

    // Same content, not forced: the extraction and its model survive.
    assert_eq!(db.save_result(&first).expect("resave"), id);
    let records = db.get_site_extractions("blue").expect("records");
    assert_eq!(records[0].ai_extraction_model.as_deref(), Some("model"));

    // Forced: everything about the extraction is cleared.
    let mut forced = first.clone();
    forced.force_ai_extraction = Value::Integer(1);
    db.save_result(&forced).expect("forced");
    let records = db.get_site_extractions("blue").expect("records");
    assert_eq!(records[0].ai_extraction, None);
    assert_eq!(records[0].ai_extraction_reasoning, None);

    // An empty manifest is unknown, never "everything retired".
    let empty = std::collections::HashSet::new();
    assert_eq!(db.delete_retired_sites("blue", &empty).expect("prune"), 0);
    assert_eq!(db.get_saved_results("blue").expect("saved").len(), 1);
    let error = db
        .update_result_ai_extraction(999, "{}", "h", "m", None)
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Failed to update AI extraction for site id 999"
    );
}

// --------------------------------------------------------------------------
// Settings
// --------------------------------------------------------------------------

fn flags_from(json: &Json) -> Flags {
    let int = |key: &str| json.get(key).and_then(Json::as_i64);
    let boolean = |key: &str| json.get(key).and_then(Json::as_bool);
    Flags {
        concurrency: int("concurrency"),
        timeout: int("timeout"),
        proxy: json.get("proxy").and_then(Json::as_str).map(str::to_owned),
        nsfw: boolean("nsfw"),
        webbrowser: boolean("webbrowser"),
        no_webbrowser: boolean("no_webbrowser"),
        no_color: boolean("no_color"),
        verbose: boolean("verbose"),
        auto: boolean("auto"),
    }
}

#[test]
fn settings_cases_resolve_and_save_as_python_does() {
    let index = read_json("settings/resolved.json");
    let cases = index["cases"].as_object().expect("cases");
    assert_eq!(cases.len(), 9);
    let dir = tempfile::tempdir().expect("tempdir");
    let no_env: HashMap<String, String> = HashMap::new();

    for (name, case) in cases {
        let config_path = dir.path().join(format!("{name}.toml"));
        if let Some(relative) = case["config_file"].as_str() {
            std::fs::copy(golden(relative), &config_path).expect("copy config");
        }
        let (stored, error) = load_settings_or_default(Some(&config_path), &no_env);
        let error = error.map(|text| {
            text.replace(&config_path.display().to_string(), "<CONFIG>")
                .split('\n')
                .next()
                .unwrap_or_default()
                .to_owned()
        });

        match (case["error"].as_str(), error.as_deref()) {
            (None, None) => {}
            (Some(expected), Some(actual)) if name == "invalid_toml" => {
                // The parser's own wording is tomllib's in Python; the kind and
                // prefix are the contract.
                let prefix = "Unable to read AI configuration at <CONFIG>: ";
                assert!(
                    expected.starts_with(prefix) && actual.starts_with(prefix),
                    "{name}: {actual}"
                );
            }
            (Some(expected), Some(actual)) => assert_eq!(actual, expected, "{name}"),
            (expected, actual) => panic!("{name}: expected error {expected:?}, got {actual:?}"),
        }

        assert_eq!(stored.to_json(), case["loaded"], "{name}: loaded");

        for (combo, expected) in case["combos"].as_object().expect("combos") {
            let runtime = resolve_runtime_settings(&stored, &flags_from(&expected["flags"]));
            assert_eq!(runtime.to_json(), expected["resolved"], "{name}/{combo}");
            let from_config: Map<String, Json> = runtime
                .from_config()
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect();
            assert_eq!(
                Json::Object(from_config),
                expected["from_config"],
                "{name}/{combo}: from_config"
            );
        }

        match case["saved_toml"].as_str() {
            Some(saved) => assert_eq!(serialize(&stored), saved, "{name}: saved_toml"),
            None => assert!(error.is_some(), "{name}"),
        }
    }
}

// --------------------------------------------------------------------------
// Paths
// --------------------------------------------------------------------------

fn env_map(json: &Json) -> BTreeMap<String, String> {
    json.as_object()
        .map(|map| {
            map.iter()
                .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
                .collect()
        })
        .unwrap_or_default()
}

fn posix_context<'a>(
    platform: Platform,
    environment: &'a dyn Environment,
    home: &str,
) -> PathContext<'a> {
    PathContext {
        platform,
        environment,
        home: Some(home.to_owned()),
        local_appdata: None,
    }
}

#[test]
fn path_overrides_and_platform_defaults_match_platformdirs() {
    let index = read_json("paths.json");
    for (case, kinds) in index["overrides"].as_object().expect("overrides") {
        for (kind, expected) in kinds.as_object().expect("kinds") {
            let environment = env_map(&expected["environ"]);
            let context = posix_context(Platform::Linux, &environment, "/golden/home");
            let resolution = if kind == "config" {
                config_resolution(&context)
            } else {
                database_resolution(&context)
            };
            let wanted = expected["result"].as_str().expect("result");
            match resolution {
                Resolution::Override(path) => assert_eq!(path, wanted, "{case}/{kind}"),
                Resolution::Candidates { .. } => {
                    assert!(wanted.starts_with("<falls through"), "{case}/{kind}");
                }
            }
        }
    }

    let simulated = &index["simulated"];
    type SimulatedHost<'a> = (&'a str, Platform, &'a str, &'a [(&'a str, &'a str)]);
    let cases: [SimulatedHost<'_>; 3] = [
        ("linux_default", Platform::Linux, "/home/golden", &[]),
        (
            "linux_xdg",
            Platform::Linux,
            "/home/golden",
            &[
                ("XDG_DATA_HOME", "/xdg/data"),
                ("XDG_CONFIG_HOME", "/xdg/config"),
            ],
        ),
        ("darwin_default", Platform::MacOs, "/Users/golden", &[]),
    ];
    for (name, platform, home, vars) in cases {
        let environment: BTreeMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        let context = posix_context(platform, &environment, home);
        let expected = &simulated[name];
        let Resolution::Candidates { new, legacy } = database_resolution(&context) else {
            panic!("{name}: database override")
        };
        assert_eq!(new, expected["database"].as_str().unwrap(), "{name}");
        assert_eq!(
            legacy,
            expected["database_legacy"].as_str().unwrap(),
            "{name}"
        );
        let Resolution::Candidates { new, legacy } = config_resolution(&context) else {
            panic!("{name}: config override")
        };
        assert_eq!(new, expected["config"].as_str().unwrap(), "{name}");
        assert_eq!(
            legacy,
            expected["config_legacy"].as_str().unwrap(),
            "{name}"
        );
    }

    for (case, expected) in index["prefer_existing"]
        .as_object()
        .expect("prefer_existing")
    {
        let (new_exists, legacy_exists) = match case.as_str() {
            "both exist" => (true, true),
            "neither exists" => (false, false),
            "only legacy exists" => (false, true),
            _ => (true, false),
        };
        let chosen = Resolution::Candidates {
            new: "new".into(),
            legacy: "legacy".into(),
        }
        .choose(|path| {
            if path == Path::new("new") {
                new_exists
            } else {
                legacy_exists
            }
        });
        assert_eq!(chosen, expected.as_str().unwrap(), "{case}");
    }
}

#[cfg(windows)]
#[test]
fn windows_candidates_are_the_real_local_appdata_folders() {
    let index = read_json("paths.json");
    let expected = &index["windows_real_host"];
    let environment: BTreeMap<String, String> = BTreeMap::new();
    let context = PathContext {
        environment: &environment,
        ..PathContext::current()
    };
    let local = context.local_appdata.clone().expect("known folder");
    let mask = |path: String| path.replacen(&local, "<LOCAL_APPDATA>", 1);
    let Resolution::Candidates { new, legacy } = database_resolution(&context) else {
        panic!()
    };
    assert_eq!(mask(new), expected["database"]["new"].as_str().unwrap());
    assert_eq!(
        mask(legacy),
        expected["database"]["legacy"].as_str().unwrap()
    );
    let Resolution::Candidates { new, legacy } = config_resolution(&context) else {
        panic!()
    };
    assert_eq!(mask(new), expected["config"]["new"].as_str().unwrap());
    assert_eq!(mask(legacy), expected["config"]["legacy"].as_str().unwrap());
}
