//! One site's fetch sequence and its verdict: `build_site_probe`,
//! `_probe_site`, `_fetch_with_retry` and `classify_response` from
//! `sherlock.py`, and `calibration.probe` (the canary's question).

use std::time::Duration;

use sift_core::detection::{QueryConfidence, evaluate};
use sift_core::result::QueryStatus;
use sift_core::wmn::{
    RequestMethod, SiteRecord, Transport, normalize_username, preferred_transport,
};

use crate::fetch::{FetchResult, Fetcher};

/// `FIRST_ATTEMPT_TIMEOUT_S`: the first attempt's clock when the full timeout
/// is longer; a timeout earns one retry at the full budget.
pub const FIRST_ATTEMPT_TIMEOUT: Duration = Duration::from_secs(25);

/// `WAF_HIT_MSGS`, verbatim. One list for the scan and calibration.
pub const WAF_HIT_MSGS: [&str; 4] = [
    ".loading-spinner{visibility:hidden}body.no-js .challenge-running{display:none}body.dark{background-color:#222;color:#d9d9d9}body.dark a{color:#fff}body.dark a:hover{color:#ee730a;text-decoration:underline}body.dark .lds-ring div{border-color:#999 transparent transparent}body.dark .font-red{color:#b20f03}body.dark",
    "<span id=\"challenge-error-text\">",
    "AwsWafIntegration.forceRefreshToken",
    "{return l.onPageView}}),Object.defineProperty(r,\"perimeterxIdentifiers\",{enumerable:",
];

/// What `await_response` reports when a fetch returned no response at all.
pub const NO_RESPONSE_LABEL: &str = "General Unknown Error";

/// `interpolate_string` for a string.
pub fn interpolate(template: &str, username: &str) -> String {
    template.replace("{}", username)
}

