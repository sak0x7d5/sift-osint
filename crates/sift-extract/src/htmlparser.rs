//! `html.parser.HTMLParser` with `convert_charrefs=True`, as CPython 3.13.5
//! implements it, driven by one `feed(text)` and one `close()`.
//!
//! The Python module reads page titles and meta tags through this tokenizer,
//! not through trafilatura, so a different tokenizer means a different title
//! reaching the model. It is ported statement for statement from
//! `Lib/html/parser.py`, including its tolerant regexes (re-derived by hand
//! below, since they need look-around the `regex` crate does not have) and
//! its quirks: a start tag it cannot close is emitted as text, a `<title>` is
//! ordinary character data, and only `script` and `style` are CDATA.
//!
//! One `feed` followed by `close` behaves exactly like a single pass with
//! `end=True`: the first pass only ever stops early at a point where the
//! second resumes with identical state, and `end` changes nothing before such
//! a stop. So this is that single pass.
//!
//! CPython 3.13.6 rewrote parts of this parser (comment ends, CDATA end tags,
//! RCDATA for `title`/`textarea`). Parity is with 3.13.5, the interpreter the
//! tables in `pytables.rs` were generated from.

use std::sync::LazyLock;

use regex::Regex;

use crate::Error;
use crate::py;

/// Callbacks, as the `HTMLParser` subclasses override them.
pub(crate) trait Handler {
    fn starttag(&mut self, tag: &str, attrs: &[(String, Option<String>)]);
    fn endtag(&mut self, tag: &str);
    fn data(&mut self, data: &str);
}

static SCRIPT_END: LazyLock<Regex> = LazyLock::new(|| cdata_end("script"));
static STYLE_END: LazyLock<Regex> = LazyLock::new(|| cdata_end("style"));

/// `re.compile(r'</\s*%s\s*>' % elem, re.I)`.
fn cdata_end(elem: &str) -> Regex {
    let space = py::re_space();
    Regex::new(&format!("</{space}*{}{space}*>", py::re_ci(elem))).unwrap_or_else(|_| {
        // The pattern is built from fixed parts; this is unreachable.
        Regex::new("$^").unwrap_or_else(|_| unreachable!())
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cdata {
    Script,
    Style,
}

impl Cdata {
    fn name(self) -> &'static str {
        match self {
            Cdata::Script => "script",
            Cdata::Style => "style",
        }
    }

    fn end_pattern(self) -> &'static Regex {
        match self {
            Cdata::Script => &SCRIPT_END,
            Cdata::Style => &STYLE_END,
        }
    }
}

struct Parser<'a, H: Handler> {
    raw: &'a str,
    bytes: &'a [u8],
    cdata: Option<Cdata>,
    handler: &'a mut H,
}

fn find_byte(bytes: &[u8], needle: u8, from: usize) -> Option<usize> {
    if from > bytes.len() {
        return None;
    }
    memchr::memchr(needle, &bytes[from..]).map(|offset| from + offset)
}

fn char_at(text: &str, index: usize) -> Option<char> {
    text.get(index..).and_then(|rest| rest.chars().next())
}

/// Skip Python whitespace from `index`.
fn skip_space(text: &str, mut index: usize) -> usize {
    while let Some(c) = char_at(text, index) {
        if !py::is_space(c) {
            break;
        }
        index += c.len_utf8();
    }
    index
}

/// Consume `(?:\s|/(?!>))*` from `index`.
fn skip_space_or_lone_slash(text: &str, mut index: usize) -> usize {
    let bytes = text.as_bytes();
    loop {
        match char_at(text, index) {
            Some('/') if bytes.get(index + 1) != Some(&b'>') => index += 1,
            Some(c) if py::is_space(c) => index += c.len_utf8(),
            _ => return index,
        }
    }
}

/// `[a-zA-Z][^\t\n\r\f />\x00]*` at `index`: the end of the tag name.
fn tag_name_end(text: &str, index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if !bytes.get(index)?.is_ascii_alphabetic() {
        return None;
    }
    let mut end = index + 1;
    while let Some(c) = char_at(text, end) {
        if matches!(c, '\t' | '\n' | '\r' | '\x0c' | ' ' | '/' | '>' | '\0') {
            break;
        }
        end += c.len_utf8();
    }
    Some(end)
}

