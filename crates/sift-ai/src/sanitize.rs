//! Pass 1's deterministic semantic sanitation (`sanitize_pass_one_extraction`
//! and its helpers in `ai_engine.py`), and the per-username key registry.
//!
//! Shape rules, not value denylists, wherever the Python does it that way --
//! see the Python docstrings for why each rule exists. The regexes are the
//! Python patterns on the `regex` crate; they agree on every input these
//! rules see except that `\s` there is Unicode White_Space rather than
//! CPython's `isspace` (which adds U+001C..U+001F).

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use indexmap::IndexSet;
use regex::Regex;
use sift_core::pass_one_runtime::KeyRegistry;
use sift_core::profile_fields::CANONICAL_PROFILE_FIELDS;
use sift_core::{pyunicode, pyurl};

use crate::pystr::{char_len, collapse, has_alpha, identity_token, strip, strip_chars, word_count};
use crate::validate::{Extraction, is_safe_extraction_key};

const EXCLUDED_KEYS: &[&str] = &[
    "account_activity",
    "account_age",
    "account_type",
    "ar",
    "ar_counts",
    "avatar",
    "avatar_url",
    "average_wpm",
    "avg_wpm",
    "badstanding",
    "best_race_wpm",
    "car",
    "cover",
    "cover_url",
    "current_course_id",
    "experience_level",
    "followers",
    "following",
    "from_language",
    "friends_invited",
    "games_played",
    "games_won",
    "gamesplayed",
    "gameswon",
    "game_time",
    "gametime",
    "join_date",
    "joined_date",
    "karma",
    "karma_level",
    "last_active",
    "last_login",
    "last_visit",
    "learning_language",
    "level",
    "member_since",
    "online_status",
    "points",
    "profile_url",
    "profile_views",
    "rank",
    "ranking",
    "registration_date",
    "referrals",
    "reputation",
    "reputation_title",
    "score",
    "skill_level",
    "state",
    "statistics",
    "status",
    "streak",
    "supporter",
    "supporter_tier",
    "top_wpm",
    "total_credits",
    "total_followers",
    "total_following",
    "total_posts",
    "total_races",
    "total_threads",
    "total_visits",
    "total_vouches",
    "total_xp",
    "trustscan",
    "views",
    "visitors",
    "web_url",
    "wpm_percentage",
];

const TELEMETRY_KEY_PARTS: &[&str] = &[
    "badges",
    "comments",
    "credits",
    "favorites",
    "followers",
    "following",
    "games",
    "karma",
    "likes",
    "points",
    "posts",
    "plurks",
    "rank",
    "ranking",
    "replies",
    "responses",
    "referrals",
    "score",
    "streak",
    "submissions",
    "threads",
    "trustscan",
    "views",
    "visits",
    "visitors",
    "vouches",
    "xp",
];

/// Names for WHERE a fact was read, barred from the hint list only.
const GENERIC_CONTAINER_KEYS: &[&str] = &[
    "about",
    "content",
    "data",
    "description",
    "details",
    "fact",
    "facts",
    "info",
    "information",
    "metadata",
    "misc",
    "notes",
    "other",
    "profile",
    "summary",
    "text",
    "title",
];

const PLACEHOLDER_VALUES: &[&str] = &[
    "",
    "-",
    "--",
    "?",
    "hidden",
    "false",
    "n/a",
    "na",
    "nil",
    "no",
    "no data",
    "no information",
    "none",
    "not available",
    "not found",
    "not specified",
    "null",
    "private",
    "true",
    "unavailable",
    "unknown",
    "yes",
];

const GENERIC_ROLE_VALUES: &[&str] = &[
    "kaskuser",
    "member",
    "members",
    "raw racing recruit",
    "rookie level cybersecurity professional",
    "unranked",
    "user",
    "users",
    "film reviews and lists",
];

const GENERIC_UI_VALUES: &[&str] = &["awards", "current level", "groups", "items", "online time"];

/// Keys that name a PERSON, where a value's shape is checkable.
const NAME_LIKE_KEYS: &[&str] = &[
    "display_name",
    "full_name",
    "name",
    "owner_name",
    "profile_name",
    "real_name",
    "screen_name",
];

const MAX_NAME_WORDS: usize = 6;

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("valid regex")
}

