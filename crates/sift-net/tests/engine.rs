//! Hermetic tests against a raw local HTTP/1.1 server: raw so the tests see
//! the exact header lines on the wire, and can misbehave in ways a framework
//! will not (truncated bodies, stalls, garbage).

use std::collections::HashMap;
use std::io::Write as _;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use sift_net::{Body, EngineConfig, ErrorKind, HttpEngine, ProxySetting, Request};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone)]
struct Seen {
    method: String,
    path: String,
    /// Header lines exactly as received, in order.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

type Log = Arc<Mutex<Vec<Seen>>>;

async fn read_request(stream: &mut TcpStream) -> Option<Seen> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let head_end = loop {
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos;
        }
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_string();
    let path = first.next()?.to_string();
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| {
            l.split_once(": ")
                .map(|(k, v)| (k.to_string(), v.to_string()))
        })
        .collect();
    let length: usize = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse().ok())
        .unwrap_or(0);
    let mut body = buf[head_end + 4..].to_vec();
    while body.len() < length {
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Some(Seen {
        method,
        path,
        headers,
        body,
    })
}

fn response(status: u16, headers: &[(&str, &str)], body: &[u8]) -> Vec<u8> {
    let mut out = format!("HTTP/1.1 {status} X\r\n").into_bytes();
    for (k, v) in headers {
        out.extend_from_slice(format!("{k}: {v}\r\n").as_bytes());
    }
    out.extend_from_slice(format!("Content-Length: {}\r\n\r\n", body.len()).as_bytes());
    out.extend_from_slice(body);
    out
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

/// What the server does for a path; `other` is the second server's base URL.
async fn handle(mut stream: TcpStream, log: Log, other: String) {
    while let Some(seen) = read_request(&mut stream).await {
        log.lock().unwrap().push(seen.clone());
        let path = seen.path.clone();
        let out = if let Some(n) = path.strip_prefix("/hops/") {
            let n: usize = n.parse().unwrap();
            if n == 0 {
                response(200, &[], b"landed")
            } else {
                response(302, &[("Location", &format!("/hops/{}", n - 1))], b"")
            }
        } else {
            match path.as_str() {
                "/echo" | "/landing" => response(200, &[("Content-Type", "text/plain")], b"ok"),
                "/r302" => response(302, &[("Location", "/landing")], b""),
                "/r307" => response(307, &[("Location", "/landing")], b""),
                "/r301" => response(301, &[("Location", "/landing")], b""),
                "/cross" => response(302, &[("Location", &format!("{other}/landing"))], b""),
                "/setcookie" => response(
                    302,
                    &[("Location", "/landing"), ("Set-Cookie", "sid=abc; Path=/")],
                    b"",
                ),
                "/latin1" => response(
                    200,
                    &[("Content-Type", "text/html; charset=ISO-8859-1")],
                    b"caf\xe9 \x80",
                ),
                "/sjis" => response(
                    200,
                    &[("Content-Type", "text/html; charset=shift_jis")],
                    b"\x83e\x83X\x83g",
                ),
                "/badutf8" => response(200, &[("Content-Type", "text/html")], b"a\xffb"),
                "/gzip" => response(
                    200,
                    &[
                        ("Content-Type", "text/html; charset=utf-8"),
                        ("Content-Encoding", "gzip"),
                    ],
                    &gzip("zipped é".as_bytes()),
                ),
                "/badgzip" => response(200, &[("Content-Encoding", "gzip")], b"not gzip at all"),
                "/stall" => {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    response(200, &[], b"late")
                }
                "/drip" => {
                    let head = b"HTTP/1.1 200 X\r\nContent-Length: 10\r\n\r\nabc";
                    let _ = stream.write_all(head).await;
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    return;
                }
                "/truncated" => {
                    let _ = stream
                        .write_all(b"HTTP/1.1 200 X\r\nContent-Length: 100\r\n\r\nshort")
                        .await;
                    return;
                }
                "/garbage" => {
                    let _ = stream.write_all(b"THIS IS NOT HTTP\r\n\r\n").await;
                    return;
                }
                "/hangup" => return,
                _ => response(404, &[], b"missing"),
            }
        };
        if stream.write_all(&out).await.is_err() {
            return;
        }
    }
}

struct Server {
    base: String,
    log: Log,
}

async fn servers() -> (Server, Server) {
    let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let a_base = format!("http://127.0.0.1:{}", a.local_addr().unwrap().port());
    // `localhost` for the second one: a different host is a different origin.
    let b_base = format!("http://localhost:{}", b.local_addr().unwrap().port());
    let a_log: Log = Arc::default();
    let b_log: Log = Arc::default();
    for (listener, log, other) in [
        (a, a_log.clone(), b_base.clone()),
        (b, b_log.clone(), a_base.clone()),
    ] {
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(handle(stream, log.clone(), other.clone()));
            }
        });
    }
    (
        Server {
            base: a_base,
            log: a_log,
        },
        Server {
            base: b_base,
            log: b_log,
        },
    )
}

