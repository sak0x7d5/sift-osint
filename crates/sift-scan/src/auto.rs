//! The `auto` transport's routing (`auto_transport.py`, and the calibration
//! helpers it reads from `calibration.py`): a site goes to plain HTTP only
//! while a fresh calibration, made against the rule in hand and with this HTTP
//! client, says HTTP answers it. Every other site goes to the browser.
//!
//! The escalation and canary logic lives in the orchestrator's site task
//! (`run.rs`), because it needs both engines.

use std::collections::HashMap;
use std::time::Duration;

use rusqlite::types::Value;
use sha2::{Digest, Sha256};
use sift_core::wmn::SiteRecord;
use sift_store::db::Row;
use sift_store::pyjson::{DumpOptions, dumps};

use crate::events::TransportSummary;

/// `CALIBRATION_TTL`: 14 days.
pub const CALIBRATION_TTL_SECONDS: i64 = 14 * 24 * 60 * 60;

/// `http_engine.RUST_HTTP_CLIENT_TAG`: this build's HTTP client is always the
/// Rust one, so its calibrations are tagged with it (and httpx's are stale).
pub const HTTP_CLIENT_TAG: &str = "sift-net/reqwest-rustls";

/// `auto_transport.AUTO_HTTP_TIMEOUT_S`: how long an HTTP-routed site gets
/// over plain HTTP (the real probe and the canary alike) before it escalates.
///
/// Without it the HTTP leg inherited the scan's clock and its retry: a stall
/// waited out the 25s first attempt, then the full timeout, before the browser
/// was even asked -- about 55s at a 30s setting, 85s at 60s -- and that one site
/// set the wall clock of the scan. The browser is the fallback here, so the
/// retry bought nothing. Python measured 975 stored HTTP answers: p99 ~4s, three
/// over 10s; those escalate and the browser answers them.
///
/// Must stay at or under [`crate::probe::FIRST_ATTEMPT_TIMEOUT`]: at or under
/// it, `fetch_with_retry` makes a single attempt, which is what removes the
/// retry.
pub const AUTO_HTTP_TIMEOUT: Duration = Duration::from_secs(10);

pub const TIER_HTTP: &str = "http";
pub const TIER_BROWSER: &str = "browser";

/// `FINGERPRINT_KEYS`, in Python's order (the dump sorts them anyway).
pub const FINGERPRINT_KEYS: [&str; 11] = [
    "url",
    "urlProbe",
    "urlProfile",
    "request_method",
    "request_payload",
    "headers",
    "strip_bad_char",
    "regexCheck",
    "detection",
    "known",
    "username_claimed",
];

/// One stored calibration, the fields routing reads.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CalibrationRow {
    pub tier: Option<String>,
    pub calibrated_at: Option<String>,
    pub manifest_fingerprint: Option<String>,
    pub known_user: Option<String>,
}

fn text_of(row: &Row, column: &str) -> Option<String> {
    match row.get(column) {
        Some(Value::Text(text)) => Some(text.clone()),
        Some(Value::Integer(n)) => Some(n.to_string()),
        Some(Value::Real(n)) => Some(n.to_string()),
        _ => None,
    }
}

/// `db.get_calibrations()` keyed by site name.
pub fn calibrations_from_rows(rows: &[Row]) -> HashMap<String, CalibrationRow> {
    rows.iter()
        .filter_map(|row| {
            let site = text_of(row, "site_name")?;
            Some((
                site,
                CalibrationRow {
                    tier: text_of(row, "tier"),
                    calibrated_at: text_of(row, "calibrated_at"),
                    manifest_fingerprint: text_of(row, "manifest_fingerprint"),
                    known_user: text_of(row, "known_user"),
                },
            ))
        })
        .collect()
}

/// `calibration.manifest_fingerprint` with this build's client tag.
pub fn manifest_fingerprint(record: &SiteRecord) -> String {
    let full = serde_json::to_value(record).unwrap_or(serde_json::Value::Null);
    let mut relevant = serde_json::Map::new();
    for key in FINGERPRINT_KEYS {
        relevant.insert(
            key.to_owned(),
            full.get(key).cloned().unwrap_or(serde_json::Value::Null),
        );
    }
    relevant.insert(
        "http_client".to_owned(),
        serde_json::Value::String(HTTP_CLIENT_TAG.to_owned()),
    );
    let canonical = dumps(
        &serde_json::Value::Object(relevant),
        DumpOptions {
            indent: None,
            sort_keys: true,
            ensure_ascii: true,
            separators: Some((",", ":")),
        },
    );
    hex::encode(Sha256::digest(canonical.as_bytes()))
}

