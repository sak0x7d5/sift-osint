//! The command layer of sift-osint: plain Rust functions that the desktop app
//! (through one-line Tauri commands in `apps/desktop/src-tauri`) and the Rust
//! CLI both call. No Tauri and no PyO3 types here, so every command is
//! testable with `cargo test` and no window.
//!
//! Every command returns its failures as values ([`AppError`]); nothing here
//! panics on data read from the database. The types are the wire contract
//! with the desktop window: `snake_case` fields, lower-case enum strings. The
//! window's TypeScript copy is `apps/desktop/src/lib/api/types.ts`, and the
//! fixtures under `apps/desktop/src/lib/api/fixtures/` hold the JSON these
//! types produce, checked from both sides.
//!
//! Milestone M1 (the read-only Viewer):
//!
//! - [`app_status`]: paths, config, database, manifest and model state.
//! - [`list_usernames`], [`get_record`], [`get_extractions`]: the Library
//!   reads, over a database opened with
//!   [`sift_store::db::SiftDb::open_read_only`].
//! - [`export_json`]: `show --json`, byte for byte.
//! - Field Desk reads: [`list_cases`], [`shared_facts`], [`list_sites`],
//!   [`get_settings`], [`get_calibrations`]. All read-only.
//! - The writes that need no engine: [`save_settings`] and [`ai_save`] (a
//!   true merge into config.toml, `sift_store::config_edit`) and
//!   [`delete_username`] (one locked transaction).
//! - People, usernames believed to be one human: [`list_people`],
//!   [`get_person`], [`suggest_links`], and the writes beside them.
//! - Corrections by hand: [`set_account_state`], [`set_fact_level`],
//!   [`remove_fact`] and [`restore_fact`]. Every read above already carries
//!   them.
//!
//! The Pass 1 contract hash is a parameter, not something this crate computes:
//! it belongs to `sift-ai` (port Phase 6), and a copy here would go stale the
//! moment `pass_one.md` changed.

mod cases;
mod catalog;
mod corrections;
mod error;
mod export;
mod levels;
mod library;
mod people;
mod profile;
mod settings;
mod status;
mod words;
mod writes;

pub use cases::{
    CaseSummary, Confidence, FactHolder, ProfileState, SharedFact, StatusCounts, list_cases,
    shared_facts,
};
pub use catalog::{
    CALIBRATION_TTL_SECONDS, CalibrationRow, SiteInfo, get_calibrations, list_sites,
    parse_iso_seconds, unix_now,
};
pub use corrections::{
    AccountCorrection, CorrectionsView, LevelledValue, RemovedValue, Standing, remove_fact,
    restore_fact, set_account_state, set_fact_level,
};
pub use error::{AppError, ErrorCode};
pub use export::export_json;
pub use levels::{FactSource, Level, LevelFact, Reason, Said};
pub use library::{
    Account, Contract, ExtractionModelCount, Facts, KnownRecord, ProfileSynthesis, RecordView,
    SiteExtraction, UnresolvedSite, UsernameListing, UsernameRecord, get_extractions, get_record,
    list_usernames,
};
pub use people::{
    LinkReason, LinkSuggestion, LinkedUsername, PersonSummary, PersonView, create_person,
    delete_person, get_person, get_person_extractions, link_usernames, list_people, rename_person,
    suggest_links, unlink_username,
};
pub use settings::{
    AiValues, EnvOverrides, OutputValues, ScanValues, SettingsChoices, SettingsValues,
    SettingsView, UpdateValues, get_settings,
};
pub use sift_store::corrections::{AccountState, FactLevel};
pub use status::{
    AiStatus, AppPaths, AppStatus, Capabilities, ConfigState, ConfigStatus, DatabaseState,
    DatabaseStatus, ManifestState, ManifestStatus, app_status,
};
pub use words::{Place, Words};
pub use writes::{AiSaveRequest, DeleteResult, ai_save, delete_username, save_settings};
