//! Model setup for the app's `ai_discover` command (the discovery half of
//! `ai_setup.py`; `ai_save` is `sift_store::config::save_ai_settings`).
//!
//! Adopts a running server or starts a managed one (waiting up to 90 s),
//! lists what it serves, and hands the managed server back so it stays up
//! until `ai_setup_close` -- which is dropping or stopping that handle.

use std::sync::Arc;

use sift_store::config::{AiSettings, DEFAULT_LLAMACPP_BASE_URL};

use crate::events::{AiDiscovery, DiscoveredModel, EventError, SetupEvent, SetupPhase};
use crate::provider::LlamaCppProvider;
use crate::server::{ManagedLlamaServer, is_listening};

/// `discover_setup_base_url`: explicit, then `LLAMA_SERVER_BASE_URL`, then
/// the stored local value, then llama-server's own 8080.
pub fn discover_setup_base_url(
    explicit: Option<&str>,
    existing: Option<&AiSettings>,
    environment_base_url: Option<&str>,
) -> String {
    [
        explicit,
        environment_base_url,
        existing
            .filter(|s| !s.is_cloud())
            .map(|s| s.base_url.as_str()),
    ]
    .into_iter()
    .flatten()
    .find(|value| !value.is_empty())
    .unwrap_or(DEFAULT_LLAMACPP_BASE_URL)
    .to_owned()
}

/// What `ai_discover` leaves behind: the listing, and the server this setup
/// started (if any), to stop on `ai_setup_close`.
pub struct Discovery {
    pub discovery: AiDiscovery,
    pub server: Option<ManagedLlamaServer>,
}

/// `ai_discover`. `settings` carries the endpoint, models folder and binary
/// to try (and the configured model, to mark `selected`). Every outcome ends
/// with one `finished` event.
pub async fn discover(
    settings: AiSettings,
    preset_path: std::path::PathBuf,
    events: Arc<dyn Fn(SetupEvent) + Send + Sync>,
) -> Result<Discovery, EventError> {
    let result = discover_inner(settings, preset_path, &events).await;
    events(SetupEvent::Finished {
        outcome: if result.is_ok() { "ok" } else { "failed" },
        error: result.as_ref().err().cloned(),
    });
    result
}

async fn discover_inner(
    settings: AiSettings,
    preset_path: std::path::PathBuf,
    events: &Arc<dyn Fn(SetupEvent) + Send + Sync>,
) -> Result<Discovery, EventError> {
    events(SetupEvent::Phase {
        phase: SetupPhase::Probing,
    });
    let adopted = is_listening(&settings.base_url, std::time::Duration::from_secs(2)).await;
    let mut server = None;
    if !adopted {
        events(SetupEvent::Phase {
            phase: SetupPhase::StartingServer,
        });
        let output_events = Arc::clone(events);
        let mut managed = ManagedLlamaServer::new(settings.clone(), preset_path)
            .with_output_callback(Arc::new(move |line: &str| {
                output_events(SetupEvent::ServerOutput {
                    line: line.to_owned(),
                });
            }));
        events(SetupEvent::Phase {
            phase: SetupPhase::Waiting,
        });
        if let Err(error) = managed.ensure_running().await {
            let code = match error {
                crate::server::LlamaServerError::BinaryNotFound => "ai_server_not_found",
                crate::server::LlamaServerError::NoModels(_) => "ai_no_models",
                crate::server::LlamaServerError::Start(_) => "ai_model_failed",
            };
            let output = managed.last_output();
            let mut event = EventError::new(code, error.to_string());
            if !output.is_empty() {
                event = event.with_detail(output.join("\n"));
            }
            return Err(event);
        }
        server = Some(managed);
    }

    events(SetupEvent::Phase {
        phase: SetupPhase::Listing,
    });
    let provider = LlamaCppProvider::new(settings.clone(), None)
        .map_err(|error| EventError::new("internal", error.to_string()))?;
    let listing = provider
        .server_models()
        .await
        .map_err(|error| EventError::new("ai_endpoint_unreachable", error.to_string()))?;
    if listing.models.is_empty() {
        return Err(EventError::new(
            "ai_no_models",
            "No models available. Point Sift at the folder your .gguf files are in; any layout \
             works, it searches inside.",
        ));
    }
    let mut models: Vec<DiscoveredModel> = listing
        .models
        .iter()
        .map(|model| DiscoveredModel {
            id: model.key.clone(),
            size_bytes: model
                .path
                .as_deref()
                .and_then(|path| std::fs::metadata(path).ok())
                .map(|meta| meta.len()),
            quant: model.quantization.clone(),
            context_length: model.max_context_length,
            can_disable_thinking: None,
            selected: model.key == settings.model,
            loaded: model.loaded,
        })
        .collect();
    models.sort_by(|a, b| {
        let key = |m: &DiscoveredModel| {
            (
                sift_core::pyunicode::casefold(m.id.strip_suffix("-GGUF").unwrap_or(&m.id)),
                m.id.clone(),
            )
        };
        key(a).cmp(&key(b))
    });
    Ok(Discovery {
        discovery: AiDiscovery {
            endpoint: settings.base_url.clone(),
            adopted,
            mode: if listing.router { "router" } else { "single" },
            models,
        },
        server,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_url_precedence() {
        let existing = AiSettings::new("http://127.0.0.1:9000", "m").unwrap();
        assert_eq!(
            discover_setup_base_url(Some("http://a:1"), Some(&existing), Some("http://b:2")),
            "http://a:1"
        );
        assert_eq!(
            discover_setup_base_url(None, Some(&existing), Some("http://b:2")),
            "http://b:2"
        );
        assert_eq!(
            discover_setup_base_url(None, Some(&existing), None),
            "http://127.0.0.1:9000"
        );
        assert_eq!(
            discover_setup_base_url(None, None, None),
            DEFAULT_LLAMACPP_BASE_URL
        );
    }
}
