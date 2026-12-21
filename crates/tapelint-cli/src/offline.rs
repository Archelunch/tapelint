use crate::experiment::{Design, outcome};
use clap::{Args, ValueEnum};
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{BufReader, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use tapelint_eval::{
    Evaluator, Record, parse,
    study::{ComparisonOptions, METRICS, Study},
};

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum Format {
    Text,
    Json,
    Html,
}
#[derive(Debug, Args)]
pub struct Input {
    #[command(flatten)]
    design: Design,
    file: PathBuf,
    /// Emit one JSON report per independent row without storing a study.
    #[arg(long, conflicts_with = "format")]
    stream: bool,
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
    /// Fail CI on malformed replies, failed checks or missing labeled evidence.
    #[arg(long)]
    strict: bool,
}
#[derive(Debug, Args)]
pub struct Comparison {
    #[command(flatten)]
    design: Design,
    before: PathBuf,
    after: PathBuf,
    #[arg(long, value_enum, default_value = "text")]
    format: Format,
    /// Explicitly attest that the same pointers have the same meaning across schemas.
    #[arg(long,value_parser=["identity"])]
    mapping: Option<String>,
    /// Write a synthetic failing test for the first value regression.
    #[arg(long)]
    export: Option<PathBuf>,
    /// One condition intentionally varied between runs, e.g. provider or temperature.
    #[arg(long)]
    varying: Option<String>,
    /// Check these outcomes only (comma-separated). Prefix with first_ for initial attempts.
    #[arg(long, value_delimiter = ',')]
    checks: Vec<String>,
    /// Fail CI on selected losses, incomplete pairs or unavailable required evidence.
    #[arg(long)]
    strict: bool,
}
fn load(path: &Path) -> Result<Study, String> {
    let file = File::open(path).map_err(|_| "cannot read study")?;
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err("expected regular file".into());
    }
    Study::read(BufReader::new(file))
}
fn scored<'a>(r: &'a Value, name: &str) -> &'a str {
    if r[name] == "pass"
        && ["delivery", "parse", "schema"]
            .iter()
            .any(|k| r[k] == "fail")
    {
        "fail (value passed)"
    } else {
        r[name].as_str().unwrap_or("unknown")
    }
}
fn regression(text: &mut String, d: &Value, label: &str) {
    *text += &format!(
        "  {label} regression {} #{} · {} · failed {} · paths {}\n",
        d["id"], d["replicate"], d["stage"], d["failed_checks"], d["paths"]
    );
}
fn render(v: &Value, inspect: bool) -> String {
    let mut text = String::new();
    if let Some(profiles) = v["profiles"]
        .as_object()
        .filter(|_| v["comparisons"].is_object())
    {
        for (name, p) in profiles {
            text += &format!(
                "\n{name:?} · {} sent · stopped {}\n",
                p["sent"], p["stopped"]
            );
            text += &render(&p["report"], inspect);
            if let Some(c) = v["comparisons"].get(name) {
                text += &render(c, false);
            }
        }
        text += &format!(
            "Batch · {} sent · {} µUSD debited · stopped {}\n",
            v["sent"], v["debited_micros"], v["stopped"]
        );
    } else if let Some(comparisons) = v["comparisons"].as_array() {
        for c in comparisons {
            if let Some(name) = c.get("schema_variant") {
                text += &format!("{name} · ");
            }
            text += &format!(
                "{} vs {} · {} · all checks +{} −{} ({} unknown) · correctness +{} −{} ({} unknown) · {} ({})\n",
                c["variant"],
                c["baseline"],
                c["scope"],
                c["gain"],
                c["loss"],
                c["unknown"],
                c["correctness"]["gain"],
                c["correctness"]["loss"],
                c["correctness"]["unknown"],
                c["recommendation"],
                c["reason"]
            );
            for d in c["losses"].as_array().into_iter().flatten() {
                regression(&mut text, d, "overall");
            }
            for d in c["correctness"]["losses"].as_array().into_iter().flatten() {
                regression(&mut text, d, "correctness");
            }
        }
        if v["grader_valid"] == false {
            text += "Grader validation failed. Check the controls.\n";
        }
        for r in v["summary"]
            .as_array()
            .or_else(|| v["candidate"].as_array())
            .into_iter()
            .flatten()
        {
            text += &format!(
                "{} · {} planned · {} sent · {} accepted ({} unknown) · {} correct ({} unknown) · {} passed all checks\n",
                r["variant"],
                r["planned"],
                r["sent"],
                r["acceptance"]["passed"],
                r["acceptance"]["unknown"],
                r["correctness"]["passed"],
                r["correctness"]["unknown"],
                r["passed"]
            );
        }
        if inspect {
            for row in v["rows"].as_array().into_iter().flatten() {
                text += &format!(
                    "  {} #{} {} · accepted {} · correct {} · checks {} · differences {}\n",
                    row["id"],
                    row["replicate"],
                    row["variant"],
                    row["accepted"],
                    row["correct"],
                    row["checks"],
                    row["report"]["diff"]
                );
            }
        }
        if let Some(reason) = v["execution"]["stopped"].as_str() {
            text += &format!("Stopped {reason:?}\n");
        }
    } else if v["gold"].is_number() {
        text += &format!(
            "Grader {} · {} gold · {} additional positives · {} negatives\n",
            if v["passed"] == true {
                "passed"
            } else {
                "failed"
            },
            v["gold"],
            v["positive"],
            v["negative"]
        );
        for issue in v["issues"].as_array().into_iter().flatten() {
            text += &format!("  {issue}\n");
        }
        for row in v["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|r| r["passed"] != true)
        {
            text += &format!(
                "  {} {} {} · expected {} · observed {} · schema valid {} · failed {}\n",
                row["id"],
                row["variant"],
                row["kind"],
                row["expected_pass"],
                row["observed_pass"],
                row["schema_valid"],
                row["failed_checks"]
            );
        }
    } else if let Some(rows) = v["pairs"].as_array() {
        for pair in rows {
            for d in pair["losses"].as_array().into_iter().flatten() {
                regression(&mut text, d, d["phase"].as_str().unwrap_or("attempt"));
            }
        }
        text += &format!(
            "{} matched · {} missing · {} excluded\n",
            v["matched"], v["missing"], v["excluded"]
        );
        for k in METRICS
            .iter()
            .flat_map(|m| [m.to_string(), format!("first_{m}")])
        {
            if k.starts_with("first_")
                && v[&k] == v[k.trim_start_matches("first_")]
                && v[&k]["loss"] == 0
            {
                continue;
            }
            let m = &v[&k];
            text += &format!(
                "{k}  {} → {}  gains {}  losses {}  unknown {}\n",
                m["before"], m["after"], m["gain"], m["loss"], m["unknown"]
            );
        }
        for p in rows {
            if !p["failed_checks"].is_null() {
                text += &format!(
                    "  failed {} first attempts {} final attempts {} first differences {}\n",
                    p["failed_checks"], p["first_indices"], p["last_indices"], p["first_paths"]
                );
            }
            if p["changed"].as_array().is_some_and(|v| !v.is_empty()) {
                text += &format!("  changed {}\n", p["changed"]);
            }
            text += &format!(
                "{} #{}  {}  target {}  record {}  {}\n",
                p["id"], p["replicate"], p["status"], p["target"], p["full"], p["paths"]
            )
        }
    } else if v["reports"].is_array() {
        text += &format!("{}\n", v["summary"]);
        if inspect {
            for g in v["routes"].as_array().unwrap() {
                text += &format!(
                    "{}  root {}  nested {}\n",
                    g["route"], g["root"], g["nested"]
                )
            }
        }
        for r in v["reports"].as_array().unwrap() {
            text += &format!(
                "{} #{} attempt {}  {}  schema {}  target {}  record {}  application {}  balance {}  differences {}  invalid {}  broken {}\n",
                r["id"],
                r["replicate"],
                r["index"],
                r["diagnosis"]["symptom"],
                r["schema"],
                scored(r, "target"),
                scored(r, "full"),
                r["application"],
                r["balance"],
                r["diff"],
                r["invalid"],
                r["broken"]
            );
            text += &format!(
                "  delivery {} parse {} reason {} order {}\n",
                r["delivery"], r["parse"], r["reason"], r["order"]
            );
            if inspect {
                let t = &r["trace"];
                text += &format!(
                    "  first {}  changes {}  missing {}  basis {}\n",
                    t["first"], t["changes"], t["missing"], t["basis"]
                );
                for (p, o) in t["orders"].as_object().unwrap() {
                    text += &format!(
                        "  {p:?}  {} → {}  {}\n",
                        o["requested"], o["observed"], o["pattern"]
                    )
                }
            }
        }
    }
    if text.is_empty() {
        return format!("{v}\n");
    }
    text
}
pub fn output(result: Result<(Value, bool), String>, format: Format, inspect: bool) -> ExitCode {
    let (value, fail) = match result {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    match format {
        Format::Json => println!("{value}"),
        Format::Text => print!("{}", render(&value, inspect)),
        Format::Html => {
            let escaped = render(&value, inspect)
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            println!(
                r#"<!doctype html><meta charset="utf-8"><meta name="viewport" content="width=device-width"><title>Tapelint report</title><style>body{{margin:4vw;background:#fcfaf6;color:#192b30;font:16px system-ui}}pre{{white-space:pre-wrap;overflow-wrap:anywhere;line-height:1.7;border-left:4px solid #17745e;padding-left:1em}}</style><h1>Tapelint · saved evidence</h1><pre>{escaped}</pre>"#
            )
        }
    }
    ExitCode::from(u8::from(fail))
}
fn failed(r: &tapelint_eval::Report) -> bool {
    r.delivery != "pass"
        || r.schema != "pass"
        || r.application == "fail"
        || r.full == "fail"
        || r.balance == "fail"
        || r.target == "unknown"
}
fn stream(args: &Input) -> Result<bool, String> {
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    let mut e = Evaluator::default();
    let mut fail = false;
    let file = File::open(&args.file).map_err(|_| "cannot read study")?;
    Study::visit(BufReader::new(file), |row, _| {
        let report = e.score(row)?;
        fail |= failed(&report);
        serde_json::to_writer(&mut out, &report).map_err(|_| "cannot write report")?;
        writeln!(out).map_err(|_| "cannot write report")
    })?;
    out.flush().map_err(|_| "cannot flush reports")?;
    Ok(args.strict && fail)
}
pub fn run(args: Input, inspect: bool) -> ExitCode {
    if args.design.selected() {
        let result = if args.stream {
            Err("streaming accepts standalone Study records only".into())
        } else {
            args.design.replay(&args.file, None)
        };
        return output(
            result.map(|v| outcome(v, args.strict)),
            args.format,
            inspect,
        );
    }
    if args.stream {
        return match stream(&args) {
            Ok(fail) => ExitCode::from(u8::from(fail)),
            Err(e) => {
                eprintln!("{e}");
                ExitCode::from(2)
            }
        };
    }
    output(
        load(&args.file).map(|s| (s.replay(), args.strict && s.reports.iter().any(failed))),
        args.format,
        inspect,
    )
}
pub fn compare(args: Comparison) -> ExitCode {
    if args.design.selected() {
        let result = if args.export.is_some()
            || args.mapping.is_some()
            || args.varying.is_some()
            || !args.checks.is_empty()
        {
            Err("experiment comparison uses checks and mapping from the design".into())
        } else {
            args.design.replay(&args.after, Some(&args.before))
        };
        return output(result.map(|v| outcome(v, args.strict)), args.format, false);
    }
    let result = (|| -> Result<_, String> {
        let x = load(&args.before)?;
        let y = load(&args.after)?;
        let v = x.compare_with(
            &y,
            &ComparisonOptions {
                identity: args.mapping.is_some(),
                varying: args.varying,
                checks: args.checks,
            },
        )?;
        if let Some(path) = args.export {
            export(&args.after, &path, &v)?
        }
        let fail = args.strict && v["passed"] != true;
        Ok((v, fail))
    })();
    output(result, args.format, false)
}
fn export(source: &Path, out: &Path, result: &Value) -> Result<(), String> {
    use std::io::BufRead;
    let p = result["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["full"] == "loss" && p["paths"][0].is_string())
        .ok_or("no exportable value regression")?;
    let n = p["attempts"][1]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .as_u64()
        .unwrap() as usize;
    let input = BufReader::new(File::open(source).map_err(|_| "cannot reopen study")?)
        .lines()
        .filter(|s| !s.as_ref().is_ok_and(|l| l.trim().is_empty()))
        .nth(n)
        .ok_or("missing example")?
        .map_err(|_| "unreadable example")?;
    let row = Record::read(&input)?;
    let path = p["paths"][0].as_str().unwrap();
    let raw = parse(row.attempt.raw.as_deref().ok_or("missing raw reply")?)?;
    let expected = row.case.expected.ok_or("missing label")?;
    if raw.pointer(path) == expected.pointer(path) {
        return Err("study changed".into());
    }
    let mut names = indexmap::IndexMap::new();
    let clean_expected = redact(&expected, &mut names);
    let mut clean_raw = redact(&raw, &mut names);
    let ptr = clean_pointer(path, &names)?;
    if let Some(v) = clean_raw.pointer_mut(&ptr)
        && let Some(reference) = clean_expected.pointer(&ptr)
        && v == reference
    {
        *v = match reference {
            Value::String(_) => json!("changed"),
            Value::Number(_) => json!(1),
            Value::Bool(_) => json!(true),
            _ => return Err("unsupported mismatch".into()),
        }
    }
    let mut case = json!({"id":"regression","schema":true,"expected":clean_expected});
    if clean_expected.pointer(&ptr).is_some() {
        case["targets"] = json!([ptr]);
    }
    if let Some(balance) = row.case.balance {
        case["balance"] = json!(clean_pointer(&balance, &names)?);
    }
    let test = json!({"version":1,"case":case,"attempt":{"raw":clean_raw.to_string()}}).to_string();
    let r = Evaluator::default().evaluate(&test)?;
    if r.full != "fail"
        || !r.diff.iter().any(|path| path == &ptr)
        || (p["balance"] == "loss" && r.balance != "fail")
    {
        return Err("synthetic test did not reproduce mismatch".into());
    }
    let mut file = File::create_new(out).map_err(|_| "choose a new writable test path")?;
    writeln!(file, "{test}").map_err(|_| "could not write test".into())
}

type Names = indexmap::IndexMap<String, String>;
fn redact(v: &Value, names: &mut Names) -> Value {
    match v {
        Value::Object(obj) => Value::Object(
            obj.iter()
                .map(|(key, child)| {
                    let i = names.len();
                    let name = names
                        .entry(key.clone())
                        .or_insert_with(|| match key.as_str() {
                            "steps" | "before" | "after" | "delta" | "total" => key.clone(),
                            _ => format!("field{i}"),
                        })
                        .clone();
                    (name, redact(child, names))
                })
                .collect(),
        ),
        Value::Array(rows) => Value::Array(rows.iter().map(|row| redact(row, names)).collect()),
        Value::Number(_) => json!(0),
        Value::String(_) => json!("value"),
        Value::Bool(_) => json!(false),
        Value::Null => Value::Null,
    }
}
fn clean_pointer(path: &str, names: &Names) -> Result<String, String> {
    let mut ptr = String::new();
    for part in path.split('/').skip(1) {
        let key = part.replace("~1", "/").replace("~0", "~");
        ptr.push('/');
        if let Some(name) = names.get(&key) {
            ptr.push_str(name)
        } else if key.parse::<usize>().is_ok() {
            ptr.push_str(&key)
        } else {
            return Err("invalid pointer".into());
        }
    }
    Ok(ptr)
}
