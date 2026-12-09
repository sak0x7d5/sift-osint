//! The browser's command line.
//!
//! Two layers, reproduced separately so each can be checked against its source:
//!
//! 1. [`PLAYWRIGHT_DEFAULT_ARGS`] / [`PLAYWRIGHT_HEADLESS_ARGS`]: what Playwright
//!    itself adds when `cloakbrowser.launch_async` starts the browser, minus
//!    `--enable-automation` and `--enable-unsafe-swiftshader`, which CloakBrowser
//!    tells Playwright to drop because they leak automation. Captured from the
//!    real process on Windows (`rust-port-data/chromium-flags.json`, 2026-11-14,
//!    Playwright as pinned in the baseline venv).
//! 2. [`build_cloak_args`]: a port of `cloakbrowser.browser.build_args` -- the
//!    fingerprint seed and platform flags the patched binary reads.
//!
//! One deliberate difference: Playwright talks to the browser over
//! `--remote-debugging-pipe`; chromiumoxide only speaks WebSocket, so this
//! uses `--remote-debugging-port=0` (an OS-chosen localhost port).

use std::hash::{BuildHasher as _, Hasher as _};
use std::path::Path;

use crate::platform::OsFamily;

pub const PLAYWRIGHT_DEFAULT_ARGS: &[&str] = &[
    "--disable-field-trial-config",
    "--disable-background-networking",
    "--disable-background-timer-throttling",
    "--disable-backgrounding-occluded-windows",
    "--disable-back-forward-cache",
    "--disable-breakpad",
    "--disable-component-extensions-with-background-pages",
    "--disable-component-update",
    "--no-default-browser-check",
    "--disable-default-apps",
    "--disable-dev-shm-usage",
    "--disable-edgeupdater",
    "--disable-extensions",
    "--disable-features=AvoidUnnecessaryBeforeUnloadCheckSync,DestroyProfileOnBrowserClose,\
HttpsUpgrades,HttpsFirstBalancedModeAutoEnable,LensOverlay,MediaRouter,PaintHolding,\
ThirdPartyStoragePartitioning,AvoidCorsURLLoaderRestartOnRedirect,TcpPortRandomizationWin,\
OptimizationHints,NetworkTimeServiceQuerying,AimEnabled,PreconnectToSearch,msForceBrowserSignIn,\
msEdgeUpdateLaunchServicesPreferredVersion",
    "--enable-features=CDPScreenshotNewSurface,SkipListAccountsWithoutGaiaCookies",
    "--allow-pre-commit-input",
    "--disable-hang-monitor",
    "--disable-ipc-flooding-protection",
    "--disable-popup-blocking",
    "--disable-prompt-on-repost",
    "--disable-renderer-backgrounding",
    "--disable-updater-scheduler",
    "--force-color-profile=srgb",
    "--metrics-recording-only",
    "--no-first-run",
    "--password-store=basic",
    "--use-mock-keychain",
    "--no-service-autorun",
    "--disable-search-engine-choice-screen",
    "--unsafely-disable-devtools-self-xss-warnings",
    "--edge-skip-compat-layer-relaunch",
    "--disable-stack-profiler",
    "--disable-infobars",
    "--disable-sync",
    "--do-not-de-elevate",
];

/// Added by Playwright only when headless.
pub const PLAYWRIGHT_HEADLESS_ARGS: &[&str] = &[
    "--headless",
    "--hide-scrollbars",
    "--mute-audio",
    "--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4",
];

/// What CloakBrowser makes Playwright leave out. Never emitted.
pub const IGNORED_DEFAULT_ARGS: &[&str] = &["--enable-automation", "--enable-unsafe-swiftshader"];

/// A fingerprint seed in the wrapper's range, 10000..=99999, fresh per launch.
pub fn random_seed() -> u32 {
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default(),
    );
    h.write_u32(std::process::id());
    10_000 + (h.finish() % 90_000) as u32
}

/// `get_default_stealth_args`: macOS runs as itself; everything else presents
/// the Windows fingerprint profile.
pub fn default_stealth_args(seed: u32, os: OsFamily) -> Vec<String> {
    let platform = if os == OsFamily::MacOs {
        "macos"
    } else {
        "windows"
    };
    vec![
        "--no-sandbox".to_string(),
        format!("--fingerprint={seed}"),
        format!("--fingerprint-platform={platform}"),
    ]
}

/// Port of `build_args` (timezone, locale and extensions are not used by our
/// launch call and are left out). Deduplicates by flag key, everything before
/// `=`; a later value replaces an earlier one *in its original position*, as a
/// Python dict assignment does.
pub fn build_cloak_args(
    stealth_args: bool,
    seed: u32,
    os: OsFamily,
    headless: bool,
    extra_args: &[String],
) -> Vec<String> {
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut put = |arg: String| {
        let key = arg.split('=').next().unwrap_or_default().to_string();
        match seen.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = arg,
            None => seen.push((key, arg)),
        }
    };
    if stealth_args {
        default_stealth_args(seed, os)
            .into_iter()
            .for_each(&mut put);
    }
    // Headed on any OS, or Windows in any mode: let WebGL/WebGPU through the
    // GPU blocklist (Microsoft Basic Render Driver, Docker/Xvfb).
    if !headless || os == OsFamily::Windows {
        put("--ignore-gpu-blocklist".to_string());
    }
    extra_args.iter().cloned().for_each(&mut put);
    seen.into_iter().map(|(_, v)| v).collect()
}

