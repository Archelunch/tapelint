use std::collections::HashSet;
use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::http::{
    build_http_client, chat_completions_url, post_chat_completion, round4,
    uses_max_completion_tokens,
};
use crate::{KeyOrderFinding, KeyOrderProbeReport, ProbeConfig, ProbeError, ProviderBreakdown};

pub const DEFAULT_TOP_KEY_ORDER: &[&str] = &["steps", "final_answer"];
pub const DEFAULT_NESTED_KEY_ORDER: &[&str] = &["step", "rule", "before", "op", "delta", "after"];
const MAX_TRAILING_WHITESPACE: usize = 200;

fn placeholder_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:placeholder|noop|dummy|todo|tbd|stub)\b")
            .expect("valid placeholder regex")
    })
}

fn is_dummy_zero_delta_rule(rule: &str) -> bool {
    matches!(
        rule.trim().to_ascii_lowercase().as_str(),
        "placeholder"
            | "noop"
            | "no-op"
            | "start"
            | "init"
            | "initial"
            | "none"
            | "n/a"
            | "dummy"
            | "tbd"
            | ""
    )
}

fn is_sorted_keys(keys: &[String]) -> bool {
    keys.windows(2).all(|w| w[0] <= w[1])
}

/// Declared key-order expectations extracted from a JSON Schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaOrderExpectations {
    pub top_level_order: Vec<String>,
    pub nested_field: Option<String>,
    pub nested_order: Vec<String>,
}

/// Build the built-in 4-step causal ledger JSON Schema whose declared key order
/// intentionally differs from alphabetical order at both top-level and nested levels.
pub fn build_key_order_canary_schema() -> Value {
    let mut nested_props = Map::new();
    nested_props.insert("step".to_string(), json!({"type": "integer"}));
    nested_props.insert("rule".to_string(), json!({"type": "string"}));
    nested_props.insert("before".to_string(), json!({"type": "integer"}));
    nested_props.insert(
        "op".to_string(),
        json!({"type": "string", "enum": ["+", "-"]}),
    );
    nested_props.insert(
        "delta".to_string(),
        json!({"type": "integer", "minimum": 0}),
    );
    nested_props.insert("after".to_string(), json!({"type": "integer"}));

    let mut item_schema = Map::new();
    item_schema.insert("type".to_string(), json!("object"));
    item_schema.insert("properties".to_string(), Value::Object(nested_props));
    item_schema.insert("required".to_string(), json!(DEFAULT_NESTED_KEY_ORDER));
    item_schema.insert("additionalProperties".to_string(), json!(false));

    let mut steps_prop = Map::new();
    steps_prop.insert("type".to_string(), json!("array"));
    steps_prop.insert(
        "description".to_string(),
        json!("One causal step per transaction E1..E4 in order."),
    );
    steps_prop.insert("items".to_string(), Value::Object(item_schema));

    let mut final_prop = Map::new();
    final_prop.insert("type".to_string(), json!("integer"));
    final_prop.insert(
        "description".to_string(),
        json!("Exact integer balance after E4."),
    );

    let mut top_props = Map::new();
    top_props.insert("steps".to_string(), Value::Object(steps_prop));
    top_props.insert("final_answer".to_string(), Value::Object(final_prop));

    let mut root = Map::new();
    root.insert("type".to_string(), json!("object"));
    root.insert("properties".to_string(), Value::Object(top_props));
    root.insert("required".to_string(), json!(DEFAULT_TOP_KEY_ORDER));
    root.insert("additionalProperties".to_string(), json!(false));
    Value::Object(root)
}

/// Vary the starting balance between repetitions.
pub fn build_key_order_probe_messages(probe_id: usize) -> Value {
    let start = 200 + (probe_id * 7) % 50;
    json!([
        {
            "role": "system",
            "content": "Apply each policy rule in order for E1..E4. Emit exact non-empty causal steps (keys: step, rule, before, op, delta, after) in `steps`, then emit `final_answer`."
        },
        {
            "role": "user",
            "content": format!(
                "Probe #{}. Starting balance: {}.\n\
                 Rule: deposits >= 70 add a +10 vip_bonus; all other events apply base amount.\n\
                 E1: deposit 45\n\
                 E2: service fee 20\n\
                 E3: deposit 80\n\
                 E4: payout 35\n\
                 Return the JSON object with `steps` first and `final_answer` last.",
                probe_id + 1,
                start
            )
        }
    ])
}

