//! The probe's argument handling. Bad input is a usage error (exit 2), never
//! a panic, and never starts the browser. Needs no browser, so it runs in CI.

use std::process::Command;

fn probe(args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_sift-browser-probe"))
        .args(args)
        .output()
        .expect("the probe runs");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn bad_timeouts_are_usage_errors_not_panics() {
    for bad in ["-1", "NaN", "inf", "0", "1e400", "abc"] {
        let (code, stderr) = probe(&["--timeout", bad, "http://127.0.0.1:9/"]);
        assert_eq!(code, 2, "--timeout {bad}: {stderr}");
        assert!(stderr.contains("usage:"), "--timeout {bad}: {stderr}");
        assert!(!stderr.contains("panicked"), "--timeout {bad}: {stderr}");
    }
}

#[test]
fn no_urls_is_a_usage_error_without_launching_the_browser() {
    let (code, stderr) = probe(&[]);
    assert_eq!(code, 2, "{stderr}");
    assert!(stderr.contains("no URLs given"), "{stderr}");
    let (code, _) = probe(&["--concurrency", "0", "http://127.0.0.1:9/"]);
    assert_eq!(code, 2);
}
