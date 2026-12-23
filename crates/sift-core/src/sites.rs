//! The site list a scan runs against (port of `sites.py`).
//!
//! Not bridged. `SitesInformation` is a Python class whose instances the scan
//! loop, calibration and the TUI all poke at directly, and its only real work
//! -- adapting the WMN manifest -- already runs on Rust through the
//! `wmn_adapter` switch. What is left in Python is file and network loading,
//! which a Rust caller does through this module once the scan itself moves.
//!
//! **Network loading is a seam, not an implementation.** `sift-core` does no
//! I/O beyond reading a local file, so a manifest URL and the legacy
//! false-positive exclusions list are fetched through a [`Fetcher`] the caller
//! supplies (`sift-net` will implement it). Without one, a URL manifest is an
//! error and the exclusions count as unavailable, exactly as a failed fetch
//! does in Python.
//!
//! Two deliberate tightenings against Python, both on the legacy path only:
//! a legacy entry whose `urlMain`, `url` or `username_claimed` is not a string
//! is skipped with the same warning as a non-object entry (Python would carry
//! the odd value along), and warnings are returned in
//! [`SitesInformation::warnings`] instead of printed.

use std::path::Path;
use std::time::Duration;

use indexmap::IndexMap;
use serde_json::Value;

use crate::pyunicode;
use crate::wmn::{self, WmnRejection};

/// Where the legacy manifest used to be published.
pub const MANIFEST_URL: &str = "https://data.sherlockproject.xyz";
/// The legacy false-positive exclusions list.
pub const EXCLUSIONS_URL: &str = "https://raw.githubusercontent.com/sherlock-project/sherlock/refs/heads/exclusions/false_positive_exclusions.txt";

/// What a [`Fetcher`] got back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedText {
    /// HTTP status.
    pub status: u16,
    /// Decoded body.
    pub text: String,
}

/// The network seam: fetch a URL as text. The error is the message Python
/// would interpolate (`requests`' exception text).
pub trait Fetcher {
    /// GET `url`, giving up after `timeout`.
    fn get(&self, url: &str, timeout: Duration) -> Result<FetchedText, String>;
}

/// A failed load, with Python's message text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SitesError {
    /// The file or URL could not be read.
    #[error("{0}")]
    NotFound(String),
    /// The contents are not a usable manifest.
    #[error("{0}")]
    Parse(String),
    /// A URL was given but no [`Fetcher`] was.
    #[error("loading '{0}' needs a network fetcher, and none was supplied")]
    NetworkUnavailable(String),
    /// Any other I/O failure.
    #[error("{0}")]
    Io(String),
}

/// Whether parsed JSON is a WhatsMyName manifest rather than a legacy one.
///
/// WMN is an object with a `sites` array; the legacy manifest is a flat
/// object keyed by site name. Sniffing lets `--json` keep accepting either.
pub fn is_wmn_manifest(site_data: &Value) -> bool {
    matches!(site_data.get("sites"), Some(Value::Array(_)))
}

/// One site the scan can check.
#[derive(Debug, Clone, PartialEq)]
pub struct SiteInformation {
    /// The site's name, the manifest key.
    pub name: String,
    /// Home URL.
    pub url_home: String,
    /// Profile URL with `{}` where the username goes.
    pub url_username_format: String,
    /// A username known to be claimed.
    pub username_claimed: String,
    /// A random username, almost certainly unclaimed.
    pub username_unclaimed: String,
    /// The full record, including what detection needs.
    pub information: Value,
    /// Whether the site is not safe for work.
    pub is_nsfw: bool,
}

impl SiteInformation {
    /// A site with a fresh random unclaimed username.
    pub fn new(
        name: String,
        url_home: String,
        url_username_format: String,
        username_claimed: String,
        information: Value,
        is_nsfw: bool,
    ) -> Self {
        Self {
            name,
            url_home,
            url_username_format,
            username_claimed,
            username_unclaimed: token_urlsafe_32(),
            information,
            is_nsfw,
        }
    }
}

impl std::fmt::Display for SiteInformation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.url_home)
    }
}

