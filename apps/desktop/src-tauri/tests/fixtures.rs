//! The JSON each read command returns for `tests/golden/sample.sqlite`,
//! compared to the checked-in fixtures under `src/lib/api/fixtures/`.
//!
//! The window's mock serves those same files, and a vitest loads every one of
//! them through runtime type guards for the TypeScript types. So a change to
//! a Rust type that the TypeScript side does not follow fails one side or the
//! other instead of drifting silently.
//!
//! After an intended change to what a command returns, regenerate with
//! `UPDATE_FIXTURES=1 cargo test --test fixtures`, then review the diff.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;
use sift_osint_desktop_lib::commands;

/// Every username in the sample database, plus one that is not, with the
/// file-name label of its fixtures. Labels match the goldens under
/// `tests/golden/show`, which keeps non-ASCII out of file names.
const USERS: &[(&str, &str)] = &[
    ("golden_user", "golden_user"),
    ("zo\u{eb}_\u{674e}\u{96f7}", "user2_nonascii"),
    ("nobody_here", "unknown_user"),
];

/// Machine-specific paths in `app_status`, replaced by these placeholders.
const DATABASE_PLACEHOLDER: &str = "<SIFT_DB>";
const CONFIG_PLACEHOLDER: &str = "<SIFT_CONFIG>";
const BROWSER_PLACEHOLDER: &str = "<BROWSER_CACHE>";

/// The moment `get_calibrations.json` is judged at.
const CALIBRATIONS_NOW: &str = "2026-03-05T00:00:00Z";

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/lib/api/fixtures")
}

fn sample() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/golden/sample.sqlite")
}

fn to_json<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("serialisable")
}

/// Replace machine paths with placeholders, wherever they occur in a string.
fn normalise(value: &mut Value, replacements: &[(String, &str)]) {
    match value {
        Value::String(text) => {
            for (from, to) in replacements {
                if text.contains(from.as_str()) {
                    *text = text.replace(from.as_str(), to);
                }
            }
        }
        Value::Array(items) => items
            .iter_mut()
            .for_each(|item| normalise(item, replacements)),
        Value::Object(map) => map
            .values_mut()
            .for_each(|item| normalise(item, replacements)),
        _ => {}
    }
}

