//! Pair cases by immutable identity. Do not replace a failed attempt with its retry.
use crate::{Evaluator, Record, Report, strict::equivalent};
use indexmap::IndexMap;
use serde_json::{Value, json};
use std::io::{BufRead, Read};

pub const METRICS: [&str; 9] = [
    "delivery",
    "parse",
    "schema",
    "order",
    "full",
    "target",
    "balance",
    "application",
    "application_target",
];
const CONDITIONS: [&str; 21] = [
    "backend",
    "revision",
    "quantization",
    "template",
    "model",
    "reported_model",
    "provider",
    "requested",
    "setting",
    "limit",
    "cap",
    "seed",
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "typical_p",
    "presence_penalty",
    "frequency_penalty",
    "repetition_penalty",
    "destination",
];

/// One intentional change is permitted. All other recorded conditions must agree.
#[derive(Default, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ComparisonOptions {
    pub identity: bool,
    pub varying: Option<String>,
    pub checks: Vec<String>,
}

fn factor(field: &str) -> &str {
    match field {
        "requested" => "provider",
        "reported_model" => "model",
        other => other,
    }
}

impl ComparisonOptions {
    fn validate(&self) -> Result<(), &'static str> {
        if self
            .varying
            .as_deref()
            .is_some_and(|f| !CONDITIONS.iter().any(|k| factor(k) == f))
        {
            return Err("unknown varying condition");
        }
        if self.checks.len() > METRICS.len() * 2
            || self
                .checks
                .iter()
                .enumerate()
                .any(|(i, c)| self.checks[..i].contains(c))
        {
            return Err("duplicate or excessive comparison checks");
        }
        if self
            .checks
            .iter()
            .any(|s| !METRICS.contains(&s.strip_prefix("first_").unwrap_or(s)))
        {
            return Err("unknown comparison check");
        }
        Ok(())
    }
    fn selected(&self, label: &str) -> bool {
        if self.checks.is_empty() {
            !matches!(label, "order" | "first_order")
        } else {
            self.checks.iter().any(|c| c == label)
        }
    }
}

