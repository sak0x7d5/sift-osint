//! People: a named group of stored usernames. Pinned here are the rules a
//! wrong answer would hide: a username belongs to at most one person, deleting
//! a person keeps every username and result, and every change to what a person
//! describes makes its stored profile stale without throwing it away.

use sift_store::db::{SaveResult, SiftDb};
use sift_store::people::{MAX_PERSON_NAME, PeopleError, clean_person_name};

fn save(db: &SiftDb, username: &str, site: &str, status: &str, facts: Option<&str>) -> i64 {
    let mut row = SaveResult::new(username, site);
    row.status = status.to_owned().into();
    row.site_url = format!("https://{site}.example/{username}").into();
    row.response_text = "<html>page</html>".to_owned().into();
    if let Some(facts) = facts {
        row.ai_extraction = facts.to_owned().into();
        row.ai_extraction_contract_hash = "c1".to_owned().into();
    }
    db.save_result(&row).unwrap()
}

/// ada and ada_l stored, a person holding both, and a profile marked current.
fn seeded() -> SiftDb {
    let db = SiftDb::open(":memory:").unwrap();
    save(&db, "ada", "GitHub", "Claimed", Some(r#"{"bio": ["x"]}"#));
    save(&db, "ada", "Reddit", "Available", None);
    save(&db, "ada_l", "GitLab", "Claimed", None);
    db.create_person("Ada Example", &["ada".into(), "ada_l".into()])
        .unwrap();
    db.update_person_profile_summary("Ada Example", "{}", Some("h"))
        .unwrap();
    db
}

fn current_hash(db: &SiftDb, name: &str) -> Option<String> {
    let cache = db.get_person_profile_cache(name).unwrap().unwrap();
    assert_eq!(cache.profile_summary.as_deref(), Some("{}"), "kept");
    cache.input_hash
}

#[test]
fn a_person_is_listed_with_their_usernames_and_site_counts() {
    let db = seeded();
    db.create_person("Empty", &[]).unwrap();
    let people = db.list_people().unwrap();
    assert_eq!(people.len(), 2);
    let ada = &people[0];
    assert_eq!(ada.name, "Ada Example");
    assert_eq!(ada.usernames, ["ada", "ada_l"]);
    assert_eq!((ada.total_sites, ada.claimed_sites), (3, 2));
    assert_eq!(ada.profile_summary.as_deref(), Some("{}"));
    // Nobody scanned: last, with zeroes rather than nulls.
    assert_eq!(people[1].name, "Empty");
    assert_eq!((people[1].total_sites, people[1].claimed_sites), (0, 0));

    assert_eq!(
        db.get_person_of("ada_l").unwrap().as_deref(),
        Some("Ada Example")
    );
    assert_eq!(db.get_person_of("nobody").unwrap(), None);
    assert_eq!(
        db.get_person_map().unwrap(),
        [
            ("ada".to_owned(), "Ada Example".to_owned()),
            ("ada_l".to_owned(), "Ada Example".to_owned())
        ]
    );
    assert_eq!(db.get_person_usernames("Nobody").unwrap(), None);
}

#[test]
fn names_are_trimmed_unique_and_bounded() {
    assert_eq!(
        clean_person_name("  Ada \n Example ").unwrap(),
        "Ada Example"
    );
    assert!(matches!(
        clean_person_name(" \t"),
        Err(PeopleError::NameEmpty)
    ));
    assert!(clean_person_name(&"é".repeat(MAX_PERSON_NAME)).is_ok());
    assert!(matches!(
        clean_person_name(&"é".repeat(MAX_PERSON_NAME + 1)),
        Err(PeopleError::NameTooLong)
    ));
    let db = seeded();
    assert!(matches!(
        db.create_person(" Ada  Example", &[]),
        Err(PeopleError::NameTaken(name)) if name == "Ada Example"
    ));
}

#[test]
fn a_username_belongs_to_at_most_one_person_and_a_refusal_changes_nothing() {
    let db = seeded();
    save(&db, "ada_new", "GitHub", "Claimed", None);
    // Refused on the second name, so the first is not linked either and no
    // half-made person is left behind.
    let refused = db.create_person("Other", &["ada_new".into(), "ada".into()]);
    assert!(matches!(
        refused,
        Err(PeopleError::BelongsTo { username, owner })
            if username == "ada" && owner == "Ada Example"
    ));
    assert_eq!(db.list_people().unwrap().len(), 1);
    assert_eq!(db.get_person_of("ada_new").unwrap(), None);

    assert!(matches!(
        db.link_usernames("Ada Example", &["ada_new".into(), "ghost".into()]),
        Err(PeopleError::NothingStored(username)) if username == "ghost"
    ));
    assert_eq!(db.get_person_of("ada_new").unwrap(), None);
    assert!(matches!(
        db.link_usernames("Nobody", &["ada_new".into()]),
        Err(PeopleError::NoSuchPerson(_))
    ));
    // Linking one that is already there is not a change.
    db.link_usernames("Ada Example", &["ada".into()]).unwrap();
    assert_eq!(current_hash(&db, "Ada Example").as_deref(), Some("h"));
}

#[test]
fn deleting_a_person_keeps_every_username_and_result() {
    let db = seeded();
    assert_eq!(db.delete_person("Ada Example").unwrap(), ["ada", "ada_l"]);
    assert!(db.list_people().unwrap().is_empty());
    assert!(db.get_person_map().unwrap().is_empty());
    assert_eq!(db.get_saved_results("ada").unwrap().len(), 2);
    assert_eq!(db.get_saved_results("ada_l").unwrap().len(), 1);
    assert!(matches!(
        db.delete_person("Ada Example"),
        Err(PeopleError::NoSuchPerson(_))
    ));
}

#[test]
fn every_change_to_what_a_person_describes_makes_the_profile_stale() {
    let restore = |db: &SiftDb, name: &str| {
        db.update_person_profile_summary(name, "{}", Some("h"))
            .unwrap();
    };
    let db = seeded();
    assert!(db.unlink_username("Ada Example", "ada_l").unwrap());
    assert_eq!(current_hash(&db, "Ada Example"), None);
    restore(&db, "Ada Example");
    assert!(!db.unlink_username("Ada Example", "ada_l").unwrap());
    assert_eq!(current_hash(&db, "Ada Example").as_deref(), Some("h"));

    db.link_usernames("Ada Example", &["ada_l".into()]).unwrap();
    assert_eq!(current_hash(&db, "Ada Example"), None);
    restore(&db, "Ada Example");

    assert_eq!(
        db.rename_person("Ada Example", " Ada  E ").unwrap(),
        "Ada E"
    );
    assert_eq!(current_hash(&db, "Ada E"), None);
    restore(&db, "Ada E");

    // A page read for one of its usernames.
    let site_id = save(&db, "ada_l", "GitLab", "Claimed", None);
    db.update_result_ai_extraction(site_id, "{}", "c1", "m", None)
        .unwrap();
    assert_eq!(current_hash(&db, "Ada E"), None);
    restore(&db, "Ada E");

    // Deleting a username takes its evidence with it.
    db.delete_username("ada_l").unwrap();
    assert_eq!(current_hash(&db, "Ada E"), None);
    assert_eq!(
        db.get_person_usernames("Ada E").unwrap().unwrap(),
        ["ada".to_owned()]
    );
}

#[test]
fn evidence_carries_the_username_each_page_was_found_under() {
    let db = seeded();
    let evidence = db.get_person_profile_evidence("Ada Example").unwrap();
    let rows: Vec<_> = evidence
        .iter()
        .map(|row| (row.username.as_deref().unwrap(), row.site_name.as_str()))
        .collect();
    assert_eq!(rows, [("ada", "GitHub"), ("ada_l", "GitLab")]);
    // A username's own evidence is unchanged: no owner attached.
    let own = db.get_ai_profile_evidence("ada").unwrap();
    assert_eq!(own[0].username, None);

    let all = db.get_all_site_extractions().unwrap();
    let grouped: Vec<_> = all
        .iter()
        .map(|(u, rows)| (u.as_str(), rows.len()))
        .collect();
    assert_eq!(grouped, [("ada", 1), ("ada_l", 1)]);
}

#[test]
fn a_file_from_before_people_reads_as_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("old.db");
    let path = path.to_str().unwrap();
    let db = SiftDb::open(path).unwrap();
    save(&db, "ada", "GitHub", "Claimed", None);
    for table in ["person_usernames", "people"] {
        db.store()
            .execute_raw(&format!("DROP TABLE {table}"), &[])
            .unwrap();
    }
    db.close().unwrap();

    let db = SiftDb::open_read_only(path).unwrap();
    assert!(db.list_people().unwrap().is_empty());
    assert!(db.get_person_map().unwrap().is_empty());
    assert_eq!(db.get_person_of("ada").unwrap(), None);
    assert_eq!(db.get_person_usernames("Ada").unwrap(), None);
    assert!(db.get_person_profile_evidence("Ada").unwrap().is_empty());
}
