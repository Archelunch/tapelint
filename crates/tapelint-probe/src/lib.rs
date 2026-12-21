//! Live wire-order, starvation, and concurrent load probes for LLM structured outputs.
//!
//! Pure async Rust (`reqwest` + `tokio` + `serde_json` with `preserve_order` + `indexmap`).
//! Never logs, serializes, or persists API keys.

pub mod audit;
pub mod doctor;
mod http;
pub mod inference;
pub mod key_order;
pub mod load;
mod prefix;
pub use prefix::{PrefixFinding, PrefixProbeReport, run_prefix_probe};
pub mod starvation;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use key_order::{
    DEFAULT_NESTED_KEY_ORDER, DEFAULT_TOP_KEY_ORDER, SchemaOrderExpectations,
    build_key_order_canary_schema, build_key_order_probe_messages,
    extract_schema_order_expectations, inspect_key_order_reply, run_key_order_probe,
};
pub use load::{
    DEFAULT_LOAD_EXPECTED_KEYS, build_realistic_load_messages, inspect_load_reply, run_load_probe,
};
pub use starvation::{
    build_starvation_probe_messages, build_starvation_probe_schema, inspect_starvation_reply,
    run_starvation_probe,
};

/// Configuration shared across all live probes.
///
/// SECURITY: Never log, serialize, or include `api_key` in error messages or reports.
#[derive(Clone)]
pub struct ProbeConfig {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
    pub reps: usize,
    pub concurrency: usize,
    pub max_tokens: u32,
    pub reserve_tokens: u32,
    pub timeout_secs: u64,
    pub temperature: f64,
    pub schema: Option<serde_json::Value>,
    pub extra_body: Option<serde_json::Map<String, serde_json::Value>>,
}

impl std::fmt::Debug for ProbeConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProbeConfig")
            .field("base_url", &"[REDACTED]")
            .field("model", &self.model)
            .field("api_key", &"[REDACTED]")
            .field("reps", &self.reps)
            .field("concurrency", &self.concurrency)
            .field("max_tokens", &self.max_tokens)
            .field("reserve_tokens", &self.reserve_tokens)
            .field("timeout_secs", &self.timeout_secs)
            .field("temperature", &self.temperature)
            .field("schema", &self.schema.as_ref().map(|_| "<schema>"))
            .field(
                "extra_body",
                &self.extra_body.as_ref().map(|_| "<extra body>"),
            )
            .finish()
    }
}

impl Default for ProbeConfig {
    fn default() -> Self {
        Self {
            base_url: "https://openrouter.ai/api/v1".to_string(),
            model: String::new(),
            api_key: "EMPTY".to_string(),
            reps: 16,
            concurrency: 4,
            max_tokens: 2048,
            reserve_tokens: 256,
            timeout_secs: 60,
            temperature: 0.0,
            schema: None,
            extra_body: None,
        }
    }
}

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("invalid probe configuration: {0}")]
    InvalidConfig(String),
    #[error("invalid schema: {0}")]
    InvalidSchema(String),
    #[error("HTTP client error: {0}")]
    Http(String),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderBreakdown {
    pub total: usize,
    pub reordered: usize,
    pub alphabetical: usize,
    pub placeholder: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyOrderFinding {
    pub completion_tokens: Option<u64>,
    pub probe_id: usize,
    pub ok: bool,
    pub failure_kinds: Vec<String>,
    pub detail: String,
    pub top_level_reordered: bool,
    pub top_level_alphabetical: bool,
    pub nested_reordered: bool,
    pub nested_alphabetical: bool,
    pub placeholder_detected: bool,
    pub zero_delta_dummy_detected: bool,
    pub observed_top_keys: Vec<String>,
    pub observed_nested_keys: Option<Vec<String>>,
    pub output_chars: usize,
    pub finish_reason: Option<String>,
    pub provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyOrderProbeReport {
    #[serde(default)]
    pub max_tokens_exceeded_count: usize,
    pub healthy: bool,
    pub reps: usize,
    pub passed_reps: usize,
    pub failure_rate: f64,
    pub top_level_reorder_rate: f64,
    pub nested_reorder_rate: f64,
    pub alphabetical_sort_rate: f64,
    pub placeholder_rate: f64,
    pub provider_breakdown: IndexMap<String, ProviderBreakdown>,
    pub findings: Vec<KeyOrderFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarvationFinding {
    #[serde(default)]
    pub content_state: Option<String>,
    #[serde(default)]
    pub exhaustion: Option<String>,
    pub probe_id: usize,
    pub arm: String,
    pub ok: bool,
    pub failure_kinds: Vec<String>,
    pub detail: String,
    pub finish_reason: Option<String>,
    pub completion_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub output_chars: usize,
    pub provider: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StarvationProbeReport {
    pub healthy: bool,
    pub reps: usize,
    pub shared_passed: usize,
    pub reserved_passed: usize,
    pub shared_length_truncation_rate: f64,
    pub reserved_length_truncation_rate: f64,
    pub cap_ignored_count: usize,
    pub max_tokens_exceeded_count: usize,
    pub findings: Vec<StarvationFinding>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct LoadFinding {
    pub provider: Option<String>,
    #[serde(default)]
    pub max_tokens_exceeded: bool,
    pub completion_tokens: Option<u64>,
    pub probe_id: usize,
    pub ok: bool,
    pub failure_kind: Option<String>,
    pub detail: String,
    pub output_chars: usize,
    pub finish_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoadProbeReport {
    #[serde(default)]
    pub max_tokens_exceeded_count: usize,
    pub healthy: bool,
    pub total_probes: usize,
    pub passed_probes: usize,
    pub failure_rate: f64,
    pub findings: Vec<LoadFinding>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombinedProbeReport {
    pub healthy: bool,
    pub key_order: Option<KeyOrderProbeReport>,
    pub starvation: Option<StarvationProbeReport>,
    pub load: Option<LoadProbeReport>,
}

/// Execute key-order, starvation, and concurrent load probes sequentially against `config`.
pub async fn run_all_probes(config: &ProbeConfig) -> Result<CombinedProbeReport, ProbeError> {
    starvation::validate_budget(config)?;
    let key_order = run_key_order_probe(config).await?;
    let starvation = run_starvation_probe(config).await?;
    let load = run_load_probe(config).await?;
    let healthy = key_order.healthy && starvation.healthy && load.healthy;
    Ok(CombinedProbeReport {
        healthy,
        key_order: Some(key_order),
        starvation: Some(starvation),
        load: Some(load),
    })
}