type Key = (String, u32);
type Groups = IndexMap<Key, Vec<usize>>;
#[derive(Default)]
pub struct Study {
    pub reports: Vec<Report>,
    pub metadata: Vec<Value>,
    groups: Groups,
    policies: Vec<Value>,
    schemas: Vec<String>,
    provider_controls: Vec<Option<String>>,
    bytes: usize,
}
impl Report {
    pub fn outcome(&self, metric: &str) -> &str {
        let result = match metric {
            "delivery" => return &self.delivery,
            "parse" => return &self.parse,
            "schema" => return &self.schema,
            "order" => return &self.order,
            "application" => return &self.application,
            "application_target" => return &self.application_target,
            "balance" => return &self.balance,
            "target" => &self.target,
            "full" => &self.full,
            _ => return "unknown",
        };
        if result == "not_applicable" || (result == "unknown" && !self.labeled) {
            return result;
        }
        if self.delivery == "fail" || self.parse == "fail" || self.schema == "fail" {
            return "fail";
        }
        result
    }
}
impl Study {
    /// Visit independent attempts without retaining the previous replies or grouping retries.
    pub fn visit(
        mut reader: impl BufRead,
        mut visit: impl FnMut(&Record, usize) -> Result<(), &'static str>,
    ) -> Result<(), String> {
        let mut line = String::new();
        let mut count = 0;
        for offset in 1usize.. {
            line.clear();
            let n = reader
                .by_ref()
                .take(4194305)
                .read_line(&mut line)
                .map_err(|_| "unreadable input")?;
            if n == 0 {
                break;
            }
            if n > 4194304 {
                return Err("line exceeds 4 MiB".into());
            }
            if line.trim().is_empty() {
                continue;
            }
            Record::read(&line)
                .and_then(|row| visit(&row, n))
                .map_err(|msg| format!("line {offset}: {msg}"))?;
            count += 1;
        }
        if count == 0 {
            return Err("empty study".into());
        }
        Ok(())
    }
    pub fn read(reader: impl BufRead) -> Result<Self, String> {
        let mut study = Self::default();
        let mut evaluator = Evaluator::default();
        Self::visit(reader, |row, n| {
            study.bytes += n;
            if study.bytes > 128 * 1024 * 1024 || study.reports.len() >= 50000 {
                return Err("split the study into smaller files");
            }
            study.add(&mut evaluator, row)
        })?;
        Ok(study)
    }
    pub fn add(&mut self, e: &mut Evaluator, row: &Record) -> Result<(), &'static str> {
        // Callers can also construct records directly rather than using Record::read.
        let mut metadata = row.attempt.clone();
        metadata.apply_request()?;
        let a = &metadata;
        let r = e.score(row)?;
        let c = &row.case;
        let key = (r.id.clone(), r.replicate);
        let group = self.groups.entry(key).or_default();
        let mut targets = c.targets.clone();
        targets.sort();
        targets.dedup();
        let policy = json!([
            c.input_ref,
            targets,
            c.expected.is_some(),
            c.expected,
            c.balance
        ]);
        let schema = c.schema.to_string();
        if let Some(&i) = group.first() {
            if self.reports[i].variant != r.variant
                || !equivalent(&self.policies[i], &policy)
                || self.schemas[i] != schema
            {
                return Err("ambiguous case, split variants or set replicate");
            }
            if group.iter().any(|&j| self.reports[j].index == r.index) {
                return Err("duplicate attempt index");
            }
        }
        group.push(self.reports.len());
        let req = a.request.as_ref().unwrap_or(&Value::Null);
        // Never include prompts or endpoint URLs in a replay report. Keep only an
        // internal digest of the complete body excluding the provider selector.
        let assigned = crate::trace::request_schema(req).is_some_and(|wire| {
            let captured = wire.to_string();
            captured == schema
        });
        let observed_prompt = crate::experiment::prompt(req).is_some_and(|s| !s.trim().is_empty());
        self.provider_controls
            .push((observed_prompt && assigned).then(|| {
                let mut controls = req.clone();
                crate::experiment::remove_provider_labels(&mut controls);
                crate::experiment::fingerprint(&controls)
            }));
        let dest = a
            .destination
            .as_deref()
            .map(|s| crate::experiment::fingerprint(&json!(s)));
        let numeric = |key: &str, nested: &str| {
            req.get(key)
                .or_else(|| req["generationConfig"].get(nested))
                .filter(|v| v.is_number())
        };
        let limit = a
            .limit
            .or_else(|| req["generationConfig"]["maxOutputTokens"].as_u64());
        let setting = a
            .setting
            .as_deref()
            .or_else(|| req["output_config"]["effort"].as_str())
            .or_else(|| req["generationConfig"]["thinkingConfig"]["thinkingLevel"].as_str());
        self.metadata.push(json!({"seed":numeric("seed","seed"),"temperature":numeric("temperature","temperature"),
            "destination":dest, "min_p":numeric("min_p","minP"),"typical_p":numeric("typical_p","typicalP"),
            "frequency_penalty":numeric("frequency_penalty","frequencyPenalty"),"presence_penalty":numeric("presence_penalty","presencePenalty"),
            "repetition_penalty":numeric("repetition_penalty","repetitionPenalty"),
            "top_p":numeric("top_p","topP"),"top_k":numeric("top_k","topK"),"model":a.model,"requested":a.requested,"provider":a.provider,"reported_model":a.reported_model,
            "backend":a.backend,"revision":a.revision,"quantization":a.quantization,"template":a.template,
            "date":a.date,"setting":setting,"limit":limit,"cap":a.cap,"input_tokens":a.input_tokens,
            "output_tokens":a.output_tokens,"reasoning_tokens":a.reasoning_tokens,"cost":a.cost,"http":a.http,"finish":a.finish}));
        self.reports.push(r);
        self.policies.push(policy);
        self.schemas.push(schema);
        Ok(())
    }
    fn sorted(&self, g: &[usize]) -> Vec<usize> {
        let mut ids = g.to_vec();
        ids.sort_by_key(|&i| self.reports[i].index);
        ids
    }
    pub fn replay(&self) -> Value {
        let count = |test: fn(&Report) -> bool| self.reports.iter().filter(|r| test(r)).count();
        let mut routes: IndexMap<String, Value> = IndexMap::new();
        let mut known = 0.;
        let mut missing = 0;
        for (i, r) in self.reports.iter().enumerate() {
            let m = &self.metadata[i];
            if let Some(cost) = m["cost"].as_f64() {
                known += cost
            } else {
                missing += 1
            }
            let key = json!([
                m["model"],
                m["requested"],
                m["provider"],
                m["reported_model"],
                m["date"]
            ]);
            let group = routes.entry(key.to_string()).or_insert_with(
                || json!({"route":key,"attempts":0,"root":{},"nested":{},"cases":[]}),
            );
            increment(group, "attempts");
            group["cases"].as_array_mut().unwrap().push(json!(i));
            for (path, o) in &r.trace.orders {
                increment(
                    &mut group[if path.is_empty() { "root" } else { "nested" }],
                    &o.pattern,
                );
            }
            if !r.trace.orders.contains_key("") {
                increment(&mut group["root"], "unobserved")
            }
        }
        let cases:Vec<_>=self.groups.values().map(|g|{
            let ids=self.sorted(g);
            let first=&self.reports[ids[0]];
            let last=&self.reports[*ids.last().unwrap()];
            let mut case=json!({"id":first.id,"replicate":first.replicate,"attempts":ids,"missing_first":first.index!=0});
            // These are the direct reference verdicts before applying schema validity.
            case["first_raw_target"]=json!(if first.index==0{first.target.as_str()}else{"unknown"});
            case["eventual_raw_target"]=json!(last.target);
            case["first_raw_full"]=json!(if first.index==0{first.full.as_str()}else{"unknown"});
            case["eventual_raw_full"]=json!(last.full);
            for metric in METRICS{
                let suffix=if metric=="full"{String::new()}else{format!("_{metric}")};
                case[format!("first{suffix}")]=json!(if first.index==0{first.outcome(metric)}else{"unknown"});
                case[format!("eventual{suffix}")]=json!(last.outcome(metric));
            }
            case
        }).collect();
        json!({"version":1,"summary":{"attempts":self.reports.len(),"cases":cases.len(),
            "schema":count(|r|r.schema=="pass"),"order":count(|r|r.order=="pass" && r.schema=="pass"),
            "target":count(|r|r.outcome("target")=="pass"),"full":count(|r|r.outcome("full")=="pass"),
            "exhausted":count(|r|r.diagnosis.symptom=="likely_exhaustion"),"known_cost":known,"missing_cost":missing},
            "routes":routes.into_values().collect::<Vec<_>>(),"cases":cases,"reports":self.reports,"metadata":self.metadata})
    }
    pub fn compare(&self, other: &Self, identity: bool) -> Result<Value, &'static str> {
        self.compare_with(
            other,
            &ComparisonOptions {
                identity,
                ..Default::default()
            },
        )
    }
    pub fn compare_with(
        &self,
        other: &Self,
        options: &ComparisonOptions,
    ) -> Result<Value, &'static str> {
        options.validate()?;
        let empty =
            json!({"gain":0,"loss":0,"both_fail":0,"both_pass":0,"unknown":0,"before":0,"after":0});
        let mut result = json!({"version":1,"matched":0,"excluded":0,"missing":0,"pairs":[],"passed":true,
             "checks":options.checks,"varying":options.varying});
        for metric in METRICS {
            result[metric] = empty.clone();
            result[format!("first_{metric}")] = empty.clone()
        }
        let provider = options.varying.as_deref() == Some("provider");
        let mixed = |s: &Study| {
            s.metadata.iter().skip(1).any(|m| {
                [
                    "provider",
                    "requested",
                    "model",
                    "reported_model",
                    "destination",
                    "backend",
                ]
                .iter()
                .any(|k| m[k] != s.metadata[0][k])
            })
        };
        let mixed_routes = mixed(self) || mixed(other);
        result["mixed_routes"] = json!(mixed_routes);
        for key in self.groups.keys().chain(
            other
                .groups
                .keys()
                .filter(|k| !self.groups.contains_key(*k)),
        ) {
            let mut pair = json!({"id":key.0,"replicate":key.1,"losses":[],"scope":"unverified"});
            if let (Some(x), Some(y)) = (self.groups.get(key), other.groups.get(key)) {
                let (x, y) = (self.sorted(x), other.sorted(y));
                let (i, j) = (*x.last().unwrap(), *y.last().unwrap());
                let (a, b) = (&self.metadata[i], &other.metadata[j]);
                if self.schemas[i] != other.schemas[j] && !options.identity {
                    return Err(
                        "schema differs, review field meanings and provide --mapping identity",
                    );
                }
                let left = || x.iter().map(|&k| &self.metadata[k]);
                let right = || y.iter().map(|&k| &other.metadata[k]);
                let changed: Vec<_> = CONDITIONS
                    .into_iter()
                    .filter(|&k| left().chain(right()).any(|m| !equivalent(&m[k], &a[k])))
                    .collect();
                let absent: Vec<_> = CONDITIONS
                    .into_iter()
                    .filter(|&k| left().chain(right()).any(|m| m[k].is_null()))
                    .collect();
                pair["changed"] = json!(changed);
                pair["unrecorded"] = json!(absent);
                let same_body = self.provider_controls[i].is_some()
                    && x.iter()
                        .all(|&n| self.provider_controls[n] == self.provider_controls[i])
                    && y.iter()
                        .all(|&n| other.provider_controls[n] == self.provider_controls[i]);
                let model_known = left().chain(right()).all(|m| {
                    ["model", "reported_model"]
                        .iter()
                        .all(|k| m[k].as_str().is_some_and(|s| !s.trim().is_empty()))
                });
                let route_known = left().chain(right()).all(|m| {
                    ["provider", "destination"]
                        .iter()
                        .any(|k| m[k].as_str().is_some_and(|s| !s.trim().is_empty()))
                });
                let reason = if !equivalent(&self.policies[i], &other.policies[j]) {
                    Some("check_policy")
                } else if changed.iter().any(|&k| {
                    Some(factor(k)) != options.varying.as_deref()
                        || a[k].is_null()
                        || b[k].is_null()
                        || left().any(|m| !equivalent(&m[k], &a[k]))
                        || right().any(|m| !equivalent(&m[k], &b[k]))
                }) || (provider
                    && self.provider_controls[i].is_some()
                    && other.provider_controls[j].is_some()
                    && !same_body)
                {
                    Some("conditions_changed")
                } else if left().chain(right()).any(|m| {
                    !m["requested"].is_null()
                        && (m["provider"].is_null()
                            || !model_known
                            || m["reported_model"] != m["model"])
                }) {
                    Some("route_unverified")
                } else if options
                    .varying
                    .as_ref()
                    .is_some_and(|k| a[k].is_null() || b[k].is_null())
                {
                    Some("factor_unverified")
                } else if options
                    .varying
                    .as_ref()
                    .is_some_and(|k| equivalent(&a[k], &b[k]))
                {
                    Some("factor_unchanged")
                } else {
                    None
                };
                let patterns = |r: &Report| {
                    let mut counts = json!({});
                    for order in r.trace.orders.values() {
                        increment(&mut counts, &order.pattern);
                    }
                    counts
                };
                pair["order_patterns"] =
                    json!([patterns(&self.reports[i]), patterns(&other.reports[j])]);
                pair["first_order_patterns"] = json!([
                    patterns(&self.reports[x[0]]),
                    patterns(&other.reports[y[0]])
                ]);
                pair["first_paths"] = json!(other.reports[y[0]].diff);
                pair["first_indices"] =
                    json!([self.reports[x[0]].index, other.reports[y[0]].index]);
                pair["last_indices"] = json!([self.reports[i].index, other.reports[j].index]);
                pair["attempts"] = json!([x, y]);
                pair["paths"] = json!(other.reports[j].diff);
                pair["conditions"] = json!([a, b]);
                if let Some(reason) = reason {
                    increment(&mut result, "excluded");
                    pair["status"] = json!(reason)
                } else {
                    increment(&mut result, "matched");
                    pair["status"] = json!("matched");
                    pair["scope"] = json!(if mixed_routes
                        || !same_body
                        || !model_known
                        || !route_known
                    {
                        "unverified"
                    } else if provider && self.schemas[i] == other.schemas[j] {
                        "provider"
                    } else if options.varying.is_none() && self.schemas[i] == other.schemas[j] {
                        "same_configuration"
                    } else {
                        "whole_run"
                    });
                    for (phase, l, r) in [("", i, j), ("first_", x[0], y[0])] {
                        let mut losses = vec![];
                        for metric in METRICS {
                            let label = format!("{phase}{metric}");
                            let outcome = |r: &Report| {
                                if phase == "first_" && r.index != 0 {
                                    "unknown".to_string()
                                } else {
                                    r.outcome(metric).to_string()
                                }
                            };
                            let before = outcome(&self.reports[l]);
                            let after = outcome(&other.reports[r]);
                            let status = match (before.as_str(), after.as_str()) {
                                ("pass", "pass") => "both_pass",
                                ("fail", "fail") => "both_fail",
                                ("pass", "fail") => "loss",
                                ("fail", "pass") => "gain",
                                _ => "unknown",
                            };
                            let unscored = status == "unknown"
                                && (!options.checks.is_empty()
                                    || before == "pass"
                                    || metric == "delivery"
                                    || (metric == "full" && self.reports[l].labeled));
                            if options.selected(&label) && status == "loss" {
                                losses.push(label.clone());
                            }
                            if options.selected(&label) && (status == "loss" || unscored) {
                                result["passed"] = json!(false);
                                if pair["failed_checks"].is_null() {
                                    pair["failed_checks"] = json!([]);
                                }
                                pair["failed_checks"]
                                    .as_array_mut()
                                    .unwrap()
                                    .push(json!(label));
                            }
                            increment(&mut result[&label], status);
                            if before == "pass" {
                                increment(&mut result[&label], "before")
                            }
                            if after == "pass" {
                                increment(&mut result[&label], "after")
                            }
                            pair[label] = json!(status);
                        }
                        if !losses.is_empty() {
                            let mut detail = failure(
                                &json!(other.reports[r]),
                                losses.iter().map(String::as_str).collect(),
                                vec![],
                            );
                            detail["phase"] =
                                json!(if phase.is_empty() { "last" } else { "first" });
                            pair["losses"].as_array_mut().unwrap().push(detail);
                        }
                    }
                }
            } else {
                increment(&mut result, "missing");
                pair["status"] = json!(if self.groups.contains_key(key) {
                    "missing_candidate"
                } else {
                    "missing_baseline"
                });
            }
            result["pairs"].as_array_mut().unwrap().push(pair);
        }
        let scope = result["pairs"][0]["scope"].as_str().unwrap_or("unverified");
        result["scope"] = json!(if result["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .all(|p| p["scope"] == scope)
        {
            scope
        } else {
            "unverified"
        });
        if result["excluded"] != 0
            || result["missing"] != 0
            || result["matched"] == 0
            || (provider && mixed_routes)
        {
            result["passed"] = json!(false);
        }
        Ok(result)
    }
}
fn increment(v: &mut Value, key: &str) {
    v[key] = json!(v[key].as_u64().unwrap_or_default() + 1);
}

