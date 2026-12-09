//! `urllib.parse.urlsplit` / `urlunsplit`, as CPython 3.13 implements them.
//!
//! Not a URL parser in the WHATWG sense, and deliberately not the `url` crate:
//! the values these produce are stored (a site's `urlMain`) and compared (an
//! anchor's normalised URL), so they must be the strings Python produced, down
//! to keeping a URL whose scheme or netloc is missing untouched and refusing
//! the same malformed netlocs with the same messages.

use std::net::{Ipv4Addr, Ipv6Addr};

use crate::pyunicode;

/// A netloc `urlsplit` refuses, with Python's `ValueError` text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct UrlError(pub String);

/// The five parts `urlsplit` returns.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SplitResult {
    /// Lowercased scheme, or empty.
    pub scheme: String,
    /// Network location, or empty.
    pub netloc: String,
    /// Path.
    pub path: String,
    /// Query, without the `?`.
    pub query: String,
    /// Fragment, without the `#`.
    pub fragment: String,
}

const SCHEME_CHARS: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789+-.";

const USES_NETLOC: [&str; 27] = [
    "",
    "ftp",
    "http",
    "gopher",
    "nntp",
    "telnet",
    "imap",
    "wais",
    "file",
    "mms",
    "https",
    "shttp",
    "snews",
    "prospero",
    "rtsp",
    "rtsps",
    "rtspu",
    "rsync",
    "svn",
    "svn+ssh",
    "sftp",
    "nfs",
    "git",
    "git+ssh",
    "ws",
    "wss",
    "itms-services",
];

fn invalid_ipv6() -> UrlError {
    UrlError("Invalid IPv6 URL".into())
}

/// `str.partition(sep)`.
fn partition(text: &str, sep: char) -> (&str, bool, &str) {
    match text.split_once(sep) {
        Some((before, after)) => (before, true, after),
        None => (text, false, ""),
    }
}

/// `str.rpartition(sep)[2]`.
fn after_last(text: &str, sep: char) -> &str {
    text.rsplit_once(sep).map_or(text, |(_, after)| after)
}

fn check_bracketed_host(hostname: &str) -> Result<(), UrlError> {
    if let Some(rest) = hostname.strip_prefix('v') {
        // \Av[a-fA-F0-9]+\..+\Z
        let hex_len = rest.chars().take_while(char::is_ascii_hexdigit).count();
        let tail = &rest[hex_len..];
        let valid = hex_len > 0
            && tail
                .strip_prefix('.')
                .is_some_and(|after| !after.is_empty() && !after.contains('\n'));
        if !valid {
            return Err(UrlError("IPvFuture address is invalid".into()));
        }
        return Ok(());
    }
    if hostname.parse::<Ipv4Addr>().is_ok() {
        return Err(UrlError("An IPv4 address cannot be in brackets".into()));
    }
    // ipaddress.IPv6Address accepts a scope id after '%'.
    let address = match hostname.split_once('%') {
        Some((address, scope)) if !scope.is_empty() && !scope.contains('%') => Some(address),
        Some(_) => None,
        None => Some(hostname),
    };
    if address.is_some_and(|address| address.parse::<Ipv6Addr>().is_ok()) {
        return Ok(());
    }
    Err(UrlError(format!(
        "{} does not appear to be an IPv4 or IPv6 address",
        pyunicode::repr(hostname)
    )))
}

fn check_bracketed_netloc(netloc: &str) -> Result<(), UrlError> {
    let hostname_and_port = after_last(netloc, '@');
    let (before_bracket, have_open_br, bracketed) = partition(hostname_and_port, '[');
    let hostname = if have_open_br {
        if !before_bracket.is_empty() {
            return Err(invalid_ipv6());
        }
        let (hostname, _, port) = partition(bracketed, ']');
        if !port.is_empty() && !port.starts_with(':') {
            return Err(invalid_ipv6());
        }
        hostname
    } else {
        partition(hostname_and_port, ':').0
    };
    check_bracketed_host(hostname)
}

fn check_netloc(netloc: &str) -> Result<(), UrlError> {
    if netloc.is_ascii() {
        return Ok(());
    }
    // Characters like U+2100 expand to 'a/c' under NFKC, which IDNA applies.
    if netloc.chars().any(pyunicode::is_nfkc_netloc_hazard) {
        return Err(UrlError(format!(
            "netloc '{netloc}' contains invalid characters under NFKC normalization"
        )));
    }
    Ok(())
}

