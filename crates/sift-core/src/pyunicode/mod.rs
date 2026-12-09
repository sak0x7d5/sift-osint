//! CPython's string semantics, where Rust's std differs from them.
//!
//! The Python side compares, groups and stores strings produced by
//! `str.casefold`, `str.split()`, `str.strip()`, `str.isdigit` and `repr`. A
//! port that used Rust's nearest equivalents would agree on ASCII and drift on
//! everything else: std has no case folding at all (`to_lowercase` keeps `ß`,
//! which `casefold` turns into `ss`), `char::is_whitespace` omits the four
//! information separators U+001C..U+001F that `str.split()` splits on, and
//! `char::is_numeric` is wider than `str.isdigit`. Two anchors that Python
//! treats as one would then become two.
//!
//! So the tables are read out of CPython itself (`tools/gen_pyunicode.py`) and
//! these functions only look them up. [`tables::UNICODE_VERSION`] records
//! which Unicode version that was.

#[rustfmt::skip]
mod tables;

pub use tables::UNICODE_VERSION;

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

/// `str.casefold()`.
pub fn casefold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
            continue;
        }
        match tables::CASEFOLD.binary_search_by_key(&u32::from(c), |&(cp, _)| cp) {
            Ok(index) => out.push_str(tables::CASEFOLD[index].1),
            Err(_) => out.push(c),
        }
    }
    out
}

/// `char.isdigit()` for one character.
pub fn is_digit(c: char) -> bool {
    in_ranges(tables::DIGIT, c)
}

/// `char.isspace()` for one character: what `str.split()` splits on.
pub fn is_space(c: char) -> bool {
    in_ranges(tables::WHITESPACE, c)
}

/// `char.isprintable()` for one character.
pub fn is_printable(c: char) -> bool {
    in_ranges(tables::PRINTABLE, c)
}

/// Whether NFKC turns `c` into text containing one of `/?#@:`, which is what
/// `urllib.parse` refuses to accept in a netloc.
pub fn is_nfkc_netloc_hazard(c: char) -> bool {
    in_ranges(tables::NFKC_NETLOC_HAZARD, c)
}

/// `str.strip()` with no argument.
pub fn strip(text: &str) -> &str {
    text.trim_matches(is_space)
}

/// `" ".join(text.split())`: runs of Python whitespace collapsed to one space,
/// with none at either end.
pub fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split(is_space).filter(|word| !word.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

/// `str.splitlines()`: splits on every line boundary Python recognises, which
/// is more than `\n` and `\r\n`.
pub fn splitlines(text: &str) -> Vec<&str> {
    let is_break = |c: char| {
        matches!(
            c,
            '\n' | '\r'
                | '\u{0b}'
                | '\u{0c}'
                | '\u{1c}'
                | '\u{1d}'
                | '\u{1e}'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        )
    };
    let mut lines = Vec::new();
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((index, c)) = chars.next() {
        if !is_break(c) {
            continue;
        }
        lines.push(&text[start..index]);
        let mut end = index + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|&(_, next)| next == '\n') {
            chars.next();
            end += 1;
        }
        start = end;
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// `repr(text)` for a `str`: the quoting and escaping CPython applies.
///
/// Error messages built with `{value!r}` reach the user verbatim, so the quote
/// choice and every escape must match.
pub fn repr(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::with_capacity(text.len() + 2);
    out.push(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if u32::from(c) < 0x20 || u32::from(c) == 0x7F => {
                out.push_str(&format!("\\x{:02x}", u32::from(c)));
            }
            c if c.is_ascii() || is_printable(c) => out.push(c),
            c => {
                let cp = u32::from(c);
                if cp <= 0xFF {
                    out.push_str(&format!("\\x{cp:02x}"));
                } else if cp <= 0xFFFF {
                    out.push_str(&format!("\\u{cp:04x}"));
                } else {
                    out.push_str(&format!("\\U{cp:08x}"));
                }
            }
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casefold_goes_beyond_lowercase() {
        assert_eq!(casefold("Straße"), "strasse");
        assert_eq!(casefold("ΣΑΣ"), "σασ");
        assert_eq!(casefold("ﬁ"), "fi");
        assert_eq!(casefold("ABC"), "abc");
    }

    #[test]
    fn whitespace_includes_the_information_separators() {
        assert!(is_space('\u{1c}'));
        assert!(!'\u{1c}'.is_whitespace());
        assert_eq!(collapse_whitespace("  a \u{1f} b\u{3000}c  "), "a b c");
        assert_eq!(strip("\u{85} x \n"), "x");
    }

    #[test]
    fn isdigit_covers_superscripts_but_not_fractions() {
        assert!(is_digit('7'));
        assert!(is_digit('²'));
        assert!(is_digit('٣'));
        assert!(!is_digit('½'));
    }

    #[test]
    fn repr_matches_cpython() {
        assert_eq!(repr("trusted"), "'trusted'");
        assert_eq!(repr("it's"), "\"it's\"");
        assert_eq!(repr("a'b\"c"), "'a\\'b\"c'");
        assert_eq!(repr("tab\tnul\0"), "'tab\\tnul\\x00'");
        assert_eq!(repr("é\u{200b}\u{a0}"), "'é\\u200b\\xa0'");
    }
}