/// Describe observed failure locations only. A stage is not an attribution of cause.
pub(crate) fn failure(report: &Value, checks: Vec<&str>, mut paths: Vec<String>) -> Value {
    let mut add = |v: &Value| {
        for p in v.as_array().into_iter().flatten().filter_map(Value::as_str) {
            if !paths.iter().any(|prior| prior == p) {
                paths.push(p.to_owned())
            }
        }
    };
    let stage = if report["delivery"] != "pass" {
        "delivery"
    } else if report["parse"] != "pass" {
        "parse"
    } else if report["schema"] != "pass" {
        add(&report["invalid"]);
        "schema"
    } else if checks
        .iter()
        .any(|s| s.trim_start_matches("first_").starts_with("application"))
    {
        add(&report["trace"]["changes"]["reply → application"]);
        "application"
    } else if checks
        .iter()
        .any(|s| s.trim_start_matches("first_") == "order")
    {
        add(&report["trace"]["changes"]["request → reply"]);
        add(&report["trace"]["changes"]["case → reply (gap)"]);
        "order"
    } else {
        add(&report["diff"]);
        add(&report["broken"]);
        "values"
    };
    json!({"id":report["id"], "replicate":report["replicate"],"stage":stage,"paths":paths,"failed_checks":checks})
}
