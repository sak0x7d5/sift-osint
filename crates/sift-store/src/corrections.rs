//! What the user corrected by hand: whose an account is, which facts are wrong,
//! and how strong a fact is (`account_corrections`, `removed_facts` and
//! `fact_levels`).
//!
//! A correction never touches what a scan or a model stored. It sits beside
//! it, tied to the username, the site's name and the value, so it survives a
//! rebuild, a fresh scan and a change of model, and undoing it is deleting
//! one row. The profile the user sees is the stored one with these laid over
//! it (`sift-app`).
//!
//! Each table is created by its first correction, not when a file is opened: a database nobody corrected anything in stays exactly as it was,
//! and the reads answer "no corrections" for it.

use std::collections::HashMap;

use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use crate::db::{SiftDb, Store, text, value_int};
use crate::error::StoreError;
use crate::people::PeopleError;
use crate::pyfmt::value_str;

type Result<T> = std::result::Result<T, PeopleError>;

/// Whose an account is, as the user decided it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    /// This person's: its facts are confident ones.
    Theirs,
    Unsure,
    /// Somebody else's: none of its facts count.
    NotThem,
}

impl AccountState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Theirs => "theirs",
            Self::Unsure => "unsure",
            Self::NotThem => "not_them",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Theirs, Self::Unsure, Self::NotThem]
            .into_iter()
            .find(|state| state.as_str() == text)
    }
}

/// How strong the user says a fact is. A wrong one is a [`RemovedFact`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FactLevel {
    Strong,
    Weak,
}

impl FactLevel {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Strong => "strong",
            Self::Weak => "weak",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Strong, Self::Weak]
            .into_iter()
            .find(|level| level.as_str() == text)
    }
}

/// A fact whose level the user set, as it was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LevelledFact {
    pub field: String,
    pub value: String,
    pub level: FactLevel,
}

/// A fact the user removed, as it was shown.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedFact {
    pub field: String,
    pub value: String,
}

/// Every correction on one username, oldest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Corrections {
    /// By site name.
    pub accounts: Vec<(String, AccountState)>,
    pub removed: Vec<RemovedFact>,
    /// Never one that is also removed.
    pub levels: Vec<LevelledFact>,
}

impl Corrections {
    pub fn is_empty(&self) -> bool {
        self.accounts.is_empty() && self.removed.is_empty() && self.levels.is_empty()
    }

    pub fn state_of(&self, site_name: &str) -> Option<AccountState> {
        self.accounts
            .iter()
            .find(|(name, _)| name == site_name)
            .map(|(_, state)| *state)
    }
}