/// The full command line, in the order Playwright assembles it: its defaults,
/// headless switches, its own `--no-sandbox`, then the wrapper's args, then the
/// profile and transport switches.
pub fn launch_args(
    headless: bool,
    seed: u32,
    os: OsFamily,
    user_data_dir: &Path,
    extra_args: &[String],
) -> Vec<String> {
    let mut args: Vec<String> = PLAYWRIGHT_DEFAULT_ARGS
        .iter()
        .map(|s| s.to_string())
        .collect();
    if headless {
        args.extend(PLAYWRIGHT_HEADLESS_ARGS.iter().map(|s| s.to_string()));
    }
    // Playwright's chromiumSandbox defaults to false, which adds this; the
    // wrapper's stealth args add it again. The duplicate is faithful.
    args.push("--no-sandbox".to_string());
    args.extend(build_cloak_args(true, seed, os, headless, extra_args));
    args.push(format!("--user-data-dir={}", user_data_dir.display()));
    args.push("--remote-debugging-port=0".to_string());
    args.push("--no-startup-window".to_string());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command line captured from Playwright on this machine, with the seed
    /// and profile path normalised.
    const CAPTURED_WINDOWS_HEADLESS: &str = "--disable-field-trial-config --disable-background-networking --disable-background-timer-throttling --disable-backgrounding-occluded-windows --disable-back-forward-cache --disable-breakpad --disable-component-extensions-with-background-pages --disable-component-update --no-default-browser-check --disable-default-apps --disable-dev-shm-usage --disable-edgeupdater --disable-extensions --disable-features=AvoidUnnecessaryBeforeUnloadCheckSync,DestroyProfileOnBrowserClose,HttpsUpgrades,HttpsFirstBalancedModeAutoEnable,LensOverlay,MediaRouter,PaintHolding,ThirdPartyStoragePartitioning,AvoidCorsURLLoaderRestartOnRedirect,TcpPortRandomizationWin,OptimizationHints,NetworkTimeServiceQuerying,AimEnabled,PreconnectToSearch,msForceBrowserSignIn,msEdgeUpdateLaunchServicesPreferredVersion --enable-features=CDPScreenshotNewSurface,SkipListAccountsWithoutGaiaCookies --allow-pre-commit-input --disable-hang-monitor --disable-ipc-flooding-protection --disable-popup-blocking --disable-prompt-on-repost --disable-renderer-backgrounding --disable-updater-scheduler --force-color-profile=srgb --metrics-recording-only --no-first-run --password-store=basic --use-mock-keychain --no-service-autorun --disable-search-engine-choice-screen --unsafely-disable-devtools-self-xss-warnings --edge-skip-compat-layer-relaunch --disable-stack-profiler --disable-infobars --disable-sync --do-not-de-elevate --headless --hide-scrollbars --mute-audio --blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4 --no-sandbox --no-sandbox --fingerprint=32484 --fingerprint-platform=windows --ignore-gpu-blocklist --user-data-dir=PROFILE --remote-debugging-pipe --no-startup-window";

    #[test]
    fn matches_the_captured_playwright_command_line_except_the_transport() {
        let ours = launch_args(true, 32484, OsFamily::Windows, Path::new("PROFILE"), &[]).join(" ");
        let expected = CAPTURED_WINDOWS_HEADLESS
            .replace("--remote-debugging-pipe", "--remote-debugging-port=0");
        assert_eq!(ours, expected);
    }

    #[test]
    fn never_emits_the_flags_cloakbrowser_strips() {
        for headless in [true, false] {
            let args = launch_args(headless, 1, OsFamily::Windows, Path::new("p"), &[]);
            for bad in IGNORED_DEFAULT_ARGS {
                assert!(!args.iter().any(|a| a == bad), "{bad} leaked");
            }
        }
    }

    #[test]
    fn headed_drops_only_the_headless_switches() {
        let args = launch_args(false, 1, OsFamily::Windows, Path::new("p"), &[]);
        for h in PLAYWRIGHT_HEADLESS_ARGS {
            assert!(!args.iter().any(|a| a == h));
        }
        assert!(args.iter().any(|a| a == "--ignore-gpu-blocklist"));
    }

    #[test]
    fn build_args_dedupes_by_key_keeping_position() {
        let extra = vec!["--fingerprint=42".to_string(), "--foo=bar".to_string()];
        let args = build_cloak_args(true, 11111, OsFamily::Linux, true, &extra);
        assert_eq!(
            args,
            [
                "--no-sandbox",
                "--fingerprint=42",
                "--fingerprint-platform=windows",
                "--foo=bar"
            ]
        );
    }

    #[test]
    fn gpu_blocklist_bypass_follows_the_wrapper_rule() {
        let linux_headless = build_cloak_args(true, 1, OsFamily::Linux, true, &[]);
        assert!(!linux_headless.contains(&"--ignore-gpu-blocklist".to_string()));
        let linux_headed = build_cloak_args(true, 1, OsFamily::Linux, false, &[]);
        assert!(linux_headed.contains(&"--ignore-gpu-blocklist".to_string()));
        let mac = build_cloak_args(true, 1, OsFamily::MacOs, true, &[]);
        assert!(mac.contains(&"--fingerprint-platform=macos".to_string()));
    }

    #[test]
    fn seeds_stay_in_the_wrapper_range() {
        for _ in 0..1000 {
            let s = random_seed();
            assert!((10_000..=99_999).contains(&s));
        }
    }
}
