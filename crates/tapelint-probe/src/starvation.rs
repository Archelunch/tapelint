use std::sync::Arc;

use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::http::{
    build_http_client, chat_completions_url, post_chat_completion, round4,
    uses_max_completion_tokens,
};
use crate::{ProbeConfig, ProbeError, StarvationFinding, StarvationProbeReport};

/// Grace tokens allowed above `reasoning_cap` for closing `</think>` / delimiter tokens.
const REASONING_CAP_GRACE_TOKENS: u64 = 32;

/// Build a strict JSON Schema for the hard reasoning-starvation probe.
pub fn build_starvation_probe_schema() -> Value {
    let mut step_props = Map::new();
    step_props.insert("step".to_string(), json!({"type": "integer"}));
    step_props.insert("state".to_string(), json!({"type": "string"}));
    step_props.insert("delta".to_string(), json!({"type": "integer"}));
    step_props.insert("running_total".to_string(), json!({"type": "integer"}));

    let mut step_item = Map::new();
    step_item.insert("type".to_string(), json!("object"));
    step_item.insert("properties".to_string(), Value::Object(step_props));
    step_item.insert(
        "required".to_string(),
        json!(["step", "state", "delta", "running_total"]),
    );
    step_item.insert("additionalProperties".to_string(), json!(false));

    let mut top_props = Map::new();
    top_props.insert(
        "steps".to_string(),
        json!({
            "type": "array",
            "items": Value::Object(step_item)
        }),
    );
    top_props.insert("final_answer".to_string(), json!({"type": "integer"}));

    let mut root = Map::new();
    root.insert("type".to_string(), json!("object"));
    root.insert("properties".to_string(), Value::Object(top_props));
    root.insert("required".to_string(), json!(["steps", "final_answer"]));
    root.insert("additionalProperties".to_string(), json!(false));
    Value::Object(root)
}

/// Build a multi-step workload for testing completion limits.
pub fn build_starvation_probe_messages(probe_id: usize) -> Value {
    let base = 137 + (probe_id * 11) % 43;
    let mod_target = 7 + (probe_id % 5);
    json!([
        {
            "role": "system",
            "content": "Solve the multi-step state machine carefully and return ONLY a valid JSON object matching the schema (`steps` followed by `final_answer`)."
        },
        {
            "role": "user",
            "content": format!(
                "Starvation Probe #{}.\n\
                 Start register R = {base}, flag F = 1.\n\
                 Execute 8 deterministic rounds k = 1..8:\n\
                 - If (R + k) mod {mod_target} == 0: flip F = -F, add delta = F * (3*k + 5) to R.\n\
                 - Else if R is even: add delta = F * (k*k - 2) to R.\n\
                 - Else: add delta = F * (2*k + 1) to R.\n\
                 Verify every round carefully before emitting `steps` (8 objects) and `final_answer`.",
                probe_id + 1
            )
        }
    ])
}

