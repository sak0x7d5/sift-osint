//! The local-model analysis: the llama-server provider, managing
//! `llama-server`, Pass 1 per-site extraction, and Pass 2 cross-site
//! synthesis with provenance.
//!
//! It replaces the Python modules `ai_provider.py` (the llama.cpp provider),
//! `llama_server.py`, the discovery half of `ai_setup.py`, `ai_engine.py`,
//! `profile_synthesis.py`, `synthesis_pipeline.py` and the AI half of
//! `sherlock.py` (`ai_worker`, `run_ai_pipeline`, `run_synthesis_only`).
//!
//! - [`contract`] -- prompts, schemas, `pass_one_contract_hash`, the Pass 2
//!   prompt fingerprints. Both cache hashes are byte-identical to Python's
//!   (tests assert the goldens in `tests/golden/`); a different hash would
//!   strand every cached extraction or profile on disk.
//! - [`provider`] -- llama-server over its OpenAI-compatible routes.
//! - [`cloud`] -- hosted providers (opt-in, consent-gated): one
//!   OpenAI-compatible client and Anthropic's Messages API, with pacing,
//!   429 handling and keys from the OS credential store.
//! - [`server`] -- find, start and stop a managed llama-server.
//! - [`service`] -- `AIService` -- Pass 1 extraction, anchored Pass 2.
//! - [`synthesis`] -- the schema-v8 profile, merging, provenance, aggregate
//!   Pass 2, `compute_synthesis_input_hash`.
//! - [`pipeline`] -- the Pass 1 queue a scan feeds, Pass 2 with its events,
//!   and the `build_profile` run.
//! - [`events`] -- the 4.4 AI event bodies and the setup stream.
//! - [`setup`] -- `ai_discover`.
//!
//! Not ported: the global Pass 2 a hosted model drives in Python
//! (`global_synthesis.py`). Pass 1 runs on a hosted model; an ANCHORED
//! Pass 2 with one is refused with a plain error rather than run
//! differently. Its prompt fingerprints ARE ported, so a profile cached
//! under it is still recognised.

pub mod cloud;
pub mod contract;
pub mod events;
pub mod pipeline;
pub mod provider;
mod pystr;
pub mod sanitize;
pub mod server;
pub mod service;
pub mod setup;
pub mod synthesis;
pub mod validate;

pub use cloud::{CloudAccess, CloudConsent, RetryPolicy};
pub use contract::pass_one_contract_hash;
pub use events::{AiEvent, AiEventSink};
pub use pipeline::{
    AiSession, AiStore, BuildProfileRequest, PipelineOptions, PipelineOutcome, ProfileTarget,
    build_profile, pass_one_queue, run_pass_one_pipeline, run_synthesis,
};
pub use service::{AiError, AiService};
pub use sift_secrets::{ApiKey, KeyStore, MemoryKeyStore, OsKeyStore};
pub use synthesis::{ProfileSynthesis, compute_synthesis_input_hash};