fn engine() -> HttpEngine {
    HttpEngine::new(EngineConfig::default()).unwrap()
}

fn get(url: String) -> Request {
    Request {
        method: "GET".into(),
        url,
        headers: Vec::new(),
        body: None,
        timeout: Duration::from_secs(3),
    }
}

fn names(seen: &Seen) -> Vec<&str> {
    seen.headers.iter().map(|(k, _)| k.as_str()).collect()
}

fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
    seen.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

#[tokio::test]
async fn sends_httpx_headers_in_httpx_order() {
    let (a, _b) = servers().await;
    let engine = engine();
    let response = engine
        .request(Request {
            headers: vec![("Accept".into(), "application/json".into())],
            ..get(format!("{}/echo", a.base))
        })
        .await
        .unwrap();
    assert_eq!((response.status, response.text.as_str()), (200, "ok"));
    let seen = a.log.lock().unwrap()[0].clone();
    // httpx: Host first, the base set with overridden names moved to the end.
    assert_eq!(
        names(&seen),
        vec![
            "Host",
            "Accept-Encoding",
            "Connection",
            "User-Agent",
            "Accept-Language",
            "Upgrade-Insecure-Requests",
            "Accept",
        ]
    );
    assert_eq!(header(&seen, "accept"), Some("application/json"));
    assert_eq!(header(&seen, "accept-encoding"), Some("gzip, deflate"));
    assert_eq!(
        header(&seen, "user-agent"),
        Some(sift_net::engine::DEFAULT_USER_AGENT)
    );
    assert_eq!(
        header(&seen, "host"),
        Some(a.base.trim_start_matches("http://"))
    );
}

#[tokio::test]
async fn bodies_follow_httpx_rules() {
    let (a, _b) = servers().await;
    let engine = engine();
    for (body, expect_type) in [
        (Some(Body::Content(b"user=x".to_vec())), None),
        (
            Some(Body::Json(br#"{"u":"x"}"#.to_vec())),
            Some("application/json"),
        ),
    ] {
        engine
            .request(Request {
                method: "POST".into(),
                body,
                ..get(format!("{}/echo", a.base))
            })
            .await
            .unwrap();
        let seen = a.log.lock().unwrap().last().unwrap().clone();
        assert_eq!(seen.method, "POST");
        assert_eq!(header(&seen, "content-type"), expect_type);
        assert_eq!(
            header(&seen, "content-length").unwrap(),
            seen.body.len().to_string()
        );
    }
    // A bodiless POST says so with a zero Content-Length right after Host.
    engine
        .request(Request {
            method: "POST".into(),
            ..get(format!("{}/echo", a.base))
        })
        .await
        .unwrap();
    let seen = a.log.lock().unwrap().last().unwrap().clone();
    assert_eq!(&names(&seen)[..2], &["Host", "Content-Length"]);
    assert_eq!(header(&seen, "content-length"), Some("0"));
}

#[tokio::test]
async fn redirects_rewrite_methods_like_httpx() {
    let (a, _b) = servers().await;
    let engine = engine();
    for (path, expect) in [("/r302", "GET"), ("/r301", "GET"), ("/r307", "POST")] {
        let response = engine
            .request(Request {
                method: "POST".into(),
                body: Some(Body::Content(b"payload".to_vec())),
                ..get(format!("{}{path}", a.base))
            })
            .await
            .unwrap();
        assert_eq!(response.status, 200);
        assert!(response.url.ends_with("/landing"));
        assert_eq!(response.history.len(), 1);
        let seen = a.log.lock().unwrap().last().unwrap().clone();
        assert_eq!(seen.method, expect, "{path}");
        if expect == "GET" {
            assert!(seen.body.is_empty());
            assert_eq!(header(&seen, "content-length"), None);
        } else {
            assert_eq!(seen.body, b"payload");
        }
    }
}

#[tokio::test]
async fn twenty_redirects_are_followed_and_the_twenty_first_fails() {
    let (a, _b) = servers().await;
    let engine = engine();
    let ok = engine
        .request(get(format!("{}/hops/20", a.base)))
        .await
        .unwrap();
    assert_eq!(
        (ok.status, ok.text.as_str(), ok.history.len()),
        (200, "landed", 20)
    );
    let err = engine
        .request(get(format!("{}/hops/21", a.base)))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::TooManyRedirects);
    assert_eq!(err.message, "Exceeded maximum allowed redirects.");
}

#[tokio::test]
async fn cross_origin_redirects_drop_authorization_and_reset_host() {
    let (a, b) = servers().await;
    let engine = engine();
    engine
        .request(Request {
            headers: vec![("Authorization".into(), "Bearer t".into())],
            ..get(format!("{}/cross", a.base))
        })
        .await
        .unwrap();
    let seen = b.log.lock().unwrap()[0].clone();
    assert_eq!(header(&seen, "authorization"), None);
    assert_eq!(
        header(&seen, "host"),
        Some(b.base.trim_start_matches("http://"))
    );
}

#[tokio::test]
async fn cookies_are_kept_across_redirects_and_requests() {
    let (a, _b) = servers().await;
    let engine = engine();
    engine
        .request(get(format!("{}/setcookie", a.base)))
        .await
        .unwrap();
    engine
        .request(get(format!("{}/echo", a.base)))
        .await
        .unwrap();
    let log = a.log.lock().unwrap();
    assert_eq!(header(&log[1], "cookie"), Some("sid=abc"));
    assert_eq!(header(&log[2], "cookie"), Some("sid=abc"));
}

#[tokio::test]
async fn text_is_decoded_as_httpx_decodes_it() {
    let (a, _b) = servers().await;
    let engine = engine();
    let cases: HashMap<&str, &str> = [
        ("/latin1", "café \u{80}"),
        ("/sjis", "テスト"),
        ("/badutf8", "a\u{FFFD}b"),
        ("/gzip", "zipped é"),
    ]
    .into_iter()
    .collect();
    for (path, expect) in cases {
        let response = engine
            .request(get(format!("{}{path}", a.base)))
            .await
            .unwrap();
        assert_eq!(response.text, expect, "{path}");
    }
    let err = engine
        .request(get(format!("{}/badgzip", a.base)))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Decode, "{err:?}");
}

