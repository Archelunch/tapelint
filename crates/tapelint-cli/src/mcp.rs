mod experiment;

use std::io::{self, BufRead, Write};
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{Value, json};
use tapelint_core::{TapelintConfig, format_json_with_status, lint_document_with_config};
use tapelint_eval::audit::{Audit, demo};
use tapelint_eval::study::{ComparisonOptions, Study};
use tapelint_parsers::{parse_file, parse_json_schema_str, parse_python_str, parse_typescript_str};
use tapelint_probe::doctor::{Plan, now};

static TOOLS: LazyLock<Value> = LazyLock::new(tool_definitions);

fn tool_definitions() -> Value {
    let mut tools = json!({
        "tools": [
            {
                "name": "tapelint_check",
                "annotations": {"readOnlyHint": true, "openWorldHint": false},
                "description": "Lint an LLM structured-output schema file (JSON Schema, Python Pydantic/dataclass/TypedDict/DSPy, or TypeScript/JS Zod/@ax-llm/ax/interface) or inline source string for possible field dependencies, prompt conflicts and decoder limits. Review findings against captured replies.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "path": {
                            "type": "string",
                            "description": "Path to a .json, .py, .ts, .tsx, or .js file to lint without executing user code."
                        },
                        "content": {
                            "type": "string",
                            "description": "Inline schema source text (use with `kind` when no file path is provided)."
                        },
                        "kind": {
                            "type": "string",
                            "enum": ["json", "python", "typescript"],
                            "description": "Parser kind when linting inline `content`."
                        },
                        "instructions": {
                            "type": "string",
                            "description": "Optional prompt instructions to check for prompt-vs-schema contradictions (TL008)."
                        },
                        "strict": {
                            "type": "boolean",
                            "description": "Treat warnings as failures."
                        }
                    }
                }
            },
        ]
    });
    for (name, help, fields) in [
        (
            "tapelint_replay",
            "Check saved JSONL offline. Supply records as text. Inspect summary and failures.",
            vec!["records"],
        ),
        (
            "tapelint_inspect",
            "Trace schema, order and application changes from saved JSONL offline. Use case_id for retries.",
            vec!["records"],
        ),
        (
            "tapelint_compare",
            "Compare two JSONL runs. Set identity only after reviewing changed schemas.",
            vec!["before", "after"],
        ),
        (
            "tapelint_demo",
            "Try a synthetic audit offline. Set case_id to counter-third for a valid reply with a wrong answer.",
            vec![],
        ),
        (
            "tapelint_audit_plan",
            "Preview synthetic controls for one model and provider route offline. Only items[].request is model input. Keep expected answers local.",
            vec!["model", "provider", "provider_name"],
        ),
        (
            "tapelint_audit",
            "Score saved JSONL from the matching audit plan offline. Inspect coverage and correctness separately from the key-order signature. For other data use tapelint_replay.",
            vec!["model", "provider", "provider_name", "records"],
        ),
        (
            "tapelint_plan",
            "Preview a local or hosted diagnostic without making calls.",
            vec!["profile", "config"],
        ),
        (
            "tapelint_probe",
            "Run a single host-approved local diagnostic. The host supplies approval.",
            vec!["config"],
        ),
    ] {
        let mut props = json!({});
        for field in &fields {
            props[field] = json!({"type":"string","maxLength":524288})
        }
        if matches!(name, "tapelint_audit_plan" | "tapelint_audit") {
            for key in ["model", "provider", "provider_name"] {
                props[key]["maxLength"] = json!(192);
            }
            props["model"]["description"] = json!("Requested model ID.");
            props["provider"]["description"] =
                json!("Requested provider tag, including endpoint suffix if used.");
            props["provider_name"]["description"] =
                json!("Expected provider display name in the receipt.");
            props["effort"] = json!({
                "type":"string",
                "enum":["default","none","minimal","low","medium","high","xhigh","max"],
                "description":"Use a supported reasoning effort or omit for the model default."
            });
        }
        if !matches!(name, "tapelint_probe" | "tapelint_plan") {
            props["case_id"] =
                json!({"type":"string","description":"Inspect one case, including all retries."});
            props["offset"] = json!({"type":"integer","minimum":0});
            props["limit"] = json!({"type":"integer","minimum":1,"maximum":20});
        }
        if fields.contains(&"records") {
            props["records"]["description"] =
                json!("Inline JSONL text, one case and attempt per line. Maximum 512 KiB.");
        }
        if name == "tapelint_compare" {
            props["identity"] = json!({"type":"boolean"});
            props["checks"] = json!({"type":"array","items":{"type":"string"},"minItems":1,"maxItems":18,"uniqueItems":true});
            props["varying"] = json!({"type":"string"});
        }
        let offline = name != "tapelint_probe";
        tools["tools"].as_array_mut().unwrap().push(json!({
            "name": name, "description": help,
            "annotations": {"readOnlyHint": offline, "openWorldHint": !offline},
            "inputSchema": {"type":"object","properties":props,"required":fields,"additionalProperties":false}
        }));
    }
    tools["tools"]
        .as_array_mut()
        .unwrap()
        .extend(experiment::tools());
    tools
}

