//! Only publish task identifiers, aggregate evidence and scored outcomes to the host.
use super::{host_approval, now, page};
use serde_json::{Value, json};
use tapelint_eval::experiment::{Experiment, suite};
use tapelint_probe::inference::{Detection, Run};

pub(super) fn tools() -> [Value; 4] {
    let provider = json!({
        "type":"object","required":["kind","model","base_url"],
        "description":"Local model and numeric loopback API base. No credentials.",
        "properties":{"kind":{"type":"string","const":"local"},"model":{"type":"string"},
            "expected_model":{"type":"string"},"base_url":{"type":"string"},"max_tokens":{"type":"integer"},
            "temperature":{"type":"number"},"effort":{"type":"string"},"params":{"type":"object"}},
        "additionalProperties":false
    });
    let config = json!({
        "type":"object","required":["dataset"],
        "description":"Inline experiment with a shared schema or per-case schemas. Maximum 512 predictions offline, 64 with a local provider.",
        "properties":{"dataset":{"type":"array","items":{"type":"object","required":["id"],
            "properties":{"id":{"type":"string"},"prompt":{"type":"string"},"input":{},"expected":{},"schema":{},
                "balance":{"type":"string"},"targets":{"type":"array","items":{"type":"string"}}}}},
            "policy":{"type":"object"},"version":{"type":"integer","const":1},"seed":{"type":"integer","minimum":0},
            "targets":{"type":"array","items":{"type":"string"}},
            "schema":{},"prompt":{"type":"string"},"repeats":{"type":"integer","minimum":1},
            "variants":{"type":"array","items":{"anyOf":[{"type":"string"},{"type":"object"}]},"description":"For example, original and alphabetical."},
            "answer_fields":{"type":"array","items":{"type":"string"}},
            "controls":{"type":"array","items":{"type":"object","required":["id","output","should_pass"],"properties":{"id":{"type":"string"},"output":{},"should_pass":{"type":"boolean"}}}},
            "checks":{"type":"array","items":{"anyOf":[{"type":"string"},{"type":"object"}]},"description":"For example, schema and full with complete references."}}
    });
    let config = json!({"oneOf":[config,{"type":"string","enum":["invoices","support","inventory","stock","ledger"]}]});
    let tool = |name: &str,
                description: &str,
                mut properties: Value,
                required: &[&str],
                offline: bool| {
        if offline {
            properties["case_id"] = json!({"type":"string"});
            properties["offset"] = json!({"type":"integer","minimum":0});
            properties["limit"] = json!({"type":"integer","minimum":1,"maximum":20});
        }
        json!({"name":name,"description":description,
            "annotations":{"readOnlyHint":offline,"openWorldHint":!offline},
            "inputSchema":{"type":"object","properties":properties,"required":required,"additionalProperties":false}})
    };
    [
        tool(
            "tapelint_experiment_plan",
            "Preview a dataset and schema variants offline. Copy each slot and key to its saved receipt. Optional local provider.",
            json!({"config":config,"provider":provider}),
            &["config"],
            true,
        ),
        tool(
            "tapelint_experiment",
            "Score inline receipts against an unchanged experiment offline. Omit missing slots.",
            json!({"config":config,"receipts":{"type":"array","items":{"type":"object","required":["slot","key","attempt"],
                "properties":{"slot":{"type":"integer"},"key":{"type":"string"},"attempt":{"type":"object"}}}}}),
            &["config", "receipts"],
            true,
        ),
        tool(
            "tapelint_experiment_run",
            "Run one host-approved experiment on a local server and return a compact score. Preview with tapelint_experiment_plan first.",
            json!({"config":config,"provider":provider}),
            &["config", "provider"],
            false,
        ),
        tool(
            "tapelint_detect",
            "Preview a local capability check offline. execute=true requires separate host approval and makes local requests.",
            json!({"provider":provider,"execute":{"type":"boolean","default":false}}),
            &["provider"],
            false,
        ),
    ]
}

fn select(value: &Value, fields: &[&str]) -> Value {
    fields
        .iter()
        .filter_map(|&k| value.get(k).map(|v| (k.to_owned(), v.clone())))
        .collect()
}

fn local(args: &Value) -> Result<&Value, String> {
    let provider = &args["provider"];
    if provider["kind"] != "local" || provider.to_string().len() > 4096 {
        return Err("expected an inline local provider".into());
    }
    Ok(provider)
}

fn preview(plan: Value) -> Result<Value, String> {
    if plan["local"] != true {
        return Err("expected a local preview".into());
    }
    let mut output = select(
        &plan,
        &["local", "calls", "model", "expected_model", "destination"],
    );
    if plan["requests"][0]["method"] == "GET" {
        output["model_list_destination"] = plan["requests"][0]["destination"].clone();
    }
    Ok(output)
}

