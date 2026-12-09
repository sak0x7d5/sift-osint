//! The CPython semantics `content_extraction.py` relies on that neither std
//! nor sift-core provides: `str.isalnum`, `html.unescape`, `str.rstrip` /
//! `lstrip`, code-point lengths and slices, and regex classes that match what
//! Python's `re` means by `\s`, `\d` and IGNORECASE letters.
//!
//! Lengths and slice positions in the Python module are code points, never
//! bytes, and they are observable: `response_chars`, the 18,000-character cap
//! and the 500-character newline window all reach the caller.

use std::borrow::Cow;

use sift_core::pyunicode;

use crate::Error;
use crate::pytables;

fn in_ranges(ranges: &[(u32, u32)], c: char) -> bool {
    let cp = u32::from(c);
    ranges
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                std::cmp::Ordering::Less
            } else if lo > cp {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

/// `c.isalnum()`.
pub(crate) fn is_alnum(c: char) -> bool {
    in_ranges(pytables::ALNUM, c)
}

/// Python `re`'s `\w` on a str pattern: `isalnum()` or `_`.
pub(crate) fn is_word(c: char) -> bool {
    c == '_' || is_alnum(c)
}

/// `c.isspace()`, which is also what `re`'s `\s` matches.
pub(crate) fn is_space(c: char) -> bool {
    pyunicode::is_space(c)
}

/// `str.strip()`.
pub(crate) fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `str.rstrip()`.
pub(crate) fn rstrip(text: &str) -> &str {
    text.trim_end_matches(is_space)
}

/// `str.lstrip()`.
pub(crate) fn lstrip(text: &str) -> &str {
    text.trim_start_matches(is_space)
}

/// `str.casefold()`.
pub(crate) fn casefold(text: &str) -> String {
    pyunicode::casefold(text)
}

/// `str.lower()`. Rust's full lowercase mapping is the same Unicode mapping,
/// final-sigma rule included; it is only used on tag and attribute names.
pub(crate) fn lower(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        text.to_lowercase()
    }
}

/// `" ".join(text.split())`.
pub(crate) fn collapse_whitespace(text: &str) -> String {
    pyunicode::collapse_whitespace(text)
}

/// `text.splitlines()`.
pub(crate) fn splitlines(text: &str) -> Vec<&str> {
    pyunicode::splitlines(text)
}

/// `len(text)`.
pub(crate) fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// The byte offset of code point `index`, or `text.len()` past the end.
pub(crate) fn byte_offset(text: &str, index: usize) -> usize {
    text.char_indices()
        .nth(index)
        .map_or(text.len(), |(offset, _)| offset)
}

/// `[class]` for Python `re`'s `\s`.
pub(crate) fn re_space() -> String {
    format!("[{}]", pytables::RE_SPACE)
}

/// `[^class]` for Python `re`'s `\S`.
pub(crate) fn re_non_space() -> String {
    format!("[^{}]", pytables::RE_SPACE)
}

/// `[class]` for Python `re`'s `\d`.
pub(crate) fn re_digit() -> String {
    format!("[{}]", pytables::RE_DIGIT)
}

/// `[class]` for Python `(?i)[0-9a-f]`.
pub(crate) fn re_hex_ci() -> String {
    format!("[{}]", pytables::RE_HEX_CI)
}

/// `word` matched the way Python `re.IGNORECASE` matches it: each ASCII
/// letter becomes the class of every character Python folds onto it (so `i`
/// also takes U+0130 and U+0131, `s` takes U+017F, `k` takes U+212A).
/// Anything else is escaped literally.
pub(crate) fn re_ci(word: &str) -> String {
    let mut out = String::new();
    for c in word.chars() {
        if c.is_ascii_alphabetic() {
            let index = usize::from(c.to_ascii_lowercase() as u8 - b'a');
            out.push('[');
            out.push_str(pytables::RE_LETTER_CI[index]);
            out.push(']');
        } else {
            out.push_str(&regex::escape(&c.to_string()));
        }
    }
    out
}

