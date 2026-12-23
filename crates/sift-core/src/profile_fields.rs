//! Field-name canonicalisation and value normalisation for profile facts.
//!
//! A port of `canonical_field` and `normalize_value` from
//! `profile_synthesis.py`. They belong to Pass 2, which moves with `sift-ai`,
//! but `investigation_context` groups anchors by them, so they live here where
//! both can reach them. Any change must keep matching the Python copy until
//! that one is deleted: an anchor's grouping key feeds the synthesis input
//! hash, and a different key is a different hash.

use crate::pyunicode;
use crate::pyurl::{self, UrlError};

/// Alias -> canonical name. Every alias resolves into
/// [`CANONICAL_PROFILE_FIELDS`] so a fact filed under the name Pass 1 itself
/// suggested merges with the same fact from another site.
const FIELD_ALIASES: [(&str, &str); 31] = [
    ("name", "full_name"),
    ("real_name", "full_name"),
    ("display_name", "full_name"),
    ("fullname", "full_name"),
    ("alias", "aliases"),
    ("handle", "usernames"),
    ("username", "usernames"),
    ("other_username", "usernames"),
    ("other_usernames", "usernames"),
    ("mail", "email"),
    ("email_address", "email"),
    ("telephone", "phone"),
    ("phone_number", "phone"),
    ("website", "url"),
    ("personal_website", "url"),
    ("link", "url"),
    ("company", "organizations"),
    ("organization", "organizations"),
    ("organisation", "organizations"),
    ("employer", "organizations"),
    ("job", "roles"),
    ("occupation", "roles"),
    ("role", "roles"),
    ("city", "location"),
    ("country", "location"),
    ("locations", "location"),
    ("about", "bio"),
    ("description", "bio"),
    ("headline", "bio"),
    ("summary", "bio"),
    ("language", "languages"),
];

/// The naming vocabulary Pass 1 is offered, ordered by how often a profile
/// page states each one: a small model weights the head of a hint list.
pub const CANONICAL_PROFILE_FIELDS: [&str; 11] = [
    "full_name",
    "bio",
    "roles",
    "organizations",
    "location",
    "languages",
    "usernames",
    "aliases",
    "url",
    "email",
    "phone",
];

const CONTEXTUAL_FIELDS: [&str; 6] = [
    "organizations",
    "roles",
    "skills",
    "interests",
    "communities",
    "projects",
];

fn alias(name: &str) -> &str {
    FIELD_ALIASES
        .iter()
        .find(|(from, _)| *from == name)
        .map_or(name, |(_, to)| to)
}

/// `re.sub(r"[^a-z0-9]+", "_", text).strip("_")`.
fn snake(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for c in text.chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    out.trim_matches('_').to_owned()
}

/// The canonical name a (possibly dotted) field path files under.
///
/// The last segment decides, through the alias table -- except that a
/// generic leaf (`title`, `label`, `value`, or a name) under a contextual
/// ancestor such as `organizations` takes the ancestor's name, because
/// `organizations.name` is an organisation, not a person's name.
pub fn canonical_field(field_name: &str) -> String {
    let parts: Vec<String> = field_name
        .split('.')
        .map(|part| snake(&pyunicode::casefold(part)))
        .filter(|part| !part.is_empty())
        .collect();
    let Some(last) = parts.last() else {
        return "fact".into();
    };
    let field = alias(last);
    if matches!(field, "full_name" | "title" | "label" | "value") {
        for ancestor in parts[..parts.len() - 1].iter().rev() {
            let contextual = alias(ancestor);
            if CONTEXTUAL_FIELDS.contains(&contextual) {
                return contextual.to_owned();
            }
        }
    }
    field.to_owned()
}

/// The form two values are compared in, for `field_name`.
///
/// Errors only where Python's `urlsplit` raises `ValueError`, on a URL-like
/// value with a malformed netloc.
pub fn normalize_value(field_name: &str, value: &str) -> Result<String, UrlError> {
    let field = canonical_field(field_name);
    let value = pyunicode::collapse_whitespace(value);

    if field == "email" || field == "usernames" {
        return Ok(pyunicode::casefold(
            value.strip_prefix('@').unwrap_or(&value),
        ));
    }
    if field == "phone" {
        return Ok(value.chars().filter(|&c| pyunicode::is_digit(c)).collect());
    }
    let folded = pyunicode::casefold(&value);
    if field == "url"
        || field == "domain"
        || folded.starts_with("http://")
        || folded.starts_with("https://")
    {
        let candidate = if value.contains("://") {
            value.clone()
        } else {
            format!("https://{value}")
        };
        let parsed = pyurl::urlsplit(&candidate)?;
        let host = pyunicode::casefold(&parsed.hostname().unwrap_or_default());
        let host = host.strip_prefix("www.").unwrap_or(&host);
        if field == "domain" {
            return Ok(host.to_owned());
        }
        return Ok(pyurl::urlunsplit(
            "",
            host,
            parsed.path.trim_end_matches('/'),
            "",
            "",
        ));
    }
    Ok(folded)
}

/// `is_username_variant`: whether a value only repeats `username`, ignoring a
/// leading `@`, spaces and case. Such a value under a name or handle field is
/// the handle the page was found by, not a fact about its owner.
pub fn is_username_variant(value: &str, username: &str) -> bool {
    let norm = |text: &str| {
        pyunicode::casefold(
            &pyunicode::strip(text)
                .trim_start_matches('@')
                .replace(' ', ""),
        )
    };
    norm(value) == norm(username)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn norm(field: &str, value: &str) -> String {
        normalize_value(field, value).unwrap_or_else(|e| format!("error: {e}"))
    }

    #[test]
    fn canonical_field_resolves_aliases_and_context() {
        assert_eq!(canonical_field("Real Name"), "full_name");
        assert_eq!(canonical_field("role"), "roles");
        assert_eq!(canonical_field("company.name"), "organizations");
        assert_eq!(canonical_field("profile.title"), "title");
        assert_eq!(canonical_field("..."), "fact");
        assert_eq!(canonical_field("Éthique"), "thique");
    }

    #[test]
    fn values_normalise_per_field() {
        assert_eq!(norm("email", " @Avery@Example.COM "), "avery@example.com");
        assert_eq!(norm("phone", "+1 (555) 01²"), "155501²");
        assert_eq!(norm("website", "WWW.Example.com/a/"), "//example.com/a");
        assert_eq!(
            norm("domain", "https://www.Example.com:8080/x"),
            "example.com"
        );
        assert_eq!(norm("bio", "Straße  Ünd"), "strasse ünd");
        assert_eq!(norm("url", "http://[::1"), "error: Invalid IPv6 URL");
    }
}
