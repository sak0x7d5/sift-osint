//! What the user corrected by hand, laid over a stored profile when it is
//! read.
//!
//! The stored profile stays what the build made it, so a correction applies at
//! once, undoing it gives back exactly the profile from before, and it does
//! not matter what decided: a model, a rule or a plain reader. With no
//! corrections nothing here changes a byte.
//!
//! Two corrections exist. An ACCOUNT is theirs, unsure or not them, which
//! decides where every fact from it goes. A FACT is removed, whichever page
//! says it. In a person's profile an account keeps the state its own username
//! gave it, and a fact removed for any of the usernames is gone: they are one
//! human, and it is wrong about them.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use serde_json::{Map, Value as Json, json};
use sift_core::profile_fields::is_username_variant;
use sift_store::corrections::{AccountState, Corrections, fact_key};
use sift_store::db::SiftDb;

use crate::error::AppError;
use crate::library::{Facts, ProfileSynthesis, parse_facts};

/// Where a fact stands because of the account it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Standing {
    Confident,
    Unsure,
    Excluded,
}

impl From<AccountState> for Standing {
    fn from(state: AccountState) -> Self {
        match state {
            AccountState::Theirs => Self::Confident,
            AccountState::Unsure => Self::Unsure,
            AccountState::NotThem => Self::Excluded,
        }
    }
}

/// One account the user decided.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountCorrection {
    pub site_name: String,
    pub state: AccountState,
    /// What the last build made of it, and what undoing goes back to. None:
    /// no build has judged it.
    pub automatic: Option<Standing>,
    /// The username it was found under; only in a person's corrections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
}

/// One fact the user removed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RemovedValue {
    pub field: String,
    pub value: String,
    /// The usernames it was removed for; only in a person's corrections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usernames: Option<Vec<String>>,
}

/// Everything the user corrected in one record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CorrectionsView {
    pub accounts: Vec<AccountCorrection>,
    pub removed: Vec<RemovedValue>,
}

/// The corrections that apply to one profile: one username's, or those of
/// every username of a person.
pub(crate) struct Overlay<'a> {
    owners: Vec<(&'a str, &'a Corrections)>,
    /// Each page of the profile names its own username.
    person: bool,
}

/// One page a profile was built from, or one the user added to it.
struct Page {
    owner: String,
    site_name: String,
    /// What the build decided, None when it did not.
    automatic: Option<Standing>,
}

fn text<'a>(value: &'a Json, key: &str) -> &'a str {
    value.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn automatic(decision: &Json) -> Option<Standing> {
    match (
        text(decision, "disposition"),
        text(decision, "identity_status"),
    ) {
        ("aggregated", _) | (_, "strong_match") => Some(Standing::Confident),
        (_, "unsure") => Some(Standing::Unsure),
        ("excluded", _) | (_, "reject") => Some(Standing::Excluded),
        _ => None,
    }
}

fn items(raw: &Json) -> Vec<&Json> {
    match raw {
        Json::Array(items) => items.iter().collect(),
        other => vec![other],
    }
}

fn place(map: &mut Map<String, Json>, field: &str, value: &Json) {
    if let Json::Array(items) = map
        .entry(field.to_owned())
        .or_insert_with(|| Json::Array(Vec::new()))
        && !items.contains(value)
    {
        items.push(value.clone());
    }
}

impl<'a> Overlay<'a> {
    pub(crate) fn username(username: &'a str, corrections: &'a Corrections) -> Self {
        Self {
            owners: vec![(username, corrections)],
            person: false,
        }
    }

    pub(crate) fn person(
        usernames: &'a [String],
        corrections: &'a HashMap<String, Corrections>,
    ) -> Self {
        Self {
            owners: usernames
                .iter()
                .filter_map(|name| Some((name.as_str(), corrections.get(name)?)))
                .collect(),
            person: true,
        }
    }

