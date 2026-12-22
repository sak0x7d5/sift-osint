//! Compatibility with this project's previous name (`legacy.py`).
//!
//! The tool kept its data under an app directory called `sherlock` and read
//! `SHERLOCK_*` environment variables. Those are still honoured, only as a
//! fallback: a file at the old location is used until a file exists at the new
//! one. The desktop app copies the old files across once at startup
//! ([`crate::migrate`]); the originals are never moved or deleted.

use std::path::{Path, PathBuf};

pub const LEGACY_ENV_PREFIX: &str = "SHERLOCK_";
pub const ENV_PREFIX: &str = "SIFT_";
pub const LEGACY_APP_NAME: &str = "sherlock";
pub const APP_NAME: &str = "sift-osint";

/// A read-only view of an environment, so tests and the bridge can pass an
/// explicit one the way the Python functions take `environ=`.
pub trait Environment {
    fn get(&self, name: &str) -> Option<String>;
}

/// The real process environment.
pub struct ProcessEnvironment;

impl Environment for ProcessEnvironment {
    fn get(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    }
}

impl<S: std::hash::BuildHasher> Environment for std::collections::HashMap<String, String, S> {
    fn get(&self, name: &str) -> Option<String> {
        std::collections::HashMap::get(self, name).cloned()
    }
}

impl Environment for std::collections::BTreeMap<String, String> {
    fn get(&self, name: &str) -> Option<String> {
        std::collections::BTreeMap::get(self, name).cloned()
    }
}

/// `SIFT_<name>`, else the legacy `SHERLOCK_<name>`, else None.
///
/// An empty value counts as unset in both spellings, so a set-but-empty
/// `SIFT_DB` does not shadow a real `SHERLOCK_DB`.
pub fn env_value(environment: &dyn Environment, name: &str) -> Option<String> {
    let non_empty = |key: String| environment.get(&key).filter(|value| !value.is_empty());
    non_empty(format!("{ENV_PREFIX}{name}"))
        .or_else(|| non_empty(format!("{LEGACY_ENV_PREFIX}{name}")))
}

/// `new`, unless only `legacy` exists on disk. Once the new file exists it
/// wins permanently.
pub fn prefer_existing(new: PathBuf, legacy: PathBuf) -> PathBuf {
    if new.exists() || !legacy.exists() {
        new
    } else {
        legacy
    }
}

/// Same rule as [`prefer_existing`] with the existence test supplied, for
/// resolving paths that belong to a different machine (the golden fixtures).
pub fn prefer_existing_with<P: AsRef<Path>>(
    new: P,
    legacy: P,
    exists: impl Fn(&Path) -> bool,
) -> P {
    if exists(new.as_ref()) || !exists(legacy.as_ref()) {
        new
    } else {
        legacy
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    #[test]
    fn new_name_wins_and_empty_does_not_shadow() {
        assert_eq!(
            env_value(&env(&[("SHERLOCK_DB", "old")]), "DB").as_deref(),
            Some("old")
        );
        assert_eq!(
            env_value(&env(&[("SIFT_DB", "new"), ("SHERLOCK_DB", "old")]), "DB").as_deref(),
            Some("new")
        );
        assert_eq!(
            env_value(&env(&[("SIFT_DB", ""), ("SHERLOCK_DB", "old")]), "DB").as_deref(),
            Some("old")
        );
        assert_eq!(env_value(&env(&[("SIFT_DB", "")]), "DB"), None);
        assert_eq!(env_value(&env(&[]), "DB"), None);
    }
}
