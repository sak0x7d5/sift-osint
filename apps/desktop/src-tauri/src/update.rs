//! "A new version is out": asks GitHub which release is newest and says
//! whether it is later than this build. It only tells: the download page
//! opens in the user's browser, and nothing is downloaded or installed here.
//!
//! The question goes out when the user presses the button, or at start-up
//! when they switched that on (`update.check_on_startup`, off by default),
//! and then at most every six hours, as in the terminal app. It goes the way
//! a scan does: through the proxy in Settings, else the system's, else direct.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;
use sift_app::{AppError, ErrorCode};
use sift_net::{Release, ReleaseError};
use sift_store::config::{ConfigError, SiftSettings, load_settings};
use sift_store::legacy::{Environment, env_value};
use sift_store::paths::ai_config_path;

/// How long an answer is good for when nobody asked by hand.
const CHECK_INTERVAL_SECONDS: i64 = 6 * 60 * 60;

/// How long GitHub gets to answer.
pub const TIMEOUT: Duration = Duration::from_secs(10);

/// `UpdateCheck` in src/lib/api/types.ts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpdateCheck {
    pub available: bool,
    pub current: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes_url: Option<String>,
}

/// A check that will be made: which proxy to ask through, and where to note
/// that it was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub proxy: Option<String>,
    stamp: PathBuf,
}

/// Whether to ask now. Ok(None): the start-up check is off, or an answer from
/// the last six hours stands. Settings that cannot be read are an error rather
/// than the defaults, because the defaults have no proxy and the user's may.
/// `system_proxy` is asked only when Settings name no proxy.
pub fn plan(
    environment: &dyn Environment,
    manual: bool,
    now: i64,
    system_proxy: impl FnOnce() -> Option<String>,
) -> Result<Option<Plan>, AppError> {
    let settings = match load_settings(None, environment) {
        Ok(settings) => settings,
        Err(ConfigError::NotFound) => SiftSettings::default(),
        Err(error) => return Err(error.into()),
    };
    let stamp = stamp_path(environment);
    if !manual && (!settings.update.check_on_startup || checked_recently(&stamp, now)) {
        return Ok(None);
    }
    let proxy = match settings.scan.proxy.as_deref() {
        Some(value) => sift_scan::proxy_check(value).map_err(crate::jobs::app_error)?,
        None => None,
    };
    Ok(Some(Plan {
        proxy: proxy.or_else(system_proxy),
        stamp,
    }))
}

/// What the window is told, once GitHub has answered. An answer, including
/// "nothing has been published", counts as a check; a failure does not, so
/// the next start asks again.
pub fn conclude(
    plan: &Plan,
    answer: Result<Option<Release>, ReleaseError>,
    now: i64,
) -> Result<UpdateCheck, AppError> {
    let release = answer.map_err(failure)?;
    record(&plan.stamp, now);
    Ok(match release {
        Some(release) if sift_net::is_newer(&release.version, env!("CARGO_PKG_VERSION")) => {
            UpdateCheck {
                available: true,
                latest: Some(release.version),
                notes_url: Some(release.page),
                ..nothing_new()
            }
        }
        _ => nothing_new(),
    })
}

pub fn nothing_new() -> UpdateCheck {
    UpdateCheck {
        available: false,
        current: env!("CARGO_PKG_VERSION").to_owned(),
        latest: None,
        notes_url: None,
    }
}

fn failure(error: ReleaseError) -> AppError {
    let message = match &error {
        // GitHub allows 60 such questions an hour from one address, which a
        // VPN or an office shares.
        ReleaseError::Status(403 | 429) => {
            "GitHub is not answering this address right now. Try again in an hour."
        }
        ReleaseError::Net(_) => "Could not reach GitHub to look for a new version.",
        _ => "GitHub's answer about new versions could not be read.",
    };
    AppError::new(ErrorCode::UpdateFailed, message).with_detail(error.to_string())
}

/// `SIFT_CACHE` (the terminal app's name for the same file), else beside the
/// settings file.
fn stamp_path(environment: &dyn Environment) -> PathBuf {
    env_value(environment, "CACHE").map_or_else(
        || ai_config_path(environment).with_file_name("update-check.json"),
        PathBuf::from,
    )
}

/// Missing, damaged and future stamps all mean "no": the cost of being wrong
/// is one request.
fn checked_recently(stamp: &Path, now: i64) -> bool {
    let last = std::fs::read(stamp)
        .ok()
        .and_then(|text| serde_json::from_slice::<serde_json::Value>(&text).ok())
        .and_then(|value| value.get("checked_at")?.as_f64());
    last.is_some_and(|last| (0..CHECK_INTERVAL_SECONDS).contains(&(now - last as i64)))
}

