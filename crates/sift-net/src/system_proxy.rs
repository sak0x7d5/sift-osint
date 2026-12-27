//! The proxy the environment and the system name, resolved as httpx resolves
//! it when no proxy is set (`trust_env=True`, its default).
//!
//! The Python engine's `httpx.AsyncClient` with no `proxy=` mounts what
//! `httpx._utils.get_environment_proxies()` returns, which reads
//! `urllib.request.getproxies()`: the `*_proxy` environment variables, and on
//! Windows, when none is set, the system proxy from the registry (Settings >
//! Network > Proxy). The Rust engine used to go direct in that case, so a user
//! whose only proxy was the Windows one had fast-mode requests leave
//! un-proxied from the app while the CLI's went through the proxy.
//!
//! Everything here is a straight port, kept in three steps so each can be
//! tested against Python's own output:
//!
//! 1. [`proxy_info_from_env`] / [`proxy_info_from_registry`]:
//!    `getproxies_environment()` and `getproxies_registry()` (CPython 3.13).
//! 2. [`mounts_from_proxy_info`]: `get_environment_proxies()` (httpx 0.28).
//! 3. [`routes_from_mounts`]: `URLPattern` parsing and its sort order, which
//!    decides which mount wins.
//!
//! macOS's System Configuration proxy (`getproxies_macosx_sysconf`) is not
//! read: the app ships for Windows first. Environment variables are read on
//! every platform.

use std::collections::BTreeMap;

use crate::client::{ProxyRoute, ProxySetting};

/// scheme -> proxy URL, as `urllib.request.getproxies()` returns it. `"no"`
/// holds NO_PROXY's raw value.
pub type ProxyInfo = BTreeMap<String, String>;

/// `getproxies_environment()`: every `<scheme>_proxy` variable, the
/// lowercase spelling winning, an empty lowercase one removing the scheme.
/// Under CGI (`REQUEST_METHOD` set) an upper-case `HTTP_PROXY` is ignored, as
/// a client can set it through a `Proxy:` header (CVE-2016-1000110).
pub fn proxy_info_from_env<I>(vars: I) -> ProxyInfo
where
    I: IntoIterator<Item = (String, String)>,
{
    let vars: Vec<(String, String)> = vars.into_iter().collect();
    let mut proxies = ProxyInfo::new();
    let mut environment = Vec::new();
    for (name, value) in &vars {
        let chars: Vec<char> = name.chars().collect();
        if chars.len() > 5 && chars[chars.len() - 6] == '_' && {
            let tail: String = chars[chars.len() - 5..].iter().collect();
            tail.to_lowercase() == "proxy"
        } {
            let proxy_name: String = chars[..chars.len() - 6]
                .iter()
                .collect::<String>()
                .to_lowercase();
            environment.push((name.clone(), value.clone(), proxy_name.clone()));
            if !value.is_empty() {
                proxies.insert(proxy_name, value.clone());
            }
        }
    }
    if vars.iter().any(|(name, _)| name == "REQUEST_METHOD") {
        proxies.remove("http");
    }
    for (name, value, proxy_name) in environment {
        if name.ends_with("_proxy") {
            if value.is_empty() {
                proxies.remove(&proxy_name);
            } else {
                proxies.insert(proxy_name, value);
            }
        }
    }
    proxies
}

/// `getproxies_registry()`, from the two values it reads under
/// `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings`:
/// `ProxyEnable` and `ProxyServer`. A server list Python cannot parse (an
/// entry with no `=`) stops where Python's `ValueError` stops it, keeping what
/// was read so far.
pub fn proxy_info_from_registry(enable: u32, server: Option<&str>) -> ProxyInfo {
    let mut proxies = ProxyInfo::new();
    if enable == 0 {
        return proxies;
    }
    let Some(server) = server else {
        return proxies;
    };
    let server = if !server.contains('=') && !server.contains(';') {
        format!("http={server};https={server};ftp={server}")
    } else {
        server.to_owned()
    };
    for entry in server.split(';') {
        let Some((protocol, address)) = entry.split_once('=') else {
            return proxies;
        };
        let mut address = address.to_owned();
        if !has_scheme_prefix(&address) {
            if matches!(protocol, "http" | "https" | "ftp") {
                address = format!("http://{address}");
            } else if protocol == "socks" {
                address = format!("socks://{address}");
            }
        }
        proxies.insert(protocol.to_owned(), address);
    }
    if let Some(socks) = proxies.get("socks").filter(|s| !s.is_empty()).cloned() {
        // Windows' default SOCKS type is SOCKS4, which httpx then refuses.
        let address = match socks.strip_prefix("socks://") {
            Some(rest) => format!("socks4://{rest}"),
            None => socks,
        };
        for scheme in ["http", "https"] {
            if proxies.get(scheme).is_none_or(String::is_empty) {
                proxies.insert(scheme.to_owned(), address.clone());
            }
        }
    }
    proxies
}