#[tokio::test]
async fn timeouts_bound_the_head_and_each_body_read() {
    let (a, _b) = servers().await;
    let engine = engine();
    for path in ["/stall", "/drip"] {
        let started = std::time::Instant::now();
        let err = engine
            .request(Request {
                timeout: Duration::from_millis(500),
                ..get(format!("{}{path}", a.base))
            })
            .await
            .unwrap_err();
        assert!(err.kind.is_timeout(), "{path}: {err:?}");
        assert!(started.elapsed() < Duration::from_secs(3), "{path}");
    }
}

#[tokio::test]
async fn broken_responses_are_classified() {
    let (a, _b) = servers().await;
    let engine = engine();
    for (path, kinds) in [
        ("/truncated", &[ErrorKind::Protocol][..]),
        ("/garbage", &[ErrorKind::Protocol][..]),
        ("/hangup", &[ErrorKind::Protocol][..]),
    ] {
        let err = engine
            .request(get(format!("{}{path}", a.base)))
            .await
            .unwrap_err();
        assert!(kinds.contains(&err.kind), "{path}: {err:?}");
    }
}

#[tokio::test]
async fn a_refused_connection_is_a_connect_error() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let err = engine()
        .request(get(format!("http://127.0.0.1:{port}/")))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Connect, "{err:?}");
    let lower = err.message.to_lowercase();
    for word in ["getaddrinfo", "tls", "ssl", "certificate"] {
        assert!(
            !lower.contains(word),
            "{word} would mislabel: {}",
            err.message
        );
    }
}

#[tokio::test]
async fn a_dead_proxy_is_a_connection_error_as_in_httpx() {
    // httpx raises ConnectError when nothing listens at the proxy, whatever
    // its scheme; the scan stores that as "Connection Error".
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    for scheme in ["http", "socks5", "socks5h"] {
        let engine = HttpEngine::new(EngineConfig {
            proxy: ProxySetting::Url(format!("{scheme}://127.0.0.1:{port}")),
            ..EngineConfig::default()
        })
        .unwrap();
        for target in ["http://example.test/", "https://example.test/"] {
            let err = engine.request(get(target.into())).await.unwrap_err();
            assert_eq!(
                err.kind,
                ErrorKind::Connect,
                "{scheme} -> {target}: {err:?}"
            );
        }
    }
}