/// `tagfind_tolerant.match(rawdata, index)`: (name end, match end).
fn tagfind(text: &str, index: usize) -> Option<(usize, usize)> {
    let name_end = tag_name_end(text, index)?;
    Some((name_end, skip_space_or_lone_slash(text, name_end)))
}

/// One attribute as `attrfind_tolerant` (and the attribute part of
/// `locatestarttagend_tolerant`) matches it at `index`.
struct Attr {
    name: (usize, usize),
    /// The span of group 3, when group 2 (`\s*=+\s*value`) matched.
    value: Option<(usize, usize)>,
    end: usize,
}

/// `((?<=['"\s/])[^\s/>][^\s/=>]*)(\s*=+\s*('[^']*'|"[^"]*"|(?![\'"])[^>\s]*))?(?:\s|/(?!>))*`
///
/// The only backtracking that can change the result is inside the value
/// group, when the value starts with a quote that is never closed: the
/// engine gives back one whitespace after the `=` signs (and matches an empty
/// bare value there), or failing that one `=` (and matches a bare value
/// starting at it), or failing that drops the whole group.
fn match_attr(text: &str, index: usize) -> Option<Attr> {
    let bytes = text.as_bytes();
    // Lookbehind: the character before `index`.
    let before = text.get(..index)?.chars().next_back()?;
    if !(before == '\'' || before == '"' || before == '/' || py::is_space(before)) {
        return None;
    }
    let first = char_at(text, index)?;
    if first == '/' || first == '>' || py::is_space(first) {
        return None;
    }
    let mut name_end = index + first.len_utf8();
    while let Some(c) = char_at(text, name_end) {
        if c == '/' || c == '=' || c == '>' || py::is_space(c) {
            break;
        }
        name_end += c.len_utf8();
    }

    let mut value = None;
    let mut after = name_end;
    let eq_start = skip_space(text, name_end);
    let eq_count = bytes[eq_start..].iter().take_while(|&&b| b == b'=').count();
    if eq_count > 0 {
        let eq_end = eq_start + eq_count;
        let value_start = skip_space(text, eq_end);
        if let Some(end) = match_value(text, value_start) {
            value = Some((value_start, end));
            after = end;
        } else if value_start > eq_end {
            // Give back the last whitespace: an empty bare value matches at
            // it (whitespace is never a quote).
            let back = text[..value_start]
                .chars()
                .next_back()
                .map_or(0, char::len_utf8);
            let start = value_start - back;
            value = Some((start, start));
            after = start;
        } else if eq_count > 1 {
            // Give back one `=`: a bare value starts at it.
            let start = eq_end - 1;
            let end = bare_value_end(text, start);
            value = Some((start, end));
            after = end;
        }
    }
    Some(Attr {
        name: (index, name_end),
        value,
        end: skip_space_or_lone_slash(text, after),
    })
}

/// `'[^']*'|"[^"]*"|(?![\'"])[^>\s]*` at `index`: its end, or None.
fn match_value(text: &str, index: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    match bytes.get(index) {
        Some(&quote @ (b'\'' | b'"')) => find_byte(bytes, quote, index + 1).map(|close| close + 1),
        _ => Some(bare_value_end(text, index)),
    }
}

/// `[^>\s]*` from `index`.
fn bare_value_end(text: &str, mut index: usize) -> usize {
    while let Some(c) = char_at(text, index) {
        if c == '>' || py::is_space(c) {
            break;
        }
        index += c.len_utf8();
    }
    index
}

