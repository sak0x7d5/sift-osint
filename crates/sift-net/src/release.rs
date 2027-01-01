//! The newest published release of sift-osint, for "a new version is out".
//!
//! One request to GitHub, and nothing is downloaded or installed. It has its
//! own client because the scan's is wrong for it: a scan ignores certificate
//! errors, since a site with an expired one still answers the question, but an
//! answer that sends someone to a download must come from the real GitHub.
//!
//! `releases/latest` never names a draft or a pre-release, and only a tag
//! shaped `vX.Y.Z` is believed, so a release candidate is never offered. The
//! page to open is built from that checked tag, not taken from the answer.

use std::time::Duration;

use crate::client::ProxySetting;
use crate::error::{ErrorKind, NetError, describe};
use crate::proxy::reqwest_proxy;

/// GitHub's answer for the newest published release.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/sak0x7d5/sift-osint/releases/latest";

/// The host in [`LATEST_RELEASE_URL`], for picking its proxy.
const RELEASE_HOST: &str = "api.github.com";

/// Where a release's notes and installer are; the tag follows.
const RELEASE_PAGE: &str = "https://github.com/sak0x7d5/sift-osint/releases/tag/";

/// The real answer is a few kilobytes. A larger one is not read.
const MAX_ANSWER_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Without the `v`, as `sift-osint --version` prints it.
    pub version: String,
    /// The release's page, with its notes and its installer.
    pub page: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ReleaseError {
    #[error("{0}")]
    Net(#[from] NetError),
    #[error("GitHub answered with HTTP {0}")]
    Status(u16),
    #[error("GitHub's answer could not be read: {0}")]
    Answer(String),
}

/// `X.Y.Z` or `vX.Y.Z` as numbers; None for anything else (`v1.0.0-rc1`,
/// `nightly`), which is never compared, so never offered.
pub fn parse_version(text: &str) -> Option<[u64; 3]> {
    let mut parts = text.strip_prefix('v').unwrap_or(text).split('.');
    let mut number = || {
        let part = parts.next()?;
        let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
        digits.then(|| part.parse().ok()).flatten()
    };
    let version = [number()?, number()?, number()?];
    parts.next().is_none().then_some(version)
}

/// Whether `latest` is a later version than `installed`: compared as numbers,
/// so 0.10.0 is later than 0.9.0, and a build ahead of the last release is
/// not told to go back.
pub fn is_newer(latest: &str, installed: &str) -> bool {
    match (parse_version(latest), parse_version(installed)) {
        (Some(latest), Some(installed)) => latest > installed,
        _ => false,
    }
}

/// The proxy for this one question when Settings name none: the system's, by
/// the rules a scan follows ([`crate::system_proxy_setting`]), NO_PROXY
/// included. None: direct.
pub fn system_release_proxy() -> Option<String> {
    release_proxy(&crate::system_proxy_setting())
}

fn release_proxy(system: &ProxySetting) -> Option<String> {
    system
        .proxy_for("https", RELEASE_HOST, None)
        .map(str::to_owned)
}

/// The newest published release, through `proxy` when there is one.
/// Ok(None) when nothing has been published, or its tag is not a plain
/// version.
pub async fn latest_release(
    proxy: Option<&str>,
    timeout: Duration,
) -> Result<Option<Release>, ReleaseError> {
    let client = client(proxy, timeout, true)?;
    fetch(&client, LATEST_RELEASE_URL).await
}

fn client(
    proxy: Option<&str>,
    timeout: Duration,
    https_only: bool,
) -> Result<reqwest::Client, NetError> {
    let mut builder = reqwest::Client::builder()
        .https_only(https_only)
        .timeout(timeout)
        // GitHub refuses a request without one. It names the program only.
        .user_agent("sift-osint")
        // reqwest never decides, as for a scan: the caller has already
        // picked between Settings and the system's proxy.
        .no_proxy();
    if let Some(url) = proxy {
        builder = builder.proxy(reqwest_proxy(url)?);
    }
    builder
        .build()
        .map_err(|e| NetError::new(ErrorKind::Other, describe(&e)))
}

async fn fetch(client: &reqwest::Client, url: &str) -> Result<Option<Release>, ReleaseError> {
    let mut response = client
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| NetError::from_reqwest(&e))?;
    match response.status().as_u16() {
        200 => {}
        // No release has been published yet.
        404 => return Ok(None),
        status => return Err(ReleaseError::Status(status)),
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| NetError::from_reqwest(&e))?
    {
        if body.len() + chunk.len() > MAX_ANSWER_BYTES {
            return Err(ReleaseError::Answer("it is too large".to_owned()));
        }
        body.extend_from_slice(&chunk);
    }
    release_from(&body)
}

