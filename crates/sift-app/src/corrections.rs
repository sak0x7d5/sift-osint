//! What the user corrected by hand, laid over a stored profile when it is
//! read.
//!
//! The stored profile stays what the build made it, so a correction applies at
//! once, undoing it gives back exactly the profile from before, and it does
//! not matter what decided: a model, a rule or a plain reader. With no
//! corrections nothing here changes a byte.
//!
//! Two corrections exist. An ACCOUNT is theirs, unsure or not them, which
//! decides where every fact from it goes. A FACT is strong, weak or removed,
//! whichever page says it, and that wins over what its accounts are. In a
//! person's profile an account keeps the state its own username gave it, and
//! what is said of a fact for any of the usernames holds for all of them: they
//! are one human. Where two of them differ the more careful one counts.

use std::collections::{BTreeSet, HashMap};

use serde::Serialize;
use serde_json::{Map, Value as Json, json};
use sift_core::profile_fields::is_username_variant;
use sift_store::corrections::{AccountState, Corrections, FactLevel, fact_key};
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

impl From<FactLevel> for Standing {
    fn from(level: FactLevel) -> Self {
        match level {
            FactLevel::Strong => Self::Confident,
            FactLevel::Weak => Self::Unsure,
        }
    }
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

/// One fact whose level the user set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LevelledValue {
    pub field: String,
    pub value: String,
    pub level: FactLevel,
    /// The usernames it was set for; only in a person's corrections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usernames: Option<Vec<String>>,
}

/// Everything the user corrected in one record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CorrectionsView {
    pub accounts: Vec<AccountCorrection>,
    pub removed: Vec<RemovedValue>,
    pub levels: Vec<LevelledValue>,
}

/// A username nobody corrected anything of.
static NONE: Corrections = Corrections {
    accounts: Vec::new(),
    removed: Vec::new(),
    levels: Vec::new(),
};

/// The corrections that apply to one profile: one username's, or those of
/// every username of a person.
pub(crate) struct Overlay<'a> {
    owners: Vec<(&'a str, &'a Corrections)>,
    /// Each page of the profile names its own username.
    person: bool,
}

/// One page a profile was built from, or one the user added to it.
pub(crate) struct Page {
    pub owner: String,
    pub site_name: String,
    /// What the build decided, None when it did not.
    pub automatic: Option<Standing>,
}

pub(crate) fn text<'a>(value: &'a Json, key: &str) -> &'a str {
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

