//! Before a run: settings resolution (request > config > default), request
//! validation, the site manifest and its selection, and `plan_scan`.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;
use sift_core::pyunicode::casefold;
use sift_core::wmn::{self, SiteRecord};
use sift_store::config::{ScanSettings, SiftSettings};
use sift_store::db::SiftDb;
use sift_store::legacy::ProcessEnvironment;

use crate::auto::{CalibrationRow, RouteReason, calibrations_from_rows, route_for, unix_now};
use crate::events::{
    EventError, Overrides, ResolvedSettings, ScanPlan, ScanRequest, SettingSource, Sourced,
    TransportChoice,
};
use crate::fetch::{EngineProvider, RealEngines};
use crate::resume::{is_resumable, is_resumable_auto, saved_rows};

/// The site manifest: adapted WMN records by name, in manifest order.
pub type Manifest = IndexMap<String, SiteRecord>;

/// Everything a run needs from outside the request.
#[derive(Clone)]
pub struct ScanEnvironment {
    /// The results database (`default_database_path()`, `SIFT_DB`).
    pub db_path: PathBuf,
    /// The stored settings, or defaults.
    pub stored: SiftSettings,
    /// Why the stored settings could not be read, when they could not
    /// (`load_settings_or_default`); the run reports it.
    pub stored_error: Option<String>,
    /// None: the bundled manifest.
    pub manifest: Option<Arc<Manifest>>,
    pub engines: Arc<dyn EngineProvider>,
    /// The model an `analyse` run uses, and how it reaches it.
    pub ai: crate::ai::AiEnvironment,
    /// Unix seconds for calibration freshness; None is the real clock.
    pub now: Option<i64>,
}

impl ScanEnvironment {
    /// The process's own: `SIFT_DB` / `SIFT_CONFIG` or the per-user paths,
    /// the real engines, the bundled manifest.
    pub fn from_process() -> Self {
        Self::from_environment(&ProcessEnvironment)
    }

    /// The same, resolving paths and settings from `environment` (the
    /// desktop app passes its own, so tests can substitute a map). Settings
    /// are read at this moment: build one per run.
    pub fn from_environment(environment: &dyn sift_store::legacy::Environment) -> Self {
        let (stored, stored_error) =
            sift_store::config::load_settings_or_default(None, environment);
        Self {
            db_path: sift_store::paths::default_database_path(environment),
            stored,
            stored_error,
            manifest: None,
            engines: Arc::new(RealEngines),
            ai: crate::ai::AiEnvironment::from_environment(environment),
            now: None,
        }
    }

    pub(crate) fn clock(&self) -> i64 {
        self.now.unwrap_or_else(unix_now)
    }

    /// The manifest this environment scans against.
    pub fn load_manifest(&self) -> Result<Arc<Manifest>, EventError> {
        match &self.manifest {
            Some(manifest) => Ok(manifest.clone()),
            None => bundled_manifest(),
        }
    }
}

/// The bundled WMN manifest, adapted once per process.
pub fn bundled_manifest() -> Result<Arc<Manifest>, EventError> {
    static BUNDLED: OnceLock<Result<Arc<Manifest>, String>> = OnceLock::new();
    BUNDLED
        .get_or_init(|| {
            wmn::adapt_wmn_text(wmn::BUNDLED_WMN_MANIFEST, "<bundled>")
                .map(|adapted| Arc::new(adapted.sites))
                .map_err(|error| error.to_string())
        })
        .clone()
        .map_err(|detail| {
            EventError::new("manifest_unavailable", "Unable to load site definitions")
                .with_detail(detail)
        })
}

fn pick<T: PartialEq>(request: Option<T>, config: T, default: T) -> Sourced<T> {
    if let Some(value) = request {
        return Sourced {
            value,
            source: SettingSource::Request,
        };
    }
    if config != default {
        return Sourced {
            value: config,
            source: SettingSource::Config,
        };
    }
    Sourced {
        value: default,
        source: SettingSource::Default,
    }
}

