//! Where a stored page says a fact, word for word.
//!
//! A page is read the way Pass 1 reads it (`sift-extract`), so what is quoted
//! is what the model saw. Reading takes tens of milliseconds a page, so pages
//! are read side by side and the last few hundred are kept.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

/// Which part of a page says a fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// What the page says about itself: its title, description or a field of
    /// the profile's own record.
    About,
    /// Anywhere else on the page.
    Text,
    /// Not in these words: the model put it another way, or the page changed.
    Reworded,
}

/// A page's own words for a fact, with a little of what surrounds them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Words {
    pub place: Place,
    /// The page's name for that part ("Description"), when it has one.
    pub label: Option<String>,
    pub before: String,
    /// Empty when the page doesn't say it in these words.
    pub said: String,
    pub after: String,
}

impl Words {
    const fn reworded() -> Self {
        Self {
            place: Place::Reworded,
            label: None,
            before: String::new(),
            said: String::new(),
            after: String::new(),
        }
    }
}

/// How much of a line is quoted on each side of the words.
const AROUND: usize = 70;
/// Shorter values must stand alone: "US" is not in "focus".
const SHORT: usize = 5;
/// The least a line of a longer text must hold to stand for all of it.
const TELLING: usize = 12;

// ------------------------------------------------------------------ Search

/// `text` in small letters with every run of spaces as one, and for each
/// character where it came from.
fn folded(text: &str) -> (Vec<char>, Vec<usize>) {
    let (mut chars, mut from) = (Vec::with_capacity(text.len()), Vec::new());
    for (at, c) in text.char_indices() {
        if c.is_whitespace() {
            if chars.last() != Some(&' ') {
                chars.push(' ');
                from.push(at);
            }
        } else {
            for lower in c.to_lowercase() {
                chars.push(lower);
                from.push(at);
            }
        }
    }
    (chars, from)
}

struct Page<'a> {
    text: &'a str,
    chars: Vec<char>,
    from: Vec<usize>,
}

impl<'a> Page<'a> {
    fn new(text: &'a str) -> Self {
        let (chars, from) = folded(text);
        Self { text, chars, from }
    }

    /// Every place that holds `value`, as byte ranges of the text.
    fn matches(&self, value: &str) -> Vec<(usize, usize)> {
        let (wanted, _) = folded(value.trim());
        let (Some(first), length) = (wanted.first(), wanted.len()) else {
            return Vec::new();
        };
        let alone = |at: usize| {
            let letter = |i: usize| self.chars.get(i).is_some_and(|c| c.is_alphanumeric());
            length > SHORT || !((at > 0 && letter(at - 1)) || letter(at + length))
        };
        (0..(self.chars.len() + 1).saturating_sub(length))
            .filter(|&at| {
                self.chars[at] == *first && self.chars[at..at + length] == wanted[..] && alone(at)
            })
            .map(|at| {
                let last = self.from[at + length - 1];
                let end = self.text[last..].chars().next().map_or(0, char::len_utf8);
                (self.from[at], last + end)
            })
            .collect()
    }

    fn quote(&self, start: usize, end: usize) -> Words {
        let heading = self.text[..start].rfind("\n## ").map_or_else(
            || self.text.strip_prefix("## "),
            |at| Some(&self.text[at + 4..]),
        );
        let place = match heading.and_then(|heading| heading.lines().next()) {
            Some("Page metadata" | "Profile record") => Place::About,
            _ => Place::Text,
        };
        let line_start = self.text[..start].rfind('\n').map_or(0, |at| at + 1);
        let mut before = self.text[line_start..start].trim_start();
        let mut label = None;
        if place == Place::About {
            // "- Title: ...", or a longer text on lines of its own below it.
            let named = |line: &'a str| line.strip_prefix("- ")?.split_once(':');
            if let Some((name, rest)) = named(before) {
                (label, before) = (Some(name), rest.trim_start());
            } else {
                before = before.trim_start_matches("- ");
                label = self.text[..line_start]
                    .lines()
                    .rev()
                    .find_map(named)
                    .map(|(name, _)| name);
            }
        }
        let after = self.text[end..].lines().next().unwrap_or_default();
        Words {
            place,
            label: label.map(str::to_owned),
            before: last_part(before),
            said: self.text[start..end].to_owned(),
            after: first_part(after.trim_end()),
        }
    }
}

fn first_part(text: &str) -> String {
    match text.char_indices().nth(AROUND) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_owned(),
    }
}

fn last_part(text: &str) -> String {
    match text.char_indices().rev().nth(AROUND) {
        Some((at, c)) => format!("…{}", text[at + c.len_utf8()..].trim_start()),
        None => text.to_owned(),
    }
}

/// An address as pages tend to write it: no scheme, no `www.`, no last slash.
fn bare_address(value: &str) -> Option<&str> {
    let bare = value
        .strip_prefix("https://")
        .or_else(|| value.strip_prefix("http://"))?;
    Some(
        bare.strip_prefix("www.")
            .unwrap_or(bare)
            .trim_end_matches('/'),
    )
}

