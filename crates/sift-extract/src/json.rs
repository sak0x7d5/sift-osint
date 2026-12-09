//! `json.loads` as CPython's C decoder reads a document, kept to what
//! `content_extraction.py` observes: which values are strings, which are
//! truthy, and the key order of every object.
//!
//! Not `serde_json`, which differs from CPython exactly where it would change
//! the answer: it refuses `NaN` and `Infinity`, refuses lone `\u` surrogates,
//! and stops at 128 levels of nesting where Python goes on to roughly 3,000.
//! Two cases are handed back to Python rather than modelled
//! ([`crate::Error::Unsupported`]): a lone surrogate, which a Rust `String` cannot
//! hold, and nesting deeper than [`MAX_DEPTH`], because the depth at which
//! Python raises `RecursionError` depends on its own call stack.

use indexmap::IndexMap;

/// Deeper than this, Python decides (it measured ~2,995 from a worker thread).
pub(crate) const MAX_DEPTH: usize = 1000;

/// `sys.int_info.default_max_str_digits`.
const MAX_STR_DIGITS: usize = 4300;

/// A decoded JSON value, reduced to what the extractor reads.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Null,
    Bool(bool),
    /// An int or float; `true` when Python would find it truthy.
    Number(bool),
    Str(String),
    List(Vec<Value>),
    /// A dict: keys in first-insertion order, a repeated key replacing the
    /// value in place, as `dict.__setitem__` does.
    Dict(IndexMap<String, Value>),
}

impl Value {
    /// `bool(value)`.
    pub(crate) fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(value) | Value::Number(value) => *value,
            Value::Str(text) => !text.is_empty(),
            Value::List(items) => !items.is_empty(),
            Value::Dict(items) => !items.is_empty(),
        }
    }
}

/// Why a document did not decode.
pub(crate) enum Failure {
    /// Python raises `ValueError` (`JSONDecodeError`) or `RecursionError`
    /// here, both of which the extractor catches.
    Invalid,
    /// Python's answer cannot be modelled; let Python decide.
    Unsupported(&'static str),
}

struct Decoder<'a> {
    bytes: &'a [u8],
    text: &'a str,
    pos: usize,
}

enum Frame {
    List(Vec<Value>),
    Dict(IndexMap<String, Value>, String),
}

