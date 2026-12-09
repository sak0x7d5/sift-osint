//! CPython's `json.dumps`, byte for byte, for a `serde_json::Value`.
//!
//! Every export and every hash on the Python side is `json.dumps(...)` with
//! some mix of `sort_keys`, `ensure_ascii`, `indent` and `separators`, and the
//! bytes are the contract: `show --json` is diffed against golden files, and a
//! hash over different bytes strands every cache keyed on it.
//! `serde_json::to_string` is not that. It never sorts (and with the
//! workspace-wide `preserve_order` feature a `Map` keeps insertion order), its
//! separators differ, and it writes non-ASCII raw. See the HAZARD note in the
//! workspace `Cargo.toml`.
//!
//! What this reproduces, from `Lib/json/encoder.py` and `_json.c`:
//!
//! - Separators: `(", ", ": ")` by default, `(",", ": ")` when `indent` is set,
//!   or exactly what the caller passes.
//! - `indent`: a newline plus `indent * depth` spaces before each item, and
//!   before the closing bracket at the parent's depth. An empty list or dict is
//!   `[]` / `{}` with no newline.
//! - `sort_keys`: by code point, which is byte order of UTF-8.
//! - Strings: `\"`, `\\`, `\n`, `\r`, `\t`, `\b`, `\f` escaped short; every other
//!   control character as `\u00XX`. With `ensure_ascii`, additionally
//!   everything outside `' '..='~'` (so DEL too) as lower-case `\uXXXX`,
//!   astral characters as a surrogate pair.
//! - Floats: `float.__repr__` ([`crate::pyfmt::float_repr`]); integers as is.
//!
//! Limitation: a JSON integer outside the `u64`/`i64` range arrives in a
//! `serde_json::Value` as a float (the workspace does not enable
//! `arbitrary_precision`), so it is written as Python would write that float,
//! not as Python's exact integer.

use serde_json::{Map, Value};

use crate::pyfmt::float_repr;

/// `json.dumps` keyword arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DumpOptions<'a> {
    pub indent: Option<usize>,
    pub sort_keys: bool,
    pub ensure_ascii: bool,
    /// `(item_separator, key_separator)`; `None` is Python's default for the
    /// chosen `indent`.
    pub separators: Option<(&'a str, &'a str)>,
}

impl Default for DumpOptions<'_> {
    /// `json.dumps(value)` with no keyword arguments.
    fn default() -> Self {
        Self {
            indent: None,
            sort_keys: false,
            ensure_ascii: true,
            separators: None,
        }
    }
}

/// `json.dumps(value, **options)`.
pub fn dumps(value: &Value, options: DumpOptions<'_>) -> String {
    let (item_separator, key_separator) = options.separators.unwrap_or(match options.indent {
        Some(_) => (",", ": "),
        None => (", ", ": "),
    });
    let encoder = Encoder {
        indent: options.indent,
        sort_keys: options.sort_keys,
        ensure_ascii: options.ensure_ascii,
        item_separator,
        key_separator,
    };
    let mut out = String::new();
    encoder.value(value, 0, &mut out);
    out
}

struct Encoder<'a> {
    indent: Option<usize>,
    sort_keys: bool,
    ensure_ascii: bool,
    item_separator: &'a str,
    key_separator: &'a str,
}

