#![doc = include_str!("../README.md")]
pub mod audit;
pub mod diagnosis;
pub mod experiment;
mod strict;
pub mod study;
pub mod trace;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
pub use strict::parse;

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub version: u8,
    pub case: Case,
    pub attempt: Attempt,
}
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(d).map(Some)
}
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub id: String,
    #[serde(default)]
    pub input_ref: Option<String>,
    pub schema: Value,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expected: Option<Value>,
    #[serde(default)]
    pub targets: Vec<String>,
    #[serde(default)]
    pub balance: Option<String>,
}
#[derive(Deserialize, Serialize, Clone, Default, Debug)]
#[serde(default, deny_unknown_fields)]
pub struct Attempt {
    /// Frozen experiment assignment for a standalone Study export.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_key: Option<String>,
    pub variant: String,
    pub replicate: u32,
    pub index: u32,
    pub raw: Option<String>,
    /// Original content field when no string was captured.
    pub content_state: Option<String>,
    pub transport: Option<String>,
    pub http: Option<u16>,
    pub finish: Option<String>,
    pub model: Option<String>,
    pub destination: Option<String>,
    pub requested: Option<String>,
    pub provider: Option<String>,
    pub reported_model: Option<String>,
    pub backend: Option<String>,
    pub revision: Option<String>,
    pub quantization: Option<String>,
    pub template: Option<String>,
    pub date: Option<String>,
    pub setting: Option<String>,
    pub limit: Option<u64>,
    pub cap: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
    pub cost: Option<f64>,
    pub key_evidence: IndexMap<String, trace::KeyEvidence>,
    pub source: Option<Value>,
    pub rendered: Option<Value>,
    pub request: Option<Value>,
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub application: Option<Value>,
}
#[derive(Serialize, Clone, Debug)]
pub struct Report {
    #[serde(skip)]
    pub(crate) labeled: bool,
    pub version: u8,
    pub id: String,
    pub variant: String,
    pub replicate: u32,
    pub index: u32,
    pub delivery: String,
    pub parse: String,
    pub schema: String,
    pub target: String,
    pub full: String,
    pub balance: String,
    pub application: String,
    pub application_target: String,
    pub diagnosis: diagnosis::Diagnosis,
    pub trace: trace::Trace,
    pub order: String,
    pub diff: Vec<String>,
    pub invalid: Vec<String>,
    pub broken: Vec<String>,
    pub reason: Option<String>,
    pub checks: IndexMap<String, bool>,
}
impl Report {
    /// Register only results computed by trusted application code.
    pub fn check(&mut self, name: &str, version: u32, passed: bool) -> Result<(), &'static str> {
        let key = format!("{name}@{version}");
        if name.is_empty()
            || version == 0
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || self.checks.contains_key(&key)
        {
            return Err("invalid or duplicate check");
        }
        self.checks.insert(key, passed);
        Ok(())
    }
}
fn verdict(ok: bool) -> String {
    if ok { "pass" } else { "fail" }.into()
}
fn pointer(p: &str) -> bool {
    (p.is_empty() || p.starts_with('/')) && p.split('~').skip(1).all(|x| x.starts_with(['0', '1']))
}
fn local_refs(s: &Value) -> bool {
    match s {
        Value::Object(m) => m.iter().all(|(k, v)| match k.as_str() {
            "$ref" | "$dynamicRef" | "$recursiveRef" => {
                v.as_str().is_some_and(|r| r.starts_with('#'))
            }
            _ => local_refs(v),
        }),
        Value::Array(a) => a.iter().all(local_refs),
        _ => true,
    }
}
#[derive(Default)]
pub struct Evaluator {
    validators: IndexMap<String, jsonschema::Validator>,
}
impl Attempt {
    /// Validate captured request metadata and merge compatible request settings.
    pub fn apply_request(&mut self) -> Result<(), &'static str> {
        let Some(req) = &self.request else {
            return Ok(());
        };
        if req.as_object().is_some_and(|fields| {
            fields.keys().any(|key| {
                matches!(
                    key.to_ascii_lowercase().as_str(),
                    "headers"
                        | "authorization"
                        | "api_key"
                        | "api-key"
                        | "x-api-key"
                        | "access_token"
                        | "cookie"
                )
            })
        }) {
            return Err("remove credentials and headers before recording");
        }
        fn merge<T: serde::de::DeserializeOwned + PartialEq>(
            field: &mut Option<T>,
            value: &Value,
        ) -> Result<(), &'static str> {
            if !value.is_null() {
                let v = T::deserialize(value).map_err(|_| "invalid request setting")?;
                if field.as_ref().is_some_and(|prior| prior != &v) {
                    return Err("conflicting request and attempt settings");
                }
                *field = Some(v);
            }
            Ok(())
        }
        merge(&mut self.model, &req["model"])?;
        for field in ["max_completion_tokens", "max_tokens", "max_output_tokens"] {
            merge(&mut self.limit, &req[field])?;
        }
        merge(&mut self.setting, &req["reasoning_effort"])?;
        merge(&mut self.setting, &req["reasoning"]["effort"])?;
        merge(&mut self.cap, &req["reasoning"]["max_tokens"])?;
        Ok(())
    }
}
impl Record {
    pub fn read(text: &str) -> Result<Self, &'static str> {
        let value = parse(text)?;
        if value.get("slot").is_some() && value.get("key").is_some() {
            return Err("experiment receipts need the matching --config or --suite, or SDK config");
        }
        if value.get("batch").is_some() && value.get("event").is_some() {
            return Err("checkpoint needs the matching experiment and provider profiles");
        }
        let mut row: Self = serde_json::from_value(value).map_err(|_| "invalid record fields")?;
        row.attempt.apply_request()?;
        row.validate()?;
        Ok(row)
    }
    fn validate(&self) -> Result<(), &'static str> {
        if let Some(state) = self.attempt.content_state.as_deref()
            && (self.attempt.raw.is_some() || !matches!(state, "null" | "absent"))
        {
            return Err("invalid content provenance");
        }
        let c = &self.case;
        if self.version != 1 || c.id.is_empty() || c.id.len() > 256 {
            return Err("unsupported version or invalid case id");
        }
        if c.targets
            .iter()
            .chain(c.balance.iter())
            .any(|p| !pointer(p))
            || c.expected
                .as_ref()
                .is_some_and(|e| c.targets.iter().any(|p| e.pointer(p).is_none()))
        {
            return Err("invalid check pointer");
        }
        if self.attempt.raw.is_some() && !self.attempt.key_evidence.is_empty() {
            return Err("supply raw text or retained keys separately");
        }
        if self.attempt.cost.is_some_and(|x| !x.is_finite() || x < 0.) {
            return Err("invalid cost");
        }
        Ok(())
    }
}
impl Evaluator {
    pub fn evaluate(&mut self, text: &str) -> Result<Report, &'static str> {
        self.score(&Record::read(text)?)
    }
    fn validator(&mut self, schema: &Value) -> Result<&jsonschema::Validator, &'static str> {
        let key = schema.to_string();
        if !self.validators.contains_key(&key) {
            if !local_refs(schema) {
                return Err("only local schema references are allowed");
            }
            let v =
                jsonschema::draft202012::new(schema).map_err(|_| "invalid or unresolved schema")?;
            if self.validators.len() >= 32 {
                self.validators.shift_remove_index(0);
            }
            self.validators.insert(key.clone(), v);
        }
        Ok(&self.validators[&key])
    }
    pub fn score(&mut self, row: &Record) -> Result<Report, &'static str> {
        row.validate()?;
        let c = &row.case;
        let a = &row.attempt;
        let validator = self.validator(&c.schema)?;
        if c.expected.as_ref().is_some_and(|v| !validator.is_valid(v)) {
            return Err("reference fails schema");
        }
        let mut r = Report {
            labeled: c.expected.is_some(),
            version: 1,
            id: c.id.clone(),
            variant: a.variant.clone(),
            replicate: a.replicate,
            index: a.index,
            delivery: "unknown".into(),
            parse: "unknown".into(),
            schema: "unknown".into(),
            target: if c.targets.is_empty() {
                "not_applicable"
            } else {
                "unknown"
            }
            .into(),
            full: "unknown".into(),
            balance: if c.balance.is_some() {
                "unknown"
            } else {
                "not_applicable"
            }
            .into(),
            application: "unknown".into(),
            application_target: "unknown".into(),
            diagnosis: diagnosis::diagnose(a),
            trace: trace::Trace::inspect(row, None, &[]),
            order: "unknown".into(),
            diff: vec![],
            invalid: vec![],
            broken: vec![],
            reason: None,
            checks: IndexMap::new(),
        };
        if let (Some(app), Some(expected)) = (&a.application, &c.expected) {
            r.application = verdict(strict::equivalent(expected, app));
            if !c.targets.is_empty() {
                r.application_target = verdict(c.targets.iter().all(|p| {
                    app.pointer(p)
                        .zip(expected.pointer(p))
                        .is_some_and(|(a, b)| strict::equivalent(a, b))
                }))
            }
        }
        if a.http.is_some_and(|s| !(200..300).contains(&s))
            || a.transport.as_deref().is_some_and(|t| t != "ok")
        {
            r.delivery = "fail".into();
            return Ok(r);
        }
        let Some(raw) = &a.raw else { return Ok(r) };
        r.delivery =
            verdict(a.finish.as_deref().is_none_or(|s| s == "stop") && !raw.trim().is_empty());
        let got = match parse(raw) {
            Ok(v) => v,
            Err(msg) => {
                r.parse = "fail".into();
                r.reason = Some(msg.into());
                return Ok(r);
            }
        };
        r.parse = "pass".into();
        let invalid = |v: &jsonschema::Validator| {
            v.iter_errors(&got)
                .take(64)
                .map(|e| e.instance_path().to_string())
                .collect::<Vec<_>>()
        };
        r.invalid = invalid(validator);
        let wire = trace::request_schema(a.request.as_ref().unwrap_or(&Value::Null));
        let actual = if let Some(schema) = wire.filter(|x| **x != c.schema) {
            invalid(self.validator(schema)?)
        } else {
            r.invalid.clone()
        };
        r.trace = trace::Trace::inspect(row, Some(&got), &actual);
        r.order = r.trace.verdict();
        r.schema = verdict(r.invalid.is_empty());
        if let Some(expected) = &c.expected {
            strict::changes(expected, &got, "", &mut r.diff);
            r.full = verdict(r.diff.is_empty());
            if !c.targets.is_empty() {
                r.target = verdict(c.targets.iter().all(|p| {
                    got.pointer(p)
                        .zip(expected.pointer(p))
                        .is_some_and(|(a, b)| strict::equivalent(a, b))
                }))
            }
        }
        if let Some(path) = &c.balance {
            if let Some(rows) = got
                .pointer(path)
                .and_then(Value::as_array)
                .filter(|x| !x.is_empty())
            {
                for (i, item) in rows.iter().enumerate() {
                    let fields = ["before", "delta", "after"]
                        .map(|k| strict::integer(&item[k]).and_then(|n| i64::try_from(n).ok()));
                    if !matches!(fields,[Some(x),Some(d),Some(y)] if x.checked_add(d)==Some(y)) {
                        r.broken.push(format!("{path}/{i}"))
                    }
                }
                r.balance = verdict(r.broken.is_empty())
            } else {
                r.balance = "fail".into();
                r.broken.push(path.clone())
            }
        }
        Ok(r)
    }
}
