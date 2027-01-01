//! Reduces a fetched profile page to bounded metadata and main text, the input
//! the Pass 1 model actually sees.
//!
//! It replaces the Python module `content_extraction.py`. Its output feeds the
//! AI cache, so a Rust version that extracts even slightly different text is a
//! behaviour change, not a refactor, and has to be compared against the Python
//! output on recorded pages before it is switched on.
//!
//! Everything the module does itself is ported here exactly: the empty, breach
//! and missing-page checks, the JSON profile reader, the `HTMLParser` metadata
//! pass, title branding, deduplication, formatting and the 18,000-character
//! cap. The main-content and trafilatura-metadata steps go through a
//! [`Backend`], because they are Python trafilatura's heuristics, not this
//! module's:
//!
//! - With the `trafilatura` feature, [`TrafilaturaBackend`] runs them on the
//!   `trafilatura-rust` crate, a direct port of Python trafilatura 2.3.1 (the
//!   version the Python side pins). It is close but NOT identical: it ports
//!   only trafilatura's fast mode, so the readability/jusText fallbacks that
//!   Python runs on short pages are missing, and its html5ever tree differs
//!   from lxml's on some markup. The Phase 5 measurements put numbers on that;
//!   until it is closed this module stays switched off.
//! - Without it there is no backend, and every HTML page answers
//!   [`Error::Unsupported`] so the caller runs Python. The feature is on by
//!   default (`trafilatura-rust` needs rustc 1.98.1, which the workspace
//!   floor now covers).
//!
//! [`Error::Unsupported`] is the general "Python decides" answer: a lone
//! surrogate in JSON, nesting deeper than the JSON reader models, or no
//! backend. [`Error::Value`] is where Python itself raises `ValueError`.

mod branding;
mod htmlparser;
mod json;
mod preview;
mod py;
#[rustfmt::skip]
mod pytables;

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;
use sift_core::pyurl;

pub use branding::{SiteIdentity, strip_site_branding};
pub use preview::{PagePreview, page_preview};
pub use pytables::UNICODE_VERSION;

use json::Value;

/// `MAX_PROFILE_CONTENT_CHARS`.
pub const MAX_PROFILE_CONTENT_CHARS: usize = 18_000;

/// Why Rust did not produce the Python answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// Python raises `ValueError` with this message for the same input.
    Value(String),
    /// Outside what this port models; the caller must run Python.
    Unsupported(&'static str),
}

/// `ProfileContentDiagnostics`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostics {
    pub content: String,
    pub outcome: &'static str,
    pub response_chars: usize,
    pub saw_markup: bool,
    pub metadata_fields: Vec<String>,
    pub main_content_method: &'static str,
    pub main_content_chars: usize,
    pub prepared_content_chars: usize,
    pub truncated: bool,
}

impl Diagnostics {
    fn empty(
        outcome: &'static str,
        response_chars: usize,
        saw_markup: bool,
        method: &'static str,
    ) -> Self {
        Self {
            content: String::new(),
            outcome,
            response_chars,
            saw_markup,
            metadata_fields: Vec::new(),
            main_content_method: method,
            main_content_chars: 0,
            prepared_content_chars: 0,
            truncated: false,
        }
    }
}

/// trafilatura's `extract_metadata(...).as_dict()`, the three fields read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PageMetadata {
    pub title: Option<String>,
    pub description: Option<String>,
    pub author: Option<String>,
}

/// The trafilatura calls `content_extraction.py` makes. Each returns what
/// Python's call returns, with every exception the module catches (and every
/// `None`) folded into `None`.
pub trait Backend {
    /// `extract(html, output_format="markdown", favor_recall=True)`.
    fn extract_markdown(&self, html: &str) -> Option<String>;
    /// `html2txt(html)`.
    fn html2txt(&self, html: &str) -> Option<String>;
    /// `extract_metadata(html)`; `None` when it raised `ValueError`.
    fn metadata(&self, html: &str) -> Option<PageMetadata>;
}

#[cfg(feature = "trafilatura")]
mod backend;
#[cfg(feature = "trafilatura")]
pub use backend::TrafilaturaBackend;

