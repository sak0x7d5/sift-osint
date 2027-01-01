//! One HTTP exchange on the wire, behind a trait.
//!
//! [`HttpClient`] is deliberately small -- one hop, no redirects, no header
//! defaults -- so everything that makes the engine behave like httpx lives in
//! [`crate::engine`] and is shared by any client. That is the seam for an
//! A/B: a client that imitates Chrome's TLS and HTTP/2 fingerprint (`wreq`,
//! say) implements this trait, the engine is built with
//! [`crate::HttpEngine::with_client`], and `calibrate` compares the two.
//! [`ReqwestClient`] (rustls) is the default, because it changes nothing a
//! server can see beyond what any port must (the TLS library).

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::error::{ErrorKind, NetError};
use crate::proxy::reqwest_proxy;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireRequest {
    pub method: String,
    pub url: url::Url,
    /// Sent in this order, with these spellings (as far as the client can:
    /// reqwest title-cases names on HTTP/1).
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    /// The host as httpx reads it from the URL as written (see
    /// [`httpx_host`]) -- what proxy routing compares, NOT `url`'s normalised
    /// host. Empty: derive it from `url`.
    pub route_host: String,
}

/// `httpx.URL(raw).host`: what httpx's NO_PROXY patterns are matched against.
///
/// httpx keeps the host as WRITTEN, lowercased: `0x7f.1`, `2130706433` and
/// `0:0:0:0:0:0:0:1` stay themselves (the `url` crate normalises all three to
/// loopback, which would route them differently), IPv6 loses its brackets,
/// and a host that starts with `xn--` is decoded to Unicode -- so a punycode
/// NO_PROXY entry does not match its own punycode host in httpx, and does not
/// here either. None for a URL with no authority (a relative reference).
pub fn httpx_host(raw: &str) -> Option<String> {
    let rest = match raw.find("://") {
        Some(index) => &raw[index + 3..],
        None => raw.strip_prefix("//")?,
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(bracketed) = host_port.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|c| c.is_ascii_digit()) => host,
            _ => host_port,
        }
    };
    let host = host.to_lowercase();
    if host.starts_with("xn--") {
        let (decoded, result) = idna::domain_to_unicode(&host);
        if result.is_ok() {
            return Some(decoded);
        }
    }
    Some(host)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    /// Already decompressed (gzip, deflate), as httpx decompresses.
    pub body: Vec<u8>,
}

impl WireResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Send one request and read its whole body.
///
/// `timeout` is httpx's kind, not a deadline for the whole exchange: it bounds
/// getting the response head (connect, send, wait) and then each read of the
/// body separately, as httpx's single-value `Timeout` bounds connect, write
/// and every socket read.
pub trait HttpClient: Send + Sync + 'static {
    fn send(
        &self,
        request: WireRequest,
        timeout: Duration,
    ) -> impl Future<Output = Result<WireResponse, NetError>> + Send;
}

/// Where requests go.
///
/// There is deliberately no "ask the environment" setting. httpx resolves
/// environment proxies through `urllib.request.getproxies()`, which on
/// Windows and macOS also reads the SYSTEM proxy (registry / System
/// Configuration), then applies NO_PROXY with its own pattern rules. reqwest
/// as built here reads only environment variables, so leaving the decision
/// to it sent a registry-only proxy user's requests direct -- a privacy
/// difference, not a detail. The caller resolves the table the way httpx does
/// and passes it as [`ProxySetting::Routes`]; reqwest never decides.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ProxySetting {
    /// Straight to the site.
    #[default]
    Direct,
    /// This proxy for every request. `socks5://` is sent as `socks5h://`:
    /// httpx's SOCKS transport always hands the proxy the HOSTNAME, so DNS
    /// happens at the proxy -- which is what keeps a Tor user's lookups off
    /// their own resolver. reqwest's `socks5://` resolves locally, which would
    /// leak them.
    Url(String),
    /// httpx's mount table, most specific first: the first route matching a
    /// request's URL decides, per hop (so a redirect is re-routed, as httpx
    /// re-picks a transport for every request it sends). No match: direct.
    Routes(Vec<ProxyRoute>),
}