    fn is_empty(&self) -> bool {
        self.owners.iter().all(|(_, c)| c.is_empty())
    }

    fn state_of(&self, page: &Page) -> Option<AccountState> {
        self.owners
            .iter()
            .find(|(owner, _)| *owner == page.owner)
            .and_then(|(_, corrections)| corrections.state_of(&page.site_name))
    }

    fn removed(&self) -> BTreeSet<(&str, String)> {
        self.owners
            .iter()
            .flat_map(|(_, corrections)| &corrections.removed)
            .map(|fact| (fact.field.as_str(), fact_key(&fact.value)))
            .collect()
    }

    /// The pages the build looked at, by their id.
    fn pages(&self, profile: &Json) -> HashMap<i64, Page> {
        let own = self.owners.first().map_or("", |(owner, _)| *owner);
        profile
            .get("source_decisions")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(|decision| {
                let owner = if self.person {
                    text(decision, "username")
                } else {
                    own
                };
                Some((
                    decision.get("site_id")?.as_i64()?,
                    Page {
                        owner: owner.to_owned(),
                        site_name: text(decision, "site_name").to_owned(),
                        automatic: automatic(decision),
                    },
                ))
            })
            .collect()
    }

    /// The corrections as the window lists them. `stored` is the profile as
    /// built, which says what each account goes back to.
    pub(crate) fn view(&self, stored: Option<&ProfileSynthesis>) -> CorrectionsView {
        let pages = stored
            .map(|profile| self.pages(&profile.0))
            .unwrap_or_default();
        let mut view = CorrectionsView::default();
        for (owner, corrections) in &self.owners {
            for (site_name, state) in &corrections.accounts {
                view.accounts.push(AccountCorrection {
                    site_name: site_name.clone(),
                    state: *state,
                    automatic: pages
                        .values()
                        .find(|page| page.owner == *owner && page.site_name == *site_name)
                        .and_then(|page| page.automatic),
                    username: self.person.then(|| (*owner).to_owned()),
                });
            }
            for fact in &corrections.removed {
                let key = fact_key(&fact.value);
                let same = view
                    .removed
                    .iter_mut()
                    .find(|seen| seen.field == fact.field && fact_key(&seen.value) == key);
                if let Some(seen) = same {
                    seen.usernames
                        .get_or_insert_default()
                        .push((*owner).to_owned());
                } else {
                    view.removed.push(RemovedValue {
                        field: fact.field.clone(),
                        value: fact.value.clone(),
                        usernames: self.person.then(|| vec![(*owner).to_owned()]),
                    });
                }
            }
        }
        view
    }