/// The backend this build has, if any.
pub fn default_backend() -> Option<&'static (dyn Backend + Sync)> {
    #[cfg(feature = "trafilatura")]
    {
        static BACKEND: TrafilaturaBackend = TrafilaturaBackend;
        Some(&BACKEND)
    }
    #[cfg(not(feature = "trafilatura"))]
    {
        None
    }
}

const HTML_METADATA_LABELS: &[(&str, &str)] = &[
    ("description", "Description"),
    ("author", "Author"),
    ("og:title", "Open Graph title"),
    ("og:description", "Open Graph description"),
    ("twitter:title", "Twitter title"),
    ("twitter:description", "Twitter description"),
    ("twitter:creator", "Twitter creator"),
];

fn deduplication_group(key: &str) -> Option<&'static str> {
    Some(match key {
        "description" | "og:description" | "twitter:description" => "description",
        "og:title" | "twitter:title" => "title",
        "og:url" => "url",
        _ => return None,
    })
}

const BREACH_ARTIFACT_MARKERS: &[&str] = &[
    "combo_dump",
    "date_compromised",
    "device_id",
    "infostealer",
    "info-stealer",
    "malware_path",
    "stealer_family",
    "top_logins",
    "top_passwords",
];

const MAX_JSON_DEPTH: usize = 3;
const MAX_JSON_FIELDS: usize = 60;
const FRAGMENT_BREAK_TAGS: &[&str] = &[
    "br", "p", "div", "li", "tr", "h1", "h2", "h3", "h4", "h5", "h6",
];
const NAME_VALUE_PAIR_KEYS: &[[&str; 2]] =
    &[["name", "value"], ["key", "value"], ["label", "value"]];

fn compile(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| unreachable!("fixed pattern: {error}"))
}

/// `_MISSING_PROFILE_TITLE_PATTERN`, for `fullmatch`.
static MISSING_PROFILE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
    let s = py::re_space();
    let ci = py::re_ci;
    let pattern = format!(
        r"\A(?:404(?:{s}+{error})?(?:{s}*[-:]?{s}*{page})?{s}+{not}{s}+{found}|(?:{user}|{profile}|{account})(?:{s}+{was}|{s}+{is}|{s}+{has}{s}+{been})?{s}+(?:{not}{s}+{found}|{unavailable}|{deleted}|{removed}|{does}{s}+{not}{s}+{exist}))(?:{s}*[-|:\x{{2022}}][^\n]*)?\z",
        error = ci("error"),
        page = ci("page"),
        not = ci("not"),
        found = ci("found"),
        user = ci("user"),
        profile = ci("profile"),
        account = ci("account"),
        was = ci("was"),
        is = ci("is"),
        has = ci("has"),
        been = ci("been"),
        unavailable = ci("unavailable"),
        deleted = ci("deleted"),
        removed = ci("removed"),
        does = ci("does"),
        exist = ci("exist"),
    );
    compile(&pattern)
});

static HTML_TAG: LazyLock<Regex> = LazyLock::new(|| compile(r"<[A-Za-z/!][^>]*>"));

static TIMESTAMP_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    let d = py::re_digit();
    compile(&format!(
        r"\A{d}{{4}}-{d}{{2}}-{d}{{2}}(?:[T ]{d}{{2}}:{d}{{2}}(?::{d}{{2}})?(?:\.{d}+)?(?:Z|[+-]{d}{{2}}:?{d}{{2}})?)?\z"
    ))
});

static OPAQUE_ID_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    let d = py::re_digit();
    let h = py::re_hex_ci();
    compile(&format!(
        r"\A(?:{d}{{4,}}|{h}{{16,}}|{h}{{8}}-{h}{{4}}-{h}{{4}}-{h}{{4}}-{h}{{12}})\z"
    ))
});

static MEDIA_URL_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    let ns = py::re_non_space();
    let exts = [
        "png", "jpe?g", "gif", "webp", "svg", "bmp", "ico", "avif", "mp4", "webm", "mov", "mp3",
        "ogg",
    ];
    let alternatives: Vec<String> = exts
        .iter()
        .map(|ext| match ext.split_once("e?") {
            Some((before, after)) => format!(
                "{}(?:{})?{}",
                py::re_ci(before),
                py::re_ci("e"),
                py::re_ci(after)
            ),
            None => py::re_ci(ext),
        })
        .collect();
    compile(&format!(
        r"\A{ns}+\.(?:{})(?:[?#]{ns}*)?\z",
        alternatives.join("|")
    ))
});

