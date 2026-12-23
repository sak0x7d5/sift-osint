//! The stealth browser as the app sees it (`TAURI_UI_PLAN.md` 3.6, 4.3):
//! where it is, whether it is there, and what `reveal_path { browser }`
//! shows. No Tauri types; the paths come from the app's [`Environment`], so
//! tests point the cache at a scratch folder and never see the user's.
//!
//! The cache is shared with the Python install (`~/.cloakbrowser`), and only
//! the pinned build counts as installed: a newer (keyed, 0.7+) build another
//! wrapper left there is never picked up (`sift_browser::install`).
//!
//! The download (`browser_license_notice`, `install_browser`,
//! `remove_browser`): the consent hook answers yes only for the notice the
//! window last showed, in this session, for the same version and platform,
//! and each attempt uses the notice up. A verification failure is a
//! tampering signal: the file is deleted and no other source is tried.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use serde::Serialize;
use sift_app::{AppError, ErrorCode};
use sift_browser::install::{
    BINARY_LICENSE_URL, DownloadProgress, InstallConfig, InstallError, InstallPhase,
    LICENSE_SUMMARY, LicenseConsent, LicenseNotice,
};
use sift_browser::platform::PlatformTag;
use sift_scan::CancelToken;
use sift_store::legacy::Environment;

use crate::commands::RevealAction;

/// `app_status.browser`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserState {
    pub state: BrowserStateKind,
    /// The pinned build, e.g. 146.0.7680.177.5 (absent for an override and
    /// an unsupported platform, where there is no pin to speak of).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// The executable: where it is (installed, override), where it should be
    /// (override missing), or where a download would put it (not installed).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserStateKind {
    Installed,
    NotInstalled,
    Override,
    OverrideMissing,
    Unsupported,
}

fn text(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The install settings, read the way the Python wrapper reads them
/// (`CLOAKBROWSER_*`, then the home folder), from the app's environment.
pub fn install_config(environment: &dyn Environment) -> Result<InstallConfig, InstallError> {
    InstallConfig::from_lookup(|name| environment.get(name))
}

/// The browser's state and its cache folder (`paths.browser_cache`). Never
/// fails: every problem is a state. No network, no file written.
pub fn browser_state(environment: &dyn Environment) -> (BrowserState, Option<String>) {
    let config = match install_config(environment) {
        Ok(config) => config,
        Err(InstallError::UnsupportedPlatform(_)) => {
            return (
                BrowserState {
                    state: BrowserStateKind::Unsupported,
                    version: None,
                    path: None,
                },
                None,
            );
        }
        // No home folder: there is nowhere to look or to download to.
        Err(_) => {
            return (
                BrowserState {
                    state: BrowserStateKind::NotInstalled,
                    version: None,
                    path: None,
                },
                None,
            );
        }
    };
    (state_of(&config), Some(text(&config.cache_dir)))
}

/// What is on disk for `config`, without any network.
pub fn state_of(config: &InstallConfig) -> BrowserState {
    if let Some(path) = &config.binary_override {
        let state = if path.is_file() {
            BrowserStateKind::Override
        } else {
            BrowserStateKind::OverrideMissing
        };
        return BrowserState {
            state,
            version: None,
            path: Some(text(path)),
        };
    }
    let version = config.pinned_version().to_owned();
    let binary = config.binary_path(&version);
    BrowserState {
        state: if binary.is_file() {
            BrowserStateKind::Installed
        } else {
            BrowserStateKind::NotInstalled
        },
        version: Some(version),
        path: Some(text(&binary)),
    }
}

/// `reveal_path { browser }`: the executable selected in its folder when it
/// is there, else the cache folder when that exists, else `not_found`.
pub fn reveal_action(environment: &dyn Environment) -> Result<RevealAction, AppError> {
    let config = install_config(environment).map_err(|error| {
        AppError::new(
            ErrorCode::NotFound,
            "There is no browser folder on this PC.",
        )
        .with_detail(error.to_string())
    })?;
    let state = state_of(&config);
    let binary = state.path.map(PathBuf::from);
    match state.state {
        BrowserStateKind::Installed | BrowserStateKind::Override => {
            if let Some(binary) = binary {
                return Ok(RevealAction::Select(binary));
            }
        }
        BrowserStateKind::OverrideMissing => {
            if let Some(folder) = binary
                .as_deref()
                .and_then(|b| b.parent())
                .filter(|f| f.is_dir())
            {
                return Ok(RevealAction::OpenFolder(folder.to_path_buf()));
            }
        }
        _ => {}
    }
    if config.binary_override.is_none() && config.cache_dir.is_dir() {
        return Ok(RevealAction::OpenFolder(config.cache_dir.clone()));
    }
    Err(AppError::new(
        ErrorCode::NotFound,
        "The browser is not downloaded yet, so there is no folder to show.",
    )
    .with_detail(text(&config.cache_dir)))
}

// ---------------------------------------------------------------- install

/// `browser_license_notice`'s answer (plan 4.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LicenseNoticeView {
    /// A random token minted per call, prefixed with what it is about. Only
    /// the latest one, in this session, can start a download.
    pub notice_id: String,
    pub version: String,
    pub platform: String,
    pub download_url: String,
    pub license_url: String,
    pub summary: String,
    pub size_bytes: Option<u64>,
}