/// `secrets.token_urlsafe(32)`: 32 random bytes, URL-safe base64, unpadded.
fn token_urlsafe_32() -> String {
    let mut bytes = [0u8; 32];
    if getrandom::getrandom(&mut bytes).is_err() {
        // The OS refused randomness; fall back to std's per-process random
        // hash keys rather than abort a scan over an unclaimed-name probe.
        use std::hash::{BuildHasher, RandomState};
        for (index, chunk) in bytes.chunks_mut(8).enumerate() {
            let word = RandomState::new().hash_one(index);
            chunk.copy_from_slice(&word.to_le_bytes());
        }
    }
    base64_urlsafe_unpadded(&bytes)
}

fn base64_urlsafe_unpadded(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let symbols = chunk.len() + 1;
        for i in 0..symbols {
            let index = (n >> (18 - 6 * i)) & 0x3F;
            out.push(char::from(ALPHABET[index as usize]));
        }
    }
    out
}

/// Every site a scan can check, keyed by name in manifest order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SitesInformation {
    /// The sites.
    pub sites: IndexMap<String, SiteInformation>,
    /// WMN rules that could not be adapted, retained rather than raised so a
    /// caller can surface dataset rot without losing the sites that work.
    pub rejected: Vec<WmnRejection>,
    /// What Python would have printed while loading.
    pub warnings: Vec<String>,
}

impl SitesInformation {
    /// Load the bundled WMN manifest. No network call, and no runtime
    /// dependency on anyone else's infrastructure to run a scan.
    #[cfg(feature = "bundled-manifest")]
    pub fn bundled() -> Result<Self, SitesError> {
        let site_data: Value = serde_json::from_str(wmn::BUNDLED_WMN_MANIFEST)
            .map_err(|error| SitesError::Parse(error.to_string()))?;
        Self::from_value(site_data, "<bundled>", false, &[], None)
    }

    /// Load from a path or URL, as `SitesInformation(data_file_path, ...)`.
    ///
    /// `None` means the bundled manifest, which needs the `bundled-manifest`
    /// feature. A path starting with `http` (any case) is fetched through
    /// `fetcher`.
    pub fn load(
        data_file_path: Option<&str>,
        honor_exclusions: bool,
        do_not_exclude: &[String],
        fetcher: Option<&dyn Fetcher>,
    ) -> Result<Self, SitesError> {
        let path = match data_file_path {
            Some(path) if !path.is_empty() => path,
            _ => return Self::load_default(),
        };
        let site_data = if path.to_lowercase().starts_with("http") {
            let fetcher = fetcher.ok_or_else(|| SitesError::NetworkUnavailable(path.into()))?;
            let response = fetcher
                .get(path, Duration::from_secs(30))
                .map_err(|error| {
                    SitesError::NotFound(format!(
                        "Problem while attempting to access data file URL '{path}':  {error}"
                    ))
                })?;
            if response.status != 200 {
                return Err(SitesError::NotFound(format!(
                    "Bad response while accessing data file URL '{path}'."
                )));
            }
            parse_json(&response.text, path)?
        } else {
            let text = std::fs::read_to_string(Path::new(path)).map_err(|error| {
                if error.kind() == std::io::ErrorKind::NotFound {
                    SitesError::NotFound(format!(
                        "Problem while attempting to access data file '{path}'."
                    ))
                } else {
                    SitesError::Io(error.to_string())
                }
            })?;
            parse_json(&text, path)?
        };
        Self::from_value(site_data, path, honor_exclusions, do_not_exclude, fetcher)
    }

    #[cfg(feature = "bundled-manifest")]
    fn load_default() -> Result<Self, SitesError> {
        Self::bundled()
    }

    #[cfg(not(feature = "bundled-manifest"))]
    fn load_default() -> Result<Self, SitesError> {
        Err(SitesError::NotFound(
            "this build has no bundled manifest; pass a data file path".into(),
        ))
    }

