//! The AI commands' plain halves: hosted-provider consent and API keys, the
//! model a run uses, and the setup server slot. No Tauri types.
//!
//! **Consent is the app's, not the config file's.** It is kept in a small
//! file beside config.toml (`cloud-consent.json`), one grant per provider AND
//! endpoint, because:
//! - config.toml is shared with the command line, which has its own,
//!   different consent rule; a grant written there would silently switch the
//!   CLI's behaviour too.
//! - Consent names a recipient. A grant for `openai` at one URL must not
//!   cover the same provider pointed somewhere else, so it is keyed on both.
//! - Nothing in it is secret; the API key never goes here (it lives in the
//!   OS credential store, `sift-secrets`).
//!
//! The window never receives a key: `set_api_key` takes one in, `has_api_key`
//! answers a boolean, and nothing else reads the store.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sift_ai::cloud::{CLOUD_PRESETS, CloudModelListing, CloudProvider, cloud_preset};
use sift_ai::provider::ProviderError;
use sift_ai::{ApiKey, CloudAccess, CloudConsent, KeyStore};
use sift_app::{AppError, ErrorCode};
use sift_store::config::AiSettings;
use sift_store::legacy::Environment;
use sift_store::paths::ai_config_path;

pub const CONSENT_FILE: &str = "cloud-consent.json";

/// One grant: "page text may be sent to `provider` at `base_url`".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConsentGrant {
    pub provider: String,
    pub base_url: String,
    /// ISO 8601, UTC.
    pub granted_at: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct ConsentFile {
    version: u32,
    grants: Vec<ConsentGrant>,
}

/// `cloud-consent.json`, beside config.toml.
pub fn consent_path(environment: &dyn Environment) -> PathBuf {
    let config = ai_config_path(environment);
    config
        .parent()
        .map_or_else(|| PathBuf::from(CONSENT_FILE), |dir| dir.join(CONSENT_FILE))
}

fn normalise(url: &str) -> String {
    url.trim().trim_end_matches('/').to_owned()
}

/// Every grant on file. A missing or unreadable file is no consent at all,
/// never an error: the run then asks again.
pub fn load_grants(path: &Path) -> Vec<ConsentGrant> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<ConsentFile>(&text).ok())
        .map(|file| file.grants)
        .unwrap_or_default()
}

fn hosted(provider: &str) -> Result<(), AppError> {
    if cloud_preset(provider).is_some() {
        return Ok(());
    }
    let known: Vec<&str> = CLOUD_PRESETS.iter().map(|preset| preset.id).collect();
    Err(AppError::new(
        ErrorCode::InvalidInput,
        format!(
            "provider: not a hosted provider (one of {})",
            known.join(", ")
        ),
    ))
}

fn http_url(base_url: &str) -> Result<String, AppError> {
    sift_store::config::validate_base_url(base_url)
        .map_err(|error| AppError::new(ErrorCode::InvalidInput, format!("base_url: {error}")))
}

/// Record consent for `provider` at `base_url`. Written to a temporary file
/// and renamed, so a crash leaves the old file or the new one.
pub fn grant(
    path: &Path,
    provider: &str,
    base_url: &str,
    granted_at: &str,
) -> Result<(), AppError> {
    hosted(provider)?;
    let base_url = normalise(&http_url(base_url)?);
    let mut grants = load_grants(path);
    grants.retain(|g| !(g.provider == provider && normalise(&g.base_url) == base_url));
    grants.push(ConsentGrant {
        provider: provider.to_owned(),
        base_url,
        granted_at: granted_at.to_owned(),
    });
    let text = serde_json::to_string_pretty(&ConsentFile { version: 1, grants })
        .map_err(|error| AppError::new(ErrorCode::Internal, error.to_string()))?;
    let failed = |error: std::io::Error| {
        AppError::new(ErrorCode::ConfigSaveFailed, "Consent could not be saved.")
            .with_detail(error.to_string())
    };
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(failed)?;
    }
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text).map_err(failed)?;
    std::fs::rename(&temporary, path).map_err(failed)
}