fn release_from(body: &[u8]) -> Result<Option<Release>, ReleaseError> {
    let answer: serde_json::Value =
        serde_json::from_slice(body).map_err(|e| ReleaseError::Answer(e.to_string()))?;
    let tag = answer
        .get("tag_name")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| ReleaseError::Answer("it names no version".to_owned()))?;
    if parse_version(tag).is_none() {
        return Ok(None);
    }
    Ok(Some(Release {
        version: tag.strip_prefix('v').unwrap_or(tag).to_owned(),
        page: format!("{RELEASE_PAGE}{tag}"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::ProxyRoute;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("0.3.0", "0.3.0"));
        assert!(!is_newer("0.2.9", "0.3.0"));
    }

    #[test]
    fn only_a_plain_version_is_believed() {
        for text in [
            "",
            "v",
            "0.3",
            "0.3.0.1",
            "0.3.0-rc1",
            "v0.3.x",
            "+1.0.0",
            "vv1.0.0",
            "1..0",
            "99999999999999999999.0.0",
            "nightly",
        ] {
            assert_eq!(parse_version(text), None, "{text}");
            assert!(!is_newer(text, "0.0.1"), "{text}");
        }
        assert!(!is_newer("1.0.0", "unknown"));
    }

    #[test]
    fn the_page_is_built_from_the_checked_tag() {
        let body = br#"{"tag_name": "v0.4.0", "html_url": "https://evil.example/x"}"#;
        assert_eq!(
            release_from(body).unwrap(),
            Some(Release {
                version: "0.4.0".to_owned(),
                page: "https://github.com/sak0x7d5/sift-osint/releases/tag/v0.4.0".to_owned(),
            })
        );
        let odd = br#"{"tag_name": "v0.4.0/../../evil"}"#;
        assert_eq!(release_from(odd).unwrap(), None);
        assert!(release_from(b"{}").is_err());
        assert!(release_from(b"<html>").is_err());
    }

    #[test]
    fn the_system_proxy_is_picked_as_for_a_scan() {
        assert!(LATEST_RELEASE_URL.starts_with(&format!("https://{RELEASE_HOST}/")));
        let route = |scheme: &str, host: &str, proxy: Option<&str>| ProxyRoute {
            scheme: scheme.to_owned(),
            host: host.to_owned(),
            port: None,
            proxy: proxy.map(str::to_owned),
        };
        let office = route("https", "", Some("http://proxy.corp:3128"));
        let plain = route("http", "", Some("http://other:1"));
        let exempt = route("", "*github.com", None);
        let picked = |routes: Vec<ProxyRoute>| release_proxy(&ProxySetting::Routes(routes));
        assert_eq!(
            picked(vec![plain.clone(), office.clone()]).as_deref(),
            Some("http://proxy.corp:3128")
        );
        assert_eq!(picked(vec![plain]), None);
        assert_eq!(picked(vec![exempt, office]), None);
        assert_eq!(release_proxy(&ProxySetting::Direct), None);
    }

    /// One answer to one request; gives back what was asked.
    async fn serve(answer: String) -> (String, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/latest", listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut seen = Vec::new();
            let mut buffer = [0u8; 4096];
            while !seen.windows(4).any(|w| w == b"\r\n\r\n") {
                let read = stream.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                seen.extend_from_slice(&buffer[..read]);
            }
            let _ = stream.write_all(answer.as_bytes()).await;
            String::from_utf8_lossy(&seen).to_lowercase()
        });
        (url, task)
    }

    fn answer(status: u16, body: &str) -> String {
        format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    async fn ask(status: u16, body: &str) -> (Result<Option<Release>, ReleaseError>, String) {
        let (url, server) = serve(answer(status, body)).await;
        let client = client(None, Duration::from_secs(5), false).unwrap();
        (fetch(&client, &url).await, server.await.unwrap())
    }

    #[tokio::test]
    async fn the_request_names_the_program_and_nothing_else() {
        let (release, seen) = ask(200, r#"{"tag_name": "v0.4.0"}"#).await;
        assert_eq!(release.unwrap().unwrap().version, "0.4.0");
        assert!(seen.contains("user-agent: sift-osint\r\n"), "{seen}");
        assert!(!seen.contains("cookie"), "{seen}");
    }

    #[tokio::test]
    async fn nothing_published_is_not_an_error_but_a_refusal_is() {
        assert_eq!(ask(404, "{}").await.0.unwrap(), None);
        assert!(matches!(
            ask(403, "{}").await.0,
            Err(ReleaseError::Status(403))
        ));
    }

    #[tokio::test]
    async fn an_oversized_answer_is_not_read() {
        let body = " ".repeat(MAX_ANSWER_BYTES + 1);
        assert!(matches!(
            ask(200, &body).await.0,
            Err(ReleaseError::Answer(_))
        ));
    }

    #[tokio::test]
    async fn the_proxy_in_settings_is_used_and_plain_http_is_refused() {
        let (url, server) = serve(answer(502, "")).await;
        let proxy = url.trim_end_matches("/latest").to_owned();
        let failed = latest_release(Some(&proxy), Duration::from_secs(5)).await;
        assert!(failed.is_err());
        let seen = server.await.unwrap();
        assert!(seen.starts_with("connect api.github.com:443"), "{seen}");

        let direct = client(None, Duration::from_secs(5), true).unwrap();
        assert!(fetch(&direct, "http://127.0.0.1:9/latest").await.is_err());
        assert!(client(Some("socks4://h:1"), Duration::from_secs(5), true).is_err());
    }
}
