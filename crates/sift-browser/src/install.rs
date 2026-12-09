//! Finding, downloading and verifying the CloakBrowser binary.
//!
//! A port of the keyless download path of the `cloakbrowser` wrapper, as of
//! 0.6.5 (the last release that downloads the build we pin; 0.7.0 made a
//! license key mandatory for every launch). Same cache layout as the Python
//! wrapper, so one install serves both: `~/.cloakbrowser/chromium-<version>/`.
//!
//! License rule this module enforces: the binary is never bundled or
//! redistributed. It is only ever fetched from official CloakHQ channels
//! (`cloakbrowser.dev`, then CloakHQ's GitHub Releases), and [`download`]
//! refuses to start unless a [`LicenseConsent`] said yes.
//!
//! Verification happens BEFORE anything is unpacked: the release's
//! `SHA256SUMS` must carry a valid Ed25519 signature from a pinned CloakHQ key,
//! must declare the version that was asked for (no downgrade by substitution),
//! and must list the archive's SHA-256.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use futures::StreamExt as _;
use sha2::{Digest, Sha256};

use crate::platform::{OsFamily, PlatformTag, UnsupportedPlatform, version_tuple};

/// Official primary host.
pub const DOWNLOAD_BASE_URL: &str = "https://cloakbrowser.dev";
/// Official fallback: CloakHQ's own GitHub Releases.
pub const GITHUB_DOWNLOAD_BASE_URL: &str =
    "https://github.com/CloakHQ/cloakbrowser/releases/download";
/// Where the binary's license lives; shown to the user before the first download.
pub const BINARY_LICENSE_URL: &str =
    "https://github.com/CloakHQ/CloakBrowser/blob/main/BINARY-LICENSE.md";

/// CloakHQ's release-signing keys (base64 of the raw 32-byte Ed25519 key),
/// copied from `BINARY_SIGNING_PUBKEYS` in the wrapper's `config.py`. More than
/// one is accepted so a key rotation does not need a lockstep release.
pub const BINARY_SIGNING_PUBKEYS: &[&str] = &["MKFKwIhUcKWq5xTuNA0Ovg99njcDEcEJvmWYYhApvaU="];

