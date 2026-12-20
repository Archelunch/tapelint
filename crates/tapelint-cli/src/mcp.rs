use std::io::{self, BufRead, Write};
use std::path::Path;

use serde_json::{Value, json};
use tapelint_core::{TapelintConfig, format_json, lint_document_with_config};
use tapelint_parsers::{parse_file, parse_json_schema_str, parse_python_str, parse_typescript_str};
use tapelint_probe::{
    ProbeConfig, run_all_probes, run_key_order_probe, run_load_probe, run_prefix_probe,
    run_starvation_probe,
};

fn tool_definitions() -> Value {
    json!({
        "tools": [
            {
                "name": "tapelint_check",
                "description": "Lint an LLM structured-output schema file (JSON Schema, Python Pydantic/dataclass/TypedDict/DSPy, or TypeScript/JS Zod/@ax-llm/ax/interface) or inline source string for causal key-order inversions, conclusion collapse, hard reasoning constraints, and decoder hazards.",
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
            {
                "name": "tapelint_probe",
                "description": "Run live wire-order, reasoning-budget starvation, or concurrent load probes against an OpenAI-compatible/OpenRouter/vLLM endpoint. Reads credentials exclusively from the named environment variable.",
                "inputSchema": {
                    "type": "object",
                    "required": ["base_url", "model"],
                    "properties": {
                        "base_url": {
                            "type": "string",
                            "description": "OpenAI-compatible base URL (for example, https://openrouter.ai/api/v1 or http://localhost:8000/v1)."
                        },
                        "model": {
                            "type": "string",
                            "description": "Model identifier to probe."
                        },
                        "api_key_env": {
                            "type": "string",
                            "description": "Environment variable holding the API key (default: OPENROUTER_API_KEY)."
                        },
                        "mode": {
                            "type": "string",
                            "enum": ["key-order", "prefix-proof", "starvation", "load", "all"],
                            "description": "Probe mode to run (default: key-order). Prefix-proof makes three requests per repetition and is excluded from all."
                        },
                        "reps": {
                            "type": "integer",
                            "description": "Number of probe repetitions (default: 4)."
                        },
                        "max_tokens": {
                            "type": "integer",
                            "description": "Completion max_tokens cap (default: 2048)."
                        },
                        "reserve": {
                            "type": "integer",
                            "description": "Reserved JSON tail tokens for starvation probe (default: 256)."
                        },
                        "schema_path": {
                            "type": "string",
                            "description": "Optional path to a custom JSON Schema file for key-order probing."
                        }
                    }
                }
            }
        ]
    })
}

fn handle_tapelint_check(args: &Value) -> Result<Value, String> {
    let instructions = args
        .get("instructions")
        .and_then(Value::as_str)
        .unwrap_or("");
    let strict = args.get("strict").and_then(Value::as_bool).unwrap_or(false);

    let docs = if let Some(path_str) = args.get("path").and_then(Value::as_str) {
        parse_file(Path::new(path_str), instructions).map_err(|e| e.to_string())?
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

    let cfg = if let Some(path_str) = args.get("path").and_then(Value::as_str) {
        TapelintConfig::discover(Path::new(path_str))
            .ok()
            .flatten()
            .map(|(_, c)| c)
            .unwrap_or_default()
    } else {
        TapelintConfig::default()
    };

    let reports: Vec<_> = docs
        .iter()
        .map(|doc| lint_document_with_config(doc, &cfg))
        .collect();
    let passed = reports.iter().all(|r| r.passed(strict));
    let json_text = format_json(&reports);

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

async fn handle_tapelint_probe(args: &Value) -> Result<Value, String> {
    let base_url = args
        .get("base_url")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument `base_url`".to_string())?
        .to_string();
    let model = args
        .get("model")
        .and_then(Value::as_str)
        .ok_or_else(|| "missing required argument `model`".to_string())?
        .to_string();
    let api_key_env = args
        .get("api_key_env")
        .and_then(Value::as_str)
        .unwrap_or("OPENROUTER_API_KEY");
    let api_key = std::env::var(api_key_env).unwrap_or_else(|_| "EMPTY".to_string());

    let mode = args
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("key-order");
    let reps = args.get("reps").and_then(Value::as_u64).unwrap_or(4) as usize;
    let max_tokens = args
        .get("max_tokens")
        .and_then(Value::as_u64)
        .unwrap_or(2048) as u32;
    let reserve_tokens = args.get("reserve").and_then(Value::as_u64).unwrap_or(256) as u32;

    let schema = if let Some(sp) = args.get("schema_path").and_then(Value::as_str) {
        let raw = std::fs::read_to_string(sp)
            .map_err(|e| format!("failed to read schema_path '{sp}': {e}"))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid JSON in schema_path '{sp}': {e}"))?;
        Some(val)
    } else {
        None
    };

    let cfg = ProbeConfig {
        base_url,
        model,
        api_key,
        reps: reps.max(1),
        concurrency: reps.clamp(1, 4),
        max_tokens,
        reserve_tokens,
        schema,
        ..ProbeConfig::default()
    };

    let (healthy, report_json) = match mode {
        "key-order" => {
            let r = run_key_order_probe(&cfg).await.map_err(|e| e.to_string())?;
            (
                r.healthy,
                serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?,
            )
        }
        "prefix-proof" => {
            let r = run_prefix_probe(&cfg).await.map_err(|e| e.to_string())?;
            (
                r.healthy,
                serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?,
            )
        }
        "starvation" => {
            let r = run_starvation_probe(&cfg)
                .await
                .map_err(|e| e.to_string())?;
            (
                r.healthy,
                serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?,
            )
        }
        "load" => {
            let r = run_load_probe(&cfg).await.map_err(|e| e.to_string())?;
            (
                r.healthy,
                serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?,
            )
        }
        "all" => {
            let r = run_all_probes(&cfg).await.map_err(|e| e.to_string())?;
            (
                r.healthy,
                serde_json::to_string_pretty(&r).map_err(|e| e.to_string())?,
            )
        }
        other => {
            return Err(format!(
                "unknown probe mode '{other}' (expected key-order, prefix-proof, starvation, load, or all)"
            ));
        }
    };

    Ok(json!({
        "content": [
            {
                "type": "text",
                "text": report_json
            }
        ],
        "isError": !healthy
    }))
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
        "tools/list" => Ok(tool_definitions()),
        "tools/call" => {
            let params = req.get("params").cloned().unwrap_or(Value::Null);
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            match name {
                "tapelint_check" => handle_tapelint_check(&args).map_err(|msg| (-32602, msg)),
                "tapelint_probe" => handle_tapelint_probe(&args)
                    .await
                    .map_err(|msg| (-32602, msg)),
                other => Err((-32602, format!("unknown tool '{other}'"))),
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

    for line_res in stdin.lock().lines() {
        let line = line_res?;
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
