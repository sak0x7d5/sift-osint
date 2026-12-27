//! `HttpEngine`: the Rust counterpart of `http_engine.HttpEngine`.
//!
//! The request it sends is the one `httpx.AsyncClient(headers=DEFAULT_HEADERS,
//! follow_redirects=True, verify=False, proxy=...)` sends, built by httpx's
//! rules (httpx 0.28, `_client.py` / `_models.py`), and the response comes
//! back as the scan reads it: status, decoded text, elapsed. The final URL
//! and headers are kept as well, for the bridge and the parity tests.

use std::time::{Duration, Instant};

use tokio::sync::Semaphore;
use url::Url;

use crate::client::{ClientConfig, HttpClient, ProxySetting, ReqwestClient, WireRequest};
use crate::decode::decode_text;
use crate::error::{ErrorKind, NetError};
use crate::headers::HeaderList;

/// Every result from this engine carries this transport label.
pub const FIXED_TRANSPORT: &str = "http";

/// httpx's `DEFAULT_MAX_REDIRECTS`: 20 redirects are followed, the 21st fails.
pub const MAX_REDIRECTS: usize = 20;

pub const SUPPORTED_METHODS: &[&str] = &["GET", "HEAD", "POST", "PUT"];

/// Schemes both transports can route through (see `http_engine.py`).
pub const SUPPORTED_PROXY_SCHEMES: &[&str] = &["http", "https", "socks5", "socks5h"];

/// A browser-shaped user agent, as `http_engine.DEFAULT_USER_AGENT`.
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
     (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";

/// `http_engine.DEFAULT_HEADERS`, in its order.
pub fn default_headers() -> Vec<(String, String)> {
    vec![
        ("User-Agent".into(), DEFAULT_USER_AGENT.into()),
        (
            "Accept".into(),
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8"
                .into(),
        ),
        ("Accept-Language".into(), "en-US,en;q=0.9".into()),
        ("Upgrade-Insecure-Requests".into(), "1".into()),
    ]
}

/// `http_engine.normalize_proxy`: `host:port` means http.
pub fn normalize_proxy(proxy: Option<&str>) -> Option<String> {
    let proxy = proxy?.trim();
    if proxy.is_empty() {
        return None;
    }
    if proxy.contains("://") {
        Some(proxy.to_string())
    } else {
        Some(format!("http://{proxy}"))
    }
}

/// The message `HttpEngine.__aenter__` raises for a proxy scheme neither
/// transport can use, or None if the scheme is fine.
pub fn proxy_scheme_error(proxy: &str) -> Option<String> {
    let scheme = proxy.split("://").next().unwrap_or("").to_ascii_lowercase();
    (!SUPPORTED_PROXY_SCHEMES.contains(&scheme.as_str())).then(|| {
        format!(
            "Unsupported proxy {proxy:?}: expected one of {}",
            SUPPORTED_PROXY_SCHEMES.join(", ")
        )
    })
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// The engine's own headers, layered over httpx's defaults with httpx's
    /// update rule. [`default_headers`] unless the caller changes the UA.
    pub headers: Vec<(String, String)>,
    pub proxy: ProxySetting,
    /// Bounds `fetch_with_page` / `fetch_with_api`, as the Python engine's
    /// semaphore does. None leaves the bounding to the caller (the bridge:
    /// Python already holds its own semaphore around every fetch).
    pub concurrency: Option<usize>,
    /// Idle keep-alive connections kept per host: httpx's
    /// `max_keepalive_connections`, which the Python engine sets to
    /// `max(concurrency, 10)`.
    pub max_idle: usize,
    pub max_redirects: usize,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            headers: default_headers(),
            proxy: ProxySetting::Direct,
            concurrency: Some(30),
            max_idle: 30,
            max_redirects: MAX_REDIRECTS,
        }
    }
}