/// Environment variables, named exactly as the Python wrapper names them so an
/// existing setup keeps working.
pub const ENV_BINARY_PATH: &str = "CLOAKBROWSER_BINARY_PATH";
pub const ENV_CACHE_DIR: &str = "CLOAKBROWSER_CACHE_DIR";
pub const ENV_DOWNLOAD_URL: &str = "CLOAKBROWSER_DOWNLOAD_URL";
pub const ENV_SKIP_CHECKSUM: &str = "CLOAKBROWSER_SKIP_CHECKSUM";

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error(transparent)]
    UnsupportedPlatform(#[from] UnsupportedPlatform),
    #[error("invalid browser version '{0}': use a full numeric version, e.g. 146.0.7680.177.5")]
    InvalidVersion(String),
    #[error("{ENV_BINARY_PATH} set to '{0}' but file does not exist")]
    OverrideMissing(PathBuf),
    #[error("could not locate the home directory (USERPROFILE/HOME unset)")]
    NoHomeDir,
    #[error("the CloakBrowser license was not accepted, so the browser was not downloaded")]
    ConsentRefused,
    #[error("download failed: {0}")]
    Download(String),
    /// A tampering signal, never a transient failure: callers must surface it
    /// and must not fall back to some other binary.
    #[error("binary verification failed: {0}")]
    Verification(String),
    #[error("unpacking failed: {0}")]
    Unpack(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// [`DownloadProgress::cancelled`] said stop before anything was
    /// unpacked. Nothing was installed and the partial download is deleted.
    #[error("the download was cancelled; nothing was installed")]
    Cancelled,
}

/// Everything that decides where the binary is and where it comes from.
/// [`InstallConfig::from_env`] reads it the way the wrapper does; tests build
/// one by hand so nothing depends on the real environment.
#[derive(Debug, Clone)]
pub struct InstallConfig {
    pub platform: PlatformTag,
    pub cache_dir: PathBuf,
    /// `CLOAKBROWSER_BINARY_PATH`: use this executable, never download.
    pub binary_override: Option<PathBuf>,
    /// `CLOAKBROWSER_DOWNLOAD_URL`: a self-hosted mirror. Disables the GitHub
    /// fallback, and the pinned signing keys do not apply to it, so it gets
    /// the plain same-origin checksum the wrapper gives it.
    pub custom_download_base: Option<String>,
    /// `CLOAKBROWSER_SKIP_CHECKSUM=true`. Honoured for a custom mirror only;
    /// the official path's signature check cannot be bypassed.
    pub skip_custom_checksum: bool,
    /// Accept a custom mirror that publishes no `SHA256SUMS`, or no line for
    /// this archive. The wrapper (0.6.5) accepts that with only a log warning;
    /// here it is refused unless the caller opts in, and reported through
    /// [`DownloadProgress::warning`] when it does. API-only, no env var.
    pub allow_unverified_mirror: bool,
    /// Launch this version instead of the pin. Only an explicit caller choice
    /// changes the version: the wrapper's `latest_version*` auto-update
    /// markers in the cache are deliberately NOT followed, because a build a
    /// newer wrapper left there may be a keyed (0.7+) one that needs a license
    /// key on every launch.
    pub version_override: Option<String>,
    /// Tests only: serve the OFFICIAL (signed) path from this one base
    /// instead of CloakHQ's two hosts, so a local fake server can exercise
    /// signature checks. The pinned keys still apply. Never set from the
    /// environment.
    #[doc(hidden)]
    pub official_base_override: Option<String>,
}

impl InstallConfig {
    pub fn from_env() -> Result<Self, InstallError> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    /// [`InstallConfig::from_env`] over any variable lookup (the app passes
    /// its own environment, tests a map), so nothing has to read the real
    /// process environment to find the browser.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, InstallError> {
        let var = |name: &str| get(name).filter(|v| !v.is_empty());
        let platform = PlatformTag::current()?;
        let cache_dir = match var(ENV_CACHE_DIR) {
            Some(dir) => PathBuf::from(dir),
            // `Path.home()` as Python resolves it: `USERPROFILE` on Windows,
            // `HOME` elsewhere. Matching it exactly keeps the install shared.
            None => var(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(PathBuf::from)
                .ok_or(InstallError::NoHomeDir)?
                .join(".cloakbrowser"),
        };
        Ok(Self {
            platform,
            cache_dir,
            binary_override: var(ENV_BINARY_PATH).map(PathBuf::from),
            custom_download_base: var(ENV_DOWNLOAD_URL),
            skip_custom_checksum: var(ENV_SKIP_CHECKSUM)
                .is_some_and(|v| v.eq_ignore_ascii_case("true")),
            allow_unverified_mirror: false,
            version_override: None,
            official_base_override: None,
        })
    }

    pub fn pinned_version(&self) -> &'static str {
        self.platform.pinned_version()
    }

    /// `<cache>/chromium-<version>`.
    pub fn binary_dir(&self, version: &str) -> PathBuf {
        self.cache_dir.join(format!("chromium-{version}"))
    }

    pub fn binary_path(&self, version: &str) -> PathBuf {
        binary_path_in(&self.binary_dir(version), self.platform.os())
    }

    /// The version to launch (and to download if missing): the caller's
    /// explicit choice, else the pin. Never a cache marker -- see
    /// [`InstallConfig::version_override`].
    pub fn launch_version(&self) -> Result<String, InstallError> {
        match &self.version_override {
            None => Ok(self.pinned_version().to_string()),
            // Interpolated into paths and URLs, so only a dotted number.
            Some(v) if version_tuple(v).is_some_and(|parts| (4..=5).contains(&parts.len())) => {
                Ok(v.clone())
            }
            Some(v) => Err(InstallError::InvalidVersion(v.clone())),
        }
    }

    pub fn download_base(&self) -> &str {
        self.custom_download_base
            .as_deref()
            .or(self.official_base_override.as_deref())
            .unwrap_or(DOWNLOAD_BASE_URL)
            .trim_end_matches('/')
    }

    /// The GitHub fallback applies to the official hosts only.
    fn has_github_fallback(&self) -> bool {
        self.custom_download_base.is_none() && self.official_base_override.is_none()
    }

    /// Archive URLs in the order they are tried.
    pub fn archive_urls(&self, version: &str) -> Vec<String> {
        let name = self.platform.archive_name();
        let mut urls = vec![format!(
            "{}/chromium-v{version}/{name}",
            self.download_base()
        )];
        if self.has_github_fallback() {
            urls.push(format!(
                "{GITHUB_DOWNLOAD_BASE_URL}/chromium-v{version}/{name}"
            ));
        }
        urls
    }

    /// Release directories the manifest is fetched from, in order. The manifest
    /// and its signature always come from the same one.
    pub fn manifest_bases(&self, version: &str) -> Vec<String> {
        let mut bases = vec![format!("{}/chromium-v{version}", self.download_base())];
        if self.has_github_fallback() {
            bases.push(format!("{GITHUB_DOWNLOAD_BASE_URL}/chromium-v{version}"));
        }
        bases
    }
}