// --- small pieces -----------------------------------------------------------

/// `_clean_metadata_value`.
fn clean_metadata_value(value: &str) -> Result<String, Error> {
    let unescaped = py::unescape(value)?;
    let lines: Vec<String> = py::splitlines(&unescaped)
        .into_iter()
        .map(py::collapse_whitespace)
        .filter(|line| !line.is_empty())
        .collect();
    Ok(lines.join("\n"))
}

/// `_clean_main_content`.
fn clean_main_content(value: &str) -> String {
    let lines: Vec<&str> = py::splitlines(value).into_iter().map(py::rstrip).collect();
    let start = lines.iter().position(|line| !line.is_empty());
    let Some(start) = start else {
        return String::new();
    };
    let end = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .unwrap_or(start);
    let mut cleaned: Vec<&str> = Vec::new();
    let mut previous_was_empty = false;
    for line in &lines[start..=end] {
        let is_empty = line.is_empty();
        if is_empty && previous_was_empty {
            continue;
        }
        cleaned.push(line);
        previous_was_empty = is_empty;
    }
    cleaned.join("\n")
}

/// `_deduplication_key`.
fn deduplication_key(value: &str) -> Result<String, Error> {
    let collapsed = py::collapse_whitespace(value);
    let parsed = pyurl::urlsplit(&collapsed).map_err(|error| Error::Value(error.0))?;
    let scheme = py::casefold(&parsed.scheme);
    if (scheme == "http" || scheme == "https") && !parsed.netloc.is_empty() {
        return Ok(pyurl::urlunsplit(
            &scheme,
            &py::casefold(&parsed.netloc),
            parsed.path.trim_end_matches('/'),
            &parsed.query,
            &parsed.fragment,
        ));
    }
    Ok(py::casefold(&collapsed))
}

/// `_truncate_profile_content`.
fn truncate_profile_content(content: &str) -> String {
    if py::char_len(content) <= MAX_PROFILE_CONTENT_CHARS {
        return content.to_owned();
    }
    let mut truncated = &content[..py::byte_offset(content, MAX_PROFILE_CONTENT_CHARS)];
    let window_start = truncated
        .char_indices()
        .rev()
        .nth(499)
        .map_or(0, |(offset, _)| offset);
    if truncated[window_start..].contains('\n')
        && let Some(cut) = truncated.rfind('\n')
    {
        truncated = &truncated[..cut];
    }
    py::rstrip(truncated).to_owned()
}

fn is_breach_artifact(response_text: &str) -> bool {
    let casefolded = py::casefold(response_text);
    BREACH_ARTIFACT_MARKERS
        .iter()
        .filter(|marker| memchr::memmem::find(casefolded.as_bytes(), marker.as_bytes()).is_some())
        .count()
        >= 2
}

// --- the HTML metadata pass --------------------------------------------------

#[derive(Default)]
struct MetadataParser {
    saw_markup: bool,
    title_parts: Vec<String>,
    values: BTreeMap<String, Vec<String>>,
    inside_title: bool,
    svg_depth: usize,
}

impl htmlparser::Handler for MetadataParser {
    fn starttag(&mut self, tag: &str, attrs: &[(String, Option<String>)]) {
        self.saw_markup = true;
        let tag = py::casefold(tag);
        let mut attributes: IndexMap<String, &str> = IndexMap::new();
        for (name, value) in attrs {
            if let Some(value) = value
                && !name.is_empty()
            {
                attributes.insert(py::casefold(name), value);
            }
        }
        if tag == "svg" {
            self.svg_depth += 1;
            return;
        }
        if tag == "title" {
            // Icons carry a <title> too ("bellicon"). The page's own is the
            // first one outside an <svg> that has any text.
            self.inside_title = self.svg_depth == 0
                && self
                    .title_parts
                    .iter()
                    .all(|part| py::strip(part).is_empty());
            return;
        }
        if tag == "meta" {
            let key = attributes
                .get("property")
                .copied()
                .filter(|key| !key.is_empty())
                .or_else(|| attributes.get("name").copied());
            let content = attributes.get("content").copied();
            let (Some(key), Some(content)) = (key, content) else {
                return;
            };
            if key.is_empty() || content.is_empty() {
                return;
            }
            let key = py::casefold(py::strip(key));
            if HTML_METADATA_LABELS.iter().any(|(label, _)| *label == key)
                || key.starts_with("profile:")
            {
                self.values.entry(key).or_default().push(content.to_owned());
            }
        }
        // `link rel=canonical` is collected by Python but never read.
    }

