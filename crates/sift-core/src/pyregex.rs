//! Python `re.search` semantics for the legacy manifest's `regexCheck`.
//!
//! **The bundled WMN manifest has no regexes**: its `e_string`/`m_string` are
//! plain substrings. The only patterns are `regexCheck` values in the legacy
//! `resources/data.json` (57 distinct), still loadable with `--json` and used
//! by `sherlock.py` and `calibration.py` as `re.search(pattern, username) is
//! None`. Those callers are ported later; this module is what they will use.
//!
//! The port plan named `fancy-regex`. It was not available to this build
//! (offline, not in the cargo cache), so the patterns are translated onto the
//! `regex` crate instead, which is linear-time and has no lookaround. The
//! translation is exact for what the corpus uses and *refuses* everything
//! else with [`PyRegexError::Unsupported`], so a caller falls back to Python
//! rather than getting a near-miss:
//!
//! * `$` matches at the end *or before a final newline* in Python; it becomes
//!   `(?:\n?\z)`. Consuming the newline is harmless only when the match ends
//!   there, so `$` is accepted only outside every group and followed by the
//!   end of the pattern or a top-level `|`. Anywhere else -- `(a$)\n` -- the
//!   pattern is refused.
//! * Patterns Python rejects are rejected ([`PyRegexError::Invalid`]) even
//!   where the regex crate would accept them: a quantifier after nothing
//!   (pattern start, `(`, `|`), after an anchor (`^*`, `$?`, `\A{2}`), or
//!   after another quantifier.
//! * `\w` is "alphanumeric per `str.isalnum`, or `_`" in Python, i.e.
//!   `[\p{L}\p{N}_]`; Rust's own `\w` adds combining marks and connector
//!   punctuation and is not used. `\d` is `\p{Nd}` in both.
//! * `{,n}` (Python: `{0,n}`) and the literal-brace rules (`{`, `{}`, `a{x}`)
//!   are rewritten; every literal ASCII punctuation character is emitted as
//!   `\x{..}`, so Rust's extra class operators (`&&`, `--`, `~~`) and nested
//!   classes can never be triggered by a Python-literal character.
//! * Lookaround has no general translation. The six lookaround patterns in
//!   the corpus are rewritten by hand in [`LOOKAROUND_REWRITES`] as an AND of
//!   patterns that must match and patterns that must not; parity tests on
//!   both sides check them against Python.
//!
//! Unicode version: CPython 3.13 classifies by Unicode 15.1, the `regex` crate
//! by its own (newer) tables, so a code point assigned after 15.1 can match
//! `\w` here and not in Python. Nothing else differs.

use regex::Regex;

/// A pattern this module will not translate, or one Python itself rejects.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PyRegexError {
    /// Valid Python, but outside what is translated exactly. Use Python's `re`.
    #[error("not translatable to the regex crate: {0}")]
    Unsupported(String),
    /// Not a valid Python pattern.
    #[error("invalid pattern: {0}")]
    Invalid(String),
}

/// Lookaround patterns from the legacy manifest, rewritten as
/// `(pattern, must match all of, must match none of)`, each part in Python
/// syntax without lookaround.
pub const LOOKAROUND_REWRITES: [(&str, &[&str], &[&str]); 6] = [
    // No leading '.' or '-'.
    (
        r"^(?![.-])[a-zA-Z0-9_.-]{3,20}$",
        &[r"^[a-zA-Z0-9_.-]{3,20}$"],
        &[r"^[.-]"],
    ),
    // GitHub: every '-' is followed by an alphanumeric, so no "--" and no
    // trailing '-'; the repetition counts every character after the first.
    (
        r"^[a-zA-Z0-9](?:[a-zA-Z0-9]|-(?=[a-zA-Z0-9])){0,38}$",
        &[r"^[a-zA-Z0-9][a-zA-Z0-9-]{0,38}$"],
        &[r"--", r"-$"],
    ),
    (
        r"^(?!-)[a-zA-Z0-9_.-]{2,255}(?<!\.)$",
        &[r"^[a-zA-Z0-9_.-]{2,255}$"],
        &[r"^-", r"\.$"],
    ),
    (
        r"^(?!-)[a-zA-Z0-9-]{3,}(?<!-)$",
        &[r"^[a-zA-Z0-9-]{3,}$"],
        &[r"^-", r"-$"],
    ),
    // Any run of non-newline characters, none of them '.'.
    (r"^((?!\.).)*$", &[r"^[^.\n]*$"], &[]),
    (
        r"^(?! )[\w -]{1,12}(?<! )$",
        &[r"^[\w -]{1,12}$"],
        &[r"^ ", r" $"],
    ),
];

