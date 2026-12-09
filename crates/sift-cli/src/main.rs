//! The `sift` command line app.
//!
//! This is where the Rust port ends up: once every module is ported, this
//! binary replaces the `sift-osint` Python entry point (`sherlock.py:cli`) and
//! the install needs no Python at all. So far it reports its version, runs
//! a scan without AI (`sift scan`) and calibrates sites (`sift calibrate`,
//! the same flags and exit codes as `sift-osint calibrate`); everything else
//! says plainly that it is not ready, so nobody mistakes it for the full tool.

use std::process::ExitCode;

use sift_scan::calibrate::{
    CalibrationEvent, CalibrationOutcomeKind, CalibrationRequest, as_json, rule_health_lines,
    run_calibration,
};
use sift_scan::events::{EventBody, MessageLevel, RunOutcomeKind, SiteStatus};
use sift_scan::{
    CancelToken, Overrides, ScanEnvironment, ScanEvent, ScanMode, ScanRequest, TransportChoice,
    run_scan,
};

const SCAN_USAGE: &str = "usage: sift scan USERNAME [--fresh] [--site NAME]... \
[--transport auto|browser|http] [--timeout SECONDS] [--concurrency N] [--nsfw] [--json-events]";

#[derive(Debug, Clone, PartialEq)]
struct ScanArgs {
    request: ScanRequest,
    json_events: bool,
}

/// What a given argument list asks for, kept apart from printing so it can be
/// tested without capturing stdout.
#[derive(Debug, PartialEq)]
enum Command {
    Version,
    Scan(Box<ScanArgs>),
    Calibrate(CalibrateArgs),
    Usage(String),
    CalibrateUsage(String),
    NotYet,
}

const CALIBRATE_USAGE: &str = "usage: sift calibrate [--site NAME]... [--concurrency N] \
[--timeout SECONDS] [--nsfw] [--json] [-v]";

#[derive(Debug, Clone, PartialEq)]
struct CalibrateArgs {
    request: CalibrationRequest,
    json: bool,
    verbose: bool,
}

fn parse(args: &[String]) -> Command {
    match args {
        [only] if only == "--version" || only == "-V" => Command::Version,
        [first, rest @ ..] if first == "scan" => match parse_scan(rest) {
            Ok(scan) => Command::Scan(Box::new(scan)),
            Err(message) => Command::Usage(message),
        },
        [first, rest @ ..] if first == "calibrate" => match parse_calibrate(rest) {
            Ok(calibrate) => Command::Calibrate(calibrate),
            Err(message) => Command::CalibrateUsage(message),
        },
        _ => Command::NotYet,
    }
}

/// `sift-osint calibrate`'s flags. Left out means absent: config decides
/// concurrency and nsfw; the timeout defaults to 30 seconds.
fn parse_calibrate(args: &[String]) -> Result<CalibrateArgs, String> {
    let mut request = CalibrationRequest::default();
    let mut sites = Vec::new();
    let mut json = false;
    let mut verbose = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--site" => sites.push(value("--site")?),
            "--nsfw" => request.nsfw = Some(true),
            "--json" => json = true,
            "--verbose" | "-v" => verbose = true,
            // Accepted for parity; this printer has no colour.
            "--no-color" => {}
            "--timeout" => {
                let raw = value("--timeout")?;
                request.timeout = Some(
                    raw.parse()
                        .map_err(|_| format!("--timeout: invalid number '{raw}'"))?,
                );
            }
            "--concurrency" => {
                let raw = value("--concurrency")?;
                request.concurrency = Some(
                    raw.parse()
                        .map_err(|_| format!("--concurrency: invalid integer '{raw}'"))?,
                );
            }
            other => return Err(format!("unrecognized arguments: {other}")),
        }
    }
    request.sites = (!sites.is_empty()).then_some(sites);
    Ok(CalibrateArgs {
        request,
        json,
        verbose,
    })
}