pub(crate) fn items(raw: &Json) -> Vec<&Json> {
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
                .map(|name| (name.as_str(), corrections.get(name).unwrap_or(&NONE)))
                .collect(),
            person: true,
        }
    }

    pub(crate) fn is_person(&self) -> bool {
        self.person
    }

    fn is_empty(&self) -> bool {
        self.owners.iter().all(|(_, c)| c.is_empty())
    }

    pub(crate) fn state_of(&self, page: &Page) -> Option<AccountState> {
        self.owners
            .iter()
            .find(|(owner, _)| *owner == page.owner)
            .and_then(|(_, corrections)| corrections.state_of(&page.site_name))
    }

    pub(crate) fn removed(&self) -> BTreeSet<(&str, String)> {
        self.owners
            .iter()
            .flat_map(|(_, corrections)| &corrections.removed)
            .map(|fact| (fact.field.as_str(), fact_key(&fact.value)))
            .collect()
    }

    /// The levels the user set, by field and [`fact_key`]; none for a removed
    /// fact.
    pub(crate) fn levels(&self) -> HashMap<(&str, String), FactLevel> {
        let removed = self.removed();
        let mut levels = HashMap::new();
        for fact in self.owners.iter().flat_map(|(_, made)| &made.levels) {
            let key = (fact.field.as_str(), fact_key(&fact.value));
            if removed.contains(&key) {
                continue;
            }
            let level = levels.entry(key).or_insert(fact.level);
            if fact.level == FactLevel::Weak {
                *level = FactLevel::Weak;
            }
        }
        levels
    }

    /// The pages the build looked at, by their id.
    pub(crate) fn pages(&self, profile: &Json) -> HashMap<i64, Page> {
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
        let levels = self.levels();
        for (owner, corrections) in &self.owners {
            for fact in &corrections.levels {
                let key = fact_key(&fact.value);
                let Some(level) = levels.get(&(fact.field.as_str(), key.clone())) else {
                    continue;
                };
                let same = view
                    .levels
                    .iter_mut()
                    .find(|seen| seen.field == fact.field && fact_key(&seen.value) == key);
                if let Some(seen) = same {
                    seen.usernames
                        .get_or_insert_default()
                        .push((*owner).to_owned());
                } else {
                    view.levels.push(LevelledValue {
                        field: fact.field.clone(),
                        value: fact.value.clone(),
                        level: *level,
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
    /// left out and the user put back brings the facts its page holds now. A
    /// fact the user set a level for goes where that says, whoever states it.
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
        let levels = self.levels();
        let aggregate = profile.get("mode").and_then(Json::as_str) == Some("aggregate");

        let mut standing: HashMap<i64, Standing> = pages
            .iter()
            .filter_map(|(id, page)| {
                Some((*id, self.state_of(page).map(Into::into).or(page.automatic)?))
            })
            .collect();
        let (added, left_out): (Vec<OtherPage>, Vec<OtherPage>) = self
            .other_pages(db, &pages, !levels.is_empty())?
            .into_iter()
            .partition(|page| page.standing != Standing::Excluded);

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
        for page in added.iter().chain(&left_out) {
            standing.insert(page.site_id, page.standing);
            for (field, values) in &page.facts {
                for value in values {
                    // From a page left out, only what the user wants kept.
                    if page.standing == Standing::Excluded
                        && !levels.contains_key(&(field.as_str(), fact_key(value)))
                    {
                        continue;
                    }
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
                            _ if let Some(level) =
                                levels.get(&(field.as_str(), fact_key(text))) =>
                            {
                                target == (*level).into()
                            }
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
            let mut ids: Vec<i64> = before
                .iter()
                .filter(|id| standing.get(id) != Some(&Standing::Excluded))
                .copied()
                .collect();
            if ids.is_empty() && levels.contains_key(&(key.0.as_str(), fact_key(&key.1))) {
                ids.clone_from(before);
            }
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

    /// The pages with facts that the build kept out of the profile: those of
    /// accounts the user put into it, with what they say now, and with
    /// `left_out` those of accounts that are not them.
    pub(crate) fn other_pages(
        &self,
        db: &SiftDb,
        pages: &HashMap<i64, Page>,
        left_out: bool,
    ) -> Result<Vec<OtherPage>, AppError> {
        let mut others = Vec::new();
        for (owner, corrections) in &self.owners {
            let wanted = |state: &AccountState| left_out || *state != AccountState::NotThem;
            if !left_out && !corrections.accounts.iter().any(|(_, state)| wanted(state)) {
                continue;
            }
            for record in db.get_site_extractions(owner)? {
                let built = pages
                    .values()
                    .find(|page| page.owner == *owner && page.site_name == record.site_name)
                    .and_then(|page| page.automatic);
                if matches!(built, Some(Standing::Confident | Standing::Unsure)) {
                    continue;
                }
                let state = corrections.state_of(&record.site_name);
                let Some(standing) = state.map(Standing::from).or(built) else {
                    continue;
                };
                let (true, Some(raw)) = (
                    left_out || standing != Standing::Excluded,
                    &record.ai_extraction,
                ) else {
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
                others.push(OtherPage {
                    site_id: record.site_id,
                    site_name: record.site_name,
                    site_url: record.site_url,
                    owner: (*owner).to_owned(),
                    standing,
                    facts,
                });
            }
        }
        Ok(others)
    }

    /// The source list, saying of each corrected account what the user said.
    fn decisions(
        &self,
        profile: &Map<String, Json>,
        pages: &HashMap<i64, Page>,
        added: &[OtherPage],
        aggregate: bool,
    ) -> Vec<Json> {
        let said = |decision: &mut Json, standing: Standing| {
            let (disposition, identity) = match standing {
                Standing::Confident if aggregate => ("aggregated", Json::Null),
                Standing::Confident => ("included", json!("strong_match")),
                Standing::Unsure => ("included", json!("unsure")),
                Standing::Excluded => ("excluded", json!("reject")),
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
                said(decision, state.into());
            }
        }
        for page in added
            .iter()
            .filter(|page| !pages.contains_key(&page.site_id))
        {
            let mut decision = json!({
                "site_id": page.site_id, "site_name": page.site_name, "site_url": page.site_url,
            });
            said(&mut decision, page.standing);
            if self.person {
                decision["username"] = json!(page.owner);
            }
            decisions.push(decision);
        }
        decisions.sort_by_key(|decision| decision.get("site_id").and_then(Json::as_i64));
        decisions
    }
}

/// A page with facts that are not in the profile as built.
pub(crate) struct OtherPage {
    pub site_id: i64,
    pub site_name: String,
    pub site_url: Option<String>,
    pub owner: String,
    pub standing: Standing,
    pub facts: Facts,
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

/// Say how strong a fact is for these usernames, or with None go back to the
/// automatic level.
pub fn set_fact_level(
    db: &SiftDb,
    usernames: &[String],
    field: &str,
    value: &str,
    level: Option<FactLevel>,
) -> Result<(), AppError> {
    Ok(db.set_fact_level(usernames, field, value, level)?)
}