/// Withdraw consent for `provider` at `base_url`. Absent is not an error.
pub fn revoke(path: &Path, provider: &str, base_url: &str) -> Result<(), AppError> {
    let base_url = normalise(base_url);
    let mut grants = load_grants(path);
    let before = grants.len();
    grants.retain(|g| !(g.provider == provider && normalise(&g.base_url) == base_url));
    if grants.len() == before {
        return Ok(());
    }
    let text = serde_json::to_string_pretty(&ConsentFile { version: 1, grants })
        .map_err(|error| AppError::new(ErrorCode::Internal, error.to_string()))?;
    std::fs::write(path, text).map_err(|error| {
        AppError::new(ErrorCode::ConfigSaveFailed, "Consent could not be saved.")
            .with_detail(error.to_string())
    })
}

/// The consent covering exactly what `settings` would send to, if granted.
pub fn consent_for(path: &Path, settings: &AiSettings) -> Option<CloudConsent> {
    load_grants(path)
        .iter()
        .map(|g| CloudConsent::granted(&g.provider, &g.base_url))
        .find(|consent| consent.covers(settings))
}

/// How a run reaches a hosted provider: the stored consent for the
/// configured one (none for a local model), the OS key store, and the
/// process environment for a key variable the user named.
pub fn cloud_access(environment: &dyn Environment, settings: Option<&AiSettings>) -> CloudAccess {
    let path = consent_path(environment);
    CloudAccess {
        consent: settings
            .filter(|s| sift_ai::cloud::is_cloud(s))
            .and_then(|s| consent_for(&path, s)),
        ..CloudAccess::default()
    }
}

/// Store a key for a hosted provider. Never echoed back.
pub fn set_api_key(keys: &dyn KeyStore, provider: &str, key: &str) -> Result<(), AppError> {
    hosted(provider)?;
    let Some(key) = ApiKey::new(key.trim()) else {
        return Err(AppError::new(
            ErrorCode::InvalidInput,
            "api_key: the key is empty",
        ));
    };
    keys.set(provider, &key).map_err(|error| {
        AppError::new(ErrorCode::Internal, "The key could not be stored.")
            .with_detail(error.to_string())
    })
}

pub fn has_api_key(keys: &dyn KeyStore, provider: &str) -> Result<bool, AppError> {
    hosted(provider)?;
    keys.get(provider)
        .map(|key| key.is_some())
        .map_err(|error| {
            AppError::new(
                ErrorCode::Internal,
                "The credential store could not be read.",
            )
            .with_detail(error.to_string())
        })
}

pub fn delete_api_key(keys: &dyn KeyStore, provider: &str) -> Result<bool, AppError> {
    hosted(provider)?;
    keys.delete(provider).map_err(|error| {
        AppError::new(ErrorCode::Internal, "The key could not be removed.")
            .with_detail(error.to_string())
    })
}

/// What the window may know about hosted-provider access for one provider
/// and endpoint: whether a key is stored, and whether consent is on file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CloudState {
    pub provider: String,
    pub base_url: String,
    pub has_key: bool,
    pub consented: bool,
}

pub fn cloud_state(
    environment: &dyn Environment,
    keys: &dyn KeyStore,
    provider: &str,
    base_url: &str,
) -> Result<CloudState, AppError> {
    let has_key = has_api_key(keys, provider)?;
    let mut probe = AiSettings::new("http://127.0.0.1:1", "m")
        .map_err(|error| AppError::new(ErrorCode::Internal, error))?;
    probe.provider = provider.to_owned();
    probe.base_url = normalise(base_url);
    Ok(CloudState {
        provider: provider.to_owned(),
        base_url: normalise(base_url),
        has_key,
        consented: consent_for(&consent_path(environment), &probe).is_some(),
    })
}

/// Whether a STORED key for `provider` may be sent to `base_url` by the
/// settings screen's reads: the provider's own address, or an endpoint the
/// user already agreed to. The endpoint field is free text and the list
/// loads as it changes, so without this a typo'd or pasted address would
/// receive the key with nobody having confirmed it.
fn key_may_go_to(consent: &Path, provider: &str, base_url: &str) -> bool {
    let base_url = normalise(base_url);
    cloud_preset(provider)
        .and_then(|preset| preset.default_base_url)
        .is_some_and(|default| normalise(default) == base_url)
        || load_grants(consent)
            .iter()
            .any(|g| g.provider == provider && normalise(&g.base_url) == base_url)
}

