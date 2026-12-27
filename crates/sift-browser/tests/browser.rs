//! Hermetic integration tests against a local HTTP server started per test.
//!
//! Tests that need the real CloakBrowser binary skip (pass with a notice) when
//! it is not installed, so a clean CI runner stays green -- which also means CI
//! does NOT exercise them; they run on a machine with the browser installed.
//! The API-transport tests need no browser and always run.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{any, get};
use sift_browser::engine::{api_request, build_api_client};
use sift_browser::install::{InstallConfig, resolve_installed};
use sift_browser::{
    BrowserEngine, EngineConfig, FetchError, RequestMethod, RequestPayload, WaitUntil,
};

#[derive(Default)]
struct Counters {
    in_flight: AtomicUsize,
    peak: AtomicUsize,
}

const JS_PAGE: &str = r#"<!doctype html><html><head><title>js</title></head><body><div id="root"></div>
<script>
document.addEventListener('DOMContentLoaded', () => {
  document.getElementById('root').innerHTML = '<span id="dcl">rendered-by-js-dcl</span>';
});
window.addEventListener('load', () => {
  const p = document.createElement('p'); p.textContent = 'rendered-by-js-onload';
  document.body.appendChild(p);
});
</script></body></html>"#;

fn header_dump(headers: &HeaderMap) -> String {
    let mut pairs: Vec<(String, String)> = headers
        .iter()
        .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or("").to_string()))
        .collect();
    pairs.sort();
    serde_json::to_string(&pairs.into_iter().collect::<HashMap<_, _>>()).unwrap()
}

async fn slow(
    State(c): State<Arc<Counters>>,
    Query(q): Query<HashMap<String, u64>>,
) -> Html<&'static str> {
    let now = c.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
    c.peak.fetch_max(now, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(q.get("ms").copied().unwrap_or(3000))).await;
    c.in_flight.fetch_sub(1, Ordering::SeqCst);
    Html("<html><body>slow</body></html>")
}

async fn echo(method: Method, headers: HeaderMap, body: String) -> Response {
    let out = serde_json::json!({
        "method": method.as_str(),
        "headers": serde_json::from_str::<serde_json::Value>(&header_dump(&headers)).unwrap(),
        "body": body,
    });
    (
        [(header::CONTENT_TYPE, "application/json")],
        out.to_string(),
    )
        .into_response()
}