/// The download size of the pinned Windows build, measured 2026-11-15
/// (plan 3.1: 562 MB). The other platforms were never measured, so they
/// report none rather than a guess; the progress events carry the real size.
const MEASURED_WINDOWS_ARCHIVE_BYTES: u64 = 562_000_000;

/// The notice the window was last shown, kept for the consent check.
#[derive(Debug, Clone, PartialEq, Eq)]
struct IssuedNotice {
    id: String,
    version: String,
    platform: String,
}

/// Managed state: the last notice handed out. In memory only, so consent
/// never outlives the session, and consumed by each download attempt, so it
/// re-arms per download.
#[derive(Default)]
pub struct Notices(Mutex<Option<IssuedNotice>>);

fn random_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher as _, Hasher as _};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // Two independently seeded SipHash outputs: unguessable enough for a
    // per-session nonce the window only ever echoes back.
    let mut out = String::new();
    for _ in 0..2 {
        let mut hasher = RandomState::new().build_hasher();
        hasher.write_u64(COUNTER.fetch_add(1, Ordering::SeqCst));
        hasher.write_u128(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default(),
        );
        out.push_str(&format!("{:016x}", hasher.finish()));
    }
    out
}

impl Notices {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<IssuedNotice>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Mint a notice for the pinned build of this platform.
    pub fn issue(&self, config: &InstallConfig) -> Result<LicenseNoticeView, AppError> {
        let version = config.launch_version().map_err(install_error)?;
        let platform = config.platform.as_str().to_owned();
        let id = format!("{platform}-{version}-{}", random_token());
        *self.lock() = Some(IssuedNotice {
            id: id.clone(),
            version: version.clone(),
            platform: platform.clone(),
        });
        Ok(LicenseNoticeView {
            notice_id: id,
            download_url: config.archive_urls(&version)[0].clone(),
            license_url: BINARY_LICENSE_URL.to_owned(),
            summary: LICENSE_SUMMARY.to_owned(),
            size_bytes: (config.platform == PlatformTag::WindowsX64
                && config.custom_download_base.is_none())
            .then_some(MEASURED_WINDOWS_ARCHIVE_BYTES),
            version,
            platform,
        })
    }

    /// Take the notice if `accepted` is the one last issued; either way the
    /// slot is emptied, so one tick buys one download attempt.
    fn take_accepted(&self, accepted: &str) -> Option<IssuedNotice> {
        self.lock().take().filter(|notice| notice.id == accepted)
    }
}

/// The consent hook: yes only for the notice the user ticked the box for,
/// and only if the download is for the same version and platform.
pub struct Accepted(IssuedNotice);

impl LicenseConsent for Accepted {
    fn consent(&self, notice: &LicenseNotice) -> bool {
        notice.version == self.0.version && notice.platform.as_str() == self.0.platform
    }
}

