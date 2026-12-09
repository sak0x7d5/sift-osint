//! Where the database and the config file live.
//!
//! These must resolve to exactly the folders the Python version uses, or a user
//! upgrading to the Rust build opens an empty database and default settings
//! while their evidence sits untouched next door. Python resolves them with
//! `platformdirs` (`appauthor=False`), then `legacy.prefer_existing` between
//! the new app name and the old one, with `SIFT_DB` / `SIFT_CONFIG` (or their
//! `SHERLOCK_*` spellings) overriding both. This module reproduces that,
//! including platformdirs 4.x's details:
//!
//! - Windows: `WIN_PD_OVERRIDE_LOCAL_APPDATA` if it is a fully qualified path,
//!   else the Local AppData known folder (SHGetKnownFolderPath, which is what
//!   platformdirs asks for through ctypes). Data and config are the same folder.
//! - Linux: `$XDG_DATA_HOME` / `$XDG_CONFIG_HOME` when absolute, else
//!   `~/.local/share` / `~/.config`.
//! - macOS: the same XDG variables (platformdirs mixes them in on macOS too),
//!   else `~/Library/Application Support` for both.
//!
//! The resolution is written against an explicit [`PathContext`] so the Linux
//! and macOS answers can be checked on any host against `tests/golden/paths.json`.

use std::path::{Path, PathBuf};

use crate::legacy::{
    APP_NAME, Environment, LEGACY_APP_NAME, ProcessEnvironment, env_value, prefer_existing,
};

pub const DB_FILENAME: &str = "sift-osint.db";
pub const LEGACY_DB_FILENAME: &str = "sherlock.db";
pub const CONFIG_FILENAME: &str = "config.toml";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    fn separator(self) -> char {
        if self == Self::Windows { '\\' } else { '/' }
    }
}

/// Everything resolution reads from the machine, made explicit.
pub struct PathContext<'a> {
    pub platform: Platform,
    pub environment: &'a dyn Environment,
    /// The home directory `~` expands to (POSIX: `$HOME` or the passwd entry;
    /// Windows: `%USERPROFILE%`).
    pub home: Option<String>,
    /// Windows only: the Local AppData known folder.
    pub local_appdata: Option<String>,
}

impl PathContext<'static> {
    /// The context of this process, as Python would see it.
    pub fn current() -> Self {
        let platform = Platform::current();
        let environment = &ProcessEnvironment;
        PathContext {
            platform,
            environment,
            home: real_home(platform),
            local_appdata: real_local_appdata(),
        }
    }
}

#[cfg(windows)]
fn real_local_appdata() -> Option<String> {
    dirs::data_local_dir().map(|path| path.to_string_lossy().into_owned())
}

#[cfg(not(windows))]
fn real_local_appdata() -> Option<String> {
    None
}

fn real_home(platform: Platform) -> Option<String> {
    let env = ProcessEnvironment;
    if platform == Platform::Windows {
        // pathlib's Windows expanduser: USERPROFILE, else HOMEDRIVE + HOMEPATH.
        if let Some(profile) = env.get("USERPROFILE").filter(|v| !v.is_empty()) {
            return Some(profile);
        }
        return match (env.get("HOMEDRIVE"), env.get("HOMEPATH")) {
            (drive, Some(path)) => Some(format!("{}{path}", drive.unwrap_or_default())),
            _ => None,
        };
    }
    match env.get("HOME") {
        Some(home) => Some(home),
        None => std::env::home_dir().map(|path| path.to_string_lossy().into_owned()),
    }
}

/// `pathlib.Path(text)` as a string: separators unified, empty and `.` parts
/// dropped, a trailing separator removed. `..` is kept, as pathlib keeps it.
pub fn normalize(text: &str, platform: Platform) -> String {
    let sep = platform.separator();
    let unified: String = if platform == Platform::Windows {
        text.replace('/', "\\")
    } else {
        text.to_owned()
    };

    let (anchor, rest) = split_anchor(&unified, platform);
    let parts: Vec<&str> = rest
        .split(sep)
        .filter(|part| !part.is_empty() && *part != ".")
        .collect();
    let joined = parts.join(&sep.to_string());
    if anchor.is_empty() && joined.is_empty() {
        return ".".to_owned();
    }
    format!("{anchor}{joined}")
}

