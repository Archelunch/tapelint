use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use serde_json::{Map, Value};
use tapelint_core::{FieldRole, SchemaDocument, SchemaField, SourceSpan, infer_role};

use crate::ParseError;
use crate::span::LineIndex;

const CONSTRAINT_KEYS: &[&str] = &[
    "maxLength",
    "minLength",
    "pattern",
    "maxItems",
    "minItems",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
];

fn infer_type_expr(prop: &Value) -> String {
    let Some(obj) = prop.as_object() else {
        return "unknown".to_string();
    };
    if obj.contains_key("enum") {
        return "literal".to_string();
    }
    if let Some(branches) = obj.get("anyOf").and_then(|v| v.as_array()) {
        let types: Vec<String> = branches.iter().map(infer_type_expr).collect();
        let non_null: Vec<&String> = types.iter().filter(|t| t.as_str() != "null").collect();
        let has_null = types.iter().any(|t| t == "null");
        if has_null && non_null.len() == 1 {
            return format!("optional[{}]", non_null[0]);
        }
        return format!("union[{}]", types.join("|"));
    }
    if let Some(t) = obj.get("type").and_then(|v| v.as_str()) {
        return match t {
            "string" => "str".to_string(),
            "integer" => "int".to_string(),
            "number" => "float".to_string(),
            "boolean" => "bool".to_string(),
            "null" => "null".to_string(),
            "array" => {
                if let Some(items) = obj.get("items") {
                    format!("list[{}]", infer_type_expr(items))
                } else {
                    "list".to_string()
                }
            }
            "object" => "object".to_string(),
            other => other.to_string(),
        };
    }
    if obj.contains_key("$ref") {
        return "object".to_string();
    }
    "unknown".to_string()
}

fn unwrap_nullable(prop: &Value) -> &Value {
    let Some(obj) = prop.as_object() else {
        return prop;
    };
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = obj.get(key).and_then(|v| v.as_array()) {
            let non_null: Vec<&Value> = branches
                .iter()
                .filter(|b| {
                    b.as_object()
                        .and_then(|o| o.get("type"))
                        .and_then(|t| t.as_str())
                        != Some("null")
                })
                .collect();
            let has_null = branches.iter().any(|b| {
                b.as_object()
                    .and_then(|o| o.get("type"))
                    .and_then(|t| t.as_str())
                    == Some("null")
            });
            if has_null && non_null.len() == 1 {
                return non_null[0];
            }
        }
    }
    prop
}

fn resolve_ref<'a>(
    prop: &'a Value,
    defs: &'a Map<String, Value>,
    seen_refs: &HashSet<String>,
) -> (&'a Value, HashSet<String>, bool) {
    let mut cur = unwrap_nullable(prop);
    let mut refs = seen_refs.clone();
    while let Some(ref_str) = cur
        .as_object()
        .and_then(|o| o.get("$ref"))
        .and_then(|v| v.as_str())
    {
        if refs.contains(ref_str) {
            return (cur, refs, true);
        }
        let ref_key = ref_str.rsplit('/').next().unwrap_or(ref_str);
        let Some(target) = defs.get(ref_key) else {
            break;
        };
        refs.insert(ref_str.to_string());
        cur = unwrap_nullable(target);
    }
    (cur, refs, false)
}

fn extract_constraints(
    prop: &Value,
    defs: &Map<String, Value>,
    seen_refs: &HashSet<String>,
) -> IndexMap<String, Value> {
    let mut out = IndexMap::new();
    let (resolved, _, is_cycle) = resolve_ref(prop, defs, seen_refs);
    if !is_cycle
        && !std::ptr::eq(resolved, prop)
        && let Some(obj) = resolved.as_object()
    {
        for k in CONSTRAINT_KEYS {
            if let Some(v) = obj.get(*k) {
                out.insert((*k).to_string(), v.clone());
            }
        }
    }
    if let Some(obj) = prop.as_object() {
        for k in CONSTRAINT_KEYS {
            if let Some(v) = obj.get(*k) {
                out.insert((*k).to_string(), v.clone());
            }
        }
    }
    out
}