#[tokio::test]
async fn routes_send_each_hop_where_httpx_would() {
    // A NO_PROXY-style route for the local server, and a dead proxy for
    // everything else: the local request must go direct and succeed.
    let (a, _b) = servers().await;
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let engine = HttpEngine::new(EngineConfig {
        proxy: ProxySetting::Routes(vec![
            sift_net::ProxyRoute {
                scheme: String::new(),
                host: "127.0.0.1".into(),
                port: None,
                proxy: None,
            },
            sift_net::ProxyRoute {
                scheme: String::new(),
                host: String::new(),
                port: None,
                proxy: Some(format!("http://127.0.0.1:{port}")),
            },
        ]),
        ..EngineConfig::default()
    })
    .unwrap();
    let ok = engine
        .request(get(format!("{}/echo", a.base)))
        .await
        .unwrap();
    assert_eq!(ok.status, 200);
    let err = engine
        .request(get(format!("{}/cross", a.base)))
        .await
        .unwrap_err();
    // The redirect goes to `localhost`, which the table proxies: the second
    // hop is re-routed, and the dead proxy fails it.
    assert_eq!(err.kind, ErrorKind::Connect, "{err:?}");
}

#[tokio::test]
async fn fetches_respect_the_concurrency_limit_and_close() {
    let (a, _b) = servers().await;
    let engine = Arc::new(
        HttpEngine::new(EngineConfig {
            concurrency: Some(2),
            ..EngineConfig::default()
        })
        .unwrap(),
    );
    let fetched = engine
        .fetch_with_page(&format!("{}/echo", a.base), &[], Duration::from_secs(3))
        .await
        .unwrap();
    assert_eq!((fetched.status, fetched.text.as_str()), (200, "ok"));
    let api = engine
        .fetch_with_api(
            "put",
            &format!("{}/echo", a.base),
            &[],
            Duration::from_secs(3),
            None,
        )
        .await
        .unwrap();
    assert_eq!(api.status, 200);
    assert_eq!(a.log.lock().unwrap().last().unwrap().method, "PUT");
    let sent = engine
        .fetch_with_page(&format!("{}/cross", a.base), &[], Duration::from_secs(3))
        .await
        .unwrap();
    assert_eq!(sent.history.len(), 1);
    assert_eq!(sent.history[0].1, format!("{}/cross", a.base));
    engine.close();
    let err = engine
        .fetch_with_page(&format!("{}/echo", a.base), &[], Duration::from_secs(3))
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Closed);
}

/// A SOCKS5 stub: records the address type and address of each CONNECT
/// (1 = IPv4, 3 = domain name, 4 = IPv6), then answers the HTTP request
/// itself, so nothing is forwarded and nothing is resolved anywhere.
async fn socks_stub() -> (String, Arc<Mutex<Vec<(u8, String)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());
    let seen: Arc<Mutex<Vec<(u8, String)>>> = Arc::default();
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
                let _ = read_request(&mut stream).await;
                let body = b"<html><body>via-socks</body></html>";
                stream
                    .write_all(&response(200, &[("Connection", "close")], body))
                    .await?;
                Ok::<(), std::io::Error>(())
            });
        }
    });
    (base, seen)
}

#[tokio::test]
async fn no_hostname_is_resolved_locally_through_a_socks_proxy() {
    // The stub must receive the NAME (address type 3), for socks5 as well as
    // socks5h: httpx hands a SOCKS proxy the hostname, and a local lookup
    // would leak it to the user's own resolver. `a.test` cannot be resolved
    // at all, and `localhost` would resolve -- both must arrive as names.
    for scheme in ["socks5", "socks5h", "SOCKS5"] {
        let (stub, seen) = socks_stub().await;
        let engine = HttpEngine::new(EngineConfig {
            proxy: ProxySetting::Url(format!("{scheme}://{stub}")),
            ..EngineConfig::default()
        })
        .unwrap();
        for target in ["http://a.test/x", "http://localhost:9/x"] {
            let response = engine.request(get(target.into())).await.unwrap();
            assert_eq!(
                response.text, "<html><body>via-socks</body></html>",
                "{scheme} {target}"
            );
        }
        let seen = seen.lock().unwrap().clone();
        assert_eq!(
            seen,
            vec![(3, "a.test".to_string()), (3, "localhost".to_string())],
            "{scheme}"
        );
    }
}
