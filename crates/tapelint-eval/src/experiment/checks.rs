use crate::{
    Report,
    strict::{equivalent, integer},
};
use serde::Deserialize;
use serde_json::Value;

#[derive(Clone, Deserialize)]
#[serde(untagged)]
pub(super) enum Check {
    Metric(String),
    Rule {
        name: String,
        #[serde(flatten)]
        rule: Rule,
    },
}
#[derive(Clone, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Rule {
    Present { path: String },
    Equals { path: String, value: Value },
    OneOf { path: String, values: Vec<Value> },
    Copy { path: String, from: String },
    Input { path: String, from: String },
    Range { path: String, min: i64, max: i64 },
    Sum { path: String, args: [String; 2] },
    Difference { path: String, args: [String; 2] },
    Product { path: String, args: [String; 2] },
}
impl Check {
    pub fn name(&self) -> &str {
        match self {
            Self::Metric(key) => key,
            Self::Rule { name, .. } => name,
        }
    }
    pub fn validate(&self) -> bool {
        use Rule::*;
        match self {
            Self::Metric(k) => matches!(
                k.as_str(),
                "schema"
                    | "full"
                    | "target"
                    | "balance"
                    | "application"
                    | "application_target"
                    | "order"
            ),
            Self::Rule { rule, .. } => match rule {
                Present { path } | Equals { path, .. } => crate::pointer(path),
                OneOf { path, values } => crate::pointer(path) && !values.is_empty(),
                Copy { path, from } | Input { path, from } => {
                    crate::pointer(path) && crate::pointer(from)
                }
                Range { path, min, max } => crate::pointer(path) && min <= max,
                Sum { path, args } | Difference { path, args } | Product { path, args } => {
                    crate::pointer(path) && args.iter().all(|a| crate::pointer(a))
                }
            },
        }
    }
    pub fn test(&self, report: &Report, output: &Value, input: &Value) -> Option<bool> {
        use Rule::*;
        let rule = match self {
            Self::Metric(metric) => {
                let verdict = match metric.as_str() {
                    "schema" => &report.schema,
                    "full" => &report.full,
                    "target" => &report.target,
                    "balance" => &report.balance,
                    "application" => &report.application,
                    "application_target" => &report.application_target,
                    "order" => &report.order,
                    _ => unreachable!(),
                };
                return match verdict.as_str() {
                    "pass" => Some(true),
                    "fail" => Some(false),
                    _ => None,
                };
            }
            Self::Rule { rule, .. } => rule,
        };
        if report.parse != "pass" {
            return None;
        }
        let number = |p: &str| output.pointer(p).and_then(integer);
        let same = |path: &str, reference: &Value| {
            output
                .pointer(path)
                .is_some_and(|v| equivalent(v, reference))
        };
        let math = |path: &str, args: &[String; 2], op: fn(i128, i128) -> Option<i128>| {
            number(&args[0])
                .zip(number(&args[1]))
                .and_then(|(a, b)| op(a, b))
                .is_some_and(|v| number(path) == Some(v))
        };
        Some(match rule {
            Present { path } => output.pointer(path).is_some(),
            Equals { path, value } => same(path, value),
            OneOf { path, values } => values.iter().any(|v| same(path, v)),
            Copy { path, from } => output.pointer(from).is_some_and(|x| same(path, x)),
            Input { path, from } => same(path, input.pointer(from)?),
            Range { path, min, max } => {
                number(path).is_some_and(|v| (*min as i128..=*max as i128).contains(&v))
            }
            Sum { path, args } => math(path, args, i128::checked_add),
            Product { path, args } => math(path, args, i128::checked_mul),
            Difference { path, args } => math(path, args, i128::checked_sub),
        })
    }
}

impl Check {
    /// Only outcomes compared against independent data are correctness checks.
    /// A valid shape, copied output, or self-consistent calculation is insufficient.
    pub(super) fn independent(&self) -> bool {
        match self {
            Self::Metric(name) => matches!(
                name.as_str(),
                "full" | "target" | "application" | "application_target"
            ),
            Self::Rule { rule, .. } => matches!(rule, Rule::Input { .. } | Rule::Equals { .. }),
        }
    }

    pub(super) fn has_reference(&self, record: &crate::Record, input: &Value) -> bool {
        match self {
            Self::Metric(name) => {
                record.case.expected.is_some()
                    && (!name.ends_with("target") || !record.case.targets.is_empty())
            }
            Self::Rule {
                rule: Rule::Input { from, .. },
                ..
            } => input.pointer(from).is_some(),
            _ => true,
        }
    }

    pub(super) fn path(&self) -> Option<&str> {
        use Rule::*;
        let Self::Rule { rule, .. } = self else {
            return None;
        };
        let (Present { path }
        | Equals { path, .. }
        | OneOf { path, .. }
        | Copy { path, .. }
        | Input { path, .. }
        | Range { path, .. }
        | Sum { path, .. }
        | Product { path, .. }
        | Difference { path, .. }) = rule;
        Some(path)
    }
}

impl super::Experiment {
    pub(super) fn correctness(
        &self,
        record: &crate::Record,
        report: &Report,
        checks: &Value,
        input: &Value,
    ) -> Option<bool> {
        let mut verdict = None;
        for check in self.checks.iter().filter(|c| c.independent()) {
            if !check.has_reference(record, input) {
                return None;
            }
            let outcome = if report.delivery == "fail"
                || report.parse == "fail"
                || report.delivery == "unknown"
                    && (record.attempt.content_state.is_some()
                        || record
                            .attempt
                            .finish
                            .as_deref()
                            .is_some_and(|s| s != "stop"))
            {
                false
            } else if report.delivery != "pass" || report.parse != "pass" {
                // An application value can be captured independently of the model reply.
                return None;
            } else {
                checks[check.name()].as_bool()?
            };
            verdict = Some(verdict.unwrap_or(true) && outcome);
        }
        verdict
    }
}

/// Keep value differences independent of structural failures. In particular,
/// a missing unrelated required field must not obscure a changed target.
pub(super) fn correctness_failure(
    record: &crate::Record,
    output: &Value,
    report: &Value,
    failed: &[&Check],
) -> Value {
    let names: Vec<_> = failed.iter().map(|c| c.name()).collect();
    if report["delivery"] != "pass" || report["parse"] != "pass" {
        return crate::study::failure(report, names, vec![]);
    }
    let mut paths = Vec::new();
    let mut stage = "values";
    for check in failed {
        if let Some(path) = check.path() {
            paths.push(path.to_owned());
            continue;
        }
        let Some(expected) = record.case.expected.as_ref() else {
            continue;
        };
        let actual = if check.name().starts_with("application") {
            let Some(app) = record.attempt.application.as_ref() else {
                continue;
            };
            stage = "application";
            app
        } else {
            output
        };
        if check.name().ends_with("target") {
            for target in &record.case.targets {
                if !expected
                    .pointer(target)
                    .zip(actual.pointer(target))
                    .is_some_and(|(a, b)| equivalent(a, b))
                {
                    paths.push(target.clone());
                }
            }
        } else {
            crate::strict::changes(expected, actual, "", &mut paths);
        }
    }
    let mut seen = std::collections::HashSet::new();
    paths.retain(|p| seen.insert(p.clone()));
    serde_json::json!({"id":record.case.id,"replicate":record.attempt.replicate,
        "stage":stage,"paths":paths,"failed_checks":names})
}