/// Flag > config > default, with where each value came from. A stored value
/// equal to the default counts as the default, as `settings.resolve_value`
/// has it.
pub fn resolve_settings(stored: &SiftSettings, overrides: Option<&Overrides>) -> ResolvedSettings {
    let defaults = ScanSettings::default();
    let none = Overrides::default();
    let overrides = overrides.unwrap_or(&none);
    let stored_transport =
        TransportChoice::parse(&stored.scan.transport).unwrap_or(TransportChoice::Auto);
    let default_transport =
        TransportChoice::parse(&defaults.transport).unwrap_or(TransportChoice::Auto);
    ResolvedSettings {
        transport: pick(overrides.transport, stored_transport, default_transport),
        concurrency: pick(
            overrides.concurrency,
            stored.scan.concurrency,
            defaults.concurrency,
        ),
        timeout: pick(
            overrides.timeout,
            stored.scan.timeout as f64,
            defaults.timeout as f64,
        ),
        proxy: pick(
            overrides.proxy.clone(),
            stored.scan.proxy.clone(),
            defaults.proxy,
        ),
        nsfw: pick(overrides.nsfw, stored.scan.nsfw, defaults.nsfw),
        model: stored.ai.as_ref().map(|ai| ai.model.clone()),
    }
}

/// `proxy_check`: `host:port` means http; a scheme no transport can route
/// through is refused.
pub fn proxy_check(value: &str) -> Result<Option<String>, EventError> {
    let Some(normalized) = sift_net::normalize_proxy(Some(value)) else {
        return Ok(None);
    };
    let scheme = normalized
        .split("://")
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if !sift_net::SUPPORTED_PROXY_SCHEMES.contains(&scheme.as_str()) {
        return Err(EventError::new(
            "proxy_invalid",
            format!(
                "Invalid proxy: {value}. Expected one of {}.",
                sift_net::SUPPORTED_PROXY_SCHEMES.join(", ")
            ),
        ));
    }
    Ok(Some(normalized))
}

/// The request checks the CLI's parser makes (`sherlock.py` 1941-1969), as
/// `invalid_input`.
pub fn validate_request(
    request: &ScanRequest,
    resolved: &ResolvedSettings,
) -> Result<Option<String>, EventError> {
    if request.username.trim().is_empty() {
        return Err(EventError::new(
            "invalid_input",
            "username: a username is required",
        ));
    }
    if !request.analyse && !request.anchors.is_empty() {
        return Err(EventError::new(
            "invalid_input",
            "anchors: --anchor requires --ai",
        ));
    }
    if !request.analyse && request.force_synthesis {
        return Err(EventError::new(
            "invalid_input",
            "force_synthesis: --force-ai-synthesis requires an AI mode",
        ));
    }
    let targeted = request.analyse && request.sites.as_ref().is_some_and(|s| !s.is_empty());
    if targeted && (!request.anchors.is_empty() || request.force_synthesis) {
        return Err(EventError::new(
            "invalid_input",
            "--anchor and --force-ai-synthesis affect pass two, but --site --ai runs pass one only.",
        ));
    }
    if resolved.concurrency.value < 1 {
        return Err(EventError::new(
            "invalid_input",
            format!(
                "concurrency: Invalid concurrency value: {}. Concurrency must be at least 1.",
                resolved.concurrency.value
            ),
        ));
    }
    let timeout = resolved.timeout.value;
    if timeout.is_nan() || timeout <= 0.0 {
        return Err(EventError::new(
            "invalid_input",
            format!(
                "timeout: Invalid timeout value: {timeout}. Timeout must be a positive number."
            ),
        ));
    }
    match &resolved.proxy.value {
        Some(proxy) => proxy_check(proxy),
        None => Ok(None),
    }
}

/// The sites of one run.
#[derive(Debug, Clone)]
pub struct SiteSelection {
    /// Every manifest name BEFORE the NSFW filter and before `sites`
    /// narrowing: what `--fresh` prunes against (`known_site_names`).
    pub known_site_names: HashSet<String>,
    /// After the NSFW filter (`site_data_all`).
    pub all: Manifest,
    /// What this run would check before the resume filter (`site_data`).
    pub selected: Manifest,
    /// Requested names that matched nothing, quoted as Python quotes them.
    pub missing: Vec<String>,
}

/// The manifest, the NSFW filter (keeping NSFW sites named in `sites`), and
/// the case-insensitive `sites` match.
pub fn select_sites(manifest: &Manifest, nsfw: bool, sites: Option<&[String]>) -> SiteSelection {
    let sites = sites.filter(|s| !s.is_empty());
    let known_site_names: HashSet<String> = manifest.keys().cloned().collect();
    let keep: Vec<String> = sites
        .unwrap_or_default()
        .iter()
        .map(|s| casefold(s))
        .collect();
    let all: Manifest = manifest
        .iter()
        .filter(|(name, record)| nsfw || !record.is_nsfw || keep.contains(&casefold(name)))
        .map(|(name, record)| (name.clone(), record.clone()))
        .collect();
    let mut missing = Vec::new();
    let selected = match sites {
        None => all.clone(),
        Some(sites) => {
            let mut selected = Manifest::new();
            for site in sites {
                let wanted = site.to_lowercase();
                let mut found = false;
                for (name, record) in &all {
                    if name.to_lowercase() == wanted {
                        selected.insert(name.clone(), record.clone());
                        found = true;
                    }
                }
                if !found {
                    missing.push(format!("'{site}'"));
                }
            }
            selected
        }
    };
    SiteSelection {
        known_site_names,
        all,
        selected,
        missing,
    }
}