impl ProxySetting {
    /// The proxy a request goes through, or None for direct: the first route
    /// matching httpx's view of the URL.
    pub fn proxy_for(&self, scheme: &str, host: &str, port: Option<u16>) -> Option<&str> {
        match self {
            Self::Direct => None,
            Self::Url(url) => Some(url),
            Self::Routes(routes) => route_for(routes, scheme, host, port),
        }
    }
}

fn route_for<'a>(
    routes: &'a [ProxyRoute],
    scheme: &str,
    host: &str,
    port: Option<u16>,
) -> Option<&'a str> {
    routes
        .iter()
        .find(|route| route.matches(scheme, host, port))
        .and_then(|route| route.proxy.as_deref())
}

/// One entry of httpx's mount table (`URLPattern` -> proxy or direct).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyRoute {
    /// "" matches every scheme (httpx's `all://`).
    pub scheme: String,
    /// "" matches every host. `*.example.com` matches subdomains only;
    /// `*example.com` matches the domain and its subdomains; anything else
    /// matches exactly. Lowercase, IPv6 without brackets (as httpx keeps it).
    pub host: String,
    /// None matches every port. httpx drops a scheme's default port.
    pub port: Option<u16>,
    /// None: go direct (a NO_PROXY entry).
    pub proxy: Option<String>,
}

impl ProxyRoute {
    /// `URLPattern.matches`, against httpx's view of the URL: its scheme,
    /// its host as written ([`httpx_host`]) and its non-default port.
    pub fn matches(&self, scheme: &str, host: &str, port: Option<u16>) -> bool {
        if !self.scheme.is_empty() && self.scheme != scheme {
            return false;
        }
        if !self.host.is_empty() {
            let hit = if let Some(domain) = self.host.strip_prefix("*.") {
                host.len() > domain.len() + 1 && host.ends_with(&format!(".{domain}"))
            } else if let Some(domain) = self.host.strip_prefix('*') {
                host == domain || host.ends_with(&format!(".{domain}"))
            } else {
                host == self.host
            };
            if !hit {
                return false;
            }
        }
        !(self.port.is_some() && self.port != port)
    }
}

#[derive(Debug, Clone)]
pub struct ClientConfig {
    pub proxy: ProxySetting,
    /// httpx's `max_keepalive_connections`; the Python engine passes
    /// `max(concurrency, 10)`.
    pub max_idle: usize,
}

impl Default for ClientConfig {
    fn default() -> Self {
        Self {
            proxy: ProxySetting::Direct,
            max_idle: 30,
        }
    }
}

pub struct ReqwestClient {
    routes: Vec<ProxyRoute>,
    /// One client per (proxy, connect timeout), all on ONE cookie jar: httpx
    /// has one jar per client whichever transport a request takes. The
    /// connect timeout is per client because reqwest only offers it there,
    /// and it is what makes a stalled connect -- to the site or to the proxy
    /// -- a ConnectTimeout, as httpx reports it, rather than a read timeout.
    clients: Mutex<HashMap<(Option<String>, Duration), reqwest::Client>>,
    jar: Arc<reqwest::cookie::Jar>,
    max_idle: usize,
}

impl ReqwestClient {
    pub fn new(config: &ClientConfig) -> Result<Self, NetError> {
        let routes = match &config.proxy {
            ProxySetting::Direct => Vec::new(),
            ProxySetting::Url(url) => vec![ProxyRoute {
                scheme: String::new(),
                host: String::new(),
                port: None,
                proxy: Some(url.clone()),
            }],
            ProxySetting::Routes(routes) => routes.clone(),
        };
        // Refused here, before anything is sent, as httpx refuses an unknown
        // proxy scheme in its client constructor.
        for proxy in routes.iter().filter_map(|r| r.proxy.as_deref()) {
            reqwest_proxy(proxy)?;
        }
        Ok(Self {
            routes,
            clients: Mutex::new(HashMap::new()),
            jar: Arc::new(reqwest::cookie::Jar::default()),
            max_idle: config.max_idle.max(1),
        })
    }

