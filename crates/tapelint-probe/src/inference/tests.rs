use super::*;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
};

fn experiment() -> Experiment {
    Experiment::new(&json!({"dataset":[{"id":"one","prompt":"Return an integer x.","expected":{"x":1}}],
        "schema":{"type":"object","properties":{"x":{"type":"integer"}},"required":["x"],"additionalProperties":false}})).unwrap()
}

fn local() -> Value {
    json!({"kind":"local","model":"test","base_url":"http://127.0.0.1:8000/v1"})
}
fn host(kind: &str) -> Value {
    let mut v = json!({"kind":kind,"model":"test","reserve_micros":100,"stop_micros":100,"price_expires":now()+3600,
        "effort":"low","params":{"top_p":0.9}});
    if kind == "openrouter" {
        v["provider"] = json!("test/fast");
        v["provider_name"] = json!("Test");
    }
    if kind == "compatible" {
        v["base_url"] = json!("https://llm.example.org/v1");
    }
    v
}
fn chat() -> Value {
    json!({"choices":[{"message":{"content":"{\"x\":1}"},"finish_reason":"stop"}],"model":"test","provider":"Test",
        "usage":{"completion_tokens":5,"prompt_tokens":6,"cost":0.000010}})
}

#[test]
fn local_boundary_and_approval() {
    let c = local();
    let d = Detection::new(&c).unwrap();
    let token = d.preview(100)["approval"].as_str().unwrap().to_owned();
    assert!(d.approved(&token, 699));
    assert!(!d.approved(&token, 700));
    assert!(!Run::new(&experiment(), &c).unwrap().approved(&token, 100));
    assert!(Provider::read(&c).unwrap().key().unwrap().is_none());
    for url in [
        "http://localhost:8000/v1",
        "http://[::1]@host.example/v1",
        "http://127.0.0.1/v1?token=x",
        "http://127.0.0.1/#fragment",
        "https://somewhere.example/v1",
        "http://user@127.0.0.1/v1",
        "file:///tmp/a",
    ] {
        let mut invalid = c.clone();
        invalid["base_url"] = json!(url);
        assert!(Detection::new(&invalid).is_err(), "{url}");
    }
    for key in ["api_key", "key_env", "headers", "provider", "stop_micros"] {
        let mut invalid = c.clone();
        invalid[key] = json!("BAD");
        assert!(Detection::new(&invalid).is_err());
    }
    let mut invalid = c.clone();
    invalid["params"] = json!({"messages":[]});
    assert!(Detection::new(&invalid).is_err());
    for kind in ["openrouter", "anthropic", "gemini", "openai", "compatible"] {
        let mut profile = host(kind);
        assert!(Detection::new(&profile).is_err());
        profile["base_url"] = json!("http://example.org/v1");
        assert!(Run::new(&experiment(), &profile).is_err());
    }
}

#[test]
fn capture_excludes_thoughts_and_preserves_missing_text() {
    for (message, expected) in [
        (json!({}), json!("absent")),
        (json!({"content":null}), json!("null")),
        (json!({"content":""}), Value::Null),
    ] {
        let row = capture(
            "local",
            &json!({"choices":[{"message":message,"finish_reason":"length"}]}),
        )
        .unwrap();
        assert_eq!(row["content_state"], expected);
        assert_eq!(row["raw"], message["content"]);
    }
    let row=capture("anthropic",&json!({"stop_reason":"max_tokens","content":[{"type":"thinking","thinking":"hidden"},{"type":"text","text":"{"}]})).unwrap();
    assert_eq!(row["finish"], "length");
    assert_eq!(row["raw"], "{");
    assert!(!row.to_string().contains("hidden"));
    assert_eq!(
        capture(
            "gemini",
            &json!({"promptFeedback":{"blockReason":"SAFETY"}})
        )
        .unwrap()["transport"],
        "refused"
    );
    assert!(capture("openai", &json!({"choices":[]})).is_err());
    assert!(capture("openai", &json!({"error":{"message":"sensitive"}})).is_err());
}

