//! People: several stored usernames that belong to one human, with one
//! profile built across all of them.
//!
//! A person's record is its usernames' records put together, in the same
//! shape, so the window draws both with the same components; each account and
//! page then says which username it was found under.
//!
//! [`suggest_links`] ports `person_links.py`. It only ever suggests: a wrong
//! link mixes two people's facts into one profile, so linking is the user's
//! act, and only signals that NAME the other account count. A shared display
//! name, city or employer is not one: "Alex" in "Berlin" is thousands of
//! people.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::Serialize;
use sift_core::profile_fields::{canonical_field, is_username_variant, normalize_value};
use sift_store::corrections::{AccountState, fact_key};
use sift_store::db::SiftDb;
use sift_store::people::PeopleError;
use sift_store::pyfmt::optional_str;

use crate::cases::{ProfileState, profile_state};
use crate::corrections::{CorrectionsView, Overlay};
use crate::error::AppError;
use crate::levels::LevelFact;
use crate::library::{
    Facts, KnownRecord, SiteExtraction, UsernameRecord, extraction_models, get_extractions,
    parse_facts, read_record, sort_by_lowercase_name, stored_profile,
};

/// One line of the people list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PersonSummary {
    pub name: String,
    /// In the order they were linked.
    pub usernames: Vec<String>,
    pub sites_checked: i64,
    pub accounts_found: i64,
    pub last_scanned_at: Option<String>,
    pub profile: ProfileState,
    pub profile_updated_at: Option<String>,
    pub confident_facts: i64,
}

/// One username of a person, with its own totals.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkedUsername {
    pub username: String,
    pub sites_checked: i64,
    pub accounts_found: i64,
    pub last_scanned_at: Option<String>,
}

/// What `get_person` returns.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PersonView {
    pub name: String,
    pub usernames: Vec<LinkedUsername>,
    /// Every username's record put together. Its `username` is the person's
    /// name, its profile is the person's own.
    pub record: UsernameRecord,
    /// The usernames, or what is known about them, changed after the stored
    /// profile was built. It is still shown; a rebuild brings it up to date.
    pub profile_outdated: bool,
    /// As in [`crate::RecordView`].
    pub analysis_counts_known: bool,
    /// What was corrected on any of the usernames.
    pub corrections: CorrectionsView,
    /// As in [`crate::RecordView`], over all the usernames.
    pub facts: Vec<LevelFact>,
}

/// Every person, most recently scanned first.
pub fn list_people(db: &SiftDb) -> Result<Vec<PersonSummary>, AppError> {
    let corrections = db.get_all_corrections()?;
    db.list_people()?
        .into_iter()
        .map(|listing| {
            let (profile, confident_facts) = profile_state(
                db,
                listing.profile_summary.as_deref(),
                &Overlay::person(&listing.usernames, &corrections),
            )?;
            Ok(PersonSummary {
                name: listing.name,
                usernames: listing.usernames,
                sites_checked: listing.total_sites,
                accounts_found: listing.claimed_sites,
                last_scanned_at: optional_str(&listing.last_scanned_at),
                profile,
                profile_updated_at: listing.profile_updated_at,
                confident_facts,
            })
        })
        .collect()
}

fn linked_usernames(db: &SiftDb, name: &str) -> Result<Vec<String>, AppError> {
    Ok(db
        .get_person_usernames(name)?
        .ok_or_else(|| PeopleError::NoSuchPerson(name.to_owned()))?)
}