/// Inspect one starvation probe reply for truncation, empty content, cap ignoring,
/// and `max_tokens` overshoot bugs (such as returning 8,192 tokens when 2,048 was requested).
#[allow(clippy::too_many_arguments)]
pub fn inspect_starvation_reply(
    probe_id: usize,
    arm: &str,
    raw_content: Option<&str>,
    finish_reason: Option<String>,
    completion_tokens: Option<u64>,
    reasoning_tokens: Option<u64>,
    provider: Option<String>,
    max_tokens: u32,
    reasoning_cap: Option<u32>,
) -> StarvationFinding {
    let mut failure_kinds: Vec<String> = Vec::new();
    let mut details: Vec<String> = Vec::new();

    let output_chars = raw_content.map_or(0, |text| text.chars().count());
    let diagnosis = tapelint_eval::diagnosis::diagnose(&tapelint_eval::Attempt {
        raw: raw_content.map(str::to_owned),
        finish: finish_reason.clone(),
        output_tokens: completion_tokens,
        reasoning_tokens,
        limit: Some(max_tokens.into()),
        ..Default::default()
    });

    if finish_reason.as_deref() == Some("length") {
        failure_kinds.push("finish_reason_length".to_string());
        details.push("completion truncated at token limit (finish_reason=length)".to_string());
    }

    match raw_content.map(str::trim) {
        None => {
            failure_kinds.push("missing_content".to_string());
            details.push("answer text unavailable".to_string());
        }
        Some("") => {
            failure_kinds.push("empty_content".to_string());
            details.push("no visible content returned".to_string());
        }
        Some(stripped) => {
            if serde_json::from_str::<Value>(stripped).is_err() {
                failure_kinds.push("invalid_json".to_string());
                details.push("visible output is not valid JSON".to_string());
            }
        }
    }

    if let (Some(cap), Some(rtok)) = (reasoning_cap, reasoning_tokens)
        && rtok > u64::from(cap) + REASONING_CAP_GRACE_TOKENS
    {
        failure_kinds.push("cap_ignored".to_string());
        details.push(format!(
            "reasoning_tokens ({rtok}) exceeded reserve cap ({cap})"
        ));
    }

    if let Some(message) = crate::http::overshoot(completion_tokens, max_tokens) {
        failure_kinds.push("max_tokens_exceeded".to_string());
        details.push(message);
    }

    let ok = failure_kinds.is_empty();
    StarvationFinding {
        content_state: Some(diagnosis.content_state.into()),
        exhaustion: if diagnosis.possible_exhaustion {
            Some("possible".into())
        } else if diagnosis.symptom == "likely_exhaustion" {
            Some("likely".into())
        } else {
            None
        },
        probe_id,
        arm: arm.to_string(),
        ok,
        failure_kinds,
        detail: if ok {
            "ok".to_string()
        } else {
            details.join("; ")
        },
        finish_reason,
        completion_tokens,
        reasoning_tokens,
        output_chars,
        provider,
    }
}

pub(crate) fn validate_budget(config: &ProbeConfig) -> Result<(), ProbeError> {
    if config.extra_body.as_ref().is_some_and(|body| {
        ["reasoning", "thinking_token_budget", "reasoning_effort"]
            .iter()
            .any(|k| body.contains_key(*k))
    }) {
        return Err(ProbeError::InvalidConfig(
            "extra_body cannot override reasoning controls in starvation probes".into(),
        ));
    }
    if config.max_tokens <= config.reserve_tokens {
        return Err(ProbeError::InvalidConfig(format!(
            "max_tokens ({}) must be greater than reserve_tokens ({})",
            config.max_tokens, config.reserve_tokens
        )));
    }
    Ok(())
}