fn unwrap_nullable_branch(schema: &Value) -> &Value {
    for combiner in ["anyOf", "oneOf"] {
        if let Some(arr) = schema.get(combiner).and_then(|v| v.as_array())
            && let Some(non_null) = arr
                .iter()
                .find(|branch| branch.get("type").and_then(|t| t.as_str()) != Some("null"))
        {
            return non_null;
        }
    }
    schema
}

pub(crate) fn resolve_ref<'a>(mut node: &'a Value, root: &'a Value) -> &'a Value {
    let mut seen = HashSet::new();
    loop {
        node = unwrap_nullable_branch(node);
        let Some(reference) = node.get("$ref").and_then(Value::as_str) else {
            return node;
        };
        let Some(pointer) = reference.strip_prefix('#') else {
            return node;
        };
        if !seen.insert(pointer) {
            return node;
        }
        let Some(target) = root.pointer(pointer) else {
            return node;
        };
        node = target;
    }
}

/// Extract declared top-level key order and first nested object/array-item object key order
/// from any JSON Schema.
pub fn extract_schema_order_expectations(
    schema: &Value,
) -> Result<SchemaOrderExpectations, ProbeError> {
    let props = resolve_ref(schema, schema)
        .get("properties")
        .and_then(|v| v.as_object())
        .filter(|m| !m.is_empty())
        .ok_or_else(|| {
            ProbeError::InvalidSchema(
                "custom probe schema must be a JSON Schema object with non-empty 'properties'"
                    .to_string(),
            )
        })?;

    let top_level_order: Vec<String> = props.keys().cloned().collect();
    let mut nested_field: Option<String> = None;
    let mut nested_order: Vec<String> = Vec::new();

    for (key, raw_prop) in props {
        let prop = resolve_ref(raw_prop, schema);
        let candidate = if prop.get("type").and_then(|t| t.as_str()) == Some("array") {
            prop.get("items").map(|it| resolve_ref(it, schema))
        } else if prop.get("type").and_then(|t| t.as_str()) == Some("object")
            || prop.get("properties").is_some()
        {
            Some(prop)
        } else {
            None
        };

        if let Some(obj) = candidate
            && let Some(nprops) = obj.get("properties").and_then(|p| p.as_object())
            && nprops.len() >= 2
        {
            nested_field = Some(key.clone());
            nested_order = nprops.keys().cloned().collect();
            break;
        }
    }

    Ok(SchemaOrderExpectations {
        top_level_order,
        nested_field,
        nested_order,
    })
}

fn is_numeric_zero(val: &Value) -> bool {
    match val {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i == 0
            } else if let Some(u) = n.as_u64() {
                u == 0
            } else if let Some(f) = n.as_f64() {
                f == 0.0
            } else {
                false
            }
        }
        _ => false,
    }
}

