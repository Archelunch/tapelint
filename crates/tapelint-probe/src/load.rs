use std::sync::{Arc, OnceLock};

use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::http::{
    build_http_client, chat_completions_url, post_chat_completion, round4,
    uses_max_completion_tokens,
};
use crate::{LoadFinding, LoadProbeReport, ProbeConfig, ProbeError};

pub const DEFAULT_LOAD_EXPECTED_KEYS: &[&str] = &["event_log", "final_total"];
const MIN_HEALTHY_CHARS: usize = 40;
const MAX_TRAILING_WHITESPACE: usize = 200;

fn junk_key_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"^[\s/{}\[\](),.:;"'\\-]*$"#).expect("valid junk key regex"))
}

/// Build a realistic 12-event warehouse ledger payload (~350 tokens) to catch load-only FSM bugs.
pub fn build_realistic_load_messages(probe_id: usize) -> Value {
    let mut events = Vec::with_capacity(12);
    for i in 1..=12 {
        let wh = (i + probe_id) % 3 + 1;
        let recv = (i * 3 + probe_id) % 9 + 2;
        let sku = (i + probe_id) % 4 + 1;
        let ship = (i + probe_id) % 3 + 1;
        events.push(format!(
            "E{i}: warehouse W{wh} receives {recv} units of item SKU-{sku} and ships {ship} units."
        ));
    }
    json!([
        {
            "role": "system",
            "content": "Return ONLY a valid JSON object with keys 'event_log' (list of strings, one line per event showing before/delta/after) and 'final_total' (integer)."
        },
        {
            "role": "user",
            "content": format!(
                "Probe #{probe_id}. Start total at 10. Process all 12 events sequentially:\n{}\nCompute 'event_log' and 'final_total'.",
                events.join("\n")
            )
        }
    ])
}