fn extract_nested_properties<'a>(
    prop: &'a Value,
    defs: &'a Map<String, Value>,
    seen_refs: &HashSet<String>,
) -> (Option<&'a Map<String, Value>>, bool, HashSet<String>) {
    let (resolved, next_refs, is_cycle) = resolve_ref(prop, defs, seen_refs);
    if is_cycle {
        return (None, false, next_refs);
    }
    let Some(obj) = resolved.as_object() else {
        return (None, false, next_refs);
    };
    if obj.get("type").and_then(|v| v.as_str()) == Some("array")
        && let Some(items) = obj.get("items")
    {
        let (item_node, item_refs, item_cycle) = resolve_ref(items, defs, &next_refs);
        if !item_cycle
            && let Some(props) = item_node
                .as_object()
                .and_then(|o| o.get("properties"))
                .and_then(|v| v.as_object())
        {
            return (Some(props), true, item_refs);
        }
        return (None, false, item_refs);
    }
    if let Some(props) = obj.get("properties").and_then(|v| v.as_object()) {
        return (Some(props), false, next_refs);
    }
    (None, false, next_refs)
}

/// Scan raw JSON text for `"key":` occurrences so we can report accurate `file:line:col` spans.
fn collect_json_key_spans(src: &str, file: Option<&str>) -> HashMap<String, Vec<SourceSpan>> {
    let idx = LineIndex::new(src);
    let mut map: HashMap<String, Vec<SourceSpan>> = HashMap::new();
    let bytes = src.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            let start = i;
            i += 1;
            let mut key = String::new();
            let mut escaped = false;
            while i < bytes.len() {
                let c = bytes[i];
                if escaped {
                    key.push(c as char);
                    escaped = false;
                } else if c == b'\\' {
                    escaped = true;
                } else if c == b'"' {
                    i += 1;
                    break;
                } else {
                    key.push(c as char);
                }
                i += 1;
            }
            // Skip whitespace and check if followed by `:`
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b':' {
                map.entry(key).or_default().push(idx.span(file, start));
            }
        } else {
            i += 1;
        }
    }
    map
}