/// One attempt and short clocks: these reads answer a screen, not a run.
fn picker_access(keys: Arc<dyn KeyStore>) -> CloudAccess {
    CloudAccess {
        // The reads below send no page text, so no consent is involved.
        consent: None,
        keys,
        // The credential store only: the screen says "Key stored" from it.
        env: Arc::new(|_| None),
        policy: sift_ai::RetryPolicy {
            max_attempts: 1,
            connect_timeout: std::time::Duration::from_secs(8),
            read_timeout: std::time::Duration::from_secs(20),
            ..sift_ai::RetryPolicy::default()
        },
    }
}

fn provider_app_error(error: ProviderError) -> AppError {
    let event = sift_ai::pipeline::ai_event_error(&sift_ai::AiError::Provider(error));
    let code = serde_json::from_value::<ErrorCode>(serde_json::Value::String(event.code.into()))
        .unwrap_or(ErrorCode::Internal);
    AppError::new(code, event.message)
}

/// The provider the model picker lists from, with the stored key. Blocking
/// (the credential store). Errors: `invalid_input`, `ai_key_missing`,
/// `ai_consent_required` (a key would go to an endpoint not agreed to).
pub fn picker_provider(
    keys: Arc<dyn KeyStore>,
    consent: &Path,
    provider: &str,
    base_url: &str,
) -> Result<CloudProvider, AppError> {
    hosted(provider)?;
    let base_url = normalise(&http_url(base_url)?);
    let has_key = has_api_key(keys.as_ref(), provider)?;
    if has_key && !key_may_go_to(consent, provider, &base_url) {
        return Err(AppError::new(
            ErrorCode::AiConsentRequired,
            "The model list loads from this address after you agree to use it.",
        ));
    }
    let mut settings = AiSettings::new(&base_url, "unset")
        .map_err(|error| AppError::new(ErrorCode::InvalidInput, format!("base_url: {error}")))?;
    settings.provider = provider.to_owned();
    CloudProvider::new(settings, &picker_access(keys)).map_err(provider_app_error)
}

/// Every model the provider lists, for the picker. Empty when the provider
/// has no listing route. Errors are the `ai_*` codes a run would use; none
/// carries the key (the provider's messages are scrubbed before they are
/// kept).
pub async fn list_cloud_models(
    provider: CloudProvider,
) -> Result<Vec<CloudModelListing>, AppError> {
    provider
        .list_model_listings()
        .await
        .map(Option::unwrap_or_default)
        .map_err(provider_app_error)
}