/// One person's combined record. `not_found` when there is no such person.
pub fn get_person(
    db: &SiftDb,
    name: &str,
    contract_hash: Option<&str>,
) -> Result<PersonView, AppError> {
    let names = linked_usernames(db, name)?;
    let cache = db.get_person_profile_cache(name)?;
    let (stored, profile_unreadable) = stored_profile(cache.as_ref());
    let made = db.get_all_corrections()?;
    let overlay = Overlay::person(&names, &made);
    let corrections = overlay.view(stored.as_ref());
    let facts = match &stored {
        Some(stored) => overlay.facts(db, stored)?,
        None => Vec::new(),
    };
    let profile = stored
        .map(|profile| overlay.apply(db, profile))
        .transpose()?;

    let mut combined = KnownRecord {
        username: name.to_owned(),
        last_scanned_at: None,
        sites_checked: 0,
        accounts_found: 0,
        accounts: Vec::new(),
        unresolved: Vec::new(),
        extraction_models: Vec::new(),
        pending_analysis: 0,
        usable_evidence: 0,
        profile_updated_at: cache.as_ref().and_then(|cache| cache.updated_at.clone()),
        profile,
        profile_unreadable,
    };
    let mut usernames = Vec::with_capacity(names.len());
    let mut models: BTreeMap<Option<String>, i64> = BTreeMap::new();
    for username in &names {
        let UsernameRecord::Known(record) = read_record(db, username, contract_hash, false)?.record
        else {
            // Linked, with nothing stored: listed with zeroes, so it can
            // still be removed.
            usernames.push(LinkedUsername {
                username: username.clone(),
                sites_checked: 0,
                accounts_found: 0,
                last_scanned_at: None,
            });
            continue;
        };
        let owner = Some(username.clone());
        combined.sites_checked += record.sites_checked;
        combined.accounts_found += record.accounts_found;
        combined.pending_analysis += record.pending_analysis;
        combined.usable_evidence += record.usable_evidence;
        combined.last_scanned_at = combined.last_scanned_at.max(record.last_scanned_at.clone());
        combined
            .accounts
            .extend(record.accounts.into_iter().map(|mut account| {
                account.username = owner.clone();
                account
            }));
        combined
            .unresolved
            .extend(record.unresolved.into_iter().map(|mut site| {
                site.username = owner.clone();
                site
            }));
        for entry in record.extraction_models {
            *models.entry(entry.model).or_default() += entry.count;
        }
        usernames.push(LinkedUsername {
            username: username.clone(),
            sites_checked: record.sites_checked,
            accounts_found: record.accounts_found,
            last_scanned_at: record.last_scanned_at,
        });
    }
    // Stable: one site's accounts stay in the order their usernames have.
    sort_by_lowercase_name(&mut combined.accounts, |account| &account.site_name);
    sort_by_lowercase_name(&mut combined.unresolved, |site| &site.site_name);
    combined.extraction_models = extraction_models(models.into_iter().collect());

    // A build that was running while a username was added stores a profile
    // that is current by its hash but not of these usernames.
    let built_from: Option<BTreeSet<&str>> = combined
        .profile
        .as_ref()
        .and_then(|profile| profile.0.get("usernames")?.as_array())
        .map(|names| names.iter().filter_map(|name| name.as_str()).collect());
    let profile_outdated = combined.profile.is_some()
        && (cache.is_none_or(|cache| cache.input_hash.is_none())
            || built_from.is_some_and(|built| built != names.iter().map(String::as_str).collect()));

    Ok(PersonView {
        name: name.to_owned(),
        usernames,
        record: UsernameRecord::Known(Box::new(combined)),
        profile_outdated,
        analysis_counts_known: contract_hash.is_some(),
        corrections,
        facts,
    })
}

/// Every found account of a person's usernames with what was read from it,
/// each marked with its username. By username in link order, then site.
pub fn get_person_extractions(
    db: &SiftDb,
    name: &str,
    contract_hash: Option<&str>,
) -> Result<Vec<SiteExtraction>, AppError> {
    let mut all = Vec::new();
    for username in linked_usernames(db, name)? {
        all.extend(
            get_extractions(db, &username, contract_hash)?
                .into_iter()
                .map(|mut site| {
                    site.username = Some(username.clone());
                    site
                }),
        );
    }
    Ok(all)
}

// ------------------------------------------------------------------ Writes

