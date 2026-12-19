use std::collections::HashSet;

use serde_json::{Map, Value};
use thiserror::Error;

use crate::config::TapelintConfig;
use crate::model::{SchemaField, norm_key};
use crate::rules::{collect_causal_pairs, find_causal_inversions};

#[derive(Debug, Error)]
pub enum FixError {
    #[error("failed to parse JSON Schema for autofix: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone)]
pub struct FixResult {
    pub changed: bool,
    pub fixed_json: String,
    pub edits: Vec<String>,
}

/// Assign causal bucket rank so inputs/operands precede intermediate deltas and outputs/verdicts.
fn causal_bucket(key: &str, pairs: &[(HashSet<String>, HashSet<String>)]) -> u8 {
    let norm = norm_key(key);
    if matches!(
        norm.as_str(),
        "step"
            | "step_id"
            | "step_num"
            | "step_number"
            | "index"
            | "idx"
            | "id"
            | "event"
            | "event_id"
    ) {
        return 0;
    }
    if matches!(
        norm.as_str(),
        "rule" | "applied_rule" | "rule_applied" | "policy_rule" | "condition" | "conditions"
    ) {
        return 1;
    }
    let is_input = pairs.iter().any(|(ins, _)| ins.contains(&norm));
    let is_output = pairs.iter().any(|(_, outs)| outs.contains(&norm));

    if matches!(
        norm.as_str(),
        "before" | "prev" | "previous" | "initial" | "lhs"
    ) {
        return 2;
    }
    if matches!(norm.as_str(), "op" | "operator" | "operation") {
        return 3;
    }
    if matches!(norm.as_str(), "rhs" | "delta" | "change" | "net_delta") {
        return 4;
    }
    if is_input && !is_output {
        return 2;
    }
    if is_output && !is_input {
        return 6;
    }
    if is_input && is_output {
        return 4;
    }
    // Neutral / rationale fields stay in bucket 5 (between inputs and final outputs, or keep original)
    5
}

fn props_to_fields(props: &Map<String, Value>) -> Vec<SchemaField> {
    props
        .keys()
        .enumerate()
        .map(|(i, k)| SchemaField::new(k.clone(), "unknown", i))
        .collect()
}

fn reorder_object_node(
    node: &mut Value,
    path: &str,
    pairs: &[(HashSet<String>, HashSet<String>)],
    edits: &mut Vec<String>,
) -> bool {
    let Some(obj) = node.as_object_mut() else {
        return false;
    };
    let mut changed = false;

    if let Some(props_val) = obj.get_mut("properties")
        && let Some(props) = props_val.as_object_mut()
    {
        let fields = props_to_fields(props);
        let inversions = find_causal_inversions(&fields, pairs);
        if !inversions.is_empty() {
            let old_keys: Vec<String> = props.keys().cloned().collect();
            let mut indexed: Vec<(usize, String, u8)> = old_keys
                .iter()
                .enumerate()
                .map(|(i, k)| (i, k.clone(), causal_bucket(k, pairs)))
                .collect();
            indexed.sort_by_key(|(orig_idx, _, bucket)| (*bucket, *orig_idx));
            let new_keys: Vec<String> = indexed.into_iter().map(|(_, k, _)| k).collect();

            if new_keys != old_keys {
                let mut reordered = Map::new();
                for k in &new_keys {
                    if let Some(v) = props.remove(k) {
                        reordered.insert(k.clone(), v);
                    }
                }
                *props = reordered;
                edits.push(format!("reordered {path}: {old_keys:?} -> {new_keys:?}"));
                changed = true;

                // Keep `required` array aligned with the new `properties` order.
                if let Some(req_val) = obj.get_mut("required")
                    && let Some(req_arr) = req_val.as_array_mut()
                {
                    let req_set: HashSet<String> = req_arr
                        .iter()
                        .filter_map(|v| v.as_str().map(ToString::to_string))
                        .collect();
                    let mut new_req: Vec<Value> = new_keys
                        .iter()
                        .filter(|k| req_set.contains(*k))
                        .map(|k| Value::String(k.clone()))
                        .collect();
                    for v in req_arr.iter() {
                        if let Some(s) = v.as_str()
                            && !new_keys.iter().any(|k| k == s)
                        {
                            new_req.push(Value::String(s.to_string()));
                        }
                    }
                    *req_arr = new_req;
                }
            }
        }
    }

    // Recurse into child property schemas
    if let Some(props_val) = obj.get_mut("properties")
        && let Some(props) = props_val.as_object_mut()
    {
        for (k, v) in props.iter_mut() {
            let child_path = if path == "$" {
                k.clone()
            } else {
                format!("{path}.{k}")
            };
            if reorder_object_node(v, &child_path, pairs, edits) {
                changed = true;
            }
        }
    }

    // Recurse into array `items`
    if let Some(items) = obj.get_mut("items") {
        let items_path = format!("{path}[]");
        if reorder_object_node(items, &items_path, pairs, edits) {
            changed = true;
        }
    }

    // Recurse into `$defs` and `definitions`
    for def_key in ["$defs", "definitions"] {
        if let Some(defs_val) = obj.get_mut(def_key)
            && let Some(defs) = defs_val.as_object_mut()
        {
            for (k, v) in defs.iter_mut() {
                let def_path = format!("{def_key}.{k}");
                if reorder_object_node(v, &def_path, pairs, edits) {
                    changed = true;
                }
            }
        }
    }

    changed
}

/// Safely reorder causally inverted object `properties` (and `required`) in a JSON Schema file
/// while preserving all other keys and values.
pub fn fix_json_schema_order(
    raw_json: &str,
    config: &TapelintConfig,
) -> Result<FixResult, FixError> {
    let mut root: Value = serde_json::from_str(raw_json)?;
    let pairs = collect_causal_pairs(config);
    let mut edits = Vec::new();
    let changed = reorder_object_node(&mut root, "$", &pairs, &mut edits);
    let fixed_json = if changed {
        let mut s = serde_json::to_string_pretty(&root)?;
        s.push('\n');
        s
    } else {
        raw_json.to_string()
    };
    Ok(FixResult {
        changed,
        fixed_json,
        edits,
    })
}
