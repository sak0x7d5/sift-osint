//! Corrections laid over what is stored: where every fact goes, that undoing
//! gives back exactly the profile from before, and that people, lists and
//! suggestions follow. Profiles come from the real builder, over in-memory
//! databases of made-up people.

use std::collections::BTreeMap;

use serde_json::{Value as Json, json};
use sift_app::{
    AccountState, ErrorCode, FactLevel, create_person, get_person, get_record, list_cases,
    list_people, remove_fact, restore_fact, set_account_state, set_fact_level, shared_facts,
    suggest_links,
};
use sift_store::db::{SaveResult, SiftDb};

fn account(db: &SiftDb, username: &str, site: &str, facts: Json) -> i64 {
    page(db, username, site, facts, "<html>page</html>")
}

fn page(db: &SiftDb, username: &str, site: &str, facts: Json, html: &str) -> i64 {
    let mut row = SaveResult::new(username, site);
    row.status = "Claimed".to_owned().into();
    row.site_url = format!("https://{site}.example/{username}").into();
    row.response_text = html.to_owned().into();
    let site_id = db.save_result(&row).expect("save");
    db.update_result_ai_extraction(site_id, &facts.to_string(), "c1", "m", None)
        .expect("facts");
    site_id
}

fn one(name: &str) -> Vec<String> {
    vec![name.to_owned()]
}

/// Four pages of `ada` and the anchored profile a build made of them: GitHub
/// matched, Forum unsure, Chess and Blog left out.
fn anchored() -> SiftDb {
    let db = SiftDb::open(":memory:").expect("db");
    let github = account(
        &db,
        "ada",
        "GitHub",
        json!({"location": ["Zurich"], "roles": ["Engineer"]}),
    );
    let forum = account(
        &db,
        "ada",
        "Forum",
        json!({"location": ["Zurich"], "bio": ["Likes tea"]}),
    );
    let chess = account(
        &db,
        "ada",
        "Chess",
        json!({"full_name": ["ADA", "Ada Example"], "bio": ["Likes tea"]}),
    );
    let blog = account(&db, "ada", "Blog", json!({}));
    let decision = |id: i64, name: &str, disposition: &str, status: Json| {
        json!({"site_id": id, "site_name": name, "site_url": null,
               "disposition": disposition, "identity_status": status})
    };
    let profile = json!({
        "schema_version": 8, "username": "ada", "input_hash": "h", "mode": "anchored",
        "resolution_status": "resolved", "completeness": "complete",
        "strong_profile": {"location": ["Zurich"], "roles": ["Engineer"]},
        "unsure_profile": {"bio": ["Likes tea"], "location": ["Zurich"]},
        "provenance": [
            {"field": "bio", "value": "Likes tea", "source_site_ids": [forum], "origins": ["extraction"]},
            {"field": "location", "value": "Zurich", "source_site_ids": [github, forum], "origins": ["extraction"]},
            {"field": "roles", "value": "Engineer", "source_site_ids": [github], "origins": ["extraction"]},
        ],
        "source_decisions": [
            decision(github, "GitHub", "included", json!("strong_match")),
            decision(forum, "Forum", "included", json!("unsure")),
            decision(chess, "Chess", "excluded", json!("reject")),
            decision(blog, "Blog", "ignored", Json::Null),
        ],
        "anchors": [], "warnings": []
    });
    db.update_username_profile_summary("ada", &profile.to_string(), Some("h"))
        .expect("profile");
    db
}

fn record(db: &SiftDb, username: &str) -> Json {
    serde_json::to_value(get_record(db, username, None).expect("record")).expect("json")
}

/// The two halves of the shown profile.
fn shown(db: &SiftDb) -> (Json, Json) {
    let profile = record(db, "ada")["record"]["profile"].clone();
    (
        profile["strong_profile"].clone(),
        profile["unsure_profile"].clone(),
    )
}