    fn endtag(&mut self, tag: &str) {
        match py::casefold(tag).as_str() {
            "title" => self.inside_title = false,
            "svg" => self.svg_depth = self.svg_depth.saturating_sub(1),
            _ => {}
        }
    }

    fn data(&mut self, data: &str) {
        if self.inside_title {
            self.title_parts.push(data.to_owned());
        }
    }
}

#[derive(Default)]
struct MetadataOutput {
    items: Vec<(String, String)>,
    seen_values: HashSet<String>,
    seen_grouped_values: HashSet<(String, String)>,
}

impl MetadataOutput {
    fn add(&mut self, label: &str, value: Option<&str>, group: Option<&str>) -> Result<(), Error> {
        let Some(value) = value else {
            return Ok(());
        };
        let cleaned = clean_metadata_value(value)?;
        let key = deduplication_key(&cleaned)?;
        let grouped = (
            group.map_or_else(|| py::casefold(label), str::to_owned),
            key,
        );
        if cleaned.is_empty() || self.seen_grouped_values.contains(&grouped) {
            return Ok(());
        }
        self.seen_values.insert(grouped.1.clone());
        self.seen_grouped_values.insert(grouped);
        self.items.push((label.to_owned(), cleaned));
        Ok(())
    }
}

fn add_html_metadata(
    output: &mut MetadataOutput,
    parser: &MetadataParser,
    site: &SiteIdentity,
) -> Result<(), Error> {
    let title = site.without_branding(&parser.title_parts.concat())?;
    output.add("Title", Some(&title), Some("title"))?;
    for (key, label) in HTML_METADATA_LABELS {
        for value in parser.values.get(*key).map_or(&[][..], Vec::as_slice) {
            let value = if key.ends_with("title") {
                site.without_branding(value)?
            } else {
                value.clone()
            };
            output.add(label, Some(&value), deduplication_group(key))?;
        }
    }
    for (key, values) in &parser.values {
        let Some(rest) = key.strip_prefix("profile:") else {
            continue;
        };
        let label = format!("Profile {}", rest.replace('_', " "));
        for value in values {
            output.add(&label, Some(value), None)?;
        }
    }
    Ok(())
}

fn add_trafilatura_metadata(
    output: &mut MetadataOutput,
    metadata: Option<PageMetadata>,
    site: &SiteIdentity,
) -> Result<(), Error> {
    let Some(metadata) = metadata else {
        return Ok(());
    };
    let title = match metadata.title.as_deref() {
        Some(title) => Some(site.without_branding(title)?),
        None => None,
    };
    output.add("Title", title.as_deref(), Some("title"))?;
    output.add(
        "Description",
        metadata.description.as_deref(),
        Some("description"),
    )?;
    output.add("Author", metadata.author.as_deref(), None)?;
    Ok(())
}

/// `_QUOTED_BIOGRAPHY_START.fullmatch(line)`: (prefix, first).
fn quoted_biography_start(line: &str) -> Option<(&str, &str)> {
    for (colon, _) in line.match_indices(':') {
        if colon == 0 {
            continue;
        }
        let after = colon + 1;
        let quote_at = after
            + line[after..]
                .char_indices()
                .find(|(_, c)| !py::is_space(*c))
                .map_or(line.len() - after, |(offset, _)| offset);
        let Some(quote) = line[quote_at..].chars().next() else {
            continue;
        };
        if quote != '"' && quote != '\u{201c}' {
            continue;
        }
        let first = &line[quote_at + quote.len_utf8()..];
        if first.is_empty() || first.contains('\n') {
            continue;
        }
        return Some((&line[..after], first));
    }
    None
}

