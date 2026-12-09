//! The site list from the bundled manifest, and the stored calibrations.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::types::Value;
use serde::Serialize;
use sift_core::sites::SitesInformation;
use sift_store::db::{Row, SiftDb};
use sift_store::pyfmt::optional_str;

use crate::error::{AppError, ErrorCode};

/// One site the scan can check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SiteInfo {
    pub name: String,
    /// WMN's category; None when the manifest gives none.
    pub category: Option<String>,
    pub url_main: Option<String>,
    pub nsfw: bool,
}

fn load_sites() -> Result<Vec<SiteInfo>, String> {
    let sites = SitesInformation::bundled().map_err(|error| error.to_string())?;
    let mut list: Vec<SiteInfo> = sites
        .iter()
        .map(|site| SiteInfo {
            name: site.name.clone(),
            category: site
                .information
                .get("category")
                .and_then(serde_json::Value::as_str)
                .filter(|category| !category.is_empty())
                .map(str::to_owned),
            url_main: Some(site.url_home.clone()).filter(|url| !url.is_empty()),
            nsfw: site.is_nsfw,
        })
        .collect();
    // By category (none last), then by name, case-insensitively.
    list.sort_by_cached_key(|site| {
        (
            site.category.is_none(),
            site.category.clone(),
            site.name.to_lowercase(),
            site.name.clone(),
        )
    });
    Ok(list)
}

/// Every site in the bundled manifest, by category then name. The manifest
/// is compiled in, so it is parsed once per process.
pub fn list_sites() -> Result<Vec<SiteInfo>, AppError> {
    static LOADED: OnceLock<Result<Vec<SiteInfo>, String>> = OnceLock::new();
    LOADED.get_or_init(load_sites).clone().map_err(|detail| {
        AppError::new(
            ErrorCode::ManifestUnavailable,
            "The site list could not be loaded.",
        )
        .with_detail(detail)
    })
}

/// A calibration older than this is stale (`calibration.CALIBRATION_TTL`).
pub const CALIBRATION_TTL_SECONDS: i64 = 14 * 24 * 60 * 60;

const TIERS: &[&str] = &["http", "browser", "unverified"];

/// One stored calibration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CalibrationRow {
    pub site_name: String,
    /// "http", "browser" or "unverified".
    pub tier: String,
    pub reason: Option<String>,
    pub detail: Option<String>,
    pub known_user: Option<String>,
    pub calibrated_at: Option<String>,
    /// Older than 14 days, in the future, or with a date that cannot be read;
    /// or, when the caller passes the current rule fingerprints, made against
    /// a different rule or HTTP client, or for a site the manifest no longer
    /// has (`is_calibration_fresh`).
    pub stale: bool,
}

/// Seconds since the Unix epoch, now.
pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

fn column(row: &Row, name: &str) -> Value {
    row.get(name).cloned().unwrap_or(Value::Null)
}

fn calibration_row(
    row: &Row,
    now: i64,
    current: Option<&HashMap<String, String>>,
) -> Option<CalibrationRow> {
    let Value::Text(site_name) = column(row, "site_name") else {
        return None;
    };
    let Value::Text(tier) = column(row, "tier") else {
        return None;
    };
    if !TIERS.contains(&tier.as_str()) {
        return None;
    }
    let calibrated_at = optional_str(&column(row, "calibrated_at"));
    let stale = match calibrated_at.as_deref().and_then(parse_iso_seconds) {
        Some(at) => {
            let age = now - at;
            !(0..=CALIBRATION_TTL_SECONDS).contains(&age)
        }
        None => true,
    };
    let rule_changed = current.is_some_and(|fingerprints| {
        let stored = optional_str(&column(row, "manifest_fingerprint"));
        fingerprints.get(&site_name) != stored.as_ref()
    });
    let stale = stale || rule_changed;
    Some(CalibrationRow {
        site_name,
        tier,
        reason: optional_str(&column(row, "reason")),
        detail: optional_str(&column(row, "detail")),
        known_user: optional_str(&column(row, "known_user")),
        calibrated_at,
        stale,
    })
}

/// Every stored calibration, by site name (case-insensitive), judged against
/// `now` (Unix seconds) and, when given, against `current`: every manifest
/// site's rule fingerprint as the engine computes it now
/// (`sift_scan::auto::manifest_fingerprint`, which `sift-app` does not
/// depend on). A database no calibration ever ran on has no table: that is
/// an empty list. A row with no name or an unknown tier is skipped.
pub fn get_calibrations(
    db: &SiftDb,
    now: i64,
    current: Option<&HashMap<String, String>>,
) -> Result<Vec<CalibrationRow>, AppError> {
    if !db.has_table("site_calibration")? {
        return Ok(Vec::new());
    }
    let mut rows: Vec<CalibrationRow> = db
        .get_calibrations()?
        .iter()
        .filter_map(|row| calibration_row(row, now, current))
        .collect();
    rows.sort_by_cached_key(|row| (row.site_name.to_lowercase(), row.site_name.clone()));
    Ok(rows)
}