static PROFILE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?im)^-\s*(?:title|open graph title|twitter title):\s*(?P<name>[^(\r\n]{1,100})\s*\(@?(?P<handle>[^)\r\n]+)\)",
    )
});
static ZERO_VALUE: LazyLock<Regex> = LazyLock::new(|| regex(r"^(?:[+-]?0+(?:\.0+)?%?)$"));
static ACCOUNT_METRIC_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    regex(concat!(
        r"(?i)^(?:",
        r"[\d,.]+\s*(?:",
        r"awards?|badges?|comments?|credits?|favorites?|followers?|following|",
        r"games?|karma|likes?|points?|posts?|replies|scores?|streaks?|",
        r"submissions?|threads?|views?|visits?|visitors?|vouches?|xp",
        r")",
        r"|(?:global\s+)?rank(?:ed)?\s*[:#-]?\s*[\d,.]+",
        r"|top\s+[\d,.]+%",
        r"|(?:last\s+)?active\s+.+",
        r"|online\s+(?:for\s+)?(?:time\s*)?.+",
        r"|(?:\d+\s+hours?(?:,\s*)?)+",
        r"(?:\d+\s+minutes?(?:,\s*)?)?",
        r"(?:\d+\s+seconds?)?",
        r"|(?:joined|registered|member\s+since|last\s+(?:login|visit))\s+.+",
        r"|no\s+(?:awards?|badges?|certifications?|followers?|following|posts?|",
        r"presentations?|threads?|vouches?)",
        r")$",
    ))
});
static BARE_DOMAIN: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"^(?i:(?:www\.)?[a-z0-9](?:[a-z0-9.-]*[a-z0-9])?\.[a-z]{2,}(?:/[^\s]*)?)$")
});
static ALNUM_WORD: LazyLock<Regex> = LazyLock::new(|| regex(r"[A-Za-z0-9]+"));
static TITLE_JOINED_NAME: LazyLock<Regex> = LazyLock::new(|| regex(r"::|[|•·]|\s[-–—]\s"));
static TWO_LETTERS: LazyLock<Regex> = LazyLock::new(|| regex(r"^[A-Za-z]{2}$"));

/// Why sanitation could not finish: Python raises `ValueError` from
/// `urlsplit` or the branding stripper on the same input.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct SanitizeError(pub String);

fn is_excluded_key(key: &str) -> bool {
    EXCLUDED_KEYS.contains(&key)
        || key.starts_with("total_")
        || key.ends_with("_count")
        || key.ends_with("_counts")
        || key
            .split('_')
            .any(|part| TELEMETRY_KEY_PARTS.contains(&part))
}

fn is_current_site_url(value: &str, site_name: &str) -> Result<bool, SanitizeError> {
    let mut candidate = strip(value).to_owned();
    if !candidate.contains("://") {
        if !BARE_DOMAIN.is_match(&candidate) {
            return Ok(false);
        }
        candidate = format!("https://{candidate}");
    }
    let parsed = pyurl::urlsplit(&candidate).map_err(|e| SanitizeError(e.0))?;
    let scheme = pyunicode::casefold(&parsed.scheme);
    if (scheme != "http" && scheme != "https") || parsed.netloc.is_empty() {
        return Ok(false);
    }
    let hostname = identity_token(&parsed.hostname().unwrap_or_default());
    let site_token = identity_token(site_name);
    if !site_token.is_empty() && hostname.contains(&site_token) {
        return Ok(true);
    }
    Ok(ALNUM_WORD
        .find_iter(site_name)
        .map(|word| identity_token(word.as_str()))
        .filter(|token| char_len(token) >= 4)
        .any(|word| hostname.contains(&word)))
}

/// `(metadata, name)`: the metadata block when it names the searched owner,
/// and that owner's display name when it is a usable one.
fn profile_metadata_context(
    site_content: &str,
    searched_username: &str,
) -> (Option<String>, Option<String>) {
    let metadata = site_content
        .split_once("## Main content")
        .map_or(site_content, |(head, _)| head);
    let searched_token = identity_token(searched_username);
    for captures in PROFILE_TITLE.captures_iter(metadata) {
        if identity_token(&captures["handle"]) != searched_token {
            continue;
        }
        let candidate = strip_chars(&collapse(&captures["name"]), " -–—|•").to_owned();
        let candidate_token = identity_token(&candidate);
        if candidate_token.is_empty()
            || candidate_token == searched_token
            || candidate_token == "profile"
            || pyunicode::casefold(&candidate).starts_with("profile of ")
            || !has_alpha(&candidate)
            || char_len(&candidate) > 100
            || word_count(&candidate) > 8
        {
            return (Some(metadata.to_owned()), None);
        }
        return (Some(metadata.to_owned()), Some(candidate));
    }
    (None, None)
}