/// How two values are compared: capitals and extra spaces don't matter.
pub fn fact_key(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

const ACCOUNTS: &str = "account_corrections";
const REMOVED: &str = "removed_facts";
const LEVELS: &str = "fact_levels";
/// Every table a correction is kept in.
pub(crate) const TABLES: [&str; 3] = [ACCOUNTS, REMOVED, LEVELS];

const CREATE_ACCOUNTS: &str = r#"
    CREATE TABLE IF NOT EXISTS account_corrections (
        username_id INTEGER NOT NULL,
        site_name TEXT NOT NULL,
        state TEXT NOT NULL,
        corrected_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (username_id, site_name),
        FOREIGN KEY (username_id) REFERENCES usernames (id) ON DELETE CASCADE
    )
"#;

const CREATE_REMOVED: &str = r#"
    CREATE TABLE IF NOT EXISTS removed_facts (
        username_id INTEGER NOT NULL,
        field TEXT NOT NULL,
        value_key TEXT NOT NULL,
        value TEXT NOT NULL,
        removed_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (username_id, field, value_key),
        FOREIGN KEY (username_id) REFERENCES usernames (id) ON DELETE CASCADE
    )
"#;

const CREATE_LEVELS: &str = r#"
    CREATE TABLE IF NOT EXISTS fact_levels (
        username_id INTEGER NOT NULL,
        field TEXT NOT NULL,
        value_key TEXT NOT NULL,
        value TEXT NOT NULL,
        level TEXT NOT NULL,
        set_at TIMESTAMP DEFAULT CURRENT_TIMESTAMP,
        PRIMARY KEY (username_id, field, value_key),
        FOREIGN KEY (username_id) REFERENCES usernames (id) ON DELETE CASCADE
    )
"#;

impl Store {
    fn known_username_id(&self, username: &str) -> Result<Value> {
        let row = self
            .query_one(
                "SELECT id FROM usernames WHERE username = ?",
                &[text(username)],
            )?
            .ok_or_else(|| PeopleError::NothingStored(username.to_owned()))?;
        Ok(Value::Integer(value_int(&Self::column(&row, "id"))?))
    }

    /// Every correction in the file, or one username's.
    fn read_corrections(
        &self,
        username: Option<&str>,
    ) -> std::result::Result<HashMap<String, Corrections>, StoreError> {
        let mut all: HashMap<String, Corrections> = HashMap::new();
        let (filter, params) = match username {
            Some(username) => ("WHERE u.username = ?", vec![text(username)]),
            None => ("", Vec::new()),
        };
        if self.has_table(ACCOUNTS)? {
            for row in self.query(
                &format!(
                    "SELECT u.username, c.site_name, c.state FROM {ACCOUNTS} c \
                     JOIN usernames u ON u.id = c.username_id {filter} \
                     ORDER BY c.corrected_at, c.rowid"
                ),
                &params,
            )? {
                // A state another version wrote is no correction to this one.
                if let Some(state) = AccountState::parse(&value_str(&Self::column(&row, "state"))) {
                    all.entry(value_str(&Self::column(&row, "username")))
                        .or_default()
                        .accounts
                        .push((value_str(&Self::column(&row, "site_name")), state));
                }
            }
        }
        if self.has_table(REMOVED)? {
            for row in self.query(
                &format!(
                    "SELECT u.username, r.field, r.value FROM {REMOVED} r \
                     JOIN usernames u ON u.id = r.username_id {filter} \
                     ORDER BY r.removed_at, r.rowid"
                ),
                &params,
            )? {
                all.entry(value_str(&Self::column(&row, "username")))
                    .or_default()
                    .removed
                    .push(RemovedFact {
                        field: value_str(&Self::column(&row, "field")),
                        value: value_str(&Self::column(&row, "value")),
                    });
            }
        }
        if self.has_table(LEVELS)? {
            for row in self.query(
                &format!(
                    "SELECT u.username, l.field, l.value, l.level FROM {LEVELS} l \
                     JOIN usernames u ON u.id = l.username_id {filter} \
                     ORDER BY l.set_at, l.rowid"
                ),
                &params,
            )? {
                if let Some(level) = FactLevel::parse(&value_str(&Self::column(&row, "level"))) {
                    all.entry(value_str(&Self::column(&row, "username")))
                        .or_default()
                        .levels
                        .push(LevelledFact {
                            field: value_str(&Self::column(&row, "field")),
                            value: value_str(&Self::column(&row, "value")),
                            level,
                        });
                }
            }
        }
        Ok(all)
    }

    /// Take one fact out of a table of corrections, if the table is there.
    fn forget_fact(
        &self,
        table: &str,
        username_id: &Value,
        field: &str,
        value: &str,
    ) -> Result<()> {
        if self.has_table(table)? {
            self.execute_raw(
                &format!(
                    "DELETE FROM {table} WHERE username_id = ? AND field = ? AND value_key = ?"
                ),
                &[username_id.clone(), text(field), text(&fact_key(value))],
            )?;
        }
        Ok(())
    }
}

impl SiftDb {
    /// One username's corrections; empty when there are none.
    pub fn get_corrections(&self, username: &str) -> std::result::Result<Corrections, StoreError> {
        Ok(self
            .store()
            .read_corrections(Some(username))?
            .remove(username)
            .unwrap_or_default())
    }

    /// Every username that has corrections, with them.
    pub fn get_all_corrections(
        &self,
    ) -> std::result::Result<HashMap<String, Corrections>, StoreError> {
        self.store().read_corrections(None)
    }

    /// Decide whose an account is, or with `None` go back to the automatic
    /// decision. The site needs no stored result: the correction then waits
    /// for the scan that finds one.
    pub fn set_account_state(
        &self,
        username: &str,
        site_name: &str,
        state: Option<AccountState>,
    ) -> Result<()> {
        self.write(|store| {
            store.begin_immediate()?;
            let username_id = store.known_username_id(username)?;
            match state {
                Some(state) => {
                    store.execute_raw(CREATE_ACCOUNTS, &[])?;
                    store.execute_raw(
                        r#"
                        INSERT INTO account_corrections (username_id, site_name, state)
                        VALUES (?, ?, ?)
                        ON CONFLICT (username_id, site_name) DO UPDATE SET
                            state = excluded.state,
                            corrected_at = CURRENT_TIMESTAMP
                        "#,
                        &[username_id, text(site_name), text(state.as_str())],
                    )?;
                }
                None if store.has_table(ACCOUNTS)? => {
                    store.execute_raw(
                        "DELETE FROM account_corrections WHERE username_id = ? AND site_name = ?",
                        &[username_id, text(site_name)],
                    )?;
                }
                None => {}
            }
            Ok(())
        })
    }

    /// Say how strong a fact is for these usernames, or with `None` go back
    /// to the automatic level; all or none. A removed fact given a level is
    /// back.
    pub fn set_fact_level(
        &self,
        usernames: &[String],
        field: &str,
        value: &str,
        level: Option<FactLevel>,
    ) -> Result<()> {
        self.write(|store| {
            store.begin_immediate()?;
            for username in usernames {
                let username_id = store.known_username_id(username)?;
                let Some(level) = level else {
                    store.forget_fact(LEVELS, &username_id, field, value)?;
                    continue;
                };
                store.forget_fact(REMOVED, &username_id, field, value)?;
                store.execute_raw(CREATE_LEVELS, &[])?;
                store.execute_raw(
                    r#"
                    INSERT INTO fact_levels (username_id, field, value_key, value, level)
                    VALUES (?, ?, ?, ?, ?)
                    ON CONFLICT (username_id, field, value_key) DO UPDATE SET
                        level = excluded.level,
                        set_at = CURRENT_TIMESTAMP
                    "#,
                    &[
                        username_id,
                        text(field),
                        text(&fact_key(value)),
                        text(value),
                        text(level.as_str()),
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Leave a fact out of these usernames' profiles, all or none of them. It
    /// no longer has a level.
    pub fn remove_fact(&self, usernames: &[String], field: &str, value: &str) -> Result<()> {
        self.write(|store| {
            store.begin_immediate()?;
            store.execute_raw(CREATE_REMOVED, &[])?;
            for username in usernames {
                let username_id = store.known_username_id(username)?;
                store.forget_fact(LEVELS, &username_id, field, value)?;
                store.execute_raw(
                    r#"
                    INSERT INTO removed_facts (username_id, field, value_key, value)
                    VALUES (?, ?, ?, ?)
                    ON CONFLICT (username_id, field, value_key) DO NOTHING
                    "#,
                    &[
                        username_id,
                        text(field),
                        text(&fact_key(value)),
                        text(value),
                    ],
                )?;
            }
            Ok(())
        })
    }

    /// Put a removed fact back, all or none.
    pub fn restore_fact(&self, usernames: &[String], field: &str, value: &str) -> Result<()> {
        self.write(|store| {
            store.begin_immediate()?;
            for username in usernames {
                let username_id = store.known_username_id(username)?;
                store.forget_fact(REMOVED, &username_id, field, value)?;
            }
            Ok(())
        })
    }
}