fn source(db: &SiftDb, site: &str) -> (Json, Json) {
    record(db, "ada")["record"]["profile"]["source_decisions"]
        .as_array()
        .expect("decisions")
        .iter()
        .find(|d| d["site_name"] == site)
        .map(|d| (d["disposition"].clone(), d["identity_status"].clone()))
        .expect("listed")
}

#[test]
fn an_accounts_state_moves_its_facts_and_undoing_it_restores_every_byte() {
    let db = anchored();
    let before = record(&db, "ada");
    assert_eq!(
        before["corrections"],
        json!({"accounts": [], "removed": [], "levels": []})
    );

    // Not them: what only it said is gone, what GitHub says too stays.
    set_account_state(&db, "ada", "Forum", Some(AccountState::NotThem)).expect("set");
    assert_eq!(
        shown(&db),
        (
            json!({"location": ["Zurich"], "roles": ["Engineer"]}),
            json!({})
        )
    );
    assert_eq!(source(&db, "Forum"), (json!("excluded"), json!("reject")));
    // The account and the count stay what the scan measured.
    let now = record(&db, "ada");
    assert_eq!(now["record"]["accounts"], before["record"]["accounts"]);
    assert_eq!(
        now["corrections"]["accounts"],
        json!([{"site_name": "Forum", "state": "not_them", "automatic": "unsure"}])
    );

    // Theirs: everything it says is confident.
    set_account_state(&db, "ada", "Forum", Some(AccountState::Theirs)).expect("set");
    assert_eq!(
        shown(&db),
        (
            json!({"bio": ["Likes tea"], "location": ["Zurich"], "roles": ["Engineer"]}),
            json!({})
        )
    );

    // Unsure moves a confident one down.
    set_account_state(&db, "ada", "Forum", None).expect("undo");
    set_account_state(&db, "ada", "GitHub", Some(AccountState::Unsure)).expect("set");
    assert_eq!(
        shown(&db),
        (
            json!({}),
            json!({"bio": ["Likes tea"], "location": ["Zurich"], "roles": ["Engineer"]})
        )
    );

    set_account_state(&db, "ada", "GitHub", None).expect("undo");
    assert_eq!(record(&db, "ada"), before);
}

#[test]
fn an_account_that_was_wrongly_left_out_comes_back_with_its_facts() {
    let db = anchored();
    let before = record(&db, "ada");
    set_account_state(&db, "ada", "Chess", Some(AccountState::Theirs)).expect("set");
    let (strong, unsure) = shown(&db);
    // Its handle under a name field is no fact, as in a build.
    assert_eq!(
        strong,
        json!({"bio": ["Likes tea"], "full_name": ["Ada Example"],
               "location": ["Zurich"], "roles": ["Engineer"]})
    );
    // Forum still says it too, and Forum is still unsure.
    assert_eq!(
        unsure,
        json!({"bio": ["Likes tea"], "location": ["Zurich"]})
    );
    assert_eq!(
        source(&db, "Chess"),
        (json!("included"), json!("strong_match"))
    );
    let provenance = record(&db, "ada")["record"]["profile"]["provenance"].clone();
    let sites: BTreeMap<String, usize> = provenance
        .as_array()
        .expect("provenance")
        .iter()
        .map(|p| {
            (
                p["value"].as_str().expect("value").to_owned(),
                p["source_site_ids"].as_array().expect("ids").len(),
            )
        })
        .collect();
    assert_eq!(sites["Likes tea"], 2);
    assert_eq!(sites["Ada Example"], 1);

    // A page that said nothing has nothing to bring.
    set_account_state(&db, "ada", "Blog", Some(AccountState::Theirs)).expect("set");
    assert_eq!(shown(&db).0, strong);
    for site in ["Chess", "Blog"] {
        set_account_state(&db, "ada", site, None).expect("undo");
    }
    assert_eq!(record(&db, "ada"), before);
}