/// `re.match('(?:[^/:]+)://', address)`.
fn has_scheme_prefix(address: &str) -> bool {
    match address.find("://") {
        Some(index) => index > 0 && !address[..index].contains(['/', ':']),
        None => false,
    }
}

/// `get_environment_proxies()`: the http, https and all proxies (a bare
/// `host:port` meaning http), then each NO_PROXY entry mounted as direct. A
/// `*` entry turns every proxy off. Ordered as Python's dict is.
pub fn mounts_from_proxy_info(info: &ProxyInfo) -> Vec<(String, Option<String>)> {
    let mut mounts: Vec<(String, Option<String>)> = Vec::new();
    let mut set = |key: String, value: Option<String>| {
        if let Some(slot) = mounts.iter_mut().find(|(k, _)| *k == key) {
            slot.1 = value;
        } else {
            mounts.push((key, value));
        }
    };
    for scheme in ["http", "https", "all"] {
        if let Some(hostname) = info.get(scheme).filter(|h| !h.is_empty()) {
            let proxy = if hostname.contains("://") {
                hostname.clone()
            } else {
                format!("http://{hostname}")
            };
            set(format!("{scheme}://"), Some(proxy));
        }
    }
    let no_proxy = info.get("no").map(String::as_str).unwrap_or("");
    for hostname in no_proxy.split(',').map(str::trim) {
        if hostname == "*" {
            return Vec::new();
        } else if hostname.is_empty() {
            continue;
        } else if hostname.contains("://") {
            set(hostname.to_owned(), None);
        } else if is_ipv4(hostname) {
            set(format!("all://{hostname}"), None);
        } else if is_ipv6(hostname) {
            set(format!("all://[{hostname}]"), None);
        } else if hostname.eq_ignore_ascii_case("localhost") {
            set(format!("all://{hostname}"), None);
        } else {
            set(format!("all://*{hostname}"), None);
        }
    }
    mounts
}

fn is_ipv4(hostname: &str) -> bool {
    let address = hostname.split('/').next().unwrap_or_default();
    // Python's IPv4Address refuses leading zeros, as Rust's parser does.
    address.parse::<std::net::Ipv4Addr>().is_ok()
}

fn is_ipv6(hostname: &str) -> bool {
    let address = hostname.split('/').next().unwrap_or_default();
    address.parse::<std::net::Ipv6Addr>().is_ok()
}

/// One mount key read as `httpx._utils.URLPattern` reads it: scheme (`all`
/// = any), host (`*` = any; lowercased; IPv6 without brackets) and port (a
/// scheme's default port dropped, as `httpx.URL` drops it).
fn pattern(key: &str) -> ProxyRoute {
    let (scheme, rest) = key.split_once("://").unwrap_or((key, ""));
    let scheme = scheme.to_lowercase();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(bracketed) = host_port.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']').unwrap_or((bracketed, ""));
        (host, after.strip_prefix(':'))
    } else {
        match host_port.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (host_port, None),
        }
    };
    let host = host.to_lowercase();
    let port = port.and_then(|p| p.parse::<u16>().ok());
    let default = match scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    };
    ProxyRoute {
        scheme: if scheme == "all" {
            String::new()
        } else {
            scheme
        },
        host: if host == "*" { String::new() } else { host },
        port: if port == default { None } else { port },
        proxy: None,
    }
}

/// The mounts as the client tries them: sorted by `URLPattern.priority`
/// (a pattern with a port first, then longer host, then longer scheme;
/// stable, so ties keep the mounts' order). The first route matching a URL
/// decides.
pub fn routes_from_mounts(mounts: &[(String, Option<String>)]) -> Vec<ProxyRoute> {
    let mut routes: Vec<ProxyRoute> = mounts
        .iter()
        .map(|(key, proxy)| ProxyRoute {
            proxy: proxy.clone(),
            ..pattern(key)
        })
        .collect();
    routes.sort_by_key(|route| {
        (
            u8::from(route.port.is_none()),
            -(route.host.chars().count() as i64),
            -(route.scheme.chars().count() as i64),
        )
    });
    routes
}

