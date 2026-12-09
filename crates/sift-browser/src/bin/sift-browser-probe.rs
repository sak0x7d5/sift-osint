//! Standalone probe for the Rust browser engine.
//!
//! ```text
//! sift-browser-probe [URL...] [--file URLS.txt] [--concurrency N] [--timeout SECS]
//!                    [--proxy URL] [--headed] [--dump-dir DIR]
//! sift-browser-probe --install --accept-cloakbrowser-license
//! ```
//!
//! One JSON line per URL on stdout:
//! `{url, final_url, status, html_len, html_sha256, elapsed_ms, error}`.
//! `html_len` counts characters, as Python's `len(str)` does, so the two
//! engines' numbers are comparable. After the run, the browser's process ids
//! are re-checked and any survivor is reported on stderr.

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use sha2::{Digest as _, Sha256};
use sift_browser::install::{self, DownloadProgress, InstallConfig, LicenseConsent, LicenseNotice};
use sift_browser::{BrowserEngine, EngineConfig};

struct Args {
    urls: Vec<String>,
    concurrency: usize,
    timeout: Duration,
    proxy: Option<String>,
    headed: bool,
    dump_dir: Option<PathBuf>,
    install: bool,
    accept_license: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        urls: Vec::new(),
        concurrency: 30,
        timeout: Duration::from_secs(30),
        proxy: None,
        headed: false,
        dump_dir: None,
        install: false,
        accept_license: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "--file" => {
                let path = value("--file")?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                args.urls.extend(
                    text.lines()
                        .map(str::trim)
                        .filter(|l| !l.is_empty())
                        .map(String::from),
                );
            }
            "--concurrency" => {
                args.concurrency = value("--concurrency")?
                    .parse()
                    .map_err(|e| format!("{e}"))?
            }
            "--timeout" => {
                let raw = value("--timeout")?;
                let secs: f64 = raw.parse().map_err(|e| format!("--timeout {raw}: {e}"))?;
                // `from_secs_f64` panics on negative, NaN or overflowing input.
                args.timeout = Duration::try_from_secs_f64(secs)
                    .ok()
                    .filter(|d| !d.is_zero())
                    .ok_or_else(|| {
                        format!("--timeout must be a positive number of seconds, got {raw}")
                    })?;
            }
            "--proxy" => args.proxy = Some(value("--proxy")?),
            "--dump-dir" => args.dump_dir = Some(PathBuf::from(value("--dump-dir")?)),
            "--headed" => args.headed = true,
            "--install" => args.install = true,
            "--accept-cloakbrowser-license" => args.accept_license = true,
            "-h" | "--help" => return Err(String::new()),
            flag if flag.starts_with("--") => return Err(format!("unknown flag {flag}")),
            url => args.urls.push(url.to_string()),
        }
    }
    if !args.install && args.urls.is_empty() {
        return Err("no URLs given".into());
    }
    if args.concurrency == 0 {
        return Err("--concurrency must be at least 1".into());
    }
    Ok(args)
}

/// Consent given on the command line, after the notice was printed.
struct FlagConsent(bool);

impl LicenseConsent for FlagConsent {
    fn consent(&self, notice: &LicenseNotice) -> bool {
        eprintln!(
            "CloakBrowser {} ({}) will be downloaded from {}\n{}\nLicense: {}",
            notice.version,
            notice.platform,
            notice.download_url,
            notice.summary,
            notice.license_url
        );
        if !self.0 {
            eprintln!("Not downloading: pass --accept-cloakbrowser-license to agree.");
        }
        self.0
    }
}

struct StderrProgress(std::sync::atomic::AtomicU64);