#[test]
fn a_removed_fact_is_gone_whoever_says_it_until_it_is_put_back() {
    let db = anchored();
    let before = record(&db, "ada");
    remove_fact(&db, &one("ada"), "location", "zurich ").expect("remove");
    assert_eq!(
        shown(&db),
        (
            json!({"roles": ["Engineer"]}),
            json!({"bio": ["Likes tea"]})
        )
    );
    // Another page saying it later changes nothing, and neither does a build.
    set_account_state(&db, "ada", "Chess", Some(AccountState::Theirs)).expect("set");
    account(&db, "ada", "Chess", json!({"location": ["ZURICH"]}));
    assert!(shown(&db).0.get("location").is_none());
    set_account_state(&db, "ada", "Chess", None).expect("undo");

    let view = record(&db, "ada");
    assert_eq!(
        view["corrections"]["removed"],
        json!([{"field": "location", "value": "zurich "}])
    );
    restore_fact(&db, &one("ada"), "location", "Zurich").expect("restore");
    assert_eq!(
        record(&db, "ada")["record"]["profile"],
        before["record"]["profile"]
    );
}

#[test]
fn a_profile_without_anchors_is_corrected_the_same_way() {
    let db = SiftDb::open(":memory:").expect("db");
    let a = account(&db, "ada", "A", json!({"roles": ["Engineer"]}));
    let b = account(&db, "ada", "B", json!({"roles": ["Dancer"]}));
    let profile = json!({
        "schema_version": 8, "username": "ada", "input_hash": "h", "mode": "aggregate",
        "resolution_status": "aggregated", "completeness": "complete",
        "strong_profile": {"roles": ["Engineer", "Dancer"]}, "unsure_profile": {},
        "provenance": [
            {"field": "roles", "value": "Engineer", "source_site_ids": [a], "origins": ["extraction"]},
            {"field": "roles", "value": "Dancer", "source_site_ids": [b], "origins": ["extraction"]},
        ],
        "source_decisions": [
            {"site_id": a, "site_name": "A", "site_url": null, "disposition": "aggregated", "identity_status": null},
            {"site_id": b, "site_name": "B", "site_url": null, "disposition": "aggregated", "identity_status": null},
        ],
        "anchors": [], "warnings": []
    });
    db.update_username_profile_summary("ada", &profile.to_string(), Some("h"))
        .expect("profile");
    set_account_state(&db, "ada", "A", Some(AccountState::Theirs)).expect("set");
    set_account_state(&db, "ada", "B", Some(AccountState::Unsure)).expect("set");
    assert_eq!(
        shown(&db),
        (json!({"roles": ["Engineer"]}), json!({"roles": ["Dancer"]}))
    );
    let view = record(&db, "ada");
    assert_eq!(view["corrections"]["accounts"][1]["automatic"], "confident");
    assert_eq!(list_cases(&db, None).expect("cases")[0].confident_facts, 1);

    // A page read after the build is not in the profile until it is Theirs.
    account(&db, "ada", "C", json!({"bio": ["Likes tea"]}));
    set_account_state(&db, "ada", "C", Some(AccountState::Theirs)).expect("set");
    assert_eq!(shown(&db).0["bio"], json!(["Likes tea"]));
    let last = record(&db, "ada");
    assert_eq!(last["corrections"]["accounts"][2]["automatic"], Json::Null);
}

#[test]
fn a_correction_without_a_profile_waits_for_one() {
    let db = SiftDb::open(":memory:").expect("db");
    account(&db, "ada", "GitHub", json!({"bio": ["x"]}));
    set_account_state(&db, "ada", "GitHub", Some(AccountState::NotThem)).expect("set");
    let view = record(&db, "ada");
    assert_eq!(view["record"]["profile"], Json::Null);
    assert_eq!(view["corrections"]["accounts"][0]["state"], "not_them");

    let refused = set_account_state(&db, "nobody", "GitHub", Some(AccountState::Theirs))
        .expect_err("nothing stored");
    assert_eq!(refused.code, ErrorCode::NotFound);
}