/// `_format_metadata`.
fn format_metadata(items: &[(String, String)]) -> String {
    let mut lines = vec!["## Page metadata".to_owned()];
    for (label, value) in items {
        let value_lines = py::splitlines(value);
        if py::casefold(label).ends_with("description")
            && value_lines.len() > 1
            && let Some((prefix, first)) = quoted_biography_start(value_lines[0])
        {
            let mut biography: Vec<String> = std::iter::once(first)
                .chain(value_lines[1..].iter().copied())
                .map(str::to_owned)
                .collect();
            if let Some(last) = biography.last_mut() {
                *last = last.trim_end_matches(['"', '\u{201d}']).to_owned();
            }
            lines.push(format!("- {label}: {prefix}"));
            lines.push("- Profile biography:".to_owned());
            lines.extend(
                biography
                    .iter()
                    .filter(|line| !line.is_empty())
                    .map(|line| format!("  - {line}")),
            );
            continue;
        }
        if value_lines.len() == 1 {
            lines.push(format!("- {label}: {value}"));
            continue;
        }
        lines.push(format!("- {label}:"));
        lines.extend(value_lines.iter().map(|line| format!("  {line}")));
    }
    lines.join("\n")
}

fn is_missing_profile_page(parser: &MetadataParser) -> Result<bool, Error> {
    let title = clean_metadata_value(&parser.title_parts.concat())?;
    Ok(!title.is_empty() && MISSING_PROFILE_TITLE.is_match(&title))
}

fn extract_main_content(backend: &dyn Backend, html: &str) -> (String, &'static str) {
    let mut method = "none";
    let mut main = backend
        .extract_markdown(html)
        .filter(|text| !text.is_empty());
    if main.is_some() {
        method = "trafilatura_extract";
    } else {
        main = backend.html2txt(html).filter(|text| !text.is_empty());
        if main.is_some() {
            method = "trafilatura_html2txt";
        }
    }
    let cleaned = clean_main_content(main.as_deref().unwrap_or(""));
    let method = if cleaned.is_empty() { "none" } else { method };
    (cleaned, method)
}

// --- JSON responses -----------------------------------------------------------

#[derive(Default)]
struct FragmentText(String);

impl htmlparser::Handler for FragmentText {
    fn starttag(&mut self, tag: &str, _attrs: &[(String, Option<String>)]) {
        if py::casefold(tag) == "br" {
            self.0.push('\n');
        }
    }

    fn endtag(&mut self, tag: &str) {
        if FRAGMENT_BREAK_TAGS.contains(&py::casefold(tag).as_str()) {
            self.0.push('\n');
        }
    }

    fn data(&mut self, data: &str) {
        self.0.push_str(data);
    }
}

/// `_clean_json_string`.
fn clean_json_string(value: &str) -> Result<String, Error> {
    let text = if HTML_TAG.is_match(value) {
        let mut fragment = FragmentText::default();
        htmlparser::feed_and_close(value, &mut fragment)?;
        fragment.0
    } else {
        value.to_owned()
    };
    clean_metadata_value(&py::unescape(&text)?)
}

fn is_noise_json_value(value: &str) -> bool {
    value.is_empty()
        || TIMESTAMP_VALUE.is_match(value)
        || OPAQUE_ID_VALUE.is_match(value)
        || MEDIA_URL_VALUE.is_match(value)
}

type Record = IndexMap<String, Value>;

fn looks_like_profile_record(candidate: &Value) -> Result<bool, Error> {
    let Value::Dict(record) = candidate else {
        return Ok(false);
    };
    let mut named_strings = 0;
    for value in record.values() {
        if let Value::Str(text) = value
            && !clean_json_string(text)?.is_empty()
        {
            named_strings += 1;
        }
    }
    Ok(named_strings >= 2)
}

fn collect_profile_records(document: Option<&Value>) -> Result<Vec<&Record>, Error> {
    let Some(document) = document else {
        return Ok(Vec::new());
    };
    if looks_like_profile_record(document)?
        && let Value::Dict(record) = document
    {
        return Ok(vec![record]);
    }
    let mut candidates: Vec<&Value> = Vec::new();
    match document {
        Value::List(items) => candidates.extend(items),
        Value::Dict(items) => {
            for value in items.values() {
                if let Value::List(list) = value {
                    candidates.extend(list);
                }
            }
        }
        _ => {}
    }
    let mut records = Vec::new();
    for candidate in candidates {
        if looks_like_profile_record(candidate)?
            && let Value::Dict(record) = candidate
        {
            records.push(record);
        }
    }
    Ok(records)
}