/// A compiled Python pattern, for `re.search(pattern, text) is not None`.
#[derive(Debug, Clone)]
pub struct PyRegex {
    must: Vec<Regex>,
    must_not: Vec<Regex>,
}

impl PyRegex {
    /// Translate and compile a Python pattern.
    pub fn new(pattern: &str) -> Result<Self, PyRegexError> {
        let (must, must_not): (Vec<&str>, Vec<&str>) = match LOOKAROUND_REWRITES
            .iter()
            .find(|(original, _, _)| *original == pattern)
        {
            Some((_, must, must_not)) => (must.to_vec(), must_not.to_vec()),
            None => (vec![pattern], Vec::new()),
        };
        let compile = |patterns: Vec<&str>| -> Result<Vec<Regex>, PyRegexError> {
            patterns
                .into_iter()
                .map(|p| {
                    let translated = translate(p)?;
                    Regex::new(&translated).map_err(|error| {
                        PyRegexError::Unsupported(format!(
                            "regex crate refused {translated:?}: {error}"
                        ))
                    })
                })
                .collect()
        };
        Ok(Self {
            must: compile(must)?,
            must_not: compile(must_not)?,
        })
    }

    /// Whether `re.search(pattern, text)` would find a match.
    pub fn search(&self, text: &str) -> bool {
        self.must.iter().all(|re| re.is_match(text))
            && !self.must_not.iter().any(|re| re.is_match(text))
    }
}

const WORD_CLASS_BODY: &str = r"\p{L}\p{N}_";

fn literal(out: &mut String, c: char) {
    if c.is_ascii_alphanumeric() || !c.is_ascii() {
        out.push(c);
    } else {
        out.push_str(&format!("\\x{{{:X}}}", u32::from(c)));
    }
}

fn unsupported(what: impl Into<String>) -> PyRegexError {
    PyRegexError::Unsupported(what.into())
}

/// A character-class member, as `re._parser` reads it.
enum ClassItem {
    Char(char),
    Range(char, char),
    Word,
    Digit,
}

/// The escape after a backslash inside a class.
fn class_escape(c: char) -> Result<ClassItem, PyRegexError> {
    Ok(match c {
        'w' => ClassItem::Word,
        'd' => ClassItem::Digit,
        'n' => ClassItem::Char('\n'),
        't' => ClassItem::Char('\t'),
        'r' => ClassItem::Char('\r'),
        'f' => ClassItem::Char('\u{0c}'),
        'v' => ClassItem::Char('\u{0b}'),
        'a' => ClassItem::Char('\u{07}'),
        c if !c.is_ascii() || c.is_ascii_punctuation() => ClassItem::Char(c),
        c => return Err(unsupported(format!("class escape \\{c}"))),
    })
}

fn translate_class(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
    out: &mut String,
) -> Result<(), PyRegexError> {
    let negate = chars.next_if_eq(&'^').is_some();
    let mut items: Vec<ClassItem> = Vec::new();
    loop {
        let this = chars
            .next()
            .ok_or_else(|| PyRegexError::Invalid("unterminated character set".into()))?;
        if this == ']' && !items.is_empty() {
            break;
        }
        let code1 = if this == '\\' {
            let escaped = chars
                .next()
                .ok_or_else(|| PyRegexError::Invalid("bad escape (end of pattern)".into()))?;
            class_escape(escaped)?
        } else {
            ClassItem::Char(this)
        };
        if chars.next_if_eq(&'-').is_some() {
            let that = chars
                .next()
                .ok_or_else(|| PyRegexError::Invalid("unterminated character set".into()))?;
            if that == ']' {
                items.push(code1);
                items.push(ClassItem::Char('-'));
                break;
            }
            let code2 = if that == '\\' {
                let escaped = chars
                    .next()
                    .ok_or_else(|| PyRegexError::Invalid("bad escape (end of pattern)".into()))?;
                class_escape(escaped)?
            } else {
                ClassItem::Char(that)
            };
            match (code1, code2) {
                (ClassItem::Char(lo), ClassItem::Char(hi)) if lo <= hi => {
                    items.push(ClassItem::Range(lo, hi));
                }
                (ClassItem::Char(_), ClassItem::Char(_)) => {
                    return Err(PyRegexError::Invalid("bad character range".into()));
                }
                _ => return Err(PyRegexError::Invalid("bad character range".into())),
            }
        } else {
            items.push(code1);
        }
    }

    out.push('[');
    if negate {
        out.push('^');
    }
    for item in items {
        match item {
            ClassItem::Char(c) => out.push_str(&format!("\\x{{{:X}}}", u32::from(c))),
            ClassItem::Range(lo, hi) => out.push_str(&format!(
                "\\x{{{:X}}}-\\x{{{:X}}}",
                u32::from(lo),
                u32::from(hi)
            )),
            ClassItem::Word => out.push_str(WORD_CLASS_BODY),
            ClassItem::Digit => out.push_str(r"\p{Nd}"),
        }
    }
    out.push(']');
    Ok(())
}