pub fn binary_path_in(binary_dir: &Path, os: OsFamily) -> PathBuf {
    match os {
        OsFamily::MacOs => binary_dir.join("Chromium.app/Contents/MacOS/Chromium"),
        OsFamily::Windows => binary_dir.join("chrome.exe"),
        OsFamily::Linux => binary_dir.join("chrome"),
    }
}

/// The executable to launch if one is already on disk, without any network.
/// `Ok(None)` means it has to be downloaded.
pub fn resolve_installed(config: &InstallConfig) -> Result<Option<PathBuf>, InstallError> {
    if let Some(path) = &config.binary_override {
        return if path.exists() {
            Ok(Some(path.clone()))
        } else {
            Err(InstallError::OverrideMissing(path.clone()))
        };
    }
    let path = config.binary_path(&config.launch_version()?);
    Ok(path.exists().then_some(path))
}

/// What the user is shown before the first download.
#[derive(Debug, Clone)]
pub struct LicenseNotice {
    pub version: String,
    pub platform: PlatformTag,
    pub download_url: String,
    pub license_url: &'static str,
    pub summary: &'static str,
}

pub const LICENSE_SUMMARY: &str = "CloakBrowser is a proprietary Chromium build by CloakHQ, \
    licensed separately from this MIT program. It is downloaded directly from CloakHQ, not \
    shipped with this app. By downloading it you agree to CloakHQ's Binary License: no \
    redistribution or modification, and its acceptable-use terms apply.";

/// The consent gate. The GUI implements this with a dialog that shows the
/// license; the probe implements it with an explicit command-line flag.
/// There is deliberately no implementation that says yes on its own.
pub trait LicenseConsent: Send + Sync {
    fn consent(&self, notice: &LicenseNotice) -> bool;
}

/// The steps after the bytes arrived, for a status line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallPhase {
    /// Checking the archive against the signed checksum list.
    Verifying,
    /// Verified; unpacking into place. Past this point a cancel is too late.
    Unpacking,
}

/// Progress of a download, for a status line, and the channel for warnings a
/// user must see (an unverified custom mirror).
pub trait DownloadProgress: Send + Sync {
    fn progress(&self, downloaded: u64, total: Option<u64>);
    /// Default: stderr, so a warning is never silently lost by an
    /// implementation that only cares about progress.
    fn warning(&self, message: &str) {
        eprintln!("WARNING: {message}");
    }
    /// Verifying, then unpacking. Default: nothing.
    fn phase(&self, _phase: InstallPhase) {}
    /// Polled between chunks and before unpacking: true stops the download
    /// with [`InstallError::Cancelled`], deletes the partial file and tries
    /// no other source. Once unpacking began it is no longer asked.
    fn cancelled(&self) -> bool {
        false
    }
}

impl DownloadProgress for () {
    fn progress(&self, _: u64, _: Option<u64>) {}
}

/// Return the installed binary, downloading it first if needed.
pub async fn ensure_installed(
    config: &InstallConfig,
    consent: &dyn LicenseConsent,
    progress: &dyn DownloadProgress,
) -> Result<PathBuf, InstallError> {
    if let Some(path) = resolve_installed(config)? {
        return Ok(path);
    }
    let version = config.launch_version()?;
    download(config, &version, consent, progress).await?;
    let path = config.binary_path(&version);
    if path.exists() {
        Ok(path)
    } else {
        Err(InstallError::Unpack(format!(
            "download completed but the binary is not at {}",
            path.display()
        )))
    }
}

/// Download, verify and unpack one version. Refuses without consent.
pub async fn download(
    config: &InstallConfig,
    version: &str,
    consent: &dyn LicenseConsent,
    progress: &dyn DownloadProgress,
) -> Result<(), InstallError> {
    let urls = config.archive_urls(version);
    let notice = LicenseNotice {
        version: version.to_string(),
        platform: config.platform,
        download_url: urls[0].clone(),
        license_url: BINARY_LICENSE_URL,
        summary: LICENSE_SUMMARY,
    };
    if !consent.consent(&notice) {
        return Err(InstallError::ConsentRefused);
    }

    std::fs::create_dir_all(&config.cache_dir)?;
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(60))
        .build()
        .map_err(|e| InstallError::Download(e.to_string()))?;

    // Into the cache dir rather than the system temp dir: same volume as the
    // install, and it is removed on every exit path by the guard's Drop.
    let archive = tempfile::Builder::new()
        .prefix(".download-")
        .suffix(config.platform.archive_ext())
        .tempfile_in(&config.cache_dir)?;

    let mut last_error = String::new();
    let mut fetched = false;
    for url in &urls {
        let result = download_file(&client, url, archive.path(), progress).await;
        // A cancel is not a failed source: no fallback to the next one.
        if progress.cancelled() {
            return Err(InstallError::Cancelled);
        }
        match result {
            Ok(()) => {
                fetched = true;
                break;
            }
            Err(e) => last_error = format!("{url}: {e}"),
        }
    }
    if !fetched {
        return Err(InstallError::Download(last_error));
    }

    progress.phase(InstallPhase::Verifying);
    verify_download(config, &client, version, archive.path(), progress).await?;
    if progress.cancelled() {
        return Err(InstallError::Cancelled);
    }
    progress.phase(InstallPhase::Unpacking);

    let dest = config.binary_dir(version);
    let binary = config.binary_path(version);
    let archive_path = archive.path().to_path_buf();
    let os = config.platform.os();
    tokio::task::spawn_blocking(move || unpack_into_place(&archive_path, &dest, &binary, os))
        .await
        .map_err(|e| InstallError::Unpack(e.to_string()))??;
    Ok(())
}

