//! Everything that persists between runs: the SQLite results database, the
//! stored configuration, the flag > config > default settings resolver, and the
//! per-user paths both live at.
//!
//! It replaces the Python modules `database.py`, `settings.py`, `ai_config.py`
//! and `legacy.py`. It must open the database the Python version already wrote,
//! in place: the stored evidence is the expensive thing, so there is no
//! migration that could half-finish. Same file formats, same locations.
//!
//! - [`db`]: the results database. Bridged to Python (`SIFT_RS=database`).
//! - [`people`]: named groups of usernames, over the same connection.
//! - [`corrections`]: what the user corrected by hand, beside the evidence.
//! - [`config`]: `ai_config.py` -- the TOML config file, its schema, its
//!   legacy-key migration and its merge-on-save. Native only; see that module.
//! - [`config_edit`]: the desktop app's settings writer, a true merge that
//!   edits the file in place. Native only.
//! - [`settings`]: `settings.py`'s resolver. Native only.
//! - [`paths`], [`legacy`]: where all of it lives, and the old-name fallbacks.
//! - [`migrate`]: the one-time copy out of the old `sherlock` folder.
//! - [`pyfmt`], [`pyjson`]: Python's text forms of values, and `json.dumps`
//!   byte for byte, for anything stored, hashed or exported.

pub mod config;
pub mod config_edit;
pub mod corrections;
pub mod db;
pub mod error;
pub mod legacy;
pub mod migrate;
pub mod paths;
pub mod people;
pub mod pyfmt;
pub mod pyjson;
pub mod settings;

pub use error::{ReadOnlyOpenError, Result, StoreError};
