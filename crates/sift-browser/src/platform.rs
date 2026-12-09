//! Platform naming and the pinned browser version.
//!
//! Mirrors `cloakbrowser/config.py` from the wrapper the Python package runs
//! (0.3.32; unchanged through 0.6.5, the last wrapper that downloads the
//! keyless build). The tags and versions are part of the on-disk layout under
//! `~/.cloakbrowser`, so they must stay byte-identical to the Python side or the
//! two stop sharing one install.

use std::fmt;

/// A platform CloakBrowser publishes a build for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PlatformTag {
    LinuxX64,
    LinuxArm64,
    DarwinArm64,
    DarwinX64,
    WindowsX64,
}

/// Every tag, in the order `config.py` lists them.
pub const ALL_PLATFORMS: [PlatformTag; 5] = [
    PlatformTag::LinuxX64,
    PlatformTag::LinuxArm64,
    PlatformTag::DarwinArm64,
    PlatformTag::DarwinX64,
    PlatformTag::WindowsX64,
];

/// The OS family a tag belongs to; decides the executable's path and the
/// archive format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsFamily {
    Linux,
    MacOs,
    Windows,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsupportedPlatform {
    pub os: String,
    pub arch: String,
}

impl fmt::Display for UnsupportedPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let supported: Vec<&str> = ALL_PLATFORMS.iter().map(|p| p.as_str()).collect();
        write!(
            f,
            "Unsupported platform: {} {}. Supported: {}. Set CLOAKBROWSER_BINARY_PATH \
             to use a local Chromium build instead.",
            self.os,
            self.arch,
            supported.join(", ")
        )
    }
}

impl std::error::Error for UnsupportedPlatform {}

impl PlatformTag {
    /// Map Rust's `std::env::consts::{OS, ARCH}` to a tag. Python's table keys on
    /// `platform.system()/machine()` (`Darwin`/`arm64`, `Windows`/`AMD64`); these
    /// are the same machines under Rust's names.
    pub fn from_os_arch(os: &str, arch: &str) -> Option<Self> {
        match (os, arch) {
            ("linux", "x86_64") => Some(Self::LinuxX64),
            ("linux", "aarch64") => Some(Self::LinuxArm64),
            ("macos", "aarch64") => Some(Self::DarwinArm64),
            ("macos", "x86_64") => Some(Self::DarwinX64),
            ("windows", "x86_64") => Some(Self::WindowsX64),
            _ => None,
        }
    }

    pub fn current() -> Result<Self, UnsupportedPlatform> {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        Self::from_os_arch(os, arch).ok_or_else(|| UnsupportedPlatform {
            os: os.to_string(),
            arch: arch.to_string(),
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::LinuxX64 => "linux-x64",
            Self::LinuxArm64 => "linux-arm64",
            Self::DarwinArm64 => "darwin-arm64",
            Self::DarwinX64 => "darwin-x64",
            Self::WindowsX64 => "windows-x64",
        }
    }

    pub fn os(self) -> OsFamily {
        match self {
            Self::LinuxX64 | Self::LinuxArm64 => OsFamily::Linux,
            Self::DarwinArm64 | Self::DarwinX64 => OsFamily::MacOs,
            Self::WindowsX64 => OsFamily::Windows,
        }
    }

    /// The build this crate pins for the platform: `PLATFORM_CHROMIUM_VERSIONS`.
    ///
    /// These are the keyless (free) builds. Wrapper 0.7.0 (2026-11-01) stopped
    /// downloading them and now requires a license key for every launch; the
    /// files themselves are still published under the same URLs.
    pub fn pinned_version(self) -> &'static str {
        match self {
            Self::LinuxX64 => "146.0.7680.177.5",
            Self::LinuxArm64 => "146.0.7680.177.3",
            Self::DarwinArm64 | Self::DarwinX64 => "145.0.7632.109.2",
            Self::WindowsX64 => "146.0.7680.177.5",
        }
    }

    pub fn archive_ext(self) -> &'static str {
        match self.os() {
            OsFamily::Windows => ".zip",
            _ => ".tar.gz",
        }
    }

    /// `cloakbrowser-<tag><ext>`, the asset name inside a release and the key
    /// of its line in `SHA256SUMS`.
    pub fn archive_name(self) -> String {
        format!("cloakbrowser-{}{}", self.as_str(), self.archive_ext())
    }
}

impl fmt::Display for PlatformTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Parse `145.0.7718.0` into its numeric parts, as `_version_tuple` does.
pub fn version_tuple(v: &str) -> Option<Vec<u64>> {
    v.split('.').map(|p| p.parse::<u64>().ok()).collect()
}

/// True if `a` is strictly newer than `b`. An unparsable version is never newer,
/// where Python would raise and its caller would swallow the ValueError.
pub fn version_newer(a: &str, b: &str) -> bool {
    match (version_tuple(a), version_tuple(b)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_every_supported_os_arch_pair() {
        assert_eq!(
            PlatformTag::from_os_arch("windows", "x86_64"),
            Some(PlatformTag::WindowsX64)
        );
        assert_eq!(
            PlatformTag::from_os_arch("linux", "x86_64"),
            Some(PlatformTag::LinuxX64)
        );
        assert_eq!(
            PlatformTag::from_os_arch("linux", "aarch64"),
            Some(PlatformTag::LinuxArm64)
        );
        assert_eq!(
            PlatformTag::from_os_arch("macos", "aarch64"),
            Some(PlatformTag::DarwinArm64)
        );
        assert_eq!(
            PlatformTag::from_os_arch("macos", "x86_64"),
            Some(PlatformTag::DarwinX64)
        );
        assert_eq!(PlatformTag::from_os_arch("windows", "aarch64"), None);
        assert_eq!(PlatformTag::from_os_arch("freebsd", "x86_64"), None);
    }

    #[test]
    fn tags_and_archive_names_match_the_python_wrapper() {
        let names: Vec<String> = ALL_PLATFORMS.iter().map(|p| p.archive_name()).collect();
        assert_eq!(
            names,
            [
                "cloakbrowser-linux-x64.tar.gz",
                "cloakbrowser-linux-arm64.tar.gz",
                "cloakbrowser-darwin-arm64.tar.gz",
                "cloakbrowser-darwin-x64.tar.gz",
                "cloakbrowser-windows-x64.zip",
            ]
        );
    }

    #[test]
    fn pins_the_versions_the_python_wrapper_pins() {
        assert_eq!(PlatformTag::WindowsX64.pinned_version(), "146.0.7680.177.5");
        assert_eq!(PlatformTag::LinuxX64.pinned_version(), "146.0.7680.177.5");
        assert_eq!(PlatformTag::LinuxArm64.pinned_version(), "146.0.7680.177.3");
        assert_eq!(
            PlatformTag::DarwinArm64.pinned_version(),
            "145.0.7632.109.2"
        );
    }

    #[test]
    fn compares_versions_numerically_not_lexically() {
        assert!(version_newer("146.0.7680.177.10", "146.0.7680.177.5"));
        assert!(!version_newer("146.0.7680.177.5", "146.0.7680.177.5"));
        assert!(!version_newer("145.9", "146.0"));
        assert!(!version_newer("garbage", "1.0"));
    }

    #[test]
    fn current_platform_is_known_on_ci_runners() {
        // Windows x64, Linux x64 and macOS arm64 are the CI matrix.
        assert!(PlatformTag::current().is_ok());
    }
}