impl Decoder<'_> {
    fn skip_ws(&mut self) {
        while matches!(self.bytes.get(self.pos), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn literal(&mut self, word: &str) -> bool {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            true
        } else {
            false
        }
    }

    fn hex4(&self, at: usize) -> Result<u32, Failure> {
        let digits = self.text.get(at..at + 4).ok_or(Failure::Invalid)?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(Failure::Invalid);
        }
        u32::from_str_radix(digits, 16).map_err(|_| Failure::Invalid)
    }

    /// `py_scanstring` with `strict=True`; `self.pos` is just past the quote.
    fn string(&mut self) -> Result<String, Failure> {
        let mut out = String::new();
        loop {
            let start = self.pos;
            while let Some(&b) = self.bytes.get(self.pos) {
                if b == b'"' || b == b'\\' || b < 0x20 {
                    break;
                }
                self.pos += 1;
            }
            out.push_str(&self.text[start..self.pos]);
            match self.peek() {
                None => return Err(Failure::Invalid),
                Some(b'"') => {
                    self.pos += 1;
                    return Ok(out);
                }
                Some(b'\\') => {}
                Some(_) => return Err(Failure::Invalid),
            }
            let escape = self
                .bytes
                .get(self.pos + 1)
                .copied()
                .ok_or(Failure::Invalid)?;
            self.pos += 2;
            match escape {
                b'"' => out.push('"'),
                b'\\' => out.push('\\'),
                b'/' => out.push('/'),
                b'b' => out.push('\u{8}'),
                b'f' => out.push('\u{c}'),
                b'n' => out.push('\n'),
                b'r' => out.push('\r'),
                b't' => out.push('\t'),
                b'u' => {
                    let mut code = self.hex4(self.pos)?;
                    self.pos += 4;
                    if (0xd800..=0xdbff).contains(&code)
                        && self.bytes.get(self.pos) == Some(&b'\\')
                        && self.bytes.get(self.pos + 1) == Some(&b'u')
                    {
                        let low = self.hex4(self.pos + 2)?;
                        if (0xdc00..=0xdfff).contains(&low) {
                            code = 0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00);
                            self.pos += 6;
                        }
                    }
                    match char::from_u32(code) {
                        Some(c) => out.push(c),
                        None => return Err(Failure::Unsupported("lone surrogate in JSON")),
                    }
                }
                _ => return Err(Failure::Invalid),
            }
        }
    }

    /// `_match_number_unicode`: `-?(?:0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?`.
    fn number(&mut self) -> Result<Value, Failure> {
        let start = self.pos;
        let bytes = self.bytes;
        let mut idx = start;
        if bytes.get(idx) == Some(&b'-') {
            idx += 1;
        }
        let int_start = idx;
        match bytes.get(idx) {
            Some(b'1'..=b'9') => {
                idx += 1;
                while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                    idx += 1;
                }
            }
            Some(b'0') => idx += 1,
            _ => return Err(Failure::Invalid),
        }
        let int_end = idx;
        let mut is_float = false;
        if bytes.get(idx) == Some(&b'.') && bytes.get(idx + 1).is_some_and(u8::is_ascii_digit) {
            is_float = true;
            idx += 2;
            while bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                idx += 1;
            }
        }
        if matches!(bytes.get(idx), Some(b'e' | b'E')) {
            let mut exp = idx + 1;
            if matches!(bytes.get(exp), Some(b'-' | b'+')) {
                exp += 1;
            }
            if bytes.get(exp).is_some_and(u8::is_ascii_digit) {
                while bytes.get(exp).is_some_and(u8::is_ascii_digit) {
                    exp += 1;
                }
                is_float = true;
                idx = exp;
            }
        }
        self.pos = idx;
        let text = &self.text[start..idx];
        if is_float {
            // float() of a JSON float literal never fails; inf is truthy.
            let value: f64 = text.parse().map_err(|_| Failure::Invalid)?;
            Ok(Value::Number(value != 0.0))
        } else {
            if int_end - int_start > MAX_STR_DIGITS {
                // int() raises ValueError past the conversion limit.
                return Err(Failure::Invalid);
            }
            Ok(Value::Number(
                bytes[int_start..int_end].iter().any(|&b| b != b'0'),
            ))
        }
    }

    /// A scalar, or None when the next token opens a container.
    fn scalar(&mut self) -> Result<Option<Value>, Failure> {
        let Some(b) = self.peek() else {
            return Err(Failure::Invalid);
        };
        let value = match b {
            b'"' => {
                self.pos += 1;
                Value::Str(self.string()?)
            }
            b'{' | b'[' => return Ok(None),
            b'n' if self.literal("null") => Value::Null,
            b't' if self.literal("true") => Value::Bool(true),
            b'f' if self.literal("false") => Value::Bool(false),
            b'N' if self.literal("NaN") => Value::Number(true),
            b'I' if self.literal("Infinity") => Value::Number(true),
            b'-' if self.bytes[self.pos..].starts_with(b"-Infinity") => {
                self.pos += "-Infinity".len();
                Value::Number(true)
            }
            b'-' | b'0'..=b'9' => self.number()?,
            _ => return Err(Failure::Invalid),
        };
        Ok(Some(value))
    }

    /// One value, iteratively: deep documents never deepen the Rust stack.
    fn value(&mut self) -> Result<Value, Failure> {
        let mut stack: Vec<Frame> = Vec::new();
        loop {
            // Parse a value start.
            let mut value = match self.scalar()? {
                Some(value) => value,
                None => {
                    if stack.len() >= MAX_DEPTH {
                        return Err(Failure::Unsupported("JSON nested too deeply"));
                    }
                    let open = self.bytes[self.pos];
                    self.pos += 1;
                    self.skip_ws();
                    if open == b'[' {
                        if self.peek() == Some(b']') {
                            self.pos += 1;
                            Value::List(Vec::new())
                        } else {
                            stack.push(Frame::List(Vec::new()));
                            continue;
                        }
                    } else if self.peek() == Some(b'}') {
                        self.pos += 1;
                        Value::Dict(IndexMap::new())
                    } else {
                        let key = self.key()?;
                        stack.push(Frame::Dict(IndexMap::new(), key));
                        continue;
                    }
                }
            };
            // Attach the finished value to its container, closing as many
            // containers as end here.
            loop {
                let Some(frame) = stack.last_mut() else {
                    return Ok(value);
                };
                self.skip_ws();
                match frame {
                    Frame::List(items) => {
                        items.push(value);
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                self.skip_ws();
                                break;
                            }
                            Some(b']') => {
                                self.pos += 1;
                                let Some(Frame::List(items)) = stack.pop() else {
                                    return Err(Failure::Invalid);
                                };
                                value = Value::List(items);
                            }
                            _ => return Err(Failure::Invalid),
                        }
                    }
                    Frame::Dict(items, key) => {
                        items.insert(std::mem::take(key), value);
                        match self.peek() {
                            Some(b',') => {
                                self.pos += 1;
                                self.skip_ws();
                                *key = self.key()?;
                                break;
                            }
                            Some(b'}') => {
                                self.pos += 1;
                                let Some(Frame::Dict(items, _)) = stack.pop() else {
                                    return Err(Failure::Invalid);
                                };
                                value = Value::Dict(items);
                            }
                            _ => return Err(Failure::Invalid),
                        }
                    }
                }
            }
        }
    }

    /// `"key"` `:` and the whitespace after it, leaving `pos` at the value.
    fn key(&mut self) -> Result<String, Failure> {
        if self.peek() != Some(b'"') {
            return Err(Failure::Invalid);
        }
        self.pos += 1;
        let key = self.string()?;
        self.skip_ws();
        if self.peek() != Some(b':') {
            return Err(Failure::Invalid);
        }
        self.pos += 1;
        self.skip_ws();
        Ok(key)
    }
}

