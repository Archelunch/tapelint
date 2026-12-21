//! A provider-neutral, versioned experiment. Only prediction inputs leave the evaluator.
mod checks;
mod controls;
mod evidence;
pub(crate) use evidence::{prompt, remove_provider_labels};
mod interop;
mod statistics;
mod variants;
use crate::{Attempt, Case, Evaluator, Record, parse};
use checks::Check;
use controls::Control;
use ring::digest::{SHA256, digest};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;
use variants::Variant;

/// Return an editable copy of a bundled experiment.
pub fn suite(name: &str) -> Result<Value, String> {
    let source = match name {
        "invoices" => include_str!("../suites/invoices.json"),
        "support" => include_str!("../suites/support.json"),
        "inventory" => include_str!("../suites/inventory.json"),
        "stock" => include_str!("../suites/stock.json"),
        "ledger" => include_str!("../suites/ledger.json"),
        _ => return Err("choose invoices, support, inventory, stock or ledger".into()),
    };
    Ok(parse(source)?)
}

fn one() -> usize {
    1
}
fn defaults() -> Vec<Variant> {
    vec![Variant::Builtin("original".into())]
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    #[serde(default = "one")]
    version: usize,
    dataset: Vec<Example>,
    schema: Option<Value>,
    prompt: Option<String>,
    #[serde(default)]
    targets: Vec<String>,
    #[serde(default)]
    answer_fields: Vec<String>,
    #[serde(default = "defaults")]
    variants: Vec<Variant>,
    #[serde(default = "one")]
    repeats: usize,
    #[serde(default)]
    seed: usize,
    checks: Option<Vec<Check>>,
    #[serde(default)]
    controls: Vec<Control>,
    #[serde(default)]
    policy: statistics::Policy,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Example {
    id: String,
    #[serde(default)]
    input: Value,
    prompt: Option<String>,
    schema: Option<Value>,
    #[serde(default, deserialize_with = "crate::present")]
    expected: Option<Value>,
    targets: Option<Vec<String>>,
    balance: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    slot: usize,
    key: String,
    attempt: Attempt,
}

#[derive(Clone)]
pub struct Experiment {
    tasks: Vec<Value>,
    cases: Vec<Case>,
    variants: Vec<String>,
    checks: Vec<Check>,
    controls: Vec<Control>,
    policy: statistics::Policy,
}
fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-@".contains(&b))
}
pub(crate) fn fingerprint(task: &Value) -> String {
    digest(&SHA256, task.to_string().as_bytes())
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
impl Experiment {
    pub fn new(config: &Value) -> Result<Self, String> {
        let c:Config=serde_json::from_value(config.clone()).map_err(|_|"invalid experiment fields, expected dataset as an array and a schema or per-case schemas")?;
        if c.version != 1
            || c.dataset.is_empty()
            || !(1..=32).contains(&c.variants.len())
            || !(1..=1000).contains(&c.repeats)
            || c.dataset.len() > 50_000 / (c.variants.len() * c.repeats)
        {
            return Err(
                "use version 1, 1–32 variants, 1–1000 repeats and 1–50000 total predictions".into(),
            );
        }
        c.policy.validate()?;
        let mut variants = Vec::new();
        for v in &c.variants {
            if !identifier(v.name()) || variants.iter().any(|n| n == v.name()) {
                return Err("invalid or duplicate variant name".into());
            }
            variants.push(v.name().to_owned());
        }
        let checks = c.checks.unwrap_or_else(|| {
            let mut checks = vec![Check::Metric("schema".into())];
            if c.dataset.iter().any(|e| e.expected.is_some()) {
                checks.push(Check::Metric("full".into()))
            }
            checks
        });
        let mut names = HashSet::new();
        if checks.is_empty()
            || checks.len() > 64
            || checks
                .iter()
                .any(|k| !identifier(k.name()) || !k.validate() || !names.insert(k.name()))
        {
            return Err("invalid or duplicate check, use 1–64 named checks".into());
        }
        let mut tasks = vec![];
        let mut cases = vec![];
        let mut seen = HashSet::new();
        let mut engine = Evaluator::default();
        let mut bytes = 0;
        for (i, e) in c.dataset.iter().enumerate() {
            if !seen.insert(&e.id) {
                return Err("duplicate case id".into());
            }
            let input = e
                .input
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| e.input.to_string());
            let template = e.prompt.as_ref().or(c.prompt.as_ref());
            if let Some(p) = template {
                let n = p.matches("{input}").count();
                if (p.len() - n * 7).saturating_add(n.saturating_mul(input.len())) > 4 * 1024 * 1024
                {
                    return Err("expanded prompt too large".into());
                }
            }
            let prompt = template
                .map(|p| p.replace("{input}", &input))
                .or_else(|| (!e.input.is_null()).then_some(input))
                .filter(|p| !p.trim().is_empty())
                .ok_or("supply a prompt or input for each case")?;
            let schema = e
                .schema
                .as_ref()
                .or(c.schema.as_ref())
                .ok_or("missing schema")?;
            let targets = e.targets.as_ref().unwrap_or(&c.targets);
            let mut group = Vec::new();
            for variant in &c.variants {
                let case = Case {
                    id: e.id.clone(),
                    schema: variant.apply(schema, &c.answer_fields)?,
                    expected: e.expected.clone(),
                    targets: targets.clone(),
                    balance: e.balance.clone(),
                    input_ref: None,
                };
                let record = Record {
                    version: 1,
                    case,
                    attempt: Attempt::default(),
                };
                engine
                    .score(&record)
                    .map_err(|err| format!("dataset row {}: {err}", i + 1))?;
                group.push(record.case);
            }
            // A balanced cyclic schedule separates variant identity from dispatch position.
            for replicate in 0..c.repeats {
                for offset in 0..variants.len() {
                    let j = (c.seed % variants.len() + i + replicate + offset) % variants.len();
                    let case = group[j].clone();
                    let mut task = json!({"slot":tasks.len(),"id":case.id,"variant":variants[j],"replicate":replicate,"prompt":prompt,"input":e.input,"schema":case.schema});
                    let size = task.to_string().len()
                        + case.expected.as_ref().map_or(0, |v| v.to_string().len());
                    bytes += size;
                    if size > 4 * 1024 * 1024 || bytes > 64 * 1024 * 1024 {
                        return Err("split the expanded experiment into smaller batches".into());
                    }
                    task["key"] = json!(fingerprint(&task));
                    tasks.push(task);
                    cases.push(case);
                }
            }
        }
        if c.controls.len() > 50_000 / variants.len()
            || c.controls.iter().any(|v| !seen.contains(&v.id))
        {
            return Err(
                "controls must reference dataset IDs and fit 50000 expanded controls".into(),
            );
        }
        Ok(Self {
            controls: c.controls,
            tasks,
            cases,
            variants,
            checks,
            policy: c.policy,
        })
    }

    pub fn plan(&self) -> Value {
        json!({"version":1,"calls":self.tasks.len(),"variants":self.variants,"checks":self.checks.iter().map(Check::name).collect::<Vec<_>>(),"policy":self.policy,"tasks":self.tasks})
    }

    /// The callback receives ordered schema and input, never the reference.
    pub fn predict(
        &self,
        mut predict: impl FnMut(&Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        let mut receipts = Vec::new();
        for t in &self.tasks {
            let mut attempt = predict(t)?;
            if attempt.is_string() {
                attempt = json!({"raw":attempt})
            }
            receipts.push(json!({"slot":t["slot"],"key":t["key"],"attempt":attempt}));
        }
        Ok(Value::Array(receipts))
    }
    pub fn run(
        &self,
        predict: impl FnMut(&Value) -> Result<Value, String>,
    ) -> Result<Value, String> {
        self.score(&self.predict(predict)?)
    }
    pub fn score(&self, receipts: &Value) -> Result<Value, String> {
        self.score_with(receipts, |_, _| Ok(json!({})))
    }
    /// Return all scheduled records in slot order, including unsent slots as skipped.
    /// Keep variants in separate Study instances when pairing cases.
    pub fn records(&self, receipts: &Value) -> Result<Vec<Record>, String> {
        let receipts = receipts.as_array().ok_or("expected an array of receipts")?;
        if receipts.len() > self.tasks.len() {
            return Err("too many receipts".into());
        }
        let mut attempts = vec![None; self.tasks.len()];
        for r in receipts {
            let r: Receipt = serde_json::from_value(r.clone())
                .map_err(|_| "invalid receipt, supply slot, key and attempt")?;
            let slot = attempts.get_mut(r.slot).ok_or("unknown slot")?;
            if slot.is_some()
                || self.tasks[r.slot]["key"] != r.key
                || r.attempt.task_key.as_ref().is_some_and(|k| k != &r.key)
                || r.attempt.index != 0
                || r.attempt.transport.as_deref() == Some("skipped")
            {
                return Err(
                    "duplicate or mismatched receipt, omit unsent slots and use replay for retries"
                        .into(),
                );
            }
            *slot = Some(r.attempt);
        }
        self.tasks
            .iter()
            .zip(attempts)
            .enumerate()
            .map(|(i, (task, a))| {
                let mut attempt = a.unwrap_or_else(|| Attempt {
                    transport: Some("skipped".into()),
                    ..Default::default()
                });
                attempt.variant = task["variant"].as_str().unwrap().to_owned();
                attempt.replicate = task["replicate"].as_u64().unwrap() as u32;
                attempt.apply_request()?;
                let record = Record {
                    version: 1,
                    case: self.cases[i].clone(),
                    attempt,
                };
                record.validate()?;
                Ok(record)
            })
            .collect()
    }

    /// Re-score both sets of receipts with the same declared checks. A pass means
    /// no regressions and no missing pairs, independent of statistical preference.
    pub fn compare_runs(&self, baseline: &Value, candidate: &Value) -> Result<Value, String> {
        let (before, left) = self.score_evidence(baseline, |_, _| Ok(json!({})))?;
        let (after, right) = self.score_evidence(candidate, |_, _| Ok(json!({})))?;
        let mut result = statistics::runs(&before, &after, &self.variants, &self.policy);
        left.annotate(&mut result["comparisons"], Some(&right), &self.checks);
        if before["grader_valid"] == false {
            suppress_invalid(&mut result["comparisons"]);
        }
        result["grader_valid"] = before["grader_valid"].clone();
        Ok(result)
    }

    /// Only trusted host code may supply additional check results.
    pub fn score_with(
        &self,
        receipts: &Value,
        grader: impl FnMut(&Value, &Record) -> Result<Value, String>,
    ) -> Result<Value, String> {
        Ok(self.score_evidence(receipts, grader)?.0)
    }
    fn score_evidence(
        &self,
        receipts: &Value,
        mut grader: impl FnMut(&Value, &Record) -> Result<Value, String>,
    ) -> Result<(Value, evidence::Evidence), String> {
        let mut engine = Evaluator::default();
        let mut rows = vec![];
        let mut custom_names = None;
        let mut evidence = evidence::Evidence::default();
        let records = self.records(receipts)?;
        let mut sent = 0;
        for (i, (t, record)) in self.tasks.iter().zip(records).enumerate() {
            let dispatched = record.attempt.transport.as_deref() != Some("skipped");
            let mut row = json!({"id":t["id"],"slot":i,"variant":t["variant"],"replicate":t["replicate"],"sent":dispatched,
                "usable":false,"accepted":null,"passed":null,"correct":null,"exact_order":null,"cost":null});
            if dispatched {
                sent += 1;
                evidence.observe(t, &record.attempt);
                let report = engine.score(&record)?;
                let usable = report.delivery == "pass" && report.schema == "pass";
                let unobserved = report.delivery == "unknown"
                    && record.attempt.content_state.is_none()
                    && record.attempt.finish.as_deref().is_none_or(|f| f == "stop");
                if !unobserved {
                    row["accepted"] = json!(usable);
                }
                let output = record
                    .attempt
                    .raw
                    .as_deref()
                    .and_then(|s| parse(s).ok())
                    .unwrap_or_default();
                let mut checks = json!({});
                for check in &self.checks {
                    checks[check.name()] = json!(check.test(&report, &output, &t["input"]));
                }
                row["correct"] = json!(self.correctness(&record, &report, &checks, &t["input"]));
                let extra = grader(t, &record)?;
                let grades = extra
                    .as_object()
                    .ok_or("custom checks must return a map of named booleans")?;
                let keys = grades.keys().cloned().collect::<HashSet<_>>();
                if custom_names.as_ref().is_some_and(|prior| prior != &keys) {
                    return Err("custom check names must stay constant".into());
                }
                custom_names = Some(keys);
                for (name, grade) in grades {
                    if !identifier(name) || !grade.is_boolean() || checks.get(name).is_some() {
                        return Err("invalid custom check name, result or collision".into());
                    }
                    checks[name] = grade.clone();
                }
                let values = checks.as_object().unwrap();
                let passed = if unobserved {
                    None
                } else if !usable || values.values().any(|v| v == false) {
                    Some(false)
                } else if values.values().any(Value::is_null) {
                    None
                } else {
                    Some(true)
                };
                row["passed"] = json!(passed);
                row["usable"] = json!(usable);
                row["checks"] = checks;
                row["exact_order"] = json!(
                    report
                        .trace
                        .orders
                        .get("")
                        .map(|o| o.requested == o.observed)
                );
                row["cost"] = json!(record.attempt.cost);
                row["report"] = json!(report);
                if row["passed"] == false {
                    let failed: Vec<_> = row["checks"]
                        .as_object()
                        .unwrap()
                        .iter()
                        .filter(|(_, v)| **v == false)
                        .map(|(k, _)| k.as_str())
                        .collect();
                    let paths = self
                        .checks
                        .iter()
                        .filter(|c| failed.contains(&c.name()))
                        .filter_map(|c| c.path().map(str::to_owned))
                        .collect();
                    row["failure"] = crate::study::failure(&row["report"], failed, paths);
                }
                if row["correct"] == false {
                    let failed: Vec<_> = self
                        .checks
                        .iter()
                        .filter(|c| c.independent() && row["checks"][c.name()] == false)
                        .collect();
                    row["correctness_failure"] =
                        checks::correctness_failure(&record, &output, &row["report"], &failed);
                }
            }
            rows.push(row);
        }
        let mut comparisons = statistics::compare(&rows, &self.variants, &self.policy);
        statistics::suppress_identical(&mut comparisons, &self.tasks);
        evidence.annotate(&mut comparisons, None, &self.checks);
        let grader_valid = if self.controls.is_empty() {
            Value::Null
        } else {
            self.validate_grader()?["passed"].clone()
        };
        if grader_valid == false {
            suppress_invalid(&mut comparisons);
        }
        let mut custom_checks: Vec<_> = custom_names.unwrap_or_default().into_iter().collect();
        custom_checks.sort();
        let summary: Vec<_> = self
            .variants
            .iter()
            .map(|name| summarize(&rows, name))
            .collect();
        Ok((
            json!({
               "version":1, "checks":self.checks.iter().map(Check::name).collect::<Vec<_>>(),
               "grader_valid":grader_valid, "custom_checks":custom_checks, "policy":self.policy, "planned":self.tasks.len(),
               "sent":sent, "passed":rows.iter().all(|r|r["passed"]==true),
               "summary":summary, "comparisons":comparisons, "rows":rows
            }),
            evidence,
        ))
    }
}

fn summarize(rows: &[Value], name: &str) -> Value {
    let (mut planned, mut sent, mut usable, mut passed, mut failed, mut unpriced) =
        (0, 0, 0, 0, 0, 0);
    let mut cost = 0.0;
    let (mut correct, mut wrong, mut rejected) = (0usize, 0usize, 0usize);
    for row in rows.iter().filter(|r| r["variant"] == name) {
        planned += 1;
        if row["sent"] != true {
            continue;
        }
        sent += 1;
        correct += usize::from(row["correct"] == true);
        wrong += usize::from(row["correct"] == false);
        usable += usize::from(row["accepted"] == true);
        rejected += usize::from(row["accepted"] == false);
        passed += usize::from(row["passed"] == true);
        failed += usize::from(row["passed"] == false);
        if let Some(v) = row["cost"].as_f64() {
            cost += v
        } else {
            unpriced += 1
        }
    }
    json!({"variant":name,"planned":planned,"sent":sent,"usable":usable,
        "passed":passed,"failed":failed,"unknown":planned-passed-failed,
        "known_cost":cost,"unpriced":unpriced,
        "acceptance":{"passed":usable,"failed":rejected,"unknown":planned-usable-rejected},
        "correctness":{"passed":correct,"failed":wrong,"unknown":planned-correct-wrong}})
}

fn suppress_invalid(comparisons: &mut Value) {
    for pair in comparisons.as_array_mut().unwrap() {
        pair["recommendation"] = json!("inconclusive");
        pair["reason"] = json!("grader_validation_failed");
    }
}
