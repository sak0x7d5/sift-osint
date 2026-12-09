//! The downloader against a local fake release server: no network, no real
//! 562 MB download. A good archive installs; a bad signature or checksum is a
//! verification failure that leaves nothing behind and is never retried from
//! another source; a cancel mid-download leaves nothing behind.

use std::io::Write as _;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use futures::StreamExt as _;
use sha2::{Digest, Sha256};
use sift_browser::install::{
    self, DownloadProgress, InstallConfig, InstallError, InstallPhase, LicenseConsent,
    LicenseNotice,
};
use sift_browser::platform::PlatformTag;

const VERSION: &str = "146.0.7680.177.5";

/// What the fake server serves, and what it saw.
#[derive(Clone)]
struct Release {
    archive: Vec<u8>,
    sums: String,
    sig: String,
    /// Stream the archive in small slow chunks (for the cancel test).
    slow: bool,
    archive_requests: std::sync::Arc<AtomicUsize>,
}

async fn archive(State(release): State<Release>) -> Body {
    release.archive_requests.fetch_add(1, Ordering::SeqCst);
    if !release.slow {
        return Body::from(release.archive.clone());
    }
    let chunks: Vec<Vec<u8>> = release.archive.chunks(1024).map(<[u8]>::to_vec).collect();
    let stream = futures::stream::iter(chunks).then(|chunk| async move {
        tokio::time::sleep(Duration::from_millis(30)).await;
        Ok::<_, std::io::Error>(chunk)
    });
    Body::from_stream(stream)
}