/// ada and ada_l, one person: both say Zurich, ada_l also says Dancer.
fn person() -> SiftDb {
    let db = SiftDb::open(":memory:").expect("db");
    let a = account(&db, "ada", "GitHub", json!({"location": ["Zurich"]}));
    let b = account(
        &db,
        "ada_l",
        "GitHub",
        json!({"location": ["Zurich"], "roles": ["Dancer"]}),
    );
    create_person(&db, "Ada Example", &["ada".to_owned(), "ada_l".to_owned()]).expect("create");
    let decision = |id: i64, username: &str| {
        json!({"site_id": id, "site_name": "GitHub", "site_url": null, "username": username,
               "disposition": "aggregated", "identity_status": null})
    };
    let profile = json!({
        "schema_version": 8, "username": "Ada Example", "input_hash": "h", "mode": "aggregate",
        "resolution_status": "aggregated", "completeness": "complete",
        "strong_profile": {"location": ["Zurich"], "roles": ["Dancer"]}, "unsure_profile": {},
        "provenance": [
            {"field": "location", "value": "Zurich", "source_site_ids": [a, b], "origins": ["extraction"]},
            {"field": "roles", "value": "Dancer", "source_site_ids": [b], "origins": ["extraction"]},
        ],
        "source_decisions": [decision(a, "ada"), decision(b, "ada_l")],
        "anchors": [], "warnings": [],
        "person": "Ada Example", "usernames": ["ada", "ada_l"]
    });
    db.update_person_profile_summary("Ada Example", &profile.to_string(), Some("h"))
        .expect("profile");
    db
}

#[test]
fn a_person_and_their_usernames_share_corrections() {
    let db = person();
    let read = || {
        serde_json::to_value(get_person(&db, "Ada Example", None).expect("person")).expect("json")
    };
    let before = read();

    // The same site under two usernames is two accounts.
    set_account_state(&db, "ada_l", "GitHub", Some(AccountState::NotThem)).expect("set");
    let view = read();
    assert_eq!(
        view["record"]["profile"]["strong_profile"],
        json!({"location": ["Zurich"]})
    );
    assert_eq!(
        view["corrections"]["accounts"],
        json!([{"site_name": "GitHub", "state": "not_them", "automatic": "confident",
                "username": "ada_l"}])
    );
    assert!(!view["profile_outdated"].as_bool().expect("bool"));
    assert_eq!(list_people(&db).expect("people")[0].confident_facts, 1);
    set_account_state(&db, "ada_l", "GitHub", None).expect("undo");

    // Wrong about one username is wrong about the person.
    remove_fact(&db, &one("ada"), "location", "Zurich").expect("remove");
    assert_eq!(
        read()["record"]["profile"]["strong_profile"],
        json!({"roles": ["Dancer"]})
    );
    remove_fact(&db, &one("ada_l"), "location", "Zurich").expect("remove");
    assert_eq!(
        read()["corrections"]["removed"],
        json!([{"field": "location", "value": "Zurich", "usernames": ["ada", "ada_l"]}])
    );
    restore_fact(
        &db,
        &["ada".to_owned(), "ada_l".to_owned()],
        "location",
        "Zurich",
    )
    .expect("restore");
    assert_eq!(read(), before);
}

#[test]
fn connections_and_suggestions_leave_out_what_is_not_theirs() {
    let db = SiftDb::open(":memory:").expect("db");
    for (username, site) in [("ada", "A"), ("ben", "B")] {
        let id = account(&db, username, site, json!({"email": ["x@example.org"]}));
        let profile = json!({
            "schema_version": 8, "username": username, "input_hash": "h", "mode": "aggregate",
            "resolution_status": "aggregated", "completeness": "complete",
            "strong_profile": {"email": ["x@example.org"]},
            "provenance": [{"field": "email", "value": "x@example.org",
                            "source_site_ids": [id], "origins": ["extraction"]}],
            "source_decisions": [{"site_id": id, "site_name": site, "site_url": null,
                                  "disposition": "aggregated", "identity_status": null}],
        });
        db.update_username_profile_summary(username, &profile.to_string(), Some("h"))
            .expect("profile");
    }
    let count = || {
        (
            shared_facts(&db).expect("shared").len(),
            suggest_links(&db).expect("links").len(),
        )
    };
    assert_eq!(count(), (1, 1));
    set_account_state(&db, "ada", "A", Some(AccountState::NotThem)).expect("set");
    assert_eq!(count(), (0, 0));
    set_account_state(&db, "ada", "A", None).expect("undo");
    remove_fact(&db, &one("ben"), "email", "X@example.org").expect("remove");
    assert_eq!(count(), (0, 0));
}

