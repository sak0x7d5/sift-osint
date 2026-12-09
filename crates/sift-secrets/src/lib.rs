//! API keys for hosted AI providers, kept in the OS credential store.
//!
//! The rule this crate exists to hold: a key lives in the credential store
//! (service [`SERVICE`], account = the provider id) or in an environment
//! variable the user named, and nowhere else -- never in `config.toml`, the
//! database, an event, a trace, an error message or a log line.
//!
//! [`ApiKey`] is the only type that carries one. It has a redacting `Debug`,
//! no `Display`, no `Serialize`, and hands out the secret only through
//! [`ApiKey::expose`], so printing or serialising a struct that holds one
//! cannot leak it by accident. Errors from the platform store are mapped to
//! this crate's own messages, never passed through: keyring's `BadEncoding`
//! carries the stored bytes themselves.

use std::collections::HashMap;
use std::sync::Mutex;

/// The credential-store service name every key is filed under.
pub const SERVICE: &str = "sift-osint";

/// One API key. Redacted everywhere except [`ApiKey::expose`].
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    /// A key from user input, trimmed. `None` when nothing is left: an empty
    /// key is "no key", never a key that fails at the provider.
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        let trimmed = value.trim();
        (!trimmed.is_empty()).then(|| Self(trimmed.to_owned()))
    }

    /// The secret itself, for the one place that sends it (an HTTP header).
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(<redacted>)")
    }
}

/// Why the credential store could not answer. Messages never contain a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// No usable credential store on this machine (no Secret Service daemon,
    /// a locked keychain the user declined to open, ...).
    #[error("The system credential store is unavailable: {0}")]
    Unavailable(String),
    /// The store answered, but not with something usable.
    #[error("The system credential store refused the request: {0}")]
    Refused(String),
}

/// Where keys are kept. Implemented by [`OsKeyStore`] for real use and by
/// [`MemoryKeyStore`] for tests.
pub trait KeyStore: Send + Sync {
    /// The key stored for `account`, if any.
    fn get(&self, account: &str) -> Result<Option<ApiKey>, SecretError>;
    /// Store (or replace) the key for `account`.
    fn set(&self, account: &str, key: &ApiKey) -> Result<(), SecretError>;
    /// Remove the key for `account`. `Ok(false)` when there was none.
    fn delete(&self, account: &str) -> Result<bool, SecretError>;
}

/// The operating system's credential store (Windows Credential Manager,
/// macOS Keychain, Secret Service), under service [`SERVICE`].
#[derive(Debug, Clone, Copy, Default)]
pub struct OsKeyStore;

fn map_error(error: &keyring::Error) -> SecretError {
    match error {
        keyring::Error::PlatformFailure(inner) => SecretError::Unavailable(inner.to_string()),
        keyring::Error::NoStorageAccess(inner) => SecretError::Unavailable(inner.to_string()),
        // Never echo the payload: it IS the stored secret.
        keyring::Error::BadEncoding(_) => {
            SecretError::Refused("the stored credential is not valid UTF-8".into())
        }
        keyring::Error::TooLong(name, limit) => {
            SecretError::Refused(format!("the {name} is longer than {limit} characters"))
        }
        keyring::Error::Invalid(name, reason) => {
            SecretError::Refused(format!("invalid {name}: {reason}"))
        }
        keyring::Error::Ambiguous(_) => {
            SecretError::Refused("more than one credential matches".into())
        }
        keyring::Error::NoEntry => SecretError::Refused("no such credential".into()),
        _ => SecretError::Refused("unexpected credential store error".into()),
    }
}

impl OsKeyStore {
    fn entry(account: &str) -> Result<keyring::Entry, SecretError> {
        keyring::Entry::new(SERVICE, account).map_err(|error| map_error(&error))
    }
}

impl KeyStore for OsKeyStore {
    fn get(&self, account: &str) -> Result<Option<ApiKey>, SecretError> {
        match Self::entry(account)?.get_password() {
            Ok(value) => Ok(ApiKey::new(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_error(&error)),
        }
    }

    fn set(&self, account: &str, key: &ApiKey) -> Result<(), SecretError> {
        Self::entry(account)?
            .set_password(key.expose())
            .map_err(|error| map_error(&error))
    }

    fn delete(&self, account: &str) -> Result<bool, SecretError> {
        match Self::entry(account)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(error) => Err(map_error(&error)),
        }
    }
}

/// An in-memory store, for tests and for callers that must not touch the
/// real one.
#[derive(Default)]
pub struct MemoryKeyStore {
    keys: Mutex<HashMap<String, ApiKey>>,
}

impl MemoryKeyStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// A store already holding `key` for `account`.
    pub fn with(account: &str, key: &str) -> Self {
        let store = Self::new();
        if let Some(key) = ApiKey::new(key) {
            store
                .keys
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(account.to_owned(), key);
        }
        store
    }
}

impl std::fmt::Debug for MemoryKeyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MemoryKeyStore(<redacted>)")
    }
}

impl KeyStore for MemoryKeyStore {
    fn get(&self, account: &str) -> Result<Option<ApiKey>, SecretError> {
        Ok(self
            .keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(account)
            .cloned())
    }

    fn set(&self, account: &str, key: &ApiKey) -> Result<(), SecretError> {
        self.keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(account.to_owned(), key.clone());
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<bool, SecretError> {
        Ok(self
            .keys
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(account)
            .is_some())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_key() {
        let key = ApiKey::new("  sk-secret-123  ").unwrap();
        assert_eq!(key.expose(), "sk-secret-123");
        assert_eq!(format!("{key:?}"), "ApiKey(<redacted>)");
        assert!(!format!("{:?}", Some(&key)).contains("secret"));
        assert!(ApiKey::new("   ").is_none());
    }

    #[test]
    fn memory_store_round_trips() {
        let store = MemoryKeyStore::new();
        assert_eq!(store.get("openai").unwrap(), None);
        store.set("openai", &ApiKey::new("k1").unwrap()).unwrap();
        assert_eq!(store.get("openai").unwrap().unwrap().expose(), "k1");
        assert!(!format!("{store:?}").contains("k1"));
        assert!(store.delete("openai").unwrap());
        assert!(!store.delete("openai").unwrap());
    }

    #[test]
    fn bad_encoding_is_never_echoed() {
        let error = map_error(&keyring::Error::BadEncoding(b"sk-leaky".to_vec()));
        assert!(!format!("{error} {error:?}").contains("leaky"));
    }
}
