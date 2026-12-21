//! Ordered evidence at each captured stage. Comparisons never infer who changed a field.
use crate::{Record, strict::changes};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Default, Clone, Debug, Serialize)]
pub struct Trace {
    pub missing: Vec<String>,
    pub first: Option<String>,
    pub changes: IndexMap<String, Vec<String>>,
    pub orders: IndexMap<String, Order>,
    pub basis: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct Order {
    pub requested: Vec<String>,
    pub observed: Vec<String>,
    pub pattern: String,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEvidence {
    pub requested: Vec<String>,
    pub observed: Vec<String>,
}
fn sorted(keys: &[String]) -> bool {
    keys.windows(2).all(|w| w[0] < w[1])
}
pub fn classify(requested: Vec<String>, observed: Vec<String>) -> Order {
    let requested_set: std::collections::HashSet<_> = requested.iter().collect();
    let observed_set: std::collections::HashSet<_> = observed.iter().collect();
    let pattern = if requested_set.len() != requested.len() || observed_set.len() != observed.len()
    {
        "duplicate"
    } else if requested_set != observed_set {
        "different_keys"
    } else if requested == observed {
        if sorted(&requested) {
            "ambiguous"
        } else {
            "preserved"
        }
    } else if sorted(&observed) {
        "alphabetical"
    } else {
        "other"
    };
    Order {
        requested,
        observed,
        pattern: pattern.into(),
    }
}
fn child(path: &str, key: &str) -> String {
    format!("{path}/{}", key.replace('~', "~0").replace('/', "~1"))
}
fn permutations(a: &Value, b: &Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            if x.len() == y.len() && x.keys().all(|k| y.contains_key(k)) && x.keys().ne(y.keys()) {
                out.push(path.into())
            }
            for (k, v) in x {
                if let Some(w) = y.get(k) {
                    permutations(v, w, &child(path, k), out)
                }
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                permutations(v, w, &format!("{path}/{i}"), out)
            }
        }
        _ => (),
    }
}
fn collect(root: &Value, s: &Value, v: &Value, path: &str, out: &mut IndexMap<String, Order>) {
    let s = s
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix('#'))
        .and_then(|p| root.pointer(p))
        .unwrap_or(s);
    match v {
        Value::Object(obj) => {
            if let Some(props) = s.get("properties").and_then(Value::as_object) {
                out.insert(
                    path.into(),
                    classify(
                        props.keys().cloned().collect(),
                        obj.keys().cloned().collect(),
                    ),
                );
                for (k, item) in obj {
                    if let Some(sub) = props.get(k) {
                        collect(root, sub, item, &child(path, k), out)
                    }
                }
            }
        }
        Value::Array(items) => {
            for (i, item) in items.iter().enumerate() {
                if let Some(sub) = s["prefixItems"].get(i).or_else(|| s.get("items")) {
                    collect(root, sub, item, &format!("{path}/{i}"), out)
                }
            }
        }
        _ => (),
    }
}
pub(crate) fn schema_path(request: &Value) -> Option<&'static str> {
    [
        "/response_format/json_schema/schema",
        "/text/format/schema",
        "/output_config/format/schema",
        "/generationConfig/responseJsonSchema",
        "/generationConfig/responseSchema",
    ]
    .into_iter()
    .find(|p| request.pointer(p).is_some())
    .or_else(|| {
        let [tool] = request.get("tools")?.as_array()?.as_slice() else {
            return None;
        };
        tool.pointer("/function/parameters")
            .map(|_| "/tools/0/function/parameters")
    })
}
pub fn request_schema(request: &Value) -> Option<&Value> {
    request.pointer(schema_path(request)?)
}
impl Trace {
    fn compare(&mut self, label: &str, left: &Value, right: &Value) {
        let mut paths = vec![];
        changes(left, right, "", &mut paths);
        permutations(left, right, "", &mut paths);
        self.note(label, paths);
    }
    fn note(&mut self, label: &str, paths: Vec<String>) {
        if !paths.is_empty() {
            self.first.get_or_insert_with(|| label.into());
            self.changes.insert(label.into(), paths);
        }
    }
    pub fn inspect(row: &Record, got: Option<&Value>, invalid: &[String]) -> Self {
        let a = &row.attempt;
        let request = a.request.as_ref().and_then(request_schema);
        let mut t = Self::default();
        for (name, value) in [
            ("source", a.source.as_ref()),
            ("rendered", a.rendered.as_ref()),
            ("request_schema", request),
            ("reply", got),
            ("application", a.application.as_ref()),
        ] {
            if value.is_none() {
                t.missing.push(name.into())
            }
        }
        if let (Some(x), Some(y)) = (&a.source, &a.rendered) {
            t.compare("source → rendered", x, y)
        }
        if let (Some(x), Some(y)) = (&a.rendered, request) {
            t.compare("rendered → request", x, y)
        } else if let (Some(x), Some(y)) = (&a.source, request) {
            t.compare("source → request (gap)", x, y)
        }
        if let Some(v) = got {
            let schema = request.unwrap_or(&row.case.schema);
            t.basis = if request.is_some() { "request" } else { "case" }.into();
            collect(schema, schema, v, "", &mut t.orders);
            let mut paths: Vec<String> = t
                .orders
                .iter()
                .filter(|(_, o)| !matches!(&*o.pattern, "ambiguous" | "preserved"))
                .map(|(p, _)| p.clone())
                .collect();
            for pointer in invalid {
                if !paths.contains(pointer) {
                    paths.push(pointer.clone())
                }
            }
            t.note(
                if request.is_some() {
                    "request → reply"
                } else {
                    "case → reply (gap)"
                },
                paths,
            );
            if let Some(app) = &a.application {
                t.compare("reply → application", v, app)
            }
        } else if !a.key_evidence.is_empty() {
            t.basis = "retained_keys".into();
            for (path, e) in &a.key_evidence {
                t.orders.insert(
                    path.clone(),
                    classify(e.requested.clone(), e.observed.clone()),
                );
            }
        } else {
            t.basis = "unknown".into()
        }
        t
    }
    pub fn verdict(&self) -> String {
        if self
            .orders
            .values()
            .any(|o| matches!(o.pattern.as_str(), "alphabetical" | "other"))
        {
            "fail"
        } else if self.orders.is_empty()
            || self
                .orders
                .values()
                .any(|o| !matches!(o.pattern.as_str(), "ambiguous" | "preserved"))
        {
            "unknown"
        } else {
            "pass"
        }
        .into()
    }
}
