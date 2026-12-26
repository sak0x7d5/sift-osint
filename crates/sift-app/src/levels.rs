//! How strong each fact of a profile is, and why.
//!
//! Two questions, never one number. Whether an ACCOUNT is theirs is decided by
//! the build or the user. Whether a FACT holds is worked out here from what
//! can be checked: how many sites say it, and whether the page says it about
//! itself or somewhere in its text. A fact is never strong on an account that
//! may not be theirs.
//!
//! There is no percentage on purpose. A model's own score is not one (values
//! GLiNER 2.5 gave 90% or more were right 37% of the time), so none is shown
//! until enough checked facts can back it.
//!
//! Nothing here is stored: it follows from the profile, the pages and the
//! corrections each time a record is read.

use std::collections::{BTreeSet, HashMap};

use indexmap::IndexMap;
use serde::Serialize;
use serde_json::Value as Json;
use sift_store::corrections::{FactLevel, fact_key};
use sift_store::db::SiftDb;

use crate::corrections::{Overlay, Page, Standing, items, text};
use crate::error::AppError;
use crate::library::ProfileSynthesis;
use crate::words::{Place, StoredPage, Words, find_words, read_pages};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Strong,
    Weak,
    /// Left out of the profile.
    Hidden,
}

/// What the automatic level rests on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Strong: several sites say it.
    Agree,
    /// Strong: their account says it in its title, description or record.
    About,
    /// Weak: one account of theirs says it, somewhere in the page's text.
    Once,
    /// Weak: one account says it, and nothing has shown whose that is.
    Unchecked,
    /// Weak: only accounts that may not be theirs say it.
    Unsure,
    /// Weak: the profile doesn't say where it is from.
    NoSource,
    /// Hidden: only accounts that are not them say it.
    NotThem,
}

/// What the user said of a fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Said {
    Strong,
    Weak,
    Wrong,
}

/// One account that states a fact.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FactSource {
    pub site_name: String,
    /// The username it was found under; only in a person's record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub username: Option<String>,
    /// How its page says it. None: the page was not looked at, because the
    /// account is not theirs or the page is not stored.
    pub words: Option<Words>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LevelFact {
    pub field: String,
    pub value: String,
    pub level: Level,
    /// The level without the user's say, and what undoing goes back to.
    pub automatic: Level,
    pub reason: Reason,
    pub said: Option<Said>,
    pub sources: Vec<FactSource>,
}

/// An account as its facts are weighed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Account {
    Theirs,
    /// In the profile, but nobody has checked whose it is.
    Unchecked,
    Unsure,
    NotThem,
}

struct Source {
    site_id: i64,
    site_name: String,
    owner: String,
    account: Account,
}

fn automatic(sources: &[(&Source, Option<Place>)]) -> (Level, Reason) {
    let all = |wanted: Account| sources.iter().all(|(s, _)| s.account == wanted);
    let any = |wanted: Account| sources.iter().any(|(s, _)| s.account == wanted);
    if sources.is_empty() {
        return (Level::Weak, Reason::NoSource);
    }
    if all(Account::NotThem) {
        return (Level::Hidden, Reason::NotThem);
    }
    // One site under two usernames is one site.
    let sites: BTreeSet<&str> = sources
        .iter()
        .filter(|(source, _)| source.account != Account::NotThem)
        .map(|(source, _)| source.site_name.as_str())
        .collect();
    if any(Account::Theirs) || any(Account::Unchecked) {
        if sites.len() > 1 {
            return (Level::Strong, Reason::Agree);
        }
        if !any(Account::Theirs) {
            return (Level::Weak, Reason::Unchecked);
        }
        let about = sources
            .iter()
            .any(|(s, place)| s.account == Account::Theirs && *place == Some(Place::About));
        return if about {
            (Level::Strong, Reason::About)
        } else {
            (Level::Weak, Reason::Once)
        };
    }
    (Level::Weak, Reason::Unsure)
}

/// A fact on its way to its level: the value as first seen, and who says it.
struct Stated {
    value: String,
    site_ids: Vec<i64>,
}