/// `{m,n}` after `{`, as Python reads it: `Some((min, max))` for a valid
/// quantifier (consumed), `None` when the brace is a literal (nothing
/// consumed).
fn parse_braces(
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Option<(String, Option<String>)> {
    let mut probe = chars.clone();
    if probe.peek() == Some(&'}') {
        return None;
    }
    let mut lo = String::new();
    while let Some(d) = probe.next_if(char::is_ascii_digit) {
        lo.push(d);
    }
    let hi = if probe.next_if_eq(&',').is_some() {
        let mut hi = String::new();
        while let Some(d) = probe.next_if(char::is_ascii_digit) {
            hi.push(d);
        }
        Some(hi)
    } else {
        Some(lo.clone())
    };
    probe.next_if_eq(&'}')?;
    *chars = probe;
    let min = if lo.is_empty() { "0".to_owned() } else { lo };
    let max = hi.filter(|hi| !hi.is_empty());
    Some((min, max))
}

/// What the previous item was, which decides whether a quantifier may follow.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prev {
    /// Nothing: pattern start, just after a group opens, or just after `|`.
    /// Python: "nothing to repeat".
    Nothing,
    /// A zero-width assertion (`^`, `$`, `\A`, `\Z`). Python: "nothing to
    /// repeat" -- while the regex crate would happily repeat it.
    Anchor,
    /// Something repeatable.
    Atom,
    /// A quantifier. Python: "multiple repeat".
    Quantifier,
}

fn check_repeatable(prev: Prev) -> Result<(), PyRegexError> {
    match prev {
        Prev::Atom => Ok(()),
        Prev::Nothing | Prev::Anchor => Err(PyRegexError::Invalid("nothing to repeat".into())),
        Prev::Quantifier => Err(PyRegexError::Invalid("multiple repeat".into())),
    }
}

/// Whether a quantifier starts here (`*`, `+`, `?`, or a valid `{m,n}`).
fn quantifier_next(chars: &std::iter::Peekable<std::str::Chars<'_>>) -> bool {
    let mut probe = chars.clone();
    match probe.peek() {
        Some('*' | '+' | '?') => true,
        Some('{') => {
            probe.next();
            parse_braces(&mut probe).is_some()
        }
        _ => false,
    }
}

