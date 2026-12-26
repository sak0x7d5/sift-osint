//! What the user corrected by hand. Pinned here: a file nobody corrected
//! anything in is left exactly as it was, a correction outlives the evidence
//! it is about, and it goes with its username.

use sift_store::corrections::{
    AccountState, Corrections, FactLevel, LevelledFact, RemovedFact, fact_key,
};
use sift_store::db::{SaveResult, SiftDb};
use sift_store::people::PeopleError;

fn save(db: &SiftDb, username: &str, site: &str) {
    let mut row = SaveResult::new(username, site);
    row.status = "Claimed".to_owned().into();
    db.save_result(&row).unwrap();
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|name| (*name).to_owned()).collect()
}

fn tables(db: &SiftDb) -> Vec<String> {
    db.store()
        .execute_raw("SELECT name FROM sqlite_master ORDER BY name", &[])
        .unwrap()
        .rows
        .into_iter()
        .map(|row| format!("{:?}", row[0]))
        .collect()
}

#[test]
fn nothing_is_created_until_the_first_correction() {
    let db = SiftDb::open(":memory:").unwrap();
    save(&db, "ada", "GitHub");
    let before = tables(&db);
    assert!(db.get_corrections("ada").unwrap().is_empty());
    assert!(db.get_all_corrections().unwrap().is_empty());
    // Undoing what was never done is not a correction either.
    db.set_account_state("ada", "GitHub", None).unwrap();
    db.restore_fact(&names(&["ada"]), "bio", "x").unwrap();
    db.set_fact_level(&names(&["ada"]), "bio", "x", None)
        .unwrap();
    // A refused one leaves nothing behind.
    assert!(matches!(
        db.remove_fact(&names(&["nobody"]), "bio", "x"),
        Err(PeopleError::NothingStored(name)) if name == "nobody"
    ));
    assert_eq!(tables(&db), before);

    db.set_account_state("ada", "GitHub", Some(AccountState::NotThem))
        .unwrap();
    assert!(db.has_table("account_corrections").unwrap());
}

#[test]
fn corrections_are_replaced_and_undone_one_by_one() {
    let db = SiftDb::open(":memory:").unwrap();
    save(&db, "ada", "GitHub");
    save(&db, "ada_l", "GitHub");
    db.set_account_state("ada", "GitHub", Some(AccountState::NotThem))
        .unwrap();
    db.set_account_state("ada", "GitHub", Some(AccountState::Theirs))
        .unwrap();
    // Not found yet: the correction waits for the scan that finds it.
    db.set_account_state("ada", "Reddit", Some(AccountState::Unsure))
        .unwrap();
    let both = names(&["ada", "ada_l"]);
    db.remove_fact(&both, "location", "Porto,  Portugal")
        .unwrap();
    db.remove_fact(&both, "location", "porto, portugal")
        .unwrap();

    let porto = RemovedFact {
        field: "location".into(),
        value: "Porto,  Portugal".into(),
    };
    assert_eq!(
        db.get_corrections("ada").unwrap(),
        Corrections {
            accounts: vec![
                ("GitHub".into(), AccountState::Theirs),
                ("Reddit".into(), AccountState::Unsure),
            ],
            removed: vec![porto.clone()],
            levels: Vec::new(),
        }
    );
    assert_eq!(db.get_all_corrections().unwrap()["ada_l"].removed, [porto]);

    // All or none: the second username does not exist.
    db.restore_fact(&names(&["ada", "nobody"]), "location", "PORTO, Portugal")
        .unwrap_err();
    assert_eq!(db.get_corrections("ada").unwrap().removed.len(), 1);
    db.restore_fact(&both, "location", "PORTO, Portugal")
        .unwrap();
    assert!(db.get_corrections("ada_l").unwrap().is_empty());
    db.set_account_state("ada", "GitHub", None).unwrap();
    assert_eq!(
        db.get_corrections("ada").unwrap().accounts,
        [("Reddit".to_owned(), AccountState::Unsure)]
    );
}

#[test]
fn a_fact_has_a_level_or_is_removed_never_both() {
    let db = SiftDb::open(":memory:").unwrap();
    save(&db, "ada", "GitHub");
    let ada = names(&["ada"]);
    let set = |value: &str, level| db.set_fact_level(&ada, "bio", value, level).unwrap();
    set("Likes tea", Some(FactLevel::Weak));
    set("likes  TEA", Some(FactLevel::Strong));
    assert_eq!(
        db.get_corrections("ada").unwrap().levels,
        [LevelledFact {
            field: "bio".into(),
            value: "Likes tea".into(),
            level: FactLevel::Strong,
        }]
    );

    db.remove_fact(&ada, "bio", "Likes tea").unwrap();
    let made = db.get_corrections("ada").unwrap();
    assert_eq!((made.removed.len(), made.levels.len()), (1, 0));
    // Taking back a level that is not there leaves the removal alone.
    set("Likes tea", None);
    assert_eq!(db.get_corrections("ada").unwrap(), made);

    set("Likes tea", Some(FactLevel::Weak));
    let made = db.get_corrections("ada").unwrap();
    assert_eq!((made.removed.len(), made.levels.len()), (0, 1));
    // All or none: the second username does not exist.
    db.set_fact_level(&names(&["ada", "nobody"]), "bio", "Likes tea", None)
        .unwrap_err();
    assert_eq!(db.get_corrections("ada").unwrap(), made);
    set("Likes tea", None);
    assert!(db.get_corrections("ada").unwrap().is_empty());
}

#[test]
fn a_fresh_scan_keeps_them_and_deleting_the_username_does_not() {
    let db = SiftDb::open(":memory:").unwrap();
    save(&db, "ada", "GitHub");
    db.set_account_state("ada", "GitHub", Some(AccountState::Theirs))
        .unwrap();
    db.remove_fact(&names(&["ada"]), "bio", "x").unwrap();
    db.set_fact_level(&names(&["ada"]), "bio", "y", Some(FactLevel::Weak))
        .unwrap();
    save(&db, "ada", "GitHub");
    let kept = db.get_corrections("ada").unwrap();
    assert_eq!(
        (kept.accounts.len(), kept.removed.len(), kept.levels.len()),
        (1, 1, 1)
    );

    db.delete_username_locked("ada").unwrap();
    // The next username can be given the same id.
    save(&db, "someone_else", "GitHub");
    assert!(db.get_all_corrections().unwrap().is_empty());
}

#[test]
fn capitals_and_spaces_do_not_make_another_value() {
    assert_eq!(
        fact_key("  New\u{a0}York \n City"),
        fact_key("new york city")
    );
    assert_ne!(fact_key("New York"), fact_key("New York City"));
}