fn scoped(file: &str) -> Result<std::path::PathBuf, String> {
    let root = std::env::current_dir()
        .and_then(|p| p.canonicalize())
        .map_err(|_| "invalid root")?;
    let path = Path::new(file)
        .canonicalize()
        .map_err(|_| "invalid input path")?;
    let relative = path
        .strip_prefix(&root)
        .map_err(|_| "input outside working directory")?;
    if relative
        .components()
        .any(|p| p.as_os_str().to_string_lossy().starts_with('.'))
        || !matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("py" | "ts" | "tsx" | "js" | "json")
        )
        || !path
            .metadata()
            .is_ok_and(|m| m.is_file() && m.len() <= 524288)
    {
        return Err("unsupported input file".into());
    }
    Ok(path)
}

fn handle_tapelint_check(args: &Value) -> Result<Value, String> {
    let instructions = args
        .get("instructions")
        .and_then(Value::as_str)
        .unwrap_or("");
    let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(false);

    let docs = if let Some(path_str) = args.get("path").and_then(Value::as_str) {
        parse_file(&scoped(path_str)?, instructions).map_err(|_| "invalid source")?
    } else if let Some(content) = args.get("content").and_then(Value::as_str) {
        let kind = args.get("kind").and_then(Value::as_str).unwrap_or("json");
        match kind {
            "json" => parse_json_schema_str(content, None, "InlineSchema", instructions)
                .map_err(|e| e.to_string())?,
            "python" => parse_python_str(content, None, instructions).map_err(|e| e.to_string())?,
            "typescript" => {
                parse_typescript_str(content, None, instructions).map_err(|e| e.to_string())?
            }
            other => {
                return Err(format!(
                    "unknown kind '{other}' (expected json, python, or typescript)"
                ));
            }
        }
    } else {
        return Err("provide either `path` or `content`".to_string());
    };

    let cfg = TapelintConfig::default();
    let reports: Vec<_> = docs
        .iter()
        .map(|doc| lint_document_with_config(doc, &cfg))
        .collect();
    let passed = reports.iter().all(|r| r.passed(strict));
    let json_text = format_json_with_status(&reports, passed);

    Ok(json!({
        "content": [
            {
                "type": "text",
                "text": json_text
            }
        ],
        "isError": !passed
    }))
}

/// Keep agent context bounded even if one trace contains many nested keys.
fn page(
    args: &Value,
    mut output: Value,
    rows: impl Iterator<Item = Value>,
) -> Result<Value, String> {
    let number = |key: &str, default: u64| {
        args.get(key)
            .map_or(Some(default), Value::as_u64)
            .ok_or("invalid paging parameter")
    };
    let offset = number("offset", 0)? as usize;
    let limit = number("limit", 5)? as usize;
    if !(1..=20).contains(&limit) {
        return Err("limit must be 1 to 20".into());
    }
    let id = args
        .get("case_id")
        .map(|s| s.as_str().ok_or("expected case_id string"))
        .transpose()?;
    let mut items = vec![];
    let mut remaining = 12000;
    let mut next = Value::Null;
    for mut row in rows
        .filter(|v| id.is_none_or(|key| v["id"] == key))
        .skip(offset)
    {
        let mut size = row.to_string().len();
        if size > 12000 {
            let id = row["id"].as_str().filter(|id| id.len() <= 256);
            row = json!({"id":id,"index":row["index"],"truncated":true,"hint":"Use the CLI for the full trace."});
            size = row.to_string().len();
        }
        if items.len() >= limit || size > remaining {
            next = json!(offset + items.len());
            break;
        }
        remaining -= size;
        items.push(row);
    }
    output["items"] = Value::Array(items);
    output["next_offset"] = next;
    Ok(output)
}

fn saved(name: &str, args: &Value, study: Study) -> Result<Value, String> {
    let inspect = name == "tapelint_inspect";
    let summary = study.replay()["summary"].take();
    let show_all = inspect || args.get("case_id").is_some();
    let rows = study
        .reports
        .iter()
        .filter(|r| {
            show_all
                || r.delivery != "pass"
                || r.parse != "pass"
                || r.schema != "pass"
                || [&r.target, &r.full, &r.application, &r.balance, &r.order]
                    .iter()
                    .any(|v| v.as_str() == "fail")
        })
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap();
            if !inspect {
                v.as_object_mut().unwrap().remove("trace");
            }
            v
        });
    page(
        args,
        json!({"summary":summary,"failures_only":!show_all}),
        rows,
    )
}

fn audit_page(args: &Value, mut report: Value, key: &str) -> Result<Value, String> {
    let Some(Value::Array(rows)) = report.as_object_mut().and_then(|m| m.remove(key)) else {
        return Err("invalid audit report".into());
    };
    page(args, report, rows.into_iter())
}

// One operator permit covers a single operation across all local tools in this process.
fn host_approval(approved: impl FnOnce(&str, u64) -> bool) -> Result<String, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    static USED: AtomicBool = AtomicBool::new(false);
    let token = std::env::var("TAPELINT_MCP_APPROVAL").map_err(|_| "host approval required")?;
    if !approved(&token, now()) || USED.swap(true, Ordering::SeqCst) {
        return Err("invalid or consumed approval".into());
    }
    Ok(token)
}