fn is_site_branded_name(value: &str, site_name: &str) -> bool {
    let site_token = identity_token(site_name);
    char_len(&site_token) >= 5 && identity_token(value).contains(&site_token)
}

fn is_implausible_name_value(value: &str, site_name: &str) -> bool {
    if TITLE_JOINED_NAME.is_match(value) {
        return true;
    }
    if value.contains("://") || (value.matches('.').count() >= 2 && !value.contains(' ')) {
        return true;
    }
    if word_count(value) > MAX_NAME_WORDS {
        return true;
    }
    is_site_branded_name(value, site_name)
}

/// `repair_name_value`: strip the site's branding off a name, or reject it.
pub fn repair_name_value(value: &str, site_name: &str) -> Result<Option<String>, SanitizeError> {
    let repaired = sift_extract::strip_site_branding(value, site_name, None)
        .map_err(|error| SanitizeError(format!("{error:?}")))?;
    Ok(
        (!repaired.is_empty() && !is_implausible_name_value(&repaired, site_name))
            .then_some(repaired),
    )
}

fn is_excluded_value(
    key: &str,
    value: &str,
    searched_username: &str,
    site_name: &str,
    owner_metadata: Option<&str>,
) -> Result<bool, SanitizeError> {
    let collapsed = strip(&collapse(value)).to_owned();
    let folded = pyunicode::casefold(&collapsed);
    if PLACEHOLDER_VALUES.contains(&folded.as_str())
        || ZERO_VALUE.is_match(&folded)
        || ACCOUNT_METRIC_VALUE.is_match(&collapsed)
        || identity_token(&collapsed) == identity_token(searched_username)
        || folded.starts_with("this user has no ")
    {
        return Ok(true);
    }
    if folded.starts_with("no ")
        && (folded.ends_with(" yet")
            || folded.ends_with(" at this time")
            || folded.ends_with(" available"))
    {
        return Ok(true);
    }
    if matches!(key, "role" | "roles" | "title") && GENERIC_ROLE_VALUES.contains(&folded.as_str()) {
        return Ok(true);
    }
    if matches!(key, "groups" | "status" | "trustscan")
        && GENERIC_UI_VALUES.contains(&folded.as_str())
    {
        return Ok(true);
    }
    let without_com = collapsed.strip_suffix(".com").unwrap_or(&collapsed);
    if identity_token(without_com) == identity_token(site_name) {
        return Ok(true);
    }
    if is_current_site_url(&collapsed, site_name)? {
        return Ok(true);
    }
    if let Some(metadata) = owner_metadata {
        let token = identity_token(&collapsed);
        if char_len(&token) >= 4 && !identity_token(metadata).contains(&token) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `sanitize_pass_one_extraction`.
pub fn sanitize_pass_one_extraction(
    extraction: &Extraction,
    searched_username: &str,
    site_name: &str,
    site_content: &str,
) -> Result<Extraction, SanitizeError> {
    let (owner_metadata, metadata_name) = profile_metadata_context(site_content, searched_username);
    let mut sanitized = Extraction::new();
    for (key, values) in extraction {
        if is_excluded_key(key) {
            continue;
        }
        let mut retained = Vec::new();
        for value in values {
            let value = if NAME_LIKE_KEYS.contains(&key.as_str()) {
                match repair_name_value(value, site_name)? {
                    Some(repaired) => repaired,
                    None => continue,
                }
            } else {
                value.clone()
            };
            if !is_excluded_value(
                key,
                &value,
                searched_username,
                site_name,
                owner_metadata.as_deref(),
            )? {
                retained.push(value);
            }
        }
        if !retained.is_empty() {
            sanitized.insert(key.clone(), retained);
        }
    }

    if let Some(name) = metadata_name
        && !["display_name", "full_name", "name", "real_name"]
            .iter()
            .any(|key| sanitized.contains_key(*key))
    {
        sanitized.insert("full_name".into(), vec![name]);
    }

    let location = sanitized.get("location").cloned().unwrap_or_default();
    let language = sanitized.get("language").cloned().unwrap_or_default();
    if !location.is_empty()
        && location == language
        && location.iter().all(|value| TWO_LETTERS.is_match(value))
    {
        sanitized.shift_remove("location");
        sanitized.shift_remove("language");
    }
    Ok(sanitized)
}

/// `PassOneKeyRegistry`: the canonical vocabulary for every site, plus the
/// keys this run's sites have added, isolated per searched username.
#[derive(Debug, Default, Clone)]
pub struct PassOneKeyRegistry {
    keys_by_username: HashMap<String, IndexSet<String>>,
}

impl PassOneKeyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// `add`: learn the extraction's keys, except generic containers and the
    /// canonical names (which are always on offer anyway).
    pub fn add<'a>(&mut self, username: &str, keys: impl IntoIterator<Item = &'a String>) {
        let registry = self
            .keys_by_username
            .entry(username.to_owned())
            .or_default();
        for key in keys {
            if !is_safe_extraction_key(key)
                || GENERIC_CONTAINER_KEYS.contains(&key.as_str())
                || CANONICAL_PROFILE_FIELDS.contains(&key.as_str())
            {
                continue;
            }
            registry.insert(key.clone());
        }
    }

    /// `names`: canonical vocabulary first, then what this run learned.
    pub fn names(&self, username: &str) -> Vec<String> {
        let mut names: Vec<String> = CANONICAL_PROFILE_FIELDS
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        if let Some(learned) = self.keys_by_username.get(username) {
            names.extend(learned.iter().cloned());
        }
        names
    }
}