#[tokio::test]
async fn hosted_requests_and_receipts_without_network() {
    let experiment = experiment();
    for kind in ["openai", "compatible", "openrouter", "gemini", "anthropic"] {
        let profile = host(kind);
        let run = Run::new(&experiment, &profile).unwrap();
        let p = run.preview(now());
        assert!(p["approval"].is_string());
        assert!(run.preview(profile["price_expires"].as_u64().unwrap())["approval"].is_null());
        let result=run.dispatch(now(),Some("mock-secret"),|_| Ok(()),|req|{
            let req=req.build().unwrap();
            assert_eq!(req.url().as_str(),p["destination"]);
            let actual:Value=serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
            assert_eq!(actual,p["requests"][0]["request"]);
            assert!(actual.get("expected").is_none() && actual.get("key").is_none());
            assert!(!actual.to_string().contains("mock-secret"));
            let answer=match kind{
                "anthropic"=>{
                    assert_eq!(req.headers()["x-api-key"],"mock-secret");
                    assert_eq!(req.headers()["anthropic-version"],"2023-06-01");
                    assert_eq!(actual["output_config"]["effort"],"low");
                    assert_eq!(actual["output_config"]["format"]["schema"]["type"],"object");
                    json!({"content":[{"type":"text","text":"{\"x\":1}"}],"model":"test","stop_reason":"end_turn","usage":{"input_tokens":6,"output_tokens":5}})
                }
                "gemini"=>{
                    assert_eq!(req.headers()["x-goog-api-key"],"mock-secret");
                    assert!(req.url().query().is_none());
                    assert_eq!(actual["generationConfig"]["thinkingConfig"]["thinkingLevel"],"LOW");
                    assert_eq!(actual["generationConfig"]["responseJsonSchema"]["type"],"object");
                    json!({"candidates":[{"content":{"parts":[{"thought":true,"text":"hidden"},{"text":"{\"x\":1}"}]},"finishReason":"STOP"}],
                        "modelVersion":"test","usageMetadata":{"promptTokenCount":6,"candidatesTokenCount":2,"thoughtsTokenCount":3}})
                }
                _=>{
                    assert_eq!(req.headers()["authorization"],"Bearer mock-secret");
                    assert_eq!(actual["response_format"]["json_schema"]["schema"]["type"],"object");
                    if kind=="openrouter"{assert_eq!(actual["provider"]["allow_fallbacks"],false);}
                    chat()
                }
            };
            async move{(Some(200),Ok(answer))}
        }).await.unwrap();
        assert_eq!(result["sent"], 1);
        assert!(result["stopped"].is_null(), "{result}");
        assert_eq!(result["receipts"][0]["attempt"]["output_tokens"], 5);
        assert_eq!(
            result["receipts"][0]["attempt"]["request"],
            p["requests"][0]["request"]
        );
        assert!(!result.to_string().contains("hidden"));
        assert_eq!(
            experiment.score(&result["receipts"]).unwrap()["passed"],
            true
        );
    }
}

#[tokio::test]
async fn stop_before_next_call() {
    for (k, v, reason) in [
        ("cost", json!(0.001), "over_reserve"),
        ("cost", Value::Null, "unpriced"),
        ("model", json!("wrong"), "route_mismatch"),
        ("model", json!("mock-secret"), "delivery_error"),
    ] {
        let mut run = Run::new(&experiment(), &host("openrouter")).unwrap();
        let row = run.0.view["requests"][0].clone();
        run.0.view["requests"].as_array_mut().unwrap().push(row);
        let result = run
            .dispatch(
                now(),
                Some("mock-secret"),
                |_| Ok(()),
                |_| {
                    let mut v1 = chat();
                    if k == "cost" {
                        v1["usage"][k] = v.clone()
                    } else {
                        v1[k] = v.clone()
                    }
                    async move { (Some(200), Ok(v1)) }
                },
            )
            .await
            .unwrap();
        assert_eq!(result["sent"], 1);
        assert_eq!(result["stopped"], reason);
        assert!(!result.to_string().contains("mock-secret"));
    }
    let mut run = Run::new(&experiment(), &host("openai")).unwrap();
    let row = run.0.view["requests"][0].clone();
    run.0.view["requests"].as_array_mut().unwrap().push(row);
    let result = run
        .dispatch(
            now(),
            Some("mock-secret"),
            |_| Ok(()),
            |_| async {
                let mut v = chat();
                v["usage"]["cost"] = Value::Null;
                (Some(200), Ok(v))
            },
        )
        .await
        .unwrap();
    assert_eq!(result["sent"], 1);
    assert_eq!(result["unpriced"], 1);
    assert_eq!(result["debited_micros"], 100);
    assert_eq!(result["stopped"], "stop_threshold");
}