/// Where a page's text says `value`: in what it says about itself if it does
/// there, else the first place.
pub(crate) fn find_words(text: &str, value: &str) -> Words {
    let page = Page::new(text);
    let value = value.trim();
    let mut found = page.matches(value);
    if found.is_empty()
        && let Some(bare) = bare_address(value)
    {
        found = page.matches(bare);
    }
    if found.is_empty()
        && value.contains('\n')
        && let Some(line) = value.lines().max_by_key(|line| line.trim().len())
        && line.trim().chars().count() >= TELLING
    {
        found = page.matches(line);
    }
    let quotes: Vec<Words> = found
        .into_iter()
        .map(|(start, end)| page.quote(start, end))
        .collect();
    quotes
        .iter()
        .find(|words| words.place == Place::About)
        .or_else(|| quotes.first())
        .cloned()
        .unwrap_or_else(Words::reworded)
}

// ------------------------------------------------------------------- Pages

/// One stored page to read.
#[derive(Hash)]
pub(crate) struct StoredPage {
    pub owner: String,
    pub site_name: String,
    pub site_url: Option<String>,
    pub html: String,
}

impl StoredPage {
    fn key(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    /// The text a model gets of it; empty when it can't be read.
    fn read(&self) -> Arc<str> {
        let site = sift_extract::SiteIdentity {
            name: self.site_name.clone(),
            url: self.site_url.clone(),
        };
        sift_extract::inspect_profile_content(&self.html, &self.owner, &site)
            .map(|page| page.content.into())
            .unwrap_or_default()
    }
}

/// A page's text is at most 18,000 characters, so this is a few megabytes.
const KEPT: usize = 400;
static READ: Mutex<Option<HashMap<u64, Arc<str>>>> = Mutex::new(None);

/// The text of each page, in the order given.
pub(crate) fn read_pages(pages: &[StoredPage]) -> Vec<Arc<str>> {
    let keys: Vec<u64> = pages.iter().map(StoredPage::key).collect();
    let mut texts: Vec<Option<Arc<str>>> = {
        let kept = READ.lock().unwrap_or_else(PoisonError::into_inner);
        keys.iter()
            .map(|key| kept.as_ref().and_then(|kept| kept.get(key)).cloned())
            .collect()
    };
    let unread: Vec<usize> = (0..pages.len()).filter(|&i| texts[i].is_none()).collect();
    if unread.is_empty() {
        return texts.into_iter().flatten().collect();
    }
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    let fresh: Vec<(usize, Arc<str>)> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..workers.min(unread.len()))
            .map(|worker| {
                let mine: Vec<usize> = unread
                    .iter()
                    .skip(worker)
                    .step_by(workers)
                    .copied()
                    .collect();
                scope.spawn(move || {
                    mine.into_iter()
                        .map(|i| {
                            // A page the reader fails on is one without words.
                            let text = std::panic::catch_unwind(|| pages[i].read());
                            (i, text.unwrap_or_default())
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        running
            .into_iter()
            .flat_map(|worker| worker.join().unwrap_or_default())
            .collect()
    });
    let mut kept = READ.lock().unwrap_or_else(PoisonError::into_inner);
    let kept = kept.get_or_insert_default();
    if kept.len() + fresh.len() > KEPT {
        kept.clear();
    }
    for (i, text) in fresh {
        kept.insert(keys[i], Arc::clone(&text));
        texts[i] = Some(text);
    }
    texts.into_iter().map(Option::unwrap_or_default).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = "## Page metadata\n- Title: Ada (@ada)\n- Description: Builds small \
                        Robots in Zürich\n- Profile biography:\n  - Tea first\n\n\
                        ## Main content\nada\nFocus on robots\nFrom the US\nhttps\nada.example/me";

    fn said(value: &str) -> (Place, Option<String>, String, String, String) {
        let w = find_words(PAGE, value);
        (w.place, w.label, w.before, w.said, w.after)
    }

    #[test]
    fn quotes_the_page_and_prefers_what_it_says_about_itself() {
        assert_eq!(
            said("small  robots"),
            (
                Place::About,
                Some("Description".into()),
                "Builds ".into(),
                "small Robots".into(),
                " in Zürich".into()
            )
        );
        // Both parts say it; the title and description count for more.
        assert_eq!(said("ROBOTS").0, Place::About);
        assert_eq!(said("zürich").3, "Zürich");
        let biography = said("tea first");
        assert_eq!(
            (biography.1.as_deref(), biography.2.as_str()),
            (Some("Profile biography"), "")
        );
        assert_eq!(
            said("focus on"),
            (
                Place::Text,
                None,
                String::new(),
                "Focus on".into(),
                " robots".into()
            )
        );
    }

    #[test]
    fn short_values_stand_alone_and_addresses_need_no_scheme() {
        assert_eq!(said("US").2, "From the ");
        assert_eq!(said("cus").0, Place::Reworded);
        assert_eq!(said("https://www.ada.example/me/").3, "ada.example/me");
        assert_eq!(
            said("Likes tea"),
            (
                Place::Reworded,
                None,
                String::new(),
                String::new(),
                String::new()
            )
        );
        assert_eq!(said("").0, Place::Reworded);
        assert_eq!(find_words("", "x").place, Place::Reworded);
    }

    #[test]
    fn a_long_line_is_cut_and_a_longer_text_is_known_by_its_longest_line() {
        let line = format!("{} here {}", "é".repeat(200), "ü".repeat(200));
        let w = find_words(&line, "here");
        assert!(w.before.starts_with('…') && w.after.ends_with('…'));
        assert!(w.before.chars().count() <= AROUND + 1 && w.after.chars().count() <= AROUND + 1);
        assert_eq!(said("Hello\nBuilds small robots in Zürich").0, Place::About);
        assert_eq!(said("Hello\nrobots").0, Place::Reworded);
    }
}