/// Inspect a raw HTTP 200 completion for silent guided-decoding corruption signatures:
/// empty content, whitespace loops, markdown fences, junk keys (`""`, `"/"`), truncation,
/// missing keys, or collapsed short output.
pub fn inspect_load_reply(
    probe_id: usize,
    raw_content: Option<&str>,
    finish_reason: Option<String>,
    expected_keys: &[String],
) -> LoadFinding {
    let Some(raw) = raw_content else {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("empty_content".to_string()),
            detail: "Empty or null content".to_string(),
            output_chars: 0,
            finish_reason,
            ..Default::default()
        };
    };
    if raw.trim().is_empty() {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("empty_content".to_string()),
            detail: "Empty or whitespace-only content".to_string(),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    let trailing_ws = raw.len().saturating_sub(raw.trim_end().len());
    if trailing_ws > MAX_TRAILING_WHITESPACE {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("whitespace_loop".to_string()),
            detail: format!(
                "Detected {trailing_ws} trailing whitespace chars (FSM stall/loop signature)."
            ),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    let stripped = raw.trim();
    if stripped.starts_with("```") {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("silent_200_fenced".to_string()),
            detail: "Model returned markdown-fenced output instead of raw JSON (possible silent guided fallback).".to_string(),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    let parsed: Value = match serde_json::from_str(stripped) {
        Ok(v) => v,
        Err(err) => {
            let kind = if finish_reason.as_deref() == Some("length") {
                "truncated"
            } else if stripped.len() < MIN_HEALTHY_CHARS {
                "collapsed_garbage"
            } else {
                "invalid_json"
            };
            return LoadFinding {
                probe_id,
                ok: false,
                failure_kind: Some(kind.to_string()),
                detail: format!("Invalid JSON ({err}) len={}", stripped.len()),
                output_chars: raw.len(),
                finish_reason,
                ..Default::default()
            };
        }
    };

    let Some(obj) = parsed.as_object().filter(|m| !m.is_empty()) else {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("degenerate_object".to_string()),
            detail: format!("Expected non-empty JSON object, len={}", stripped.len()),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    };

    for key in obj.keys() {
        if junk_key_regex().is_match(key) {
            return LoadFinding {
                probe_id,
                ok: false,
                failure_kind: Some("junk_key".to_string()),
                detail: format!(
                    "Degenerate JSON key {key:?} (guided-decoding corruption signature)."
                ),
                output_chars: raw.len(),
                finish_reason,
                ..Default::default()
            };
        }
    }

    let missing: Vec<&String> = expected_keys
        .iter()
        .filter(|k| !obj.contains_key(k.as_str()))
        .collect();
    if !missing.is_empty() {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("missing_keys".to_string()),
            detail: format!("Missing expected keys: {missing:?}"),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    if finish_reason.as_deref() == Some("length") {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("truncated".to_string()),
            detail: "Completion hit token limit (finish_reason=length).".to_string(),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    if stripped.len() < MIN_HEALTHY_CHARS {
        return LoadFinding {
            probe_id,
            ok: false,
            failure_kind: Some("collapsed_output".to_string()),
            detail: format!(
                "Suspiciously short JSON ({} < {MIN_HEALTHY_CHARS} chars).",
                stripped.len()
            ),
            output_chars: raw.len(),
            finish_reason,
            ..Default::default()
        };
    }

    LoadFinding {
        probe_id,
        ok: true,
        failure_kind: None,
        detail: "ok".to_string(),
        output_chars: raw.len(),
        finish_reason,
        ..Default::default()
    }
}

/// Execute concurrent realistic multi-field probes to detect guided-decoding FSM corruption.
pub async fn run_load_probe(config: &ProbeConfig) -> Result<LoadProbeReport, ProbeError> {
    let endpoint = chat_completions_url(config)?;
    let client = build_http_client(&endpoint, config)?;

    let (resp_fmt, expected_keys) = match &config.schema {
        Some(custom) => {
            let props = crate::key_order::resolve_ref(custom, custom)
                .get("properties")
                .and_then(|v| v.as_object())
                .filter(|m| !m.is_empty())
                .ok_or_else(|| {
                    ProbeError::InvalidSchema(
                        "custom load schema must have non-empty 'properties'".to_string(),
                    )
                })?;
            let keys: Vec<String> = props.keys().cloned().collect();
            let title = custom
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("load_canary");
            let rf = json!({
                "type": "json_schema",
                "json_schema": {
                    "name": title,
                    "strict": true,
                    "schema": custom,
                }
            });
            (rf, keys)
        }
        None => (
            json!({"type": "json_object"}),
            DEFAULT_LOAD_EXPECTED_KEYS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
        ),
    };

    let use_max_completion_tokens = uses_max_completion_tokens(&endpoint);
    let concurrency = config.concurrency.max(1).min(config.reps);
    let semaphore = Arc::new(Semaphore::new(concurrency));
    let mut handles = Vec::with_capacity(config.reps);

    for probe_id in 0..config.reps {
        let permit_sem = Arc::clone(&semaphore);
        let client = client.clone();
        let endpoint = endpoint.clone();
        let model = config.model.clone();
        let resp_fmt = resp_fmt.clone();
        let extra_body = config.extra_body.clone();
        let expected_keys = expected_keys.clone();
        let max_tokens = config.max_tokens;
        let temperature = config.temperature;

        handles.push(tokio::spawn(async move {
            let _permit = permit_sem.acquire_owned().await.expect("semaphore open");

            let mut body_map = Map::new();
            body_map.insert("model".to_string(), json!(model));
            body_map.insert(
                "messages".to_string(),
                build_realistic_load_messages(probe_id),
            );
            body_map.insert("temperature".to_string(), json!(temperature));
            body_map.insert("response_format".to_string(), resp_fmt);
            if use_max_completion_tokens {
                body_map.insert("max_completion_tokens".to_string(), json!(max_tokens));
            } else {
                body_map.insert("max_tokens".to_string(), json!(max_tokens));
                body_map.insert("seed".to_string(), json!(probe_id));
            }
            if let Some(extra) = extra_body {
                for (k, v) in extra {
                    body_map.insert(k, v);
                }
            }

            let body = Value::Object(body_map);
            match post_chat_completion(&client, &endpoint, &body).await {
                Ok(resp) => {
                    let mut finding = inspect_load_reply(
                        probe_id,
                        resp.content.as_deref(),
                        resp.finish_reason,
                        &expected_keys,
                    );
                    finding.completion_tokens = resp.completion_tokens;
                    finding.provider = resp.provider;
                    if let Some(message) =
                        crate::http::overshoot(resp.completion_tokens, max_tokens)
                    {
                        finding.detail = if finding.ok {
                            message
                        } else {
                            format!("{}; {message}", finding.detail)
                        };
                        finding.ok = false;
                        finding.max_tokens_exceeded = true;
                        finding
                            .failure_kind
                            .get_or_insert_with(|| "max_tokens_exceeded".into());
                    }
                    finding
                }
                Err(err_msg) => LoadFinding {
                    probe_id,
                    ok: false,
                    failure_kind: Some("transport_error".to_string()),
                    detail: err_msg,
                    output_chars: 0,
                    finish_reason: None,
                    ..Default::default()
                },
            }
        }));
    }

    let mut findings = Vec::with_capacity(config.reps);
    for handle in handles {
        let finding = handle
            .await
            .map_err(|e| ProbeError::Http(format!("load probe task panicked: {e}")))?;
        findings.push(finding);
    }
    findings.sort_by_key(|f| f.probe_id);

    let total_probes = findings.len();
    let passed_probes = findings.iter().filter(|f| f.ok).count();
    let denom = total_probes.max(1) as f64;

    Ok(LoadProbeReport {
        max_tokens_exceeded_count: findings.iter().filter(|f| f.max_tokens_exceeded).count(),
        healthy: passed_probes == total_probes,
        total_probes,
        passed_probes,
        failure_rate: round4((total_probes - passed_probes) as f64 / denom),
        findings,
    })
}