/// The URL a person would open, as the scan reports it.
pub fn profile_url(record: &SiteRecord, site_username: &str) -> String {
    let template = if record.url_profile.is_empty() {
        &record.url
    } else {
        &record.url_profile
    };
    interpolate(template, &site_username.replace(' ', "%20"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeKind {
    Page,
    Api {
        method: String,
        payload: Option<String>,
    },
}

/// One site's probe, as `build_site_probe` builds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeSpec {
    pub kind: ProbeKind,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// The transport recorded on the row.
    pub transport: String,
}

fn headers_of(record: &SiteRecord) -> Vec<(String, String)> {
    record
        .headers
        .as_ref()
        .map(|h| h.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// `build_site_probe`. `fixed` is the engine's `fixed_transport`.
pub fn build_probe(
    fixed: Option<&'static str>,
    record: &SiteRecord,
    site_username: &str,
) -> ProbeSpec {
    let method = match record.request_method {
        RequestMethod::Get => "GET",
        RequestMethod::Post => "POST",
    };
    let payload = record
        .request_payload
        .as_deref()
        .map(|p| interpolate(p, site_username));
    // WMN records have no `urlProbe`: the check URL is `url`.
    let url = interpolate(&record.url, &site_username.replace(' ', "%20"));
    let headers = headers_of(record);
    let transport = fixed.unwrap_or(preferred_transport(record).as_str());
    // page.goto can only issue a GET.
    if transport != Transport::Api.as_str() && method == "GET" {
        return ProbeSpec {
            kind: ProbeKind::Page,
            url,
            headers,
            transport: transport.to_owned(),
        };
    }
    ProbeSpec {
        kind: ProbeKind::Api {
            method: method.to_owned(),
            payload,
        },
        url,
        headers,
        transport: fixed.unwrap_or(Transport::Api.as_str()).to_owned(),
    }
}

async fn fetch_once(engine: &dyn Fetcher, spec: &ProbeSpec, timeout: Duration) -> FetchResult {
    match &spec.kind {
        ProbeKind::Page => engine.fetch_page(&spec.url, &spec.headers, timeout).await,
        ProbeKind::Api { method, payload } => {
            engine
                .fetch_api(
                    method,
                    &spec.url,
                    &spec.headers,
                    timeout,
                    payload.as_deref(),
                )
                .await
        }
    }
}

/// `_fetch_with_retry`: first attempt on a short clock, one retry at the full
/// budget on a timeout, anything else returned as is.
pub async fn fetch_with_retry(
    engine: &dyn Fetcher,
    spec: &ProbeSpec,
    timeout: Duration,
) -> FetchResult {
    if timeout <= FIRST_ATTEMPT_TIMEOUT {
        return fetch_once(engine, spec, timeout).await;
    }
    match fetch_once(engine, spec, FIRST_ATTEMPT_TIMEOUT).await {
        Err(fail) if fail.is_timeout() => fetch_once(engine, spec, timeout).await,
        other => other,
    }
}

/// What one site task hands the consumer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResponse {
    pub result: FetchResult,
    /// The profile page's markup when the hit was found over another URL and
    /// the AI pass wants a body (`profile_text`).
    pub profile_text: Option<String>,
}

/// `_probe_site`: the probe, plus the second look at the profile page when
/// the profile lives elsewhere. Failures of that second look are swallowed.
pub async fn probe_site(
    engine: &dyn Fetcher,
    record: &SiteRecord,
    site_username: &str,
    spec: &ProbeSpec,
    timeout: Duration,
    wants_profile_body: bool,
) -> ProbeResponse {
    let result = fetch_with_retry(engine, spec, timeout).await;
    let response = match &result {
        Ok(Some(response)) => response,
        _ => {
            return ProbeResponse {
                result,
                profile_text: None,
            };
        }
    };
    let can_reach_profile = !record.url_profile.is_empty() && record.url_profile != record.url;
    if !can_reach_profile {
        return ProbeResponse {
            result,
            profile_text: None,
        };
    }
    let verdict = evaluate(
        &record.detection,
        Some(i64::from(response.status)),
        Some(&response.text),
    );
    let url = interpolate(&record.url_profile, &site_username.replace(' ', "%20"));
    if !verdict.is_decided() {
        if let Ok(Some(retried)) = engine.fetch_page(&url, &spec.headers, timeout).await {
            let retried_verdict = evaluate(
                &record.detection,
                Some(i64::from(retried.status)),
                Some(&retried.text),
            );
            if retried_verdict.is_decided() {
                return ProbeResponse {
                    result: Ok(Some(retried)),
                    profile_text: None,
                };
            }
        }
        return ProbeResponse {
            result,
            profile_text: None,
        };
    }
    let mut profile_text = None;
    if wants_profile_body
        && verdict.exists == Some(true)
        && let Ok(Some(page)) = engine.fetch_page(&url, &spec.headers, timeout).await
        && !page.text.is_empty()
    {
        profile_text = Some(page.text);
    }
    ProbeResponse {
        result,
        profile_text,
    }
}

/// `classify_response`: `(status, confidence, error_context)`.
pub fn classify(
    record: &SiteRecord,
    result: &FetchResult,
) -> (QueryStatus, Option<QueryConfidence>, Option<String>) {
    let response = match result {
        Err(fail) => return (QueryStatus::Unknown, None, Some(fail.label.clone())),
        Ok(None) => {
            return (
                QueryStatus::Unknown,
                None,
                Some(NO_RESPONSE_LABEL.to_owned()),
            );
        }
        Ok(Some(response)) => response,
    };
    if WAF_HIT_MSGS.iter().any(|hit| response.text.contains(hit)) {
        return (QueryStatus::Waf, None, None);
    }
    let verdict = evaluate(
        &record.detection,
        Some(i64::from(response.status)),
        Some(&response.text),
    );
    match verdict.exists {
        Some(true) => (QueryStatus::Claimed, Some(verdict.confidence), None),
        Some(false) => (QueryStatus::Available, Some(verdict.confidence), None),
        None => (
            QueryStatus::Unknown,
            Some(verdict.confidence),
            Some(verdict.reason),
        ),
    }
}

/// `calibration.Verdict`, the part the canary reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanaryVerdict {
    Claimed,
    Absent,
    Undecided,
    Waf,
    Error,
}

/// `calibration.probe` for one username, never failing.
pub async fn canary(
    engine: &dyn Fetcher,
    record: &SiteRecord,
    username: &str,
    timeout: Duration,
) -> CanaryVerdict {
    let site_username = normalize_username(username, record.strip_bad_char.as_deref());
    let spec = build_probe(engine.fixed_transport(), record, &site_username);
    let response = probe_site(engine, record, &site_username, &spec, timeout, false).await;
    if matches!(response.result, Err(_) | Ok(None)) {
        return CanaryVerdict::Error;
    }
    match classify(record, &response.result).0 {
        QueryStatus::Claimed => CanaryVerdict::Claimed,
        QueryStatus::Available => CanaryVerdict::Absent,
        QueryStatus::Waf => CanaryVerdict::Waf,
        _ => CanaryVerdict::Undecided,
    }
}