impl KeyRegistry for PassOneKeyRegistry {
    fn seed(&mut self, username: &str, extractions: &[sift_core::pass_one_runtime::Extraction]) {
        self.keys_by_username
            .insert(username.to_owned(), IndexSet::new());
        for extraction in extractions {
            self.add(username, extraction.keys());
        }
    }
}

/// Usernames whose registry has been seeded this run.
pub(crate) type Hydrated = HashSet<String>;

#[cfg(test)]
mod tests {
    use super::*;

    fn ex(pairs: &[(&str, &[&str])]) -> Extraction {
        pairs
            .iter()
            .map(|(k, vs)| {
                (
                    (*k).to_owned(),
                    vs.iter().map(|v| (*v).to_owned()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn drops_telemetry_keys_placeholders_and_the_username() {
        let input = ex(&[
            ("followers_count", &["12"]),
            ("post_views", &["3"]),
            ("bio", &["Unknown", "golden_user", "Chess player"]),
            ("location", &["0"]),
        ]);
        let out = sanitize_pass_one_extraction(&input, "golden_user", "ExampleSite", "").unwrap();
        assert_eq!(out, ex(&[("bio", &["Chess player"])]));
    }

    #[test]
    fn repairs_a_branded_name_and_rejects_a_title() {
        let input = ex(&[("full_name", &["Steam Community :: Erik", "Erik - Steam"])]);
        let out = sanitize_pass_one_extraction(&input, "erik99", "Steam Community", "").unwrap();
        // Python gives ['Erik', 'Erik'] too: sanitation does not deduplicate.
        assert_eq!(out, ex(&[("full_name", &["Erik", "Erik"])]));
    }

    #[test]
    fn metadata_name_fills_full_name_and_filters_feed_values() {
        let content = "- Title: Ada Example (@golden_user)\n## Main content\nposts about Zurich";
        let input = ex(&[("location", &["Zurich"]), ("bio", &["Example"])]);
        let out = sanitize_pass_one_extraction(&input, "golden_user", "Alpha", content).unwrap();
        assert_eq!(
            out,
            ex(&[("bio", &["Example"]), ("full_name", &["Ada Example"])])
        );
    }

    #[test]
    fn current_site_url_and_site_name_values_are_dropped() {
        let input = ex(&[(
            "url",
            &["https://www.github.com/x", "github.com", "https://ada.dev"],
        )]);
        let out = sanitize_pass_one_extraction(&input, "x", "GitHub", "").unwrap();
        assert_eq!(out, ex(&[("url", &["https://ada.dev"])]));
    }

    #[test]
    fn identical_two_letter_location_and_language_are_dropped() {
        let input = ex(&[
            ("location", &["en"]),
            ("language", &["en"]),
            ("bio", &["b b"]),
        ]);
        let out = sanitize_pass_one_extraction(&input, "x", "Site", "").unwrap();
        assert_eq!(out, ex(&[("bio", &["b b"])]));
    }

    #[test]
    fn registry_offers_canonical_first_and_skips_containers() {
        let mut registry = PassOneKeyRegistry::new();
        let keys = [
            "description".to_owned(),
            "skills".to_owned(),
            "bio".to_owned(),
        ];
        registry.add("u", keys.iter());
        let names = registry.names("u");
        assert_eq!(
            &names[..CANONICAL_PROFILE_FIELDS.len()],
            &CANONICAL_PROFILE_FIELDS.map(String::from)[..]
        );
        assert_eq!(&names[CANONICAL_PROFILE_FIELDS.len()..], ["skills"]);
        assert_eq!(
            registry.names("other").len(),
            CANONICAL_PROFILE_FIELDS.len()
        );
    }
}