/// The sites `auto` would fetch over plain HTTP now (`http_routed_sites`).
pub fn http_routed(
    calibrations: &HashMap<String, CalibrationRow>,
    sites: &Manifest,
    now: i64,
) -> HashSet<String> {
    sites
        .iter()
        .filter(|(name, record)| {
            route_for(calibrations.get(*name), record, now) == RouteReason::CalibratedHttp
        })
        .map(|(name, _)| name.clone())
        .collect()
}

/// `plan_scan`: what a resume would do, read-only. Decides whether the resume
/// dialog opens and which buttons it has.
pub fn plan_scan(
    username: &str,
    analyse: bool,
    overrides: Option<&Overrides>,
    env: &ScanEnvironment,
) -> Result<ScanPlan, EventError> {
    // `pending_analysis` is counted whether or not this run analyses: the
    // dialog offers "analyse what is waiting" from it.
    let _ = analyse;
    let resolved = resolve_settings(&env.stored, overrides);
    let manifest = env.load_manifest()?;
    let selection = select_sites(&manifest, resolved.nsfw.value, None);
    let db_path = env.db_path.to_string_lossy().into_owned();
    let db = match SiftDb::open_read_only(&db_path) {
        Ok(db) => Some(db),
        Err(sift_store::ReadOnlyOpenError::Missing(_)) => None,
        Err(error) => {
            return Err(EventError::new(
                "database_unavailable",
                "The results database cannot be read",
            )
            .with_detail(error.to_string()));
        }
    };
    let unavailable = |error: sift_store::StoreError| {
        EventError::new(
            "database_unavailable",
            "The results database cannot be read",
        )
        .with_detail(error.to_string())
    };
    let (saved, calibrations, pending_analysis) = match &db {
        Some(db) => {
            let saved = saved_rows(db, username).map_err(unavailable)?;
            // A database too old to hold the AI columns cannot say.
            let pending = db
                .get_pending_ai_extraction_ids(username, &sift_ai::pass_one_contract_hash())
                .ok()
                .map(|ids| ids.len() as u64);
            let calibrations = if resolved.transport.value == TransportChoice::Auto
                && db.has_table("site_calibration").map_err(unavailable)?
            {
                calibrations_from_rows(&db.get_calibrations().map_err(unavailable)?)
            } else {
                HashMap::new()
            };
            (saved, calibrations, pending)
        }
        None => (IndexMap::new(), HashMap::new(), Some(0)),
    };
    let now = env.clock();
    let http_sites = match resolved.transport.value {
        TransportChoice::Auto => http_routed(&calibrations, &selection.all, now),
        _ => HashSet::new(),
    };
    let resumable = |name: &str| -> bool {
        saved
            .get(name)
            .is_some_and(|row| match resolved.transport.value {
                TransportChoice::Auto => is_resumable_auto(row, http_sites.contains(name)),
                TransportChoice::Browser => is_resumable(row, true),
                TransportChoice::Http => is_resumable(row, false),
            })
    };
    let to_check: Vec<&String> = selection
        .all
        .keys()
        .filter(|name| !resumable(name))
        .collect();
    let retired = if selection.known_site_names.is_empty() {
        0
    } else {
        saved
            .keys()
            .filter(|name| !selection.known_site_names.contains(*name))
            .count()
    };
    let browser_needed = !to_check.is_empty()
        && match resolved.transport.value {
            TransportChoice::Http => false,
            TransportChoice::Browser => true,
            TransportChoice::Auto => to_check.iter().any(|name| !http_sites.contains(*name)),
        };
    if let Some(db) = db {
        let _ = db.close();
    }
    Ok(ScanPlan {
        username: username.to_owned(),
        known: !saved.is_empty(),
        total_sites: selection.all.len() as u64,
        stored: saved.len() as u64,
        to_check: to_check.len() as u64,
        pending_analysis,
        retired: retired as u64,
        resolved,
        browser_needed,
    })
}
