//! The browser-free fetch engine: plain HTTP requests, no Chromium, no
//! JavaScript.
//!
//! It replaces the Python module `http_engine.py` and must keep its trade-off
//! visible rather than hide it: a client-rendered profile arrives as an empty
//! shell, so this engine can report a real account as absent, and every result
//! it produces is recorded as coming from the `http` transport
//! ([`FIXED_TRANSPORT`]).
//!
//! What it reproduces is what the Python engine's `httpx.AsyncClient` does,
//! not what a browser does -- the port is not the place to change behaviour:
//!
//! - [`headers`]: httpx's ordered, case-insensitive header list, its default
//!   headers, and the order it puts `Host` and `Content-Length` in.
//! - [`engine`]: redirects as httpx follows them (at most 20, the same method
//!   rewrites, `Authorization` dropped across origins, `Cookie` re-derived
//!   from the jar on every hop), httpx's per-phase timeout, the JSON body
//!   rules, HTTP/1.1 only, certificate errors ignored.
//! - [`decode`]: response text by httpx's rule -- the `Content-Type` charset if
//!   Python knows it, else UTF-8, undecodable bytes replaced.
//! - [`error`]: failures sorted into the classes the scan labels
//!   (`Timeout Error`, `DNS Error`, ...), never raised past one request.
//!
//! The wire is behind [`client::HttpClient`], one hop with no redirects. The
//! default is [`client::ReqwestClient`] (rustls). A client that imitates
//! Chrome's TLS handshake (`wreq` or similar) can be dropped in behind the same
//! trait and A/B'd by `calibrate`; it was deliberately NOT made the default
//! here, because a different network fingerprint is a behaviour change, and
//! stacking one on top of a port would make a calibration difference
//! impossible to attribute.

pub mod client;
pub mod decode;
pub mod engine;
pub mod error;
pub mod headers;
pub mod proxy;
pub mod release;
pub mod system_proxy;

pub use client::{
    ClientConfig, HttpClient, ProxyRoute, ProxySetting, ReqwestClient, WireRequest, WireResponse,
    httpx_host,
};
pub use engine::{
    Body, EngineConfig, FIXED_TRANSPORT, FetchResponse, HttpEngine, MAX_REDIRECTS, Request,
    Response, SUPPORTED_METHODS, SUPPORTED_PROXY_SCHEMES, normalize_proxy,
};
pub use error::{ErrorKind, NetError};
pub use proxy::reqwest_proxy;
pub use release::{
    LATEST_RELEASE_URL, Release, ReleaseError, is_newer, latest_release, system_release_proxy,
};
pub use system_proxy::{system_proxy_setting, system_proxy_summary};