/// A request body. JSON arrives already encoded: how a value is serialised
/// (separators, escapes, floats) is the caller's business, and the Python
/// side's `json.dumps` is not something to re-derive here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Body {
    /// `content=`: sent as is, no Content-Type added.
    Content(Vec<u8>),
    /// `json=`: Content-Type `application/json` added if absent.
    Json(Vec<u8>),
}

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub url: String,
    /// Per-request headers, applied with httpx's update rule.
    pub headers: Vec<(String, String)>,
    pub body: Option<Body>,
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Where the redirects ended.
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub content: Vec<u8>,
    pub text: String,
    /// Status and URL of every redirect followed, oldest first.
    pub history: Vec<(u16, String)>,
}

/// What the scan reads off a fetch (`HttpFetchResponse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchResponse {
    pub status: u16,
    pub text: String,
    pub url: String,
    /// Status and URL of every redirect followed, oldest first.
    pub history: Vec<(u16, String)>,
    pub elapsed: Duration,
}

pub struct HttpEngine<C: HttpClient = ReqwestClient> {
    client: C,
    base_headers: HeaderList,
    sem: Option<Semaphore>,
    max_redirects: usize,
}

impl HttpEngine<ReqwestClient> {
    pub fn new(config: EngineConfig) -> Result<Self, NetError> {
        let client = ReqwestClient::new(&ClientConfig {
            proxy: config.proxy.clone(),
            max_idle: config.max_idle,
        })?;
        Ok(Self::with_client(client, config))
    }
}

impl<C: HttpClient> HttpEngine<C> {
    pub const FIXED_TRANSPORT: &'static str = FIXED_TRANSPORT;

    /// The seam for another wire client (see [`crate::client`]).
    pub fn with_client(client: C, config: EngineConfig) -> Self {
        Self {
            client,
            base_headers: HeaderList::httpx_client(&config.headers),
            sem: config.concurrency.map(|n| Semaphore::new(n.max(1))),
            max_redirects: config.max_redirects,
        }
    }

    /// `get_request_fn`'s check: one of the four methods the scan uses.
    pub fn check_method(method: &str) -> Result<String, NetError> {
        let upper = method.to_ascii_uppercase();
        if SUPPORTED_METHODS.contains(&upper.as_str()) {
            Ok(upper)
        } else {
            Err(NetError::new(
                ErrorKind::Other,
                format!("Unsupported request_method: {method}"),
            ))
        }
    }

    /// One request, redirects followed, body read and decoded.
    pub async fn request(&self, request: Request) -> Result<Response, NetError> {
        let mut url = parse_request_url(&request.url)?;
        // httpx's own view of the host, from the URL as written: what proxy
        // routing compares (see client::httpx_host).
        let mut route_host = crate::client::httpx_host(&request.url).unwrap_or_default();
        let mut method = request.method.to_ascii_uppercase();
        let mut headers = self.base_headers.clone();
        headers.update(&request.headers);

        let mut body: Option<Vec<u8>> = None;
        match request.body {
            Some(Body::Content(bytes)) => {
                if !bytes.is_empty() {
                    headers.set_default("Content-Length", &bytes.len().to_string());
                }
                body = Some(bytes);
            }
            Some(Body::Json(bytes)) => {
                headers.set_default("Content-Length", &bytes.len().to_string());
                headers.set_default("Content-Type", "application/json");
                body = Some(bytes);
            }
            None => {}
        }
        let mut auto = Vec::new();
        if !headers.contains("Host") {
            auto.push(("Host".to_string(), netloc(&url)));
        }
        if !headers.contains("Content-Length")
            && matches!(method.as_str(), "POST" | "PUT" | "PATCH")
        {
            auto.push(("Content-Length".to_string(), "0".to_string()));
        }
        headers.prepend(auto);

        let mut history: Vec<(u16, String)> = Vec::new();
        loop {
            if history.len() > self.max_redirects {
                return Err(NetError::new(
                    ErrorKind::TooManyRedirects,
                    "Exceeded maximum allowed redirects.",
                ));
            }
            let wire = WireRequest {
                method: method.clone(),
                url: url.clone(),
                headers: headers.iter().cloned().collect(),
                // An empty `content=` is still "a body" to httpx, but there
                // is nothing to send.
                body: body.clone().filter(|b| !b.is_empty()),
                route_host: route_host.clone(),
            };
            let response = self.client.send(wire, request.timeout).await?;
            let location = response
                .header("location")
                .filter(|_| matches!(response.status, 301 | 302 | 303 | 307 | 308))
                .map(str::to_string);
            let Some(location) = location else {
                let content_type = response.header("content-type").map(str::to_string);
                let text = decode_text(&response.body, content_type.as_deref());
                return Ok(Response {
                    status: response.status,
                    url: url.to_string(),
                    headers: response.headers,
                    content: response.body,
                    text,
                    history,
                });
            };

            // `_build_redirect_request`.
            let next_method = redirect_method(&method, response.status);
            let next_url = redirect_url(&url, &location)?;
            if !same_origin(&next_url, &url) {
                if !is_https_redirect(&url, &next_url) {
                    headers.remove("Authorization");
                }
                headers.set("Host", &netloc(&next_url));
            }
            if next_method != method && next_method == "GET" {
                headers.remove("Content-Length");
                headers.remove("Transfer-Encoding");
                body = None;
            }
            // The jar decides the next hop's cookies, not the last request.
            headers.remove("Cookie");
            history.push((response.status, url.to_string()));
            // A Location with its own authority names the next host as
            // written; a relative one keeps this hop's.
            if let Some(host) = crate::client::httpx_host(location.trim()) {
                route_host = host;
            }
            method = next_method;
            url = next_url;
        }
    }