async fn detect(args: &Value) -> Result<Value, String> {
    let detection = Detection::new(local(args)?).map_err(|_| "invalid local detection settings")?;
    match args.get("execute") {
        None | Some(Value::Bool(false)) => preview(detection.preview(now())),
        Some(Value::Bool(true)) => {
            let token = host_approval(|t, time| detection.approved(t, time))?;
            let result = detection
                .execute(&token)
                .await
                .map_err(|_| "local detection failed")?;
            Ok(select(
                &result,
                &[
                    "local",
                    "calls",
                    "sent",
                    "model_list_http",
                    "listed",
                    "schema_http",
                    "stop",
                    "model_match",
                    "strict_json",
                    "order_preserved",
                    "usage",
                    "stopped",
                ],
            ))
        }
        _ => Err("execute must be a boolean".into()),
    }
}

fn scores(
    args: &Value,
    experiment: &Experiment,
    receipts: &Value,
    live: bool,
) -> Result<Value, String> {
    let report = experiment.score(receipts)?;
    let mut output = select(
        &report,
        &["version", "planned", "sent", "passed", "grader_valid"],
    );
    // Leave room for paged rows even when the experiment has many variants.
    for key in ["summary", "comparisons"] {
        output[key] = report[key].clone();
        if output.to_string().len() > 3500 {
            output[key] = Value::Null;
            output["truncated"] = json!(true);
        }
    }
    let rows = report["rows"]
        .as_array()
        .ok_or("missing experiment results")?
        .iter()
        .filter(|row| !live || row["passed"] != true)
        .map(|row| {
            select(
                row,
                &[
                    "slot",
                    "id",
                    "variant",
                    "replicate",
                    "sent",
                    "usable",
                    "accepted",
                    "correct",
                    "failure",
                    "correctness_failure",
                    "passed",
                    "exact_order",
                    "cost",
                    "checks",
                ],
            )
        });
    let mut result = page(args, output, rows)?;
    if live {
        // A second execution must never be suggested as a way to retrieve more results.
        result["failures_only"] = json!(true);
        if !result["next_offset"].is_null() {
            result["truncated"] = json!(true);
            result["next_offset"] = Value::Null;
        }
    }
    Ok(result)
}

pub(super) async fn call(name: &str, args: &Value) -> Result<Value, String> {
    if name == "tapelint_detect" {
        return detect(args).await;
    }
    if args["config"].to_string().len() > 524288 || args["receipts"].to_string().len() > 524288 {
        return Err("use the CLI for inputs over 512 KiB".into());
    }
    let preset = args["config"].as_str().map(suite).transpose()?;
    let config = preset.as_ref().unwrap_or(&args["config"]);
    let tasks = config["dataset"]
        .as_array()
        .map_or(0, |v| v.len() as u64)
        .saturating_mul(config["variants"].as_array().map_or(1, |v| v.len() as u64))
        .saturating_mul(config["repeats"].as_u64().unwrap_or(1));
    if tasks > 512 || (args.get("provider").is_some() && tasks > 64) {
        return Err("use the CLI above 512 offline predictions or 64 local predictions".into());
    }
    let experiment = Experiment::new(config)?;
    match name {
        "tapelint_experiment_plan" => {
            let plan = experiment.plan();
            let mut output = select(&plan, &["version", "calls"]);
            if config.get("controls").is_some() {
                output["grader"] = select(
                    &experiment.validate_grader()?,
                    &["passed", "gold", "positive", "negative"],
                );
            }
            if args.get("provider").is_some() {
                let run =
                    Run::new(&experiment, local(args)?).map_err(|_| "invalid local provider")?;
                output["preview"] = preview(run.preview(now()))?;
            }
            let tasks = plan["tasks"]
                .as_array()
                .ok_or("missing tasks")?
                .iter()
                .map(|task| select(task, &["slot", "key", "id", "variant", "replicate"]));
            page(args, output, tasks)
        }
        "tapelint_experiment" => scores(args, &experiment, &args["receipts"], false),
        "tapelint_experiment_run" => {
            let run = Run::new(&experiment, local(args)?).map_err(|_| "invalid local provider")?;
            let token = host_approval(|t, time| run.approved(t, time))?;
            let result = run
                .execute(&token)
                .await
                .map_err(|_| "local experiment failed")?;
            let mut output = scores(args, &experiment, &result["receipts"], true)?;
            output["stopped"] = result["stopped"].clone();
            Ok(output)
        }
        _ => Err("unknown tool".into()),
    }
}
