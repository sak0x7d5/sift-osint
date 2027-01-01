//! People: named groups of usernames that one human is believed to use, each
//! with one profile built across all of them (`people` and `person_usernames`).
//!
//! Every write here is explicit and named; nothing links usernames on its own,
//! because a wrong link mixes two people's facts into one profile. A username
//! belongs to at most one person. Deleting a person removes the group and its
//! profile and NEVER the usernames or their results, the opposite of
//! [`SiftDb::delete_username`].
//!
//! Each write takes the lock with `BEGIN IMMEDIATE` before it looks anything
//! up, so a check and the write it guards cannot be split by another program.
//! The reads answer "nobody" for a file that predates the tables, because the
//! read-only open never creates them.

use rusqlite::types::Value;

use crate::db::{
    AiProfileEvidenceRecord, ProfileSummaryCache, SiftDb, SiteExtractionRecord, Store, text,
    value_int, value_int_or_zero,
};
use crate::error::StoreError;
use crate::pyfmt::{optional_str, value_str};

const CLAIMED: &str = "Claimed";

/// The longest name a person can have, in characters.
pub const MAX_PERSON_NAME: usize = 80;

/// Why an operation on a person was refused.
#[derive(Debug, thiserror::Error)]
pub enum PeopleError {
    #[error("a person needs a name")]
    NameEmpty,
    #[error("a person's name can be at most {MAX_PERSON_NAME} characters")]
    NameTooLong,
    #[error("a person called {0:?} already exists")]
    NameTaken(String),
    #[error("no person called {0:?}")]
    NoSuchPerson(String),
    #[error("nothing is stored for {0:?}")]
    NothingStored(String),
    /// Refused rather than silently moved: moving a username changes what two
    /// profiles say, so it has to be removed from the first person on purpose.
    #[error("{username:?} already belongs to {owner:?}; remove it from there first")]
    BelongsTo { username: String, owner: String },
    #[error(transparent)]
    Store(#[from] StoreError),
}

type Result<T> = std::result::Result<T, PeopleError>;

/// One line of the people list. `last_scanned_at` is raw, as in
/// [`crate::db::StoredUsernameListing`].
#[derive(Debug, Clone, PartialEq)]
pub struct StoredPersonListing {
    pub name: String,
    /// In the order they were linked.
    pub usernames: Vec<String>,
    pub total_sites: i64,
    pub claimed_sites: i64,
    pub last_scanned_at: Value,
    /// The stored profile, raw.
    pub profile_summary: Option<String>,
    pub profile_updated_at: Option<String>,
}

/// Whitespace runs collapsed to one space, as every name is stored.
pub fn clean_person_name(name: &str) -> Result<String> {
    let cleaned = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if cleaned.is_empty() {
        return Err(PeopleError::NameEmpty);
    }
    if cleaned.chars().count() > MAX_PERSON_NAME {
        return Err(PeopleError::NameTooLong);
    }
    Ok(cleaned)
}

impl Store {
    fn person_id(&self, name: &str) -> Result<Option<i64>> {
        self.id_of("SELECT id FROM people WHERE name = ?", name)
    }

    fn known_person_id(&self, name: &str) -> Result<i64> {
        self.person_id(name)?
            .ok_or_else(|| PeopleError::NoSuchPerson(name.to_owned()))
    }

    fn username_id(&self, username: &str) -> Result<Option<i64>> {
        self.id_of("SELECT id FROM usernames WHERE username = ?", username)
    }

    fn id_of(&self, sql: &str, name: &str) -> Result<Option<i64>> {
        Ok(self
            .query_one(sql, &[text(name)])?
            .map(|row| value_int(&Self::column(&row, "id")))
            .transpose()?)
    }

    /// The stored profile stays readable but no longer counts as current: the
    /// next build does not answer from it.
    fn invalidate_person(&self, person_id: i64) -> Result<()> {
        self.execute_raw(
            "UPDATE people SET profile_summary_input_hash = NULL WHERE id = ?",
            &[Value::Integer(person_id)],
        )?;
        Ok(())
    }

    fn person_usernames(&self, person_id: i64) -> Result<Vec<String>> {
        Ok(self
            .query(
                r#"
                SELECT u.username
                FROM person_usernames pu
                JOIN usernames u ON u.id = pu.username_id
                WHERE pu.person_id = ?
                ORDER BY pu.linked_at, pu.rowid
                "#,
                &[Value::Integer(person_id)],
            )?
            .iter()
            .map(|row| value_str(&Self::column(row, "username")))
            .collect())
    }