/// `_unescape_attrvalue`: references in an attribute value, with the HTML5
/// rule that a named reference needs an exact match not followed by `=`.
fn unescape_attr_value(value: &str) -> Result<String, Error> {
    // attr_charref = r'&(#[0-9]+|#[xX][0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]*)[;=]?'
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut last = 0;
    let mut pos = 0;
    while let Some(found) = memchr::memchr(b'&', &bytes[pos..]) {
        let amp = pos + found;
        let mut index = amp + 1;
        let body_end = match bytes.get(index) {
            Some(b'#') => {
                let digits = bytes[index + 1..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                if digits > 0 {
                    Some(index + 1 + digits)
                } else if matches!(bytes.get(index + 1), Some(b'x' | b'X')) {
                    let hex = bytes[index + 2..]
                        .iter()
                        .take_while(|b| b.is_ascii_hexdigit())
                        .count();
                    (hex > 0).then_some(index + 2 + hex)
                } else {
                    None
                }
            }
            Some(b) if b.is_ascii_alphabetic() => {
                index += 1;
                while bytes.get(index).is_some_and(u8::is_ascii_alphanumeric) {
                    index += 1;
                }
                Some(index)
            }
            _ => None,
        };
        let Some(body_end) = body_end else {
            pos = amp + 1;
            continue;
        };
        let end = body_end + usize::from(matches!(bytes.get(body_end), Some(b';' | b'=')));
        let reference = &value[amp..end];
        out.push_str(&value[last..amp]);
        if reference.starts_with("&#")
            || (!reference.ends_with('=') && py::is_html5_entity(&reference[1..]))
        {
            out.push_str(&py::unescape(reference)?);
        } else {
            out.push_str(reference);
        }
        last = end;
        pos = end;
    }
    out.push_str(&value[last..]);
    Ok(out)
}

impl<H: Handler> Parser<'_, H> {
    fn data_converted(&mut self, start: usize, end: usize) -> Result<(), Error> {
        let text = &self.raw[start..end];
        if self.cdata.is_none() {
            let text = py::unescape(text)?;
            self.handler.data(&text);
        } else {
            self.handler.data(text);
        }
        Ok(())
    }

    fn goahead(&mut self) -> Result<(), Error> {
        let raw = self.raw;
        let bytes = self.bytes;
        let n = raw.len();
        let mut i = 0;
        while i < n {
            let j = if let Some(cdata) = self.cdata {
                match cdata.end_pattern().find_at(raw, i) {
                    Some(found) => found.start(),
                    None => break,
                }
            } else {
                match find_byte(bytes, b'<', i) {
                    Some(j) => j,
                    None => {
                        let window = raw
                            .char_indices()
                            .rev()
                            .nth(33)
                            .map_or(0, |(offset, _)| offset)
                            .max(i);
                        if let Some(amp) = raw[window..].rfind('&').map(|o| o + window)
                            && !raw[amp..].chars().any(|c| c == ';' || py::is_space(c))
                        {
                            break;
                        }
                        n
                    }
                }
            };
            if i < j {
                self.data_converted(i, j)?;
            }
            i = j;
            if i == n {
                break;
            }
            if bytes[i] != b'<' {
                // `assert 0, "interesting.search() lied"`: no '&' branch is
                // reachable with convert_charrefs, so this cannot happen.
                return Err(Error::Unsupported("html parser reached an & branch"));
            }
            let rest = &bytes[i..];
            let k = if rest.get(1).is_some_and(u8::is_ascii_alphabetic) {
                self.parse_starttag(i)?
            } else if rest.starts_with(b"</") {
                self.parse_endtag(i)?
            } else if rest.starts_with(b"<!--") {
                parse_comment(raw, i)
            } else if rest.starts_with(b"<?") {
                find_byte(bytes, b'>', i + 2).map_or(-1, |j| to_isize(j + 1))
            } else if rest.starts_with(b"<!") {
                parse_html_declaration(raw, i)
            } else if i + 1 < n {
                self.handler.data("<");
                to_isize(i + 1)
            } else {
                break;
            };
            let k = if k < 0 {
                let k = match find_byte(bytes, b'>', i + 1) {
                    Some(gt) => gt + 1,
                    None => find_byte(bytes, b'<', i + 1).unwrap_or(i + 1),
                };
                self.data_converted(i, k)?;
                k
            } else {
                usize::try_from(k).unwrap_or(n)
            };
            i = k;
        }
        if i < n {
            self.data_converted(i, n)?;
        }
        Ok(())
    }

    fn parse_starttag(&mut self, i: usize) -> Result<isize, Error> {
        let raw = self.raw;
        let endpos = check_for_whole_start_tag(raw, i);
        if endpos < 0 {
            return Ok(endpos);
        }
        let endpos = usize::try_from(endpos).unwrap_or(raw.len());
        let Some((name_end, mut k)) = tagfind(raw, i + 1) else {
            return Err(Error::Unsupported("tagfind did not match a start tag"));
        };
        let tag = py::lower(&raw[i + 1..name_end]);
        let mut attrs = Vec::new();
        while k < endpos {
            let Some(attr) = match_attr(raw, k) else {
                break;
            };
            let name = py::lower(&raw[attr.name.0..attr.name.1]);
            let value = match attr.value {
                None => None,
                Some((start, end)) => {
                    let mut value = &raw[start..end];
                    let first = value.chars().next();
                    let last = value.chars().next_back();
                    if (first == Some('\'') && last == Some('\''))
                        || (first == Some('"') && last == Some('"'))
                    {
                        // `attrvalue[1:-1]`: empty for a lone quote.
                        value = value.get(1..value.len().saturating_sub(1)).unwrap_or("");
                    }
                    Some(if value.is_empty() {
                        String::new()
                    } else {
                        unescape_attr_value(value)?
                    })
                }
            };
            attrs.push((name, value));
            k = attr.end;
        }
        let end = py::strip(&raw[k.min(endpos)..endpos]);
        if end != ">" && end != "/>" {
            self.handler.data(&raw[i..endpos]);
            return Ok(to_isize(endpos));
        }
        if end.ends_with("/>") {
            self.handler.starttag(&tag, &attrs);
            self.handler.endtag(&tag);
        } else {
            self.handler.starttag(&tag, &attrs);
            self.cdata = match tag.as_str() {
                "script" => Some(Cdata::Script),
                "style" => Some(Cdata::Style),
                _ => self.cdata,
            };
        }
        Ok(to_isize(endpos))
    }

    fn parse_endtag(&mut self, i: usize) -> Result<isize, Error> {
        let raw = self.raw;
        let bytes = self.bytes;
        let Some(gt) = find_byte(bytes, b'>', i + 1) else {
            return Ok(-1);
        };
        let gtpos = gt + 1;
        match endtagfind(raw, i) {
            None => {
                if self.cdata.is_some() {
                    self.handler.data(&raw[i..gtpos]);
                    return Ok(to_isize(gtpos));
                }
                let Some((name_end, match_end)) = tagfind(raw, i + 2) else {
                    if bytes[i..].starts_with(b"</>") {
                        return Ok(to_isize(i + 3));
                    }
                    return Ok(find_byte(bytes, b'>', i + 2).map_or(-1, |p| to_isize(p + 1)));
                };
                let tagname = py::lower(&raw[i + 2..name_end]);
                let gt = find_byte(bytes, b'>', match_end).map_or(-1, to_isize);
                self.handler.endtag(&tagname);
                Ok(gt + 1)
            }
            Some((name_start, name_end)) => {
                let elem = py::lower(&raw[name_start..name_end]);
                if let Some(cdata) = self.cdata
                    && elem != cdata.name()
                {
                    self.handler.data(&raw[i..gtpos]);
                    return Ok(to_isize(gtpos));
                }
                self.handler.endtag(&elem);
                self.cdata = None;
                Ok(to_isize(gtpos))
            }
        }
    }
}