/// Python pattern -> `regex` crate pattern, or why not.
pub fn translate(pattern: &str) -> Result<String, PyRegexError> {
    let mut out = String::with_capacity(pattern.len() * 2);
    let mut chars = pattern.chars().peekable();
    let mut prev = Prev::Nothing;
    // Group nesting depth, so `$` can be proven to end the whole match.
    let mut depth = 0usize;

    while let Some(c) = chars.next() {
        let mut quantifier = false;
        // Every arm that emits a repeatable item leaves this as Atom.
        let mut next_prev = Prev::Atom;
        match c {
            '\\' => {
                let escaped = chars
                    .next()
                    .ok_or_else(|| PyRegexError::Invalid("bad escape (end of pattern)".into()))?;
                match escaped {
                    'w' => out.push_str(&format!("[{WORD_CLASS_BODY}]")),
                    'W' => out.push_str(&format!("[^{WORD_CLASS_BODY}]")),
                    'd' => out.push_str(r"\p{Nd}"),
                    'D' => out.push_str(r"\P{Nd}"),
                    'A' => {
                        out.push_str(r"\A");
                        next_prev = Prev::Anchor;
                    }
                    'Z' => {
                        out.push_str(r"\z");
                        next_prev = Prev::Anchor;
                    }
                    'n' => out.push_str(r"\n"),
                    't' => out.push_str(r"\t"),
                    'r' => out.push_str(r"\r"),
                    'f' => out.push_str(r"\f"),
                    'v' => out.push_str(r"\v"),
                    'a' => out.push_str(r"\x07"),
                    c if !c.is_ascii() || c.is_ascii_punctuation() => literal(&mut out, c),
                    c => return Err(unsupported(format!("escape \\{c}"))),
                }
            }
            '[' => translate_class(&mut chars, &mut out)?,
            '(' => {
                if chars.next_if_eq(&'?').is_some() {
                    match chars.next() {
                        Some(':') => out.push_str("(?:"),
                        Some('P') if chars.next_if_eq(&'<').is_some() => {
                            let mut name = String::new();
                            while let Some(n) = chars.next_if(|&n| n != '>') {
                                name.push(n);
                            }
                            if chars.next_if_eq(&'>').is_none()
                                || name.is_empty()
                                || !name.chars().all(|n| n.is_ascii_alphanumeric() || n == '_')
                            {
                                return Err(unsupported("group name"));
                            }
                            out.push_str(&format!("(?P<{name}>"));
                        }
                        Some('=' | '!') => return Err(unsupported("lookahead")),
                        Some('<') => return Err(unsupported("lookbehind")),
                        other => return Err(unsupported(format!("group syntax (?{other:?}"))),
                    }
                } else {
                    out.push('(');
                }
                depth += 1;
                next_prev = Prev::Nothing;
            }
            ')' => {
                depth = depth
                    .checked_sub(1)
                    .ok_or_else(|| PyRegexError::Invalid("unbalanced parenthesis".into()))?;
                out.push(')');
            }
            '|' => {
                out.push('|');
                next_prev = Prev::Nothing;
            }
            '^' => {
                out.push_str(r"\A");
                next_prev = Prev::Anchor;
            }
            '$' => {
                // `(?:\n?\z)` consumes the final newline Python's `$` only
                // looks at. That is invisible to a yes/no search only when
                // the match ends right here: `$` at depth 0, followed by the
                // end of the pattern or the `|` of the next top-level
                // branch. Inside a group, `(a$)\n` would need the newline
                // again, so any other position is refused.
                if quantifier_next(&chars) {
                    return Err(PyRegexError::Invalid("nothing to repeat".into()));
                }
                if depth != 0 || chars.peek().is_some_and(|&next| next != '|') {
                    return Err(unsupported("'$' that does not end the match"));
                }
                out.push_str(r"(?:\n?\z)");
                next_prev = Prev::Anchor;
            }
            '.' => out.push('.'),
            '*' | '+' | '?' => {
                check_repeatable(prev)?;
                out.push(c);
                quantifier = true;
            }
            '{' => match parse_braces(&mut chars) {
                Some((min, max)) => {
                    check_repeatable(prev)?;
                    match max {
                        Some(max) => out.push_str(&format!("{{{min},{max}}}")),
                        None => out.push_str(&format!("{{{min},}}")),
                    }
                    quantifier = true;
                }
                None => literal(&mut out, '{'),
            },
            c => literal(&mut out, c),
        }
        if quantifier {
            if chars.next_if_eq(&'?').is_some() {
                out.push('?');
            } else if chars.peek() == Some(&'+') {
                return Err(unsupported("possessive quantifier"));
            }
            next_prev = Prev::Quantifier;
        }
        prev = next_prev;
    }
    if depth != 0 {
        return Err(PyRegexError::Invalid(
            "missing ), unterminated subpattern".into(),
        ));
    }
    Ok(out)
}

