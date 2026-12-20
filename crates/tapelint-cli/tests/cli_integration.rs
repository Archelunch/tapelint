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
    assert_eq!(out.status.code(), Some(1));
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
    assert_eq!(fail.status.code(), Some(1));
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
    assert_eq!(sarif.status.code(), Some(1));
    let val: serde_json::Value = serde_json::from_slice(&sarif.stdout).unwrap();
    assert_eq!(val["version"], "2.1.0");
    assert_eq!(val["runs"][0]["tool"]["driver"]["name"], "tapelint");
    assert!(!val["runs"][0]["results"].as_array().unwrap().is_empty());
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
        3,
        "expected 3 responses (notification ignored)"
    );
    assert_eq!(lines[0]["id"], 1);
    assert_eq!(lines[0]["result"]["serverInfo"]["name"], "tapelint");
    assert_eq!(lines[1]["id"], 2);
    assert_eq!(lines[1]["result"]["tools"].as_array().unwrap().len(), 2);
    assert_eq!(lines[2]["id"], 3);
    assert_eq!(lines[2]["result"]["isError"], true);
    let check_text = lines[2]["result"]["content"][0]["text"].as_str().unwrap();
    assert!(check_text.contains("TL001"));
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
    use std::io::{BufRead, BufReader, Read};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        for mut socket in listener.incoming().flatten().take(6) {
            let mut reader = BufReader::new(&socket);
            let mut length = 0;
            loop {
                let mut line = String::new();
                assert!(reader.read_line(&mut line).unwrap() > 0);
                if line.trim().is_empty() {
                    break;
                }
                if let Some(len) = line.to_lowercase().strip_prefix("content-length:") {
                    length = len.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let reply = serde_json::json!({
                "provider":"Mock|Provider",
                "choices":[{"finish_reason":"stop","message":{"content":"{}"}}]
            })
            .to_string();
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .unwrap();
        }
    });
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
                "--api-key-env",
                "TAPELINT_TEST_ONLY",
                "--reps",
                "1",
                "--timeout",
                "3",
                "--emit-scorecard",
                format,
            ])
            .env_remove("TAPELINT_TEST_ONLY")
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