/// A new person, from none or more stored usernames, all or nothing. Answers
/// the name as stored (surrounding and repeated spaces are dropped).
pub fn create_person(db: &SiftDb, name: &str, usernames: &[String]) -> Result<String, AppError> {
    Ok(db.create_person(name, usernames)?)
}

/// Answers the new name as stored.
pub fn rename_person(db: &SiftDb, name: &str, new_name: &str) -> Result<String, AppError> {
    Ok(db.rename_person(name, new_name)?)
}

/// Removes the group and its combined profile. The usernames, their scans and
/// their own profiles stay; answers which usernames those are.
pub fn delete_person(db: &SiftDb, name: &str) -> Result<Vec<String>, AppError> {
    Ok(db.delete_person(name)?)
}

/// Adds stored usernames to a person, all or none.
pub fn link_usernames(db: &SiftDb, name: &str, usernames: &[String]) -> Result<(), AppError> {
    Ok(db.link_usernames(name, usernames)?)
}

/// Takes a username out of a person. Taking out one that is not there is not
/// an error: the outcome is what was asked for.
pub fn unlink_username(db: &SiftDb, name: &str, username: &str) -> Result<(), AppError> {
    db.unlink_username(name, username)?;
    Ok(())
}

// ------------------------------------------------------------- Suggestions

/// One piece of evidence that two usernames are one person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkReason {
    /// The username whose page says it, and the page.
    pub username: String,
    pub site_name: String,
    /// In words the user can check on that page.
    pub text: String,
}

/// Two usernames the stored pages connect, and the person each is in already.
/// Both set (and different): shown, so the connection is not hidden, but not
/// something to accept with one click.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkSuggestion {
    pub first: String,
    pub second: String,
    pub first_person: Option<String>,
    pub second_person: Option<String>,
    pub reasons: Vec<LinkReason>,
}

/// One found account: where it is, and what was read from it.
struct Evidence {
    site_name: String,
    site_url: Option<String>,
    facts: Facts,
}

/// The pages of one username.
type Accounts = BTreeMap<String, Vec<Evidence>>;

/// Pairs of stored usernames that may be one person, from what their pages
/// say about each other. Pairs already in one person are left out, and so is
/// what the user said is somebody else's page or a wrong fact.
pub fn suggest_links(db: &SiftDb) -> Result<Vec<LinkSuggestion>, AppError> {
    let corrections = db.get_all_corrections()?;
    let accounts: Accounts = db
        .get_all_site_extractions()?
        .into_iter()
        .map(|(username, records)| {
            let made = corrections.get(&username);
            let removed: BTreeSet<(&str, String)> = made
                .iter()
                .flat_map(|made| &made.removed)
                .map(|fact| (fact.field.as_str(), fact_key(&fact.value)))
                .collect();
            let pages = records
                .into_iter()
                .filter(|record| {
                    made.and_then(|made| made.state_of(&record.site_name))
                        != Some(AccountState::NotThem)
                })
                .map(|record| {
                    let mut facts = record
                        .ai_extraction
                        .as_deref()
                        .map(parse_facts)
                        .unwrap_or_default();
                    for (field, values) in &mut facts {
                        values.retain(|v| !removed.contains(&(field.as_str(), fact_key(v))));
                    }
                    Evidence {
                        site_name: record.site_name,
                        site_url: record.site_url,
                        facts,
                    }
                })
                .collect();
            (username, pages)
        })
        .collect();
    let person_of: HashMap<String, String> = db.get_person_map()?.into_iter().collect();
    Ok(find_links(&accounts, &person_of))
}