/// The drive + root prefix pathlib keeps verbatim, and what follows it.
fn split_anchor(text: &str, platform: Platform) -> (String, &str) {
    if platform == Platform::Windows {
        let bytes = text.as_bytes();
        // UNC: \\server\share\...
        if let Some(unc) = text.strip_prefix("\\\\") {
            let mut pieces = unc.splitn(3, '\\');
            let server = pieces.next().unwrap_or("");
            let share = pieces.next().unwrap_or("");
            let rest = pieces.next().unwrap_or("");
            return (format!("\\\\{server}\\{share}\\"), rest);
        }
        if bytes.len() >= 2 && bytes[1] == b':' && bytes[0].is_ascii_alphabetic() {
            let drive = &text[..2];
            let after = &text[2..];
            if let Some(stripped) = after.strip_prefix('\\') {
                return (format!("{drive}\\"), stripped.trim_start_matches('\\'));
            }
            return (drive.to_owned(), after);
        }
        if let Some(stripped) = text.strip_prefix('\\') {
            return ("\\".to_owned(), stripped);
        }
        return (String::new(), text);
    }
    // POSIX: exactly two leading slashes are significant; one or three+ are "/".
    if text.starts_with("//") && !text.starts_with("///") {
        return ("//".to_owned(), &text[2..]);
    }
    if let Some(stripped) = text.strip_prefix('/') {
        return ("/".to_owned(), stripped.trim_start_matches('/'));
    }
    (String::new(), text)
}

fn join(base: &str, name: &str, platform: Platform) -> String {
    let sep = platform.separator();
    if base.ends_with(sep) || (platform == Platform::Windows && base.ends_with('/')) {
        format!("{base}{name}")
    } else {
        format!("{base}{sep}{name}")
    }
}

/// `Path(text).expanduser()`, applied to a `SIFT_DB` / `SIFT_CONFIG` override.
pub fn expand_user(text: &str, context: &PathContext<'_>) -> String {
    let normalized = normalize(text, context.platform);
    let sep = context.platform.separator();
    let Some(after_tilde) = normalized.strip_prefix('~') else {
        return normalized;
    };
    let (user, rest) = match after_tilde.find(sep) {
        Some(index) => (&after_tilde[..index], &after_tilde[index..]),
        None => (after_tilde, ""),
    };
    let Some(home) = context.home.as_deref() else {
        return normalized;
    };
    let home = normalize(home, context.platform);
    if user.is_empty() {
        return normalize(&format!("{home}{rest}"), context.platform);
    }
    if context.platform == Platform::Windows {
        // pathlib (3.13, Windows): `~other` is a sibling of the current home.
        if let Some((parent, _)) = home.rsplit_once(sep) {
            return normalize(&format!("{parent}{sep}{user}{rest}"), context.platform);
        }
    }
    // POSIX `~user` needs the passwd database; leave it as Python would if the
    // lookup failed rather than guess.
    normalized
}

/// platformdirs' `_xdg_dir`: the variable's value if it is an absolute POSIX path.
fn xdg_dir(context: &PathContext<'_>, name: &str) -> Option<String> {
    context
        .environment
        .get(name)
        .filter(|value| value.starts_with('/'))
}

fn expand_home_default(context: &PathContext<'_>, suffix: &str) -> String {
    let home = context.home.clone().unwrap_or_default();
    let trimmed = home.trim_end_matches('/');
    format!("{trimmed}/{suffix}")
}

fn windows_base(context: &PathContext<'_>) -> String {
    let override_value = context
        .environment
        .get("WIN_PD_OVERRIDE_LOCAL_APPDATA")
        .map(|value| value.trim().to_owned())
        .unwrap_or_default();
    if is_fully_qualified_windows(&override_value) {
        // platformdirs runs os.path.normpath over whichever answer it got.
        return normalize(&override_value, Platform::Windows);
    }
    normalize(
        context.local_appdata.as_deref().unwrap_or_default(),
        Platform::Windows,
    )
}

/// platformdirs' `_is_fully_qualified`.
fn is_fully_qualified_windows(path: &str) -> bool {
    let unified = path.replace('/', "\\");
    let bytes = unified.as_bytes();
    if let Some(after_slashes) = unified.strip_prefix("\\\\") {
        // `get` rather than slicing: a non-ASCII path must not panic here.
        let body = match (unified.get(..8), unified.get(8..)) {
            (Some(prefix), Some(rest)) if prefix.eq_ignore_ascii_case("\\\\?\\UNC\\") => rest,
            _ => after_slashes,
        };
        let mut pieces = body.splitn(3, '\\');
        let server = pieces.next().unwrap_or("");
        let share = pieces.next().unwrap_or("");
        return !server.is_empty() && !share.is_empty();
    }
    bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\'
}

