//! The desktop app's settings writer: a TRUE merge into `config.toml`.
//!
//! NATIVE ONLY. [`crate::config::save_settings`] reproduces Python's writer
//! bug for bug (TODO P2: `save_ai_settings` re-serialises the parsed model, so
//! every comment is lost and a file that fails to load is replaced by
//! defaults). This module is the writer that does not:
//!
//! - The file is EDITED, not re-written: comments, blank lines, key order,
//!   sections and keys this build only tolerates (retired `[ai]` keys, a pre-9
//!   `scan.webbrowser`) survive. Only the patched keys change.
//! - A patch names dotted keys (`scan.concurrency`). A value sets the key; a
//!   `null` removes it, so the loader's default applies again. A key the patch
//!   does not name is left exactly as it is.
//! - The merged file must load. It is validated by the loader's own rules
//!   ([`crate::config::validate_lines`], after the same read-time fixups), so
//!   a save can never write a file the next start would refuse. A refused
//!   value is reported against the key that carries it.
//! - A file that is unreadable, not TOML, or invalid in a way this patch does
//!   not repair is refused, never replaced: the user's file stays as it was.
//!   A file written by a newer build is refused before anything else.
//! - Written atomically: a temp file beside it, flushed, then renamed over it.
//!   The folder and the file are created only by a save.
//!
//! What it does NOT do: preserve keys the loader REFUSES. The schema is
//! pydantic's `extra="forbid"` on both sides, so an unknown key or section
//! makes the file fail to load already; keeping it would write a file that
//! still fails. Such a file is refused with `Unreadable`, naming the key.

use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value as Json};
use toml::Table;
use toml_edit::{DocumentMut, Item, TableLike, Value};

use crate::config::{
    CONFIG_VERSION, DEFAULT_DENSITY, SiftSettings, apply_read_fixups, coerce_int, validate_lines,
};

/// Every key a patch may name, in the order a new file lists them.
pub const SETTING_KEYS: &[&str] = &[
    "ai.provider",
    "ai.base_url",
    "ai.model",
    "ai.models_dir",
    "ai.server_binary",
    "ai.temperature",
    "ai.context_length",
    "ai.api_key_env",
    "ai.requests_per_minute",
    "scan.concurrency",
    "scan.timeout",
    "scan.proxy",
    "scan.nsfw",
    "scan.transport",
    "output.color",
    "output.verbose",
    "output.theme",
    "output.density",
    "update.check_on_startup",
];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MergeError {
    /// The patch names an unknown key, or a value the loader would refuse.
    /// `key` is the dotted key at fault.
    #[error("{key}: {message}")]
    InvalidValue { key: String, message: String },
    /// The existing file cannot be read, is not TOML, or is invalid in a way
    /// this patch does not repair. Nothing was written.
    #[error("{0}")]
    Unreadable(String),
    /// The existing file was written by a newer build. Nothing was written.
    #[error("{0}")]
    NewerVersion(String),
    /// Writing failed; the previous file (if any) is unchanged.
    #[error("{0}")]
    Save(String),
}

fn invalid(key: &str, message: impl Into<String>) -> MergeError {
    MergeError::InvalidValue {
        key: key.to_owned(),
        message: message.into(),
    }
}

/// A patch value as the TOML value written before validation; `None` = remove.
fn raw_value(key: &str, value: &Json) -> Result<Option<Value>, MergeError> {
    Ok(Some(match value {
        Json::Null => return Ok(None),
        Json::Bool(flag) => Value::from(*flag),
        Json::String(text) => Value::from(text.as_str()),
        Json::Number(number) => match (number.as_i64(), number.as_f64()) {
            (Some(integer), _) => Value::from(integer),
            (None, Some(float)) if number.is_f64() => Value::from(float),
            _ => return Err(invalid(key, "Input should be a valid number")),
        },
        Json::Array(_) | Json::Object(_) => {
            return Err(invalid(key, "Input should be a single value"));
        }
    }))
}

