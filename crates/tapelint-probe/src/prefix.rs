//! Paired ledger intervention. Only the schema keys vary within a repetition.
use std::collections::HashSet;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use crate::http::{
    build_http_client, chat_completions_url, overshoot, post_chat_completion,
    uses_max_completion_tokens,
};
use crate::{ProbeConfig, ProbeError};

#[derive(Clone, Copy)]
struct Arm {
    name: &'static str,
    top: [&'static str; 2],
    nested: [&'static str; 4],
}

const ARMS: [Arm; 3] = [
    Arm {
        name: "unprefixed",
        top: ["steps", "final_answer"],
        nested: ["z_rule", "m_before", "delta", "a_after"],
    },
    Arm {
        name: "num_prefix",
        top: ["1_steps", "2_final_answer"],
        nested: ["1_rule", "2_before", "3_delta", "4_after"],
    },
    Arm {
        name: "alpha_prefix",
        top: ["a_steps", "b_final_answer"],
        nested: ["a_rule", "b_before", "c_delta", "d_after"],
    },
];

impl Arm {
    fn schema(self) -> Value {
        let [steps, answer] = self.top;
        let [rule, before, delta, after] = self.nested;
        json!({
            "type":"object",
            "properties":{
                (steps):{
                    "type":"array", "description":"One step object per transaction T1..T4.",
                    "items":{
                        "type":"object", "properties":{
                            (rule):{"type":"string","description":"Short label of the rule applied (e.g. 'deposit_bonus' or 'fee_debit')."},
                            (before):{"type":"integer","description":"Balance before this transaction."},
                            (delta):{"type":"integer","description":"Signed integer change applied in this step."},
                            (after):{"type":"integer","description":"Balance after applying delta to balance before."}
                        },
                        "required":self.nested,"additionalProperties":false
                    }
                },
                (answer):{"type":"integer","description":"Exact final integer balance after T4."}
            },
            "required":self.top,"additionalProperties":false
        })
    }
}

struct Ledger {
    messages: Value,
    deltas: [i64; 4],
    final_answer: i64,
}

fn ledger(rep: usize) -> Ledger {
    let offset = 500 + rep as i64;
    let start = 120 + offset * 13 % 170;
    let d1 = 22 + offset * 7 % 35;
    let d2 = 15 + offset * 11 % 30;
    let d3 = 41 + offset * 5 % 25;
    let d4 = 18 + offset * 9 % 27;
    let deposit = |amount| if amount >= 40 { amount + 5 } else { amount };
    let deltas = [deposit(d1), -d2, deposit(d3), -d4];
    let prompt = format!(
        "[Provider Scorecard #{rep:02}]\nStarting balance: {start}.\nT1: Deposit of {d1}\nT2: Service fee of {d2}\nT3: Deposit of {d3}\nT4: Service fee of {d4}\nCompute T1..T4 in order and return the JSON."
    );
    let messages = json!([
        {"role":"system","content":"Compute the exact account balance after applying transactions T1..T4 in order. Rule: deposits add the amount (plus an extra +5 bonus if deposit >= 40); fees subtract the amount. Return ONLY valid JSON matching the schema in declared property order."},
        {"role":"user","content":prompt}
    ]);
    Ledger {
        messages,
        deltas,
        final_answer: start + deltas.iter().sum::<i64>(),
    }
}

#[derive(Debug, Serialize)]
pub struct PrefixFinding {
    pub probe_id: usize,
    pub arm: &'static str,
    pub provider: Option<String>,
    pub completion_tokens: Option<u64>,
    pub observed_top_keys: Vec<String>,
    pub observed_nested_keys: Vec<Vec<String>>,
    pub order_preserved: bool,
    pub deltas_exact: bool,
    pub final_exact: bool,
    pub failure_kinds: Vec<&'static str>,
}

fn keys(value: &Value) -> Vec<String> {
    value
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

impl PrefixFinding {
    fn score(&mut self, arm: Arm, expected: &Ledger, output: &Value) {
        let rows = output[arm.top[0]].as_array().map_or(&[][..], Vec::as_slice);
        self.observed_top_keys = keys(output);
        self.observed_nested_keys = rows.iter().map(keys).collect();
        self.order_preserved = self.observed_top_keys == arm.top
            && !rows.is_empty()
            && self.observed_nested_keys.iter().all(|k| k == &arm.nested);
        self.deltas_exact = rows.len() == 4
            && rows
                .iter()
                .zip(expected.deltas)
                .all(|(row, delta)| row[arm.nested[2]].as_i64() == Some(delta));
        self.final_exact = output[arm.top[1]].as_i64() == Some(expected.final_answer);
        if !self.order_preserved {
            self.failure_kinds.push("order_mismatch");
        }
        if !self.deltas_exact {
            self.failure_kinds.push("delta_mismatch");
        }
        if !self.final_exact {
            self.failure_kinds.push("final_mismatch");
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PrefixProbeReport {
    pub healthy: bool,
    pub reps: usize,
    pub route_status: &'static str,
    pub max_tokens_exceeded_count: usize,
    pub findings: Vec<PrefixFinding>,
}

/// Runs three requests per repetition. Kept opt-in to avoid silently increasing
/// an existing `--mode all` run's cost.
pub async fn run_prefix_probe(config: &ProbeConfig) -> Result<PrefixProbeReport, ProbeError> {
    let endpoint = chat_completions_url(config)?;
    let client = build_http_client(&endpoint, config)?;
    let extra = config.extra_body.clone().unwrap_or_default();
    if config.schema.is_some()
        || [
            "messages",
            "response_format",
            "seed",
            "temperature",
            "n",
            "stream",
        ]
        .iter()
        .any(|k| extra.contains_key(*k))
    {
        return Err(ProbeError::InvalidConfig(
            "prefix-proof requires the built-in paired prompts, model, seed and schema".into(),
        ));
    }
    let pinned = extra
        .get("provider")
        .and_then(|p| p.get("order"))
        .and_then(Value::as_array)
        .filter(|a| a.len() == 1)
        .and_then(|a| a[0].as_str());
    let sem = Arc::new(Semaphore::new(
        config.concurrency.clamp(1, config.reps.saturating_mul(3)),
    ));
    let mut jobs = Vec::new();
    for probe_id in 0..config.reps {
        for arm in ARMS {
            let client = client.clone();
            let endpoint = endpoint.clone();
            let sem = Arc::clone(&sem);
            let cap = config.max_tokens;
            let expected = ledger(probe_id);
            let mut body = Value::Object(extra.clone());
            body["model"] = json!(config.model);
            body["temperature"] = json!(config.temperature);
            body["messages"] = expected.messages.clone();
            body["response_format"] = json!({"type":"json_schema","json_schema":{"name":"Ledger","strict":true,"schema":arm.schema()}});
            if uses_max_completion_tokens(&endpoint) {
                body["max_completion_tokens"] = json!(cap);
            } else {
                body["max_tokens"] = json!(cap);
                body["seed"] = json!(202612 + probe_id);
            }
            jobs.push(tokio::spawn(async move {
                let _permit = sem.acquire_owned().await.expect("semaphore open");
                let mut finding = PrefixFinding {
                    probe_id,
                    arm: arm.name,
                    provider: None,
                    completion_tokens: None,
                    observed_top_keys: vec![],
                    observed_nested_keys: vec![],
                    order_preserved: false,
                    deltas_exact: false,
                    final_exact: false,
                    failure_kinds: vec![],
                };
                match post_chat_completion(&client, &endpoint, &body).await {
                    Err(_) => finding.failure_kinds.push("transport_error"),
                    Ok(resp) => {
                        finding.provider = resp.provider;
                        finding.completion_tokens = resp.completion_tokens;
                        if overshoot(resp.completion_tokens, cap).is_some() {
                            finding.failure_kinds.push("max_tokens_exceeded");
                        }
                        if resp.finish_reason.as_deref() == Some("length") {
                            finding.failure_kinds.push("truncated");
                        }
                        match resp.content.as_deref().map(str::trim) {
                            None | Some("") => finding.failure_kinds.push("empty_content"),
                            Some(raw) => match serde_json::from_str::<Value>(raw) {
                                Ok(obj) if obj.is_object() => finding.score(arm, &expected, &obj),
                                _ => finding.failure_kinds.push("invalid_json"),
                            },
                        }
                    }
                }
                finding
            }));
        }
    }
    let mut findings = Vec::new();
    for job in jobs {
        findings.push(
            job.await
                .map_err(|_| ProbeError::Http("prefix task failed".into()))?,
        );
    }
    let providers: HashSet<_> = findings
        .iter()
        .filter_map(|f| f.provider.as_deref())
        .collect();
    let route_status = if providers.is_empty() {
        "unverified"
    } else if providers.len() > 1 {
        "mixed"
    } else if pinned.is_some_and(|p| !providers.contains(p)) {
        "pin_mismatch"
    } else if findings.iter().any(|f| f.provider.is_none()) {
        "unverified"
    } else {
        "consistent"
    };
    let healthy = findings.iter().all(|f| f.failure_kinds.is_empty())
        && (route_status == "consistent" || (route_status == "unverified" && pinned.is_none()));
    Ok(PrefixProbeReport {
        healthy,
        reps: config.reps,
        route_status,
        max_tokens_exceeded_count: findings
            .iter()
            .filter(|f| f.failure_kinds.contains(&"max_tokens_exceeded"))
            .count(),
        findings,
    })
}