/// `urllib.request.getproxies()` on this machine: the environment, else (on
/// Windows) the registry.
pub fn system_proxy_info() -> ProxyInfo {
    let from_env =
        proxy_info_from_env(std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        }));
    if !from_env.is_empty() {
        return from_env;
    }
    registry_proxy_info()
}

#[cfg(windows)]
fn registry_proxy_info() -> ProxyInfo {
    let Ok(key) = windows_registry::CURRENT_USER
        .open(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
    else {
        return ProxyInfo::new();
    };
    let Ok(enable) = key.get_u32("ProxyEnable") else {
        return ProxyInfo::new();
    };
    let server = key.get_string("ProxyServer").ok();
    proxy_info_from_registry(enable, server.as_deref())
}

#[cfg(not(windows))]
fn registry_proxy_info() -> ProxyInfo {
    ProxyInfo::new()
}

/// Where fast mode's requests go when no proxy is set: httpx's mount table
/// for this machine, or direct when it is empty.
pub fn system_proxy_setting() -> ProxySetting {
    setting_from_info(&system_proxy_info())
}

fn setting_from_info(info: &ProxyInfo) -> ProxySetting {
    let routes = routes_from_mounts(&mounts_from_proxy_info(info));
    if routes.iter().all(|route| route.proxy.is_none()) {
        ProxySetting::Direct
    } else {
        ProxySetting::Routes(routes)
    }
}

/// The proxy to name when no proxy is set but the system has one (the
/// `https` one, else `all`, else `http`, as most scanned sites are https), or
/// None when requests go direct. Any `user:password@` is removed: this is for
/// showing, and a password must never reach the window or a log.
pub fn system_proxy_summary() -> Option<String> {
    summary_from_info(&system_proxy_info())
}

fn summary_from_info(info: &ProxyInfo) -> Option<String> {
    let mounts = mounts_from_proxy_info(info);
    ["https://", "all://", "http://"].iter().find_map(|key| {
        mounts
            .iter()
            .find(|(k, _)| k == key)
            .and_then(|(_, proxy)| proxy.as_deref().map(without_credentials))
    })
}

/// `scheme://user:pass@host:port` -> `scheme://host:port`.
fn without_credentials(proxy: &str) -> String {
    let (scheme, rest) = match proxy.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, proxy),
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    match scheme {
        Some(scheme) => format!("{scheme}://{host}{tail}"),
        None => format!("{host}{tail}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> ProxyInfo {
        proxy_info_from_env(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned())),
        )
    }

    fn info(pairs: &[(&str, &str)]) -> ProxyInfo {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn route(scheme: &str, host: &str, port: Option<u16>, proxy: Option<&str>) -> ProxyRoute {
        ProxyRoute {
            scheme: scheme.to_owned(),
            host: host.to_owned(),
            port,
            proxy: proxy.map(str::to_owned),
        }
    }

    // Expected values below are CPython 3.13 / httpx 0.28.1's own output for
    // the same input (urllib.request.getproxies_environment with a patched
    // os.environ, and httpx._utils.URLPattern sorted as sift_osint/_rs_engines
    // sorts it).

    #[test]
    fn environment_lowercase_wins_and_empty_lowercase_removes() {
        assert_eq!(
            env(&[
                ("HTTPS_PROXY", "http://upper:1"),
                ("https_proxy", "http://lower:2"),
                ("HTTP_PROXY", "http://h:3"),
                ("http_proxy", ""),
                ("NO_PROXY", "localhost"),
                ("PATH", "/bin"),
                ("_proxy", "x"),
            ]),
            // `_proxy` is long enough for Python's screen: scheme "".
            info(&[("", "x"), ("https", "http://lower:2"), ("no", "localhost")])
        );
    }

    #[test]
    fn cgi_ignores_the_upper_case_http_proxy() {
        assert_eq!(
            env(&[("HTTP_PROXY", "http://h:3"), ("REQUEST_METHOD", "GET")]),
            info(&[])
        );
        assert_eq!(
            env(&[("http_proxy", "http://h:3"), ("REQUEST_METHOD", "GET")]),
            info(&[("http", "http://h:3")])
        );
    }

    #[test]
    fn registry_one_server_for_every_protocol() {
        assert_eq!(
            proxy_info_from_registry(1, Some("10.0.0.1:8080")),
            info(&[
                ("ftp", "http://10.0.0.1:8080"),
                ("http", "http://10.0.0.1:8080"),
                ("https", "http://10.0.0.1:8080"),
            ])
        );
        assert_eq!(
            proxy_info_from_registry(0, Some("10.0.0.1:8080")),
            info(&[])
        );
        assert_eq!(proxy_info_from_registry(1, None), info(&[]));
    }

    #[test]
    fn registry_per_protocol_and_socks() {
        assert_eq!(
            proxy_info_from_registry(1, Some("https=s:1;socks=k:2")),
            info(&[
                ("http", "socks4://k:2"),
                ("https", "http://s:1"),
                ("socks", "socks://k:2"),
            ])
        );
        // An entry without '=' stops the parse, keeping what came before.
        assert_eq!(
            proxy_info_from_registry(1, Some("http=a:1;junk;https=b:2")),
            info(&[("http", "http://a:1")])
        );
    }

    #[test]
    fn mounts_and_routes_match_httpx() {
        let proxy_info = info(&[
            ("http", "h:1"),
            ("https", "http://s:2"),
            (
                "no",
                " localhost, .corp.example, example.com, 10.0.0.0/8, ::1, http://x.test:8080, EXAMPLE.ORG ",
            ),
        ]);
        let mounts = mounts_from_proxy_info(&proxy_info);
        assert_eq!(
            mounts,
            vec![
                ("http://".to_owned(), Some("http://h:1".to_owned())),
                ("https://".to_owned(), Some("http://s:2".to_owned())),
                ("all://localhost".to_owned(), None),
                ("all://*.corp.example".to_owned(), None),
                ("all://*example.com".to_owned(), None),
                ("all://10.0.0.0/8".to_owned(), None),
                ("all://[::1]".to_owned(), None),
                ("http://x.test:8080".to_owned(), None),
                ("all://*EXAMPLE.ORG".to_owned(), None),
            ]
        );
        assert_eq!(
            routes_from_mounts(&mounts),
            vec![
                route("http", "x.test", Some(8080), None),
                route("", "*.corp.example", None, None),
                route("", "*example.com", None, None),
                route("", "*example.org", None, None),
                route("", "localhost", None, None),
                route("", "10.0.0.0", None, None),
                route("", "::1", None, None),
                route("https", "", None, Some("http://s:2")),
                route("http", "", None, Some("http://h:1")),
            ]
        );
    }

    #[test]
    fn no_proxy_star_turns_everything_off() {
        let proxy_info = info(&[("all", "socks5://t:9050"), ("no", "a.com,*")]);
        assert!(mounts_from_proxy_info(&proxy_info).is_empty());
        assert_eq!(setting_from_info(&proxy_info), ProxySetting::Direct);
    }

    #[test]
    fn a_default_port_is_dropped_like_httpx_url() {
        let routes = routes_from_mounts(&[
            ("https://h:443".to_owned(), None),
            ("http://h:80".to_owned(), None),
            ("all://h:80".to_owned(), None),
        ]);
        assert_eq!(
            routes,
            vec![
                route("", "h", Some(80), None),
                route("https", "h", None, None),
                route("http", "h", None, None),
            ]
        );
    }

    #[test]
    fn only_no_proxy_entries_mean_direct() {
        assert_eq!(
            setting_from_info(&info(&[("no", "localhost")])),
            ProxySetting::Direct
        );
        assert_eq!(setting_from_info(&info(&[])), ProxySetting::Direct);
        assert!(matches!(
            setting_from_info(&info(&[("https", "s:1")])),
            ProxySetting::Routes(_)
        ));
    }

    #[test]
    fn the_summary_names_the_https_proxy_first() {
        assert_eq!(
            summary_from_info(&info(&[("http", "h:1"), ("https", "s:2")])).as_deref(),
            Some("http://s:2")
        );
        assert_eq!(
            summary_from_info(&info(&[("http", "h:1")])).as_deref(),
            Some("http://h:1")
        );
        assert_eq!(summary_from_info(&info(&[("no", "x")])), None);
        assert_eq!(
            summary_from_info(&info(&[("https", "http://me:secret@p.corp:3128")])).as_deref(),
            Some("http://p.corp:3128")
        );
        assert_eq!(
            summary_from_info(&info(&[("all", "socks5://t:9050"), ("no", "*")])),
            None
        );
    }
}