    async fn permit(&self) -> Result<Option<tokio::sync::SemaphorePermit<'_>>, NetError> {
        match &self.sem {
            Some(sem) => sem
                .acquire()
                .await
                .map(Some)
                .map_err(|_| NetError::new(ErrorKind::Closed, "the engine is closed")),
            None => Ok(None),
        }
    }

    /// What a person would open, as a plain GET. There is no `wait_until`:
    /// there is no page to wait for, and that is this transport's whole cost.
    pub async fn fetch_with_page(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
    ) -> Result<FetchResponse, NetError> {
        self.fetch("GET", url, headers, timeout, None).await
    }

    pub async fn fetch_with_api(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
        body: Option<Body>,
    ) -> Result<FetchResponse, NetError> {
        let method = Self::check_method(method)?;
        self.fetch(&method, url, headers, timeout, body).await
    }

    async fn fetch(
        &self,
        method: &str,
        url: &str,
        headers: &[(String, String)],
        timeout: Duration,
        body: Option<Body>,
    ) -> Result<FetchResponse, NetError> {
        let _permit = self.permit().await?;
        let start = Instant::now();
        let response = self
            .request(Request {
                method: method.to_string(),
                url: url.to_string(),
                headers: headers.to_vec(),
                body,
                timeout,
            })
            .await?;
        Ok(FetchResponse {
            status: response.status,
            text: response.text,
            url: response.url,
            history: response.history,
            elapsed: start.elapsed(),
        })
    }

    /// Stop admitting fetches; ones already running finish.
    pub fn close(&self) {
        if let Some(sem) = &self.sem {
            sem.close();
        }
    }
}

fn parse_request_url(raw: &str) -> Result<Url, NetError> {
    let url = match Url::parse(raw) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) => {
            return Err(NetError::new(
                ErrorKind::UnsupportedProtocol,
                "Request URL is missing an 'http://' or 'https://' protocol.",
            ));
        }
        Err(e) => {
            return Err(NetError::new(
                ErrorKind::InvalidUrl,
                format!("Invalid URL {raw:?}: {e}"),
            ));
        }
    };
    check_scheme(&url)?;
    Ok(url)
}

fn check_scheme(url: &Url) -> Result<(), NetError> {
    if matches!(url.scheme(), "http" | "https") && url.host_str().is_some_and(|h| !h.is_empty()) {
        return Ok(());
    }
    if !matches!(url.scheme(), "http" | "https") {
        return Err(NetError::new(
            ErrorKind::UnsupportedProtocol,
            format!(
                "Request URL has an unsupported protocol '{}://'.",
                url.scheme()
            ),
        ));
    }
    Err(NetError::new(
        ErrorKind::UnsupportedProtocol,
        format!("Request URL is missing a host: {url}"),
    ))
}

