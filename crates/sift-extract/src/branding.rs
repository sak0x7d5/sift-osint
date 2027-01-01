//! `strip_site_branding` and the site identity it reads, from
//! `content_extraction.py`. See the Python module for why titles are
//! stripped at all; this file only has to agree with it.

use std::sync::LazyLock;

use regex::Regex;
use sift_core::pyurl;

use crate::Error;
use crate::py;

const UNBRANDED_HOST_LABELS: &[&str] = &[
    "www", "com", "net", "org", "io", "co", "app", "social", "me", "gg",
];

const TITLE_FURNITURE_WORDS: &[&str] = &[
    "a",
    "and",
    "app",
    "community",
    "for",
    "from",
    "home",
    "official",
    "on",
    "page",
    "photos",
    "profile",
    "profiles",
    "s",
    "see",
    "site",
    "the",
    "videos",
    "website",
];

/// `\s*(?:::|[|–—·•])\s*|:\s+|\s+-\s+`, with Python's `\s`.
pub(crate) static TITLE_SEPARATOR: LazyLock<Regex> = LazyLock::new(|| {
    let s = py::re_space();
    Regex::new(&format!(
        r"{s}*(?:::|[|\x{{2013}}\x{{2014}}\x{{b7}}\x{{2022}}]){s}*|:{s}+|{s}+-{s}+"
    ))
    .unwrap_or_else(|_| unreachable!("fixed pattern"))
});

/// `"".join(c for c in value.casefold() if c.isalnum())`.
pub(crate) fn identity_token(value: &str) -> String {
    py::casefold(value)
        .chars()
        .filter(|&c| py::is_alnum(c))
        .collect()
}

/// `urlsplit(url).hostname`, raising what Python raises.
pub(crate) fn hostname(url: &str) -> Result<Option<String>, Error> {
    let split = pyurl::urlsplit(url).map_err(|error| Error::Value(error.0))?;
    Ok(split.hostname())
}

/// `re.split(r"\W+", text)`.
fn split_non_word(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !py::is_word(c))
}

/// The parts of the site's host that name it: `["steamcommunity"]`.
pub(crate) fn host_labels(site_url: Option<&str>) -> Result<Vec<String>, Error> {
    let host = hostname(site_url.unwrap_or(""))?.unwrap_or_default();
    Ok(host
        .split('.')
        .filter(|label| {
            !label.is_empty() && !UNBRANDED_HOST_LABELS.contains(&py::casefold(label).as_str())
        })
        .map(str::to_owned)
        .collect())
}

/// Every spelling of the site's own name, as joined identity tokens.
fn brand_tokens(site_name: &str, site_url: Option<&str>) -> Result<Vec<String>, Error> {
    let mut tokens = vec![identity_token(site_name)];
    tokens.extend(split_non_word(site_name).map(identity_token));
    let labels = host_labels(site_url)?;
    tokens.extend(labels.iter().map(|label| identity_token(label)));
    tokens.push(identity_token(&labels.concat()));
    tokens.retain(|token| !token.is_empty());
    tokens.sort();
    tokens.dedup();
    Ok(tokens)
}

fn ascii_words(segment: &str) -> Vec<&str> {
    segment
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect()
}

fn is_branding_segment(segment: &str, brand: &[String]) -> bool {
    let words = ascii_words(segment);
    if words.is_empty() {
        return false;
    }
    let contains = |token: String| brand.binary_search(&token).is_ok();
    if contains(identity_token(&words.concat())) {
        return true;
    }
    let remaining: Vec<&str> = words
        .iter()
        .copied()
        .filter(|word| !TITLE_FURNITURE_WORDS.contains(&py::casefold(word).as_str()))
        .collect();
    if remaining.is_empty() || remaining.len() == words.len() {
        return false;
    }
    contains(identity_token(&remaining.concat()))
}

/// `strip_site_branding(title, site_name=..., site_url=...)`.
pub fn strip_site_branding(
    title: &str,
    site_name: &str,
    site_url: Option<&str>,
) -> Result<String, Error> {
    let brand = brand_tokens(site_name, site_url)?;
    let stripped = py::strip(title);
    if brand.is_empty() {
        return Ok(stripped.to_owned());
    }
    let segments: Vec<&str> = TITLE_SEPARATOR
        .split(stripped)
        .filter(|segment| !segment.is_empty() && !py::strip(segment).is_empty())
        .collect();
    if segments.len() < 2 {
        return Ok(stripped.to_owned());
    }
    let mut kept: &[&str] = &segments;
    while kept.len() > 1 && is_branding_segment(kept[0], &brand) {
        kept = &kept[1..];
    }
    while kept.len() > 1 && is_branding_segment(kept[kept.len() - 1], &brand) {
        kept = &kept[..kept.len() - 1];
    }
    if kept.len() == segments.len() {
        return Ok(stripped.to_owned());
    }
    Ok(kept
        .iter()
        .map(|segment| py::strip(segment))
        .collect::<Vec<_>>()
        .join(" - "))
}

/// `_SiteIdentity`: what the scanner already knows about the site.
#[derive(Debug, Clone, Default)]
pub struct SiteIdentity {
    pub name: String,
    pub url: Option<String>,
}

impl SiteIdentity {
    /// `without_branding(value)` for a string value.
    pub(crate) fn without_branding(&self, value: &str) -> Result<String, Error> {
        if py::strip(value).is_empty() {
            return Ok(value.to_owned());
        }
        strip_site_branding(value, &self.name, self.url.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_the_cases_the_python_tests_pin() {
        let cases = [
            (
                "Steam Community :: Erik",
                "Steam",
                "https://steamcommunity.com/id/x/",
                "Erik",
            ),
            (
                "GitHub - 7ghost",
                "GitHub",
                "https://github.com/7ghost",
                "7ghost",
            ),
            (
                "dev.to: 7ghost's profile",
                "DEV",
                "https://dev.to/7ghost",
                "7ghost's profile",
            ),
            (
                "Erik - Interest Group",
                "Pinterest",
                "https://pinterest.com/erik",
                "Erik - Interest Group",
            ),
            (
                "Profile - Home",
                "Steam",
                "https://steamcommunity.com/",
                "Profile - Home",
            ),
        ];
        for (title, name, url, expected) in cases {
            assert_eq!(
                strip_site_branding(title, name, Some(url)).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn colons_inside_values_are_not_separators() {
        assert_eq!(
            strip_site_branding("Live at 19:00 - Pinbase", "Pinbase", None).unwrap(),
            "Live at 19:00"
        );
    }
}
