use super::{Attempt, Evaluator, Experiment, Record, Value, json};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
pub(super) struct Control {
    pub id: String,
    output: Value,
    should_pass: bool,
}

impl Experiment {
    /// Challenge the declared correctness checks without invoking predictors or host code.
    pub fn validate_grader(&self) -> Result<Value, String> {
        let mut engine = Evaluator::default();
        let mut rows = Vec::new();
        let mut issues = Vec::new();
        let mut controls = HashMap::new();
        for c in &self.controls {
            controls
                .entry(c.id.as_str())
                .or_insert_with(Vec::new)
                .push(c);
        }
        let mut gold = 0;
        let mut negative = 0;
        let mut positive = 0;
        for (task, case) in self
            .tasks
            .iter()
            .zip(&self.cases)
            .filter(|(t, _)| t["replicate"] == 0)
        {
            let expected = case.expected.iter().map(|value| (value, "gold", true));
            let manual = controls
                .get(case.id.as_str())
                .into_iter()
                .flatten()
                .map(|c| {
                    (
                        &c.output,
                        if c.should_pass {
                            "positive"
                        } else {
                            "negative"
                        },
                        c.should_pass,
                    )
                });
            for (output, kind, expected_pass) in expected.chain(manual) {
                match kind {
                    "gold" => gold += 1,
                    "negative" => negative += 1,
                    _ => positive += 1,
                }
                let record = Record {
                    version: 1,
                    case: case.clone(),
                    attempt: Attempt {
                        raw: Some(output.to_string()),
                        application: Some(output.clone()),
                        ..Default::default()
                    },
                };
                let report = engine.score(&record)?;
                let mut checks = json!({});
                let mut failed = Vec::new();
                for check in &self.checks {
                    let result = check.test(&report, output, &task["input"]);
                    checks[check.name()] = json!(result);
                    // Gold must also pass declared business invariants. Order is variant-dependent.
                    let challenge = check.independent()
                        || (expected_pass
                            && !matches!(check, super::Check::Metric(k) if k=="order"));
                    if challenge && result != Some(true) {
                        failed.push(check.name())
                    }
                }
                let observed = self.correctness(&record, &report, &checks, &task["input"]);
                let consistent = !expected_pass || failed.is_empty();
                // An invalid negative only tests shape. Require a schema-valid wrong answer.
                let valid = report.schema == "pass";
                rows.push(json!({"id":case.id,"variant":task["variant"],"kind":kind,
                  "expected_pass":expected_pass,"observed_pass":observed,"schema_valid":valid,
                  "passed":valid && consistent && observed==Some(expected_pass),"failed_checks":failed}));
            }
        }
        if gold + positive == 0 {
            issues.push("missing_positive_control")
        }
        if negative == 0 {
            issues.push("missing_negative_control")
        }
        if !self.checks.iter().any(|c| c.independent()) {
            issues.push("no_independent_check")
        }
        if rows.iter().any(|r| r["schema_valid"] == false) {
            issues.push("control_fails_schema")
        }
        if rows.iter().any(|r| r["passed"] != true) {
            issues.push("unexpected_control_verdict")
        }
        Ok(
            json!({"version":1,"passed":issues.is_empty(),"gold":gold,"positive":positive,
            "negative":negative,"rows":rows,"issues":issues}),
        )
    }
}