/// Compare shared `max_tokens` (`reasoning.effort = "high"`) against reserved
/// (`reasoning.max_tokens = max_tokens - reserve` and `thinking_token_budget = max_tokens - reserve`)
/// across `config.reps` hard probes.
pub async fn run_starvation_probe(
    config: &ProbeConfig,
) -> Result<StarvationProbeReport, ProbeError> {
    let endpoint = chat_completions_url(config)?;
    validate_budget(config)?;
    let client = build_http_client(&endpoint, config)?;
    let reasoning_cap = config.max_tokens - config.reserve_tokens;
    let active_schema = config
        .schema
        .clone()
        .unwrap_or_else(build_starvation_probe_schema);
    let schema_name = active_schema
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("starvation_probe")
        .to_string();

    let resp_fmt = json!({
        "type": "json_schema",
        "json_schema": {
            "name": schema_name,
            "strict": true,
            "schema": active_schema,
        }
    });

    let use_max_completion_tokens = uses_max_completion_tokens(&endpoint);
    let total_tasks = config.reps * 2;
    let semaphore = Arc::new(Semaphore::new(config.concurrency.max(1).min(total_tasks)));
    let mut handles = Vec::with_capacity(total_tasks);

    for probe_id in 0..config.reps {
        for arm in ["shared", "reserved"] {
            let permit_sem = Arc::clone(&semaphore);
            let client = client.clone();
            let endpoint = endpoint.clone();
            let model = config.model.clone();
            let resp_fmt = resp_fmt.clone();
            let extra_body = config.extra_body.clone();
            let max_tokens = config.max_tokens;
            let temperature = config.temperature;
            let arm_str = arm.to_string();
            let cap_opt = if arm == "reserved" {
                Some(reasoning_cap)
            } else {
                None
            };

            handles.push(tokio::spawn(async move {
                let _permit = permit_sem.acquire_owned().await.expect("semaphore open");

                let mut body_map = Map::new();
                body_map.insert("model".to_string(), json!(model));
                body_map.insert(
                    "messages".to_string(),
                    build_starvation_probe_messages(probe_id),
                );
                body_map.insert("temperature".to_string(), json!(temperature));
                body_map.insert("response_format".to_string(), resp_fmt);
                if use_max_completion_tokens {
                    body_map.insert("max_completion_tokens".to_string(), json!(max_tokens));
                } else {
                    body_map.insert("max_tokens".to_string(), json!(max_tokens));
                    body_map.insert("seed".to_string(), json!(probe_id));
                }

                if let Some(cap) = cap_opt {
                    body_map.insert("reasoning".to_string(), json!({ "max_tokens": cap }));
                    body_map.insert("thinking_token_budget".to_string(), json!(cap));
                } else {
                    body_map.insert("reasoning".to_string(), json!({ "effort": "high" }));
                }

                if let Some(extra) = extra_body {
                    for (k, v) in extra {
                        body_map.insert(k, v);
                    }
                }

                let body = Value::Object(body_map);
                match post_chat_completion(&client, &endpoint, &body).await {
                    Ok(resp) => {
                        let mut f = inspect_starvation_reply(
                            probe_id,
                            &arm_str,
                            resp.content.as_deref(),
                            resp.finish_reason,
                            resp.completion_tokens,
                            resp.reasoning_tokens,
                            resp.provider,
                            max_tokens,
                            cap_opt,
                        );
                        if let Some(state) = resp.content_state {
                            f.content_state = Some(state.into());
                            if matches!(state, "refused" | "unsupported") {
                                f.exhaustion = None;
                                f.ok = false;
                                f.failure_kinds.retain(|k| k != "missing_content");
                                f.failure_kinds.push(state.into());
                                f.detail = state.into();
                            }
                        }
                        f
                    }
                    Err(err_msg) => StarvationFinding {
                        content_state: None,
                        exhaustion: None,
                        probe_id,
                        arm: arm_str,
                        ok: false,
                        failure_kinds: vec!["transport_error".to_string()],
                        detail: err_msg,
                        finish_reason: None,
                        completion_tokens: None,
                        reasoning_tokens: None,
                        output_chars: 0,
                        provider: None,
                    },
                }
            }));
        }
    }

    let mut findings = Vec::with_capacity(total_tasks);
    for handle in handles {
        let finding = handle
            .await
            .map_err(|e| ProbeError::Http(format!("starvation task panicked: {e}")))?;
        findings.push(finding);
    }
    findings.sort_by(|a, b| a.probe_id.cmp(&b.probe_id).then(a.arm.cmp(&b.arm)));

    let reps = config.reps;
    let denom = reps.max(1) as f64;
    let shared_passed = findings
        .iter()
        .filter(|f| f.arm == "shared" && f.ok)
        .count();
    let reserved_passed = findings
        .iter()
        .filter(|f| f.arm == "reserved" && f.ok)
        .count();
    let shared_len_trunc = findings
        .iter()
        .filter(|f| {
            f.arm == "shared" && f.failure_kinds.iter().any(|k| k == "finish_reason_length")
        })
        .count();
    let reserved_len_trunc = findings
        .iter()
        .filter(|f| {
            f.arm == "reserved" && f.failure_kinds.iter().any(|k| k == "finish_reason_length")
        })
        .count();
    let cap_ignored_count = findings
        .iter()
        .filter(|f| f.failure_kinds.iter().any(|k| k == "cap_ignored"))
        .count();
    let max_tokens_exceeded_count = findings
        .iter()
        .filter(|f| f.failure_kinds.iter().any(|k| k == "max_tokens_exceeded"))
        .count();

    let healthy = shared_passed == reps
        && reserved_passed == reps
        && cap_ignored_count == 0
        && max_tokens_exceeded_count == 0;

    Ok(StarvationProbeReport {
        healthy,
        reps,
        shared_passed,
        reserved_passed,
        shared_length_truncation_rate: round4(shared_len_trunc as f64 / denom),
        reserved_length_truncation_rate: round4(reserved_len_trunc as f64 / denom),
        cap_ignored_count,
        max_tokens_exceeded_count,
        findings,
    })
}
