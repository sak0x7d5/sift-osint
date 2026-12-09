//! Why a request failed, sorted the way the scan reports it.
//!
//! The scan stores a short label per unanswered site (`await_response` in
//! `sherlock.py`), and it derives that label from the httpx exception class
//! and, for a connect failure, from words in the message. Each [`ErrorKind`]
//! names the httpx class the Python engine would have raised for the same
//! failure, so the label survives the port:
//!
//! | kind | httpx class | scan label |
//! |---|---|---|
//! | `Timeout`, `ConnectTimeout` | `ReadTimeout`, `ConnectTimeout` | Timeout Error |
//! | `TooManyRedirects` | `TooManyRedirects` | Redirect Loop |
//! | `Proxy` | `ProxyError` | Proxy Error |
//! | `Dns` | `ConnectError` ("getaddrinfo failed ...") | DNS Error |
//! | `Tls` | `ConnectError` ("TLS error ...") | Network / TLS Error |
//! | `Connect` | `ConnectError` | Connection Error |
//! | `Protocol` | `RemoteProtocolError` | Protocol Error |
//! | `Read` | `ReadError` | HTTP Error |
//! | `Decode` | `DecodingError` | HTTP Error |
//! | `UnsupportedProtocol` | `UnsupportedProtocol` | HTTP Error |
//! | `InvalidUrl` | `InvalidURL` | Invalid URL |
//!
//! The DNS and TLS messages carry the words the scan's classifier looks for.
//! The DNS one is accurate, not a costume: hyper's resolver is the system
//! `getaddrinfo`, as Python's is.

use std::error::Error as StdError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// No answer (headers or the next body chunk) within the timeout.
    Timeout,
    /// The TCP/TLS connection itself did not complete within the timeout.
    ConnectTimeout,
    TooManyRedirects,
    /// The proxy refused the tunnel or the SOCKS handshake failed.
    Proxy,
    Dns,
    Tls,
    Connect,
    /// The connection broke while the response was being read.
    Read,
    /// A malformed response, or one the server never finished sending.
    Protocol,
    /// The body could not be decompressed.
    Decode,
    InvalidUrl,
    /// A proxy URL httpx refuses (an unknown scheme): Python's ValueError,
    /// raised before anything is sent.
    InvalidProxy,
    /// Not an `http://` or `https://` URL (including a redirect to one).
    UnsupportedProtocol,
    /// The engine was closed while the request was in flight.
    Closed,
    Other,
}

impl ErrorKind {
    /// Stable name, crossed to Python by the bridge.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::ConnectTimeout => "connect_timeout",
            Self::TooManyRedirects => "too_many_redirects",
            Self::Proxy => "proxy",
            Self::Dns => "dns",
            Self::Tls => "tls",
            Self::Connect => "connect",
            Self::Read => "read",
            Self::Protocol => "protocol",
            Self::Decode => "decode",
            Self::InvalidUrl => "invalid_url",
            Self::InvalidProxy => "invalid_proxy",
            Self::UnsupportedProtocol => "unsupported_protocol",
            Self::Closed => "closed",
            Self::Other => "other",
        }
    }

    pub fn is_timeout(self) -> bool {
        matches!(self, Self::Timeout | Self::ConnectTimeout)
    }
}

/// One failed request. Always a value: it never takes another request, or the
/// engine, down with it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct NetError {
    pub kind: ErrorKind,
    pub message: String,
}

impl NetError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// Sort a reqwest failure. `timeout` is only used for the message.
    pub fn from_reqwest(error: &reqwest::Error) -> Self {
        let chain = describe(error);
        let kind = classify(error, &chain);
        let message = match kind {
            ErrorKind::Dns => format!("getaddrinfo failed: {chain}"),
            ErrorKind::Tls if !chain.to_ascii_lowercase().contains("tls") => {
                format!("TLS error: {chain}")
            }
            _ => chain,
        };
        Self { kind, message }
    }
}

/// The error and every source beneath it, joined with ": ", without the
/// repeats reqwest and hyper produce when an error displays its own source.
pub fn describe(error: &(dyn StdError + 'static)) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut current: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(err) = current {
        let text = err.to_string();
        if !parts.iter().any(|p| p.contains(&text)) {
            parts.push(text);
        }
        current = err.source();
    }
    parts.join(": ")
}