fn to_isize(value: usize) -> isize {
    isize::try_from(value).unwrap_or(isize::MAX)
}

/// `endtagfind.match(rawdata, i)`: `</\s*([a-zA-Z][-.a-zA-Z0-9:_]*)\s*>`,
/// returning the name's span.
fn endtagfind(text: &str, i: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let start = skip_space(text, i + 2);
    if !bytes.get(start)?.is_ascii_alphabetic() {
        return None;
    }
    let mut end = start + 1;
    while bytes
        .get(end)
        .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':' | b'_'))
    {
        end += 1;
    }
    let close = skip_space(text, end);
    (bytes.get(close) == Some(&b'>')).then_some((start, end))
}

/// `check_for_whole_start_tag`: the end of a complete start tag, or -1.
fn check_for_whole_start_tag(text: &str, i: usize) -> isize {
    let bytes = text.as_bytes();
    let j = locate_starttag_end(text, i);
    match bytes.get(j) {
        Some(b'>') => to_isize(j + 1),
        Some(b'/') => {
            if bytes.get(j + 1) == Some(&b'>') {
                to_isize(j + 2)
            } else {
                // `rawdata.startswith("/", j)` is always true here.
                -1
            }
        }
        None => -1,
        Some(b) if b.is_ascii_alphabetic() || *b == b'=' || *b == b'/' => -1,
        Some(_) => {
            if j > i {
                to_isize(j)
            } else {
                to_isize(i + 1)
            }
        }
    }
}