/// Start the fixture server; returns its base URL and the concurrency counters.
async fn server() -> (String, Arc<Counters>) {
    let counters = Arc::new(Counters::default());
    let app = Router::new()
        .route(
            "/ok",
            get(|| async { Html("<!doctype html><html><head><title>ok</title></head><body><h1>hello ok</h1></body></html>") }),
        )
        .route(
            "/404",
            get(|| async { (StatusCode::NOT_FOUND, Html("<html><body><h1>not here</h1></body></html>")) }),
        )
        .route(
            "/500",
            get(|| async { (StatusCode::INTERNAL_SERVER_ERROR, Html("<html><body>boom</body></html>")) }),
        )
        .route("/500empty", get(|| async { StatusCode::INTERNAL_SERVER_ERROR }))
        .route("/r/301", get(|| async { Redirect::permanent("/r/302") }))
        .route("/r/302", get(|| async { Redirect::temporary("/ok") }))
        .route("/r/to404", get(|| async { Redirect::permanent("/r/to404b") }))
        .route("/r/to404b", get(|| async { Redirect::temporary("/404") }))
        .route("/js", get(|| async { Html(JS_PAGE) }))
        .route(
            "/headers",
            get(|headers: HeaderMap| async move {
                Html(format!("<html><body><pre>{}</pre></body></html>", header_dump(&headers)))
            }),
        )
        .route(
            "/json",
            get(|| async { ([(header::CONTENT_TYPE, "application/json")], r#"{"user":"x","exists":true}"#) }),
        )
        .route(
            "/download",
            get(|| async {
                (
                    [
                        (header::CONTENT_TYPE, "application/json"),
                        (header::CONTENT_DISPOSITION, "attachment; filename=x.json"),
                    ],
                    r#"{"reason":"taken"}"#,
                )
            }),
        )
        .route("/204", get(|| async { StatusCode::NO_CONTENT }))
        .route(
            "/setcookie",
            get(|| async {
                (
                    StatusCode::FOUND,
                    [
                        (header::LOCATION, "/readcookie"),
                        (header::SET_COOKIE, "sid=abc123; Path=/"),
                    ],
                )
            }),
        )
        .route(
            "/readcookie",
            get(|headers: HeaderMap| async move {
                let cookie = headers
                    .get(header::COOKIE)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("NO-COOKIE")
                    .to_string();
                Html(format!("<html><body><pre>{cookie}</pre></body></html>"))
            }),
        )
        .route("/slow", get(slow))
        // DOMContentLoaded at once, `load` held open by an image that takes
        // 30s: the shape of ADVFN and Genius, whose ad and tracker requests
        // keep `load` from firing.
        .route(
            "/load-never",
            get(|| async {
                Html("<!doctype html><html><body><h1>dcl-marker</h1><img src=\"/slow?ms=30000\"></body></html>")
            }),
        )
        .route("/echo", any(echo))
        .with_state(counters.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), counters)
}

/// Launch the real browser, or None (test skipped) if it is not installed.
async fn engine(concurrency: usize) -> Option<BrowserEngine> {
    let installed = InstallConfig::from_env()
        .ok()
        .and_then(|c| resolve_installed(&c).ok().flatten());
    let Some(executable) = installed else {
        eprintln!("SKIPPED: CloakBrowser is not installed on this machine");
        return None;
    };
    let config = EngineConfig {
        concurrency,
        executable: Some(executable),
        ..EngineConfig::default()
    };
    Some(
        BrowserEngine::launch(config)
            .await
            .expect("browser launches"),
    )
}

const T: Duration = Duration::from_secs(20);

fn no_headers() -> HashMap<String, String> {
    HashMap::new()
}

#[tokio::test(flavor = "multi_thread")]
async fn page_statuses_are_the_final_main_document_status() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let h = no_headers();
    let cases = [
        ("/ok", 200, "/ok"),
        ("/404", 404, "/404"),
        ("/500", 500, "/500"),
        ("/r/301", 200, "/ok"),
        ("/r/to404", 404, "/404"),
    ];
    for (path, status, final_path) in cases {
        let resp = engine
            .fetch_with_page(&format!("{base}{path}"), &h, T)
            .await
            .unwrap_or_else(|e| panic!("{path}: {e}"))
            .expect("a document response");
        assert_eq!(resp.status, status, "{path}");
        assert_eq!(resp.final_url, format!("{base}{final_path}"), "{path}");
        let hops: &[(u16, &str)] = match path {
            "/r/301" => &[(308, "/r/301"), (307, "/r/302")],
            "/r/to404" => &[(308, "/r/to404"), (307, "/r/to404b")],
            _ => &[],
        };
        let hops: Vec<_> = hops
            .iter()
            .map(|(code, path)| (*code, format!("{base}{path}")))
            .collect();
        assert_eq!(resp.redirects, hops, "{path}");
    }
    let ok = engine
        .fetch_with_page(&format!("{base}/ok"), &h, T)
        .await
        .unwrap()
        .unwrap();
    assert!(
        ok.text
            .starts_with("<!DOCTYPE html><html><head><title>ok</title>"),
        "{}",
        ok.text
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_error_status_with_an_empty_body_is_a_navigation_error_as_in_playwright() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let err = engine
        .fetch_with_page(&format!("{base}/500empty"), &no_headers(), T)
        .await
        .unwrap_err();
    assert_eq!(
        err,
        FetchError::Navigation("net::ERR_HTTP_RESPONSE_CODE_FAILURE".into())
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_download_fails_at_once_as_in_playwright() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let started = std::time::Instant::now();
    let err = engine
        .fetch_with_page(&format!("{base}/download"), &no_headers(), T)
        .await
        .unwrap_err();
    assert_eq!(err, FetchError::Navigation("Download is starting".into()));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn returns_the_rendered_dom_not_the_raw_body() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let resp = engine
        .fetch_with_page(&format!("{base}/js"), &no_headers(), T)
        .await
        .unwrap()
        .unwrap();
    // The raw body ships an empty root; only the rendered DOM has it filled,
    // and only the DOM has the paragraph the load handler appended.
    assert!(JS_PAGE.contains(r#"<div id="root"></div>"#));
    assert!(
        resp.text
            .contains(r#"<div id="root"><span id="dcl">rendered-by-js-dcl</span></div>"#),
        "{}",
        resp.text
    );
    assert!(
        resp.text.contains("<p>rendered-by-js-onload</p></body>"),
        "{}",
        resp.text
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sends_the_rules_extra_headers() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let mut h = HashMap::new();
    h.insert("X-Sift-Test".to_string(), "yes-1".to_string());
    let resp = engine
        .fetch_with_page(&format!("{base}/headers"), &h, T)
        .await
        .unwrap()
        .unwrap();
    assert!(
        resp.text.contains(r#""x-sift-test":"yes-1""#),
        "{}",
        resp.text
    );
    // The browser's own headers are still there, unmodified.
    assert!(
        resp.text.contains(r#""sec-fetch-mode":"navigate""#),
        "{}",
        resp.text
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_page_times_out_and_the_engine_keeps_working() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let h = no_headers();
    let err = engine
        .fetch_with_page(
            &format!("{base}/slow?ms=4000"),
            &h,
            Duration::from_millis(800),
        )
        .await
        .unwrap_err();
    assert_eq!(err, FetchError::Timeout(Duration::from_millis(800)));
    let ok = engine
        .fetch_with_page(&format!("{base}/slow?ms=200"), &h, T)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ok.status, 200);
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_non_html_response_comes_back_as_the_browsers_rendering() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let resp = engine
        .fetch_with_page(&format!("{base}/json"), &no_headers(), T)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resp.status, 200);
    assert!(
        resp.text
            .contains(r#"<pre>{"user":"x","exists":true}</pre>"#),
        "{}",
        resp.text
    );
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn forty_fetches_never_exceed_a_limit_of_thirty() {
    let (base, counters) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let engine = Arc::new(engine);
    // A different host per fetch: Chromium allows only 6 connections per
    // host, so 40 fetches of one host would measure its socket pool, not our
    // limit. Chromium resolves every `*.localhost` to loopback itself.
    let port = base.rsplit(':').next().unwrap().to_string();
    let tasks: Vec<_> = (0..40)
        .map(|i| {
            let engine = engine.clone();
            let url = format!("http://t{i}.localhost:{port}/slow?ms=1500");
            tokio::spawn(async move { engine.fetch_with_page(&url, &HashMap::new(), T).await })
        })
        .collect();
    for task in tasks {
        let resp = task.await.unwrap().unwrap().unwrap();
        assert_eq!(resp.status, 200);
    }
    let server_peak = counters.peak.load(Ordering::SeqCst);
    assert!(server_peak <= 30, "server saw {server_peak} at once");
    assert!(server_peak > 1, "fetches did run concurrently");
    assert!(
        engine.peak_open_tabs() <= 30,
        "{} tabs",
        engine.peak_open_tabs()
    );
    Arc::try_unwrap(engine).ok().unwrap().close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crashed_tab_is_reported_and_isolated() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let h = no_headers();
    let crashed = engine.fetch_with_page("chrome://crash", &h, T).await;
    assert!(
        matches!(
            crashed,
            Err(FetchError::Crashed | FetchError::Detached | FetchError::Navigation(_))
        ),
        "{crashed:?}"
    );
    let ok = engine
        .fetch_with_page(&format!("{base}/ok"), &h, T)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ok.status, 200);
    engine.close().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn dropping_the_engine_leaves_no_browser_process() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    engine
        .fetch_with_page(&format!("{base}/ok"), &no_headers(), T)
        .await
        .unwrap();
    let pids = engine.process_ids();
    let profile = engine.profile_dir().unwrap().to_string_lossy().into_owned();
    assert!(pids.len() >= 2, "expected a process tree, got {pids:?}");
    // An escapee would name our profile without being in the job. (Not every
    // job member names it -- some helper processes carry no profile switch.)
    let named = processes_naming(&profile);
    assert!(!named.is_empty());
    let escaped: Vec<u32> = named
        .iter()
        .copied()
        .filter(|p| !pids.contains(p))
        .collect();
    assert!(
        escaped.is_empty(),
        "outside the job: {escaped:?} (job: {pids:?})"
    );
    // No close(): this is the panic / early-return path.
    let dropped = std::time::Instant::now();
    drop(engine);
    // Keyed on the unique profile path, not on pids: on a busy machine a pid
    // can be reused by an unrelated process within seconds.
    let mut left = processes_naming(&profile);
    while !left.is_empty() && dropped.elapsed() < Duration::from_secs(10) {
        tokio::time::sleep(Duration::from_millis(250)).await;
        left = processes_naming(&profile);
    }
    eprintln!("browser tree gone {:?} after drop", dropped.elapsed());
    assert!(left.is_empty(), "survived the drop: {left:?}");
    // Drop waits for the exit before removing the profile, so on Windows
    // (files locked until exit) it does not pile up in %TEMP%.
    assert!(
        !std::path::Path::new(&profile).exists(),
        "profile dir left behind: {profile}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn close_also_removes_the_profile_dir() {
    let Some(engine) = engine(30).await else {
        return;
    };
    let profile = engine.profile_dir().unwrap().to_path_buf();
    assert!(profile.exists());
    engine.close().await;
    assert!(
        !profile.exists(),
        "profile dir left behind: {}",
        profile.display()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_204_fails_at_once_as_in_playwright() {
    let (base, _) = server().await;
    let Some(engine) = engine(30).await else {
        return;
    };
    let started = std::time::Instant::now();
    let err = engine
        .fetch_with_page(&format!("{base}/204"), &no_headers(), T)
        .await
        .unwrap_err();
    // Measured under Playwright: `Page.goto: net::ERR_ABORTED`.
    assert_eq!(err, FetchError::Navigation("net::ERR_ABORTED".into()));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "held its slot for {:?}",
        started.elapsed()
    );
    // And the slot is free: the engine still fetches.
    let ok = engine
        .fetch_with_page(&format!("{base}/ok"), &no_headers(), T)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ok.status, 200);
    engine.close().await;
}

/// Pids of running processes whose command line names `needle`.
fn processes_naming(needle: &str) -> Vec<u32> {
    #[cfg(windows)]
    let out = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Get-CimInstance Win32_Process | ForEach-Object { \"$($_.ProcessId) $($_.CommandLine)\" }",
        ])
        .output();
    #[cfg(unix)]
    let out = std::process::Command::new("ps")
        .args(["-A", "-o", "pid=,args="])
        .output();
    out.map(|o| {
        String::from_utf8_lossy(&o.stdout)
            .lines()
            .filter(|l| l.contains(needle) && !l.contains("Get-CimInstance"))
            .filter_map(|l| l.split_whitespace().next()?.parse().ok())
            .collect()
    })
    .unwrap_or_default()
}

// --- API transport: no browser needed, always runs. ---

const CHROME_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/146.0.0.0 Safari/537.36";

async fn api(
    base: &str,
    method: RequestMethod,
    payload: Option<RequestPayload>,
) -> serde_json::Value {
    let client = build_api_client(CHROME_UA, None).unwrap();
    let mut h = HashMap::new();
    h.insert("X-Custom".to_string(), "1".to_string());
    let resp = api_request(
        &client,
        method,
        &format!("{base}/echo"),
        &h,
        T,
        payload.as_ref(),
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 200);
    if method == RequestMethod::Head {
        assert_eq!(resp.text, "");
        return serde_json::Value::Null;
    }
    serde_json::from_str(&resp.text).unwrap()
}

#[tokio::test]
async fn api_requests_carry_playwrights_measured_defaults() {
    let (base, _) = server().await;
    let get = api(&base, RequestMethod::Get, None).await;
    assert_eq!(get["method"], "GET");
    assert_eq!(get["headers"]["accept"], "*/*");
    assert_eq!(get["headers"]["accept-encoding"], "gzip,deflate,br");
    assert_eq!(get["headers"]["user-agent"], CHROME_UA);
    assert_eq!(get["headers"]["x-custom"], "1");
    assert_eq!(get["body"], "");
    api(&base, RequestMethod::Head, None).await;
}

#[tokio::test]
async fn api_payloads_are_typed_as_playwright_types_them() {
    let (base, _) = server().await;
    let text = api(
        &base,
        RequestMethod::Post,
        Some(RequestPayload::Text(r#"{"a":1}"#.into())),
    )
    .await;
    assert_eq!(text["headers"]["content-type"], "application/octet-stream");
    assert_eq!(text["body"], r#"{"a":1}"#);
    let json = api(
        &base,
        RequestMethod::Post,
        Some(RequestPayload::Json(serde_json::json!({"a": 1}))),
    )
    .await;
    assert_eq!(json["headers"]["content-type"], "application/json");
    assert_eq!(json["body"], r#"{"a":1}"#);
    let put = api(
        &base,
        RequestMethod::Put,
        Some(RequestPayload::Text("plain".into())),
    )
    .await;
    assert_eq!(put["method"], "PUT");
    assert_eq!(put["body"], "plain");
}

#[tokio::test]
async fn api_keeps_cookies_across_a_redirect_and_later_requests() {
    let (base, _) = server().await;
    let client = build_api_client(CHROME_UA, None).unwrap();
    let h = HashMap::new();
    // Measured under Playwright: the cookie set on the 302 is sent to the
    // redirect target, and on the next request.
    let first = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/setcookie"),
        &h,
        T,
        None,
    )
    .await
    .unwrap();
    assert_eq!(first.final_url, format!("{base}/readcookie"));
    assert!(
        first.text.contains("<pre>sid=abc123</pre>"),
        "{}",
        first.text
    );
    let again = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/readcookie"),
        &h,
        T,
        None,
    )
    .await
    .unwrap();
    assert!(
        again.text.contains("<pre>sid=abc123</pre>"),
        "{}",
        again.text
    );
    // The jar is per client, i.e. per engine.
    let other = build_api_client(CHROME_UA, None).unwrap();
    let fresh = api_request(
        &other,
        RequestMethod::Get,
        &format!("{base}/readcookie"),
        &h,
        T,
        None,
    )
    .await
    .unwrap();
    assert!(fresh.text.contains("NO-COOKIE"), "{}", fresh.text);
}

/// A server that promises a long body, sends a few bytes, and hangs up.
async fn truncating_server() -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf).await;
            let _ = sock
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 100000\r\n\r\n<html><body>partial",
                )
                .await;
            let _ = sock.shutdown().await;
        }
    });
    format!("http://{addr}")
}

#[tokio::test]
async fn api_body_read_failure_is_an_error_not_an_empty_success() {
    let base = truncating_server().await;
    let client = build_api_client(CHROME_UA, None).unwrap();
    // Measured under Playwright: `APIRequestContext.get: aborted`.
    let result = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/x"),
        &HashMap::new(),
        T,
        None,
    )
    .await;
    assert!(matches!(result, Err(FetchError::Request(_))), "{result:?}");
}

#[tokio::test]
async fn api_follows_redirects_to_the_final_status() {
    let (base, _) = server().await;
    let client = build_api_client(CHROME_UA, None).unwrap();
    let resp = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/r/to404"),
        &HashMap::new(),
        T,
        None,
    )
    .await
    .unwrap();
    assert_eq!(resp.status, 404);
    assert_eq!(resp.final_url, format!("{base}/404"));
    assert_eq!(
        resp.redirects,
        [
            (308, format!("{base}/r/to404")),
            (307, format!("{base}/r/to404b"))
        ]
    );
    // The client is shared; one request's redirects are never another's.
    let direct = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/ok"),
        &HashMap::new(),
        T,
        None,
    )
    .await
    .unwrap();
    assert!(direct.redirects.is_empty(), "{:?}", direct.redirects);
    let err = api_request(
        &client,
        RequestMethod::Get,
        &format!("{base}/slow?ms=3000"),
        &HashMap::new(),
        Duration::from_millis(300),
        None,
    )
    .await
    .unwrap_err();
    assert_eq!(err, FetchError::Timeout(Duration::from_millis(300)));
}

/// Regression: chromiumoxide answers `Page.navigate` only at `load`, so a
/// fetch that waited on that reply could never return at DOMContentLoaded --
/// ADVFN and Genius timed out at 25s here and answered at once in Playwright.
#[tokio::test(flavor = "multi_thread")]
async fn domcontentloaded_returns_without_waiting_for_load() {
    let (base, _) = server().await;
    let Some(engine) = engine(4).await else {
        return;
    };
    let url = format!("{base}/load-never");
    let started = std::time::Instant::now();
    let page = engine
        .fetch_with_page_until(&url, &no_headers(), T, WaitUntil::DomContentLoaded)
        .await
        .expect("DOMContentLoaded fires at once")
        .expect("a document response");
    assert_eq!(page.status, 200);
    assert!(page.text.contains("dcl-marker"));
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );

    // `load` really is held open: waiting for it runs out the clock.
    let err = engine
        .fetch_with_page_until(&url, &no_headers(), Duration::from_secs(3), WaitUntil::Load)
        .await
        .unwrap_err();
    assert!(matches!(err, FetchError::Timeout(_)), "{err:?}");

    // And `commit` returns as soon as the document is committed.
    let committed = engine
        .fetch_with_page_until(&url, &no_headers(), T, WaitUntil::Commit)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(committed.status, 200);
    engine.close().await;
}

/// A SOCKS5 stub recording each CONNECT's address type (1 = IPv4,
/// 3 = domain name, 4 = IPv6) and address, then answering the HTTP request
/// itself: nothing is forwarded and nothing is resolved anywhere.
async fn socks_stub() -> (String, Arc<std::sync::Mutex<Vec<(u8, String)>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Arc<std::sync::Mutex<Vec<(u8, String)>>> = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let mut head = [0u8; 2];
                stream.read_exact(&mut head).await?;
                let mut methods = vec![0u8; usize::from(head[1])];
                stream.read_exact(&mut methods).await?;
                stream.write_all(&[5, 0]).await?;
                let mut request = [0u8; 4];
                stream.read_exact(&mut request).await?;
                let atyp = request[3];
                let address = match atyp {
                    1 => {
                        let mut ip = [0u8; 4];
                        stream.read_exact(&mut ip).await?;
                        std::net::Ipv4Addr::from(ip).to_string()
                    }
                    3 => {
                        let mut len = [0u8; 1];
                        stream.read_exact(&mut len).await?;
                        let mut name = vec![0u8; usize::from(len[0])];
                        stream.read_exact(&mut name).await?;
                        String::from_utf8_lossy(&name).into_owned()
                    }
                    _ => {
                        let mut ip = [0u8; 16];
                        stream.read_exact(&mut ip).await?;
                        std::net::Ipv6Addr::from(ip).to_string()
                    }
                };
                let mut port = [0u8; 2];
                stream.read_exact(&mut port).await?;
                log.lock().unwrap().push((atyp, address));
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                answer_one_request(&mut stream, "via-socks").await
            });
        }
    });
    (addr, seen)
}