async fn serve(release: Release) -> String {
    let name = PlatformTag::WindowsX64.archive_name();
    let sums = release.sums.clone();
    let sig = release.sig.clone();
    let app = Router::new()
        .route(&format!("/chromium-v{VERSION}/{name}"), get(archive))
        .route(
            &format!("/chromium-v{VERSION}/SHA256SUMS"),
            get(move || async move { sums }),
        )
        .route(
            &format!("/chromium-v{VERSION}/SHA256SUMS.sig"),
            get(move || async move {
                if sig.is_empty() {
                    Err(StatusCode::NOT_FOUND)
                } else {
                    Ok(sig)
                }
            }),
        )
        .with_state(release);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

fn zip_with_chrome() -> Vec<u8> {
    let mut out = std::io::Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("cloakbrowser/chrome.exe", opts).unwrap();
        zip.write_all(b"MZ fake browser").unwrap();
        // Bulk, so the slow stream has many chunks to cancel in.
        zip.start_file("cloakbrowser/resources.pak", opts).unwrap();
        zip.write_all(&vec![7u8; 64 * 1024]).unwrap();
        zip.finish().unwrap();
    }
    out.into_inner()
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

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

struct Yes;
impl LicenseConsent for Yes {
    fn consent(&self, _: &LicenseNotice) -> bool {
        true
    }
}

#[derive(Default)]
struct Recorder {
    phases: Mutex<Vec<InstallPhase>>,
    progress: AtomicUsize,
    /// Cancel once this many progress calls arrived (0 = never).
    cancel_after: usize,
    cancelled: AtomicBool,
}

impl DownloadProgress for Recorder {
    fn progress(&self, _: u64, _: Option<u64>) {
        let seen = self.progress.fetch_add(1, Ordering::SeqCst) + 1;
        if self.cancel_after > 0 && seen >= self.cancel_after {
            self.cancelled.store(true, Ordering::SeqCst);
        }
    }
    fn phase(&self, phase: InstallPhase) {
        self.phases.lock().unwrap().push(phase);
    }
    fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Nothing but (at most) the empty cache folder: no archive, no partial
/// unpack, no install.
fn assert_nothing_left(cache: &Path) {
    let left: Vec<String> = match std::fs::read_dir(cache) {
        Ok(entries) => entries
            .filter_map(Result::ok)
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect(),
        Err(_) => Vec::new(),
    };
    assert!(left.is_empty(), "left behind: {left:?}");
}

#[tokio::test]
async fn a_good_archive_from_a_mirror_is_verified_and_installed() {
    let archive = zip_with_chrome();
    let name = PlatformTag::WindowsX64.archive_name();
    let base = serve(Release {
        sums: format!("{}  {name}\n", sha256(&archive)),
        archive,
        sig: String::new(),
        slow: false,
        archive_requests: Default::default(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let mut c = config(&dir.path().join("cache"));
    c.custom_download_base = Some(base);
    let recorder = Recorder::default();

    let path = install::ensure_installed(&c, &Yes, &recorder)
        .await
        .unwrap();
    assert_eq!(path, c.binary_path(VERSION));
    assert_eq!(std::fs::read(&path).unwrap(), b"MZ fake browser");
    assert_eq!(
        *recorder.phases.lock().unwrap(),
        [InstallPhase::Verifying, InstallPhase::Unpacking]
    );
    assert!(recorder.progress.load(Ordering::SeqCst) > 0);
    // Only the install is left in the cache: no archive, no staging folder.
    let left: Vec<String> = std::fs::read_dir(dir.path().join("cache"))
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, [format!("chromium-{VERSION}")]);
}

#[tokio::test]
async fn a_bad_signature_is_a_verification_failure_and_leaves_nothing() {
    // The official (signed) path, pointed at the fake server: the genuine
    // CloakHQ manifest with a signature that does not match it.
    let archive = zip_with_chrome();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let sums =
        std::fs::read_to_string(fixtures.join(format!("chromium-v{VERSION}.SHA256SUMS"))).unwrap();
    let bad_sig = base64_of(&[1u8; 64]);
    let requests = std::sync::Arc::new(AtomicUsize::new(0));
    let base = serve(Release {
        archive,
        sums,
        sig: bad_sig,
        slow: false,
        archive_requests: requests.clone(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut c = config(&cache);
    c.official_base_override = Some(base);

    let err = install::ensure_installed(&c, &Yes, &Recorder::default())
        .await
        .expect_err("tampered");
    assert!(
        matches!(&err, InstallError::Verification(m) if m.contains("signature")),
        "{err}"
    );
    assert_nothing_left(&cache);
    // Fetched once, never retried from another source.
    assert_eq!(requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_signed_manifest_with_the_wrong_checksum_is_refused_too() {
    // Genuine signature and version, but the archive is not CloakHQ's.
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let read = |ext: &str| {
        std::fs::read_to_string(fixtures.join(format!("chromium-v{VERSION}.{ext}"))).unwrap()
    };
    let base = serve(Release {
        archive: zip_with_chrome(),
        sums: read("SHA256SUMS"),
        sig: read("SHA256SUMS.sig"),
        slow: false,
        archive_requests: Default::default(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut c = config(&cache);
    c.official_base_override = Some(base);
    let err = install::ensure_installed(&c, &Yes, &Recorder::default())
        .await
        .expect_err("checksum");
    assert!(
        matches!(&err, InstallError::Verification(m) if m.contains("checksum mismatch")),
        "{err}"
    );
    assert_nothing_left(&cache);
}

#[tokio::test]
async fn cancelling_mid_download_leaves_nothing() {
    let archive = zip_with_chrome();
    let name = PlatformTag::WindowsX64.archive_name();
    let base = serve(Release {
        sums: format!("{}  {name}\n", sha256(&archive)),
        archive,
        sig: String::new(),
        slow: true,
        archive_requests: Default::default(),
    })
    .await;
    let dir = tempfile::tempdir().unwrap();
    let cache = dir.path().join("cache");
    let mut c = config(&cache);
    c.custom_download_base = Some(base);
    let recorder = Recorder {
        cancel_after: 3,
        ..Recorder::default()
    };
    let err = install::ensure_installed(&c, &Yes, &recorder)
        .await
        .expect_err("cancelled");
    assert!(matches!(err, InstallError::Cancelled), "{err}");
    assert!(recorder.phases.lock().unwrap().is_empty(), "never verified");
    assert_nothing_left(&cache);

    // The same when the caller simply drops the download (the app's cancel
    // during a stalled read): the archive guard deletes the partial file.
    let dropped = tokio::time::timeout(
        Duration::from_millis(150),
        install::ensure_installed(&c, &Yes, &Recorder::default()),
    )
    .await;
    assert!(dropped.is_err(), "timed out mid-download");
    assert_nothing_left(&cache);
}

fn base64_of(bytes: &[u8]) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD.encode(bytes)
}