fn record_identity_tokens(record: &Record) -> Result<HashSet<String>, Error> {
    let mut tokens = HashSet::new();
    for value in record.values() {
        let Value::Str(text) = value else {
            continue;
        };
        let cleaned = clean_json_string(text)?;
        if cleaned.is_empty() || cleaned.contains('\n') {
            continue;
        }
        tokens.insert(branding::identity_token(&cleaned));
        let local = cleaned
            .split_once('@')
            .map_or(cleaned.as_str(), |(local, _)| local);
        tokens.insert(branding::identity_token(local));
    }
    tokens.remove("");
    Ok(tokens)
}

fn select_owner_record<'a>(
    records: &[&'a Record],
    searched_username: &str,
) -> Result<(Option<&'a Record>, &'static str), Error> {
    match records {
        [] => return Ok((None, "no_extractable_content")),
        [only] => return Ok((Some(*only), "extracted")),
        _ => {}
    }
    let token = branding::identity_token(searched_username);
    let mut matches = Vec::new();
    for record in records {
        if record_identity_tokens(record)?.contains(&token) {
            matches.push(*record);
        }
    }
    Ok(match matches.as_slice() {
        [only] => (Some(*only), "extracted"),
        [] => (None, "no_matching_profile_record"),
        _ => (None, "ambiguous_profile_records"),
    })
}

fn render_json_record(
    record: &Record,
    label_prefix: &str,
    depth: usize,
    fields: &mut Vec<(String, String)>,
) -> Result<(), Error> {
    // `fields` is this record's own list in Python; nested records start a
    // fresh one, so count only what this call added.
    let mut own: Vec<(String, String)> = Vec::new();
    for (key, value) in record {
        if own.len() >= MAX_JSON_FIELDS {
            break;
        }
        let label = py::strip(&format!("{label_prefix} {key}")).to_owned();
        render_json_value(value, &label, depth, &mut own)?;
    }
    fields.append(&mut own);
    Ok(())
}