/// httpx's `URL.netloc`: host, plus the port only when it is not the default.
fn netloc(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

fn redirect_method(method: &str, status: u16) -> String {
    match status {
        303 | 302 if method != "HEAD" => "GET".to_string(),
        301 if method == "POST" => "GET".to_string(),
        _ => method.to_string(),
    }
}

fn redirect_url(current: &Url, location: &str) -> Result<Url, NetError> {
    let mut next = current.join(location.trim()).map_err(|e| {
        NetError::new(
            ErrorKind::Protocol,
            format!("Invalid URL in location header: {e}."),
        )
    })?;
    // RFC 7231 7.1.2: keep the fragment if the new URL has none.
    if next.fragment().is_none()
        && let Some(fragment) = current.fragment()
    {
        next.set_fragment(Some(fragment));
    }
    check_scheme(&next)?;
    Ok(next)
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

fn is_https_redirect(from: &Url, to: &Url) -> bool {
    from.host_str() == to.host_str()
        && from.scheme() == "http"
        && from.port_or_known_default() == Some(80)
        && to.scheme() == "https"
        && to.port_or_known_default() == Some(443)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_methods_follow_httpx() {
        assert_eq!(redirect_method("POST", 302), "GET");
        assert_eq!(redirect_method("HEAD", 302), "HEAD");
        assert_eq!(redirect_method("PUT", 303), "GET");
        assert_eq!(redirect_method("POST", 301), "GET");
        assert_eq!(redirect_method("PUT", 301), "PUT");
        assert_eq!(redirect_method("POST", 307), "POST");
        assert_eq!(redirect_method("POST", 308), "POST");
    }

    #[test]
    fn redirect_urls_resolve_and_keep_the_fragment() {
        let base = Url::parse("http://a.test/x/y#frag").unwrap();
        assert_eq!(
            redirect_url(&base, "/z").unwrap().as_str(),
            "http://a.test/z#frag"
        );
        assert_eq!(
            redirect_url(&base, "http://b.test/#f2").unwrap().as_str(),
            "http://b.test/#f2"
        );
        assert_eq!(
            redirect_url(&base, "ftp://c.test/").unwrap_err().kind,
            ErrorKind::UnsupportedProtocol
        );
    }

    #[test]
    fn origins_and_the_https_upgrade() {
        let http = Url::parse("http://a.test/").unwrap();
        let https = Url::parse("https://a.test/").unwrap();
        let other = Url::parse("http://a.test:8080/").unwrap();
        assert!(same_origin(
            &http,
            &Url::parse("http://a.test:80/x").unwrap()
        ));
        assert!(!same_origin(&http, &other));
        assert!(is_https_redirect(&http, &https));
        assert!(!is_https_redirect(&https, &http));
        assert_eq!(netloc(&other), "a.test:8080");
        assert_eq!(netloc(&http), "a.test");
    }

    #[test]
    fn proxy_rules_match_the_python_engine() {
        assert_eq!(
            normalize_proxy(Some(" 127.0.0.1:8080 ")).as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(normalize_proxy(Some("   ")), None);
        assert_eq!(normalize_proxy(None), None);
        assert!(proxy_scheme_error("socks5h://h:1").is_none());
        assert_eq!(
            proxy_scheme_error("ftp://h:1").unwrap(),
            "Unsupported proxy \"ftp://h:1\": expected one of http, https, socks5, socks5h"
        );
    }

    #[test]
    fn url_errors_match_httpx() {
        assert_eq!(
            parse_request_url("example.test/x").unwrap_err().kind,
            ErrorKind::UnsupportedProtocol
        );
        assert_eq!(
            parse_request_url("ftp://x/").unwrap_err().kind,
            ErrorKind::UnsupportedProtocol
        );
        assert_eq!(
            parse_request_url("http://[::1/").unwrap_err().kind,
            ErrorKind::InvalidUrl
        );
        assert_eq!(
            HttpEngine::<ReqwestClient>::check_method("trace")
                .unwrap_err()
                .message,
            "Unsupported request_method: trace"
        );
    }
}
