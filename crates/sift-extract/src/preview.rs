//! What a found page says about the account, in two short lines: the name and
//! the bio. Read from the page's title and description (or a JSON answer's own
//! fields), so it needs no model and no second request.
//!
//! It is shown beside the account while the scan runs, for a person to judge.
//! A title or description is often the site talking about itself ("See what X
//! has shared on Y"), so those parts are left out. Saying nothing is better
//! than saying something about the site, and nothing here is a fact: the AI
//! passes read the page on their own.

use std::sync::LazyLock;

use regex::Regex;

use crate::branding::{self, SiteIdentity, TITLE_SEPARATOR};
use crate::{
    MetadataParser, Record, Value, clean_json_string, clean_metadata_value,
    collect_profile_records, compile, htmlparser, is_breach_artifact, is_missing_profile_page,
    json, py, select_owner_record,
};

/// A name on a profile is short; anything longer is a headline.
const MAX_NAME_CHARS: usize = 60;
const MAX_ABOUT_CHARS: usize = 280;
/// Without a `</head>` only this much is read: the tags are at the top.
const MAX_HEAD_BYTES: usize = 1_000_000;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PagePreview {
    pub name: Option<String>,
    pub about: Option<String>,
}

/// Titles that name no one.
static NOT_A_NAME: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"(?i)\A(?:(?:user |public |my )?profile(?: page)?|overview|home(?:page)?|user|member|account|channel|about|welcome|index|document|untitled|loading|redirecting|error|\d+|log ?in|sign ?(?:in|up)|just a moment|attention required!?|access denied|forbidden|(?:page |user )?not found|are you (?:a )?(?:human|robot)\??|security check|null|undefined|none|n/a)[.…!]*\z",
    )
});
static NAME_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"(?i)\A(?:(?:user |public )?profile (?:of|for)|(?:user|member|profile|about)(?: *:| ))\s*",
    )
});
static NAME_SUFFIX: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"(?i)(?:['’]s?)? +(?:(?:user |public )?profile|page|channel|account|blog|homepage)\z|['’]s\z",
    )
});
static IN_BRACKETS: LazyLock<Regex> = LazyLock::new(|| compile(r"\A(.*?)\s*\(([^()]*)\)\s*(.*)\z"));