/// Not being able to write it costs one more request, so it is no error.
fn record(stamp: &Path, now: i64) {
    if let Some(folder) = stamp.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let _ = std::fs::write(stamp, serde_json::json!({ "checked_at": now }).to_string());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const NOW: i64 = 1_800_000_000;

    fn environment(dir: &tempfile::TempDir, config: Option<&str>) -> HashMap<String, String> {
        let path = dir.path().join("config.toml");
        if let Some(text) = config {
            std::fs::write(&path, text).expect("config written");
        }
        HashMap::from([(
            "SIFT_CONFIG".to_owned(),
            path.to_string_lossy().into_owned(),
        )])
    }

    fn release(version: &str) -> Release {
        Release {
            version: version.to_owned(),
            page: format!("https://github.com/x/y/releases/tag/v{version}"),
        }
    }

    /// `plan` on a machine with no system proxy.
    fn plan(
        environment: &dyn Environment,
        manual: bool,
        now: i64,
    ) -> Result<Option<Plan>, AppError> {
        super::plan(environment, manual, now, || None)
    }

    const ON: &str = "version = 1\n[update]\ncheck_on_startup = true\n";

    #[test]
    fn start_up_asks_only_when_switched_on() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(plan(&environment(&dir, None), false, NOW), Ok(None));
        assert!(plan(&environment(&dir, None), true, NOW).unwrap().is_some());
        let on = environment(&dir, Some(ON));
        assert!(plan(&on, false, NOW).unwrap().is_some());
    }

    #[test]
    fn start_up_asks_at_most_every_six_hours_and_the_button_always() {
        let dir = tempfile::tempdir().expect("tempdir");
        let on = environment(&dir, Some(ON));
        let first = plan(&on, false, NOW).unwrap().expect("asks");
        conclude(&first, Ok(None), NOW).expect("an answer");
        assert_eq!(plan(&on, false, NOW + 60), Ok(None));
        assert!(plan(&on, true, NOW + 60).unwrap().is_some());
        assert!(plan(&on, false, NOW + 6 * 60 * 60).unwrap().is_some());
        // A clock set back must not switch the check off.
        assert!(plan(&on, false, NOW - 60).unwrap().is_some());
    }

    #[test]
    fn a_failure_is_reported_and_asked_again_next_time() {
        let dir = tempfile::tempdir().expect("tempdir");
        let on = environment(&dir, Some(ON));
        let first = plan(&on, false, NOW).unwrap().expect("asks");
        let error = conclude(&first, Err(ReleaseError::Status(403)), NOW).expect_err("fails");
        assert_eq!(error.code, ErrorCode::UpdateFailed);
        assert!(plan(&on, false, NOW + 60).unwrap().is_some());
    }

    #[test]
    fn the_proxy_in_settings_is_used_or_nothing_is_asked() {
        let dir = tempfile::tempdir().expect("tempdir");
        let with = |proxy: &str| {
            environment(
                &dir,
                Some(&format!("version = 1\n[scan]\nproxy = \"{proxy}\"\n")),
            )
        };
        let good = plan(&with("socks5://127.0.0.1:9050"), true, NOW).unwrap();
        assert_eq!(
            good.expect("asks").proxy.as_deref(),
            Some("socks5://127.0.0.1:9050")
        );
        assert!(plan(&with("gopher://127.0.0.1:1"), true, NOW).is_err());
        assert!(plan(&environment(&dir, Some("not toml [")), true, NOW).is_err());
    }

    #[test]
    fn the_system_proxy_is_used_only_when_settings_name_none() {
        let dir = tempfile::tempdir().expect("tempdir");
        let system = || Some("http://proxy.corp:3128".to_owned());
        let asked = |config: Option<&str>| {
            super::plan(&environment(&dir, config), true, NOW, system)
                .unwrap()
                .expect("asks")
                .proxy
        };
        assert_eq!(asked(None).as_deref(), Some("http://proxy.corp:3128"));
        let own = "version = 1\n[scan]\nproxy = \"socks5://127.0.0.1:9050\"\n";
        assert_eq!(asked(Some(own)).as_deref(), Some("socks5://127.0.0.1:9050"));
    }

    #[test]
    fn only_a_later_release_is_news() {
        let dir = tempfile::tempdir().expect("tempdir");
        let asked = plan(&environment(&dir, None), true, NOW)
            .unwrap()
            .expect("asks");
        let same = conclude(&asked, Ok(Some(release(env!("CARGO_PKG_VERSION")))), NOW);
        assert_eq!(same.unwrap(), nothing_new());
        let later = conclude(&asked, Ok(Some(release("999.0.0"))), NOW).unwrap();
        assert!(later.available);
        assert_eq!(later.latest.as_deref(), Some("999.0.0"));
        assert!(later.notes_url.is_some());
    }
}