/// `locatestarttagend_tolerant.match(rawdata, i).end()`.
fn locate_starttag_end(text: &str, i: usize) -> usize {
    let Some(mut pos) = tag_name_end(text, i + 1) else {
        return i;
    };
    // `[\s/]*`
    while let Some(c) = char_at(text, pos) {
        if c == '/' || py::is_space(c) {
            pos += c.len_utf8();
        } else {
            break;
        }
    }
    // `(?: attribute (?:\s*=+\s*value\s*)? (?:\s|/(?!>))* )*`
    while let Some(attr) = match_attr(text, pos) {
        pos = attr.end;
    }
    skip_space(text, pos)
}

/// `parse_comment`: the end of `<!-- ... --\s*>`, or -1.
fn parse_comment(text: &str, i: usize) -> isize {
    let bytes = text.as_bytes();
    let mut from = i + 4;
    while let Some(dash) = memchr::memmem::find(bytes.get(from..).unwrap_or(&[]), b"--") {
        let at = from + dash;
        let close = skip_space(text, at + 2);
        if bytes.get(close) == Some(&b'>') {
            return to_isize(close + 1);
        }
        from = at + 1;
    }
    -1
}

/// `parse_html_declaration`, for a `<!` that is not `<!--`.
fn parse_html_declaration(text: &str, i: usize) -> isize {
    let bytes = text.as_bytes();
    let rest = &bytes[i..];
    if rest.starts_with(b"<![CDATA[") {
        // parse_marked_section: `]\s*]\s*>` searched from i+3.
        let mut from = i + 3;
        while let Some(bracket) = find_byte(bytes, b']', from) {
            let second = skip_space(text, bracket + 1);
            if bytes.get(second) == Some(&b']') {
                let close = skip_space(text, second + 1);
                if bytes.get(close) == Some(&b'>') {
                    return to_isize(close + 1);
                }
            }
            from = bracket + 1;
        }
        return -1;
    }
    if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(b"<!doctype") {
        return find_byte(bytes, b'>', i + 9).map_or(-1, |gt| to_isize(gt + 1));
    }
    // parse_bogus_comment
    find_byte(bytes, b'>', i + 2).map_or(-1, |gt| to_isize(gt + 1))
}

/// `parser.feed(text); parser.close()`.
pub(crate) fn feed_and_close<H: Handler>(text: &str, handler: &mut H) -> Result<(), Error> {
    let mut parser = Parser {
        raw: text,
        bytes: text.as_bytes(),
        cdata: None,
        handler,
    };
    parser.goahead()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Log(Vec<String>);

    impl Handler for Log {
        fn starttag(&mut self, tag: &str, attrs: &[(String, Option<String>)]) {
            self.0.push(format!("start {tag} {attrs:?}"));
        }
        fn endtag(&mut self, tag: &str) {
            self.0.push(format!("end {tag}"));
        }
        fn data(&mut self, data: &str) {
            self.0.push(format!("data {data:?}"));
        }
    }

    fn log(text: &str) -> Vec<String> {
        let mut handler = Log::default();
        feed_and_close(text, &mut handler).unwrap();
        handler.0
    }

    #[test]
    fn tolerant_attribute_values() {
        assert_eq!(
            log(r#"<a href="x &amp; y" b=c d>"#),
            vec![r#"start a [("href", Some("x & y")), ("b", Some("c")), ("d", None)]"#]
        );
        // An unclosed quote: the engine backtracks to an empty value.
        assert_eq!(
            log("<a b= \"c>"),
            vec![r#"start a [("b", Some("")), ("\"c", None)]"#]
        );
    }

    #[test]
    fn script_is_cdata_and_title_is_not() {
        assert_eq!(
            log("<script>a<b>c</SCRIPT><title>x<i>y</title>"),
            vec![
                "start script []",
                "data \"a<b>c\"",
                "end script",
                "start title []",
                "data \"x\"",
                "start i []",
                "data \"y\"",
                "end title",
            ]
        );
    }

    #[test]
    fn unterminated_constructs_become_text() {
        assert_eq!(log("a <b"), vec!["data \"a \"", "data \"<\"", "data \"b\""]);
        assert_eq!(log("<!-- x"), vec!["data \"<\"", "data \"!-- x\""]);
        assert_eq!(log("x &amp"), vec!["data \"x &\""]);
    }
}