/// `... on Instagram: "the bio"`.
static QUOTED: LazyLock<Regex> =
    LazyLock::new(|| compile(r#"(?s)\A([^"“]*):\s*["“](.+)["”][.\s]*\z"#));
/// Where one statement ends. The separator stays with what is before it.
static STATEMENT_END: LazyLock<Regex> = LazyLock::new(|| compile(r"[.!?…]+\s+|\n+|\s+[|•·]\s+"));
/// A count of followers, posts and so on.
static ONLY_A_COUNT: LazyLock<Regex> = LazyLock::new(|| {
    compile(r"(?i)\A(?:\d[\d.,]*\s?[kmb]?\+?\s+\p{L}+(?:\s\p{L}+)?(?:,\s*|\z))+\z")
});
/// The site telling the visitor what to do, or what the page is.
static SITE_TALK: LazyLock<Regex> = LazyLock::new(|| {
    compile(
        r"(?i)\A(?:see|watch|view|follow|discover|explore|listen|play|check out|join|sign up|log in|find|browse|read|get|connect|stay|the latest|all|overview of|here you)\b.*\b(?:their|latest|recent(?:ly)?|profile|followers|activity|with|from|about|more)\b|\b(?:user |public )?profile (?:of|for|on|page)\b|\b(?:log ?in|sign ?up|create an account|cookies|javascript)\b",
    )
});

struct Site {
    /// The site's own name as people write it, as identity tokens.
    brands: Vec<String>,
}

impl Site {
    fn new(site: &SiteIdentity) -> Self {
        let name = site.name.split('(').next().unwrap_or(&site.name);
        let mut brands = vec![branding::identity_token(name)];
        if let Ok(labels) = branding::host_labels(site.url.as_deref()) {
            brands.push(branding::identity_token(&labels.concat()));
        }
        // Three letters and fewer are in too many ordinary words.
        brands.retain(|brand| py::char_len(brand) >= 4);
        Self { brands }
    }

    /// The text names the site: "Hugging Face" for huggingface.co.
    fn is_named_in(&self, text: &str) -> bool {
        let words: Vec<&str> = text
            .split(|c: char| !py::is_word(c))
            .filter(|word| !word.is_empty())
            .collect();
        (0..words.len()).any(|start| {
            let capital = words[start].starts_with(|c: char| c.is_uppercase() || c.is_numeric());
            (1..=3).any(|len| {
                words.get(start..start + len).is_some_and(|window| {
                    let token = branding::identity_token(&window.concat());
                    (capital || py::char_len(&token) >= 8) && self.brands.contains(&token)
                })
            })
        })
    }
}

/// `a` is only `b`, whatever its case, brackets and `@`.
fn same(a: &str, b: &str) -> bool {
    let a = a.trim_matches(|c: char| matches!(c, '(' | ')' | '@' | '.' | '!') || c.is_whitespace());
    py::casefold(a) == py::casefold(py::strip(b))
}

/// The name in a title, when it says more than the username does.
fn name_in(title: &str, username: &str, site: &SiteIdentity, brand: &Site) -> Option<String> {
    let title = py::collapse_whitespace(&clean_metadata_value(title).ok()?);
    let title = site.without_branding(&title).ok()?;
    let first = TITLE_SEPARATOR
        .split(&title)
        .map(py::strip)
        .find(|segment| !segment.is_empty())?;
    let mut name = first.to_owned();
    // "Avery Stone (@avery)", and "avery (Avery Stone)".
    if let Some(parts) = IN_BRACKETS.captures(first) {
        let (outside, inside) = (parts[1].to_owned(), parts[2].to_owned());
        if same(&inside, username) {
            name = outside;
        } else if same(&outside, username) {
            name = inside;
        }
    }
    let name = NAME_PREFIX.replace(&name, "");
    let name = NAME_SUFFIX.replace(&name, "");
    let name = py::strip(&name).trim_matches(|c: char| matches!(c, '"' | ',' | '-' | '|' | '@'));
    let name = py::strip(name);
    let usable = name.chars().any(char::is_alphabetic)
        && py::char_len(name) <= MAX_NAME_CHARS
        && !same(name, username)
        && !name.contains("://")
        && !NOT_A_NAME.is_match(name)
        && !brand.is_named_in(name);
    usable.then(|| name.to_owned())
}

/// The bio in a description: what is left without the site's own sentences.
fn about_in(description: &str, username: &str, name: Option<&str>, brand: &Site) -> Option<String> {
    let text = clean_metadata_value(description).ok()?;
    let text = match QUOTED.captures(&text) {
        Some(parts) if brand.is_named_in(&parts[1]) => parts[2].to_owned(),
        _ => text,
    };
    let mut kept = String::new();
    let mut from = 0;
    let ends = STATEMENT_END
        .find_iter(&text)
        .map(|end| end.end())
        .chain([text.len()]);
    for end in ends {
        let piece = &text[from..end];
        from = end;
        let bare = py::strip(piece).trim_matches(|c: char| matches!(c, '|' | '•' | '·' | ' '));
        if same(bare, username)
            || ONLY_A_COUNT.is_match(bare)
            || SITE_TALK.is_match(bare)
            || brand.is_named_in(bare)
        {
            continue;
        }
        kept.push_str(piece);
    }
    let about = py::collapse_whitespace(&kept);
    let about = about.trim_matches(|c: char| matches!(c, '|' | '•' | '·' | ' ' | '-' | ','));
    let usable = about.chars().filter(|c| c.is_alphabetic()).count() >= 3
        && !same(about, username)
        && name.is_none_or(|name| !same(about, name))
        && !about.starts_with("http");
    usable.then(|| shorten(about))
}

fn shorten(text: &str) -> String {
    if py::char_len(text) <= MAX_ABOUT_CHARS {
        return text.to_owned();
    }
    let cut = &text[..py::byte_offset(text, MAX_ABOUT_CHARS - 1)];
    let cut = cut.rfind(' ').map_or(cut, |space| &cut[..space]);
    format!("{}…", cut.trim_end_matches([' ', ',', '.']))
}

/// `<head>` only: a page is often a megabyte and the tags are at its top.
fn head(html: &str) -> &str {
    let end = memchr::memmem::find(html.as_bytes(), b"</head")
        .or_else(|| memchr::memmem::find(html.as_bytes(), b"</HEAD"));
    let mut end = end.unwrap_or_else(|| html.len().min(MAX_HEAD_BYTES));
    while !html.is_char_boundary(end) {
        end -= 1;
    }
    &html[..end]
}

fn field(record: &Record, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|wanted| {
        record.iter().find_map(|(key, value)| match value {
            Value::Str(text) if branding::identity_token(key) == *wanted => {
                clean_json_string(text).ok().filter(|text| !text.is_empty())
            }
            _ => None,
        })
    })
}

/// The name and the bio a found page gives, as far as it gives them.
pub fn page_preview(response_text: &str, username: &str, site: &SiteIdentity) -> PagePreview {
    let brand = Site::new(site);
    let start = py::lstrip(response_text);
    if start.is_empty() || is_breach_artifact(response_text) {
        return PagePreview::default();
    }
    if start.starts_with('{') || start.starts_with('[') {
        let Ok(document) = json::loads(start) else {
            return PagePreview::default();
        };
        let Ok(records) = collect_profile_records(Some(&document)) else {
            return PagePreview::default();
        };
        let Ok((Some(record), _)) = select_owner_record(&records, username) else {
            return PagePreview::default();
        };
        let name = field(
            record,
            &["displayname", "fullname", "realname", "nickname", "name"],
        )
        .and_then(|name| name_in(&name, username, site, &brand));
        let about = field(
            record,
            &[
                "bio",
                "biography",
                "description",
                "about",
                "aboutme",
                "headline",
            ],
        )
        .and_then(|about| about_in(&about, username, name.as_deref(), &brand));
        return PagePreview { name, about };
    }

    let mut parser = MetadataParser::default();
    if htmlparser::feed_and_close(head(response_text), &mut parser).is_err()
        || is_missing_profile_page(&parser).unwrap_or(true)
    {
        return PagePreview::default();
    }
    let title = parser.title_parts.concat();
    let of = |keys: [&str; 2]| {
        keys.into_iter()
            .filter_map(|key| parser.values.get(key))
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
    };
    let name = of(["og:title", "twitter:title"])
        .into_iter()
        .chain([title.as_str()])
        .find_map(|title| name_in(title, username, site, &brand));
    let about = of(["og:description", "description"])
        .into_iter()
        .chain(of(["twitter:description", "twitter:description"]))
        .find_map(|text| about_in(text, username, name.as_deref(), &brand));
    PagePreview { name, about }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(
        site: &str,
        url: &str,
        title: &str,
        description: &str,
    ) -> (Option<String>, Option<String>) {
        let html = format!(
            "<html><head><title>{title}</title><meta name=\"description\" content='{description}'></head><body>x</body></html>"
        );
        let site = SiteIdentity {
            name: site.to_owned(),
            url: Some(url.to_owned()),
        };
        let page = page_preview(&html, "avery_stone", &site);
        (page.name, page.about)
    }
    fn some(name: &str, about: &str) -> (Option<String>, Option<String>) {
        let text = |t: &str| (!t.is_empty()).then(|| t.to_owned());
        (text(name), text(about))
    }

    #[test]
    fn keeps_the_person_and_leaves_out_the_site() {
        let cases = [
            (
                ("Instagram", "https://www.instagram.com/"),
                "Avery Stone (@avery_stone) • Instagram photos and videos",
                "813K Followers, 180 Following, 1,702 Posts - Avery Stone (@avery_stone) on Instagram: \"Film photographer in Leeds.\"",
                some("Avery Stone", "Film photographer in Leeds."),
            ),
            (
                ("HuggingFace", "https://huggingface.co/"),
                "avery_stone (Avery Stone)",
                "User profile of Avery Stone on Hugging Face",
                some("Avery Stone", ""),
            ),
            (
                ("Snapchat", "https://www.snapchat.com/"),
                "Avery Stone (@avery_stone) | Snapchat Stories, Spotlight & Lenses",
                "avery_stone is on Snapchat! (@avery_stone)",
                some("Avery Stone", ""),
            ),
            (
                ("Threads", "https://www.threads.com/"),
                "Avery Stone (@avery_stone) • Threads, Say more",
                "76.2K Followers • 261 Threads • Photographer. See the latest conversations with @avery_stone.",
                some("Avery Stone", "Photographer."),
            ),
            (
                ("Pinterest", "https://www.pinterest.com/"),
                "Avery Stone (avery_stone) - Profile | Pinterest",
                "See what Avery Stone (avery_stone) has discovered on Pinterest, the world's biggest collection of ideas.",
                some("Avery Stone", ""),
            ),
            (
                ("Steam", "https://steamcommunity.com/"),
                "Steam Community :: stoney",
                "",
                some("stoney", ""),
            ),
            (
                ("GitHub (User)", "https://github.com/"),
                "avery_stone (Avery Stone) · GitHub",
                "Small tools for film scans. avery_stone has 12 repositories available. Follow their code on GitHub.",
                some(
                    "Avery Stone",
                    "Small tools for film scans. avery_stone has 12 repositories available.",
                ),
            ),
            (
                ("Kaggle", "https://www.kaggle.com/"),
                "avery_stone | Kaggle",
                "Kaggle profile for avery_stone",
                some("", ""),
            ),
            (
                ("Chess.com", "https://www.chess.com/"),
                "Just a moment...",
                "Enable JavaScript and cookies to continue",
                some("", ""),
            ),
        ];
        for ((site, url), title, description, expected) in cases {
            // An apostrophe would end the attribute above.
            let description = description.replace('\'', "&#39;");
            assert_eq!(read(site, url, title, &description), expected, "{site}");
        }
    }

    #[test]
    fn reads_the_fields_of_a_json_answer() {
        let site = SiteIdentity {
            name: "Bluesky".to_owned(),
            url: Some("https://bsky.app/".to_owned()),
        };
        let page = page_preview(
            r#"{"handle":"avery_stone","displayName":"Avery Stone","description":"Darkroom notes.\nLeeds"}"#,
            "avery_stone",
            &site,
        );
        assert_eq!(page.name.as_deref(), Some("Avery Stone"));
        assert_eq!(page.about.as_deref(), Some("Darkroom notes. Leeds"));
        // Someone else's record in a search answer says nothing about this one.
        let others = r#"{"accounts":[{"acct":"avery_b","display_name":"B"},{"acct":"avery_c","display_name":"C"}]}"#;
        assert_eq!(
            page_preview(others, "avery_stone", &site),
            PagePreview::default()
        );
    }

    #[test]
    fn a_page_without_either_gives_nothing() {
        let site = SiteIdentity::default();
        for page in [
            "",
            "plain text",
            "{",
            "[]",
            "<title></title>",
            "<title>User not found</title>",
        ] {
            assert_eq!(
                page_preview(page, "avery_stone", &site),
                PagePreview::default(),
                "{page}"
            );
        }
    }

    #[test]
    fn a_long_bio_ends_at_a_word_and_a_long_title_is_no_name() {
        let (name, about) = read(
            "Site",
            "https://site.test/",
            &"word ".repeat(40),
            &"photo ".repeat(100),
        );
        assert_eq!(name, None);
        let about = about.unwrap();
        assert!(about.ends_with("photo…") && py::char_len(&about) <= MAX_ABOUT_CHARS);
    }
}