/// Each shown fact as "field=value level/automatic reason (sites)".
fn levels(view: &Json) -> Vec<String> {
    view["facts"]
        .as_array()
        .expect("facts")
        .iter()
        .map(|fact| {
            let text = |key: &str| fact[key].as_str().unwrap_or("-").to_owned();
            let sites: Vec<&str> = fact["sources"]
                .as_array()
                .expect("sources")
                .iter()
                .map(|source| source["site_name"].as_str().expect("name"))
                .collect();
            format!(
                "{}={} {}/{} {} {} ({})",
                text("field"),
                text("value"),
                text("level"),
                text("automatic"),
                text("reason"),
                text("said"),
                sites.join(", ")
            )
        })
        .collect()
}

#[test]
fn a_fact_is_as_strong_as_its_accounts_and_the_page_make_it() {
    let db = anchored();
    let github = r#"<html><head><title>ada</title>
        <meta name="description" content="An engineer who climbs"></head>
        <body><main><p>Lives in Zurich and speaks Romansh at home.</p></main></body></html>"#;
    page(
        &db,
        "ada",
        "GitHub",
        json!({"location": ["Zurich"], "roles": ["Engineer"]}),
        github,
    );
    assert_eq!(
        levels(&record(&db, "ada")),
        [
            // Chess says it too, but that is not Ada's account.
            "bio=Likes tea weak/weak unsure - (Forum)",
            "full_name=Ada Example hidden/hidden not_them - (Chess)",
            "location=Zurich strong/strong agree - (GitHub, Forum)",
            "roles=Engineer strong/strong about - (GitHub)",
        ]
    );
    let roles = record(&db, "ada")["facts"][3]["sources"][0].clone();
    assert_eq!(
        roles,
        json!({"site_name": "GitHub", "words": {
            "place": "about", "label": "Description",
            "before": "An ", "said": "engineer", "after": " who climbs"}})
    );

    // Without Forum only GitHub is left, and it says it in its text.
    set_account_state(&db, "ada", "Forum", Some(AccountState::NotThem)).expect("set");
    let now = levels(&record(&db, "ada"));
    assert_eq!(
        now[0],
        "bio=Likes tea hidden/hidden not_them - (Forum, Chess)"
    );
    assert_eq!(now[2], "location=Zurich weak/weak once - (GitHub)");
}

#[test]
fn a_level_the_user_sets_wins_and_undoing_it_restores_every_byte() {
    let db = anchored();
    let before = record(&db, "ada");
    let set = |value: &str, field: &str, level| {
        set_fact_level(&db, &one("ada"), field, value, level).expect("level");
    };

    set("likes TEA", "bio", Some(FactLevel::Strong));
    set("Zurich", "location", Some(FactLevel::Weak));
    // From an account that is not Ada's: the fact counts, the account doesn't.
    set("Ada Example", "full_name", Some(FactLevel::Strong));
    let now = record(&db, "ada");
    assert_eq!(
        levels(&now),
        [
            "bio=Likes tea strong/weak unsure strong (Forum)",
            "full_name=Ada Example strong/hidden not_them strong (Chess)",
            "location=Zurich weak/strong agree weak (GitHub, Forum)",
            "roles=Engineer weak/weak once - (GitHub)",
        ]
    );
    assert_eq!(
        shown(&db),
        (
            json!({"bio": ["Likes tea"], "full_name": ["Ada Example"], "roles": ["Engineer"]}),
            json!({"location": ["Zurich"]})
        )
    );
    assert_eq!(source(&db, "Chess"), (json!("excluded"), json!("reject")));
    assert_eq!(list_cases(&db, None).expect("cases")[0].confident_facts, 3);
    assert_eq!(
        now["corrections"]["levels"][0],
        json!({"field": "bio", "value": "likes TEA", "level": "strong"})
    );

    // Wrong takes the level away, a level takes Wrong away.
    remove_fact(&db, &one("ada"), "bio", "Likes tea").expect("remove");
    let gone = record(&db, "ada");
    assert_eq!(
        levels(&gone)[0],
        "bio=Likes tea hidden/weak unsure wrong (Forum)"
    );
    assert_eq!(
        gone["corrections"]["levels"].as_array().map(Vec::len),
        Some(2)
    );
    set("Likes tea", "bio", Some(FactLevel::Weak));
    assert_eq!(record(&db, "ada")["corrections"]["removed"], json!([]));

    for (field, value) in [
        ("bio", "Likes tea"),
        ("location", "Zurich"),
        ("full_name", "Ada Example"),
    ] {
        set(value, field, None);
    }
    assert_eq!(record(&db, "ada"), before);
}

