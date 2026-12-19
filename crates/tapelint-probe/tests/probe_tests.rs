use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tapelint_probe::{
    DEFAULT_NESTED_KEY_ORDER, DEFAULT_TOP_KEY_ORDER, ProbeConfig, build_key_order_canary_schema,
    build_key_order_probe_messages, extract_schema_order_expectations, inspect_key_order_reply,
    inspect_load_reply, inspect_starvation_reply, run_all_probes, run_key_order_probe,
    run_load_probe, run_starvation_probe,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Minimal offline HTTP/1.1 mock server for testing async `tapelint-probe` calls without network.
async fn spawn_mock_server<F>(handler: F) -> String
where
    F: Fn(usize, Value) -> (u16, String) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind local port");
    let addr = listener.local_addr().expect("local addr");
    let handler = Arc::new(handler);
    let counter = Arc::new(AtomicUsize::new(0));

    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else {
                break;
            };
            let handler = Arc::clone(&handler);
            let counter = Arc::clone(&counter);
            tokio::spawn(async move {
                let mut buf = Vec::with_capacity(8192);
                let mut chunk = [0u8; 4096];
                let mut header_end = None;
                let mut content_length = 0usize;

                loop {
                    let Ok(n) = stream.read(&mut chunk).await else {
                        return;
                    };
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);

                    if header_end.is_none()
                        && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                    {
                        header_end = Some(pos + 4);
                        let headers_str = String::from_utf8_lossy(&buf[..pos]);
                        for line in headers_str.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                            {
                                content_length = v.trim().parse::<usize>().unwrap_or(0);
                            }
                        }
                    }

                    if let Some(end) = header_end
                        && buf.len() >= end + content_length
                    {
                        break;
                    }
                }

                let body_bytes = match header_end {
                    Some(end) => &buf[end..(end + content_length).min(buf.len())],
                    None => &[],
                };
                let req_json: Value =
                    serde_json::from_slice(body_bytes).unwrap_or_else(|_| json!({}));
                let seq = counter.fetch_add(1, Ordering::SeqCst);
                let (status, resp_body) = handler(seq, req_json);
                let reason = match status {
                    200 => "OK",
                    400 => "Bad Request",
                    429 => "Too Many Requests",
                    500 => "Internal Server Error",
                    _ => "Error",
                };
                let response = format!(
                    "HTTP/1.1 {status} {reason}\r\n\
                     Content-Type: application/json\r\n\
                     Content-Length: {}\r\n\
                     Connection: close\r\n\r\n\
                     {resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(response.as_bytes()).await;
                let _ = stream.shutdown().await;
            });
        }
    });

    format!("http://{addr}/v1")
}

fn svec(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn debug_redacts_api_key() {
    let cfg = ProbeConfig {
        api_key: "dummy-supersecretvalue".to_string(),
        model: "test/model".to_string(),
        ..Default::default()
    };
    let rendered = format!("{cfg:?}");
    assert!(!rendered.contains("supersecretvalue"));
    assert!(rendered.contains("[REDACTED]"));
}

#[test]
fn builtin_schema_preserves_exact_wire_order() {
    let schema = build_key_order_canary_schema();
    let exp = extract_schema_order_expectations(&schema).expect("extract built-in schema");
    assert_eq!(exp.top_level_order, svec(DEFAULT_TOP_KEY_ORDER));
    assert_eq!(exp.nested_field.as_deref(), Some("steps"));
    assert_eq!(exp.nested_order, svec(DEFAULT_NESTED_KEY_ORDER));

    // Verify deterministic per-rep prompt variation defeats static prompt caches
    let m0 = build_key_order_probe_messages(0).to_string();
    let m1 = build_key_order_probe_messages(1).to_string();
    assert_ne!(m0, m1);
}

#[test]
fn custom_schema_extraction_handles_defs_and_nullable() {
    let raw = r##"{
        "title": "DosingAudit",
        "type": "object",
        "$defs": {
            "DoseRow": {
                "type": "object",
                "properties": {
                    "drug": {"type": "string"},
                    "weight_kg": {"type": "number"},
                    "mg_per_kg": {"type": "number"},
                    "calculated_daily_mg": {"type": "number"},
                    "is_safe": {"type": "boolean"}
                }
            }
        },
        "properties": {
            "doses": {
                "anyOf": [
                    {"type": "array", "items": {"$ref": "#/$defs/DoseRow"}},
                    {"type": "null"}
                ]
            },
            "verdict": {"type": "string"}
        }
    }"##;
    let schema: Value = serde_json::from_str(raw).expect("parse custom schema");
    let exp = extract_schema_order_expectations(&schema).expect("extract expectations");
    assert_eq!(exp.top_level_order, svec(&["doses", "verdict"]));
    assert_eq!(exp.nested_field.as_deref(), Some("doses"));
    assert_eq!(
        exp.nested_order,
        svec(&[
            "drug",
            "weight_kg",
            "mg_per_kg",
            "calculated_daily_mg",
            "is_safe"
        ])
    );
}