/// `datetime.fromisoformat(...)` for the forms calibration writes, as Unix
/// seconds; a naive time is UTC. None for anything else (= stale).
pub fn parse_iso_seconds(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let num = |range: std::ops::Range<usize>| -> Option<i64> {
        let part = text.get(range)?;
        if part.bytes().all(|b| b.is_ascii_digit()) {
            part.parse().ok()
        } else {
            None
        }
    };
    let (year, month, day) = (num(0..4)?, num(5..7)?, num(8..10)?);
    if bytes[4] != b'-' || bytes[7] != b'-' || !matches!(bytes[10], b'T' | b' ') {
        return None;
    }
    let (hour, minute, second) = (num(11..13)?, num(14..16)?, num(17..19)?);
    if bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let mut rest = &text[19..];
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        rest = &fraction[digits..];
    }
    let offset = match rest {
        "" | "Z" => 0,
        _ => {
            let sign = match rest.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return None,
            };
            let zone = &rest[1..];
            if zone.len() != 5 || zone.as_bytes()[2] != b':' {
                return None;
            }
            let h: i64 = zone[0..2].parse().ok()?;
            let m: i64 = zone[3..5].parse().ok()?;
            sign * (h * 3600 + m * 60)
        }
    };
    Some(days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// `is_calibration_fresh`.
pub fn is_calibration_fresh(row: Option<&CalibrationRow>, record: &SiteRecord, now: i64) -> bool {
    let Some(row) = row else {
        return false;
    };
    if row.manifest_fingerprint.as_deref() != Some(manifest_fingerprint(record).as_str()) {
        return false;
    }
    let Some(calibrated) = row.calibrated_at.as_deref().and_then(parse_iso_seconds) else {
        return false;
    };
    (0..=CALIBRATION_TTL_SECONDS).contains(&(now - calibrated))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteReason {
    CalibratedHttp,
    CalibratedBrowser,
    Unverified,
    Uncalibrated,
    Stale,
}

/// `route_for`.
pub fn route_for(row: Option<&CalibrationRow>, record: &SiteRecord, now: i64) -> RouteReason {
    let Some(present) = row else {
        return RouteReason::Uncalibrated;
    };
    if !is_calibration_fresh(row, record, now) {
        return RouteReason::Stale;
    }
    match present.tier.as_deref() {
        Some(TIER_HTTP) => RouteReason::CalibratedHttp,
        Some(TIER_BROWSER) => RouteReason::CalibratedBrowser,
        _ => RouteReason::Unverified,
    }
}

/// `AutoScanStats.count`.
pub fn count_route(stats: &mut TransportSummary, reason: RouteReason) {
    if reason == RouteReason::CalibratedHttp {
        stats.routed_http += 1;
        return;
    }
    stats.routed_browser += 1;
    match reason {
        RouteReason::CalibratedBrowser => stats.calibrated_browser += 1,
        RouteReason::Unverified => stats.unverified += 1,
        RouteReason::Uncalibrated => stats.uncalibrated += 1,
        RouteReason::Stale => stats.stale += 1,
        RouteReason::CalibratedHttp => {}
    }
}

/// Why an HTTP-routed site was re-asked in the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Escalation {
    Unusable,
    CanaryInconclusive,
    CanaryAbsent,
}

/// The current Unix time in seconds.
pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_forms_calibration_writes_parse() {
        assert_eq!(parse_iso_seconds("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(parse_iso_seconds("1970-01-02 00:00:00"), Some(86_400));
        assert_eq!(parse_iso_seconds("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(
            parse_iso_seconds("2026-11-15T10:00:00.123456+00:00"),
            parse_iso_seconds("2026-11-15T10:00:00Z")
        );
        assert_eq!(parse_iso_seconds("not a date"), None);
        assert_eq!(parse_iso_seconds("2026-13-01T00:00:00"), None);
    }
}