    /// Build from an already parsed manifest. `label` names the source in
    /// messages, as `data_file_path` does in Python.
    pub fn from_value(
        site_data: Value,
        label: &str,
        honor_exclusions: bool,
        do_not_exclude: &[String],
        fetcher: Option<&dyn Fetcher>,
    ) -> Result<Self, SitesError> {
        if is_wmn_manifest(&site_data) {
            return Self::from_wmn(&site_data);
        }
        let Value::Object(mut site_data) = site_data else {
            return Err(SitesError::Parse(format!(
                "Problem parsing json contents at '{label}':  not a JSON object."
            )));
        };
        site_data.shift_remove("$schema");

        let mut this = Self::default();
        if honor_exclusions {
            let fetched = fetcher.map_or_else(
                || Err("no network fetcher".to_owned()),
                |fetcher| fetcher.get(EXCLUSIONS_URL, Duration::from_secs(10)),
            );
            match fetched {
                Ok(response) if response.status == 200 => {
                    let mut exclusions: Vec<&str> = pyunicode::splitlines(&response.text)
                        .into_iter()
                        .map(pyunicode::strip)
                        .collect();
                    for site in do_not_exclude {
                        // list.remove: the first occurrence only.
                        if let Some(index) = exclusions.iter().position(|e| e == site) {
                            exclusions.remove(index);
                        }
                    }
                    for exclusion in exclusions {
                        site_data.shift_remove(exclusion);
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    // If there was any problem loading the exclusions, just
                    // continue without them.
                    this.warnings.push(
                        "Warning: Could not load exclusions, continuing without them.".into(),
                    );
                }
            }
        }

        for (site_name, entry) in site_data {
            let Value::Object(fields) = &entry else {
                this.warnings.push(skip_warning(&site_name, label));
                continue;
            };
            let mut strings = Vec::with_capacity(3);
            for key in ["urlMain", "url", "username_claimed"] {
                match fields.get(key) {
                    None => {
                        return Err(SitesError::Parse(format!(
                            "Problem parsing json contents at '{label}':  Missing attribute {}.",
                            pyunicode::repr(key)
                        )));
                    }
                    Some(Value::String(text)) => strings.push(text.clone()),
                    Some(_) => break,
                }
            }
            let [url_home, url, claimed] = strings.as_slice() else {
                this.warnings.push(skip_warning(&site_name, label));
                continue;
            };
            let is_nsfw = wmn::truthy(fields.get("isNSFW"));
            let site = SiteInformation::new(
                site_name.clone(),
                url_home.clone(),
                url.clone(),
                claimed.clone(),
                entry.clone(),
                is_nsfw,
            );
            this.sites.insert(site_name, site);
        }
        Ok(this)
    }

    fn from_wmn(site_data: &Value) -> Result<Self, SitesError> {
        let adapted = wmn::adapt_wmn_manifest(site_data)
            .map_err(|error| SitesError::Parse(error.to_string()))?;
        let mut this = Self {
            rejected: adapted.rejected,
            ..Self::default()
        };
        for (name, record) in adapted.sites {
            let information = serde_json::to_value(&record)
                .map_err(|error| SitesError::Parse(error.to_string()))?;
            let site = SiteInformation::new(
                name.clone(),
                record.url_main,
                record.url,
                record.username_claimed,
                information,
                record.is_nsfw,
            );
            this.sites.insert(name, site);
        }
        Ok(this)
    }

    /// Drop NSFW sites, except those named in `do_not_remove` (compared
    /// case-insensitively, by `casefold`).
    pub fn remove_nsfw_sites(&mut self, do_not_remove: &[String]) {
        let keep: Vec<String> = do_not_remove
            .iter()
            .map(|s| pyunicode::casefold(s))
            .collect();
        self.sites
            .retain(|name, site| !site.is_nsfw || keep.contains(&pyunicode::casefold(name)));
    }

    /// Site names sorted case-insensitively (`sorted(key=str.lower)`).
    ///
    /// Lowercasing uses Rust's Unicode tables, which can be a newer Unicode
    /// version than CPython's; only code points assigned in between sort
    /// differently.
    pub fn site_name_list(&self) -> Vec<String> {
        let mut names: Vec<String> = self.sites.values().map(|site| site.name.clone()).collect();
        names.sort_by_cached_key(|name| name.to_lowercase());
        names
    }

    /// The sites, in manifest order.
    pub fn iter(&self) -> impl Iterator<Item = &SiteInformation> {
        self.sites.values()
    }

    /// How many sites there are.
    pub fn len(&self) -> usize {
        self.sites.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty()
    }
}

fn skip_warning(site_name: &str, label: &str) -> String {
    format!(
        "Encountered TypeError parsing json contents for target '{site_name}' at {label}\nSkipping target.\n"
    )
}

fn parse_json(text: &str, label: &str) -> Result<Value, SitesError> {
    serde_json::from_str(text).map_err(|error| {
        SitesError::Parse(format!(
            "Problem parsing json contents at '{label}':  {error}."
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct FakeFetcher(Result<FetchedText, String>);

    impl Fetcher for FakeFetcher {
        fn get(&self, _url: &str, _timeout: Duration) -> Result<FetchedText, String> {
            self.0.clone()
        }
    }

    fn legacy() -> Value {
        json!({
            "$schema": "data.schema.json",
            "Beta": {"urlMain": "https://b.example/", "url": "https://b.example/{}",
                     "username_claimed": "b", "isNSFW": true},
            "alpha": {"urlMain": "https://a.example/", "url": "https://a.example/{}",
                      "username_claimed": "a"},
            "Broken": "not an object",
        })
    }

    #[test]
    fn token_is_43_url_safe_characters() {
        let token = token_urlsafe_32();
        assert_eq!(token.len(), 43);
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        );
        assert_eq!(base64_urlsafe_unpadded(b"\xfb\xff"), "-_8");
    }

    #[test]
    fn legacy_manifest_loads_and_skips_bad_entries() {
        let sites = SitesInformation::from_value(legacy(), "data.json", false, &[], None);
        let sites = sites.unwrap_or_default();
        assert_eq!(sites.len(), 2);
        assert_eq!(sites.site_name_list(), ["alpha", "Beta"]);
        assert_eq!(
            sites.warnings,
            [
                "Encountered TypeError parsing json contents for target 'Broken' at data.json\nSkipping target.\n"
            ]
        );
    }

    #[test]
    fn legacy_missing_attribute_aborts_with_python_message() {
        let data = json!({"X": {"urlMain": "u", "username_claimed": "c"}});
        let error = SitesInformation::from_value(data, "d.json", false, &[], None).err();
        assert_eq!(
            error.map(|e| e.to_string()).as_deref(),
            Some("Problem parsing json contents at 'd.json':  Missing attribute 'url'.")
        );
    }

    #[test]
    fn exclusions_are_applied_and_failures_warn() {
        let fetcher = FakeFetcher(Ok(FetchedText {
            status: 200,
            text: " alpha \r\nBeta\nBeta\n".into(),
        }));
        let keep = vec!["Beta".to_owned()];
        let sites = SitesInformation::from_value(legacy(), "d", true, &keep, Some(&fetcher))
            .unwrap_or_default();
        // One "Beta" is spared, the second still excludes it.
        assert!(sites.sites.is_empty());

        let failing = FakeFetcher(Err("offline".into()));
        let sites = SitesInformation::from_value(legacy(), "d", true, &[], Some(&failing))
            .unwrap_or_default();
        assert_eq!(sites.len(), 2);
        assert_eq!(
            sites.warnings[0],
            "Warning: Could not load exclusions, continuing without them."
        );
    }

    #[test]
    fn nsfw_sites_are_removed_unless_kept() {
        let mut sites =
            SitesInformation::from_value(legacy(), "d", false, &[], None).unwrap_or_default();
        let mut kept = sites.clone();
        sites.remove_nsfw_sites(&[]);
        assert_eq!(sites.site_name_list(), ["alpha"]);
        kept.remove_nsfw_sites(&["BETA".to_owned()]);
        assert_eq!(kept.len(), 2);
    }

    #[test]
    fn url_without_a_fetcher_is_an_error() {
        let error = SitesInformation::load(Some("HTTPS://x/data.json"), true, &[], None).err();
        assert!(matches!(error, Some(SitesError::NetworkUnavailable(_))));
    }

    #[test]
    fn url_load_reports_bad_status() {
        let fetcher = FakeFetcher(Ok(FetchedText {
            status: 404,
            text: String::new(),
        }));
        let error = SitesInformation::load(Some("http://x/d.json"), false, &[], Some(&fetcher));
        assert_eq!(
            error.err().map(|e| e.to_string()).as_deref(),
            Some("Bad response while accessing data file URL 'http://x/d.json'.")
        );
    }

    #[cfg(feature = "bundled-manifest")]
    #[test]
    fn bundled_manifest_loads() {
        let sites = SitesInformation::load(None, true, &[], None).unwrap_or_default();
        assert!(sites.len() > 650);
        assert_eq!(sites.rejected.len(), 1);
        assert!(sites.warnings.is_empty());
        let unclaimed: std::collections::HashSet<_> =
            sites.iter().map(|s| s.username_unclaimed.clone()).collect();
        assert_eq!(unclaimed.len(), sites.len());
    }
}