/// One calibration event for a person, on stderr (stdout is kept for
/// `--json`).
fn print_calibration_event(event: &CalibrationEvent, verbose: bool) {
    match event {
        CalibrationEvent::Started { total, .. } => {
            eprintln!("Calibrating {total} sites over plain HTTP");
        }
        CalibrationEvent::BrowserStatus { state, error } => match error {
            Some(error) => eprintln!(
                "error: {}{}",
                error.message,
                error
                    .detail
                    .as_deref()
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default()
            ),
            None => eprintln!("Browser: {state:?}"),
        },
        CalibrationEvent::Site { row } if row.tier == "unverified" => {
            eprintln!(
                "[!] {}: unverified ({})",
                row.site_name,
                row.reason.as_deref().unwrap_or("undecided")
            );
            if verbose && let Some(detail) = &row.detail {
                eprintln!("    {detail}");
            }
        }
        CalibrationEvent::Site { row } => eprintln!(
            "[+] {}: {} (known user {})",
            row.site_name,
            row.tier,
            row.known_user.as_deref().unwrap_or_default()
        ),
        CalibrationEvent::Message {
            level,
            text,
            detail,
            ..
        } if *level != MessageLevel::Debug => {
            eprintln!("{text}");
            if let Some(detail) = detail.as_deref().filter(|d| !d.is_empty()) {
                eprintln!("  {detail}");
            }
        }
        CalibrationEvent::Finished {
            error: Some(error), ..
        } => {
            eprintln!(
                "sift calibrate: error: {}{}",
                error.message,
                error
                    .detail
                    .as_deref()
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default()
            );
        }
        _ => {}
    }
}

fn calibrate(args: &CalibrateArgs) -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("sift: error: cannot start the runtime: {error}");
            return ExitCode::from(1);
        }
    };
    let env = ScanEnvironment::from_process();
    let verbose = args.verbose;
    let code = runtime.block_on(async {
        let cancel = CancelToken::new();
        let on_signal = cancel.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                on_signal.cancel();
            }
        });
        let outcome = run_calibration(
            "cli",
            &args.request,
            &env,
            move |event| print_calibration_event(&event, verbose),
            cancel,
        )
        .await;
        if outcome.outcome != CalibrationOutcomeKind::Failed {
            if args.json {
                // Plain print: stdout carries only the JSON.
                println!("{}", as_json(&outcome.run));
            } else {
                for line in rule_health_lines(&outcome.run) {
                    eprintln!("{line}");
                }
            }
        }
        if outcome.exit_code == 0 && !outcome.cleanup_errors.is_empty() {
            1
        } else {
            outcome.exit_code
        }
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

/// Flags left out are absent, never defaults: config then decides.
fn parse_scan(args: &[String]) -> Result<ScanArgs, String> {
    let mut username: Option<String> = None;
    let mut mode = ScanMode::Resume;
    let mut sites: Vec<String> = Vec::new();
    let mut overrides = Overrides::default();
    let mut json_events = false;
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let mut value = |name: &str| {
            iter.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match arg.as_str() {
            "--fresh" => mode = ScanMode::Fresh,
            "--json-events" => json_events = true,
            "--nsfw" => overrides.nsfw = Some(true),
            "--site" => sites.push(value("--site")?),
            "--transport" => {
                let raw = value("--transport")?;
                overrides.transport = Some(
                    TransportChoice::parse(&raw)
                        .ok_or_else(|| format!("--transport: invalid choice '{raw}'"))?,
                );
            }
            "--timeout" => {
                let raw = value("--timeout")?;
                overrides.timeout = Some(
                    raw.parse()
                        .map_err(|_| format!("--timeout: invalid number '{raw}'"))?,
                );
            }
            "--concurrency" => {
                let raw = value("--concurrency")?;
                overrides.concurrency = Some(
                    raw.parse()
                        .map_err(|_| format!("--concurrency: invalid integer '{raw}'"))?,
                );
            }
            flag if flag.starts_with("--") => return Err(format!("unknown option {flag}")),
            name => {
                if username.replace(name.to_owned()).is_some() {
                    return Err("give exactly one username".to_owned());
                }
            }
        }
    }
    let username = username.ok_or_else(|| "a username is required".to_owned())?;
    Ok(ScanArgs {
        request: ScanRequest {
            username,
            mode,
            sites: (!sites.is_empty()).then_some(sites),
            overrides: Some(overrides),
            ..ScanRequest::default()
        },
        json_events,
    })
}