async fn download_file(
    client: &reqwest::Client,
    url: &str,
    dest: &Path,
    progress: &dyn DownloadProgress,
) -> Result<(), String> {
    let response = client
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    let total = response.content_length();
    let mut file = std::fs::File::create(dest).map_err(|e| e.to_string())?;
    let mut stream = response.bytes_stream();
    let mut downloaded = 0u64;
    while let Some(chunk) = stream.next().await {
        if progress.cancelled() {
            return Err("cancelled".into());
        }
        let chunk = chunk.map_err(|e| e.to_string())?;
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        downloaded += chunk.len() as u64;
        progress.progress(downloaded, total);
    }
    file.flush().map_err(|e| e.to_string())?;
    Ok(())
}

async fn verify_download(
    config: &InstallConfig,
    client: &reqwest::Client,
    version: &str,
    archive: &Path,
    progress: &dyn DownloadProgress,
) -> Result<(), InstallError> {
    let archive_name = config.platform.archive_name();

    if config.custom_download_base.is_some() {
        // A self-hosted mirror: CloakHQ's keys cannot vouch for it, so it gets
        // the same-origin checksum the wrapper gives it. Where the wrapper
        // (0.6.5) silently accepts a mirror with no checksum, this refuses
        // unless the caller opted in, and warns loudly when it did.
        if config.skip_custom_checksum {
            progress.warning(&format!(
                "{ENV_SKIP_CHECKSUM}=true: the browser from {} was NOT verified",
                config.download_base()
            ));
            return Ok(());
        }
        let url = format!("{}/SHA256SUMS", config.manifest_bases(version)[0]);
        let expected = match fetch_bytes(client, &url).await {
            Ok(text) => parse_checksums(&String::from_utf8_lossy(&text)).remove(&archive_name),
            Err(_) => None,
        };
        return match expected {
            Some(expected) => verify_file_sha256(archive, &expected),
            None => check_unverified_mirror(config, &archive_name, progress),
        };
    }

    let mut manifest = None;
    for base in config.manifest_bases(version) {
        let sums = fetch_bytes(client, &format!("{base}/SHA256SUMS")).await;
        let sig = fetch_bytes(client, &format!("{base}/SHA256SUMS.sig")).await;
        if let (Ok(sums), Ok(sig)) = (sums, sig) {
            manifest = Some((sums, sig));
            break;
        }
    }
    let (sums, sig) = manifest.ok_or_else(|| {
        InstallError::Download(
            "could not fetch a signed SHA256SUMS for this release; refusing to use an \
             unverified binary"
                .into(),
        )
    })?;
    let expected = verify_manifest(&sums, &sig, version, &archive_name, BINARY_SIGNING_PUBKEYS)?;
    verify_file_sha256(archive, &expected)
}

/// A custom mirror offered no checksum for the archive: refuse, unless the
/// caller set [`InstallConfig::allow_unverified_mirror`].
fn check_unverified_mirror(
    config: &InstallConfig,
    archive_name: &str,
    progress: &dyn DownloadProgress,
) -> Result<(), InstallError> {
    let what = format!(
        "{} publishes no SHA256SUMS entry for {archive_name}",
        config.download_base()
    );
    if config.allow_unverified_mirror {
        progress.warning(&format!("{what}; using the download UNVERIFIED as allowed"));
        Ok(())
    } else {
        Err(InstallError::Verification(format!(
            "{what}; refusing an unverified binary (set allow_unverified_mirror to accept)"
        )))
    }
}

async fn fetch_bytes(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let response = client
        .get(url)
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| e.to_string())?;
    response
        .bytes()
        .await
        .map(|b| b.to_vec())
        .map_err(|e| e.to_string())
}