/// Read one HTTP request head; return its request line after answering 200.
async fn answer_one_request(
    stream: &mut tokio::net::TcpStream,
    marker: &str,
) -> std::io::Result<()> {
    read_request_line(stream).await?;
    write_page(stream, marker).await
}

async fn read_request_line(stream: &mut tokio::net::TcpStream) -> std::io::Result<String> {
    use tokio::io::AsyncReadExt;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 2048];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(String::from_utf8_lossy(&buf)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string())
}

async fn write_page(stream: &mut tokio::net::TcpStream, marker: &str) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    let body = format!("<html><body>{marker}</body></html>");
    let reply = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(reply.as_bytes()).await
}

/// A plain-HTTP proxy stub recording each request line it receives.
async fn http_proxy_stub() -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let log = log.clone();
            tokio::spawn(async move {
                let line = read_request_line(&mut stream).await?;
                log.lock().unwrap().push(line);
                write_page(&mut stream, "via-proxy").await
            });
        }
    });
    (addr, seen)
}

async fn engine_with_proxy(proxy: &str) -> Option<BrowserEngine> {
    let installed = InstallConfig::from_env()
        .ok()
        .and_then(|c| resolve_installed(&c).ok().flatten());
    let Some(executable) = installed else {
        eprintln!("SKIPPED: CloakBrowser is not installed on this machine");
        return None;
    };
    Some(
        BrowserEngine::launch(EngineConfig {
            concurrency: 2,
            executable: Some(executable),
            proxy: Some(proxy.to_string()),
            ..EngineConfig::default()
        })
        .await
        .expect("browser launches"),
    )
}