/// `urllib.parse.urlsplit(url)` with the default scheme and fragments allowed.
pub fn urlsplit(url: &str) -> Result<SplitResult, UrlError> {
    // Only the left is stripped: some applications rely on trailing space.
    let url = url.trim_start_matches(|c: char| u32::from(c) <= 0x20);
    let url: String = url
        .chars()
        .filter(|c| !matches!(c, '\t' | '\r' | '\n'))
        .collect();
    let mut rest = url.as_str();

    let mut result = SplitResult::default();
    if let Some(i) = rest.find(':') {
        let candidate = &rest[..i];
        let first_is_letter = candidate
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic());
        if i > 0 && first_is_letter && candidate.chars().all(|c| SCHEME_CHARS.contains(c)) {
            result.scheme = candidate.to_ascii_lowercase();
            rest = &rest[i + 1..];
        }
    }
    if let Some(after) = rest.strip_prefix("//") {
        let end = after.find(['/', '?', '#']).unwrap_or(after.len());
        result.netloc = after[..end].to_owned();
        rest = &after[end..];
        let netloc = result.netloc.as_str();
        if netloc.contains('[') != netloc.contains(']') {
            return Err(invalid_ipv6());
        }
        if netloc.contains('[') && netloc.contains(']') {
            check_bracketed_netloc(netloc)?;
        }
    }
    if let Some((before, fragment)) = rest.split_once('#') {
        result.fragment = fragment.to_owned();
        rest = before;
    }
    if let Some((before, query)) = rest.split_once('?') {
        result.query = query.to_owned();
        rest = before;
    }
    check_netloc(&result.netloc)?;
    result.path = rest.to_owned();
    Ok(result)
}

impl SplitResult {
    /// The `.hostname` property: host without userinfo or port, lowercased
    /// except for an IPv6 zone id, or `None` when empty.
    pub fn hostname(&self) -> Option<String> {
        let hostinfo = after_last(&self.netloc, '@');
        let (_, have_open_br, bracketed) = partition(hostinfo, '[');
        let hostname = if have_open_br {
            partition(bracketed, ']').0
        } else {
            partition(hostinfo, ':').0
        };
        if hostname.is_empty() {
            return None;
        }
        let (host, percent, zone) = partition(hostname, '%');
        let mut out = host.to_lowercase();
        if percent {
            out.push('%');
            out.push_str(zone);
        }
        Some(out)
    }
}

/// `urllib.parse.urlunsplit((scheme, netloc, path, query, fragment))`.
pub fn urlunsplit(scheme: &str, netloc: &str, path: &str, query: &str, fragment: &str) -> String {
    let mut url = path.to_owned();
    if !netloc.is_empty() {
        if !url.is_empty() && !url.starts_with('/') {
            url.insert(0, '/');
        }
        url = format!("//{netloc}{url}");
    } else if url.starts_with("//")
        || (!scheme.is_empty()
            && USES_NETLOC.contains(&scheme)
            && (url.is_empty() || url.starts_with('/')))
    {
        url = format!("//{url}");
    }
    if !scheme.is_empty() {
        url = format!("{scheme}:{url}");
    }
    if !query.is_empty() {
        url = format!("{url}?{query}");
    }
    if !fragment.is_empty() {
        url = format!("{url}#{fragment}");
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(url: &str) -> SplitResult {
        urlsplit(url).unwrap_or_default()
    }

    #[test]
    fn splits_like_python() {
        let parts = split("HTTPS://Example.com:8080/a/b?q=1#frag");
        assert_eq!(parts.scheme, "https");
        assert_eq!(parts.netloc, "Example.com:8080");
        assert_eq!(parts.path, "/a/b");
        assert_eq!(parts.query, "q=1");
        assert_eq!(parts.fragment, "frag");
        assert_eq!(parts.hostname().as_deref(), Some("example.com"));
    }

    #[test]
    fn no_scheme_means_no_netloc() {
        let parts = split("example.com/user");
        assert_eq!(parts.scheme, "");
        assert_eq!(parts.netloc, "");
        assert_eq!(parts.path, "example.com/user");
        // "1abc:" does not start with a letter, so it is not a scheme.
        assert_eq!(split("1abc:x").scheme, "");
    }

    #[test]
    fn malformed_netlocs_are_refused_with_python_messages() {
        assert_eq!(
            urlsplit("http://[::1/x").err().map(|e| e.0),
            Some("Invalid IPv6 URL".to_owned())
        );
        assert_eq!(
            urlsplit("http://[1.2.3.4]/").err().map(|e| e.0),
            Some("An IPv4 address cannot be in brackets".to_owned())
        );
        assert_eq!(
            urlsplit("http://[zz]/").err().map(|e| e.0),
            Some("'zz' does not appear to be an IPv4 or IPv6 address".to_owned())
        );
        assert!(urlsplit("http://[::1]:80/").is_ok());
        assert!(urlsplit("http://a\u{2100}b/").is_err());
    }

    #[test]
    fn unsplit_drops_empty_parts() {
        assert_eq!(
            urlunsplit("", "example.com", "/a", "", ""),
            "//example.com/a"
        );
        assert_eq!(
            urlunsplit("", "example.com", "a", "", ""),
            "//example.com/a"
        );
        assert_eq!(urlunsplit("", "", "", "", ""), "");
    }
}