/// `install_browser`'s stream (plan 4.3).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InstallEvent {
    Started {
        job_id: String,
        version: String,
        total_bytes: Option<u64>,
    },
    Progress {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Warning {
        message: String,
    },
    Verifying,
    Unpacking,
    Finished {
        outcome: InstallOutcome,
        #[serde(skip_serializing_if = "Option::is_none")]
        error: Option<AppError>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    Installed,
    Cancelled,
    Failed,
}

/// An install failure as the window's `AppError`.
pub fn install_error(error: InstallError) -> AppError {
    match error {
        InstallError::UnsupportedPlatform(e) => AppError::new(
            ErrorCode::BrowserUnsupportedPlatform,
            "CloakHQ publishes no browser build for this platform.",
        )
        .with_detail(e.to_string()),
        InstallError::OverrideMissing(path) => AppError::new(
            ErrorCode::BrowserOverrideMissing,
            "CLOAKBROWSER_BINARY_PATH points to a file that does not exist.",
        )
        .with_detail(text(&path)),
        InstallError::ConsentRefused => AppError::new(
            ErrorCode::BrowserConsentRequired,
            "The CloakBrowser license was not accepted, so nothing was downloaded.",
        ),
        InstallError::Verification(detail) => AppError::new(
            ErrorCode::BrowserVerificationFailed,
            "The download did not match its signature: possible tampering. It was deleted and \
             will not be retried from another source. Nothing was installed.",
        )
        .with_detail(detail),
        InstallError::Cancelled => AppError::new(
            ErrorCode::Cancelled,
            "Download cancelled. Nothing was installed.",
        ),
        InstallError::Download(detail) => AppError::new(
            ErrorCode::BrowserDownloadFailed,
            "The browser could not be downloaded. Nothing was installed.",
        )
        .with_detail(detail),
        other => AppError::new(
            ErrorCode::BrowserDownloadFailed,
            "The browser could not be installed. Nothing was installed.",
        )
        .with_detail(other.to_string()),
    }
}

/// The library's progress hooks, turned into events. Progress is thinned
/// to at most about 200 events a download (every half percent, or every
/// 4 MB when the size is unknown), since every event is also kept for a
/// window that re-attaches.
struct Reporter<F: Fn(InstallEvent) + Send + Sync> {
    emit: F,
    cancel: CancelToken,
    last: Mutex<u64>,
    unpacking: AtomicBool,
}

impl<F: Fn(InstallEvent) + Send + Sync> DownloadProgress for Reporter<F> {
    fn progress(&self, downloaded: u64, total: Option<u64>) {
        let step = total.map_or(4 << 20, |t| (t / 200).max(1));
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if downloaded.saturating_sub(*last) >= step || Some(downloaded) == total {
            *last = downloaded;
            (self.emit)(InstallEvent::Progress {
                downloaded_bytes: downloaded,
                total_bytes: total,
            });
        }
    }
    fn warning(&self, message: &str) {
        (self.emit)(InstallEvent::Warning {
            message: message.to_owned(),
        });
    }
    fn phase(&self, phase: InstallPhase) {
        (self.emit)(match phase {
            InstallPhase::Verifying => InstallEvent::Verifying,
            InstallPhase::Unpacking => {
                self.unpacking.store(true, Ordering::SeqCst);
                InstallEvent::Unpacking
            }
        });
    }
    fn cancelled(&self) -> bool {
        self.cancel.is_cancelled()
    }
}

/// Download, verify and unpack the pinned build, reporting through `emit`.
/// A cancel before unpacking drops the download at once (a stalled read
/// does not hold it up; the partial file is deleted by its guard); once
/// unpacking began the cancel is too late and the install completes.
pub async fn run_install<F: Fn(InstallEvent) + Send + Sync>(
    job_id: &str,
    config: &InstallConfig,
    consent: &dyn LicenseConsent,
    cancel: CancelToken,
    emit: F,
) -> Result<BrowserState, AppError> {
    let version = match config.launch_version() {
        Ok(version) => version,
        Err(error) => {
            let error = install_error(error);
            emit(InstallEvent::Finished {
                outcome: InstallOutcome::Failed,
                error: Some(error.clone()),
            });
            return Err(error);
        }
    };
    emit(InstallEvent::Started {
        job_id: job_id.to_owned(),
        version: version.clone(),
        total_bytes: None,
    });
    let reporter = Reporter {
        emit,
        cancel: cancel.clone(),
        last: Mutex::new(0),
        unpacking: AtomicBool::new(false),
    };
    let download = sift_browser::install::download(config, &version, consent, &reporter);
    tokio::pin!(download);
    let result = tokio::select! {
        result = &mut download => result,
        () = cancel.cancelled() => {
            if reporter.unpacking.load(Ordering::SeqCst) {
                download.await
            } else {
                Err(InstallError::Cancelled)
            }
        }
    };
    // The download future (and with it the partial archive) is gone here.
    let outcome = match result {
        Ok(()) if config.binary_path(&version).is_file() => Ok(state_of(config)),
        Ok(()) => Err(install_error(InstallError::Unpack(format!(
            "download completed but the binary is not at {}",
            config.binary_path(&version).display()
        )))),
        Err(error) => Err(install_error(error)),
    };
    (reporter.emit)(match &outcome {
        Ok(_) => InstallEvent::Finished {
            outcome: InstallOutcome::Installed,
            error: None,
        },
        Err(error) if error.code == ErrorCode::Cancelled => InstallEvent::Finished {
            outcome: InstallOutcome::Cancelled,
            error: None,
        },
        Err(error) => InstallEvent::Finished {
            outcome: InstallOutcome::Failed,
            error: Some(error.clone()),
        },
    });
    outcome
}

/// What `install_browser` refuses before anything starts: an override in use
/// (no download is offered), an unsupported platform, and a consent token
/// that is not the last notice shown (which is consumed either way).
pub fn precheck_install(
    environment: &dyn Environment,
    notices: &Notices,
    accepted_notice_id: &str,
) -> Result<(InstallConfig, Accepted), AppError> {
    let config = install_config(environment).map_err(install_error)?;
    if config.binary_override.is_some() {
        notices.lock().take();
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "CLOAKBROWSER_BINARY_PATH is set, so sift uses that file and downloads nothing.",
        ));
    }
    let accepted = notices.take_accepted(accepted_notice_id).ok_or_else(|| {
        AppError::new(
            ErrorCode::BrowserConsentRequired,
            "Tick the license box for this download first.",
        )
    })?;
    Ok((config, Accepted(accepted)))
}