/// The human printer: hits as they land, problems on stderr, a summary.
fn print_event(event: &ScanEvent) {
    match &event.body {
        EventBody::RestoredResults { results, to_check } => {
            for result in results.iter().filter(|r| r.status == SiteStatus::Claimed) {
                println!(
                    "[+] {}: {} (stored)",
                    result.site_name,
                    result.url_user.as_deref().unwrap_or_default()
                );
            }
            if !results.is_empty() {
                eprintln!(
                    "{} stored results; {to_check} sites to check",
                    results.len()
                );
            }
        }
        EventBody::NothingToCheck { stored } => {
            eprintln!("All {stored} sites already checked. Use --fresh to check them again.");
        }
        EventBody::ScanStarted { total } => eprintln!("Checking {total} sites"),
        EventBody::FastMode { .. } => eprintln!(
            "Fast mode: no browser. A profile built in the browser can read as not found."
        ),
        EventBody::BrowserStatus { state } => eprintln!("Browser: {state:?}"),
        EventBody::BrowserUnavailable {
            error,
            fatal,
            fallback,
            ..
        } => eprintln!(
            "{}",
            browser_unavailable_line(error, *fatal, fallback.is_some())
        ),
        EventBody::SiteResult { result } if result.status == SiteStatus::Claimed => {
            println!(
                "[+] {}: {}",
                result.site_name,
                result.url_user.as_deref().unwrap_or_default()
            );
        }
        EventBody::Message {
            level, text, hint, ..
        } if *level != MessageLevel::Debug => {
            eprintln!("{text}");
            if let Some(hint) = hint {
                eprintln!("  {hint}");
            }
        }
        EventBody::TransportSummary(summary) => eprintln!(
            "auto: {} over http, {} in the browser, {} escalated",
            summary.routed_http, summary.routed_browser, summary.escalated
        ),
        EventBody::ScanFinished {
            counts,
            elapsed_ms,
            fast_fallback,
        } => {
            eprintln!(
                "Found {} | absent {} | inconclusive {} | blocked {} | rejected {} ({:.1}s)",
                counts.found,
                counts.absent,
                counts.inconclusive,
                counts.blocked,
                counts.rejected,
                *elapsed_ms as f64 / 1000.0
            );
            if *fast_fallback > 0 {
                eprintln!("{}", fast_fallback_line(*fast_fallback));
            }
        }
        EventBody::RunFinished {
            outcome,
            error,
            cleanup_errors,
            ..
        } => {
            if *outcome == RunOutcomeKind::Interrupted {
                eprintln!("Scan stopped. Partial results are saved.");
            }
            if let Some(error) = error {
                eprintln!(
                    "sift: error: {}{}",
                    error.message,
                    error
                        .detail
                        .as_deref()
                        .map(|d| format!(" ({d})"))
                        .unwrap_or_default()
                );
            }
            for cleanup in cleanup_errors.iter().flatten() {
                eprintln!("sift: cleanup failed: {cleanup}");
            }
        }
        _ => {}
    }
}

/// `browser_unavailable`, as one line. With a fallback the run goes on, and
/// the line says so in the same words the app's caution banner uses.
fn browser_unavailable_line(error: &sift_scan::EventError, fatal: bool, fell_back: bool) -> String {
    let detail = error
        .detail
        .as_deref()
        .map(|d| format!(" ({d})"))
        .unwrap_or_default();
    if fell_back {
        format!(
            "warning: {}{detail}. Continuing in fast mode. A browser re-scan will re-check these sites.",
            error.message
        )
    } else {
        format!(
            "{}: {}{detail}",
            if fatal { "error" } else { "warning" },
            error.message
        )
    }
}

fn fast_fallback_line(count: u64) -> String {
    let sites = if count == 1 { "site was" } else { "sites were" };
    format!("{count} {sites} checked in fast mode because the browser failed.")
}