fn has_io_kind(error: &(dyn StdError + 'static), kind: std::io::ErrorKind) -> bool {
    let mut current: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(err) = current {
        if err
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.kind() == kind)
        {
            return true;
        }
        current = err.source();
    }
    false
}

fn has_tls_source(error: &(dyn StdError + 'static)) -> bool {
    let mut current: Option<&(dyn StdError + 'static)> = Some(error);
    while let Some(err) = current {
        if err.downcast_ref::<rustls::Error>().is_some() {
            return true;
        }
        if let Some(io) = err.downcast_ref::<std::io::Error>()
            && io
                .get_ref()
                .is_some_and(|inner| inner.downcast_ref::<rustls::Error>().is_some())
        {
            return true;
        }
        current = err.source();
    }
    false
}

/// hyper's words for a response that is not HTTP, or that stopped early.
/// httpx (h11) raises RemoteProtocolError for both.
const PROTOCOL_WORDS: &[&str] = &[
    "connection closed before message completed",
    "end of file before message length reached",
    "invalid http",
    "parse",
    "message head is too large",
    "unexpected end of file",
    "incomplete",
];

fn classify(error: &reqwest::Error, chain: &str) -> ErrorKind {
    let lower = chain.to_ascii_lowercase();
    if error.is_timeout() {
        return if error.is_connect() {
            ErrorKind::ConnectTimeout
        } else {
            ErrorKind::Timeout
        };
    }
    if error.is_redirect() {
        return ErrorKind::TooManyRedirects;
    }
    // A body that stopped before its Content-Length is a protocol failure
    // to httpx (RemoteProtocolError), even though reqwest reports it through
    // its body decoder.
    if PROTOCOL_WORDS.iter().any(|needle| lower.contains(needle)) {
        return ErrorKind::Protocol;
    }
    if error.is_decode() {
        return ErrorKind::Decode;
    }
    if error.is_builder() {
        // The URL was checked before the request was built, so what is left
        // is a header httpx's h11 would refuse to write.
        return ErrorKind::Protocol;
    }
    if error.is_connect() {
        if has_tls_source(error) {
            return ErrorKind::Tls;
        }
        if lower.contains("dns error") {
            return ErrorKind::Dns;
        }
        // Nothing listening -- at the site or at the proxy. httpx raises
        // ConnectError for both (a dead proxy is "Connection Error" in the
        // database, never "Proxy Error"), so the refusal is checked before
        // the proxy's own words below.
        // (tokio-socks drops the io error and says "failed to create
        // underlying connection" when the proxy itself cannot be reached.)
        if has_io_kind(error, std::io::ErrorKind::ConnectionRefused)
            || lower.contains("refused")
            || lower.contains("failed to create underlying connection")
        {
            return ErrorKind::Connect;
        }
        // The proxy answered and said no: a failed CONNECT tunnel, or a SOCKS
        // reply error. httpx's ProxyError.
        if lower.contains("tunnel") || lower.contains("socks") {
            return ErrorKind::Proxy;
        }
        return ErrorKind::Connect;
    }
    if has_tls_source(error) {
        return ErrorKind::Tls;
    }
    if error.is_body() || error.is_request() {
        return ErrorKind::Read;
    }
    ErrorKind::Other
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_names_are_stable() {
        assert_eq!(ErrorKind::Timeout.as_str(), "timeout");
        assert_eq!(ErrorKind::TooManyRedirects.as_str(), "too_many_redirects");
        assert!(ErrorKind::ConnectTimeout.is_timeout());
        assert!(!ErrorKind::Dns.is_timeout());
    }

    #[test]
    fn describe_drops_repeated_sources() {
        #[derive(Debug)]
        struct Outer(std::io::Error);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "outer: {}", self.0)
            }
        }
        impl StdError for Outer {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                Some(&self.0)
            }
        }
        let error = Outer(std::io::Error::other("inner"));
        assert_eq!(describe(&error), "outer: inner");
    }
}
