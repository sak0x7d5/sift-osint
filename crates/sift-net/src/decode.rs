//! Response bytes to text, by httpx's rule (0.28, `Response.text`):
//!
//! 1. the `charset` parameter of `Content-Type`, lowercased, if Python's
//!    `codecs` knows that name;
//! 2. otherwise UTF-8. httpx does NOT sniff the body (its `default_encoding`
//!    is the string "utf-8"), so neither does this;
//! 3. undecodable bytes become U+FFFD (`errors="replace"`).
//!
//! Python's codecs and the WHATWG labels `encoding_rs` implements disagree on
//! a few names, and where they do Python wins here, since Python is what this
//! replaces: `latin-1`/`iso-8859-1` is true Latin-1 (bytes 0x80-0x9F are C1
//! controls, not windows-1252), `ascii` replaces every byte above 0x7F, and
//! windows-1252's five undefined bytes are replaced rather than mapped. Known
//! remaining differences: a codec Python has and `encoding_rs` lacks (cp437,
//! cp850, utf-32, ...) decodes as UTF-8 here; a WHATWG-only alias Python does
//! not know (`x-sjis`, ...) decodes as that encoding here but as UTF-8 in
//! Python; and multi-byte codecs (Shift_JIS, GBK, Big5) may replace a broken
//! sequence with a different number of U+FFFD.

use encoding_rs::Encoding;

/// The charset parameter of a Content-Type value, lowercased, unquoted.
pub fn charset(content_type: &str) -> Option<String> {
    content_type.split(';').skip(1).find_map(|param| {
        let (key, value) = param.split_once('=')?;
        if !key.trim().eq_ignore_ascii_case("charset") {
            return None;
        }
        let value = value.trim().trim_matches('"').trim_matches('\'').trim();
        (!value.is_empty()).then(|| value.to_ascii_lowercase())
    })
}

/// Python's codec-name normalisation, enough to compare against the aliases
/// below: lowercase, with `-` and spaces folded to `_`.
fn python_name(label: &str) -> String {
    label
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c == '-' || c == ' ' { '_' } else { c })
        .collect()
}

enum Decoder {
    Utf8,
    Latin1,
    Ascii,
    Windows1252,
    Utf16,
    Whatwg(&'static Encoding),
}

fn decoder_for(label: Option<&str>) -> Decoder {
    let Some(label) = label else {
        return Decoder::Utf8;
    };
    let name = python_name(label);
    match name.as_str() {
        "utf_8" | "utf8" | "u8" | "utf" | "cp65001" => return Decoder::Utf8,
        "latin_1" | "latin1" | "latin" | "l1" | "iso_8859_1" | "iso8859_1" | "iso8859" | "8859"
        | "cp819" | "ibm819" | "iso_ir_100" | "csisolatin1" | "iso_8859_1_1987" => {
            return Decoder::Latin1;
        }
        "ascii" | "us_ascii" | "646" | "ansi_x3.4_1968" | "ansi_x3_4_1968" | "ansi_x3.4_1986"
        | "cp367" | "csascii" | "ibm367" | "iso646_us" | "iso_646.irv_1991" | "iso_ir_6" | "us" => {
            return Decoder::Ascii;
        }
        "cp1252" | "windows_1252" | "1252" => return Decoder::Windows1252,
        "utf_16" | "utf16" | "u16" => return Decoder::Utf16,
        _ => {}
    }
    match Encoding::for_label(label.trim().as_bytes()) {
        // WHATWG maps several unrelated labels onto these; Python means
        // something else by them, handled above. Anything else that lands
        // here is a label Python does not treat as UTF-8 either.
        Some(encoding) if encoding != encoding_rs::UTF_8 => Decoder::Whatwg(encoding),
        _ => Decoder::Utf8,
    }
}

/// Decode a response body as `httpx.Response.text` would.
pub fn decode_text(body: &[u8], content_type: Option<&str>) -> String {
    let label = content_type.and_then(charset);
    match decoder_for(label.as_deref()) {
        Decoder::Utf8 => String::from_utf8_lossy(body).into_owned(),
        Decoder::Latin1 => body.iter().map(|&b| char::from(b)).collect(),
        Decoder::Ascii => body
            .iter()
            .map(|&b| if b < 0x80 { char::from(b) } else { '\u{FFFD}' })
            .collect(),
        Decoder::Windows1252 => body
            .iter()
            .map(|&b| match b {
                0x81 | 0x8D | 0x8F | 0x90 | 0x9D => '\u{FFFD}',
                _ => {
                    let byte = [b];
                    let (text, _) = encoding_rs::WINDOWS_1252.decode_without_bom_handling(&byte);
                    text.chars().next().unwrap_or('\u{FFFD}')
                }
            })
            .collect(),
        Decoder::Utf16 => {
            // Python's "utf-16": a BOM picks the order and is removed;
            // without one, the machine's own order (little-endian everywhere
            // this runs).
            let (encoding, rest) = match body {
                [0xFE, 0xFF, rest @ ..] => (encoding_rs::UTF_16BE, rest),
                [0xFF, 0xFE, rest @ ..] => (encoding_rs::UTF_16LE, rest),
                _ => (encoding_rs::UTF_16LE, body),
            };
            encoding.decode_without_bom_handling(rest).0.into_owned()
        }
        Decoder::Whatwg(encoding) => encoding.decode_without_bom_handling(body).0.into_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charset_parameter_parsing() {
        assert_eq!(charset("text/html; charset=UTF-8"), Some("utf-8".into()));
        assert_eq!(
            charset("text/html;charset=\"Shift_JIS\""),
            Some("shift_jis".into())
        );
        assert_eq!(charset("text/html"), None);
        assert_eq!(charset("text/html; charset="), None);
    }

    #[test]
    fn no_charset_means_utf8_with_replacement_and_the_bom_kept() {
        assert_eq!(decode_text("héllo".as_bytes(), None), "héllo");
        assert_eq!(decode_text(b"a\xffb", Some("text/html")), "a\u{FFFD}b");
        assert_eq!(decode_text(b"\xef\xbb\xbfx", None), "\u{FEFF}x");
    }

    #[test]
    fn python_meanings_win_over_whatwg_ones() {
        // True Latin-1: 0x80 is a C1 control, not the euro sign.
        assert_eq!(
            decode_text(b"\x80\xe9", Some("text/html; charset=iso-8859-1")),
            "\u{80}é"
        );
        assert_eq!(
            decode_text(b"\x80", Some("text/html; charset=windows-1252")),
            "€"
        );
        assert_eq!(
            decode_text(b"\x81", Some("text/html; charset=cp1252")),
            "\u{FFFD}"
        );
        assert_eq!(
            decode_text(b"a\xe9", Some("text/plain; charset=us-ascii")),
            "a\u{FFFD}"
        );
    }

    #[test]
    fn other_charsets_and_unknown_labels() {
        assert_eq!(
            decode_text(b"\x83e\x83X\x83g", Some("text/html; charset=shift_jis")),
            "テスト"
        );
        assert_eq!(
            decode_text("é".as_bytes(), Some("text/html; charset=bogus-9")),
            "é"
        );
        assert_eq!(
            decode_text(b"\xff\xfeh\x00i\x00", Some("text/plain; charset=utf-16")),
            "hi"
        );
    }
}
