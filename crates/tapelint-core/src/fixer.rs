use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};
use thiserror::Error;

use crate::config::TapelintConfig;
use crate::model::norm_key;
use crate::rules::{CausalPair, collect_causal_pairs};

#[derive(Debug, Error)]
pub enum FixError {
    #[error("cannot safely rewrite JSON containing duplicate object keys")]
    DuplicateKeys,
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
fn causal_bucket(key: &str, pairs: &[CausalPair]) -> u8 {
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

/// Shared by JSON and AST editors. Only change a layout when a real edge is
/// inverted. Buckets choose between ready fields, never override dependencies.
pub struct CausalOrder {
    pairs: Cow<'static, [CausalPair]>,
}

impl CausalOrder {
    pub fn new(config: &TapelintConfig) -> Self {
        Self {
            pairs: collect_causal_pairs(config),
        }
    }

    /// Source indices in destination order. Ambiguous names and cycles are unsafe to fix.
    pub fn permutation(&self, keys: &[String]) -> Option<Vec<usize>> {
        let names: Vec<_> = keys.iter().map(|key| norm_key(key)).collect();
        if names.iter().collect::<HashSet<_>>().len() != keys.len() {
            return None;
        }
        let mut edges = vec![Vec::new(); keys.len()];
        let mut incoming = vec![0; keys.len()];
        let mut inverted = false;
        for (inputs, outputs) in self.pairs.iter() {
            for (i, name) in names
                .iter()
                .enumerate()
                .filter(|(_, n)| inputs.contains(*n))
            {
                if outputs.contains(name) {
                    return None;
                }
                for (j, _) in names
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| outputs.contains(*n))
                {
                    edges[i].push(j);
                    incoming[j] += 1;
                    inverted |= i > j;
                }
            }
        }
        if !inverted {
            return None;
        }

        let mut ready = std::collections::BinaryHeap::new();
        let priority = |i: usize| std::cmp::Reverse((causal_bucket(&keys[i], &self.pairs), i));
        for (i, &count) in incoming.iter().enumerate() {
            if count == 0 {
                ready.push(priority(i));
            }
        }
        let mut order = Vec::with_capacity(keys.len());
        while let Some(std::cmp::Reverse((_, i))) = ready.pop() {
            order.push(i);
            for &j in &edges[i] {
                incoming[j] -= 1;
                if incoming[j] == 0 {
                    ready.push(priority(j));
                }
            }
        }
        (order.len() == keys.len()).then_some(order)
    }
}

fn reorder_object_node(
    node: &mut Value,
    path: &str,
    order: &CausalOrder,
    edits: &mut Vec<String>,
) -> bool {
    let Some(obj) = node.as_object_mut() else {
        return false;
    };
    let mut changed = false;

    if let Some(props_val) = obj.get_mut("properties")
        && let Some(props) = props_val.as_object_mut()
    {
        let old_keys: Vec<_> = props.keys().cloned().collect();
        if let Some(indices) = order.permutation(&old_keys) {
            let new_keys: Vec<_> = indices.into_iter().map(|i| old_keys[i].clone()).collect();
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
                let ranks: HashMap<_, _> = new_keys
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (k.as_str(), i))
                    .collect();
                req_arr.sort_by_cached_key(|v| {
                    v.as_str()
                        .and_then(|k| ranks.get(k))
                        .copied()
                        .unwrap_or(usize::MAX)
                });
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
            if reorder_object_node(v, &child_path, order, edits) {
                changed = true;
            }
        }
    }

    // Recurse into array `items`
    if let Some(items) = obj.get_mut("items") {
        let items_path = format!("{path}[]");
        if reorder_object_node(items, &items_path, order, edits) {
            changed = true;
        }
    }

    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = obj.get_mut(key).and_then(Value::as_array_mut) {
            for (i, branch) in branches.iter_mut().enumerate() {
                changed |= reorder_object_node(branch, &format!("{path}.{key}[{i}]"), order, edits);
            }
        }
    }

    // Recurse into `$defs` and `definitions`
    for def_key in ["$defs", "definitions"] {
        if let Some(defs_val) = obj.get_mut(def_key)
            && let Some(defs) = defs_val.as_object_mut()
        {
            for (k, v) in defs.iter_mut() {
                let def_path = format!("{def_key}.{k}");
                if reorder_object_node(v, &def_path, order, edits) {
                    changed = true;
                }
            }
        }
    }

    changed
}

/// Opening quote offsets of object keys, in source order. Call on parsed JSON
/// so a quote followed by a colon is unambiguously an object key.
pub fn json_key_offsets(src: &str) -> Vec<usize> {
    let mut offsets = Vec::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        let start = i;
        i += 1;
        while i < bytes.len() {
            let c = bytes[i];
            i += 1;
            if c == b'\\' {
                i += 1;
            } else if c == b'"' {
                break;
            }
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if bytes.get(i) == Some(&b':') {
            offsets.push(start);
        }
    }
    offsets
}

/// Safely reorder causally inverted object `properties` (and `required`) in a JSON Schema file
/// while preserving all other keys and values.
pub fn fix_json_schema_order(
    raw_json: &str,
    config: &TapelintConfig,
) -> Result<FixResult, FixError> {
    let mut root: Value = serde_json::from_str(raw_json)?;
    let order = CausalOrder::new(config);
    let mut edits = Vec::new();
    let schema = match root
        .get_mut("json_schema")
        .and_then(|s| s.get_mut("schema"))
    {
        Some(inner) => inner,
        None => &mut root,
    };
    let changed = reorder_object_node(schema, "$", &order, &mut edits);
    let fixed_json = if changed {
        let mut s = serde_json::to_string_pretty(&root)?;
        // A map silently drops duplicates during parsing. A permutation may
        // change order and whitespace, but never the number of keys.
        if json_key_offsets(raw_json).len() != json_key_offsets(&s).len() {
            return Err(FixError::DuplicateKeys);
        }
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