#[test]
fn inspect_key_order_catches_all_signatures() {
    let top = svec(DEFAULT_TOP_KEY_ORDER);
    let nested = svec(DEFAULT_NESTED_KEY_ORDER);

    // 1. Healthy
    let ok_json = r#"{"steps":[{"step":1,"rule":"deposit","before":200,"op":"+","delta":45,"after":245}],"final_answer":245}"#;
    let f = inspect_key_order_reply(
        0,
        Some(ok_json),
        Some("stop".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert!(f.ok, "expected healthy, got {f:?}");

    // 2. Top-level + nested alphabetical sort
    let alpha_json = r#"{"final_answer":245,"steps":[{"after":245,"before":200,"delta":45,"op":"+","rule":"deposit","step":1}]}"#;
    let f = inspect_key_order_reply(
        1,
        Some(alpha_json),
        Some("stop".into()),
        Some("SiliconFlow".into()),
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert!(!f.ok);
    assert!(f.top_level_alphabetical);
    assert!(f.nested_alphabetical);
    assert!(
        f.failure_kinds
            .contains(&"top_level_alphabetical_sort".to_string())
    );
    assert!(
        f.failure_kinds
            .contains(&"nested_alphabetical_sort".to_string())
    );

    // 3. Non-alphabetical reorder + placeholder + zero-delta dummy
    let reordered_placeholder = r#"{"steps":[{"step":1,"after":200,"before":200,"rule":"placeholder","op":"+","delta":0}],"final_answer":200}"#;
    let f = inspect_key_order_reply(
        2,
        Some(reordered_placeholder),
        Some("stop".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert!(!f.ok);
    assert!(f.nested_reordered);
    assert!(!f.nested_alphabetical);
    assert!(
        f.failure_kinds
            .contains(&"nested_key_reordered".to_string())
    );
    assert!(
        f.failure_kinds
            .contains(&"placeholder_fabrication".to_string())
    );
    assert!(
        f.failure_kinds
            .contains(&"zero_delta_dummy_step".to_string())
    );

    // 4. Missing top-level and nested keys
    let missing_json = r#"{"steps":[{"step":1,"before":200,"after":245}]}"#;
    let f = inspect_key_order_reply(
        3,
        Some(missing_json),
        Some("stop".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        false,
    );
    assert!(f.failure_kinds.contains(&"missing_keys".to_string()));
    assert!(f.failure_kinds.contains(&"missing_nested_keys".to_string()));

    // 5. Empty content, markdown fence, whitespace loop, truncated
    let f_empty = inspect_key_order_reply(
        4,
        Some("   "),
        Some("stop".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert_eq!(f_empty.failure_kinds, vec!["empty_content"]);

    let f_fence = inspect_key_order_reply(
        5,
        Some("```json\n{}\n```"),
        Some("stop".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert_eq!(f_fence.failure_kinds, vec!["silent_200_fenced"]);

    let ws_loop = format!("{ok_json}{}", " ".repeat(250));
    let f_ws = inspect_key_order_reply(
        6,
        Some(&ws_loop),
        Some("length".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert_eq!(f_ws.failure_kinds, vec!["whitespace_loop"]);

    let f_trunc = inspect_key_order_reply(
        7,
        Some(ok_json),
        Some("length".into()),
        None,
        &top,
        Some("steps"),
        &nested,
        true,
    );
    assert!(f_trunc.failure_kinds.contains(&"truncated".to_string()));
}

#[test]
fn inspect_starvation_catches_truncation_cap_ignored_and_token_overshoot() {
    // Shared arm truncated with empty visible content
    let f_trunc = inspect_starvation_reply(
        0,
        "shared",
        Some(""),
        Some("length".into()),
        Some(2048),
        Some(2048),
        Some("DeepInfra".into()),
        2048,
        None,
    );
    assert!(!f_trunc.ok);
    assert!(
        f_trunc
            .failure_kinds
            .contains(&"finish_reason_length".to_string())
    );
    assert!(f_trunc.failure_kinds.contains(&"empty_content".to_string()));

    // Reserved arm: provider ignored reasoning cap AND exceeded max_tokens (8192 on 2048)
    let f_token = inspect_starvation_reply(
        1,
        "reserved",
        Some(r#"{"steps":[],"final_answer":42}"#),
        Some("stop".into()),
        Some(8192),
        Some(7900),
        Some("MockProvider".into()),
        2048,
        Some(1792),
    );
    assert!(!f_token.ok);
    assert!(f_token.failure_kinds.contains(&"cap_ignored".to_string()));
    assert!(
        f_token
            .failure_kinds
            .contains(&"max_tokens_exceeded".to_string())
    );
}

#[test]
fn inspect_load_catches_junk_keys_and_fsm_corruption() {
    let expected = svec(&["event_log", "final_total"]);

    let f_empty_key = inspect_load_reply(0, Some(r#"{"": ""}"#), Some("stop".into()), &expected);
    assert_eq!(f_empty_key.failure_kind.as_deref(), Some("junk_key"));

    let f_slash_key = inspect_load_reply(1, Some(r#"{"/": null}"#), Some("stop".into()), &expected);
    assert_eq!(f_slash_key.failure_kind.as_deref(), Some("junk_key"));

    let ws_loop = format!(
        r#"{{"event_log":["e1"],"final_total":42}}{}"#,
        " ".repeat(220)
    );
    let f_ws = inspect_load_reply(2, Some(&ws_loop), Some("length".into()), &expected);
    assert_eq!(f_ws.failure_kind.as_deref(), Some("whitespace_loop"));

    let f_fenced = inspect_load_reply(
        3,
        Some("```json\n{\"event_log\":[],\"final_total\":1}\n```"),
        Some("stop".into()),
        &expected,
    );
    assert_eq!(f_fenced.failure_kind.as_deref(), Some("silent_200_fenced"));

    let f_trunc = inspect_load_reply(
        4,
        Some(r#"{"event_log":["E1: ok"],"final_to"#),
        Some("length".into()),
        &expected,
    );
    assert_eq!(f_trunc.failure_kind.as_deref(), Some("truncated"));
}

#[tokio::test]
async fn live_mock_key_order_probe_tracks_subproviders() {
    let base_url = spawn_mock_server(|seq, req| {
        // Confirm schema sent in request preserved causal wire order
        let props = req["response_format"]["json_schema"]["schema"]["properties"]
            .as_object()
            .expect("schema properties");
        let sent_keys: Vec<&str> = props.keys().map(String::as_str).collect();
        assert_eq!(sent_keys, vec!["steps", "final_answer"]);

        if seq % 2 == 0 {
            let content = r#"{"steps":[{"step":1,"rule":"base","before":200,"op":"+","delta":45,"after":245}],"final_answer":245}"#;
            (
                200,
                json!({
                    "provider": "DeepInfra",
                    "choices": [{"finish_reason": "stop", "message": {"content": content}}]
                })
                .to_string(),
            )
        } else {
            let content = r#"{"final_answer":200,"steps":[{"after":200,"before":200,"delta":0,"op":"+","rule":"placeholder","step":1}]}"#;
            (
                200,
                json!({
                    "provider": "SiliconFlow",
                    "choices": [{"finish_reason": "stop", "message": {"content": content}}]
                })
                .to_string(),
            )
        }
    })
    .await;

    let cfg = ProbeConfig {
        base_url,
        model: "example/model".to_string(),
        api_key: "sk-test-redacted".to_string(),
        reps: 4,
        concurrency: 2,
        ..Default::default()
    };

    let report = run_key_order_probe(&cfg)
        .await
        .expect("run key-order probe");
    assert!(!report.healthy);
    assert_eq!(report.reps, 4);
    assert_eq!(report.passed_reps, 2);
    assert_eq!(report.alphabetical_sort_rate, 0.5);
    assert_eq!(report.placeholder_rate, 0.5);

    let deepinfra = report
        .provider_breakdown
        .get("DeepInfra")
        .expect("DeepInfra");
    assert_eq!(deepinfra.total, 2);
    assert_eq!(deepinfra.reordered, 0);
    assert_eq!(deepinfra.alphabetical, 0);

    let silicon = report
        .provider_breakdown
        .get("SiliconFlow")
        .expect("SiliconFlow");
    assert_eq!(silicon.total, 2);
    assert_eq!(silicon.reordered, 2);
    assert_eq!(silicon.alphabetical, 2);
    assert_eq!(silicon.placeholder, 2);
}

#[tokio::test]
async fn live_mock_starvation_probe_compares_shared_vs_reserved() {
    let base_url = spawn_mock_server(|_seq, req| {
        let is_reserved = req.get("thinking_token_budget").is_some();
        if is_reserved {
            assert_eq!(req["thinking_token_budget"], json!(1792));
            assert_eq!(req["reasoning"]["max_tokens"], json!(1792));
            let content = r#"{"steps":[{"step":1,"state":"ok","delta":5,"running_total":142}],"final_answer":142}"#;
            (
                200,
                json!({
                    "provider": "DeepInfra",
                    "choices": [{"finish_reason": "stop", "message": {"content": content}}],
                    "usage": {
                        "completion_tokens": 1820,
                        "completion_tokens_details": {"reasoning_tokens": 1700}
                    }
                })
                .to_string(),
            )
        } else {
            assert_eq!(req["reasoning"]["effort"], json!("high"));
            (
                200,
                json!({
                    "provider": "DeepInfra",
                    "choices": [{"finish_reason": "length", "message": {"content": ""}}],
                    "usage": {
                        "completion_tokens": 2048,
                        "completion_tokens_details": {"reasoning_tokens": 2048}
                    }
                })
                .to_string(),
            )
        }
    })
    .await;

    let cfg = ProbeConfig {
        base_url,
        model: "example/model".to_string(),
        reps: 3,
        concurrency: 2,
        max_tokens: 2048,
        reserve_tokens: 256,
        ..Default::default()
    };

    let report = run_starvation_probe(&cfg)
        .await
        .expect("run starvation probe");
    assert!(!report.healthy);
    assert_eq!(report.reps, 3);
    assert_eq!(report.shared_passed, 0);
    assert_eq!(report.reserved_passed, 3);
    assert_eq!(report.shared_length_truncation_rate, 1.0);
    assert_eq!(report.reserved_length_truncation_rate, 0.0);
    assert_eq!(report.cap_ignored_count, 0);
    assert_eq!(report.max_tokens_exceeded_count, 0);
}

#[tokio::test]
async fn live_mock_load_probe_and_run_all_healthy() {
    let base_url = spawn_mock_server(|_seq, req| {
        let rf_type = req["response_format"]["type"].as_str().unwrap_or("");
        let schema_name = req["response_format"]["json_schema"]["name"]
            .as_str()
            .unwrap_or("");

        let content = if rf_type == "json_object" {
            r#"{"event_log":["E1: before=10 delta=+3 after=13","E2: before=13 delta=+2 after=15"],"final_total":15}"#
        } else if schema_name == "starvation_probe" {
            r#"{"steps":[{"step":1,"state":"ok","delta":5,"running_total":142}],"final_answer":142}"#
        } else {
            r#"{"steps":[{"step":1,"rule":"base","before":200,"op":"+","delta":45,"after":245}],"final_answer":245}"#
        };

        (
            200,
            json!({
                "provider": "LocalVLLM",
                "choices": [{"finish_reason": "stop", "message": {"content": content}}],
                "usage": {
                    "completion_tokens": 220,
                    "completion_tokens_details": {"reasoning_tokens": 120}
                }
            })
            .to_string(),
        )
    })
    .await;

    let cfg = ProbeConfig {
        base_url,
        model: "example/model".to_string(),
        reps: 3,
        concurrency: 3,
        max_tokens: 1024,
        reserve_tokens: 256,
        ..Default::default()
    };

    let load_report = run_load_probe(&cfg).await.expect("run load probe");
    assert!(load_report.healthy);
    assert_eq!(load_report.passed_probes, 3);

    let combined = run_all_probes(&cfg).await.expect("run all probes");
    assert!(combined.healthy);
    assert!(combined.key_order.as_ref().is_some_and(|r| r.healthy));
    assert!(combined.starvation.as_ref().is_some_and(|r| r.healthy));
    assert!(combined.load.as_ref().is_some_and(|r| r.healthy));
}

#[tokio::test]
async fn live_mock_load_probe_detects_junk_keys_under_concurrency() {
    let base_url = spawn_mock_server(|seq, _req| {
        let content = match seq % 3 {
            0 => r#"{"": ""}"#,
            1 => r#"{"/": null}"#,
            _ => r#"{"event_log":["E1: before=10 delta=+3 after=13","E2: before=13 delta=+2 after=15"],"final_total":15}"#,
        };
        (
            200,
            json!({
                "choices": [{"finish_reason": "stop", "message": {"content": content}}]
            })
            .to_string(),
        )
    })
    .await;

    let cfg = ProbeConfig {
        base_url,
        model: "vllm-local".to_string(),
        reps: 6,
        concurrency: 6,
        ..Default::default()
    };

    let report = run_load_probe(&cfg).await.expect("run load probe");
    assert!(!report.healthy);
    assert_eq!(report.total_probes, 6);
    assert_eq!(report.passed_probes, 2);
    let junk_count = report
        .findings
        .iter()
        .filter(|f| f.failure_kind.as_deref() == Some("junk_key"))
        .count();
    assert_eq!(junk_count, 4);
}

#[tokio::test]
async fn live_mock_custom_schema_probe_verifies_wire_order() {
    let custom_schema: Value = serde_json::from_str(
        r##"{
            "title": "FirewallAudit",
            "type": "object",
            "properties": {
                "trace": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "rule_id": {"type": "string"},
                            "condition_met": {"type": "boolean"},
                            "action": {"type": "string"}
                        },
                        "required": ["rule_id", "condition_met", "action"],
                        "additionalProperties": false
                    }
                },
                "final_decision": {"type": "string"},
                "audit_id": {"type": "string"}
            },
            "required": ["trace", "final_decision", "audit_id"],
            "additionalProperties": false
        }"##,
    )
    .expect("custom schema json");

    let base_url = spawn_mock_server(|seq, _req| {
        // Rep 0: exact causal order -> pass
        // Rep 1: non-alphabetical top-level reorder (`final_decision`, `trace`, `audit_id`) -> top_level_key_reordered
        let content = if seq == 0 {
            r#"{"trace":[{"rule_id":"R1","condition_met":true,"action":"ALLOW"}],"final_decision":"ALLOW","audit_id":"A1"}"#
        } else {
            r#"{"final_decision":"ALLOW","trace":[{"rule_id":"R1","condition_met":true,"action":"ALLOW"}],"audit_id":"A1"}"#
        };
        (
            200,
            json!({
                "provider": "CustomGW",
                "choices": [{"finish_reason": "stop", "message": {"content": content}}]
            })
            .to_string(),
        )
    })
    .await;

    let cfg = ProbeConfig {
        base_url,
        model: "custom/model".to_string(),
        reps: 2,
        concurrency: 1,
        schema: Some(custom_schema),
        ..Default::default()
    };

    let report = run_key_order_probe(&cfg)
        .await
        .expect("run custom schema probe");
    assert!(!report.healthy);
    assert_eq!(report.passed_reps, 1);
    assert!(report.findings[0].ok);
    assert!(!report.findings[1].ok);
    assert!(report.findings[1].top_level_reordered);
    assert!(!report.findings[1].top_level_alphabetical);
    assert!(
        report.findings[1]
            .failure_kinds
            .contains(&"top_level_key_reordered".to_string())
    );
}