fn scan(args: &ScanArgs) -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("sift: error: cannot start the runtime: {error}");
            return ExitCode::from(1);
        }
    };
    let env = ScanEnvironment::from_process();
    let json = args.json_events;
    let code = runtime.block_on(async {
        let cancel = CancelToken::new();
        let on_signal = cancel.clone();
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                on_signal.cancel();
            }
        });
        let outcome = run_scan(
            "cli",
            &args.request,
            &env,
            move |event| {
                if json {
                    match serde_json::to_string(&event) {
                        Ok(line) => println!("{line}"),
                        Err(error) => eprintln!("sift: cannot encode an event: {error}"),
                    }
                } else {
                    print_event(&event);
                }
            },
            cancel,
        )
        .await;
        // A cleanup failure after a clean run must not read as success
        // (TAURI_UI_PLAN 4.6).
        if outcome.exit_code == 0 && !outcome.cleanup_errors.is_empty() {
            1
        } else {
            outcome.exit_code
        }
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(5));
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args) {
        Command::Version => {
            println!("sift {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        Command::Scan(scan_args) => scan(&scan_args),
        Command::Calibrate(calibrate_args) => calibrate(&calibrate_args),
        Command::Usage(message) => {
            eprintln!("{SCAN_USAGE}");
            eprintln!("sift scan: error: {message}");
            ExitCode::from(2)
        }
        Command::CalibrateUsage(message) => {
            eprintln!("{CALIBRATE_USAGE}");
            eprintln!("sift calibrate: error: {message}");
            ExitCode::from(2)
        }
        Command::NotYet => {
            // Non-zero on purpose: a script that calls this expecting a scan
            // must see a failure, not an empty success.
            eprintln!(
                "sift: not yet implemented. The Rust port is in progress; \
                 `sift scan USERNAME` runs a scan without AI, and `sift-osint` \
                 does everything else."
            );
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn version_flags_report_version() {
        assert_eq!(parse(&args(&["--version"])), Command::Version);
        assert_eq!(parse(&args(&["-V"])), Command::Version);
    }

    #[test]
    fn anything_else_is_not_yet() {
        assert_eq!(parse(&args(&[])), Command::NotYet);
        assert_eq!(parse(&args(&["someuser"])), Command::NotYet);
        assert_eq!(parse(&args(&["--version", "extra"])), Command::NotYet);
    }

    #[test]
    fn scan_flags_become_a_request_with_absent_defaults() {
        let Command::Scan(parsed) = parse(&args(&[
            "scan",
            "bob",
            "--fresh",
            "--site",
            "GitHub",
            "--site",
            "Reddit",
            "--transport",
            "http",
            "--json-events",
        ])) else {
            panic!("not a scan");
        };
        assert!(parsed.json_events);
        let request = &parsed.request;
        assert_eq!(request.username, "bob");
        assert_eq!(request.mode, ScanMode::Fresh);
        assert_eq!(
            request.sites.as_deref(),
            Some(&["GitHub".to_owned(), "Reddit".to_owned()][..])
        );
        let overrides = request.overrides.as_ref().unwrap();
        assert_eq!(overrides.transport, Some(TransportChoice::Http));
        assert_eq!(overrides.timeout, None, "absent, so config can win");
        assert!(!request.analyse);
    }

    #[test]
    fn the_fallback_warning_says_the_scan_goes_on() {
        let error = sift_scan::EventError::new(
            "browser_not_installed",
            "The stealth browser could not be started",
        )
        .with_detail("CloakBrowser is not installed");
        assert_eq!(
            browser_unavailable_line(&error, false, true),
            "warning: The stealth browser could not be started (CloakBrowser is not installed). \
             Continuing in fast mode. A browser re-scan will re-check these sites."
        );
        assert!(browser_unavailable_line(&error, true, false).starts_with("error: "));
        assert_eq!(
            fast_fallback_line(1),
            "1 site was checked in fast mode because the browser failed."
        );
        assert_eq!(
            fast_fallback_line(12),
            "12 sites were checked in fast mode because the browser failed."
        );
    }

    #[test]
    fn calibrate_flags_leave_unasked_values_absent() {
        let Command::Calibrate(parsed) = parse(&args(&[
            "calibrate",
            "--site",
            "GitHub",
            "--timeout",
            "12.5",
            "--json",
        ])) else {
            panic!("not a calibrate");
        };
        assert!(parsed.json);
        assert_eq!(parsed.request.sites, Some(vec!["GitHub".to_owned()]));
        assert_eq!(parsed.request.timeout, Some(12.5));
        assert_eq!(parsed.request.concurrency, None, "config can win");
        assert_eq!(parsed.request.nsfw, None);
        let Command::Calibrate(plain) = parse(&args(&["calibrate"])) else {
            panic!("bare calibrate is all sites");
        };
        assert_eq!(plain.request, CalibrationRequest::default());
        assert!(matches!(
            parse(&args(&["calibrate", "someuser"])),
            Command::CalibrateUsage(_)
        ));
        assert!(matches!(
            parse(&args(&["calibrate", "--timeout"])),
            Command::CalibrateUsage(_)
        ));
    }

    #[test]
    fn bad_scan_arguments_are_usage_errors() {
        assert!(matches!(parse(&args(&["scan"])), Command::Usage(_)));
        assert!(matches!(
            parse(&args(&["scan", "a", "--transport", "carrier-pigeon"])),
            Command::Usage(_)
        ));
        assert!(matches!(
            parse(&args(&["scan", "a", "b"])),
            Command::Usage(_)
        ));
        assert!(matches!(
            parse(&args(&["scan", "a", "--bogus"])),
            Command::Usage(_)
        ));
    }
}