fn render_json_value(
    value: &Value,
    label: &str,
    depth: usize,
    fields: &mut Vec<(String, String)>,
) -> Result<(), Error> {
    if let Value::Str(text) = value {
        let cleaned = clean_json_string(text)?;
        if !is_noise_json_value(&cleaned) {
            fields.push((label.to_owned(), cleaned));
        }
        return Ok(());
    }
    if depth >= MAX_JSON_DEPTH {
        return Ok(());
    }
    match value {
        Value::Dict(record) => render_json_record(record, label, depth + 1, fields),
        Value::List(items) => {
            for item in items {
                if let Some(pair) = name_value_pair(item) {
                    render_json_pair(pair, label, depth, fields)?;
                } else {
                    render_json_value(item, label, depth + 1, fields)?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn name_value_pair(item: &Value) -> Option<&Record> {
    let Value::Dict(record) = item else {
        return None;
    };
    let keys: HashSet<String> = record.keys().map(|key| py::casefold(key)).collect();
    NAME_VALUE_PAIR_KEYS
        .iter()
        .any(|pair| pair.iter().all(|key| keys.contains(*key)))
        .then_some(record)
}

fn render_json_pair(
    item: &Record,
    label: &str,
    depth: usize,
    fields: &mut Vec<(String, String)>,
) -> Result<(), Error> {
    let mut pairs: IndexMap<String, &Value> = IndexMap::new();
    for (key, value) in item {
        pairs.insert(py::casefold(key), value);
    }
    // `pairs.get("name") or pairs.get("key") or pairs.get("label")`
    let name = ["name", "key", "label"]
        .iter()
        .filter_map(|key| pairs.get(*key).copied())
        .find(|value| value.truthy())
        .or_else(|| pairs.get("label").copied());
    let value = pairs.get("value").copied();
    let (Some(Value::Str(name)), Some(value @ Value::Str(_))) = (name, value) else {
        return Ok(());
    };
    let cleaned_name = clean_json_string(name)?.replace('\n', " ");
    if cleaned_name.is_empty() {
        return Ok(());
    }
    let singular = label.strip_suffix('s').unwrap_or(label);
    let label = py::strip(&format!("{singular} {cleaned_name}")).to_owned();
    render_json_value(value, &label, depth, fields)
}

fn format_json_record(fields: &[(String, String)]) -> String {
    let mut lines = vec!["## Profile record".to_owned()];
    for (label, value) in fields {
        let value_lines = py::splitlines(value);
        if value_lines.len() == 1 {
            lines.push(format!("- {label}: {value}"));
            continue;
        }
        lines.push(format!("- {label}:"));
        lines.extend(value_lines.iter().map(|line| format!("  {line}")));
    }
    lines.join("\n")
}

fn inspect_json_profile(
    document: Option<&Value>,
    response_chars: usize,
    searched_username: &str,
) -> Result<Diagnostics, Error> {
    let records = collect_profile_records(document)?;
    let (record, outcome) = select_owner_record(&records, searched_username)?;
    let Some(record) = record else {
        return Ok(Diagnostics::empty(
            outcome,
            response_chars,
            false,
            "json_profile_record",
        ));
    };
    let mut fields = Vec::new();
    render_json_record(record, "", 0, &mut fields)?;
    if fields.is_empty() {
        return Ok(Diagnostics::empty(
            "no_extractable_content",
            response_chars,
            false,
            "json_profile_record",
        ));
    }
    let rendered = format_json_record(&fields);
    let content = truncate_profile_content(&rendered);
    let rendered_chars = py::char_len(&rendered);
    let content_chars = py::char_len(&content);
    Ok(Diagnostics {
        content,
        outcome: "extracted",
        response_chars,
        saw_markup: false,
        metadata_fields: fields.into_iter().map(|(label, _)| label).collect(),
        main_content_method: "json_profile_record",
        main_content_chars: rendered_chars,
        prepared_content_chars: content_chars,
        truncated: content_chars < rendered_chars,
    })
}

// --- the entry point -----------------------------------------------------------

/// `inspect_profile_content(response_text, searched_username=..., site_name=...,
/// site_url=...)` with the backend this build has.
pub fn inspect_profile_content(
    response_text: &str,
    searched_username: &str,
    site: &SiteIdentity,
) -> Result<Diagnostics, Error> {
    inspect_profile_content_with(
        default_backend().map(|b| b as &dyn Backend),
        response_text,
        searched_username,
        site,
    )
}

/// [`inspect_profile_content`] with an explicit backend (`None`: HTML pages
/// answer [`Error::Unsupported`]).
pub fn inspect_profile_content_with(
    backend: Option<&dyn Backend>,
    response_text: &str,
    searched_username: &str,
    site: &SiteIdentity,
) -> Result<Diagnostics, Error> {
    let response_chars = py::char_len(response_text);
    if py::strip(response_text).is_empty() {
        return Ok(Diagnostics::empty(
            "empty_response",
            response_chars,
            false,
            "none",
        ));
    }
    if is_breach_artifact(response_text) {
        return Ok(Diagnostics::empty(
            "breach_artifact",
            response_chars,
            response_text.contains('<'),
            "skipped",
        ));
    }

    let stripped = py::lstrip(response_text);
    if stripped.starts_with('{') || stripped.starts_with('[') {
        let document = match json::loads(stripped) {
            Ok(document) => Some(document),
            Err(json::Failure::Invalid) => None,
            Err(json::Failure::Unsupported(reason)) => return Err(Error::Unsupported(reason)),
        };
        return inspect_json_profile(document.as_ref(), response_chars, searched_username);
    }

    let Some(backend) = backend else {
        return Err(Error::Unsupported("no trafilatura backend in this build"));
    };

    let mut parser = MetadataParser::default();
    htmlparser::feed_and_close(response_text, &mut parser)?;
    if is_missing_profile_page(&parser)? {
        return Ok(Diagnostics::empty(
            "missing_profile_page",
            response_chars,
            parser.saw_markup,
            "skipped",
        ));
    }
    let mut metadata = MetadataOutput::default();
    add_html_metadata(&mut metadata, &parser, site)?;
    add_trafilatura_metadata(&mut metadata, backend.metadata(response_text), site)?;

    let (mut main_content, mut method) = extract_main_content(backend, response_text);
    if main_content.is_empty() && !parser.saw_markup {
        main_content = clean_main_content(response_text);
        if !main_content.is_empty() {
            method = "plain_text";
        }
    }
    if metadata
        .seen_values
        .contains(&deduplication_key(&main_content)?)
    {
        main_content = String::new();
        method = "deduplicated";
    }

    let mut sections = Vec::new();
    if !metadata.items.is_empty() {
        sections.push(format_metadata(&metadata.items));
    }
    if !main_content.is_empty() {
        sections.push(format!("## Main content\n{main_content}"));
    }
    let untruncated = sections.join("\n\n");
    let content = truncate_profile_content(&untruncated);
    let content_chars = py::char_len(&content);
    Ok(Diagnostics {
        outcome: if content.is_empty() {
            "no_extractable_content"
        } else {
            "extracted"
        },
        response_chars,
        saw_markup: parser.saw_markup,
        metadata_fields: metadata.items.into_iter().map(|(label, _)| label).collect(),
        main_content_method: method,
        main_content_chars: py::char_len(&main_content),
        prepared_content_chars: content_chars,
        truncated: content_chars < py::char_len(&untruncated),
        content,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json_case(text: &str, user: &str) -> Diagnostics {
        inspect_profile_content_with(None, text, user, &SiteIdentity::default()).unwrap()
    }

    #[test]
    fn empty_breach_and_json_paths_need_no_backend() {
        assert_eq!(json_case("  ", "").outcome, "empty_response");
        assert_eq!(
            json_case("combo_dump device_id malware_path top_passwords", "").outcome,
            "breach_artifact"
        );
        let record = r#"{"username":"dana","display_name":"Dana Reyes","avatar":"https://cdn.example/a.png","created_at":"2022-11-05T00:00:00.000Z"}"#;
        let result = json_case(record, "dana");
        assert_eq!(
            result.content,
            "## Profile record\n- username: dana\n- display_name: Dana Reyes"
        );
        assert_eq!(result.metadata_fields, ["username", "display_name"]);
        assert_eq!(
            json_case(r#"{"error":"Record not found"}"#, "x").outcome,
            "no_extractable_content"
        );
    }

    #[test]
    fn icon_names_do_not_join_the_page_title() {
        let icons = "<svg><title>bellicon</title></svg><svg><title>bolticon</title></svg>";
        for page in [
            format!("<title>Erik</title>{icons}"),
            format!("{icons}<title>Erik</title>"),
            "<title></title><title>Erik</title><title>Another title</title>".to_owned(),
            "<svg/><title>Erik</title>".to_owned(),
            "<svg><svg><title>inner</title></svg><title>outer</title></svg><title>Erik</title>"
                .to_owned(),
            "</svg><title>Erik</title><SVG><TITLE>bellicon</TITLE></SVG>".to_owned(),
        ] {
            let mut parser = MetadataParser::default();
            htmlparser::feed_and_close(&page, &mut parser).unwrap();
            assert_eq!(parser.title_parts.concat(), "Erik", "{page}");
        }
    }

    #[test]
    fn html_without_backend_is_unsupported() {
        assert!(matches!(
            inspect_profile_content_with(None, "<html></html>", "", &SiteIdentity::default()),
            Err(Error::Unsupported(_))
        ));
    }

    #[test]
    fn truncation_counts_code_points() {
        let text = format!("{}\n{}", "\u{e9}".repeat(17_800), "x".repeat(1000));
        let out = truncate_profile_content(&text);
        assert_eq!(py::char_len(&out), 17_800);
    }

    #[test]
    fn missing_profile_title_matches_python_ignorecase() {
        assert!(MISSING_PROFILE_TITLE.is_match("User Not Found | Example"));
        assert!(MISSING_PROFILE_TITLE.is_match("Prof\u{131}le has been deleted"));
        assert!(!MISSING_PROFILE_TITLE.is_match("Why profiles sometimes show user not found"));
    }
}