/// `global_synthesis.link_targets`: every address a page's facts point at,
/// normalised for comparison. One that is not a valid address is no target.
fn link_targets(facts: &Facts) -> BTreeSet<String> {
    let mut targets = BTreeSet::new();
    for (field, values) in facts {
        let links = matches!(
            canonical_field(field).as_str(),
            "url" | "domain" | "links" | "websites" | "social_links"
        );
        for value in values {
            let text = value.trim();
            let has_scheme = text.contains("://");
            let looks_like_url =
                has_scheme || (text.contains('.') && text.contains('/') && !text.contains(' '));
            if looks_like_url
                && (links || has_scheme)
                && let Ok(target) = normalize_value("url", text)
            {
                targets.insert(target);
            }
        }
    }
    targets
}

fn find_links(accounts: &Accounts, person_of: &HashMap<String, String>) -> Vec<LinkSuggestion> {
    let mut found: BTreeMap<(&str, &str), Vec<LinkReason>> = BTreeMap::new();
    let mut add = |username: &str, other: &str, site_name: &str, text: String| {
        let owned = |name: &str| accounts.get_key_value(name).map(|(key, _)| key.as_str());
        let (Some(a), Some(b)) = (owned(username), owned(other)) else {
            return;
        };
        let reasons = found
            .entry(if a < b { (a, b) } else { (b, a) })
            .or_default();
        let reason = LinkReason {
            username: username.to_owned(),
            site_name: site_name.to_owned(),
            text,
        };
        if !reasons.contains(&reason) {
            reasons.push(reason);
        }
    };

    // Matched on the normalised address, SHOWN as stored: the normalised one
    // drops the scheme and reads like a typo.
    let mut url_owner: HashMap<String, (&str, &str)> = HashMap::new();
    for (username, pages) in accounts {
        for url in pages.iter().filter_map(|page| page.site_url.as_deref()) {
            if !url.is_empty()
                && let Ok(key) = normalize_value("url", url)
            {
                url_owner.entry(key).or_insert((username, url));
            }
        }
    }

    let mut emails: BTreeMap<String, Vec<(&str, &str)>> = BTreeMap::new();
    for (username, pages) in accounts {
        for page in pages {
            let site = page.site_name.as_str();
            for (field, values) in &page.facts {
                let field = canonical_field(field);
                for value in values.iter().map(|v| v.trim()).filter(|v| !v.is_empty()) {
                    match field.as_str() {
                        "usernames" | "aliases" => {
                            for other in accounts.keys() {
                                if other != username && is_username_variant(value, other) {
                                    add(
                                        username,
                                        other,
                                        site,
                                        format!(
                                            "The {site} page of {username} lists {value} as \
                                             another username"
                                        ),
                                    );
                                }
                            }
                        }
                        "email" => {
                            if let Ok(address) = normalize_value("email", value) {
                                emails.entry(address).or_default().push((username, site));
                            }
                        }
                        _ => {}
                    }
                }
            }
            for target in link_targets(&page.facts) {
                if let Some((other, shown)) = url_owner.get(&target)
                    && other != username
                {
                    add(
                        username,
                        other,
                        site,
                        format!(
                            "The {site} page of {username} links to {shown}, found for {other}"
                        ),
                    );
                }
            }
        }
    }

    for (address, seen) in &emails {
        // The first page that shows it, for each username.
        let mut owners: BTreeMap<&str, &str> = BTreeMap::new();
        for (username, site) in seen {
            owners.entry(username).or_insert(site);
        }
        let owners: Vec<_> = owners.into_iter().collect();
        for (index, (a, site_a)) in owners.iter().enumerate() {
            for (b, site_b) in &owners[index + 1..] {
                add(
                    a,
                    b,
                    site_a,
                    format!("{site_a} ({a}) and {site_b} ({b}) both show {address}"),
                );
            }
        }
    }

    found
        .into_iter()
        .filter_map(|((first, second), reasons)| {
            let first_person = person_of.get(first).cloned();
            let second_person = person_of.get(second).cloned();
            if first_person.is_some() && first_person == second_person {
                return None;
            }
            Some(LinkSuggestion {
                first: first.to_owned(),
                second: second.to_owned(),
                first_person,
                second_person,
                reasons,
            })
        })
        .collect()
}