/// `re.search(pattern, text) is not None`, compiling on every call. Prefer
/// [`PyRegex`] when a pattern is reused.
pub fn search(pattern: &str, text: &str) -> Result<bool, PyRegexError> {
    Ok(PyRegex::new(pattern)?.search(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, text: &str) -> bool {
        search(pattern, text).unwrap_or_else(|e| panic!("{pattern}: {e}"))
    }

    #[test]
    fn dollar_matches_before_a_final_newline() {
        assert!(matches("^[a-z]+$", "abc\n"));
        assert!(!matches("^[a-z]+$", "abc\n\n"));
        assert!(!matches("^[a-z]+$", "ab c"));
    }

    #[test]
    fn python_class_and_brace_rules() {
        assert!(matches(r"^[\w-]{,34}$", ""));
        assert!(matches(r"^[\w-]{,34}$", "é-x"));
        assert!(!matches(r"^[\w-]{,34}$", "a.b"));
        // `9-_`: the range ends at 9, then '-' and '_' are literals.
        assert!(matches("^[a-zA-Z0-9-_]{1,30}$", "a-_"));
        assert!(matches("^a{x}$", "a{x}"));
        assert!(matches("^a{}$", "a{}"));
        assert!(matches(r#"^[^\/:*?"<>|@]{3,50}$"#, "abc"));
        assert!(!matches(r#"^[^\/:*?"<>|@]{3,50}$"#, "a/c"));
    }

    #[test]
    fn word_class_is_pythons() {
        // Superscript two is numeric (No): \w in Python, not in Rust's \w.
        assert!(matches(r"^\w$", "²"));
        // A combining mark is in Rust's \w, never in Python's.
        assert!(!matches(r"^\w$", "\u{301}"));
    }

    #[test]
    fn lookaround_rewrites() {
        let github = r"^[a-zA-Z0-9](?:[a-zA-Z0-9]|-(?=[a-zA-Z0-9])){0,38}$";
        assert!(matches(github, "a-b-c"));
        assert!(!matches(github, "a--b"));
        assert!(!matches(github, "ab-"));
        assert!(!matches(github, "-ab"));
        assert!(matches(r"^((?!\.).)*$", "abc\n"));
        assert!(!matches(r"^((?!\.).)*$", "a.c"));
    }

    #[test]
    fn dollar_that_does_not_end_the_match_is_refused() {
        // Python: True on "a\n" for all three; consuming the newline in the
        // translation would make them False.
        for pattern in [r"(a$)\n", r"(a$|b)\n", r"(?:a$)[\n]", r"a$|(b$)"] {
            assert!(
                matches!(search(pattern, "a\n"), Err(PyRegexError::Unsupported(_))),
                "{pattern}"
            );
        }
        // Top-level branch ends are provably fine.
        assert!(matches("a$|b$", "b\n"));
        assert!(!matches("a$|b$", "c\n"));
    }

    #[test]
    fn nothing_to_repeat_is_rejected_like_python() {
        let rejected = [
            r"^*a", r"$*", r"^+", r"^?", r"^{2}", r"\A*", r"\Z?", r"*a", r"(*a)", r"a|*b", r"{2}a",
            r"x|{2}", r"(?:*a)", r"a{2}{3}",
        ];
        for pattern in rejected {
            assert!(
                matches!(search(pattern, "a"), Err(PyRegexError::Invalid(_))),
                "{pattern}: {:?}",
                search(pattern, "a")
            );
        }
        // Python accepts these, and so does the translation.
        for pattern in [
            r"(?:)*", r"()*", r"(?:^a)*", r"(?:a*)*", r"(^a)*", r"a{2}?", r"^{",
        ] {
            assert!(search(pattern, "a").is_ok(), "{pattern}");
        }
    }

    #[test]
    fn untranslatable_patterns_are_refused() {
        assert!(matches!(
            search(r"(?=a)", "a"),
            Err(PyRegexError::Unsupported(_))
        ));
        assert!(matches!(
            search(r"\bword", "a"),
            Err(PyRegexError::Unsupported(_))
        ));
        assert!(matches!(
            search(r"a$b", "a"),
            Err(PyRegexError::Unsupported(_))
        ));
        assert!(matches!(
            search(r"a++", "a"),
            Err(PyRegexError::Unsupported(_))
        ));
        assert!(matches!(search(r"a**", "a"), Err(PyRegexError::Invalid(_))));
        assert!(matches!(
            search(r"[z-a]", "a"),
            Err(PyRegexError::Invalid(_))
        ));
    }
}