#[test]
fn without_anchors_one_site_is_weak_and_two_that_agree_are_strong() {
    let db = person();
    let read = || {
        serde_json::to_value(get_person(&db, "Ada Example", None).expect("person")).expect("json")
    };
    // GitHub under two usernames is still one site.
    assert_eq!(
        levels(&read()),
        [
            "location=Zurich weak/weak unchecked - (GitHub, GitHub)",
            "roles=Dancer weak/weak unchecked - (GitHub)",
        ]
    );
    assert_eq!(read()["facts"][0]["sources"][1]["username"], "ada_l");

    // One of the usernames said weak, the other strong: the careful one.
    let set = |name: &str, level| {
        set_fact_level(&db, &one(name), "roles", "Dancer", level).expect("level");
    };
    set("ada", Some(FactLevel::Strong));
    assert_eq!(read()["facts"][1]["level"], "strong");
    set("ada_l", Some(FactLevel::Weak));
    assert_eq!(
        read()["corrections"]["levels"],
        json!([{"field": "roles", "value": "Dancer", "level": "weak",
                "usernames": ["ada", "ada_l"]}])
    );

    // The user vouches for the account: what it says is then Ada's.
    set("ada", None);
    set("ada_l", None);
    set_account_state(&db, "ada_l", "GitHub", Some(AccountState::Theirs)).expect("set");
    assert_eq!(levels(&read())[1], "roles=Dancer weak/weak once - (GitHub)");
}

#[test]
fn two_sites_agree_however_they_spell_it() {
    let db = SiftDb::open(":memory:").expect("db");
    let a = account(&db, "ada", "A", json!({"location": ["Zurich"]}));
    let b = account(&db, "ada", "B", json!({"location": ["ZURICH "]}));
    let decision = |id: i64, name: &str| {
        json!({"site_id": id, "site_name": name, "site_url": null,
               "disposition": "aggregated", "identity_status": null})
    };
    let profile = json!({
        "schema_version": 8, "username": "ada", "input_hash": "h", "mode": "aggregate",
        "resolution_status": "aggregated", "completeness": "complete",
        "strong_profile": {"location": ["Zurich", "ZURICH "], "roles": ["Baker"]},
        "unsure_profile": {},
        "provenance": [
            {"field": "location", "value": "Zurich", "source_site_ids": [a], "origins": ["extraction"]},
            {"field": "location", "value": "ZURICH ", "source_site_ids": [b], "origins": ["extraction"]},
        ],
        "source_decisions": [decision(a, "A"), decision(b, "B")],
        "anchors": [], "warnings": []
    });
    db.update_username_profile_summary("ada", &profile.to_string(), Some("h"))
        .expect("profile");
    assert_eq!(
        levels(&record(&db, "ada")),
        [
            "location=Zurich strong/strong agree - (A, B)",
            "roles=Baker weak/weak no_source - ()",
        ]
    );
}
