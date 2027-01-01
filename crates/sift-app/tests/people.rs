//! People: the combined record, what makes its profile out of date, the
//! refusals in plain words, and the link suggestions (the cases of
//! `tests/test_people.py`). In-memory databases with made-up people only.

use serde_json::{Value as Json, json};
use sift_app::{
    ErrorCode, ProfileState, create_person, delete_person, get_person, get_person_extractions,
    get_record, link_usernames, list_cases, list_people, rename_person, suggest_links,
    unlink_username,
};
use sift_store::db::{SaveResult, SiftDb};

fn open() -> SiftDb {
    SiftDb::open(":memory:").expect("db")
}

fn account(db: &SiftDb, username: &str, site: &str, url: &str, facts: Json) {
    let mut row = SaveResult::new(username, site);
    row.status = "Claimed".to_owned().into();
    row.site_url = url.to_owned().into();
    row.response_text = "<html>page</html>".to_owned().into();
    let site_id = db.save_result(&row).expect("save");
    db.update_result_ai_extraction(site_id, &facts.to_string(), "c1", "m", None)
        .expect("facts");
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn profile_of(person: &str, usernames: &[&str]) -> String {
    json!({
        "schema_version": 8, "username": person, "input_hash": "h", "mode": "aggregate",
        "resolution_status": "aggregated", "completeness": "complete",
        "strong_profile": {"full_name": ["Ada Example"], "roles": ["Engineer"]},
        "person": person, "usernames": usernames
    })
    .to_string()
}

/// ada (GitHub, Reddit) and ada_l (GitHub) in one person, plus a stranger.
fn seeded() -> SiftDb {
    let db = open();
    account(
        &db,
        "ada",
        "GitHub",
        "https://github.com/ada",
        json!({"bio": ["x"]}),
    );
    account(&db, "ada", "Reddit", "https://reddit.com/u/ada", json!({}));
    account(
        &db,
        "ada_l",
        "GitHub",
        "https://github.com/ada_l",
        json!({"roles": ["y"]}),
    );
    account(
        &db,
        "stranger",
        "GitHub",
        "https://github.com/stranger",
        json!({}),
    );
    create_person(&db, "Ada Example", &names(&["ada", "ada_l"])).expect("create");
    db.update_person_profile_summary(
        "Ada Example",
        &profile_of("Ada Example", &["ada", "ada_l"]),
        Some("h"),
    )
    .expect("profile");
    db
}

#[test]
fn a_persons_record_is_their_usernames_records_together() {
    let db = seeded();
    let view = get_person(&db, "Ada Example", Some("c1")).expect("person");
    assert!(!view.profile_outdated);
    assert!(view.analysis_counts_known);
    let linked: Vec<_> = view
        .usernames
        .iter()
        .map(|u| (u.username.as_str(), u.accounts_found))
        .collect();
    assert_eq!(linked, [("ada", 2), ("ada_l", 1)]);

    let record = serde_json::to_value(&view.record).expect("json");
    assert_eq!(record["username"], "Ada Example");
    assert_eq!(record["accounts_found"], 3);
    assert_eq!(record["usable_evidence"], 2);
    assert_eq!(
        record["extraction_models"],
        json!([{"model": "m", "count": 3}])
    );
    assert_eq!(
        record["profile"]["strong_profile"]["roles"],
        json!(["Engineer"])
    );
    // The same site twice, once per username, told apart by it.
    let accounts: Vec<_> = record["accounts"]
        .as_array()
        .expect("accounts")
        .iter()
        .map(|a| {
            (
                a["site_name"].as_str().unwrap(),
                a["username"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        accounts,
        [("GitHub", "ada"), ("GitHub", "ada_l"), ("Reddit", "ada")]
    );
    let pages = get_person_extractions(&db, "Ada Example", None).expect("pages");
    let owners: Vec<_> = pages
        .iter()
        .map(|p| p.username.as_deref().unwrap())
        .collect();
    assert_eq!(owners, ["ada", "ada", "ada_l"]);
}

#[test]
fn the_lists_and_a_usernames_own_record_name_the_person() {
    let db = seeded();
    let people = list_people(&db).expect("people");
    assert_eq!(people.len(), 1);
    assert_eq!(people[0].usernames, ["ada", "ada_l"]);
    assert_eq!(people[0].accounts_found, 3);
    assert_eq!(people[0].profile, ProfileState::Built);
    assert_eq!(people[0].confident_facts, 2);

    let owner = |username: &str| get_record(&db, username, None).expect("record").person;
    assert_eq!(owner("ada").as_deref(), Some("Ada Example"));
    assert_eq!(owner("stranger"), None);
    for case in list_cases(&db, None).expect("cases") {
        assert_eq!(case.person.is_some(), case.username.starts_with("ada"));
    }
    // `show --json` does not know about people: the record itself is as it was.
    let record = get_record(&db, "ada", None).expect("record").record;
    assert!(
        !serde_json::to_string(&record)
            .expect("json")
            .contains("Ada Example")
    );
    assert_eq!(
        serde_json::to_value(&record).expect("json")["accounts"][0].get("username"),
        None
    );
}

#[test]
fn a_profile_is_out_of_date_once_its_usernames_change() {
    let db = seeded();
    let outdated = |name: &str| {
        get_person(&db, name, None)
            .expect("person")
            .profile_outdated
    };
    link_usernames(&db, "Ada Example", &names(&["stranger"])).expect("link");
    assert!(outdated("Ada Example"));
    // A build that started before the link finishes after it: current by its
    // hash, still not a profile of these usernames.
    db.update_person_profile_summary(
        "Ada Example",
        &profile_of("Ada Example", &["ada", "ada_l"]),
        Some("h"),
    )
    .expect("profile");
    assert!(outdated("Ada Example"));
    unlink_username(&db, "Ada Example", "stranger").expect("unlink");
    db.update_person_profile_summary(
        "Ada Example",
        &profile_of("Ada Example", &["ada_l", "ada"]),
        Some("h"),
    )
    .expect("profile");
    assert!(!outdated("Ada Example"), "the order does not matter");

    // Nothing built yet is not "out of date".
    create_person(&db, "New", &[]).expect("create");
    assert!(!outdated("New"));
}

#[test]
fn refusals_say_what_to_do() {
    let db = seeded();
    let error = create_person(&db, "  ", &[]).expect_err("empty");
    assert_eq!(
        (error.code, error.message.as_str()),
        (ErrorCode::InvalidInput, "Give this person a name.")
    );
    let error = create_person(&db, "Ada  Example", &[]).expect_err("taken");
    assert_eq!(
        error.message,
        "There is already a person called Ada Example."
    );
    let error = create_person(&db, "B", &names(&["ada"])).expect_err("linked");
    assert_eq!(error.code, ErrorCode::InvalidInput);
    assert_eq!(
        error.message,
        "ada already belongs to Ada Example. Remove it from Ada Example first."
    );
    let error = create_person(&db, "B", &names(&["ghost"])).expect_err("unscanned");
    assert_eq!(error.code, ErrorCode::NotFound);
    for error in [
        get_person(&db, "Nobody", None).expect_err("get"),
        rename_person(&db, "Nobody", "x").expect_err("rename"),
        delete_person(&db, "Nobody").expect_err("delete"),
    ] {
        assert_eq!(error.code, ErrorCode::NotFound);
    }
    assert_eq!(
        rename_person(&db, "Ada Example", " Ada  E").expect("rename"),
        "Ada E"
    );
    assert_eq!(
        delete_person(&db, "Ada E").expect("delete"),
        ["ada", "ada_l"]
    );
}

// ------------------------------------------------------------- Suggestions

#[test]
fn a_listed_username_a_link_and_a_shared_email_each_suggest_a_pair() {
    let db = open();
    account(
        &db,
        "ada",
        "GitHub",
        "https://github.com/ada",
        json!({"url": ["https://x.com/ada_l/"]}),
    );
    account(
        &db,
        "ada",
        "GitLab",
        "",
        json!({"email": ["Ada@Example.com"]}),
    );
    account(
        &db,
        "ada_l",
        "X",
        "https://x.com/ada_l",
        json!({"other_usernames": ["@Ada"]}),
    );
    account(
        &db,
        "ada_l",
        "Reddit",
        "",
        json!({"email": ["ada@example.com"]}),
    );
    let suggestions = suggest_links(&db).expect("suggestions");
    assert_eq!(suggestions.len(), 1);
    assert_eq!(
        (
            suggestions[0].first.as_str(),
            suggestions[0].second.as_str()
        ),
        ("ada", "ada_l")
    );
    let texts: Vec<_> = suggestions[0]
        .reasons
        .iter()
        .map(|r| r.text.as_str())
        .collect();
    assert_eq!(
        texts,
        [
            // The address as stored, not its normalised form.
            "The GitHub page of ada links to https://x.com/ada_l, found for ada_l",
            "The X page of ada_l lists @Ada as another username",
            "GitLab (ada) and Reddit (ada_l) both show ada@example.com",
        ]
    );
}

#[test]
fn shared_names_and_places_suggest_nothing() {
    let db = open();
    for username in ["a", "b"] {
        let facts = json!({"full_name": ["Alex"], "location": ["Berlin"], "bio": ["see x.com/y"]});
        account(&db, username, "GitHub", "", facts);
    }
    assert_eq!(suggest_links(&db).expect("suggestions"), []);
}

#[test]
fn one_persons_pairs_are_left_out_and_two_peoples_say_so() {
    let db = open();
    for username in ["a", "b", "c"] {
        account(
            &db,
            username,
            "GitLab",
            "",
            json!({"email": ["x@example.com"]}),
        );
    }
    create_person(&db, "P", &names(&["a", "b"])).expect("P");
    create_person(&db, "Q", &names(&["c"])).expect("Q");
    let pairs: Vec<_> = suggest_links(&db)
        .expect("suggestions")
        .into_iter()
        .map(|s| (s.first, s.second, s.first_person, s.second_person))
        .collect();
    let some = |name: &str| Some(name.to_owned());
    assert_eq!(
        pairs,
        [
            ("a".into(), "c".into(), some("P"), some("Q")),
            ("b".into(), "c".into(), some("P"), some("Q")),
        ]
    );
}
