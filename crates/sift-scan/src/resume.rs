//! The resume filter and the restored results (`is_resumable`,
//! `is_resumable_auto`, `restore_saved_results` in `sherlock.py`).

use std::str::FromStr;

use indexmap::IndexMap;
use rusqlite::types::Value;
use sift_core::result::QueryStatus;
use sift_core::wmn::SiteRecord;
use sift_store::db::SiftDb;

use crate::events::{Confidence, PageWords, SiteResult, SiteStatus};
use crate::fetch::TIMEOUT_LABEL;

/// One stored row: `db.get_saved_results` plus the row id, which the event
/// stream carries as `site_id`.
#[derive(Debug, Clone, PartialEq)]
pub struct SavedRow {
    pub id: Option<i64>,
    pub site_name: String,
    pub site_url: Value,
    pub status: Value,
    pub status_code: Value,
    pub query_time_ms: Value,
    pub error_context: Value,
    pub confidence: Value,
    pub transport: Value,
    pub scanned_at: Value,
}

fn text(value: &Value) -> Option<&str> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn owned_text(value: &Value) -> Option<String> {
    match value {
        Value::Text(text) => Some(text.clone()),
        Value::Integer(n) => Some(n.to_string()),
        Value::Real(n) => Some(n.to_string()),
        _ => None,
    }
}

impl SavedRow {
    fn is_timeout(&self) -> bool {
        text(&self.error_context) == Some(TIMEOUT_LABEL)
    }

    fn is_http(&self) -> bool {
        text(&self.transport) == Some("http")
    }

    fn is_claimed(&self) -> bool {
        text(&self.status) == Some(QueryStatus::Claimed.as_str())
    }
}

/// The stored rows for a username, by site name, in SQLite's order. The same
/// query as `get_saved_results` (no `response_text`), with `r.id` added.
pub fn saved_rows(db: &SiftDb, username: &str) -> sift_store::Result<IndexMap<String, SavedRow>> {
    let raw = db.store().execute_raw(
        r#"
        SELECT
            r.id,
            r.site_name,
            r.site_url,
            r.status,
            r.status_code,
            r.query_time_ms,
            r.error_context,
            r.confidence,
            r.transport,
            r.scanned_at
        FROM results r
        JOIN usernames u
            ON u.id = r.username_id
        WHERE u.username = ?
        "#,
        &[Value::Text(username.to_owned())],
    )?;
    let mut rows = IndexMap::new();
    for values in raw.rows {
        let get = |i: usize| values.get(i).cloned().unwrap_or(Value::Null);
        let Some(site_name) = owned_text(&get(1)) else {
            continue;
        };
        let row = SavedRow {
            id: match get(0) {
                Value::Integer(id) => Some(id),
                _ => None,
            },
            site_name: site_name.clone(),
            site_url: get(2),
            status: get(3),
            status_code: get(4),
            query_time_ms: get(5),
            error_context: get(6),
            confidence: get(7),
            transport: get(8),
            scanned_at: get(9),
        };
        rows.insert(site_name, row);
    }
    Ok(rows)
}

/// `is_resumable`: whether a stored row lets this run skip the site.
pub fn is_resumable(row: &SavedRow, using_browser: bool) -> bool {
    if row.is_timeout() {
        return false;
    }
    if !using_browser {
        return true;
    }
    if !row.is_http() {
        return true;
    }
    row.is_claimed()
}

/// `is_resumable_auto`: the same asymmetry, site by site.
pub fn is_resumable_auto(row: &SavedRow, site_routes_http: bool) -> bool {
    if row.is_timeout() {
        return false;
    }
    if !row.is_http() {
        return true;
    }
    if site_routes_http {
        return true;
    }
    row.is_claimed()
}

/// `restore_saved_results`: scan-shaped results from stored rows. A row whose
/// status cannot be read is skipped, never raised.
pub fn restore(
    saved: &IndexMap<String, SavedRow>,
    site_data_all: &IndexMap<String, SiteRecord>,
) -> Vec<SiteResult> {
    let mut out = Vec::new();
    for (site_name, row) in saved {
        let Some(status) = text(&row.status).and_then(|s| QueryStatus::from_str(s).ok()) else {
            continue;
        };
        let confidence = text(&row.confidence).and_then(|c| match c {
            "Confirmed" => Some(Confidence::Confirmed),
            "Probable" => Some(Confidence::Probable),
            "Ambiguous" => Some(Confidence::Ambiguous),
            _ => None,
        });
        // `row.get("status_code") or ""`: a falsy code is no code.
        let http_status = match row.status_code {
            Value::Integer(code) if code != 0 => Some(code),
            Value::Real(code) if code != 0.0 => Some(code as i64),
            Value::Text(ref code) => code.trim().parse().ok().filter(|c| *c != 0),
            _ => None,
        };
        out.push(SiteResult {
            site_name: site_name.clone(),
            url_main: site_data_all.get(site_name).map(|r| r.url_main.clone()),
            url_user: Some(owned_text(&row.site_url).unwrap_or_default()),
            status: SiteStatus::from(status),
            confidence,
            context: owned_text(&row.error_context),
            http_status,
            elapsed_ms: None,
            transport: owned_text(&row.transport),
            restored: true,
            site_id: row.id,
            scanned_at: owned_text(&row.scanned_at),
            page: None,
        });
    }
    out
}

/// The name and bio a found page gives; none when it gives neither.
pub(crate) fn page_words(
    page: &str,
    username: &str,
    site_name: &str,
    url_main: Option<&str>,
) -> Option<PageWords> {
    let site = sift_extract::SiteIdentity {
        name: site_name.to_owned(),
        url: url_main.map(str::to_owned),
    };
    let found = sift_extract::page_preview(page, username, &site);
    (found.name.is_some() || found.about.is_some()).then_some(PageWords {
        name: found.name,
        about: found.about,
    })
}

/// Read the stored pages of the restored accounts for their name and bio. One
/// page at a time: they can be a megabyte each.
pub(crate) fn add_page_words(db: &SiftDb, username: &str, results: &mut [SiteResult]) {
    for result in results {
        let (SiteStatus::Claimed, Some(id)) = (result.status, result.site_id) else {
            continue;
        };
        let page = db
            .store()
            .execute_raw(
                "SELECT response_text FROM results WHERE id = ?",
                &[Value::Integer(id)],
            )
            .ok()
            .and_then(|raw| raw.rows.into_iter().next())
            .and_then(|row| row.into_iter().next());
        if let Some(Value::Text(page)) = page {
            result.page = page_words(
                &page,
                username,
                &result.site_name,
                result.url_main.as_deref(),
            );
        }
    }
}