    /// The profile with the corrections laid over it.
    ///
    /// Every value goes where the sites that state it now stand: confident if
    /// one of them is, else unsure if one is, else gone. An account the build
    /// left out and the user put back brings the facts its page holds now.
    pub(crate) fn apply(
        &self,
        db: &SiftDb,
        stored: ProfileSynthesis,
    ) -> Result<ProfileSynthesis, AppError> {
        if self.is_empty() {
            return Ok(stored);
        }
        let Json::Object(mut profile) = stored.0 else {
            return Ok(stored);
        };
        let pages = self.pages(&Json::Object(profile.clone()));
        let removed = self.removed();
        let aggregate = profile.get("mode").and_then(Json::as_str) == Some("aggregate");

        let mut standing: HashMap<i64, Standing> = pages
            .iter()
            .filter_map(|(id, page)| {
                Some((*id, self.state_of(page).map(Into::into).or(page.automatic)?))
            })
            .collect();
        let added = self.added_pages(db, &pages)?;

        // Who states what: as built, plus the pages the user put back.
        let mut provenance: Vec<Json> = match profile.get("provenance") {
            Some(Json::Array(entries)) => entries.clone(),
            _ => Vec::new(),
        };
        let mut sources: HashMap<(String, String), Vec<i64>> = provenance
            .iter()
            .map(|entry| {
                let ids = entry.get("source_site_ids").and_then(Json::as_array);
                (
                    (
                        text(entry, "field").to_owned(),
                        text(entry, "value").to_owned(),
                    ),
                    ids.into_iter().flatten().filter_map(Json::as_i64).collect(),
                )
            })
            .collect();
        let mut extra = Map::new();
        for page in &added {
            standing.insert(page.site_id, page.state.into());
            for (field, values) in &page.facts {
                for value in values {
                    place(&mut extra, field, &Json::from(value.as_str()));
                    let ids = sources
                        .entry((field.clone(), value.clone()))
                        .or_insert_with(|| {
                            provenance.push(json!({
                                "field": field, "value": value,
                                "source_site_ids": [], "origins": ["extraction"]
                            }));
                            Vec::new()
                        });
                    if !ids.contains(&page.site_id) {
                        ids.push(page.site_id);
                    }
                }
            }
        }

        let object = |key: &str| match profile.get(key) {
            Some(Json::Object(map)) => map.clone(),
            _ => Map::new(),
        };
        let (strong, unsure) = (object("strong_profile"), object("unsure_profile"));
        let rebuilt = |target: Standing, own: &Map<String, Json>, other: &Map<String, Json>| {
            let mut map = Map::new();
            for (from, is_own) in [(own, true), (other, false), (&extra, false)] {
                for (field, raw) in from {
                    for value in items(raw) {
                        let text = value.as_str().unwrap_or_default();
                        if removed.contains(&(field.as_str(), fact_key(text))) {
                            continue;
                        }
                        let ids = sources.get(&(field.clone(), text.to_owned()));
                        let stays = match ids {
                            // A page the build says nothing about can't move
                            // a value, and neither can no page at all.
                            Some(ids) if !ids.is_empty() => ids
                                .iter()
                                .any(|id| standing.get(id).map_or(is_own, |s| *s == target)),
                            _ => is_own,
                        };
                        if stays {
                            place(&mut map, field, value);
                        }
                    }
                }
            }
            // The order a build stores them in.
            map.sort_keys();
            map
        };
        let new_strong = rebuilt(Standing::Confident, &strong, &unsure);
        let new_unsure = rebuilt(Standing::Unsure, &unsure, &strong);

        provenance.retain_mut(|entry| {
            let key = (
                text(entry, "field").to_owned(),
                text(entry, "value").to_owned(),
            );
            if removed.contains(&(key.0.as_str(), fact_key(&key.1))) {
                return false;
            }
            let before = &sources[&key];
            let ids: Vec<i64> = before
                .iter()
                .filter(|id| standing.get(id) != Some(&Standing::Excluded))
                .copied()
                .collect();
            let stated = !ids.is_empty() || before.is_empty();
            entry["source_site_ids"] = json!(ids);
            stated
        });

        let any = !new_strong.is_empty() || !new_unsure.is_empty();
        let status = profile.get("resolution_status").and_then(Json::as_str);
        if any && matches!(status, Some("no_evidence" | "insufficient_evidence")) {
            let status = if aggregate { "aggregated" } else { "resolved" };
            profile.insert("resolution_status".into(), json!(status));
        }
        let decisions = self.decisions(&profile, &pages, &added, aggregate);
        profile.insert("source_decisions".into(), Json::Array(decisions));
        profile.insert("strong_profile".into(), Json::Object(new_strong));
        profile.insert("unsure_profile".into(), Json::Object(new_unsure));
        profile.insert("provenance".into(), Json::Array(provenance));
        Ok(ProfileSynthesis(Json::Object(profile)))
    }