// --- html.unescape ---------------------------------------------------------

fn html5(name: &str) -> Option<&'static str> {
    pytables::HTML5
        .binary_search_by(|(key, _)| (*key).cmp(name))
        .ok()
        .map(|index| pytables::HTML5[index].1)
}

/// Whether `name` is a key of `html.entities.html5`.
pub(crate) fn is_html5_entity(name: &str) -> bool {
    html5(name).is_some()
}

/// CPython's `sys.int_info.default_max_str_digits`.
const MAX_STR_DIGITS: usize = 4300;

fn invalid_charref(num: u64) -> Option<&'static str> {
    Some(match num {
        0x00 => "\u{fffd}",
        0x0d => "\r",
        0x80 => "\u{20ac}",
        0x81 => "\u{81}",
        0x82 => "\u{201a}",
        0x83 => "\u{0192}",
        0x84 => "\u{201e}",
        0x85 => "\u{2026}",
        0x86 => "\u{2020}",
        0x87 => "\u{2021}",
        0x88 => "\u{02c6}",
        0x89 => "\u{2030}",
        0x8a => "\u{0160}",
        0x8b => "\u{2039}",
        0x8c => "\u{0152}",
        0x8d => "\u{8d}",
        0x8e => "\u{017d}",
        0x8f => "\u{8f}",
        0x90 => "\u{90}",
        0x91 => "\u{2018}",
        0x92 => "\u{2019}",
        0x93 => "\u{201c}",
        0x94 => "\u{201d}",
        0x95 => "\u{2022}",
        0x96 => "\u{2013}",
        0x97 => "\u{2014}",
        0x98 => "\u{02dc}",
        0x99 => "\u{2122}",
        0x9a => "\u{0161}",
        0x9b => "\u{203a}",
        0x9c => "\u{0153}",
        0x9d => "\u{9d}",
        0x9e => "\u{017e}",
        0x9f => "\u{0178}",
        _ => return None,
    })
}

fn is_invalid_codepoint(num: u64) -> bool {
    matches!(num, 0x1..=0x8 | 0xb | 0xe..=0x1f | 0x7f..=0x9f | 0xfdd0..=0xfdef)
        || (num <= 0x10_ffff && (num & 0xfffe) == 0xfffe)
}

fn numeric_charref(num: u64, out: &mut String) {
    if let Some(text) = invalid_charref(num) {
        out.push_str(text);
    } else if (0xd800..=0xdfff).contains(&num) || num > 0x10_ffff {
        out.push('\u{fffd}');
    } else if is_invalid_codepoint(num) {
        // Python returns '' for these.
    } else if let Some(c) = u32::try_from(num).ok().and_then(char::from_u32) {
        out.push(c);
    }
}

fn saturating_parse(digits: &str, radix: u32) -> u64 {
    digits.chars().fold(0_u64, |value, c| {
        value
            .saturating_mul(u64::from(radix))
            .saturating_add(u64::from(c.to_digit(radix).unwrap_or(0)))
    })
}

fn int_limit_error(digits: usize) -> Error {
    Error::Value(format!(
        "Exceeds the limit ({MAX_STR_DIGITS} digits) for integer string conversion: \
         value has {digits} digits; use sys.set_int_max_str_digits() to increase the limit"
    ))
}