/// Regression for a DNS leak: the API client handed reqwest `socks5://`
/// unchanged, and reqwest's `socks5` resolves the target on the user's own
/// DNS. Playwright hands the proxy the NAME; so must this (address type 3).
/// Needs no browser: the API transport is its own HTTP client.
#[tokio::test]
async fn the_api_path_never_resolves_a_hostname_through_a_socks_proxy() {
    for scheme in ["socks5", "socks5h"] {
        let (stub, seen) = socks_stub().await;
        let client = build_api_client(CHROME_UA, Some(&format!("{scheme}://{stub}"))).unwrap();
        for target in ["http://a.test/x", "http://localhost:9/x"] {
            let resp = api_request(&client, RequestMethod::Get, target, &no_headers(), T, None)
                .await
                .unwrap();
            assert!(resp.text.contains("via-socks"), "{scheme} {target}");
        }
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![(3, "a.test".to_string()), (3, "localhost".to_string())],
            "{scheme}"
        );
    }
}

/// The page path: what Chromium itself does with `socks5://`, asserted rather
/// than assumed -- it hands the proxy the hostname (remote DNS).
#[tokio::test(flavor = "multi_thread")]
async fn the_page_path_hands_a_socks_proxy_the_hostname() {
    let (stub, seen) = socks_stub().await;
    let Some(engine) = engine_with_proxy(&format!("socks5://{stub}")).await else {
        return;
    };
    let page = engine
        .fetch_with_page("http://a.test/x", &no_headers(), T)
        .await
        .unwrap()
        .unwrap();
    assert!(page.text.contains("via-socks"));
    engine.close().await;
    let seen = seen.lock().unwrap().clone();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(atyp, _)| *atyp == 3), "{seen:?}");
    assert!(seen.iter().any(|(_, name)| name == "a.test"), "{seen:?}");
}

/// Playwright's `<-loopback>` rule: with a proxy set, loopback targets go
/// through it too. Chromium alone would connect to 127.0.0.1 directly.
#[tokio::test(flavor = "multi_thread")]
async fn loopback_targets_go_through_the_proxy_as_in_playwright() {
    let (proxy, seen) = http_proxy_stub().await;
    let Some(engine) = engine_with_proxy(&format!("http://{proxy}")).await else {
        return;
    };
    // Nothing listens on this port (and it is not on Chromium's unsafe-port
    // list, as 9 is): only the proxy can answer.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    for target in [
        format!("http://127.0.0.1:{port}/loop"),
        format!("http://localhost:{port}/loop"),
    ] {
        let target = target.as_str();
        let page = engine
            .fetch_with_page(target, &no_headers(), T)
            .await
            .unwrap()
            .unwrap();
        assert!(page.text.contains("via-proxy"), "{target}");
    }
    engine.close().await;
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.iter()
            .any(|l| l.contains(&format!("127.0.0.1:{port}/loop"))),
        "{seen:?}"
    );
    assert!(
        seen.iter()
            .any(|l| l.contains(&format!("localhost:{port}/loop"))),
        "{seen:?}"
    );
}