    /// The accounts the user put into the profile that the build left out,
    /// with what their pages say now.
    fn added_pages(
        &self,
        db: &SiftDb,
        pages: &HashMap<i64, Page>,
    ) -> Result<Vec<AddedPage>, AppError> {
        let mut added = Vec::new();
        for (owner, corrections) in &self.owners {
            let counted = |site_name: &str| {
                pages.values().any(|page| {
                    page.owner == *owner
                        && page.site_name == site_name
                        && matches!(page.automatic, Some(Standing::Confident | Standing::Unsure))
                })
            };
            let wanted: HashMap<&str, AccountState> = corrections
                .accounts
                .iter()
                .filter(|(site_name, state)| *state != AccountState::NotThem && !counted(site_name))
                .map(|(site_name, state)| (site_name.as_str(), *state))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            for record in db.get_site_extractions(owner)? {
                let (Some(state), Some(raw)) =
                    (wanted.get(record.site_name.as_str()), &record.ai_extraction)
                else {
                    continue;
                };
                let mut facts = parse_facts(raw);
                for (field, values) in &mut facts {
                    if matches!(
                        field.as_str(),
                        "full_name" | "aliases" | "usernames" | "name"
                    ) {
                        values.retain(|value| !is_username_variant(value, owner));
                    }
                }
                added.push(AddedPage {
                    site_id: record.site_id,
                    site_name: record.site_name,
                    site_url: record.site_url,
                    owner: (*owner).to_owned(),
                    state: *state,
                    facts,
                });
            }
        }
        Ok(added)
    }

    /// The source list, saying of each corrected account what the user said.
    fn decisions(
        &self,
        profile: &Map<String, Json>,
        pages: &HashMap<i64, Page>,
        added: &[AddedPage],
        aggregate: bool,
    ) -> Vec<Json> {
        let said = |decision: &mut Json, state: AccountState| {
            let (disposition, identity) = match state {
                AccountState::Theirs if aggregate => ("aggregated", Json::Null),
                AccountState::Theirs => ("included", json!("strong_match")),
                AccountState::Unsure => ("included", json!("unsure")),
                AccountState::NotThem => ("excluded", json!("reject")),
            };
            decision["disposition"] = json!(disposition);
            decision["identity_status"] = identity;
        };
        let mut decisions: Vec<Json> = profile
            .get("source_decisions")
            .and_then(Json::as_array)
            .cloned()
            .unwrap_or_default();
        for decision in &mut decisions {
            let page = decision
                .get("site_id")
                .and_then(Json::as_i64)
                .and_then(|id| pages.get(&id));
            if let Some(state) = page.and_then(|page| self.state_of(page)) {
                said(decision, state);
            }
        }
        for page in added
            .iter()
            .filter(|page| !pages.contains_key(&page.site_id))
        {
            let mut decision = json!({
                "site_id": page.site_id, "site_name": page.site_name, "site_url": page.site_url,
            });
            said(&mut decision, page.state);
            if self.person {
                decision["username"] = json!(page.owner);
            }
            decisions.push(decision);
        }
        decisions.sort_by_key(|decision| decision.get("site_id").and_then(Json::as_i64));
        decisions
    }
}

struct AddedPage {
    site_id: i64,
    site_name: String,
    site_url: Option<String>,
    owner: String,
    state: AccountState,
    facts: Facts,
}

// ------------------------------------------------------------------ Writes

/// Say whose an account is, or with None go back to the automatic decision.
pub fn set_account_state(
    db: &SiftDb,
    username: &str,
    site_name: &str,
    state: Option<AccountState>,
) -> Result<(), AppError> {
    Ok(db.set_account_state(username, site_name, state)?)
}

/// Leave a fact out of these usernames' profiles.
pub fn remove_fact(
    db: &SiftDb,
    usernames: &[String],
    field: &str,
    value: &str,
) -> Result<(), AppError> {
    Ok(db.remove_fact(usernames, field, value)?)
}

/// Put a removed fact back.
pub fn restore_fact(
    db: &SiftDb,
    usernames: &[String],
    field: &str,
    value: &str,
) -> Result<(), AppError> {
    Ok(db.restore_fact(usernames, field, value)?)
}