fn numeric_as_f64(val: &Value) -> Option<f64> {
    match val {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

/// Inspect a raw chat completion reply for wire key reordering, silent alphabetical sorting,
/// placeholder fabrication, zero-delta dummy steps, fences, whitespace loops, and truncation.
#[allow(clippy::too_many_arguments)]
pub fn inspect_key_order_reply(
    probe_id: usize,
    raw_content: Option<&str>,
    finish_reason: Option<String>,
    provider: Option<String>,
    expected_top_order: &[String],
    nested_field: Option<&str>,
    expected_nested_order: &[String],
    expect_nonzero_deltas: bool,
) -> KeyOrderFinding {
    let empty_finding = |kinds: Vec<String>, detail: String, chars: usize| KeyOrderFinding {
        completion_tokens: None,
        probe_id,
        ok: false,
        failure_kinds: kinds,
        detail,
        top_level_reordered: false,
        top_level_alphabetical: false,
        nested_reordered: false,
        nested_alphabetical: false,
        placeholder_detected: false,
        zero_delta_dummy_detected: false,
        observed_top_keys: Vec::new(),
        observed_nested_keys: None,
        output_chars: chars,
        finish_reason: finish_reason.clone(),
        provider: provider.clone(),
    };

    let Some(raw) = raw_content else {
        return empty_finding(
            vec!["empty_content".to_string()],
            "Empty or null content.".to_string(),
            0,
        );
    };
    if raw.trim().is_empty() {
        return empty_finding(
            vec!["empty_content".to_string()],
            "Empty or whitespace-only content.".to_string(),
            raw.len(),
        );
    }

    let trailing_ws = raw.len().saturating_sub(raw.trim_end().len());
    if trailing_ws > MAX_TRAILING_WHITESPACE {
        return empty_finding(
            vec!["whitespace_loop".to_string()],
            format!("Detected {trailing_ws} trailing whitespace chars (FSM stall/loop signature)."),
            raw.len(),
        );
    }

    let stripped = raw.trim();
    if stripped.starts_with("```") {
        return empty_finding(
            vec!["silent_200_fenced".to_string()],
            "Model returned markdown-fenced output instead of raw JSON.".to_string(),
            raw.len(),
        );
    }

    let parsed: Value = match serde_json::from_str(stripped) {
        Ok(v) => v,
        Err(err) => {
            let mut kinds = Vec::new();
            if finish_reason.as_deref() == Some("length") {
                kinds.push("truncated".to_string());
            }
            kinds.push("invalid_json".to_string());
            return empty_finding(kinds, format!("Invalid JSON ({err})"), raw.len());
        }
    };

    let Some(top_map) = parsed.as_object().filter(|m| !m.is_empty()) else {
        return empty_finding(
            vec!["invalid_json".to_string()],
            "Expected non-empty JSON object.".to_string(),
            raw.len(),
        );
    };

    let observed_top: Vec<String> = top_map.keys().cloned().collect();
    let mut failure_kinds: Vec<String> = Vec::new();
    let mut details: Vec<String> = Vec::new();

    if finish_reason.as_deref() == Some("length") {
        failure_kinds.push("truncated".to_string());
        details.push("completion hit token cap (finish_reason=length)".to_string());
    }

    let missing_top: Vec<String> = expected_top_order
        .iter()
        .filter(|k| !top_map.contains_key(k.as_str()))
        .cloned()
        .collect();
    if !missing_top.is_empty() {
        failure_kinds.push("missing_keys".to_string());
        details.push(format!("missing top-level keys {missing_top:?}"));
    }

    let mut top_reordered = false;
    let mut top_alpha = false;
    let expected_top_set: HashSet<&str> = expected_top_order.iter().map(String::as_str).collect();
    let filtered_top: Vec<String> = observed_top
        .iter()
        .filter(|k| expected_top_set.contains(k.as_str()))
        .cloned()
        .collect();

    if missing_top.is_empty() && filtered_top != expected_top_order {
        top_reordered = true;
        if is_sorted_keys(&observed_top) && !is_sorted_keys(expected_top_order) {
            top_alpha = true;
            failure_kinds.push("top_level_alphabetical_sort".to_string());
            details.push(format!(
                "top-level keys sorted alphabetically: {observed_top:?}"
            ));
        } else {
            failure_kinds.push("top_level_key_reordered".to_string());
            details.push(format!(
                "top-level keys reordered: got {observed_top:?}, expected {expected_top_order:?}"
            ));
        }
    }

    let mut nested_reordered = false;
    let mut nested_alpha = false;
    let mut placeholder_detected = false;
    let mut zero_delta_dummy = false;
    let mut observed_nested: Option<Vec<String>> = None;

    if let Some(nfield) = nested_field.filter(|s| !s.is_empty())
        && !expected_nested_order.is_empty()
        && let Some(nested_val) = top_map.get(nfield)
    {
        let mut nested_items: Vec<&Map<String, Value>> = Vec::new();
        match nested_val {
            Value::Array(arr) => {
                for el in arr {
                    if let Some(obj) = el.as_object() {
                        nested_items.push(obj);
                    }
                }
                if nested_items.is_empty() {
                    failure_kinds.push("empty_nested_steps".to_string());
                    details.push(format!("nested array '{nfield}' is empty"));
                }
            }
            Value::Object(obj) => {
                nested_items.push(obj);
            }
            _ => {
                failure_kinds.push("invalid_nested_type".to_string());
                details.push(format!("nested field '{nfield}' expected array or object"));
            }
        }

        let expected_nested_set: HashSet<&str> =
            expected_nested_order.iter().map(String::as_str).collect();
        let mut missing_nested_seen: HashSet<String> = HashSet::new();
        let mut zero_delta_count = 0usize;
        let mut zero_state_change_count = 0usize;

        for item in &nested_items {
            let item_keys: Vec<String> = item.keys().cloned().collect();
            if observed_nested.is_none() {
                observed_nested = Some(item_keys.clone());
            }

            for req_k in expected_nested_order {
                if !item.contains_key(req_k.as_str()) {
                    missing_nested_seen.insert(req_k.clone());
                }
            }

            let filtered_nested: Vec<String> = item_keys
                .iter()
                .filter(|k| expected_nested_set.contains(k.as_str()))
                .cloned()
                .collect();
            let filtered_expected: Vec<String> = expected_nested_order
                .iter()
                .filter(|k| filtered_nested.iter().any(|fk| fk == *k))
                .cloned()
                .collect();

            if filtered_nested.len() >= 2 && filtered_nested != filtered_expected {
                nested_reordered = true;
                observed_nested = Some(item_keys.clone());
                if is_sorted_keys(&item_keys) && !is_sorted_keys(expected_nested_order) {
                    nested_alpha = true;
                }
            }

            for val in item.values() {
                if let Some(s) = val.as_str()
                    && placeholder_regex().is_match(s)
                {
                    placeholder_detected = true;
                }
            }

            if let Some(delta_val) = item.get("delta")
                && is_numeric_zero(delta_val)
            {
                zero_delta_count += 1;
                let rule_str = item
                    .get("rule")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                if expect_nonzero_deltas && is_dummy_zero_delta_rule(rule_str) {
                    zero_delta_dummy = true;
                }
            }

            if let (Some(bef), Some(aft)) = (
                item.get("before").and_then(numeric_as_f64),
                item.get("after").and_then(numeric_as_f64),
            ) && (bef - aft).abs() < f64::EPSILON
            {
                zero_state_change_count += 1;
            }
        }

        if expect_nonzero_deltas
            && !nested_items.is_empty()
            && (zero_delta_count == nested_items.len()
                || zero_state_change_count == nested_items.len())
        {
            zero_delta_dummy = true;
        }

        if !missing_nested_seen.is_empty() {
            let ordered_missing: Vec<String> = expected_nested_order
                .iter()
                .filter(|k| missing_nested_seen.contains(*k))
                .cloned()
                .collect();
            failure_kinds.push("missing_nested_keys".to_string());
            details.push(format!(
                "nested '{nfield}[]' missing expected keys: {ordered_missing:?}"
            ));
        }

        if nested_alpha {
            failure_kinds.push("nested_alphabetical_sort".to_string());
            details.push(format!(
                "nested '{nfield}[]' keys sorted alphabetically: {:?}",
                observed_nested.as_deref().unwrap_or(&[])
            ));
        } else if nested_reordered {
            failure_kinds.push("nested_key_reordered".to_string());
            details.push(format!(
                "nested '{nfield}[]' keys reordered: got {:?}, expected {expected_nested_order:?}",
                observed_nested.as_deref().unwrap_or(&[])
            ));
        }

        if placeholder_detected {
            failure_kinds.push("placeholder_fabrication".to_string());
            details.push(format!(
                "placeholder audit-log string detected in '{nfield}'"
            ));
        }
        if zero_delta_dummy {
            failure_kinds.push("zero_delta_dummy_step".to_string());
            details.push(format!(
                "zero-delta dummy audit step detected in '{nfield}'"
            ));
        }
    }

    let ok = failure_kinds.is_empty();
    KeyOrderFinding {
        completion_tokens: None,
        probe_id,
        ok,
        failure_kinds,
        detail: if ok {
            "ok".to_string()
        } else {
            details.join("; ")
        },
        top_level_reordered: top_reordered,
        top_level_alphabetical: top_alpha,
        nested_reordered,
        nested_alphabetical: nested_alpha,
        placeholder_detected,
        zero_delta_dummy_detected: zero_delta_dummy,
        observed_top_keys: observed_top,
        observed_nested_keys: observed_nested,
        output_chars: raw.len(),
        finish_reason,
        provider,
    }
}

/// Run the live key-order and placeholder fabrication canary across `config.reps` requests.
pub async fn run_key_order_probe(config: &ProbeConfig) -> Result<KeyOrderProbeReport, ProbeError> {
    let endpoint = chat_completions_url(config)?;
    let client = build_http_client(&endpoint, config)?;

    let (use_custom_schema, active_schema, expectations) = match &config.schema {
        Some(custom) => {
            let exp = extract_schema_order_expectations(custom)?;
            (true, custom.clone(), exp)
        }
        None => (
            false,
            build_key_order_canary_schema(),
            SchemaOrderExpectations {
                top_level_order: DEFAULT_TOP_KEY_ORDER
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
                nested_field: Some("steps".to_string()),
                nested_order: DEFAULT_NESTED_KEY_ORDER
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            },
        ),
    };

    let schema_name = active_schema
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("key_order_canary")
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
    let semaphore = Arc::new(Semaphore::new(config.concurrency.max(1).min(config.reps)));
    let mut handles = Vec::with_capacity(config.reps);

    for probe_id in 0..config.reps {
        let permit_sem = Arc::clone(&semaphore);
        let client = client.clone();
        let endpoint = endpoint.clone();
        let model = config.model.clone();
        let resp_fmt = resp_fmt.clone();
        let extra_body = config.extra_body.clone();
        let max_tokens = config.max_tokens;
        let temperature = config.temperature;
        let expectations = expectations.clone();

        handles.push(tokio::spawn(async move {
            let _permit = permit_sem.acquire_owned().await.expect("semaphore open");

            let messages = if use_custom_schema {
                let nested_clause = match &expectations.nested_field {
                    Some(nf) => format!(
                        " and nested '{}' key order {:?}.",
                        nf, expectations.nested_order
                    ),
                    None => ".".to_string(),
                };
                json!([
                    {
                        "role": "system",
                        "content": format!(
                            "Produce one realistic, fully populated JSON object matching the schema. \
                             Preserve declared top-level key order {:?}{}",
                            expectations.top_level_order, nested_clause
                        )
                    },
                    {
                        "role": "user",
                        "content": format!(
                            "Custom schema key-order canary probe #{}. Return valid JSON only.",
                            probe_id + 1
                        )
                    }
                ])
            } else {
                build_key_order_probe_messages(probe_id)
            };

            let mut body_map = Map::new();
            body_map.insert("model".to_string(), json!(model));
            body_map.insert("messages".to_string(), messages);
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
                    let mut finding = inspect_key_order_reply(
                        probe_id,
                        resp.content.as_deref(),
                        resp.finish_reason,
                        resp.provider,
                        &expectations.top_level_order,
                        expectations.nested_field.as_deref(),
                        &expectations.nested_order,
                        !use_custom_schema,
                    );
                    finding.completion_tokens = resp.completion_tokens;
                    if let Some(message) = crate::http::overshoot(resp.completion_tokens, max_tokens) {
                        finding.detail = if finding.ok {
                            message
                        } else {
                            format!("{}; {message}", finding.detail)
                        };
                        finding.ok = false;
                        finding.failure_kinds.push("max_tokens_exceeded".into());
                    }
                    finding
                }
                Err(err_msg) => KeyOrderFinding {
                    completion_tokens: None,
                    probe_id,
                    ok: false,
                    failure_kinds: vec!["transport_error".to_string()],
                    detail: err_msg,
                    top_level_reordered: false,
                    top_level_alphabetical: false,
                    nested_reordered: false,
                    nested_alphabetical: false,
                    placeholder_detected: false,
                    zero_delta_dummy_detected: false,
                    observed_top_keys: Vec::new(),
                    observed_nested_keys: None,
                    output_chars: 0,
                    finish_reason: None,
                    provider: None,
                },
            }
        }));
    }

    let mut findings = Vec::with_capacity(config.reps);
    for handle in handles {
        let finding = handle
            .await
            .map_err(|e| ProbeError::Http(format!("probe task panicked: {e}")))?;
        findings.push(finding);
    }
    findings.sort_by_key(|f| f.probe_id);

    let reps = findings.len();
    let passed_reps = findings.iter().filter(|f| f.ok).count();
    let top_reordered = findings.iter().filter(|f| f.top_level_reordered).count();
    let nested_reordered = findings.iter().filter(|f| f.nested_reordered).count();
    let alpha_sorted = findings
        .iter()
        .filter(|f| f.top_level_alphabetical || f.nested_alphabetical)
        .count();
    let placeholders = findings
        .iter()
        .filter(|f| f.placeholder_detected || f.zero_delta_dummy_detected)
        .count();

    let mut provider_breakdown: IndexMap<String, ProviderBreakdown> = IndexMap::new();
    for f in &findings {
        if let Some(prov) = &f.provider {
            let entry = provider_breakdown
                .entry(prov.clone())
                .or_insert(ProviderBreakdown {
                    total: 0,
                    reordered: 0,
                    alphabetical: 0,
                    placeholder: 0,
                });
            entry.total += 1;
            if f.top_level_reordered || f.nested_reordered {
                entry.reordered += 1;
            }
            if f.top_level_alphabetical || f.nested_alphabetical {
                entry.alphabetical += 1;
            }
            if f.placeholder_detected || f.zero_delta_dummy_detected {
                entry.placeholder += 1;
            }
        }
    }

    let denom = reps.max(1) as f64;
    Ok(KeyOrderProbeReport {
        max_tokens_exceeded_count: findings
            .iter()
            .filter(|f| f.failure_kinds.iter().any(|k| k == "max_tokens_exceeded"))
            .count(),
        healthy: passed_reps == reps,
        reps,
        passed_reps,
        failure_rate: round4((reps - passed_reps) as f64 / denom),
        top_level_reorder_rate: round4(top_reordered as f64 / denom),
        nested_reorder_rate: round4(nested_reordered as f64 / denom),
        alphabetical_sort_rate: round4(alpha_sorted as f64 / denom),
        placeholder_rate: round4(placeholders as f64 / denom),
        provider_breakdown,
        findings,
    })
}