    fn build(
        &self,
        proxy: Option<&str>,
        connect_timeout: Duration,
    ) -> Result<reqwest::Client, NetError> {
        let mut builder = reqwest::Client::builder()
            // httpx without the `h2` extra speaks HTTP/1.1 only.
            .http1_only()
            // hyper lowercases header names; title case is the nearest it
            // gets to httpx writing the names as given.
            .http1_title_case_headers()
            // The engine follows redirects itself, the way httpx does.
            .redirect(reqwest::redirect::Policy::none())
            // verify=False in the Python engine.
            .danger_accept_invalid_certs(true)
            .danger_accept_invalid_hostnames(true)
            .cookie_provider(self.jar.clone())
            // What httpx can decode in this install: gzip and deflate, not
            // br or zstd (their packages are not dependencies).
            .gzip(true)
            .deflate(true)
            .brotli(false)
            .pool_max_idle_per_host(self.max_idle)
            .connect_timeout(connect_timeout)
            // Never the environment's proxy: see `ProxySetting`.
            .no_proxy();
        if let Some(url) = proxy {
            // THE shared builder (crate::proxy): socks5 -> socks5h, so no
            // hostname is ever resolved locally when a SOCKS proxy is set.
            builder = builder.proxy(reqwest_proxy(url)?);
        }
        builder
            .build()
            .map_err(|e| NetError::new(ErrorKind::Other, crate::error::describe(&e)))
    }

    /// The proxy a request goes through, or None for direct: the first
    /// route matching httpx's view of the URL.
    pub fn proxy_for(&self, scheme: &str, host: &str, port: Option<u16>) -> Option<&str> {
        route_for(&self.routes, scheme, host, port)
    }

    fn client_for(
        &self,
        request: &WireRequest,
        timeout: Duration,
    ) -> Result<reqwest::Client, NetError> {
        let host = if request.route_host.is_empty() {
            httpx_host(request.url.as_str()).unwrap_or_default()
        } else {
            request.route_host.clone()
        };
        let proxy = self
            .proxy_for(request.url.scheme(), &host, request.url.port())
            .map(str::to_string);
        let key = (proxy, timeout);
        let mut clients = self.clients.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(client) = clients.get(&key) {
            return Ok(client.clone());
        }
        let client = self.build(key.0.as_deref(), timeout)?;
        clients.insert(key, client.clone());
        Ok(client)
    }
}

const HEAD_TIMEOUT_MARGIN: Duration = Duration::from_millis(200);

