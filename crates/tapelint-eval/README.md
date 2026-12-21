# tapelint-eval

A withdrawal of seven units is rejected because only five are available. The model reports five units left, but its ledger records a change of −7. A test of the total passes. Replaying the transactions would leave −2 units.

Tapelint checks saved model replies against your schema and reference data. It reports differences at individual JSON paths. The evaluator runs locally without API keys, model calls or inference fees.

Use a path dependency pointing to `crates/tapelint-eval` in a checkout. For the registry version, add `tapelint-eval = "0.2.0"` under `[dependencies]` in Cargo.toml.

```rust
use tapelint_eval::study::{ComparisonOptions, Study};

fn main() {
    let before = r#"{"version":1,"case":{"id":"withdrawal","schema":true,"expected":{"total":5,"delta":0},"targets":["/total"]},"attempt":{"raw":"{\"total\":5,\"delta\":0}"}}"#;
    let after = before.replace(r#"delta\":0"#, r#"delta\":-7"#);
    let baseline = Study::read(before.as_bytes()).unwrap();
    let candidate = Study::read(after.as_bytes()).unwrap();
    let result = baseline.compare(&candidate, false).unwrap();
    assert_eq!(result["target"]["both_pass"], 1);
    assert_eq!(result["full"]["loss"], 1);
    assert_eq!(result["passed"], false);
    let policy = ComparisonOptions {
        checks: vec!["first_target".into(), "target".into()],
        ..Default::default()
    };
    assert_eq!(baseline.compare_with(&candidate, &policy).unwrap()["passed"], true);
}
```

Use `Evaluator::evaluate` for one record. `Study::read` accepts any buffered JSONL reader. Call `replay()` to summarize it or `compare(&candidate, false)` to check for regressions. The boolean permits an identity mapping across different schemas only when set to true. Review field meanings first.

See the [record format and comparison rules](https://github.com/Archelunch/tapelint/blob/main/docs/evaluation.md) for retries, schema changes, local diagnostics and optional hosted tests. Live requests can incur charges. Keep captured data and generated reports private.

## Check a route offline

```rust
use tapelint_eval::audit::{Audit, demo};
assert_eq!(demo()["copied_wrong"], 1);
let route = Audit::new("example/model", "mock", "Mock", "default")?;
let plan = route.plan();
assert_eq!(plan["calls"], 8);
assert_eq!(plan["tasks"][6]["expected"]["t_combined"], -15);
# Ok::<(), &'static str>(())
```

Send only each task's `request` through your own client if you choose to run it.
Keep the reference and schema with the case. Use `route.score(jsonl)` on the resulting
records. The eight controls check a pattern of observed responses on one route.

## Try a prediction function

```rust
use serde_json::json;
use tapelint_eval::experiment::Experiment;

let config = json!({
    "dataset":[{"id":"one","input":{"count":3},"expected":{"count":3}}],
    "schema":{"type":"object"}
});
let experiment = Experiment::new(&config).unwrap();
let result = experiment.run(|task| Ok(json!(task["input"].to_string()))).unwrap();
assert_eq!(result["passed"], true);
```

Return the exact JSON reply text or an attempt object. For async clients, iterate the tasks from `plan()` and pass the resulting receipts to `score()`. See the [experiment guide](https://github.com/Archelunch/tapelint/blob/main/docs/experiments.md) for editable suites, custom checks, direct adapters and comparison reports.