/// The validated value of a patched key, as it is written: the loader's
/// normalised form (a trimmed URL, a coerced number), so the file holds what
/// the app will read back.
fn canonical(settings: &SiftSettings, key: &str) -> Option<Value> {
    let ai = settings.ai.as_ref();
    let scan = &settings.scan;
    let output = &settings.output;
    Some(match key {
        "ai.provider" => Value::from(ai?.provider.as_str()),
        "ai.base_url" => Value::from(ai?.base_url.as_str()),
        "ai.model" => Value::from(ai?.model.as_str()),
        "ai.models_dir" => Value::from(ai?.models_dir.as_deref()?),
        "ai.server_binary" => Value::from(ai?.server_binary.as_deref()?),
        "ai.temperature" => Value::from(ai?.temperature),
        "ai.context_length" => Value::from(ai?.context_length),
        "ai.api_key_env" => Value::from(ai?.api_key_env.as_deref()?),
        "ai.requests_per_minute" => Value::from(ai?.requests_per_minute?),
        "scan.concurrency" => Value::from(scan.concurrency),
        "scan.timeout" => Value::from(scan.timeout),
        "scan.proxy" => Value::from(scan.proxy.as_deref()?),
        "scan.nsfw" => Value::from(scan.nsfw),
        "scan.transport" => Value::from(scan.transport.as_str()),
        "output.color" => Value::from(output.color),
        "output.verbose" => Value::from(output.verbose),
        "output.theme" => Value::from(output.theme.as_str()),
        "output.density" => Value::from(output.density.as_str()),
        "update.check_on_startup" => Value::from(settings.update.check_on_startup),
        _ => return None,
    })
}

fn split(key: &str) -> (&str, &str) {
    key.split_once('.').unwrap_or((key, ""))
}

/// The section's table, created (as a `[section]`) when absent.
fn section_mut<'a>(
    doc: &'a mut DocumentMut,
    section: &str,
    create: bool,
) -> Result<Option<&'a mut dyn TableLike>, MergeError> {
    if !doc.contains_key(section) {
        if !create {
            return Ok(None);
        }
        doc.insert(section, Item::Table(toml_edit::Table::new()));
    }
    match doc.get_mut(section).and_then(Item::as_table_like_mut) {
        Some(table) => Ok(Some(table)),
        None => Err(MergeError::Unreadable(format!(
            "`{section}` in the settings file is not a section, so it cannot be changed."
        ))),
    }
}

/// Set a key, keeping the old value's surrounding whitespace and trailing
/// comment, and its position.
fn set_key(table: &mut dyn TableLike, key: &str, mut value: Value) {
    match table.get_mut(key) {
        Some(item) => {
            if let Some(old) = item.as_value() {
                *value.decor_mut() = old.decor().clone();
            }
            *item = Item::Value(value);
        }
        None => {
            table.insert(key, Item::Value(value));
        }
    }
}

/// Apply the patch to the document. With `canonical_from`, set values are the
/// validated ones; without, the raw patch values.
fn apply(
    doc: &mut DocumentMut,
    patch: &[(&str, Option<Value>)],
    canonical_from: Option<&SiftSettings>,
) -> Result<(), MergeError> {
    let mut emptied: Vec<&str> = Vec::new();
    for (key, raw) in patch {
        let (section, name) = split(key);
        match raw {
            Some(raw) => {
                let value = canonical_from
                    .and_then(|settings| canonical(settings, key))
                    .unwrap_or_else(|| raw.clone());
                // `density` at its default is left out, not written: Python's
                // loader does not know the key yet and would refuse the file.
                if *key == "output.density" && value.as_str() == Some(DEFAULT_DENSITY) {
                    if let Some(table) = section_mut(doc, section, false)? {
                        table.remove(name);
                        emptied.push(section);
                    }
                    continue;
                }
                if let Some(table) = section_mut(doc, section, true)? {
                    set_key(table, name, value);
                }
            }
            None => {
                if let Some(table) = section_mut(doc, section, false)? {
                    table.remove(name);
                    emptied.push(section);
                }
            }
        }
    }
    // A section the patch emptied goes too: an empty `[ai]` would read as an
    // AI section without a model, which the loader refuses.
    for section in emptied {
        let empty = doc
            .get(section)
            .and_then(Item::as_table_like)
            .is_some_and(TableLike::is_empty);
        if empty {
            doc.remove(section);
        }
    }
    Ok(())
}