fn build_fields_from_properties(
    props: &Map<String, Value>,
    defs: &Map<String, Value>,
    seen_refs: &HashSet<String>,
    key_spans: &HashMap<String, Vec<SourceSpan>>,
    key_cursors: &mut HashMap<String, usize>,
) -> Vec<SchemaField> {
    let mut fields = Vec::with_capacity(props.len());
    for (idx, (fname, prop)) in props.iter().enumerate() {
        let explicit_role = prop
            .as_object()
            .and_then(|o| o.get("x-role"))
            .and_then(|v| v.as_str());
        let type_expr = infer_type_expr(prop);
        let (nested_props, nested_is_array, next_refs) =
            extract_nested_properties(prop, defs, seen_refs);
        let children = if let Some(nprops) = nested_props {
            build_fields_from_properties(nprops, defs, &next_refs, key_spans, key_cursors)
        } else {
            Vec::new()
        };
        let description = prop
            .as_object()
            .and_then(|o| o.get("description"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let span = key_spans.get(fname).and_then(|spans| {
            let cursor = key_cursors.entry(fname.clone()).or_insert(0);
            let s = spans.get(*cursor).or_else(|| spans.first()).cloned();
            *cursor += 1;
            s
        });

        fields.push(SchemaField {
            name: fname.clone(),
            type_expr: type_expr.clone(),
            description,
            role: infer_role(fname, explicit_role, &type_expr),
            position: idx,
            constraints: extract_constraints(prop, defs, seen_refs),
            children,
            nested_is_array,
            span,
        });
    }
    fields
}

fn parse_step_list_doc(
    steps: &[Value],
    target_fields: Option<&[Value]>,
    name: String,
    instructions: String,
    file: Option<&str>,
) -> SchemaDocument {
    let mut fields = Vec::new();
    for (idx, step) in steps.iter().enumerate() {
        let Some(obj) = step.as_object() else {
            continue;
        };
        let Some(fname) = obj.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let type_expr = obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("str")
            .to_ascii_lowercase();
        let description = obj
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut constraints = IndexMap::new();
        if let Some(cmap) = obj.get("constraints").and_then(|v| v.as_object()) {
            for (k, v) in cmap {
                constraints.insert(k.clone(), v.clone());
            }
        }
        fields.push(SchemaField {
            name: fname.to_string(),
            type_expr,
            description,
            role: FieldRole::Auxiliary,
            position: idx,
            constraints,
            children: Vec::new(),
            nested_is_array: false,
            span: file.map(|f| SourceSpan {
                file: Some(f.to_string()),
                line: 1,
                col: 1,
            }),
        });
    }
    if let Some(targets) = target_fields {
        let offset = fields.len();
        for (j, target) in targets.iter().enumerate() {
            let Some(obj) = target.as_object() else {
                continue;
            };
            let Some(fname) = obj.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let type_expr = obj
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("str")
                .to_ascii_lowercase();
            let description = obj
                .get("description")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            fields.push(SchemaField {
                name: fname.to_string(),
                type_expr,
                description,
                role: FieldRole::Target,
                position: offset + j,
                constraints: IndexMap::new(),
                children: Vec::new(),
                nested_is_array: false,
                span: file.map(|f| SourceSpan {
                    file: Some(f.to_string()),
                    line: 1,
                    col: 1,
                }),
            });
        }
    }
    SchemaDocument {
        name,
        fields,
        instructions,
        file: file.map(ToString::to_string),
        span: file.map(|f| SourceSpan {
            file: Some(f.to_string()),
            line: 1,
            col: 1,
        }),
        raw_json_schema: None,
    }
}

/// Parse a JSON Schema (or SPS step-spec JSON) string into one `SchemaDocument` preserving key order.
pub fn parse_json_schema_str(
    src: &str,
    file: Option<&str>,
    default_name: &str,
    extra_instructions: &str,
) -> Result<Vec<SchemaDocument>, ParseError> {
    let value: Value = serde_json::from_str(src).map_err(|e| ParseError::Json {
        file: file.unwrap_or("<memory>").to_string(),
        message: e.to_string(),
    })?;

    // Unwrap OpenAI `response_format` envelopes (`{ "type": "json_schema", "json_schema": { "name": ..., "schema": ... } }`)
    let effective = if let Some(inner) = value
        .as_object()
        .and_then(|o| o.get("json_schema"))
        .and_then(|v| v.as_object())
        .and_then(|js| js.get("schema"))
    {
        inner
    } else {
        &value
    };

    if let Some(arr) = effective.as_array() {
        return Ok(vec![parse_step_list_doc(
            arr,
            None,
            default_name.to_string(),
            extra_instructions.to_string(),
            file,
        )]);
    }

    let Some(obj) = effective.as_object() else {
        return Ok(Vec::new());
    };

    if let Some(steps) = obj.get("steps").and_then(|v| v.as_array())
        && !obj.contains_key("properties")
    {
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(default_name)
            .to_string();
        let instr = if extra_instructions.is_empty() {
            obj.get("instructions")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        } else {
            extra_instructions.to_string()
        };
        return Ok(vec![parse_step_list_doc(
            steps,
            obj.get("target_fields")
                .and_then(|v| v.as_array())
                .map(Vec::as_slice),
            name,
            instr,
            file,
        )]);
    }

    let Some(props) = obj.get("properties").and_then(|v| v.as_object()) else {
        // Non-schema JSON file (e.g. package.json, tsconfig.json) — skip cleanly.
        return Ok(Vec::new());
    };

    let defs = obj
        .get("$defs")
        .or_else(|| obj.get("definitions"))
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let key_spans = collect_json_key_spans(src, file);
    let mut key_cursors = HashMap::new();
    let fields =
        build_fields_from_properties(props, &defs, &HashSet::new(), &key_spans, &mut key_cursors);

    let name = obj
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(default_name)
        .to_string();
    let instructions = if !extra_instructions.is_empty() {
        extra_instructions.to_string()
    } else {
        obj.get("x-instructions")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string()
    };

    Ok(vec![SchemaDocument {
        name,
        fields,
        instructions,
        file: file.map(ToString::to_string),
        span: Some(SourceSpan {
            file: file.map(ToString::to_string),
            line: 1,
            col: 1,
        }),
        raw_json_schema: Some(effective.clone()),
    }])
}