/// `html.unescape(s)`: the HTML5 rules for valid and invalid references.
///
/// Fails only where Python raises: a decimal reference longer than the
/// interpreter's 4300-digit int conversion limit.
pub(crate) fn unescape(s: &str) -> Result<Cow<'_, str>, Error> {
    if !s.contains('&') {
        return Ok(Cow::Borrowed(s));
    }
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    let mut pos = 0;
    while let Some(found) = memchr::memchr(b'&', &bytes[pos..]) {
        let amp = pos + found;
        let after = amp + 1;
        // `&(#[0-9]+;?|#[xX][0-9a-fA-F]+;?|[^\t\n\f <&#;]{1,32};?)`
        let mut end = None;
        if bytes.get(after) == Some(&b'#') {
            let digits = bytes[after + 1..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if digits > 0 {
                let stop = after + 1 + digits;
                if digits > MAX_STR_DIGITS {
                    return Err(int_limit_error(digits));
                }
                out.push_str(&s[last..amp]);
                numeric_charref(saturating_parse(&s[after + 1..stop], 10), &mut out);
                end = Some(stop + usize::from(bytes.get(stop) == Some(&b';')));
            } else if matches!(bytes.get(after + 1), Some(b'x' | b'X')) {
                let digits = bytes[after + 2..]
                    .iter()
                    .take_while(|b| b.is_ascii_hexdigit())
                    .count();
                if digits > 0 {
                    let stop = after + 2 + digits;
                    out.push_str(&s[last..amp]);
                    numeric_charref(saturating_parse(&s[after + 2..stop], 16), &mut out);
                    end = Some(stop + usize::from(bytes.get(stop) == Some(&b';')));
                }
            }
        } else {
            let mut count = 0;
            let mut stop = after;
            for (offset, c) in s[after..].char_indices() {
                if count == 32 || matches!(c, '\t' | '\n' | '\x0c' | ' ' | '<' | '&' | '#' | ';') {
                    break;
                }
                count += 1;
                stop = after + offset + c.len_utf8();
            }
            if count > 0 {
                let stop = stop + usize::from(bytes.get(stop) == Some(&b';'));
                let name = &s[after..stop];
                out.push_str(&s[last..amp]);
                push_named(name, &mut out);
                end = Some(stop);
            }
        }
        match end {
            Some(stop) => {
                last = stop;
                pos = stop;
            }
            None => pos = after,
        }
    }
    out.push_str(&s[last..]);
    Ok(Cow::Owned(out))
}

fn push_named(name: &str, out: &mut String) {
    if let Some(value) = html5(name) {
        out.push_str(value);
        return;
    }
    // `for x in range(len(s)-1, 1, -1): if s[:x] in _html5`
    let boundaries: Vec<usize> = name.char_indices().map(|(offset, _)| offset).collect();
    for x in (2..boundaries.len()).rev() {
        let (prefix, rest) = name.split_at(boundaries[x]);
        if let Some(value) = html5(prefix) {
            out.push_str(value);
            out.push_str(rest);
            return;
        }
    }
    out.push('&');
    out.push_str(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unescape_follows_html5_rules() {
        let cases = [
            ("a &amp; b", "a & b"),
            ("&ampx", "&x"),
            ("&notit;", "\u{ac}it;"),
            ("&#0;", "\u{fffd}"),
            ("&#x80;", "\u{20ac}"),
            ("&#1;", ""),
            ("&#xD800;", "\u{fffd}"),
            ("&#99999999999999999999;", "\u{fffd}"),
            ("&#;", "&#;"),
            ("&#x;", "&#x;"),
            ("&;", "&;"),
            ("&bogus;", "&bogus;"),
            ("&lt", "<"),
            ("&#65&#66", "AB"),
        ];
        for (input, expected) in cases {
            assert_eq!(unescape(input).unwrap(), expected, "{input:?}");
        }
    }

    #[test]
    fn unescape_refuses_what_python_int_refuses() {
        let long = format!("&#{};", "1".repeat(4301));
        assert!(matches!(unescape(&long), Err(Error::Value(_))));
        let ok = format!("&#{};", "0".repeat(4300));
        assert_eq!(unescape(&ok).unwrap(), "\u{fffd}");
    }

    #[test]
    fn ignorecase_letters_match_python() {
        let pattern = regex::Regex::new(&format!(r"\A{}\z", re_ci("is"))).unwrap();
        assert!(pattern.is_match("\u{131}\u{17f}"));
        assert!(pattern.is_match("\u{130}S"));
        assert!(!pattern.is_match("ix"));
    }
}
