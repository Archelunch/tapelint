use serde_json::{Value, json};
use tapelint_eval::{
    experiment::{Experiment, suite},
    parse,
};
use tapelint_probe::{
    doctor::now,
    inference::{self, Batch, Detection, Run, capture},
};

fn lines(text: &str) -> Result<Value, String> {
    if text.len() > 64 * 1024 * 1024 {
        return Err("split JSONL into smaller batches".into());
    }
    text.lines()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty())
        .map(|(i, s)| {
            if i >= 100_000 {
                return Err("too many rows".into());
            }
            parse(s).map_err(|err| format!("line {}: {err}", i + 1))
        })
        .collect()
}

fn records(value: &Value) -> Result<Value, String> {
    match value.as_str() {
        Some(text) => lines(text),
        None => Ok(value.clone()),
    }
}

// Preserve schema order before a JavaScript object can reorder integer keys.
// Retain only generation settings and the schema. Never pass headers or messages on.
fn wire_request(text: &str) -> Result<Value, String> {
    let body = parse(text)?;
    if !body.is_object() || !matches!(body.get("stream"), None | Some(Value::Bool(false))) {
        return Err("expected a non-streaming JSON request".into());
    }
    let responses = body.get("input").is_some();
    let mut request = json!({});
    for key in [
        "model",
        "temperature",
        "top_p",
        "top_k",
        "seed",
        "max_tokens",
        "max_output_tokens",
        "max_completion_tokens",
        "reasoning_effort",
    ] {
        if body[key].is_number() || body[key].is_string() {
            request[key] = body[key].clone()
        }
    }
    for key in ["effort", "max_tokens"] {
        let val = &body["reasoning"][key];
        if val.is_number() || val.is_string() {
            request["reasoning"][key] = val.clone()
        }
    }
    if responses {
        if let Some(schema) = body.pointer("/text/format/schema") {
            request["text"] = json!({"format":{"schema":schema}})
        }
    } else if let Some(schema) = body.pointer("/response_format/json_schema/schema") {
        request["response_format"] = json!({"json_schema":{"schema":schema}})
    }
    Ok(json!({"kind":if responses{"responses"}else{"openai"},"request":request.to_string()}))
}

fn execute<T: std::future::Future<Output = Result<Value, String>>>(
    future: T,
) -> Result<Value, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "cannot start provider runtime")?
        .block_on(future)
}

pub(super) fn call(input: &str, allow_io: bool) -> Result<String, String> {
    // The host encodes the envelope. External JSONL and provider bodies use strict parsing.
    if input.len() > 256 * 1024 * 1024 {
        return Err("split experiment into smaller batches".into());
    }
    let v: Value = serde_json::from_str(input).map_err(|_| "invalid experiment arguments")?;
    let token = match v.get("approve") {
        Some(val) if allow_io => Some(val.as_str().ok_or("expected approval string")?),
        Some(_) => return Err("use async dispatch".into()),
        None => None,
    };
    let op = v["op"].as_str().ok_or("missing operation")?;
    let result = match op {
        "wire_request" => {
            wire_request(v["text"].as_str().ok_or("expected original request text")?)?
        }
        "wire_row" => {
            let mut record = v["record"].clone();
            if !record["attempt"].is_object() {
                return Err("missing captured attempt".into());
            }
            record["attempt"]["request"] = parse(v["request"].as_str().ok_or("missing request")?)?;
            Value::String(record.to_string())
        }
        "lines" => lines(v["text"].as_str().ok_or("missing JSONL")?)?,
        "suite" => suite(v["name"].as_str().ok_or("missing suite name")?)?,
        "capture" => {
            let mut attempt = capture(
                v["kind"].as_str().ok_or("missing provider kind")?,
                &parse(v["body"].as_str().ok_or("missing body")?)?,
            )?;
            if let Some(request) = v.get("request") {
                let mut meta = tapelint_eval::Attempt {
                    request: Some(request.clone()),
                    ..Default::default()
                };
                meta.apply_request()?;
                attempt["request"] = request.clone();
            }
            attempt
        }
        "detect" => {
            let d = Detection::new(&v["provider"])?;
            match token {
                None => d.preview(now()),
                Some(t) => execute(d.execute(t))?,
            }
        }
        "batch" | "validate" | "study_records" | "normalize" | "plan" | "score"
        | "compare_runs" | "provider" => {
            let mut input = v["config"].clone();
            let data = input.as_object_mut().and_then(|o| o.remove("dataset"));
            let mut config = parse(&input.to_string())?;
            if let Some(data) = data {
                config["dataset"] = if let Some(text) = data.as_str() {
                    lines(text)?
                } else {
                    data
                };
            }
            let exp = Experiment::new(&config)?;
            match op {
                "plan" => exp.plan(),
                "validate" => exp.validate_grader()?,
                "batch" => {
                    let n = v
                        .get("concurrency")
                        .map(|n| {
                            n.as_u64()
                                .and_then(|x| x.try_into().ok())
                                .ok_or("invalid concurrency")
                        })
                        .transpose()?
                        .unwrap_or(1);
                    let stop = v
                        .get("stop_micros")
                        .map(|n| n.as_u64().ok_or("invalid stop_micros"))
                        .transpose()?;
                    let batch = Batch::new(&exp, &v["providers"], n, &records(&v["checkpoint"])?)?
                        .with_stop_micros(stop)?;
                    let offline = v["offline"] == true;
                    if offline
                        && token.is_none()
                        && let Some(profile) = v.get("profile")
                    {
                        return Ok(batch
                            .profile_receipts(profile.as_str().ok_or("invalid profile")?)?
                            .to_string());
                    }
                    if !offline && token.is_none() {
                        batch.preview(now())
                    } else {
                        let mut result = match token {
                            Some(_) if offline => {
                                return Err("offline replay cannot dispatch".into());
                            }
                            Some(t) => match v.get("save") {
                                Some(path) => execute(inference::execute_saved(
                                    &batch,
                                    t,
                                    path.as_str().ok_or("invalid save path")?.as_ref(),
                                ))?,
                                None => execute(batch.execute(t))?,
                            },
                            None => batch.snapshot(),
                        };
                        let mut report = inference::report(&exp, &result)?;
                        if !offline {
                            report["checkpoint"] = result["checkpoint"].take();
                        }
                        report
                    }
                }
                "compare_runs" => exp.compare_runs(
                    &exp.receipts(&records(&v["baseline"])?)?,
                    &exp.receipts(&records(&v["candidate"])?)?,
                )?,
                "provider" => {
                    let run = Run::new(&exp, &v["provider"])?;
                    match token {
                        None => run.preview(now()),
                        Some(t) => execute(run.execute(t))?,
                    }
                }
                _ => {
                    let rows = exp.receipts(&records(&v["records"])?)?;
                    if op == "study_records" {
                        return Ok(exp.study_records(&rows, v["variant"].as_str())?.to_string());
                    }
                    if op == "normalize" {
                        exp.records(&rows)?;
                        return Ok(rows.to_string());
                    }
                    exp.score_with(&rows, |task, _| {
                        let key = task["key"].as_str().unwrap();
                        if v["grades"].is_null() {
                            Ok(json!({}))
                        } else {
                            v["grades"]
                                .get(key)
                                .cloned()
                                .ok_or("missing custom grade".into())
                        }
                    })?
                }
            }
        }
        _ => return Err("unknown operation".into()),
    };
    Ok(result.to_string())
}