/// The loader's view of a document's text: parsed, fixed up, validated.
fn load(text: &str) -> Result<Result<SiftSettings, Vec<(String, String)>>, String> {
    let mut payload: Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.message().to_owned())?;
    apply_read_fixups(&mut payload);
    Ok(validate_lines(&payload))
}

fn newer_version(path: &Path, text: &str) -> Option<MergeError> {
    let payload: Table = text.parse().ok()?;
    let version = coerce_int(payload.get("version")?).ok()?;
    (version > CONFIG_VERSION).then(|| {
        MergeError::NewerVersion(format!(
            "The settings file at {} was written by a newer version of sift-osint \
             (version {version}; this build understands {CONFIG_VERSION}). \
             It was not changed.",
            path.display()
        ))
    })
}

/// Merge `patch` (dotted key -> value, `null` = remove) into the settings file
/// at `path`, and return the settings the saved file loads as.
pub fn merge_settings(path: &Path, patch: &Map<String, Json>) -> Result<SiftSettings, MergeError> {
    // 1. The patch itself: known keys, scalar values, schema order.
    let mut entries: Vec<(&str, Option<Value>)> = Vec::with_capacity(patch.len());
    for (key, value) in patch {
        let Some(known) = SETTING_KEYS.iter().find(|known| **known == key.as_str()) else {
            return Err(invalid(key, "This is not a setting."));
        };
        entries.push((known, raw_value(key, value)?));
    }
    entries.sort_by_key(|(key, _)| SETTING_KEYS.iter().position(|known| known == key));

    // 2. The file as it is. Missing is fine; anything we cannot read is not.
    let (text, existed) = match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => (text, true),
            Err(error) => {
                return Err(MergeError::Unreadable(format!(
                    "Unable to read the settings file at {}: {error}",
                    path.display()
                )));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(error) => {
            return Err(MergeError::Unreadable(format!(
                "Unable to read the settings file at {}: {error}",
                path.display()
            )));
        }
    };
    if let Some(error) = newer_version(path, &text) {
        return Err(error);
    }
    let unreadable = |why: String| {
        MergeError::Unreadable(format!(
            "The settings file at {} is not valid TOML, so it was not changed: {why}",
            path.display()
        ))
    };
    let original: DocumentMut = text
        .parse()
        .map_err(|error| unreadable(format!("{error}")))?;
    let original_errors = match load(&text).map_err(unreadable)? {
        Ok(_) => Vec::new(),
        Err(lines) => lines,
    };

    // 3. The merged document must load.
    let mut candidate = original.clone();
    if !existed {
        candidate.insert("version", toml_edit::value(CONFIG_VERSION));
    }
    apply(&mut candidate, &entries, None)?;
    let settings = match load(&candidate.to_string()).map_err(unreadable)? {
        Ok(settings) => settings,
        Err(lines) => {
            if let Some((key, message)) = lines
                .iter()
                .find(|(location, _)| entries.iter().any(|(key, _)| key == location))
            {
                return Err(invalid(key, message.clone()));
            }
            if let Some((location, message)) = original_errors.first() {
                return Err(MergeError::Unreadable(format!(
                    "The settings file at {} has a problem this save does not fix, so it \
                     was not changed: {location}: {message}",
                    path.display()
                )));
            }
            let (location, message) = &lines[0];
            return Err(invalid(location, message.clone()));
        }
    };

    // 4. Write the validated values (normalised), nothing else.
    let mut merged = original;
    if !existed {
        merged.insert("version", toml_edit::value(CONFIG_VERSION));
    }
    apply(&mut merged, &entries, Some(&settings))?;
    write_atomically(path, &merged.to_string())?;
    Ok(settings)
}

/// The temp file a save writes before renaming it over `destination`.
pub fn temporary_path(destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    destination.with_file_name(format!(".{name}.tmp"))
}

