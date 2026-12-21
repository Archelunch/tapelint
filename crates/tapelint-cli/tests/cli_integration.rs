mod support;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

fn bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_tapelint"))
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn check_pydantic_clean_passes_zero_issues() {
    let out = Command::new(bin())
        .args([
            "check",
            "--strict",
            "--format",
            "json",
            fixture("pydantic_clean_pass.py").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert!(
        out.status.success(),
        "expected pass, stderr={}, stdout={}",
        String::from_utf8_lossy(&out.stderr),
        String::from_utf8_lossy(&out.stdout)
    );
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(val["summary"]["errors"], 0);
    assert_eq!(val["summary"]["warnings"], 0);
    assert_eq!(val["summary"]["infos"], 0);
}

#[test]
fn check_pydantic_fail_detects_tl001_tl004_tl009() {
    let out = Command::new(bin())
        .args([
            "check",
            "--format",
            "json",
            fixture("pydantic_alphabetical_fail.py").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert!(out.status.success());
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule_ids: Vec<String> = val["reports"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["issues"].as_array().unwrap().iter())
        .map(|i| i["rule_id"].as_str().unwrap().to_string())
        .collect();
    assert!(rule_ids.contains(&"TL001".to_string()), "{rule_ids:?}");
    assert!(rule_ids.contains(&"TL004".to_string()), "{rule_ids:?}");
    assert!(rule_ids.contains(&"TL009".to_string()), "{rule_ids:?}");
}

#[test]
fn check_zod_and_interface_fail_and_clean() {
    let fail = Command::new(bin())
        .args([
            "check",
            "--format",
            "json",
            fixture("zod_fail.ts").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert!(fail.status.success());
    let val: serde_json::Value = serde_json::from_slice(&fail.stdout).unwrap();
    let rule_ids: Vec<String> = val["reports"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["issues"].as_array().unwrap().iter())
        .map(|i| i["rule_id"].as_str().unwrap().to_string())
        .collect();
    assert!(rule_ids.contains(&"TL002".to_string()), "{rule_ids:?}");
    assert!(rule_ids.contains(&"TL009".to_string()), "{rule_ids:?}");

    let clean = Command::new(bin())
        .args([
            "check",
            "--strict",
            fixture("zod_clean.ts").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert!(
        clean.status.success(),
        "stdout={}",
        String::from_utf8_lossy(&clean.stdout)
    );
}

#[test]
fn check_ax_signature_fail_caught_with_strict() {
    let out = Command::new(bin())
        .args([
            "check",
            "--strict",
            "--format",
            "json",
            fixture("ax_signature_fail.ts").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert_eq!(out.status.code(), Some(1));
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let rule_ids: Vec<String> = val["reports"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|r| r["issues"].as_array().unwrap().iter())
        .map(|i| i["rule_id"].as_str().unwrap().to_string())
        .collect();
    assert!(rule_ids.contains(&"TL001".to_string()) || rule_ids.contains(&"TL004".to_string()));
}

#[test]
fn check_json_invoice_dto_passes_and_sarif_valid() {
    let dto = Command::new(bin())
        .args([
            "check",
            "--strict",
            fixture("invoice_dto.json").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint");
    assert!(dto.status.success());

    let sarif = Command::new(bin())
        .args([
            "check",
            "--format",
            "sarif",
            fixture("alphabetical_ledger.json").to_str().unwrap(),
        ])
        .output()
        .expect("run tapelint sarif");
    assert!(sarif.status.success());
    let val: serde_json::Value = serde_json::from_slice(&sarif.stdout).unwrap();
    assert_eq!(val["version"], "2.1.0");
    assert_eq!(val["runs"][0]["tool"]["driver"]["name"], "tapelint");
    assert!(
        val["runs"][0]["results"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["ruleId"] == "TL001" && r["level"] == "warning")
    );
}

#[test]
fn check_fix_repairs_alphabetical_json_schema() {
    let tmp_dir = std::env::temp_dir().join(format!("tapelint_fix_test_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();
    let tmp_file = tmp_dir.join("ledger.json");
    std::fs::copy(fixture("alphabetical_ledger.json"), &tmp_file).unwrap();

    let out = Command::new(bin())
        .args(["check", "--fix", "--strict", tmp_file.to_str().unwrap()])
        .output()
        .expect("run tapelint --fix");
    assert!(
        out.status.success(),
        "expected fixed schema to pass cleanly; stdout={}, stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn budget_command_outputs_json_and_snippet() {
    let out = Command::new(bin())
        .args([
            "budget",
            "--max-tokens",
            "8192",
            "--reserve",
            "256",
            "--target",
            "vllm",
            "--schema",
            fixture("alphabetical_ledger.json").to_str().unwrap(),
            "--format",
            "json",
        ])
        .output()
        .expect("run tapelint budget");
    assert!(out.status.success());
    let val: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(val["reasoning_max_tokens"], 7936);
    assert!(val["config_snippet"].as_str().unwrap().contains("7936"));
    assert!(val["upstream_note"].as_str().unwrap().contains("vLLM"));
}

#[test]
fn mcp_stdio_initialize_list_and_call() {
    let mut child = Command::new(bin())
        .arg("mcp")
        .env_remove("TAPELINT_MCP_BASE_URL")
        .env_remove("TAPELINT_MCP_API_KEY_ENV")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn tapelint mcp");

    let reqs = [
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {"protocolVersion": "2024-11-05"}
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }),
        serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "tapelint_check",
                "arguments": {
                    "path": fixture("alphabetical_ledger.json").to_str().unwrap()
                }
            }
        }),
        serde_json::json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{
            "name":"tapelint_probe","arguments":{"model":"test","base_url":"http://localhost:1","api_key_env":"HOME"}
        }}),
        serde_json::json!({"jsonrpc":"2.0","id":5,"method":"tools/call","params":{
            "name":"tapelint_probe","arguments":{"model":"test","base_url":"http://localhost:1","schema_path":"not-read"}
        }}),
    ];

    {
        let stdin = child.stdin.as_mut().unwrap();
        for r in &reqs {
            writeln!(stdin, "{r}").unwrap();
        }
    }

    let output = child.wait_with_output().expect("wait mcp");
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<serde_json::Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("valid json-rpc response"))
        .collect();

    assert_eq!(
        lines.len(),
        5,
        "expected 5 responses (notification ignored)"
    );
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "tapelint");
    assert_eq!(lines[1]["id"], 2);
    let tools = lines[1]["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 13);
    for tool in tools {
        let offline = !matches!(
            tool["name"].as_str(),
            Some("tapelint_probe" | "tapelint_experiment_run" | "tapelint_detect")
        );
        assert_eq!(tool["annotations"]["readOnlyHint"], offline);
        assert_eq!(tool["annotations"]["openWorldHint"], !offline);
    }
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"]["isError"], false);
    let check_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(check_text.contains("TL001"));
    assert_eq!(
        lines[3]["error"]["message"],
        "API key is not configured for this endpoint"
    );
    assert_eq!(
        lines[4]["error"]["message"],
        "custom schemas require the configured MCP endpoint"
    );
}

#[test]
fn init_scaffolds_tapelint_toml() {
    let tmp_dir = std::env::temp_dir().join(format!("tapelint_init_test_{}", std::process::id()));
    std::fs::create_dir_all(&tmp_dir).unwrap();

    let out = Command::new(bin())
        .arg("init")
        .current_dir(&tmp_dir)
        .output()
        .expect("run tapelint init");
    assert!(out.status.success());
    assert!(tmp_dir.join("tapelint.toml").is_file());

    let _ = std::fs::remove_dir_all(&tmp_dir);
}

#[test]
fn check_fix_round_trips_all_source_fixtures_and_leaves_dtos_alone() {
    let dir = std::env::temp_dir().join(format!("tapelint-source-fix-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, changes) in [
        ("pydantic_alphabetical_fail.py", 3),
        ("zod_fail.ts", 1),
        ("ax_signature_fail.ts", 1),
        ("invoice_dto.json", 0),
        ("pydantic_clean_pass.py", 0),
        ("zod_clean.ts", 0),
    ] {
        let file = dir.join(name);
        std::fs::copy(fixture(name), &file).unwrap();
        let check = || {
            Command::new(bin())
                .args(["check", "--fix", "--strict", "--format", "json"])
                .arg(&file)
                .output()
                .unwrap()
        };
        let out = check();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            stderr.matches("fixed ").count(),
            changes,
            "{name}: {stderr}"
        );
        let first = std::fs::read(&file).unwrap();
        assert_eq!(first != std::fs::read(fixture(name)).unwrap(), changes > 0);
        let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let rules: Vec<_> = report["reports"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["issues"].as_array().unwrap())
            .map(|i| i["rule_id"].as_str().unwrap())
            .collect();
        if matches!(name, "pydantic_alphabetical_fail.py" | "zod_fail.ts") {
            assert!(rules.contains(&"TL009"), "{name}: {rules:?}");
            assert_eq!(out.status.code(), Some(1));
        } else if name == "ax_signature_fail.ts" {
            assert_eq!(rules, ["TL006"]);
            assert_eq!(out.status.code(), Some(1));
        } else {
            assert!(out.status.success(), "{name}: {rules:?}");
        }
        assert!(
            !rules.contains(&"TL001") && !rules.contains(&"TL004"),
            "{name}: {rules:?}"
        );
        let again = check();
        assert!(again.stderr.is_empty());
        assert_eq!(std::fs::read(&file).unwrap(), first);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn probe_cli_emits_scorecards_and_keeps_unhealthy_exit_status() {
    let (url, server) = support::mock_provider(6, "Mock|Provider", |_| {});
    let run = |format: &str| {
        let result = Command::new(bin())
            .args([
                "probe",
                "--mode",
                "prefix-proof",
                "--base-url",
                &url,
                "--model",
                "mock",
                "--reps",
                "1",
                "--timeout",
                "3",
                "--emit-scorecard",
                format,
            ])
            .env("OPENROUTER_API_KEY", "do-not-forward")
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(2));
        assert!(
            result.stderr.is_empty(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
        String::from_utf8(result.stdout).unwrap()
    };
    let card: serde_json::Value = serde_json::from_str(&run("json")).unwrap();
    assert_eq!(card["healthy"], false);
    assert_eq!(card["route_status"], "consistent");
    assert_eq!(card["rows"].as_array().unwrap().len(), 3);
    assert_eq!(card["rows"][0]["usage_reported"], 0);
    assert!(card["rows"][0]["max_completion_tokens"].is_null());
    let markdown = run("markdown");
    assert!(markdown.contains("Mock&#124;Provider"));
    assert!(markdown.contains("alpha_prefix"));
    assert!(markdown.contains("| 0/1 | — | — |"));
    server.join().unwrap();
}

#[test]
fn config_discovery_and_json_status_match_command_results() {
    let dir = std::env::temp_dir().join(format!("tapelint-config-{}", std::process::id()));
    let child = dir.join("sub");
    std::fs::create_dir_all(&child).unwrap();
    let config = dir.join("tapelint.toml");
    std::fs::write(&config, "[budget]\ndefault_max_tokens=1234").unwrap();
    let file = child.join("schema.json");
    std::fs::write(&file, r#"{"properties":{"after":{},"before":{}}}"#).unwrap();
    let run = |args: &[&str]| {
        Command::new(bin())
            .current_dir(&child)
            .args(args)
            .output()
            .unwrap()
    };
    let check = |strict: bool| {
        let args = ["check", "--format", "json", "schema.json", "--strict"];
        let res = run(&args[..4 + usize::from(strict)]);
        let payload: serde_json::Value = serde_json::from_slice(&res.stdout).unwrap();
        assert_eq!(payload["passed"], res.status.success());
        res.status.success()
    };
    assert!(check(false));
    assert!(!check(true));
    let budget = run(&["budget", "--format", "json"]);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&budget.stdout).unwrap()["max_tokens"],
        1234
    );
    std::fs::write(&config, "[rules]\nTL001='error'").unwrap();
    assert!(!check(false));
    std::fs::write(&config, "[rules]\nTL001='off'").unwrap();
    assert!(check(true));
    std::fs::write(&file, "{").unwrap();
    assert!(!check(false));
    std::fs::write(&config, "[rules").unwrap();
    assert!(
        String::from_utf8_lossy(&run(&["check", "schema.json"]).stderr).contains("tapelint.toml")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn bounded_and_negated_instructions_are_not_violations() {
    let path = std::env::temp_dir().join(format!("tapelint-advice-{}.json", std::process::id()));
    for properties in [
        serde_json::json!({"process":{"type":"string","description":"Repeat until stable, stopping after at most 3 iterations."}}),
        serde_json::json!({"steps":{"type":"array","items":{"type":"integer"},"description":"Hourly pedometer counts"}}),
        serde_json::json!({"answer":{"type":"string","description":"Do not use prior knowledge."}}),
    ] {
        std::fs::write(
            &path,
            serde_json::json!({"type":"object","properties":properties}).to_string(),
        )
        .unwrap();
        let out = Command::new(bin())
            .args([
                "check",
                "--strict",
                "--instructions",
                "Do not use prior knowledge.",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    }
    std::fs::remove_file(path).unwrap();
}