    /// The person a username belongs to: its id and name.
    fn owner_of(&self, username_id: i64) -> Result<Option<(i64, String)>> {
        self.query_one(
            r#"
            SELECT p.id, p.name
            FROM person_usernames pu
            JOIN people p ON p.id = pu.person_id
            WHERE pu.username_id = ?
            "#,
            &[Value::Integer(username_id)],
        )?
        .map(|row| {
            Ok((
                value_int(&Self::column(&row, "id"))?,
                value_str(&Self::column(&row, "name")),
            ))
        })
        .transpose()
    }

    fn insert_link(&self, person_id: i64, username: &str) -> Result<()> {
        let username_id = self
            .username_id(username)?
            .ok_or_else(|| PeopleError::NothingStored(username.to_owned()))?;
        if let Some((owner_id, owner)) = self.owner_of(username_id)? {
            if owner_id == person_id {
                return Ok(());
            }
            return Err(PeopleError::BelongsTo {
                username: username.to_owned(),
                owner,
            });
        }
        self.execute_raw(
            "INSERT INTO person_usernames (person_id, username_id) VALUES (?, ?)",
            &[Value::Integer(person_id), Value::Integer(username_id)],
        )?;
        self.invalidate_person(person_id)
    }
}

impl SiftDb {
    /// A person that may start with usernames already in the database. All or
    /// nothing: a username that cannot be linked leaves no person behind.
    /// Answers the name as stored.
    pub fn create_person(&self, name: &str, usernames: &[String]) -> Result<String> {
        let name = clean_person_name(name)?;
        self.write(|store| {
            store.begin_immediate()?;
            if store.person_id(&name)?.is_some() {
                return Err(PeopleError::NameTaken(name.clone()));
            }
            store.execute_raw("INSERT INTO people (name) VALUES (?)", &[text(&name)])?;
            let person_id = store.known_person_id(&name)?;
            for username in usernames {
                store.insert_link(person_id, username)?;
            }
            Ok(name.clone())
        })
    }

    /// Answers the new name as stored. The profile is stale afterwards: it
    /// carries the name it was built under, and the name is part of its hash.
    pub fn rename_person(&self, old: &str, new: &str) -> Result<String> {
        let new = clean_person_name(new)?;
        self.write(|store| {
            store.begin_immediate()?;
            let person_id = store.known_person_id(old)?;
            if new == old {
                return Ok(new.clone());
            }
            if store.person_id(&new)?.is_some() {
                return Err(PeopleError::NameTaken(new.clone()));
            }
            store.execute_raw(
                "UPDATE people SET name = ? WHERE id = ?",
                &[text(&new), Value::Integer(person_id)],
            )?;
            store.invalidate_person(person_id)?;
            Ok(new.clone())
        })
    }

    /// Remove a person and its profile; answers the usernames it held. Those,
    /// and every result stored for them, are kept.
    pub fn delete_person(&self, name: &str) -> Result<Vec<String>> {
        self.write(|store| {
            store.begin_immediate()?;
            let person_id = store.known_person_id(name)?;
            let usernames = store.person_usernames(person_id)?;
            let id = [Value::Integer(person_id)];
            store.execute_raw("DELETE FROM person_usernames WHERE person_id = ?", &id)?;
            store.execute_raw("DELETE FROM people WHERE id = ?", &id)?;
            Ok(usernames)
        })
    }

    /// Add stored usernames to a person, all or none. One already there is
    /// left as it is.
    pub fn link_usernames(&self, name: &str, usernames: &[String]) -> Result<()> {
        self.write(|store| {
            store.begin_immediate()?;
            let person_id = store.known_person_id(name)?;
            for username in usernames {
                store.insert_link(person_id, username)?;
            }
            Ok(())
        })
    }

    /// Remove a username from a person. Answers whether it was linked.
    pub fn unlink_username(&self, name: &str, username: &str) -> Result<bool> {
        self.write(|store| {
            store.begin_immediate()?;
            let person_id = store.known_person_id(name)?;
            let Some(username_id) = store.username_id(username)? else {
                return Ok(false);
            };
            let removed = store
                .execute_raw(
                    "DELETE FROM person_usernames WHERE person_id = ? AND username_id = ?",
                    &[Value::Integer(person_id), Value::Integer(username_id)],
                )?
                .rowcount
                > 0;
            if removed {
                store.invalidate_person(person_id)?;
            }
            Ok(removed)
        })
    }

