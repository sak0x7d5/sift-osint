//! The few CPython string predicates the sanitiser needs that neither
//! `sift-core` nor `sift-extract` exports.
//!
//! APPROXIMATION, stated plainly: `str.isalpha` is "General_Category is a
//! letter" and `str.isalnum` adds the characters with a numeric type. These
//! use the regex crate's `\p{L}` and `\p{L}|\p{N}`, which agree with CPython
//! on every letter and on Nd/Nl/No digits; they can differ only on the rare
//! code points whose Numeric_Type is set while their category is not N*.
//! `sift-extract` holds CPython's exact `isalnum` table but keeps it
//! crate-private; exporting it (or moving it to `sift-core::pyunicode`)
//! would make this exact. Nothing hashed depends on these.

use std::sync::LazyLock;

use regex::Regex;
use sift_core::pyunicode;

static NOT_ALNUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").expect("valid regex"));
static ALPHA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{L}").expect("valid regex"));

/// `"".join(c for c in value.casefold() if c.isalnum())`.
pub(crate) fn identity_token(value: &str) -> String {
    NOT_ALNUM
        .replace_all(&pyunicode::casefold(value), "")
        .into_owned()
}

/// `any(c.isalpha() for c in value)`.
pub(crate) fn has_alpha(value: &str) -> bool {
    ALPHA.is_match(value)
}

/// `str.strip()`.
pub(crate) fn strip(value: &str) -> &str {
    pyunicode::strip(value)
}

/// `" ".join(value.split())`.
pub(crate) fn collapse(value: &str) -> String {
    pyunicode::collapse_whitespace(value)
}

/// `len(value.split())`.
pub(crate) fn word_count(value: &str) -> usize {
    value
        .split(pyunicode::is_space)
        .filter(|word| !word.is_empty())
        .count()
}

/// `str.strip(chars)`.
pub(crate) fn strip_chars<'a>(value: &'a str, chars: &str) -> &'a str {
    value.trim_matches(|c| chars.contains(c))
}

/// Python `len()` of a str.
pub(crate) fn char_len(value: &str) -> usize {
    value.chars().count()
}
