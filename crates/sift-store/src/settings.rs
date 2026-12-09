//! One run's effective settings: flag > config > default (`settings.py`).
//!
//! NATIVE ONLY, not bridged. In Python the resolver's inputs are an argparse
//! namespace and pydantic models and its output feeds straight back into
//! them; it is a dozen comparisons, and routing it through the bridge would
//! convert both ends for no decision Rust makes. Ported here so the Rust CLI
//! has it, and checked against `tests/golden/settings/resolved.json`.
//!
//! The provenance is the point: a flag is visible in the command, a stored
//! default is not, so a scan echoes every value it took from the config file.
//! Flags are `Option`: `None` is "not given", which is not the same as
//! "given the default value" -- that difference is the only way the config
//! layer can ever win.
//!
//! Not ported yet: the editable-field table (`SETTING_FIELDS`, `step_value`,
//! `apply_values`, the descriptions). It is the TUI's settings screen, and
//! belongs with the desktop app that replaces it.

use serde_json::{Value as Json, json};

use crate::config::{OutputSettings, ScanSettings, SiftSettings};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingSource {
    Flag,
    Config,
    Default,
}

impl SettingSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flag => "flag",
            Self::Config => "config",
            Self::Default => "default",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Resolved<T> {
    pub value: T,
    pub source: SettingSource,
}

/// `resolve_value`: the flag if one was given, else the stored value if it
/// differs from the default, else the default.
pub fn resolve_value<T: PartialEq>(flag: Option<T>, config: T, default: T) -> Resolved<T> {
    if let Some(value) = flag {
        return Resolved {
            value,
            source: SettingSource::Flag,
        };
    }
    if config != default {
        return Resolved {
            value: config,
            source: SettingSource::Config,
        };
    }
    Resolved {
        value: default,
        source: SettingSource::Default,
    }
}

/// The parsed command line. Every field is `None` when the option was absent.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Flags {
    pub concurrency: Option<i64>,
    pub timeout: Option<i64>,
    pub proxy: Option<String>,
    pub nsfw: Option<bool>,
    pub webbrowser: Option<bool>,
    pub no_webbrowser: Option<bool>,
    pub no_color: Option<bool>,
    pub verbose: Option<bool>,
    pub auto: Option<bool>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RuntimeSettings {
    pub concurrency: Resolved<i64>,
    pub timeout: Resolved<i64>,
    pub proxy: Resolved<Option<String>>,
    pub nsfw: Resolved<bool>,
    pub transport: Resolved<String>,
    pub color: Resolved<bool>,
    pub verbose: Resolved<bool>,
}

impl RuntimeSettings {
    /// The config-sourced values, in display order, under their display names.
    pub fn from_config(&self) -> Vec<(&'static str, Json)> {
        let mut out = Vec::new();
        let mut take = |name: &'static str, source: SettingSource, value: Json| {
            if source == SettingSource::Config {
                out.push((name, value));
            }
        };
        take(
            "concurrency",
            self.concurrency.source,
            json!(self.concurrency.value),
        );
        take("timeout", self.timeout.source, json!(self.timeout.value));
        take("proxy", self.proxy.source, json!(self.proxy.value));
        take("nsfw sites", self.nsfw.source, json!(self.nsfw.value));
        take(
            "transport",
            self.transport.source,
            json!(self.transport.value),
        );
        take("color", self.color.source, json!(self.color.value));
        take("verbose", self.verbose.source, json!(self.verbose.value));
        out
    }

    /// `{field: {"source": ..., "value": ...}}`, as the golden file holds it.
    pub fn to_json(&self) -> Json {
        fn entry(source: SettingSource, value: Json) -> Json {
            json!({"source": source.as_str(), "value": value})
        }
        json!({
            "concurrency": entry(self.concurrency.source, json!(self.concurrency.value)),
            "timeout": entry(self.timeout.source, json!(self.timeout.value)),
            "proxy": entry(self.proxy.source, json!(self.proxy.value)),
            "nsfw": entry(self.nsfw.source, json!(self.nsfw.value)),
            "transport": entry(self.transport.source, json!(self.transport.value)),
            "color": entry(self.color.source, json!(self.color.value)),
            "verbose": entry(self.verbose.source, json!(self.verbose.value)),
        })
    }
}

/// `transport_flag`: `--webbrowser`, `--no-webbrowser`, `--auto` (mutually
/// exclusive at the parser), tested for truth as Python does.
pub fn transport_flag(
    webbrowser: Option<bool>,
    no_webbrowser: Option<bool>,
    auto: Option<bool>,
) -> Option<String> {
    if webbrowser == Some(true) {
        return Some("browser".to_owned());
    }
    if no_webbrowser == Some(true) {
        return Some("http".to_owned());
    }
    if auto == Some(true) {
        return Some("auto".to_owned());
    }
    None
}

/// `resolve_runtime_settings`. `--no-color` is inverted on the way in: the
/// flag says the negative, the stored setting the positive.
pub fn resolve_runtime_settings(stored: &SiftSettings, flags: &Flags) -> RuntimeSettings {
    let scan_defaults = ScanSettings::default();
    let output_defaults = OutputSettings::default();
    RuntimeSettings {
        concurrency: resolve_value(
            flags.concurrency,
            stored.scan.concurrency,
            scan_defaults.concurrency,
        ),
        timeout: resolve_value(flags.timeout, stored.scan.timeout, scan_defaults.timeout),
        // A given proxy flag is a value; Python's `flag is not None`.
        proxy: resolve_value(
            flags.proxy.clone().map(Some),
            stored.scan.proxy.clone(),
            scan_defaults.proxy,
        ),
        nsfw: resolve_value(flags.nsfw, stored.scan.nsfw, scan_defaults.nsfw),
        transport: resolve_value(
            transport_flag(flags.webbrowser, flags.no_webbrowser, flags.auto),
            stored.scan.transport.clone(),
            scan_defaults.transport,
        ),
        color: resolve_value(
            if flags.no_color == Some(true) {
                Some(false)
            } else {
                None
            },
            stored.output.color,
            output_defaults.color,
        ),
        verbose: resolve_value(
            flags.verbose,
            stored.output.verbose,
            output_defaults.verbose,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_false_flag_still_wins_over_config() {
        // Absence is None, never falsiness: `--nsfw` given as false is a flag.
        let mut stored = SiftSettings::default();
        stored.scan.nsfw = true;
        let flags = Flags {
            nsfw: Some(false),
            ..Flags::default()
        };
        let resolved = resolve_runtime_settings(&stored, &flags);
        assert_eq!(
            resolved.nsfw,
            Resolved {
                value: false,
                source: SettingSource::Flag
            }
        );
    }
}