/// What the configured hosted model's provider allows today, for the line
/// the Scan screen shows before a run. Never an error: a check that cannot
/// answer is `unknown`, and a scan never waits on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CloudQuota {
    /// An OpenRouter `:free` model: the key's free requests for this UTC day.
    DailyFree {
        used: i64,
        limit: i64,
        remaining: i64,
        /// The next 00:00 UTC, ISO 8601.
        resets_at: String,
    },
    /// An OpenRouter paid model: no daily cap; every request spends credit.
    Paid,
    Unknown {
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

impl CloudQuota {
    fn unknown(reason: impl Into<String>) -> Self {
        Self::Unknown {
            reason: Some(reason.into()),
        }
    }
}

/// The quota check before any network: answered outright, or a provider to
/// ask. Blocking (the consent file, the credential store).
pub enum QuotaStep {
    Answered(CloudQuota),
    Ask(Box<CloudProvider>),
}

pub fn prepare_quota(
    settings: Option<&AiSettings>,
    keys: Arc<dyn KeyStore>,
    consent: &Path,
) -> QuotaStep {
    let Some(settings) = settings.filter(|s| s.provider == "openrouter") else {
        return QuotaStep::Answered(CloudQuota::Unknown { reason: None });
    };
    if !sift_ai::cloud::bare_model(settings).ends_with(":free") {
        return QuotaStep::Answered(CloudQuota::Paid);
    }
    if !key_may_go_to(consent, &settings.provider, &settings.base_url) {
        return QuotaStep::Answered(CloudQuota::unknown("this endpoint has not been agreed to"));
    }
    match CloudProvider::new(settings.clone(), &picker_access(keys)) {
        Ok(provider) => QuotaStep::Ask(Box::new(provider)),
        Err(error) => QuotaStep::Answered(CloudQuota::unknown(error.to_string())),
    }
}

/// The next 00:00 UTC after `now`, when OpenRouter's free count resets.
pub fn next_utc_midnight(now: chrono::DateTime<chrono::Utc>) -> String {
    let tomorrow = now.date_naive() + chrono::Days::new(1);
    tomorrow
        .and_hms_opt(0, 0, 0)
        .expect("midnight exists")
        .and_utc()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

pub async fn finish_quota(step: QuotaStep, now: chrono::DateTime<chrono::Utc>) -> CloudQuota {
    let provider = match step {
        QuotaStep::Answered(answer) => return answer,
        QuotaStep::Ask(provider) => provider,
    };
    match provider.free_daily_requests().await {
        Ok(Some(counts)) => CloudQuota::DailyFree {
            used: counts.used,
            limit: counts.limit,
            remaining: counts.remaining,
            resets_at: next_utc_midnight(now),
        },
        Ok(None) => CloudQuota::unknown("the provider did not report an allowance"),
        Err(error) => CloudQuota::unknown(error.to_string()),
    }
}

/// The scan environment a run of the app uses: the process's own, plus the
/// stored consent for the configured hosted provider.
pub fn scan_environment(environment: &dyn Environment) -> sift_scan::ScanEnvironment {
    let mut scan_env = sift_scan::ScanEnvironment::from_environment(environment);
    scan_env.ai.options.cloud = cloud_access(environment, scan_env.ai.settings.as_ref());
    scan_env
}

/// The settings `ai_discover` tries: the stored `[ai]` (local only), with
/// whatever the window passed in place of each.
pub fn discover_settings(
    environment: &dyn Environment,
    base_url: Option<&str>,
    models_dir: Option<&str>,
    server_binary: Option<&str>,
) -> Result<AiSettings, AppError> {
    let stored = sift_store::config::load_settings_or_default(None, environment)
        .0
        .ai
        .filter(|ai| !sift_ai::cloud::is_cloud(ai));
    let env_url = environment
        .get("LLAMA_SERVER_BASE_URL")
        .filter(|value| !value.is_empty());
    let url = sift_ai::setup::discover_setup_base_url(
        base_url.filter(|s| !s.is_empty()),
        stored.as_ref(),
        env_url.as_deref(),
    );
    let model = stored.as_ref().map_or("unset", |s| s.model.as_str());
    let mut settings = AiSettings::new(&url, model)
        .map_err(|error| AppError::new(ErrorCode::InvalidInput, format!("base_url: {error}")))?;
    if let Some(stored) = &stored {
        settings.models_dir.clone_from(&stored.models_dir);
        settings.server_binary.clone_from(&stored.server_binary);
        settings.context_length = stored.context_length;
        settings.temperature = stored.temperature;
    }
    if let Some(folder) = models_dir.filter(|s| !s.is_empty()) {
        settings.models_dir = Some(folder.to_owned());
    }
    if let Some(binary) = server_binary.filter(|s| !s.is_empty()) {
        settings.server_binary = Some(binary.to_owned());
    }
    Ok(settings)
}

/// The preset file a managed server is started with, beside config.toml.
pub fn preset_path(environment: &dyn Environment) -> PathBuf {
    ai_config_path(environment).parent().map_or_else(
        || PathBuf::from("llama-models.ini"),
        |dir| dir.join("llama-models.ini"),
    )
}

/// The server a Model setup started, kept until `ai_setup_close` (or the
/// next discovery, or quitting), and the discovery in flight, if any.
///
/// A discovery can wait up to 90 s for a server to load its model. Cancelling
/// it drops the discovery's future, and with it the server it was starting:
/// `ManagedLlamaServer`'s `Drop` kills the process tree, so no model is left
/// resident.
#[derive(Default)]
pub struct SetupServer {
    pub server: tauri::async_runtime::Mutex<Option<sift_ai::server::ManagedLlamaServer>>,
    discovery: std::sync::Mutex<Option<InFlight>>,
    next_id: std::sync::atomic::AtomicU64,
}

struct InFlight {
    id: u64,
    cancel: tokio::sync::oneshot::Sender<()>,
}

/// One discovery's claim on the slot: its id, and the receiver that resolves
/// when it is cancelled (or superseded by the next discovery).
pub struct DiscoveryTicket {
    pub id: u64,
    pub cancelled: tokio::sync::oneshot::Receiver<()>,
}

impl SetupServer {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<InFlight>> {
        self.discovery
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Claim the slot for a new discovery, cancelling the one in flight.
    pub fn begin_discovery(&self) -> DiscoveryTicket {
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let (cancel, cancelled) = tokio::sync::oneshot::channel();
        if let Some(previous) = self.slot().replace(InFlight { id, cancel }) {
            let _ = previous.cancel.send(());
        }
        DiscoveryTicket { id, cancelled }
    }

    /// Release the slot once a discovery has ended, unless a newer one holds it.
    pub fn end_discovery(&self, id: u64) {
        let mut slot = self.slot();
        if slot.as_ref().is_some_and(|in_flight| in_flight.id == id) {
            *slot = None;
        }
    }

    /// Cancel the discovery in flight. True if there was one.
    pub fn cancel_discovery(&self) -> bool {
        match self.slot().take() {
            Some(in_flight) => {
                let _ = in_flight.cancel.send(());
                true
            }
            None => false,
        }
    }

    /// Whether a discovery is still running (its future not yet dropped).
    pub fn discovering(&self) -> bool {
        self.slot().is_some()
    }
}

/// The key store the commands use; tests substitute a memory one.
pub struct AppKeys(pub Arc<dyn KeyStore>);

impl AppKeys {
    pub fn os() -> Self {
        Self(Arc::new(sift_ai::OsKeyStore))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sift_ai::MemoryKeyStore;

    #[test]
    fn closing_setup_cancels_the_discovery_in_flight() {
        let setup = SetupServer::default();
        let mut ticket = setup.begin_discovery();
        assert!(setup.discovering());
        assert!(ticket.cancelled.try_recv().is_err(), "not cancelled yet");
        assert!(setup.cancel_discovery());
        assert!(
            ticket.cancelled.try_recv().is_ok(),
            "cancel reaches the discovery"
        );
        assert!(!setup.discovering());
        assert!(!setup.cancel_discovery(), "idempotent");
    }

    #[test]
    fn a_new_discovery_supersedes_the_old_one() {
        let setup = SetupServer::default();
        let mut first = setup.begin_discovery();
        let mut second = setup.begin_discovery();
        assert!(first.cancelled.try_recv().is_ok(), "the first is cancelled");
        // The first ending late must not release the second's slot.
        setup.end_discovery(first.id);
        assert!(setup.discovering());
        assert!(second.cancelled.try_recv().is_err());
        setup.end_discovery(second.id);
        assert!(!setup.discovering());
    }

    #[test]
    fn consent_is_per_provider_and_endpoint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("cfg").join(CONSENT_FILE);
        let mut settings = AiSettings::new("https://api.openai.com/v1", "gpt").expect("s");
        settings.provider = "openai".into();
        assert!(consent_for(&path, &settings).is_none(), "nothing on file");

        grant(&path, "openai", "https://api.openai.com/v1/", "t").expect("grant");
        assert!(consent_for(&path, &settings).is_some());
        // The same provider elsewhere is another recipient.
        settings.base_url = "https://proxy.example/v1".into();
        assert!(consent_for(&path, &settings).is_none());
        // Granting twice keeps one grant.
        grant(&path, "openai", "https://api.openai.com/v1", "t2").expect("again");
        assert_eq!(load_grants(&path).len(), 1);
        revoke(&path, "openai", "https://api.openai.com/v1").expect("revoke");
        assert!(load_grants(&path).is_empty());

        assert_eq!(
            grant(&path, "llamacpp", "http://127.0.0.1:8080", "t")
                .expect_err("local")
                .code,
            ErrorCode::InvalidInput
        );
        assert_eq!(
            grant(&path, "openai", "ftp://x", "t")
                .expect_err("url")
                .code,
            ErrorCode::InvalidInput
        );
        // Unreadable is no consent, never an error.
        std::fs::write(&path, "{not json").expect("w");
        assert!(load_grants(&path).is_empty());
    }

    const SECRET: &str = "sk-or-SECRET-91c2";

    /// A one-connection-per-answer HTTP server on loopback: every request
    /// gets `body`. Returns its base URL and the request heads it saw.
    fn fake_http(
        status: u16,
        body: serde_json::Value,
        answers: usize,
    ) -> (String, Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let base = format!("http://{}/api/v1", listener.local_addr().expect("addr"));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let record = seen.clone();
        std::thread::spawn(move || {
            for _ in 0..answers {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut head = Vec::new();
                let mut byte = [0_u8; 1];
                while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                    head.push(byte[0]);
                }
                record
                    .lock()
                    .expect("lock")
                    .push(String::from_utf8_lossy(&head).into_owned());
                let text = body.to_string();
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{text}",
                    text.len()
                );
            }
        });
        (base, seen)
    }

    fn openrouter(base_url: &str, model: &str) -> AiSettings {
        let mut settings = AiSettings::new(base_url, model).expect("settings");
        settings.provider = "openrouter".into();
        settings
    }

    fn keys_with_secret() -> Arc<dyn KeyStore> {
        Arc::new(MemoryKeyStore::with("openrouter", SECRET))
    }

    #[test]
    fn the_free_count_resets_at_the_next_utc_midnight() {
        let at = |text: &str| {
            chrono::DateTime::parse_from_rfc3339(text)
                .expect("time")
                .with_timezone(&chrono::Utc)
        };
        assert_eq!(
            next_utc_midnight(at("2026-12-08T13:45:00Z")),
            "2026-12-09T00:00:00Z"
        );
        assert_eq!(
            next_utc_midnight(at("2026-12-31T23:59:59Z")),
            "2027-01-01T00:00:00Z"
        );
        // A local time already past midnight UTC still counts from UTC.
        assert_eq!(
            next_utc_midnight(at("2026-12-08T23:30:00-05:00")),
            "2026-12-10T00:00:00Z"
        );
    }

    #[test]
    fn quota_is_unknown_or_paid_without_asking_anyone() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consent = dir.path().join(CONSENT_FILE);
        let answer = |settings: Option<&AiSettings>| match prepare_quota(
            settings,
            keys_with_secret(),
            &consent,
        ) {
            QuotaStep::Answered(answer) => answer,
            QuotaStep::Ask(_) => panic!("nothing should be asked"),
        };
        assert_eq!(answer(None), CloudQuota::Unknown { reason: None });
        let mut groq = openrouter("https://api.groq.com/openai/v1", "llama:free");
        groq.provider = "groq".into();
        assert_eq!(answer(Some(&groq)), CloudQuota::Unknown { reason: None });
        assert_eq!(
            answer(Some(&openrouter(
                "https://openrouter.ai/api/v1",
                "openai/gpt-4o-mini"
            ))),
            CloudQuota::Paid
        );
        // A free model at an endpoint nobody agreed to: the key stays home.
        assert!(matches!(
            answer(Some(&openrouter("https://proxy.example/v1", "x/y:free"))),
            CloudQuota::Unknown { reason: Some(_) }
        ));
        assert_eq!(
            serde_json::to_value(CloudQuota::Paid).expect("json"),
            serde_json::json!({"kind": "paid"})
        );
        assert_eq!(
            serde_json::to_value(CloudQuota::Unknown { reason: None }).expect("json"),
            serde_json::json!({"kind": "unknown"})
        );
    }

    #[test]
    fn quota_reads_the_free_allowance_from_the_key_route() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consent = dir.path().join(CONSENT_FILE);
        let (base, seen) = fake_http(
            200,
            serde_json::json!({"data": {"is_free_tier": true,
                "free_model_daily_requests": {"used": 13, "limit": 50, "remaining": 37}}}),
            1,
        );
        grant(&consent, "openrouter", &base, "t").expect("grant");
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-08T13:45:00Z")
            .expect("time")
            .with_timezone(&chrono::Utc);
        let settings = openrouter(&base, "meta-llama/llama-3.3-70b-instruct:free");
        let step = prepare_quota(Some(&settings), keys_with_secret(), &consent);
        let answer = tauri::async_runtime::block_on(finish_quota(step, now));
        assert_eq!(
            serde_json::to_value(&answer).expect("json"),
            serde_json::json!({"kind": "daily_free", "used": 13, "limit": 50,
                "remaining": 37, "resets_at": "2026-12-09T00:00:00Z"})
        );
        let heads = seen.lock().expect("lock").clone();
        assert!(heads[0].starts_with("GET /api/v1/key "), "{heads:?}");
        assert!(
            heads[0]
                .to_lowercase()
                .contains(&format!("authorization: bearer {}", SECRET.to_lowercase())),
            "{heads:?}"
        );
    }

    #[test]
    fn a_failing_quota_check_is_unknown_and_carries_no_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consent = dir.path().join(CONSENT_FILE);
        let (base, _) = fake_http(
            401,
            serde_json::json!({"error": {"message": format!("bad key {SECRET}")}}),
            1,
        );
        grant(&consent, "openrouter", &base, "t").expect("grant");
        let settings = openrouter(&base, "x/y:free");
        let step = prepare_quota(Some(&settings), keys_with_secret(), &consent);
        let answer = tauri::async_runtime::block_on(finish_quota(step, chrono::Utc::now()));
        assert!(
            matches!(answer, CloudQuota::Unknown { reason: Some(_) }),
            "{answer:?}"
        );
        let text = serde_json::to_string(&answer).expect("json");
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn the_picker_lists_models_and_never_sends_a_key_to_an_unagreed_endpoint() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consent = dir.path().join(CONSENT_FILE);
        let (base, seen) = fake_http(
            200,
            serde_json::json!({"data": [
                {"id": "a/b:free", "name": "B (free)", "pricing": {"prompt": "0", "completion": "0"},
                 "supported_parameters": ["structured_outputs"]},
                {"id": "c/d", "pricing": {"prompt": "0.000001", "completion": "0.000002"}},
            ]}),
            1,
        );

        // A key is stored, the address was never agreed to: nothing is sent.
        let error = picker_provider(keys_with_secret(), &consent, "openrouter", &base)
            .expect_err("refused");
        assert_eq!(error.code, ErrorCode::AiConsentRequired);
        assert!(seen.lock().expect("lock").is_empty());

        // No key at all: the run's own code.
        let empty: Arc<dyn KeyStore> = Arc::new(MemoryKeyStore::new());
        let error = picker_provider(
            empty,
            &consent,
            "openrouter",
            "https://openrouter.ai/api/v1",
        )
        .expect_err("no key");
        assert_eq!(error.code, ErrorCode::AiKeyMissing);
        assert_eq!(
            picker_provider(keys_with_secret(), &consent, "llamacpp", &base)
                .expect_err("local")
                .code,
            ErrorCode::InvalidInput
        );

        grant(&consent, "openrouter", &base, "t").expect("grant");
        let provider =
            picker_provider(keys_with_secret(), &consent, "openrouter", &base).expect("provider");
        let listings =
            tauri::async_runtime::block_on(list_cloud_models(provider)).expect("listings");
        let json = serde_json::to_value(&listings).expect("json");
        assert_eq!(
            json[0],
            serde_json::json!({"id": "a/b:free", "display_name": "B (free)",
                "context_length": null, "free": true, "prompt_price_per_million": 0.0,
                "completion_price_per_million": 0.0, "structured_output": true})
        );
        assert_eq!(json[1]["free"], false);
        assert_eq!(json[1]["prompt_price_per_million"], 1.0);
        assert_eq!(json[1]["structured_output"], serde_json::Value::Null);
        assert!(!json.to_string().contains("SECRET"));
    }

    #[test]
    fn picker_errors_never_carry_the_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let consent = dir.path().join(CONSENT_FILE);
        let (base, _) = fake_http(
            403,
            serde_json::json!({"error": {"message": format!("refused {SECRET}")}}),
            1,
        );
        grant(&consent, "openrouter", &base, "t").expect("grant");
        let provider =
            picker_provider(keys_with_secret(), &consent, "openrouter", &base).expect("provider");
        let error =
            tauri::async_runtime::block_on(list_cloud_models(provider)).expect_err("refused");
        assert_eq!(error.code, ErrorCode::AiKeyRejected);
        let text = serde_json::to_string(&error).expect("json");
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn keys_go_in_and_only_a_boolean_comes_out() {
        let keys = MemoryKeyStore::new();
        assert!(!has_api_key(&keys, "groq").expect("has"));
        set_api_key(&keys, "groq", "  gsk_secret  ").expect("set");
        assert!(has_api_key(&keys, "groq").expect("has"));
        assert_eq!(
            keys.get("groq").expect("get").expect("some").expose(),
            "gsk_secret"
        );
        assert!(delete_api_key(&keys, "groq").expect("delete"));
        assert!(!has_api_key(&keys, "groq").expect("has"));
        assert_eq!(
            set_api_key(&keys, "groq", "   ").expect_err("empty").code,
            ErrorCode::InvalidInput
        );
        assert_eq!(
            set_api_key(&keys, "llamacpp", "k").expect_err("local").code,
            ErrorCode::InvalidInput
        );
    }
}