/// `remove_browser`: delete the cached pinned build. Refused for an override.
/// The folder is first renamed aside, so a half-deleted tree is never taken
/// for an install. The cache is shared with the Python install.
pub fn remove(environment: &dyn Environment) -> Result<BrowserState, AppError> {
    let config = install_config(environment).map_err(install_error)?;
    if config.binary_override.is_some() {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "CLOAKBROWSER_BINARY_PATH is set: sift does not remove a browser it did not download.",
        ));
    }
    let version = config.pinned_version();
    let dir = config.binary_dir(version);
    if dir.exists() {
        let aside = config.cache_dir.join(format!(
            ".removing-chromium-{version}-{}",
            std::process::id()
        ));
        std::fs::rename(&dir, &aside).map_err(|error| {
            AppError::new(
                ErrorCode::Internal,
                "The browser could not be removed. Is it running (a scan, or the Python install)?",
            )
            .with_detail(format!("{}: {error}", dir.display()))
        })?;
        std::fs::remove_dir_all(&aside).map_err(|error| {
            AppError::new(
                ErrorCode::Internal,
                "The browser was moved aside but not fully deleted.",
            )
            .with_detail(format!("{}: {error}", aside.display()))
        })?;
    }
    Ok(state_of(&config))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &std::path::Path)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), text(v)))
            .collect()
    }

    #[test]
    fn reports_each_state_from_the_disk() {
        if sift_browser::platform::PlatformTag::current().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let cache = dir.path().join("cache");
        let environment = env(&[("CLOAKBROWSER_CACHE_DIR", &cache)]);

        let (state, cache_text) = browser_state(&environment);
        assert_eq!(state.state, BrowserStateKind::NotInstalled);
        assert_eq!(cache_text.as_deref(), Some(text(&cache).as_str()));
        let version = state.version.clone().expect("the pin");
        let binary = PathBuf::from(state.path.clone().expect("where it would go"));
        assert!(binary.starts_with(cache.join(format!("chromium-{version}"))));
        assert_eq!(
            reveal_action(&environment).expect_err("nothing yet").code,
            ErrorCode::NotFound
        );

        std::fs::create_dir_all(binary.parent().unwrap()).unwrap();
        assert_eq!(
            reveal_action(&environment).expect("folder"),
            RevealAction::OpenFolder(cache.clone())
        );
        std::fs::write(&binary, b"MZ").unwrap();
        let (state, _) = browser_state(&environment);
        assert_eq!(state.state, BrowserStateKind::Installed);
        assert_eq!(state.version.as_deref(), Some(version.as_str()));
        assert_eq!(
            reveal_action(&environment).expect("file"),
            RevealAction::Select(binary.clone())
        );

        // An override wins, and a missing one says so.
        let missing = dir.path().join("nope").join("chrome.exe");
        let environment = env(&[
            ("CLOAKBROWSER_CACHE_DIR", &cache),
            ("CLOAKBROWSER_BINARY_PATH", &missing),
        ]);
        let (state, _) = browser_state(&environment);
        assert_eq!(state.state, BrowserStateKind::OverrideMissing);
        assert_eq!(state.path.as_deref(), Some(text(&missing).as_str()));
        assert!(state.version.is_none());
        assert!(reveal_action(&environment).is_err());
        let environment = env(&[
            ("CLOAKBROWSER_CACHE_DIR", &cache),
            ("CLOAKBROWSER_BINARY_PATH", &binary),
        ]);
        assert_eq!(
            browser_state(&environment).0.state,
            BrowserStateKind::Override
        );
        assert_eq!(
            reveal_action(&environment).expect("override"),
            RevealAction::Select(binary)
        );
    }

    #[test]
    fn serialises_as_the_contract_says() {
        let state = BrowserState {
            state: BrowserStateKind::OverrideMissing,
            version: None,
            path: Some("x".into()),
        };
        assert_eq!(
            serde_json::to_value(&state).unwrap(),
            serde_json::json!({"state": "override_missing", "path": "x"})
        );
        // No home folder in the environment: not installed, nowhere to look.
        let (state, cache) = browser_state(&HashMap::<String, String>::new());
        if sift_browser::platform::PlatformTag::current().is_ok() {
            assert_eq!(state.state, BrowserStateKind::NotInstalled);
            assert!(cache.is_none());
        }
    }

    // ------------------------------------------------------------ install

    use std::io::{Read as _, Write as _};
    use std::sync::Arc;

    /// A one-file release on a local port: the archive and its SHA256SUMS,
    /// for a custom-mirror config. `delay` slows each 4 KB of the archive.
    fn serve_release(archive: Vec<u8>, sums: String, delay: std::time::Duration) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}", listener.local_addr().expect("addr"));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let archive = archive.clone();
                let sums = sums.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let body = if head.contains("/SHA256SUMS ") {
                        sums.into_bytes()
                    } else if head.contains(".zip ") {
                        archive
                    } else {
                        let _ = stream.write_all(
                            b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        return;
                    };
                    let _ = stream.write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .as_bytes(),
                    );
                    for chunk in body.chunks(4096) {
                        if stream.write_all(chunk).is_err() {
                            return;
                        }
                        std::thread::sleep(delay);
                    }
                });
            }
        });
        base
    }

    fn fake_archive(dir: &std::path::Path) -> (Vec<u8>, String) {
        let path = dir.join("a.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            zip.start_file("cloakbrowser/chrome.exe", opts).unwrap();
            zip.write_all(b"MZ").unwrap();
            zip.start_file("cloakbrowser/bulk.pak", opts).unwrap();
            zip.write_all(&vec![1u8; 256 * 1024]).unwrap();
            zip.finish().unwrap();
        }
        let sha = sift_browser::install::sha256_file(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        (bytes, sha)
    }

    fn mirror_config(cache: &std::path::Path, base: String) -> InstallConfig {
        InstallConfig {
            platform: PlatformTag::WindowsX64,
            cache_dir: cache.to_path_buf(),
            binary_override: None,
            custom_download_base: Some(base),
            skip_custom_checksum: false,
            allow_unverified_mirror: false,
            version_override: None,
            official_base_override: None,
        }
    }

    fn accepted(config: &InstallConfig) -> Accepted {
        let notices = Notices::default();
        let notice = notices.issue(config).expect("notice");
        Accepted(
            notices
                .take_accepted(&notice.notice_id)
                .expect("the one issued"),
        )
    }

    fn types(events: &[InstallEvent]) -> Vec<&'static str> {
        events
            .iter()
            .map(|e| match e {
                InstallEvent::Started { .. } => "started",
                InstallEvent::Progress { .. } => "progress",
                InstallEvent::Warning { .. } => "warning",
                InstallEvent::Verifying => "verifying",
                InstallEvent::Unpacking => "unpacking",
                InstallEvent::Finished { .. } => "finished",
            })
            .collect()
    }

    #[test]
    fn a_notice_buys_one_attempt_for_its_own_version_and_platform() {
        let dir = tempfile::tempdir().unwrap();
        let config = mirror_config(dir.path(), "http://127.0.0.1:9".into());
        let notices = Notices::default();
        let first = notices.issue(&config).unwrap();
        let second = notices.issue(&config).unwrap();
        assert_ne!(first.notice_id, second.notice_id, "a fresh token per call");
        assert!(first.notice_id.starts_with("windows-x64-146.0.7680.177.5-"));
        assert!(second.size_bytes.is_none(), "a mirror's size is unknown");
        // Only the latest notice counts, and it is used up by the attempt.
        assert!(notices.take_accepted(&first.notice_id).is_none());
        let third = notices.issue(&config).unwrap();
        assert!(notices.take_accepted(&third.notice_id).is_some());
        assert!(notices.take_accepted(&third.notice_id).is_none(), "re-arms");

        // The hook says yes only for the notice's own version and platform.
        let hook = accepted(&config);
        let notice = |version: &str, platform| LicenseNotice {
            version: version.into(),
            platform,
            download_url: String::new(),
            license_url: BINARY_LICENSE_URL,
            summary: LICENSE_SUMMARY,
        };
        assert!(hook.consent(&notice("146.0.7680.177.5", PlatformTag::WindowsX64)));
        assert!(!hook.consent(&notice("999.0.0.0", PlatformTag::WindowsX64)));
        assert!(!hook.consent(&notice("146.0.7680.177.5", PlatformTag::LinuxX64)));
    }

    #[test]
    fn install_streams_every_step_and_installs() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, sha) = fake_archive(dir.path());
        let base = serve_release(
            archive,
            format!("{sha}  cloakbrowser-windows-x64.zip\n"),
            std::time::Duration::ZERO,
        );
        let cache = dir.path().join("cache");
        let config = mirror_config(&cache, base);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let state = tauri::async_runtime::block_on(run_install(
            "browser-1",
            &config,
            &accepted(&config),
            CancelToken::new(),
            move |e| sink.lock().unwrap().push(e),
        ))
        .expect("installed");
        assert_eq!(state.state, BrowserStateKind::Installed);
        let events = events.lock().unwrap();
        let kinds = types(&events);
        assert_eq!(kinds.first(), Some(&"started"));
        assert!(kinds.contains(&"progress"));
        let tail: Vec<_> = kinds.iter().filter(|k| **k != "progress").collect();
        assert_eq!(tail, [&"started", &"verifying", &"unpacking", &"finished"]);
        assert!(kinds.len() < 210, "progress is thinned: {}", kinds.len());
        assert!(matches!(
            events.last(),
            Some(InstallEvent::Finished {
                outcome: InstallOutcome::Installed,
                error: None
            })
        ));
        assert!(config.binary_path("146.0.7680.177.5").is_file());

        // Remove deletes it, and leaves the cache folder.
        let env = HashMap::from([("CLOAKBROWSER_CACHE_DIR".to_owned(), text(&cache))]);
        if PlatformTag::current() == Ok(PlatformTag::WindowsX64) {
            assert_eq!(remove(&env).unwrap().state, BrowserStateKind::NotInstalled);
            assert!(!config.binary_dir("146.0.7680.177.5").exists());
            assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0);
        }
    }

    #[test]
    fn a_bad_checksum_is_possible_tampering_and_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, _) = fake_archive(dir.path());
        let base = serve_release(
            archive,
            format!("{}  cloakbrowser-windows-x64.zip\n", "0".repeat(64)),
            std::time::Duration::ZERO,
        );
        let cache = dir.path().join("cache");
        let config = mirror_config(&cache, base);
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let error = tauri::async_runtime::block_on(run_install(
            "browser-2",
            &config,
            &accepted(&config),
            CancelToken::new(),
            move |e| sink.lock().unwrap().push(e),
        ))
        .expect_err("tampered");
        assert_eq!(error.code, ErrorCode::BrowserVerificationFailed);
        assert!(
            error.message.contains("possible tampering"),
            "{}",
            error.message
        );
        assert!(
            error
                .detail
                .as_deref()
                .is_some_and(|d| d.contains("checksum"))
        );
        assert!(matches!(
            events.lock().unwrap().last(),
            Some(InstallEvent::Finished { outcome: InstallOutcome::Failed, error: Some(e) })
                if e.code == ErrorCode::BrowserVerificationFailed
        ));
        assert_eq!(std::fs::read_dir(&cache).unwrap().count(), 0, "deleted");
    }

    #[test]
    fn cancel_mid_download_installs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (archive, sha) = fake_archive(dir.path());
        let base = serve_release(
            archive,
            format!("{sha}  cloakbrowser-windows-x64.zip\n"),
            std::time::Duration::from_millis(20),
        );
        let cache = dir.path().join("cache");
        let config = mirror_config(&cache, base);
        let cancel = CancelToken::new();
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let canceller = cancel.clone();
        let error = tauri::async_runtime::block_on(run_install(
            "browser-3",
            &config,
            &accepted(&config),
            cancel,
            move |e| {
                if matches!(e, InstallEvent::Progress { .. }) {
                    canceller.cancel();
                }
                sink.lock().unwrap().push(e);
            },
        ))
        .expect_err("cancelled");
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert_eq!(error.message, "Download cancelled. Nothing was installed.");
        let events = events.lock().unwrap();
        assert!(!types(&events).contains(&"verifying"));
        assert!(matches!(
            events.last(),
            Some(InstallEvent::Finished {
                outcome: InstallOutcome::Cancelled,
                error: None
            })
        ));
        assert_eq!(
            std::fs::read_dir(&cache).unwrap().count(),
            0,
            "nothing left"
        );
    }

    #[test]
    fn install_is_refused_for_an_override_and_without_the_notice() {
        let dir = tempfile::tempdir().unwrap();
        let notices = Notices::default();
        let env = HashMap::from([
            ("CLOAKBROWSER_CACHE_DIR".to_owned(), text(dir.path())),
            (
                "CLOAKBROWSER_BINARY_PATH".to_owned(),
                text(&dir.path().join("mine.exe")),
            ),
        ]);
        if PlatformTag::current().is_err() {
            return;
        }
        let error = precheck_install(&env, &notices, "x")
            .err()
            .expect("override");
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(
            remove(&env).expect_err("override").code,
            ErrorCode::InvalidInput
        );
        let env = HashMap::from([("CLOAKBROWSER_CACHE_DIR".to_owned(), text(dir.path()))]);
        let config = install_config(&env).unwrap();
        let notice = notices.issue(&config).unwrap();
        let error = precheck_install(&env, &notices, "other")
            .err()
            .expect("wrong id");
        assert_eq!(error.code, ErrorCode::BrowserConsentRequired);
        // The wrong id used the notice up: the right one no longer works.
        let error = precheck_install(&env, &notices, &notice.notice_id)
            .err()
            .expect("used up");
        assert_eq!(error.code, ErrorCode::BrowserConsentRequired);
        let notice = notices.issue(&config).unwrap();
        assert!(precheck_install(&env, &notices, &notice.notice_id).is_ok());
    }

    #[test]
    fn a_download_shares_the_one_job_slot() {
        use crate::jobs::{ActiveJob, EventSink, JobEvent, Jobs};
        struct Nothing;
        impl EventSink for Nothing {
            fn send(&self, _: &JobEvent) -> bool {
                true
            }
        }
        let scan = || ActiveJob {
            job_id: "scan-1".into(),
            kind: "scan",
            username: Some("u".into()),
            person: false,
            started_at: "2026-11-23T00:00:00Z".into(),
        };
        let dir = tempfile::tempdir().unwrap();
        let config = mirror_config(dir.path(), "http://127.0.0.1:9".into());

        let jobs = Arc::new(Jobs::default());
        jobs.begin(scan(), Box::new(Nothing)).unwrap();
        let busy = crate::jobs::accept_install(
            jobs.clone(),
            config.clone(),
            accepted(&config),
            Box::new(Nothing),
            "t".into(),
        )
        .err()
        .expect("busy during a scan");
        assert_eq!(busy.code, ErrorCode::Busy);

        let jobs = Arc::new(Jobs::default());
        let _download = crate::jobs::accept_install(
            jobs.clone(),
            config.clone(),
            accepted(&config),
            Box::new(Nothing),
            "t".into(),
        )
        .expect("accepted");
        assert_eq!(jobs.active().unwrap().kind, "browser_install");
        let busy = jobs.begin(scan(), Box::new(Nothing)).expect_err("busy");
        assert_eq!(busy.code, ErrorCode::Busy);
    }
}