/// `datetime.fromisoformat` for the forms a stored timestamp takes, as Unix
/// seconds: `YYYY-MM-DD`, then optionally `T` or a space and
/// `HH:MM[:SS[.fraction]]`, then optionally `Z` or `+HH:MM` / `-HH:MM`. No
/// offset means UTC, as `is_calibration_fresh` assumes.
pub fn parse_iso_seconds(text: &str) -> Option<i64> {
    fn digits(text: &str, len: usize) -> Option<i64> {
        (text.len() == len && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    }
    let date = text.get(..10)?;
    let rest = text.get(10..)?;
    let (year, month, day) = (
        digits(date.get(..4)?, 4)?,
        digits(date.get(5..7)?, 2)?,
        digits(date.get(8..10)?, 2)?,
    );
    if &date[4..5] != "-" || &date[7..8] != "-" || !(1..=12).contains(&month) {
        return None;
    }
    if day < 1 || day > days_in_month(year, month) {
        return None;
    }
    let mut seconds = days_from_civil(year, month, day) * 86_400;
    if rest.is_empty() {
        return Some(seconds);
    }
    let separator = rest.as_bytes()[0];
    if separator != b'T' && separator != b' ' {
        return None;
    }
    let rest = &rest[1..];
    // Split off the offset.
    let (clock, offset) = match rest.find(['Z', 'z', '+', '-']) {
        Some(at) => (&rest[..at], Some(&rest[at..])),
        None => (rest, None),
    };
    let (clock, fraction) = match clock.split_once('.') {
        Some((clock, fraction)) => (clock, Some(fraction)),
        None => (clock, None),
    };
    if fraction.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let parts: Vec<&str> = clock.split(':').collect();
    let (hour, minute, second) = match parts.as_slice() {
        [h, m] => (digits(h, 2)?, digits(m, 2)?, 0),
        [h, m, s] => (digits(h, 2)?, digits(m, 2)?, digits(s, 2)?),
        _ => return None,
    };
    if hour > 23 || minute > 59 || second > 59 || (fraction.is_some() && parts.len() != 3) {
        return None;
    }
    seconds += hour * 3600 + minute * 60 + second;
    match offset {
        None => {}
        Some("Z" | "z") => {}
        Some(offset) => {
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let body = &offset[1..];
            let (oh, om) = match body.split_once(':') {
                Some((h, m)) => (digits(h, 2)?, digits(m, 2)?),
                // `get`, not slicing: a non-ASCII offset of four bytes may have
                // no char boundary at 2, and a stored value must never panic.
                None if body.len() == 4 => (digits(body.get(..2)?, 2)?, digits(body.get(2..)?, 2)?),
                None => (digits(body, 2)?, 0),
            };
            if oh > 23 || om > 59 {
                return None;
            }
            seconds -= sign * (oh * 3600 + om * 60);
        }
    }
    Some(seconds)
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Days since 1970-01-01 (Howard Hinnant's `days_from_civil`).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_timestamps_parse_as_python_reads_them() {
        assert_eq!(parse_iso_seconds("1970-01-01"), Some(0));
        assert_eq!(parse_iso_seconds("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(parse_iso_seconds("1970-01-02 00:00:00"), Some(86_400));
        assert_eq!(
            parse_iso_seconds("2026-03-01T10:00:00+00:00"),
            Some(1_772_359_200)
        );
        assert_eq!(
            parse_iso_seconds("2026-03-01T12:00:00+02:00"),
            Some(1_772_359_200)
        );
        assert_eq!(
            parse_iso_seconds("2026-03-01T10:00:00.123456Z"),
            Some(1_772_359_200)
        );
        assert_eq!(parse_iso_seconds("2024-02-29T00:00"), Some(1_709_164_800));
        for bad in [
            "",
            "yesterday",
            "2026-13-01",
            "2026-02-30",
            "2026-03-01X10:00",
            "2026-03-01T25:00",
            "2026-03-01T10:00:00.",
            "2026-03-01T10:00:00+0x:00",
        ] {
            assert_eq!(parse_iso_seconds(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_non_ascii_offset_is_unreadable_not_a_panic() {
        // Four bytes after the sign with no char boundary at byte 2: slicing
        // `&body[..2]` used to panic on these. Unreadable means the row is
        // judged stale by `calibration_row`, never a crash.
        for bad in [
            "2026-03-01T10:00:00-\u{20ac}0",
            "2026-03-01T10:00:00+0\u{20ac}",
            "2026-03-01T10:00:00+\u{1f600}",
            "2026-03-01T10:00:00+\u{e9}\u{e9}",
            "2026-03-01T10:00:00+\u{e9}:00",
            "2026-03-01T10:00:00+\u{e9}",
        ] {
            assert_eq!(parse_iso_seconds(bad), None, "{bad}");
        }
    }
}
