//! Pair captured conditions without returning prompts or provider payloads.
use super::{Attempt, Check, Value, fingerprint, json};
use std::collections::{HashMap, HashSet};

struct Capture {
    exact: String,
    without_provider: String,
    provider: Option<String>,
}
#[derive(Default)]
struct Arm {
    unobserved: usize,
    mismatched: usize,
    prompt_missing: usize,
    prompt_mismatch: usize,
    route_missing: usize,
    routes: HashSet<String>,
    conditions: HashMap<(String, u32), Capture>,
}
#[derive(Default)]
pub(super) struct Evidence(HashMap<String, Arm>);

pub(crate) fn prompt(body: &Value) -> Option<&str> {
    if let Some(text) = body["input"].as_str() {
        return Some(text);
    }
    if let Some(text) = body["prompt"].as_str() {
        return Some(text);
    }
    for key in ["messages", "input", "contents"] {
        if let Some(messages) = body[key].as_array() {
            let message = messages.last().filter(|m| m["role"] == "user")?;
            if let Some(text) = message["content"].as_str() {
                return Some(text);
            }
            let [part] = message["parts"]
                .as_array()
                .or_else(|| message["content"].as_array())?
                .as_slice()
            else {
                return None;
            };
            return part["text"].as_str();
        }
    }
    None
}

/// Remove routing labels without moving the other settings in the captured request.
pub(crate) fn remove_provider_labels(body: &mut Value) {
    if let Some(route) = body.get_mut("provider").and_then(Value::as_object_mut) {
        route.shift_remove("order");
        route.shift_remove("only");
    }
}

fn known(s: &Option<String>) -> bool {
    s.as_deref().is_some_and(|s| !s.trim().is_empty())
}

impl Evidence {
    pub fn observe(&mut self, t: &Value, a: &Attempt) {
        let arm = self.0.entry(a.variant.clone()).or_default();
        let mut body = a.request.clone().unwrap_or_default();
        if let Some(path) = crate::trace::schema_path(&body) {
            let wire = body.pointer_mut(path).unwrap().take();
            // Map equality discards property order.
            let observed = wire.to_string();
            let assigned = t["schema"].to_string();
            if observed != assigned {
                arm.mismatched += 1
            }
        } else {
            arm.unobserved += 1
        }
        match prompt(&body) {
            None => arm.prompt_missing += 1,
            Some(text) if t["prompt"] != text => arm.prompt_mismatch += 1,
            _ => (),
        }
        let routed = a.requested.is_some()
            || a.backend.as_deref() == Some("openrouter")
            || body.get("provider").is_some();
        if !known(&a.model)
            || !known(&a.reported_model)
            || !(known(&a.destination) || known(&a.provider))
            || (routed && !known(&a.provider))
            || a.transport.as_deref() == Some("route_mismatch")
        {
            arm.route_missing += 1;
        }
        arm.routes.insert(fingerprint(&json!([
            a.destination,
            a.backend,
            a.provider,
            a.requested,
            a.model,
            a.reported_model,
            a.revision,
            a.quantization,
            a.template
        ])));
        let settings = json!([
            a.destination,
            a.backend,
            a.model,
            a.reported_model,
            a.revision,
            a.quantization,
            a.template,
            a.limit,
            a.cap,
            a.setting
        ]);
        let exact = fingerprint(&json!([body, settings, a.provider, a.requested]));
        remove_provider_labels(&mut body);
        let without_provider = fingerprint(&json!([body, settings]));
        arm.conditions.insert(
            (t["id"].as_str().unwrap().to_owned(), a.replicate),
            Capture {
                exact,
                without_provider,
                provider: a.provider.clone(),
            },
        );
    }

    pub fn annotate(&self, comparisons: &mut Value, other: Option<&Self>, checks: &[Check]) {
        let empty = Arm::default();
        for pair in comparisons.as_array_mut().unwrap() {
            let arm_name = |key: &str| {
                pair["schema_variant"]
                    .as_str()
                    .unwrap_or_else(|| pair[key].as_str().unwrap())
            };
            let base = self.0.get(arm_name("baseline")).unwrap_or(&empty);
            let candidate = other
                .unwrap_or(self)
                .0
                .get(arm_name("variant"))
                .unwrap_or(&empty);
            let mut changed = 0;
            let mut provider_only = 0;
            let mut matched = 0;
            for (id, before) in &base.conditions {
                let Some(after) = candidate.conditions.get(id) else {
                    continue;
                };
                matched += 1;
                changed += usize::from(after.exact != before.exact);
                provider_only += usize::from(
                    known(&before.provider)
                        && known(&after.provider)
                        && before.provider != after.provider
                        && before.without_provider == after.without_provider,
                );
            }
            let unknown = base.unobserved + candidate.unobserved;
            let mismatch = base.mismatched + candidate.mismatched;
            let prompt_missing = base.prompt_missing + candidate.prompt_missing;
            let prompt_mismatch = base.prompt_mismatch + candidate.prompt_mismatch;
            let route_missing = base.route_missing + candidate.route_missing;
            let mixed = base.routes.len() > 1 || candidate.routes.len() > 1;
            let evidence_gap = if mismatch > 0 {
                Some("request_schema_mismatch")
            } else if unknown > 0 {
                Some("unobserved_request_schema")
            } else if prompt_mismatch > 0 {
                Some("request_prompt_mismatch")
            } else if prompt_missing > 0 {
                Some("unobserved_request_prompt")
            } else if other.is_none() && changed > 0 {
                Some("conditions_changed")
            } else if route_missing > 0 {
                Some("route_unverified")
            } else if mixed {
                Some("mixed_routes")
            } else if matched == 0 {
                Some("no_matched_receipts")
            } else {
                None
            };
            let scope = if evidence_gap.is_some() {
                "unverified"
            } else if other.is_none() {
                "schema"
            } else if changed == 0 {
                "same_configuration"
            } else if provider_only == matched {
                "provider"
            } else {
                "whole_run"
            };
            pair["scope"] = json!(scope);
            pair["evidence"] = json!({"schema_unobserved":unknown,"schema_mismatch":mismatch,"conditions_changed":changed,
              "prompt_unobserved":prompt_missing,"prompt_mismatch":prompt_mismatch,"route_unverified":route_missing,
              "mixed_routes":mixed,"provider_only":provider_only,"matched":matched});
            let fixed = checks
                .iter()
                .filter(|c| c.independent())
                .map(Check::name)
                .collect::<Vec<_>>();
            pair["correctness_checks"] = json!(fixed);
            let reason = if fixed.is_empty() {
                Some("no_independent_check")
            } else if pair["reason"] == "identical_schemas" {
                Some("identical_schemas")
            } else if let Some(gap) = evidence_gap {
                Some(gap)
            } else if scope == "same_configuration" {
                Some("same_configuration")
            } else {
                None
            };
            if let Some(reason) = reason {
                pair["recommendation"] = json!("inconclusive");
                pair["reason"] = json!(reason);
            }
        }
    }
}
