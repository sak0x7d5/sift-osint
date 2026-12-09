//! Turning a proxy URL into a reqwest proxy: THE one place it is done.
//!
//! Both fetch engines use this -- `sift-net`'s client and `sift-browser`'s API
//! transport -- so they cannot drift apart again. They did once, and it was a
//! privacy bug: the browser crate handed `socks5://` to reqwest unchanged,
//! and reqwest's `socks5://` resolves the target hostname on the user's own
//! DNS before connecting, while httpx and Playwright both hand the proxy the
//! NAME. A Tor user's lookups went to their ISP.
//!
//! The rules, all httpx's (0.28, `httpx.Proxy`):
//!
//! - accepted schemes: `http`, `https`, `socks5`, `socks5h`. Anything else
//!   (`socks4`, `socks4a`, `socks`, `ftp`, no scheme at all) is refused
//!   before a single request is sent, as httpx refuses it in the client
//!   constructor.
//! - `socks5` is sent as `socks5h`: httpx's SOCKS transport always passes
//!   the hostname to the proxy, so DNS happens there. No hostname is ever
//!   resolved locally when a SOCKS proxy is set.

use crate::error::{ErrorKind, NetError};

/// The proxy schemes httpx accepts.
pub const PROXY_SCHEMES: &[&str] = &["http", "https", "socks5", "socks5h"];

/// The scheme of a proxy URL, lowercased, or "" if it has none.
pub fn proxy_scheme(url: &str) -> String {
    url.split_once("://")
        .map(|(scheme, _)| scheme.to_ascii_lowercase())
        .unwrap_or_default()
}

/// httpx's refusal, `Unknown scheme for proxy URL URL('...')`, if `url` is
/// not a proxy httpx would use.
pub fn check_proxy(url: &str) -> Result<(), NetError> {
    if PROXY_SCHEMES.contains(&proxy_scheme(url).as_str()) {
        Ok(())
    } else {
        Err(NetError::new(
            ErrorKind::InvalidProxy,
            format!("Unknown scheme for proxy URL URL('{url}')"),
        ))
    }
}

/// The URL reqwest is given: `socks5` becomes `socks5h` (remote DNS).
pub fn wire_proxy_url(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("socks5") => {
            format!("socks5h://{rest}")
        }
        _ => url.to_string(),
    }
}

/// A reqwest proxy for every request, by the rules above.
pub fn reqwest_proxy(url: &str) -> Result<reqwest::Proxy, NetError> {
    check_proxy(url)?;
    let wire = wire_proxy_url(url);
    reqwest::Proxy::all(&wire).map_err(|e| {
        NetError::new(
            ErrorKind::InvalidProxy,
            format!("Unsupported proxy {url:?}: {e}"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks5_resolves_at_the_proxy_like_httpx() {
        assert_eq!(
            wire_proxy_url("socks5://127.0.0.1:9050"),
            "socks5h://127.0.0.1:9050"
        );
        assert_eq!(wire_proxy_url("SOCKS5://h:1"), "socks5h://h:1");
        assert_eq!(wire_proxy_url("socks5h://h:1"), "socks5h://h:1");
        assert_eq!(wire_proxy_url("http://h:1"), "http://h:1");
    }

    #[test]
    fn httpx_refused_schemes_are_refused() {
        for url in [
            "socks4://h:1",
            "socks4a://h:1",
            "socks://h:1",
            "ftp://h:1",
            "h:1",
        ] {
            let err = check_proxy(url).unwrap_err();
            assert_eq!(err.kind, ErrorKind::InvalidProxy, "{url}");
            assert_eq!(
                err.message,
                format!("Unknown scheme for proxy URL URL('{url}')")
            );
        }
        for url in ["http://h:1", "HTTPS://h:1", "socks5://h:1", "socks5h://h:1"] {
            assert!(check_proxy(url).is_ok(), "{url}");
            assert!(reqwest_proxy(url).is_ok(), "{url}");
        }
    }
}