fn write_atomically(destination: &Path, text: &str) -> Result<(), MergeError> {
    let failed = |error: std::io::Error| {
        MergeError::Save(format!(
            "Unable to save settings at {}: {error}",
            destination.display()
        ))
    };
    if let Some(parent) = destination.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(failed)?;
    }
    let temporary = temporary_path(destination);
    let written = (|| {
        let mut file = std::fs::File::create(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temporary, destination)
    })();
    if let Err(error) = written {
        // Only a file of ours is removed; a directory squatting on the name
        // (or nothing at all) is left alone.
        if temporary.is_file() {
            let _ = std::fs::remove_file(&temporary);
        }
        return Err(failed(error));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::read_settings;
    use serde_json::json;

    fn patch(value: Json) -> Map<String, Json> {
        match value {
            Json::Object(map) => map,
            _ => unreachable!(),
        }
    }

    fn dir_with(text: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("config.toml");
        std::fs::write(&path, text).expect("write");
        (dir, path)
    }

    const COMMENTED: &str = "\
# my settings, by hand
version = 9

[ai]
provider = \"llamacpp\"
base_url = \"http://127.0.0.1:8080\"
model = \"qwen\"
unload_after_minutes = 5 # retired, still mine

[scan]
# keep this low on my laptop
concurrency = 7 # trailing note
timeout = 45
webbrowser = true
";

    #[test]
    fn only_patched_keys_change_and_comments_and_tolerated_keys_survive() {
        let (_dir, path) = dir_with(COMMENTED);
        let settings = merge_settings(
            &path,
            &patch(json!({"scan.concurrency": 12, "output.theme": "nord"})),
        )
        .expect("merge");
        assert_eq!(settings.scan.concurrency, 12);
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(
            text.starts_with("# my settings, by hand\nversion = 9\n"),
            "{text}"
        );
        assert!(
            text.contains("# keep this low on my laptop\nconcurrency = 12 # trailing note\n"),
            "{text}"
        );
        assert!(
            text.contains("unload_after_minutes = 5 # retired, still mine"),
            "{text}"
        );
        assert!(text.contains("webbrowser = true"), "{text}");
        assert!(text.contains("timeout = 45"), "{text}");
        assert!(text.contains("[output]\ntheme = \"nord\"\n"), "{text}");
        // And it loads, through the loader everything else uses.
        let loaded = read_settings(&path).expect("loads");
        assert_eq!(loaded.scan.transport, "browser");
        assert_eq!(loaded.output.theme, "nord");
        assert_eq!(loaded.ai.expect("ai").model, "qwen");
    }

    #[test]
    fn null_removes_the_key_so_the_default_applies() {
        let (_dir, path) = dir_with(COMMENTED);
        merge_settings(&path, &patch(json!({"scan.concurrency": null}))).expect("merge");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(!text.contains("concurrency"), "{text}");
        assert!(text.contains("timeout = 45"));
        assert_eq!(read_settings(&path).expect("loads").scan.concurrency, 30);
    }

    #[test]
    fn an_invalid_value_is_refused_by_key_and_the_file_is_untouched() {
        let (_dir, path) = dir_with(COMMENTED);
        for (body, key) in [
            (json!({"scan.concurrency": 0}), "scan.concurrency"),
            (
                json!({"scan.transport": "carrier-pigeon"}),
                "scan.transport",
            ),
            (json!({"ai.temperature": 3.5}), "ai.temperature"),
            (json!({"ai.base_url": "ftp://x"}), "ai.base_url"),
            (json!({"output.density": "huge"}), "output.density"),
            (json!({"scan.nsfw": [true]}), "scan.nsfw"),
            (json!({"scan.bogus": 1}), "scan.bogus"),
            (json!({"version": 3}), "version"),
        ] {
            match merge_settings(&path, &patch(body)) {
                Err(MergeError::InvalidValue { key: got, .. }) => assert_eq!(got, key),
                other => panic!("{key}: {other:?}"),
            }
            assert_eq!(std::fs::read_to_string(&path).expect("read"), COMMENTED);
        }
    }

    #[test]
    fn an_ai_key_without_a_model_names_the_missing_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("config.toml");
        match merge_settings(&path, &patch(json!({"ai.temperature": 0.3}))) {
            Err(MergeError::InvalidValue { key, .. }) => assert!(key.starts_with("ai."), "{key}"),
            other => panic!("{other:?}"),
        }
        assert!(
            !path.parent().expect("parent").exists(),
            "a refused save creates nothing"
        );
    }

    #[test]
    fn a_newer_version_file_is_refused_unchanged() {
        let text = "version = 10\n[scan]\nconcurrency = 3\nfuture_key = 1\n";
        let (_dir, path) = dir_with(text);
        let error =
            merge_settings(&path, &patch(json!({"scan.timeout": 30}))).expect_err("refused");
        assert!(matches!(error, MergeError::NewerVersion(_)), "{error:?}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), text);
    }

    #[test]
    fn a_broken_file_is_refused_not_replaced_unless_the_patch_fixes_it() {
        let not_toml = "[scan\nconcurrency = 3\n";
        let (_dir, path) = dir_with(not_toml);
        let error =
            merge_settings(&path, &patch(json!({"scan.timeout": 30}))).expect_err("refused");
        assert!(matches!(error, MergeError::Unreadable(_)), "{error:?}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), not_toml);

        // An unknown key the loader refuses: kept would still fail to load.
        let unknown = "[scan]\nconcurrency = 3\nbogus = 1\n";
        let (_dir, path) = dir_with(unknown);
        let error =
            merge_settings(&path, &patch(json!({"scan.timeout": 30}))).expect_err("refused");
        match &error {
            MergeError::Unreadable(message) => assert!(message.contains("scan.bogus"), "{message}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(std::fs::read_to_string(&path).expect("read"), unknown);

        // A bad value the patch replaces is repaired.
        let (_dir, path) = dir_with("[scan]\nconcurrency = 0 # oops\n");
        merge_settings(&path, &patch(json!({"scan.concurrency": 5}))).expect("fixed");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "[scan]\nconcurrency = 5 # oops\n"
        );
    }

    #[test]
    fn a_new_file_and_folder_are_created_only_by_a_save() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sift-osint").join("config.toml");
        merge_settings(
            &path,
            &patch(json!({"output.density": "compact", "scan.nsfw": true})),
        )
        .expect("merge");
        let text = std::fs::read_to_string(&path).expect("read");
        assert_eq!(
            text,
            "version = 9\n\n[scan]\nnsfw = true\n\n[output]\ndensity = \"compact\"\n"
        );
        let loaded = read_settings(&path).expect("loads");
        assert_eq!(loaded.output.density, "compact");
        assert!(loaded.scan.nsfw);
        assert!(!temporary_path(&path).exists());
    }

    #[test]
    fn default_density_is_left_out_of_the_file() {
        let (_dir, path) = dir_with("[output]\ntheme = \"nord\"\ndensity = \"compact\"\n");
        merge_settings(&path, &patch(json!({"output.density": "comfortable"}))).expect("merge");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read"),
            "[output]\ntheme = \"nord\"\n"
        );
    }

    #[test]
    fn values_are_written_in_the_loaders_normal_form() {
        let (_dir, path) = dir_with(COMMENTED);
        merge_settings(
            &path,
            &patch(json!({"ai.base_url": " http://127.0.0.1:9090/ ", "scan.timeout": "90"})),
        )
        .expect("merge");
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(
            text.contains("base_url = \"http://127.0.0.1:9090\"\n"),
            "{text}"
        );
        assert!(text.contains("timeout = 90\n"), "{text}");
    }

    #[test]
    fn nulling_every_ai_key_drops_the_section() {
        let text = "[ai]\nbase_url = \"http://h:1\"\nmodel = \"m\"\n\n[scan]\ntimeout = 9\n";
        let (_dir, path) = dir_with(text);
        merge_settings(
            &path,
            &patch(json!({"ai.base_url": null, "ai.model": null})),
        )
        .expect("merge");
        let loaded = read_settings(&path).expect("loads");
        assert!(loaded.ai.is_none());
        assert_eq!(loaded.scan.timeout, 9);
    }

    #[test]
    fn a_failed_write_leaves_the_old_file() {
        let (_dir, path) = dir_with(COMMENTED);
        // A directory where the temp file must go: creating it fails.
        std::fs::create_dir(temporary_path(&path)).expect("squat");
        let error = merge_settings(&path, &patch(json!({"scan.timeout": 30}))).expect_err("fails");
        assert!(matches!(error, MergeError::Save(_)), "{error:?}");
        assert_eq!(std::fs::read_to_string(&path).expect("read"), COMMENTED);
        assert!(temporary_path(&path).is_dir(), "not ours to remove");
    }
}