/// `json.loads(text)`.
pub(crate) fn loads(text: &str) -> Result<Value, Failure> {
    let mut decoder = Decoder {
        bytes: text.as_bytes(),
        text,
        pos: 0,
    };
    decoder.skip_ws();
    let value = decoder.value()?;
    decoder.skip_ws();
    if decoder.pos != text.len() {
        return Err(Failure::Invalid);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str) -> Value {
        match loads(text) {
            Ok(value) => value,
            Err(_) => panic!("{text:?} should decode"),
        }
    }

    #[test]
    fn python_extensions_decode() {
        assert_eq!(
            ok("[NaN, -Infinity, 0, 0.0, -0, 1e400]"),
            Value::List(vec![
                Value::Number(true),
                Value::Number(true),
                Value::Number(false),
                Value::Number(false),
                Value::Number(false),
                Value::Number(true),
            ])
        );
    }

    #[test]
    fn duplicate_keys_keep_first_position_and_last_value() {
        let Value::Dict(items) = ok(r#"{"a": 1, "b": "x", "a": "y"}"#) else {
            panic!("not a dict");
        };
        let keys: Vec<_> = items.keys().cloned().collect();
        assert_eq!(keys, ["a", "b"]);
        assert_eq!(items["a"], Value::Str("y".into()));
    }

    #[test]
    fn invalid_documents_fail_like_python() {
        for text in [
            "[1,]",
            "{\"a\":1,}",
            "01",
            "[1] x",
            "\"a\tb\"",
            "{'a':1}",
            "-",
            "1.",
        ] {
            assert!(matches!(loads(text), Err(Failure::Invalid)), "{text:?}");
        }
        assert!(matches!(loads("\"\\ud800\""), Err(Failure::Unsupported(_))));
        assert_eq!(ok("\"\\ud83d\\ude00\""), Value::Str("\u{1f600}".into()));
    }

    #[test]
    fn deep_documents_are_handed_back() {
        let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
        assert!(matches!(loads(&deep), Err(Failure::Unsupported(_))));
        let fine = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(loads(&fine).is_ok());
    }
}