impl Overlay<'_> {
    /// Every fact of the profile as built, and of the accounts left out of it,
    /// each once however it is spelled: by field, then in stored order.
    pub(crate) fn facts(
        &self,
        db: &SiftDb,
        stored: &ProfileSynthesis,
    ) -> Result<Vec<LevelFact>, AppError> {
        let profile = &stored.0;
        let checked = profile.get("mode").and_then(Json::as_str) == Some("anchored");
        let pages = self.pages(profile);
        let account = |page: &Page| match self.state_of(page).map(Standing::from) {
            Some(Standing::Confident) => Some(Account::Theirs),
            Some(Standing::Unsure) => Some(Account::Unsure),
            Some(Standing::Excluded) => Some(Account::NotThem),
            None => match page.automatic? {
                Standing::Confident if checked => Some(Account::Theirs),
                Standing::Confident => Some(Account::Unchecked),
                Standing::Unsure => Some(Account::Unsure),
                Standing::Excluded => Some(Account::NotThem),
            },
        };
        let mut accounts: HashMap<i64, Source> = pages
            .iter()
            .filter_map(|(site_id, page)| {
                Some((
                    *site_id,
                    Source {
                        site_id: *site_id,
                        site_name: page.site_name.clone(),
                        owner: page.owner.clone(),
                        account: account(page)?,
                    },
                ))
            })
            .collect();

        let mut stated: IndexMap<(String, String), Stated> = IndexMap::new();
        let mut state = |field: &str, value: &str, site_ids: &mut dyn Iterator<Item = i64>| {
            if value.trim().is_empty() {
                return;
            }
            let fact = stated
                .entry((field.to_owned(), fact_key(value)))
                .or_insert_with(|| Stated {
                    value: value.trim().to_owned(),
                    site_ids: Vec::new(),
                });
            for site_id in site_ids {
                if !fact.site_ids.contains(&site_id) {
                    fact.site_ids.push(site_id);
                }
            }
        };
        for part in ["strong_profile", "unsure_profile"] {
            let Some(Json::Object(map)) = profile.get(part) else {
                continue;
            };
            for (field, raw) in map {
                for value in items(raw).into_iter().filter_map(Json::as_str) {
                    state(field, value, &mut std::iter::empty());
                }
            }
        }
        for entry in profile
            .get("provenance")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
        {
            let ids = entry.get("source_site_ids").and_then(Json::as_array);
            state(
                text(entry, "field"),
                text(entry, "value"),
                &mut ids.into_iter().flatten().filter_map(Json::as_i64),
            );
        }
        for page in self.other_pages(db, &pages, true)? {
            for (field, values) in &page.facts {
                for value in values {
                    state(field, value, &mut std::iter::once(page.site_id));
                }
            }
            let account = match page.standing {
                Standing::Confident => Account::Theirs,
                Standing::Unsure => Account::Unsure,
                Standing::Excluded => Account::NotThem,
            };
            accounts.insert(
                page.site_id,
                Source {
                    site_id: page.site_id,
                    site_name: page.site_name,
                    owner: page.owner,
                    account,
                },
            );
        }
        stated.sort_by(|(a, _), _, (b, _), _| a.cmp(b));

        // The accounts that count; the ones that are not them only where
        // nobody else says it.
        let facts: Vec<(String, Stated, Vec<&Source>)> = stated
            .into_iter()
            .map(|((field, _), fact)| {
                let named: Vec<&Source> = fact
                    .site_ids
                    .iter()
                    .filter_map(|site_id| accounts.get(site_id))
                    .collect();
                let counted: Vec<&Source> = named
                    .iter()
                    .copied()
                    .filter(|source| source.account != Account::NotThem)
                    .collect();
                let sources = if counted.is_empty() { named } else { counted };
                (field, fact, sources)
            })
            .collect();
        let texts = page_texts(
            db,
            facts
                .iter()
                .flat_map(|(_, _, sources)| sources)
                .filter(|source| source.account != Account::NotThem)
                .copied(),
        )?;

        let removed = self.removed();
        let levels = self.levels();
        Ok(facts
            .into_iter()
            .map(|(field, fact, sources)| {
                let words: Vec<Option<Words>> = sources
                    .iter()
                    .map(|source| Some(find_words(texts.get(&source.site_id)?, &fact.value)))
                    .collect();
                let places: Vec<(&Source, Option<Place>)> = sources
                    .iter()
                    .zip(&words)
                    .map(|(source, words)| (*source, words.as_ref().map(|words| words.place)))
                    .collect();
                let (automatic, reason) = automatic(&places);
                let key = (field.as_str(), fact_key(&fact.value));
                let said = if removed.contains(&key) {
                    Some(Said::Wrong)
                } else {
                    levels.get(&key).map(|level| match level {
                        FactLevel::Strong => Said::Strong,
                        FactLevel::Weak => Said::Weak,
                    })
                };
                let level = match said {
                    Some(Said::Strong) => Level::Strong,
                    Some(Said::Weak) => Level::Weak,
                    Some(Said::Wrong) => Level::Hidden,
                    None => automatic,
                };
                let sources = sources
                    .iter()
                    .zip(words)
                    .map(|(source, words)| FactSource {
                        site_name: source.site_name.clone(),
                        username: self.is_person().then(|| source.owner.clone()),
                        words,
                    })
                    .collect();
                LevelFact {
                    value: fact.value,
                    level,
                    automatic,
                    reason,
                    said,
                    sources,
                    field,
                }
            })
            .collect())
    }
}

/// The text of each account's page, by site id. Without an entry: no page is
/// stored, or it can't be read.
fn page_texts<'a>(
    db: &SiftDb,
    sources: impl Iterator<Item = &'a Source>,
) -> Result<HashMap<i64, std::sync::Arc<str>>, AppError> {
    let mut wanted: Vec<&Source> = sources.collect();
    wanted.sort_by_key(|source| source.site_id);
    wanted.dedup_by_key(|source| source.site_id);
    let (mut ids, mut pages) = (Vec::new(), Vec::new());
    for source in wanted {
        let Some((html, site_url)) = db.get_page(source.site_id)? else {
            continue;
        };
        ids.push(source.site_id);
        pages.push(StoredPage {
            owner: source.owner.clone(),
            site_name: source.site_name.clone(),
            site_url,
            html,
        });
    }
    Ok(ids
        .into_iter()
        .zip(read_pages(&pages))
        .filter(|(_, text)| !text.is_empty())
        .collect())
}