impl HttpClient for ReqwestClient {
    async fn send(
        &self,
        request: WireRequest,
        timeout: Duration,
    ) -> Result<WireResponse, NetError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|e| NetError::new(ErrorKind::Protocol, e.to_string()))?;
        let mut builder = self
            .client_for(&request, timeout)?
            .request(method, request.url.clone());
        for (name, value) in &request.headers {
            builder = builder.header(name.as_str(), value.as_str());
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        // A little longer than `timeout`, so a stalled CONNECT is reported by
        // reqwest's connect timeout (= `timeout`) as a ConnectTimeout, as
        // httpx reports it; a stall after connecting still ends here.
        let mut response =
            match tokio::time::timeout(timeout + HEAD_TIMEOUT_MARGIN, builder.send()).await {
                Err(_) => {
                    return Err(NetError::new(
                        ErrorKind::Timeout,
                        format!("timed out after {timeout:?} waiting for {}", request.url),
                    ));
                }
                Ok(Err(e)) => return Err(NetError::from_reqwest(&e)),
                Ok(Ok(response)) => response,
            };
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| {
                (
                    k.as_str().to_string(),
                    String::from_utf8_lossy(v.as_bytes()).into_owned(),
                )
            })
            .collect();
        let mut body = Vec::new();
        loop {
            match tokio::time::timeout(timeout, response.chunk()).await {
                Err(_) => {
                    return Err(NetError::new(
                        ErrorKind::Timeout,
                        format!(
                            "timed out after {timeout:?} reading the body of {}",
                            request.url
                        ),
                    ));
                }
                Ok(Err(e)) => {
                    let mut error = NetError::from_reqwest(&e);
                    // A body that stops early is a broken read, never an
                    // empty success (an empty body reads as "marker absent").
                    if error.kind == ErrorKind::Other {
                        error.kind = ErrorKind::Read;
                    }
                    return Err(error);
                }
                Ok(Ok(Some(chunk))) => body.extend_from_slice(&chunk),
                Ok(Ok(None)) => break,
            }
        }
        Ok(WireResponse {
            status,
            headers,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(scheme: &str, host: &str, port: Option<u16>, proxy: Option<&str>) -> ProxyRoute {
        ProxyRoute {
            scheme: scheme.into(),
            host: host.into(),
            port,
            proxy: proxy.map(str::to_string),
        }
    }

    #[test]
    fn routes_match_like_httpx_url_patterns() {
        assert!(route("", "", None, None).matches("http", "a.test", None));
        assert!(route("https", "", None, None).matches("https", "a.test", None));
        assert!(!route("https", "", None, None).matches("http", "a.test", None));
        let sub = route("", "*.example.com", None, None);
        assert!(sub.matches("http", "www.example.com", None));
        assert!(!sub.matches("http", "example.com", None));
        let both = route("", "*example.com", None, None);
        assert!(both.matches("http", "example.com", None));
        assert!(both.matches("http", "www.example.com", None));
        assert!(!both.matches("http", "wwwexample.com", None));
        assert!(route("http", "a.test", Some(8080), None).matches("http", "a.test", Some(8080)));
        assert!(!route("http", "a.test", Some(8080), None).matches("http", "a.test", None));
    }

    #[test]
    fn hosts_are_read_as_httpx_reads_them() {
        // Values measured from httpx 0.28's `httpx.URL(raw).host`.
        for (raw, host) in [
            ("http://0x7f.1:80/x", "0x7f.1"),
            ("http://2130706433:9/x", "2130706433"),
            ("http://[0:0:0:0:0:0:0:1]:9/x", "0:0:0:0:0:0:0:1"),
            ("http://[::1]:9/x", "::1"),
            ("http://bücher.test/x", "bücher.test"),
            ("http://xn--bcher-kva.test/x", "bücher.test"),
            ("http://LOCALHOST./x", "localhost."),
            ("http://u:p@Example.COM:81/x?q#f", "example.com"),
            ("//other.test/path", "other.test"),
        ] {
            assert_eq!(httpx_host(raw).as_deref(), Some(host), "{raw}");
        }
        assert_eq!(httpx_host("/relative"), None);
        // So a NO_PROXY of 127.0.0.1 does not bypass these, as in httpx.
        let bypass = route("", "127.0.0.1", None, None);
        for raw in ["http://0x7f.1/", "http://2130706433/"] {
            assert!(
                !bypass.matches("http", &httpx_host(raw).unwrap(), None),
                "{raw}"
            );
        }
        assert!(!route("", "::1", None, None).matches(
            "http",
            &httpx_host("http://[0:0:0:0:0:0:0:1]/").unwrap(),
            None
        ));
        // And a punycode entry does not match its own punycode host.
        assert!(!route("", "*xn--bcher-kva.test", None, None).matches(
            "http",
            &httpx_host("http://xn--bcher-kva.test/").unwrap(),
            None
        ));
    }

    #[test]
    fn the_first_matching_route_decides() {
        let client = ReqwestClient::new(&ClientConfig {
            proxy: ProxySetting::Routes(vec![
                route("", "*internal.test", None, None),
                route("https", "", None, Some("http://p2:2")),
                route("", "", None, Some("http://p1:1")),
            ]),
            max_idle: 1,
        })
        .unwrap();
        assert_eq!(client.proxy_for("http", "x.internal.test", None), None);
        assert_eq!(
            client.proxy_for("https", "site.test", None),
            Some("http://p2:2")
        );
        assert_eq!(
            client.proxy_for("http", "site.test", None),
            Some("http://p1:1")
        );
        let direct = ReqwestClient::new(&ClientConfig::default()).unwrap();
        assert_eq!(direct.proxy_for("http", "site.test", None), None);
    }

    #[test]
    fn a_proxy_scheme_httpx_refuses_is_refused_before_any_request() {
        for proxy in [
            "socks4://127.0.0.1:1080",
            "socks4a://h:1",
            "socks://h:1",
            "ftp://h:1",
        ] {
            let err = ReqwestClient::new(&ClientConfig {
                proxy: ProxySetting::Url(proxy.into()),
                max_idle: 1,
            })
            .err()
            .expect("refused");
            assert_eq!(err.kind, ErrorKind::InvalidProxy, "{proxy}");
        }
    }
}