/// `platformdirs.user_data_path(app, appauthor=False)`.
pub fn user_data_dir(app: &str, context: &PathContext<'_>) -> String {
    match context.platform {
        Platform::Windows => join(&windows_base(context), app, Platform::Windows),
        Platform::Linux => {
            let base = xdg_dir(context, "XDG_DATA_HOME")
                .unwrap_or_else(|| expand_home_default(context, ".local/share"));
            normalize(&join(&base, app, Platform::Linux), Platform::Linux)
        }
        Platform::MacOs => {
            let base = xdg_dir(context, "XDG_DATA_HOME")
                .unwrap_or_else(|| expand_home_default(context, "Library/Application Support"));
            normalize(&join(&base, app, Platform::MacOs), Platform::MacOs)
        }
    }
}

/// `platformdirs.user_config_path(app, appauthor=False)`.
pub fn user_config_dir(app: &str, context: &PathContext<'_>) -> String {
    match context.platform {
        Platform::Windows => user_data_dir(app, context),
        Platform::Linux => {
            let base = xdg_dir(context, "XDG_CONFIG_HOME")
                .unwrap_or_else(|| expand_home_default(context, ".config"));
            normalize(&join(&base, app, Platform::Linux), Platform::Linux)
        }
        Platform::MacOs => {
            let base = xdg_dir(context, "XDG_CONFIG_HOME")
                .unwrap_or_else(|| expand_home_default(context, "Library/Application Support"));
            normalize(&join(&base, app, Platform::MacOs), Platform::MacOs)
        }
    }
}

/// Where a lookup lands: either an explicit override, or the new/legacy pair
/// that `prefer_existing` chooses between.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolution {
    Override(String),
    Candidates { new: String, legacy: String },
}

impl Resolution {
    pub fn choose(self, exists: impl Fn(&Path) -> bool) -> String {
        match self {
            Self::Override(path) => path,
            Self::Candidates { new, legacy } => {
                crate::legacy::prefer_existing_with(new, legacy, |p: &Path| exists(p))
            }
        }
    }
}

pub fn database_resolution(context: &PathContext<'_>) -> Resolution {
    if let Some(value) = env_value(context.environment, "DB") {
        return Resolution::Override(expand_user(&value, context));
    }
    let platform = context.platform;
    Resolution::Candidates {
        new: join(&user_data_dir(APP_NAME, context), DB_FILENAME, platform),
        legacy: join(
            &user_data_dir(LEGACY_APP_NAME, context),
            LEGACY_DB_FILENAME,
            platform,
        ),
    }
}

pub fn config_resolution(context: &PathContext<'_>) -> Resolution {
    if let Some(value) = env_value(context.environment, "CONFIG") {
        return Resolution::Override(expand_user(&value, context));
    }
    let platform = context.platform;
    Resolution::Candidates {
        new: join(
            &user_config_dir(APP_NAME, context),
            CONFIG_FILENAME,
            platform,
        ),
        legacy: join(
            &user_config_dir(LEGACY_APP_NAME, context),
            CONFIG_FILENAME,
            platform,
        ),
    }
}

/// `database.default_database_path()`, for this process.
pub fn default_database_path(environment: &dyn Environment) -> PathBuf {
    let context = PathContext {
        environment,
        ..PathContext::current()
    };
    resolve_real(database_resolution(&context))
}

/// `ai_config.ai_config_path()`, for this process.
pub fn ai_config_path(environment: &dyn Environment) -> PathBuf {
    let context = PathContext {
        environment,
        ..PathContext::current()
    };
    resolve_real(config_resolution(&context))
}

fn resolve_real(resolution: Resolution) -> PathBuf {
    match resolution {
        Resolution::Override(path) => PathBuf::from(path),
        Resolution::Candidates { new, legacy } => {
            prefer_existing(PathBuf::from(new), PathBuf::from(legacy))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pathlib_normalisation() {
        assert_eq!(normalize("a//b/./c/", Platform::Linux), "a/b/c");
        assert_eq!(normalize("/x/../y", Platform::Linux), "/x/../y");
        assert_eq!(
            normalize("C:/Users//me/", Platform::Windows),
            "C:\\Users\\me"
        );
        assert_eq!(
            normalize("rel/dir/file.db", Platform::Windows),
            "rel\\dir\\file.db"
        );
        assert_eq!(normalize("", Platform::Linux), ".");
    }

    #[test]
    fn fully_qualified_windows_paths() {
        assert!(is_fully_qualified_windows("C:\\x"));
        assert!(is_fully_qualified_windows("\\\\server\\share"));
        assert!(!is_fully_qualified_windows("C:x"));
        assert!(!is_fully_qualified_windows("\\x"));
        assert!(!is_fully_qualified_windows(""));
    }
}