#[tokio::test]
async fn detect_and_run_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut c = local();
    c["base_url"] = json!(format!("http://{}/v1", listener.local_addr().unwrap()));
    let task = tokio::spawn(async move {
        for n in 0..3 {
            let (stream, _) = listener.accept().await.unwrap();
            let mut r = BufReader::new(stream);
            let mut start = String::new();
            r.read_line(&mut start).await.unwrap();
            let mut len = 0;
            loop {
                let mut line = String::new();
                r.read_line(&mut line).await.unwrap();
                let line = line.to_lowercase();
                if line.trim().is_empty() {
                    break;
                }
                assert!(!line.starts_with("authorization:") && !line.contains("api-key:"));
                if let Some(l) = line.strip_prefix("content-length:") {
                    len = l.trim().parse().unwrap()
                }
            }
            let mut body = vec![0; len];
            r.read_exact(&mut body).await.unwrap();
            let v = if n == 0 {
                assert!(start.starts_with("GET /v1/models "));
                json!({"data":[{"id":"test"}]})
            } else {
                assert!(start.starts_with("POST /v1/chat/completions "));
                let mut v = chat();
                if n == 1 {
                    v["choices"][0]["message"]["content"] = json!("{\"z\":7,\"a\":true}");
                }
                v
            };
            let data = v.to_string();
            r.get_mut()
                .write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{data}",
                        data.len()
                    )
                    .as_bytes(),
                )
                .await
                .unwrap();
        }
    });
    let detect = Detection::new(&c).unwrap();
    assert!(detect.execute("invalid").await.is_err());
    let report = detect
        .execute(detect.preview(now())["approval"].as_str().unwrap())
        .await
        .unwrap();
    for field in [
        "listed",
        "strict_json",
        "model_match",
        "order_preserved",
        "usage",
    ] {
        assert_eq!(report[field], true, "{report}");
    }
    let exp = experiment();
    let run = Run::new(&exp, &c).unwrap();
    let result = run
        .execute(run.preview(now())["approval"].as_str().unwrap())
        .await
        .unwrap();
    task.await.unwrap();
    assert_eq!(result["sent"], 1);
    assert_eq!(exp.score(&result["receipts"]).unwrap()["passed"], true);
}

#[test]
fn compatible_requires_operator_binding_even_when_no_key_is_sent() {
    let mut c = host("compatible");
    for invalid in [
        "https://127.0.0.1/v1",
        "http://192.168.1.1/v1",
        "https://169.254.169.254/v1",
        "https://foo.example:443/v1",
        "https://llm.example/v1?key=X",
    ] {
        c["base_url"] = json!(invalid);
        assert!(Provider::read(&c).is_err(), "{invalid}");
    }
    let base = "https://192.168.1.1:8000/v1";
    c["base_url"] = json!(base);
    let p = Provider::read(&c).unwrap();
    assert!(
        p.credential(|k| {
            assert_eq!(k, "TAPELINT_COMPATIBLE_BASE_URL");
            Some("https://other.example/v1".into())
        })
        .is_err()
    );
    let key = p
        .credential(|k| match k {
            "TAPELINT_COMPATIBLE_BASE_URL" => Some(base.into()),
            "TAPELINT_COMPATIBLE_API_KEY" => Some("dedicated".into()),
            _ => panic!("read unrelated credential"),
        })
        .unwrap();
    assert_eq!(key.as_deref(), Some("dedicated"));
    c["auth"] = json!("none");
    let p = Provider::read(&c).unwrap();
    assert!(
        p.credential(|name| {
            assert_eq!(name, "TAPELINT_COMPATIBLE_BASE_URL");
            Some(base.into())
        })
        .unwrap()
        .is_none()
    );
    assert!(p.credential(|_| None).is_err());
}