#[test]
fn command_outputs_match_the_checked_in_fixtures() {
    let dir = tempfile::tempdir().expect("tempdir");
    let database = dir.path().join("sample.sqlite");
    std::fs::copy(sample(), &database).expect("copy");
    // A config path that does not exist, so no real settings are read.
    let config = dir.path().join("no-config").join("config.toml");
    let database_text = database.to_string_lossy().into_owned();
    let config_text = config.to_string_lossy().into_owned();
    // An empty scratch browser cache: "not installed", never the user's.
    let browser_cache = dir.path().join("browser-cache");
    let browser_text = browser_cache.to_string_lossy().into_owned();
    let environment: HashMap<String, String> = HashMap::from([
        ("SIFT_DB".to_owned(), database_text.clone()),
        ("SIFT_CONFIG".to_owned(), config_text.clone()),
        ("CLOAKBROWSER_CACHE_DIR".to_owned(), browser_text.clone()),
    ]);

    let mut produced: Vec<(String, Value)> = Vec::new();

    let mut status = to_json(&commands::status(&environment));
    normalise(
        &mut status,
        &[
            (database_text, DATABASE_PLACEHOLDER),
            (config_text.clone(), CONFIG_PLACEHOLDER),
            (browser_text, BROWSER_PLACEHOLDER),
        ],
    );
    // One separator style, so the fixture is the same on every OS.
    if let Some(path) = status["browser"]["path"].as_str() {
        status["browser"]["path"] = Value::String(path.replace('\\', "/"));
    }
    produced.push(("app_status.json".to_owned(), status));

    let listing = commands::usernames(&environment).expect("list_usernames");
    for entry in &listing {
        assert!(
            USERS.iter().any(|(user, _)| *user == entry.username),
            "{} is in the sample database but has no fixture label in USERS",
            entry.username
        );
    }
    produced.push(("list_usernames.json".to_owned(), to_json(&listing)));

    let hash = commands::contract_hash();
    for (username, label) in USERS {
        let record = commands::record(&environment, username, hash.as_deref()).expect("record");
        produced.push((format!("record.{label}.json"), to_json(&record)));
        let extractions =
            commands::extractions(&environment, username, hash.as_deref()).expect("extractions");
        produced.push((format!("extractions.{label}.json"), to_json(&extractions)));
    }

    let cases = commands::cases(&environment, hash.as_deref()).expect("list_cases");
    produced.push(("list_cases.json".to_owned(), to_json(&cases)));
    let sites = commands::sites().expect("list_sites");
    produced.push(("list_sites.json".to_owned(), to_json(&sites)));
    let shared = commands::shared(&environment).expect("shared_facts");
    produced.push(("shared_facts.json".to_owned(), to_json(&shared)));
    let mut settings = to_json(&commands::settings(&environment));
    normalise(&mut settings, &[(config_text, CONFIG_PLACEHOLDER)]);
    produced.push(("get_settings.json".to_owned(), settings));
    // A fixed "now", four days after the sample's calibrations, so the
    // fixture does not change with the calendar.
    let now = sift_app::parse_iso_seconds(CALIBRATIONS_NOW).expect("now");
    let calibrations = commands::calibrations(&environment, now).expect("get_calibrations");
    produced.push(("get_calibrations.json".to_owned(), to_json(&calibrations)));

    // The writes, each on its own scratch copy so the read copy stays
    // byte-identical to the sample (checked at the end).
    let write_dir = tempfile::tempdir().expect("tempdir");
    let write_database = write_dir.path().join("sample.sqlite");
    std::fs::copy(sample(), &write_database).expect("copy");
    let write_config = write_dir.path().join("config").join("config.toml");
    let write_config_text = write_config.to_string_lossy().into_owned();
    let write_environment: HashMap<String, String> = HashMap::from([
        (
            "SIFT_DB".to_owned(),
            write_database.to_string_lossy().into_owned(),
        ),
        ("SIFT_CONFIG".to_owned(), write_config_text.clone()),
    ]);
    // The sample holds no people, so one is made of its two usernames. Never
    // built: the mock builds from the usernames' own profiles.
    let name = commands::create_person(
        &write_environment,
        "Golden Example",
        &USERS[..2]
            .iter()
            .map(|(user, _)| (*user).to_owned())
            .collect::<Vec<_>>(),
    )
    .expect("create_person");
    let people = commands::people(&write_environment).expect("list_people");
    produced.push(("list_people.json".to_owned(), to_json(&people)));
    let person = commands::person(&write_environment, &name, hash.as_deref()).expect("get_person");
    produced.push(("person.golden_example.json".to_owned(), to_json(&person)));
    let pages = commands::person_extractions(&write_environment, &name, hash.as_deref())
        .expect("get_person_extractions");
    produced.push((
        "person_extractions.golden_example.json".to_owned(),
        to_json(&pages),
    ));
    let links = commands::suggested_links(&environment).expect("suggest_links");
    produced.push(("suggest_links.json".to_owned(), to_json(&links)));

    // One account that is not theirs, one fact that is wrong and one that is
    // stronger than it looks.
    let golden = "golden_user".to_owned();
    let state = Some(sift_app::AccountState::NotThem);
    commands::set_account_state(&write_environment, &golden, "ExampleSite Beta", state)
        .expect("set_account_state");
    let wrong = [golden.clone()];
    commands::remove_fact(&write_environment, &wrong, "location", "Z\u{fc}rich")
        .expect("remove_fact");
    // Only the account that is not theirs says it, and it is kept all the same.
    let strong = Some(sift_app::FactLevel::Strong);
    commands::set_fact_level(&write_environment, &wrong, "bio", "Plays chess", strong)
        .expect("set_fact_level");
    let corrected = commands::record(&write_environment, &golden, hash.as_deref()).expect("record");
    produced.push((
        "record_corrected.golden_user.json".to_owned(),
        to_json(&corrected),
    ));

    let deleted = commands::delete(&write_environment, "golden_user").expect("delete_username");
    produced.push((
        "delete_username.golden_user.json".to_owned(),
        to_json(&deleted),
    ));
    let patch = serde_json::json!({
        "output.theme": "nord",
        "output.density": "compact",
        "scan.concurrency": 10
    });
    let saved = commands::save_settings(&write_environment, patch.as_object().expect("map"))
        .expect("save_settings");
    let mut saved = to_json(&saved);
    normalise(&mut saved, &[(write_config_text, CONFIG_PLACEHOLDER)]);
    produced.push(("save_settings.json".to_owned(), saved));

    let update = std::env::var_os("UPDATE_FIXTURES").is_some();
    let mut stale = Vec::new();
    for (name, value) in &produced {
        let path = fixtures_dir().join(name);
        if update {
            std::fs::create_dir_all(fixtures_dir()).expect("fixtures dir");
            let mut text = serde_json::to_string_pretty(value).expect("pretty");
            text.push('\n');
            std::fs::write(&path, text).expect("write fixture");
            continue;
        }
        let stored: Value = match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).expect("fixture is JSON"),
            Err(error) => panic!("{}: {error}", path.display()),
        };
        if &stored != value {
            stale.push(format!("{name}\n  fixture: {stored}\n  command: {value}"));
        }
    }
    assert!(
        stale.is_empty(),
        "fixtures differ from what the commands return (regenerate with UPDATE_FIXTURES=1 \
         after an intended change):\n{}",
        stale.join("\n")
    );

    // No fixture file the commands no longer produce.
    if !update {
        let names: Vec<&str> = produced.iter().map(|(name, _)| name.as_str()).collect();
        for entry in std::fs::read_dir(fixtures_dir()).expect("fixtures dir") {
            let name = entry.expect("entry").file_name();
            let name = name.to_string_lossy();
            assert!(
                names.contains(&name.as_ref()),
                "{name} is in the fixtures folder but no command produces it"
            );
        }
    }

    // Reading never changed the copy.
    assert_eq!(
        std::fs::read(&database).expect("copy"),
        std::fs::read(sample()).expect("sample")
    );
}