impl Encoder<'_> {
    fn value(&self, value: &Value, depth: usize, out: &mut String) {
        match value {
            Value::Null => out.push_str("null"),
            Value::Bool(true) => out.push_str("true"),
            Value::Bool(false) => out.push_str("false"),
            Value::Number(number) => {
                if let Some(integer) = number.as_i64() {
                    out.push_str(&integer.to_string());
                } else if let Some(integer) = number.as_u64() {
                    out.push_str(&integer.to_string());
                } else {
                    out.push_str(&float_text(number.as_f64().unwrap_or(f64::NAN)));
                }
            }
            Value::String(text) => self.string(text, out),
            Value::Array(items) => self.array(items, depth, out),
            Value::Object(map) => self.object(map, depth, out),
        }
    }

    /// The newline and indentation before an item at `depth`, or the item
    /// separator alone when not indenting.
    fn break_line(&self, depth: usize, out: &mut String) {
        if let Some(indent) = self.indent {
            out.push('\n');
            out.extend(std::iter::repeat_n(' ', indent * depth));
        }
    }

    fn array(&self, items: &[Value], depth: usize, out: &mut String) {
        if items.is_empty() {
            out.push_str("[]");
            return;
        }
        out.push('[');
        for (index, item) in items.iter().enumerate() {
            if index > 0 {
                out.push_str(self.item_separator);
            }
            self.break_line(depth + 1, out);
            self.value(item, depth + 1, out);
        }
        self.break_line(depth, out);
        out.push(']');
    }

    fn object(&self, map: &Map<String, Value>, depth: usize, out: &mut String) {
        if map.is_empty() {
            out.push_str("{}");
            return;
        }
        let mut entries: Vec<(&String, &Value)> = map.iter().collect();
        if self.sort_keys {
            entries.sort_by(|left, right| left.0.cmp(right.0));
        }
        out.push('{');
        for (index, (key, item)) in entries.into_iter().enumerate() {
            if index > 0 {
                out.push_str(self.item_separator);
            }
            self.break_line(depth + 1, out);
            self.string(key, out);
            out.push_str(self.key_separator);
            self.value(item, depth + 1, out);
        }
        self.break_line(depth, out);
        out.push('}');
    }

    fn string(&self, text: &str, out: &mut String) {
        out.push('"');
        for ch in text.chars() {
            match ch {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                '\u{8}' => out.push_str("\\b"),
                '\u{c}' => out.push_str("\\f"),
                ' '..='~' => out.push(ch),
                _ if (ch as u32) < 0x20 => push_unit(ch as u32, out),
                _ if !self.ensure_ascii => out.push(ch),
                _ => {
                    let mut units = [0u16; 2];
                    for unit in ch.encode_utf16(&mut units) {
                        push_unit(u32::from(*unit), out);
                    }
                }
            }
        }
        out.push('"');
    }
}

fn push_unit(unit: u32, out: &mut String) {
    out.push_str(&format!("\\u{unit:04x}"));
}

/// `float.__repr__`, with `allow_nan=True`'s spellings for the non-finite.
fn float_text(number: f64) -> String {
    if number.is_nan() {
        "NaN".to_owned()
    } else if number.is_infinite() {
        if number > 0.0 {
            "Infinity"
        } else {
            "-Infinity"
        }
        .to_owned()
    } else {
        float_repr(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn show_json(value: &Value) -> String {
        dumps(
            value,
            DumpOptions {
                indent: Some(2),
                sort_keys: true,
                ensure_ascii: true,
                separators: None,
            },
        )
    }

    #[test]
    fn default_separators_and_no_sorting() {
        let value = json!({"b": [1, 2.5, true, null], "a": {}});
        // serde_json's map order here depends on a workspace feature, so only
        // assert what does not.
        let text = dumps(&json!([1, 2.5, true, null, [], {}]), DumpOptions::default());
        assert_eq!(text, "[1, 2.5, true, null, [], {}]");
        let sorted = dumps(
            &value,
            DumpOptions {
                sort_keys: true,
                ..DumpOptions::default()
            },
        );
        assert_eq!(sorted, r#"{"a": {}, "b": [1, 2.5, true, null]}"#);
    }

    #[test]
    fn indent_matches_python() {
        // json.dumps({"z": [1, {"y": []}], "a": "x"}, indent=2, sort_keys=True)
        let value = json!({"z": [1, {"y": []}], "a": "x"});
        assert_eq!(
            show_json(&value),
            "{\n  \"a\": \"x\",\n  \"z\": [\n    1,\n    {\n      \"y\": []\n    }\n  ]\n}"
        );
    }

    #[test]
    fn ascii_escaping_matches_python() {
        // json.dumps("q\"\\\n\r\t\b\f\x01\x7fé日😀")
        let value = json!("q\"\\\n\r\t\u{8}\u{c}\u{1}\u{7f}é日😀");
        // `~` stands for backslash-u, so the expected text is plain ASCII.
        let expected = r#""q\"\\\n\r\t\b\f~0001~007f~00e9~65e5~d83d~de00""#.replace('~', "\\u");
        assert_eq!(dumps(&value, DumpOptions::default()), expected);
        // ensure_ascii=False keeps non-ASCII and DEL raw, still escapes controls.
        let raw = dumps(
            &value,
            DumpOptions {
                ensure_ascii: false,
                ..DumpOptions::default()
            },
        );
        let expected = r#""q\"\\\n\r\t\b\f~0001"#.replace('~', "\\u") + "\u{7f}é日😀\"";
        assert_eq!(raw, expected);
    }

    #[test]
    fn compact_separators_and_floats() {
        let value = json!({"b": 1.0, "a": 1e16, "c": 0.1, "d": -3});
        let text = dumps(
            &value,
            DumpOptions {
                sort_keys: true,
                separators: Some((",", ":")),
                ..DumpOptions::default()
            },
        );
        assert_eq!(text, r#"{"a":1e+16,"b":1.0,"c":0.1,"d":-3}"#);
    }
}