    pub fn update_person_profile_summary(
        &self,
        name: &str,
        profile_summary: &str,
        input_hash: Option<&str>,
    ) -> Result<()> {
        self.write(|store| {
            let updated = store.execute_raw(
                r#"
                UPDATE people
                SET
                    profile_summary = ?,
                    profile_summary_input_hash = ?,
                    profile_summary_updated_at = CURRENT_TIMESTAMP
                WHERE name = ?
                "#,
                &[
                    text(profile_summary),
                    input_hash.map_or(Value::Null, text),
                    text(name),
                ],
            )?;
            if updated.rowcount == 0 {
                return Err(PeopleError::NoSuchPerson(name.to_owned()));
            }
            Ok(())
        })
    }

    pub fn invalidate_person_profile_summary(&self, name: &str) -> Result<()> {
        self.write(|store| {
            store.execute_raw(
                "UPDATE people SET profile_summary_input_hash = NULL WHERE name = ?",
                &[text(name)],
            )?;
            Ok(())
        })
    }

    // ------------------------------------------------------------------
    // Reads
    // ------------------------------------------------------------------

    /// Whether this file can hold people at all.
    fn has_people(&self) -> Result<bool> {
        Ok(self.store().has_table("people")? && self.store().has_table("person_usernames")?)
    }

    /// The usernames linked to a person, in the order they were linked; None
    /// when there is no such person.
    pub fn get_person_usernames(&self, name: &str) -> Result<Option<Vec<String>>> {
        if !self.has_people()? {
            return Ok(None);
        }
        match self.store().person_id(name)? {
            Some(person_id) => self.store().person_usernames(person_id).map(Some),
            None => Ok(None),
        }
    }

    /// The person a username belongs to, if any.
    pub fn get_person_of(&self, username: &str) -> Result<Option<String>> {
        if !self.has_people()? {
            return Ok(None);
        }
        let store = self.store();
        Ok(match store.username_id(username)? {
            Some(username_id) => store.owner_of(username_id)?.map(|(_, name)| name),
            None => None,
        })
    }

    /// (username, person) for every linked username.
    pub fn get_person_map(&self) -> Result<Vec<(String, String)>> {
        if !self.has_people()? {
            return Ok(Vec::new());
        }
        Ok(self
            .store()
            .query(
                r#"
                SELECT u.username, p.name
                FROM person_usernames pu
                JOIN people p ON p.id = pu.person_id
                JOIN usernames u ON u.id = pu.username_id
                ORDER BY u.username
                "#,
                &[],
            )?
            .iter()
            .map(|row| {
                (
                    value_str(&Store::column(row, "username")),
                    value_str(&Store::column(row, "name")),
                )
            })
            .collect())
    }

    /// Every person, most recently scanned first, people with no scans last.
    pub fn list_people(&self) -> Result<Vec<StoredPersonListing>> {
        if !self.has_people()? {
            return Ok(Vec::new());
        }
        self.store()
            .query(
                r#"
                SELECT
                    p.id AS id,
                    p.name AS name,
                    p.profile_summary AS profile_summary,
                    p.profile_summary_updated_at AS profile_updated_at,
                    COUNT(r.id) AS total_sites,
                    SUM(CASE WHEN r.status = ? THEN 1 ELSE 0 END) AS claimed_sites,
                    MAX(r.scanned_at) AS last_scanned_at
                FROM people p
                LEFT JOIN person_usernames pu ON pu.person_id = p.id
                LEFT JOIN results r ON r.username_id = pu.username_id
                GROUP BY p.id
                ORDER BY MAX(r.scanned_at) IS NULL, MAX(r.scanned_at) DESC, p.name ASC
                "#,
                &[text(CLAIMED)],
            )?
            .iter()
            .map(|row| {
                let column = |name: &str| Store::column(row, name);
                Ok(StoredPersonListing {
                    name: value_str(&column("name")),
                    usernames: self.store().person_usernames(value_int(&column("id"))?)?,
                    total_sites: value_int_or_zero(&column("total_sites"))?,
                    claimed_sites: value_int_or_zero(&column("claimed_sites"))?,
                    last_scanned_at: column("last_scanned_at"),
                    profile_summary: optional_str(&column("profile_summary")),
                    profile_updated_at: optional_str(&column("profile_updated_at")),
                })
            })
            .collect()
    }