#[tokio::test]
async fn retain_only_a_bounded_failure_for_oversized_receipts() {
    let exp = experiment();
    let run = Run::new(&exp, &host("openrouter")).unwrap();
    let result = run
        .dispatch(
            now(),
            Some("mock-secret"),
            |_| Ok(()),
            |_| async {
                let mut v = chat();
                v["choices"][0]["message"]["content"] = json!("x".repeat(MAX_LINE));
                (Some(200), Ok(v))
            },
        )
        .await
        .unwrap();
    assert_eq!(result["stopped"], "receipt_too_large");
    assert_eq!(result["sent"], 1);
    assert_eq!(result["cost_micros"], 10);
    let row = &result["receipts"][0];
    assert_eq!(row["attempt"]["transport"], "receipt_too_large");
    assert!(row.to_string().len() < FAILURE_SPACE);
    assert_eq!(exp.score(&result["receipts"]).unwrap()["passed"], false);

    let mut rows = vec![];
    let mut remaining = FAILURE_SPACE;
    let mut next = row.clone();
    next["attempt"]["raw"] = json!("x".repeat(FAILURE_SPACE));
    assert_eq!(
        retain(&mut rows, &mut remaining, next, |_| Ok(())).unwrap(),
        Some("receipts_limit")
    );
    assert_eq!(remaining + rows[0].to_string().len() + 1, FAILURE_SPACE);
    assert_eq!(rows[0]["attempt"]["transport"], "receipts_limit");
    assert_eq!(rows[0]["attempt"]["cost"], row["attempt"]["cost"]);
}

#[tokio::test]
async fn receipt_sink_opens_only_after_approval_and_before_dispatch() {
    let run = Run::new(&experiment(), &local()).unwrap();
    type Sink = fn(&str) -> Result<(), String>;
    let open = || Err::<Sink, _>("output unavailable".into());
    let invalid = run
        .execute_with_receipts("invalid", open)
        .await
        .unwrap_err();
    assert!(invalid.contains("approval"));
    let preview = run.preview(now());
    let valid = run
        .execute_with_receipts(preview["approval"].as_str().unwrap(), open)
        .await
        .unwrap_err();
    assert_eq!(valid, "output unavailable");
}

#[tokio::test]
async fn write_each_receipt_before_the_next_request_and_stop_on_error() {
    use std::cell::Cell;
    let mut run = Run::new(&experiment(), &local()).unwrap();
    let requests = run.0.view["requests"].as_array_mut().unwrap();
    for slot in 1..3 {
        let mut task = requests[0].clone();
        task["slot"] = json!(slot);
        requests.push(task);
    }
    let issued = Cell::new(0usize);
    let saved = Cell::new(0usize);
    let error = run
        .dispatch(
            now(),
            None,
            |line| {
                assert!(line.ends_with('\n'));
                let receipt = parse(line).unwrap();
                assert_eq!(receipt["slot"], saved.get());
                assert_eq!(issued.get(), saved.get() + 1);
                if saved.get() == 1 {
                    return Err("disk full".into());
                }
                saved.set(saved.get() + 1);
                Ok(())
            },
            |_| {
                assert_eq!(issued.get(), saved.get());
                issued.set(issued.get() + 1);
                async { (Some(200), Ok(chat())) }
            },
        )
        .await
        .unwrap_err();
    assert_eq!(error, "disk full");
    assert_eq!((issued.get(), saved.get()), (2, 1));
}