impl DownloadProgress for StderrProgress {
    fn progress(&self, downloaded: u64, total: Option<u64>) {
        let step = 50 * 1024 * 1024;
        let last = self.0.load(std::sync::atomic::Ordering::Relaxed);
        if downloaded / step > last / step {
            eprintln!(
                "downloaded {} / {:?} MB",
                downloaded >> 20,
                total.map(|t| t >> 20)
            );
        }
        self.0
            .store(downloaded, std::sync::atomic::Ordering::Relaxed);
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            if !e.is_empty() {
                eprintln!("error: {e}");
            }
            eprintln!(
                "usage: sift-browser-probe [URL...] [--file F] [--concurrency N] [--timeout S] \
                 [--proxy URL] [--headed] [--dump-dir DIR]\n       sift-browser-probe --install \
                 --accept-cloakbrowser-license"
            );
            return ExitCode::from(2);
        }
    };

    if args.install {
        let started = Instant::now();
        let result = async {
            let config = InstallConfig::from_env()?;
            install::ensure_installed(
                &config,
                &FlagConsent(args.accept_license),
                &StderrProgress(Default::default()),
            )
            .await
        }
        .await;
        return match result {
            Ok(path) => {
                println!(
                    "{}",
                    serde_json::json!({"installed": path, "elapsed_ms": started.elapsed().as_millis() as u64})
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("install failed: {e}");
                ExitCode::FAILURE
            }
        };
    }

    tokio::select! {
        code = run(args) => code,
        _ = tokio::signal::ctrl_c() => {
            // Returning drops the engine, whose Job Object / process group
            // kill takes the browser tree down with it.
            eprintln!("interrupted");
            ExitCode::from(130)
        }
    }
}

async fn run(args: Args) -> ExitCode {
    let config = EngineConfig {
        concurrency: args.concurrency,
        headless: !args.headed,
        proxy: args.proxy.clone(),
        ..EngineConfig::default()
    };
    let engine = match BrowserEngine::launch(config).await {
        Ok(e) => Arc::new(e),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(dir) = &args.dump_dir {
        let _ = std::fs::create_dir_all(dir);
    }

    let headers = HashMap::new();
    let mut tasks = futures::stream::iter(args.urls.iter().enumerate().map(|(i, url)| {
        let engine = engine.clone();
        let headers = &headers;
        let dump = args.dump_dir.clone();
        let timeout = args.timeout;
        async move {
            let started = Instant::now();
            let result = engine.fetch_with_page(url, headers, timeout).await;
            let elapsed_ms = started.elapsed().as_millis() as u64;
            let line = match result {
                Ok(Some(resp)) => {
                    if let Some(dir) = dump {
                        let _ = std::fs::write(dir.join(format!("{i:03}.html")), &resp.text);
                    }
                    serde_json::json!({
                        "url": url, "final_url": resp.final_url, "status": resp.status,
                        "html_len": resp.text.chars().count(),
                        "html_sha256": hex::encode(Sha256::digest(resp.text.as_bytes())),
                        "elapsed_ms": elapsed_ms, "error": null,
                    })
                }
                Ok(None) => serde_json::json!({
                    "url": url, "final_url": null, "status": null, "html_len": null,
                    "html_sha256": null, "elapsed_ms": elapsed_ms, "error": "no document response",
                }),
                Err(e) => serde_json::json!({
                    "url": url, "final_url": null, "status": null, "html_len": null,
                    "html_sha256": null, "elapsed_ms": elapsed_ms, "error": e.to_string(),
                }),
            };
            (i, line)
        }
    }))
    .buffer_unordered(args.urls.len().max(1));

    let mut lines = Vec::new();
    while let Some(item) = tasks.next().await {
        lines.push(item);
    }
    drop(tasks);
    lines.sort_by_key(|(i, _)| *i);
    for (_, line) in lines {
        println!("{line}");
    }

    let pids = engine.process_ids();
    let engine = Arc::try_unwrap(engine).ok().expect("all fetches finished");
    engine.close().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let survivors: Vec<u32> = pids
        .iter()
        .copied()
        .filter(|p| sift_browser::process::pid_alive(*p))
        .collect();
    eprintln!(
        "browser processes during run: {}; still alive after close: {}",
        pids.len(),
        survivors.len()
    );
    if survivors.is_empty() {
        ExitCode::SUCCESS
    } else {
        eprintln!("survivors: {survivors:?}");
        ExitCode::FAILURE
    }
}