    /// Pass 2's input for a person: every linked username's claimed pages, the
    /// rows [`SiftDb::get_ai_profile_evidence`] returns for each, with the
    /// username attached. `results.id` is unique across usernames, so a site
    /// id stays a valid key for provenance.
    pub fn get_person_profile_evidence(&self, name: &str) -> Result<Vec<AiProfileEvidenceRecord>> {
        if !self.has_people()? {
            return Ok(Vec::new());
        }
        self.store()
            .query(
                r#"
                SELECT
                    r.id,
                    r.site_name,
                    r.site_url,
                    r.scanned_at,
                    r.ai_extraction,
                    r.ai_extraction_contract_hash,
                    u.username
                FROM people p
                JOIN person_usernames pu ON pu.person_id = p.id
                JOIN usernames u ON u.id = pu.username_id
                JOIN results r ON r.username_id = u.id
                WHERE p.name = ?
                    AND r.status = ?
                    AND NULLIF(TRIM(r.response_text), '') IS NOT NULL
                ORDER BY r.id
                "#,
                &[text(name), text(CLAIMED)],
            )?
            .iter()
            .map(|row| {
                let column = |name: &str| Store::column(row, name);
                Ok(AiProfileEvidenceRecord {
                    site_id: value_int(&column("id"))?,
                    site_name: value_str(&column("site_name")),
                    site_url: optional_str(&column("site_url")),
                    scanned_at: optional_str(&column("scanned_at")),
                    ai_extraction: optional_str(&column("ai_extraction")),
                    ai_extraction_contract_hash: optional_str(&column(
                        "ai_extraction_contract_hash",
                    )),
                    username: Some(value_str(&column("username"))),
                })
            })
            .collect()
    }

    pub fn get_person_profile_cache(&self, name: &str) -> Result<Option<ProfileSummaryCache>> {
        if !self.has_people()? {
            return Ok(None);
        }
        Ok(self
            .store()
            .query_one(
                r#"
                SELECT
                    profile_summary,
                    profile_summary_input_hash,
                    profile_summary_updated_at
                FROM people
                WHERE name = ?
                "#,
                &[text(name)],
            )?
            .map(|row| {
                let column = |name: &str| optional_str(&Store::column(&row, name));
                ProfileSummaryCache {
                    profile_summary: column("profile_summary"),
                    input_hash: column("profile_summary_input_hash"),
                    updated_at: column("profile_summary_updated_at"),
                }
            }))
    }

    /// Every username's claimed sites with their extractions, in one read: the
    /// input to link suggestions, which compare every username with every
    /// other. The page text is not read. By username, then site.
    pub fn get_all_site_extractions(&self) -> Result<Vec<(String, Vec<SiteExtractionRecord>)>> {
        let mut grouped: Vec<(String, Vec<SiteExtractionRecord>)> = Vec::new();
        for row in self.store().query(
            r#"
            SELECT
                u.username,
                r.id,
                r.site_name,
                r.site_url,
                r.scanned_at,
                r.ai_extraction,
                r.ai_extraction_contract_hash,
                r.ai_extraction_model,
                r.ai_extraction_reasoning
            FROM results r
            JOIN usernames u ON u.id = r.username_id
            WHERE r.status = ?
            ORDER BY u.username, r.site_name COLLATE NOCASE
            "#,
            &[text(CLAIMED)],
        )? {
            let column = |name: &str| Store::column(&row, name);
            let username = value_str(&column("username"));
            let record = SiteExtractionRecord {
                site_id: value_int(&column("id"))?,
                site_name: value_str(&column("site_name")),
                site_url: optional_str(&column("site_url")),
                scanned_at: optional_str(&column("scanned_at")),
                ai_extraction: optional_str(&column("ai_extraction")),
                ai_extraction_contract_hash: optional_str(&column("ai_extraction_contract_hash")),
                ai_extraction_model: optional_str(&column("ai_extraction_model")),
                ai_extraction_reasoning: optional_str(&column("ai_extraction_reasoning")),
            };
            match grouped.last_mut() {
                Some((last, records)) if *last == username => records.push(record),
                _ => grouped.push((username, vec![record])),
            }
        }
        Ok(grouped)
    }
}