/// Authenticate a release manifest and return the expected SHA-256 of
/// `archive_name`. Order matters: signature first, then version binding, then
/// the lookup -- nothing in the manifest is trusted before the signature is.
pub fn verify_manifest(
    manifest: &[u8],
    signature_b64: &[u8],
    requested_version: &str,
    archive_name: &str,
    pubkeys_b64: &[&str],
) -> Result<String, InstallError> {
    verify_signature(manifest, signature_b64, pubkeys_b64)?;
    let text = std::str::from_utf8(manifest)
        .map_err(|_| InstallError::Verification("signed manifest is not UTF-8".into()))?;
    let declared = parse_manifest_version(text);
    if declared.as_deref() != Some(requested_version) {
        return Err(InstallError::Verification(format!(
            "version mismatch in signed SHA256SUMS: requested {requested_version}, manifest \
             declares {}. Refusing (possible downgrade).",
            declared.as_deref().unwrap_or("none")
        )));
    }
    parse_checksums(text).remove(archive_name).ok_or_else(|| {
        InstallError::Verification(format!(
            "signature-verified SHA256SUMS has no entry for {archive_name}"
        ))
    })
}

/// Detached Ed25519 signature (base64 of the 64 raw bytes) over the manifest's
/// exact bytes. Succeeds if any pinned key validates it.
pub fn verify_signature(
    manifest: &[u8],
    signature_b64: &[u8],
    pubkeys_b64: &[&str],
) -> Result<(), InstallError> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let raw = b64
        .decode(signature_b64.trim_ascii())
        .map_err(|e| InstallError::Verification(format!("malformed SHA256SUMS.sig: {e}")))?;
    let raw: [u8; 64] = raw
        .try_into()
        .map_err(|_| InstallError::Verification("SHA256SUMS.sig is not 64 bytes".into()))?;
    let signature = Signature::from_bytes(&raw);
    for key in pubkeys_b64 {
        let Ok(bytes) = b64.decode(key) else { continue };
        let Ok(bytes) = <[u8; 32]>::try_from(bytes) else {
            continue;
        };
        let Ok(key) = VerifyingKey::from_bytes(&bytes) else {
            continue;
        };
        if key.verify_strict(manifest, &signature).is_ok() {
            return Ok(());
        }
    }
    Err(InstallError::Verification(
        "SHA256SUMS signature verification failed: no pinned key validated the manifest".into(),
    ))
}

/// The `version=<v>` line of a signed manifest.
pub fn parse_manifest_version(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find_map(|l| l.strip_prefix("version="))
        .map(|v| v.trim().to_string())
}

/// `<64-hex>  <filename>` lines; anything else (blank, `version=`) is ignored.
pub fn parse_checksums(text: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    for line in text.lines() {
        let mut parts = line.trim().splitn(2, char::is_whitespace);
        let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
            continue;
        };
        let hash = hash.to_ascii_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            continue;
        }
        out.insert(name.trim().trim_start_matches('*').to_string(), hash);
    }
    out
}

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher)?;
    Ok(hex::encode(hasher.finalize()))
}

pub fn verify_file_sha256(path: &Path, expected: &str) -> Result<(), InstallError> {
    let actual = sha256_file(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(InstallError::Verification(format!(
            "checksum mismatch: expected {expected}, got {actual}"
        )))
    }
}