async fn evidence(name: &str, args: &Value) -> Result<Value, String> {
    // Probe rejects unapproved fields separately, with specific errors for credentials and paths.
    if name != "tapelint_probe" {
        let fields = &TOOLS["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|tool| tool["name"] == name)
            .ok_or("unknown tool")?["inputSchema"]["properties"];
        if args
            .as_object()
            .is_none_or(|m| m.keys().any(|k| fields.get(k).is_none()))
        {
            return Err("unexpected tool argument".into());
        }
    }
    let field = |key: &str| {
        args[key]
            .as_str()
            .filter(|v| v.len() <= 524288)
            .ok_or("missing or oversized argument")
    };
    let read = |key: &str| Study::read(field(key)?.as_bytes());
    let value = match name {
        "tapelint_replay" | "tapelint_inspect" => saved(name, args, read("records")?)?,
        "tapelint_compare" => {
            let opts: ComparisonOptions = serde_json::from_value(json!({
                "identity":args.get("identity").cloned().unwrap_or(json!(false)),
                "checks":args.get("checks").cloned().unwrap_or(json!([])),"varying":args["varying"]
            }))
            .map_err(|_| "invalid comparison options")?;
            if args.get("checks").is_some() && opts.checks.is_empty() {
                return Err("empty checks".into());
            }
            let mut report = read("before")?.compare_with(&read("after")?, &opts)?;
            let pairs = report["pairs"].take();
            report.as_object_mut().unwrap().remove("pairs");
            let all = args.get("case_id").is_some();
            report["failures_only"] = json!(!all);
            page(
                args,
                report,
                pairs
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|p| {
                        all || p["status"] != "matched"
                            || !p["failed_checks"].is_null()
                            || p.as_object().unwrap().values().any(|v| v == "loss")
                    })
                    .cloned(),
            )?
        }
        "tapelint_demo" => audit_page(args, demo(), "items")?,
        "tapelint_audit_plan" | "tapelint_audit" => {
            let effort = args
                .get("effort")
                .map_or(Ok("default"), |_| field("effort"))?;
            let audit = Audit::new(
                field("model")?,
                field("provider")?,
                field("provider_name")?,
                effort,
            )?;
            if name == "tapelint_audit_plan" {
                audit_page(args, audit.plan(), "tasks")?
            } else {
                audit_page(args, audit.score(field("records")?)?, "items")?
            }
        }
        "tapelint_plan" => Plan::read(field("profile")?, field("config")?)?.preview(now()),
        "tapelint_probe" => {
            if args.get("api_key_env").is_some() {
                return Err("API key is not configured for this endpoint".into());
            }
            if args.get("schema_path").is_some() {
                return Err("custom schemas require the configured MCP endpoint".into());
            }
            if args.as_object().is_none_or(|m| m.len() != 1) {
                return Err("expected only config".into());
            }
            let plan = Plan::read("local", field("config")?)?;
            let token = host_approval(|t, time| plan.approved(t, time))?;
            plan.execute(&token, None).await?
        }
        _ => experiment::call(name, args).await?,
    };
    Ok(json!({"content":[{"type":"text","text":value.to_string()}],"isError":false}))
}

pub async fn handle_rpc_request(req: &Value) -> Option<Value> {
    let id = req.get("id").cloned();
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");

    // JSON-RPC notifications have no `id` and expect no reply.
    let id = id?;

    let result = match method {
        "initialize" => Ok(json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {
                "tools": {}
            },
            "serverInfo": {
                "name": "tapelint",
                "version": env!("CARGO_PKG_VERSION")
            }
        })),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(TOOLS.clone()),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match name {
                "tapelint_check" => handle_tapelint_check(&args).map_err(|msg| (-32602, msg)),
                _ => evidence(name, &args).await.map_err(|msg| (-32602, msg)),
            }
        }
        other => Err((-32601, format!("method not found: {other}"))),
    };

    Some(match result {
        Ok(res) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": res
        }),
        Err((code, message)) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": code,
                "message": message
            }
        }),
    })
}

/// Run the stdio JSON-RPC 2.0 MCP server loop until EOF.
pub async fn run_mcp_stdio() -> io::Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    use std::io::Read;
    let mut input = stdin.lock();
    loop {
        let mut line = String::new();
        let count = input.by_ref().take(2097153).read_line(&mut line)?;
        if count == 0 {
            break;
        }
        if count > 2097152 {
            return Err(io::Error::other("oversized request"));
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(trimmed) {
            Ok(req) => handle_rpc_request(&req).await,
            Err(err) => Some(json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": {
                    "code": -32700,
                    "message": format!("parse error: {err}")
                }
            })),
        };
        if let Some(resp) = response {
            serde_json::to_writer(&mut out, &resp).map_err(|e| io::Error::other(e.to_string()))?;
            out.write_all(b"\n")?;
            out.flush()?;
        }
    }
    Ok(())
}