/// Unpack into a private staging directory next to `dest`, then rename it into
/// place: a crash or a concurrent first run can never leave a half-written
/// install where the launcher would find it.
pub fn unpack_into_place(
    archive: &Path,
    dest: &Path,
    binary: &Path,
    os: OsFamily,
) -> Result<(), InstallError> {
    let parent = dest
        .parent()
        .ok_or_else(|| InstallError::Unpack("destination has no parent".into()))?;
    let name = dest
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let staging = tempfile::Builder::new()
        .prefix(&format!("{name}.partial-"))
        .tempdir_in(parent)?;

    if archive.to_string_lossy().ends_with(".zip") {
        let file = std::fs::File::open(archive)?;
        let mut zip =
            zip::ZipArchive::new(file).map_err(|e| InstallError::Unpack(e.to_string()))?;
        // `extract` rejects entries whose path escapes the target directory.
        zip.extract(staging.path())
            .map_err(|e| InstallError::Unpack(e.to_string()))?;
    } else {
        let file = std::fs::File::open(archive)?;
        let mut tar = tar::Archive::new(flate2::read::GzDecoder::new(file));
        tar.set_preserve_permissions(true);
        // `unpack` refuses `..` and absolute member paths.
        tar.unpack(staging.path())
            .map_err(|e| InstallError::Unpack(e.to_string()))?;
    }
    flatten_single_subdir(staging.path())?;

    let relative = binary
        .strip_prefix(dest)
        .map_err(|_| InstallError::Unpack("binary path is outside the install dir".into()))?;
    make_executable(&staging.path().join(relative), os)?;

    let staged = staging.keep();
    for _ in 0..5 {
        match rename_with_retry(&staged, dest) {
            Ok(()) => return Ok(()),
            Err(_) if binary.exists() => {
                // Another caller finished a complete install first; keep theirs.
                let _ = std::fs::remove_dir_all(&staged);
                return Ok(());
            }
            Err(_) => {
                // An incomplete leftover is in the way: move it aside, then delete.
                let stale = parent.join(format!("{name}.stale-{}", std::process::id()));
                if std::fs::rename(dest, &stale).is_ok() {
                    let _ = std::fs::remove_dir_all(&stale);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(&staged);
    Err(InstallError::Unpack(format!(
        "could not move the unpacked browser into {}",
        dest.display()
    )))
}

/// Windows antivirus briefly holds freshly written files open, which fails the
/// rename with access denied; retry for about 2.5 seconds as the wrapper does.
fn rename_with_retry(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut attempt = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e)
                if cfg!(windows)
                    && e.kind() == std::io::ErrorKind::PermissionDenied
                    && attempt < 10
                    && !to.exists() =>
            {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => return Err(e),
        }
    }
}

/// An archive that wraps everything in one top-level directory is flattened,
/// except a macOS `.app` bundle, whose structure must stay intact.
pub fn flatten_single_subdir(dir: &Path) -> std::io::Result<()> {
    let entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    if entries.len() != 1 || !entries[0].file_type()?.is_dir() {
        return Ok(());
    }
    let sub = entries[0].path();
    if sub.extension().is_some_and(|e| e == "app") {
        return Ok(());
    }
    for item in std::fs::read_dir(&sub)? {
        let item = item?;
        std::fs::rename(item.path(), dir.join(item.file_name()))?;
    }
    std::fs::remove_dir(&sub)
}

#[cfg(unix)]
fn make_executable(path: &Path, _os: OsFamily) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(perms.mode() | 0o111);
        std::fs::set_permissions(path, perms)?;
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path, _os: OsFamily) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer as _, SigningKey};

    fn config(cache: &Path) -> InstallConfig {
        InstallConfig {
            platform: PlatformTag::WindowsX64,
            cache_dir: cache.to_path_buf(),
            binary_override: None,
            custom_download_base: None,
            skip_custom_checksum: false,
            allow_unverified_mirror: false,
            version_override: None,
            official_base_override: None,
        }
    }

    fn fixture(name: &str) -> Vec<u8> {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        std::fs::read(path).unwrap()
    }

    #[test]
    fn cache_layout_matches_the_python_wrapper() {
        let c = config(Path::new("/home/u/.cloakbrowser"));
        assert_eq!(
            c.binary_path("146.0.7680.177.5"),
            Path::new("/home/u/.cloakbrowser/chromium-146.0.7680.177.5/chrome.exe")
        );
        assert_eq!(
            binary_path_in(Path::new("/x"), OsFamily::MacOs),
            Path::new("/x/Chromium.app/Contents/MacOS/Chromium")
        );
        assert_eq!(
            binary_path_in(Path::new("/x"), OsFamily::Linux),
            Path::new("/x/chrome")
        );
    }

    #[test]
    fn from_lookup_reads_the_wrappers_variables_and_ignores_empty_ones() {
        let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        let vars = std::collections::HashMap::from([
            (home, "/home/u"),
            (ENV_BINARY_PATH, ""),
            (ENV_SKIP_CHECKSUM, "TRUE"),
        ]);
        let get = |name: &str| vars.get(name).map(|v| (*v).to_string());
        let Ok(c) = InstallConfig::from_lookup(get) else {
            return; // an unsupported CI platform: nothing to check
        };
        assert_eq!(c.cache_dir, Path::new("/home/u").join(".cloakbrowser"));
        assert!(
            c.binary_override.is_none(),
            "an empty override is no override"
        );
        assert!(c.skip_custom_checksum);

        let vars = std::collections::HashMap::from([(ENV_CACHE_DIR, "/c")]);
        let c =
            InstallConfig::from_lookup(|name| vars.get(name).map(|v| (*v).to_string())).unwrap();
        assert_eq!(c.cache_dir, Path::new("/c"));
        assert!(matches!(
            InstallConfig::from_lookup(|_| None),
            Err(InstallError::NoHomeDir)
        ));
    }

    #[test]
    fn official_urls_try_cloakbrowser_dev_then_github() {
        let c = config(Path::new("/c"));
        assert_eq!(
            c.archive_urls("146.0.7680.177.5"),
            [
                "https://cloakbrowser.dev/chromium-v146.0.7680.177.5/cloakbrowser-windows-x64.zip",
                "https://github.com/CloakHQ/cloakbrowser/releases/download/chromium-v146.0.7680.177.5/cloakbrowser-windows-x64.zip",
            ]
        );
    }

    #[test]
    fn a_custom_mirror_gets_no_github_fallback() {
        let mut c = config(Path::new("/c"));
        c.custom_download_base = Some("https://mirror.example/".into());
        assert_eq!(
            c.archive_urls("1.2.3.4"),
            ["https://mirror.example/chromium-v1.2.3.4/cloakbrowser-windows-x64.zip"]
        );
        assert_eq!(c.manifest_bases("1.2.3.4").len(), 1);
    }

    #[test]
    fn launches_only_the_pin_unless_the_caller_names_a_version() {
        let dir = tempfile::tempdir().unwrap();
        let c = config(dir.path());
        assert!(resolve_installed(&c).unwrap().is_none());

        let pinned = c.binary_path(c.pinned_version());
        std::fs::create_dir_all(pinned.parent().unwrap()).unwrap();
        std::fs::write(&pinned, b"").unwrap();
        assert_eq!(resolve_installed(&c).unwrap(), Some(pinned.clone()));

        // A newer build a separately installed (keyed, 0.7+) wrapper left in
        // the shared cache, named by its auto-update markers: never followed.
        let newer = c.binary_path("999.0.0.0");
        std::fs::create_dir_all(newer.parent().unwrap()).unwrap();
        std::fs::write(&newer, b"").unwrap();
        std::fs::write(dir.path().join("latest_version_windows-x64"), "999.0.0.0\n").unwrap();
        std::fs::write(dir.path().join("latest_version"), "999.0.0.0\n").unwrap();
        assert_eq!(resolve_installed(&c).unwrap(), Some(pinned));

        // Only an explicit choice moves off the pin...
        let mut v = c.clone();
        v.version_override = Some("999.0.0.0".into());
        assert_eq!(resolve_installed(&v).unwrap(), Some(newer));
        // ...and it must be a version, since it becomes a path and a URL.
        v.version_override = Some("../../evil".into());
        assert!(matches!(
            resolve_installed(&v),
            Err(InstallError::InvalidVersion(_))
        ));

        let mut o = c.clone();
        o.binary_override = Some(dir.path().join("missing.exe"));
        assert!(matches!(
            resolve_installed(&o),
            Err(InstallError::OverrideMissing(_))
        ));
    }

    #[test]
    fn parses_checksums_and_ignores_junk() {
        let text = "version=1.2.3\n\
            ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef0123456789  *a.zip\n\
            nothex  b.zip\n\
            \n\
            0123  c.zip\n";
        let sums = parse_checksums(text);
        assert_eq!(sums.len(), 1);
        assert_eq!(
            sums["a.zip"],
            "abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789"
        );
        assert_eq!(parse_manifest_version(text).as_deref(), Some("1.2.3"));
    }

    #[test]
    fn verifies_the_real_cloakhq_signature_on_the_pinned_release() {
        let sums = fixture("chromium-v146.0.7680.177.5.SHA256SUMS");
        let sig = fixture("chromium-v146.0.7680.177.5.SHA256SUMS.sig");
        let expected = verify_manifest(
            &sums,
            &sig,
            "146.0.7680.177.5",
            "cloakbrowser-windows-x64.zip",
            BINARY_SIGNING_PUBKEYS,
        )
        .unwrap();
        assert_eq!(
            expected,
            "b213795cb32c3169f766c74ce1d0275fc89d3df256de39c04da7fb4c23b7fdbe"
        );
    }

    #[test]
    fn rejects_a_tampered_manifest_and_a_downgrade() {
        let mut sums = fixture("chromium-v146.0.7680.177.5.SHA256SUMS");
        let sig = fixture("chromium-v146.0.7680.177.5.SHA256SUMS.sig");
        // Genuine bytes, wrong version requested: the version binding fails.
        let err = verify_manifest(
            &sums,
            &sig,
            "147.0.0.0",
            "cloakbrowser-windows-x64.zip",
            BINARY_SIGNING_PUBKEYS,
        );
        assert!(
            matches!(err, Err(InstallError::Verification(m)) if m.contains("version mismatch"))
        );
        // One flipped hex digit: the signature fails before anything is read.
        let pos = sums.iter().rposition(|b| *b == b'b').unwrap();
        sums[pos] = b'c';
        let err = verify_manifest(
            &sums,
            &sig,
            "146.0.7680.177.5",
            "cloakbrowser-windows-x64.zip",
            BINARY_SIGNING_PUBKEYS,
        );
        assert!(matches!(err, Err(InstallError::Verification(m)) if m.contains("signature")));
    }

    #[test]
    fn signature_check_tries_every_pinned_key_and_skips_bad_ones() {
        let signer = SigningKey::from_bytes(&[7u8; 32]);
        let b64 = base64::engine::general_purpose::STANDARD;
        let public = b64.encode(signer.verifying_key().to_bytes());
        let manifest = b"version=1.0.0.0\n\
            0000000000000000000000000000000000000000000000000000000000000000  x.zip\n";
        let sig = b64.encode(signer.sign(manifest).to_bytes());
        let keys = ["not base64!", BINARY_SIGNING_PUBKEYS[0], public.as_str()];
        assert!(verify_manifest(manifest, sig.as_bytes(), "1.0.0.0", "x.zip", &keys).is_ok());
        assert!(
            verify_manifest(
                manifest,
                sig.as_bytes(),
                "1.0.0.0",
                "x.zip",
                BINARY_SIGNING_PUBKEYS
            )
            .is_err()
        );
        assert!(verify_signature(manifest, b"AAAA", &keys).is_err());
        // Signed, right version, but no line for this platform's archive.
        assert!(verify_manifest(manifest, sig.as_bytes(), "1.0.0.0", "y.zip", &keys).is_err());
    }

    #[test]
    fn checksums_a_fixture_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f.bin");
        std::fs::write(&path, b"abc").unwrap();
        // The FIPS 180-2 test vector for "abc".
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_file(&path).unwrap(), abc);
        assert!(verify_file_sha256(&path, abc).is_ok());
        assert!(verify_file_sha256(&path, &abc.to_uppercase()).is_ok());
        let wrong = abc.replace('b', "c");
        assert!(matches!(
            verify_file_sha256(&path, &wrong),
            Err(InstallError::Verification(_))
        ));
    }

    #[derive(Default)]
    struct Warnings(std::sync::Mutex<Vec<String>>);
    impl DownloadProgress for Warnings {
        fn progress(&self, _: u64, _: Option<u64>) {}
        fn warning(&self, message: &str) {
            self.0.lock().unwrap().push(message.to_string());
        }
    }

    #[test]
    fn a_mirror_without_a_checksum_is_refused_unless_explicitly_allowed() {
        let mut c = config(Path::new("/c"));
        c.custom_download_base = Some("https://mirror.example".into());
        let warnings = Warnings::default();
        let err = check_unverified_mirror(&c, "cloakbrowser-windows-x64.zip", &warnings);
        assert!(matches!(err, Err(InstallError::Verification(_))));
        assert!(warnings.0.lock().unwrap().is_empty());

        c.allow_unverified_mirror = true;
        assert!(check_unverified_mirror(&c, "cloakbrowser-windows-x64.zip", &warnings).is_ok());
        let logged = warnings.0.lock().unwrap();
        assert_eq!(logged.len(), 1);
        assert!(logged[0].contains("UNVERIFIED"), "{}", logged[0]);
    }

    struct Refuse;
    impl LicenseConsent for Refuse {
        fn consent(&self, _: &LicenseNotice) -> bool {
            false
        }
    }

    #[tokio::test]
    async fn download_refuses_without_consent_and_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = config(&dir.path().join("cache"));
        // An unroutable mirror: if consent were skipped this would try to connect.
        c.custom_download_base = Some("http://127.0.0.1:9".into());
        let err = download(&c, "1.0.0.0", &Refuse, &()).await;
        assert!(matches!(err, Err(InstallError::ConsentRefused)));
        assert!(!dir.path().join("cache").exists());
    }

    #[test]
    fn unpacks_a_wrapped_zip_atomically_into_place() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("a.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            zip.start_file("wrapper/chrome.exe", opts).unwrap();
            zip.write_all(b"MZ").unwrap();
            zip.start_file("wrapper/locales/en-US.pak", opts).unwrap();
            zip.write_all(b"pak").unwrap();
            zip.finish().unwrap();
        }
        let dest = dir.path().join("chromium-1.0.0.0");
        let binary = dest.join("chrome.exe");
        unpack_into_place(&archive, &dest, &binary, OsFamily::Windows).unwrap();
        assert_eq!(std::fs::read(&binary).unwrap(), b"MZ");
        assert!(dest.join("locales/en-US.pak").exists());
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().contains(".partial-"))
            .collect();
        assert!(leftovers.is_empty());
    }

    #[test]
    fn zip_with_path_traversal_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("evil.zip");
        {
            let mut zip = zip::ZipWriter::new(std::fs::File::create(&archive).unwrap());
            zip.start_file("../escaped.txt", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"x").unwrap();
            zip.finish().unwrap();
        }
        let dest = dir.path().join("inner").join("chromium-1");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        let _ = unpack_into_place(&archive, &dest, &dest.join("chrome.exe"), OsFamily::Windows);
        assert!(!dir.path().join("inner/escaped.txt").exists());
        assert!(!dir.path().join("escaped.txt").exists());
    }
}
