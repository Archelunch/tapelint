use super::*;
use tapelint_eval::parse;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Duration, timeout},
};

fn suite() -> Experiment {
    Experiment::new(&json!({"dataset":[{"id":"a","prompt":"private prompt one","expected":{"x":1}},{"id":"b","prompt":"private prompt two","expected":{"x":1}}],
        "schema":{"type":"object","properties":{"x":{"type":"integer"}},"required":["x"],"additionalProperties":false}})).unwrap()
}
fn local(port: u16) -> Value {
    json!({"kind":"local","model":"test","base_url":format!("http://127.0.0.1:{port}/v1"),"temperature":0})
}
fn hosted() -> Value {
    json!({"kind":"openai","model":"test","reserve_micros":100,"stop_micros":200,"price_expires":now()+3600})
}
fn reply() -> Value {
    json!({"model":"test","choices":[{"message":{"content":"{\"x\":1}"},"finish_reason":"stop"}]})
}

#[tokio::test]
async fn two_live_loopback_profiles_out_of_order() {
    let a = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let b = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let profiles = json!({"first":local(a.local_addr().unwrap().port()),"second":local(b.local_addr().unwrap().port())});
    let exp = suite();
    let plan = Batch::new(&exp, &profiles, 2, &json!([])).unwrap();
    let preview = plan.preview(now());
    assert_eq!(preview["calls"], 4);
    assert_eq!(preview["baseline"], "first");
    let token = preview["approval"].as_str().unwrap();
    assert!(!plan.approved(token, preview["expires"].as_u64().unwrap()));
    let task = tokio::spawn(async move {
        // With serial dispatch the second accept here would time out.
        let mut clients = vec![];
        for server in [&a, &b, &b, &a] {
            let (mut socket, _) = server.accept().await.unwrap();
            let mut bytes = vec![];
            let mut buf = [0u8; 2048];
            loop {
                let n = socket.read(&mut buf).await.unwrap();
                assert!(n > 0);
                bytes.extend_from_slice(&buf[..n]);
                let body = String::from_utf8_lossy(&bytes).to_lowercase();
                assert!(!body.contains("authorization:"));
                if body.ends_with('}') {
                    break;
                }
            }
            clients.push(socket);
            if clients.len() == 2 {
                while let Some(mut socket) = clients.pop() {
                    let payload = reply().to_string();
                    socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{payload}",payload.len()).as_bytes()).await.unwrap();
                }
            }
        }
    });
    let mut lines = vec![];
    let result = timeout(
        Duration::from_secs(5),
        plan.execute_with_checkpoint(token, || {
            Ok(|s: &str| {
                lines.push(parse(s).unwrap());
                Ok(())
            })
        }),
    )
    .await
    .unwrap()
    .unwrap();
    task.await.unwrap();
    assert_eq!(result["checkpoint"].as_array().unwrap(), &lines);
    let order: Vec<_> = lines
        .iter()
        .filter(|e| e["event"] == "start")
        .map(|e| e["profile"].as_str().unwrap())
        .collect();
    assert_eq!(order, ["first", "second", "second", "first"]);
    // A replay caller may not know the original concurrency.
    let rebuilt = Batch::new(&exp, &profiles, 1, &result["checkpoint"]).unwrap();
    assert_eq!(rebuilt.snapshot()["concurrency_history"], json!([2]));
    assert!(rebuilt.preview(now())["approval"].is_null());
    assert_eq!(rebuilt.snapshot(), result);
    let r = report(&exp, &result).unwrap();
    assert_eq!(r["passed"], true);
    assert_eq!(r["regression_free"], true);
    assert_eq!(r["comparisons"]["second"]["comparisons"][0]["both_pass"], 2);
    assert_ne!(
        r["profiles"]["first"]["destination"],
        r["profiles"]["second"]["destination"]
    );
    assert!(!r.to_string().contains("private prompt"));
    assert!(!r.to_string().contains("\"receipts\""));
}

#[tokio::test]
async fn interrupted_write_requires_new_approval_and_never_resends() {
    let exp = suite();
    let profiles = json!({"a":hosted()});
    let b = Batch::new(&exp, &profiles, 1, &json!([]))
        .unwrap()
        .with_stop_micros(Some(200))
        .unwrap();
    let token = b.preview(now())["approval"].as_str().unwrap().to_owned();
    let mut lines = vec![];
    let failed = b
        .dispatch(
            now(),
            &[None],
            |line| {
                if !lines.is_empty() {
                    return Err("disk full".to_string());
                }
                lines.push(parse(line).unwrap());
                Ok(())
            },
            |_| async { (Some(200), Ok(reply())) },
        )
        .await;
    assert_eq!(failed.unwrap_err(), "disk full");
    let prior = Value::Array(lines);
    let resumed = Batch::new(&exp, &profiles, 1, &prior).unwrap();
    assert!(!resumed.approved(&token, now()));
    let preview = resumed.preview(now());
    assert_eq!(preview["calls"], 1);
    assert_eq!(preview["debited_micros"], 100);
    assert_eq!(preview["stop_micros"], 200);
    assert_eq!(preview["profiles"]["a"]["requests"][0]["slot"], 1);
    assert_eq!(preview["profiles"]["a"]["interrupted"], 1);
    assert!(
        Batch::new(&exp, &profiles, 1, &prior)
            .unwrap()
            .with_stop_micros(Some(300))
            .is_err()
    );
    let mut logged = vec![];
    let result = resumed
        .dispatch(
            now(),
            &[None],
            |s| {
                logged.push(parse(s).unwrap());
                Ok(())
            },
            |req| {
                let r = req.build().unwrap();
                let json: Value =
                    serde_json::from_slice(r.body().unwrap().as_bytes().unwrap()).unwrap();
                assert_eq!(json["messages"][0]["content"], "private prompt two");
                async { (Some(200), Ok(reply())) }
            },
        )
        .await
        .unwrap();
    assert_eq!(logged.len(), 3);
    assert_eq!(logged[0], prior[0]);
    assert_eq!(result["debited_micros"], 200);
    assert_eq!(result["unpriced"], 2);
    assert_eq!(
        result["profiles"]["a"]["receipts"][0]["attempt"]["transport"],
        "interrupted"
    );
    assert_eq!(report(&exp, &result).unwrap()["passed"], false);
    assert_eq!(
        Batch::new(&exp, &profiles, 1, &result["checkpoint"])
            .unwrap()
            .snapshot(),
        result
    );
    let mut tamper = result["checkpoint"].clone();
    tamper[2]["attempt"]["cost"] = json!(0);
    assert!(Batch::new(&exp, &profiles, 1, &tamper).is_err());
    assert!(Batch::new(&exp, &profiles, 1, &json!([prior[0], prior[0]])).is_err());
    let mut other = profiles.clone();
    other["a"]["model"] = json!("different");
    assert!(Batch::new(&exp, &other, 1, &prior).is_err());
}

#[tokio::test]
async fn spend_reservations_expiry_and_releasing_unused_reserve() {
    let exp = suite();
    let profiles = json!({"a":hosted(),"b":hosted()});
    let b = Batch::new(&exp, &profiles, 4, &json!([]))
        .unwrap()
        .with_stop_micros(Some(200))
        .unwrap();
    let stale = b
        .dispatch(
            now() - 601,
            &[None, None],
            |_| Ok(()),
            |_| async { panic!("expired") },
        )
        .await
        .unwrap();
    assert_eq!(stale["sent"], 0);
    assert_eq!(stale["stopped"], "expired");
    let result = b
        .dispatch(
            now(),
            &[None, None],
            |_| Ok(()),
            |_| async { (Some(200), Ok(reply())) },
        )
        .await
        .unwrap();
    assert_eq!(result["sent"], 2);
    assert_eq!(result["stopped"], "stop_threshold");
    assert_eq!(result["debited_micros"], 200);
    assert_eq!(result["checkpoint"][1]["event"], "start");
    assert!(
        Batch::new(&exp, &profiles, 4, &result["checkpoint"])
            .unwrap()
            .preview(now())["approval"]
            .is_null()
    );
    let result = b
        .dispatch(
            now(),
            &[None, None],
            |_| Ok(()),
            |_| async {
                let mut v = reply();
                v["usage"] = json!({"cost":0.00001});
                (Some(200), Ok(v))
            },
        )
        .await
        .unwrap();
    assert_eq!(result["sent"], 4);
    assert_eq!(result["cost_micros"], 40);
    assert_eq!(result["debited_micros"], 40);
    assert_eq!(
        Batch::new(&exp, &profiles, 4, &result["checkpoint"])
            .unwrap()
            .snapshot(),
        result
    );
}

#[tokio::test]
async fn one_failed_profile_does_not_poison_others() {
    let exp = suite();
    let profiles = json!({"a":local(8080),"b":local(8081)});
    for c in [0, 33] {
        assert!(Batch::new(&exp, &profiles, c, &json!([])).is_err());
    }
    let b = Batch::new(&exp, &profiles, 1, &json!([])).unwrap();
    let result = b
        .dispatch(
            now(),
            &[None, None],
            |_| Ok(()),
            |req| async move {
                let mut v = reply();
                if req.build().unwrap().url().port() == Some(8080) {
                    v["model"] = json!("unexpected");
                }
                (Some(200), Ok(v))
            },
        )
        .await
        .unwrap();
    assert_eq!(result["profiles"]["a"]["stopped"], "route_mismatch");
    assert_eq!(result["profiles"]["a"]["sent"], 1);
    assert_eq!(result["profiles"]["b"]["sent"], 2);
    let mut changed = profiles.clone();
    changed["a"] = local(8082);
    assert!(Batch::new(&exp, &changed, 1, &result["checkpoint"]).is_err());
}

#[tokio::test]
async fn saved_checkpoint_is_private_and_never_truncates() {
    let exp = suite();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let profiles = json!({"current":local(port)});
    let batch = Batch::new(&exp, &profiles, 1, &json!([])).unwrap();
    let token = batch.preview(now())["approval"]
        .as_str()
        .unwrap()
        .to_owned();
    let path = std::env::temp_dir().join(format!(
        "tapelint-provider-{}-{port}.jsonl",
        std::process::id()
    ));
    assert!(execute_saved(&batch, "bad", &path).await.is_err());
    assert!(!path.exists());
    let check = path.clone();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let text = std::fs::read_to_string(check).unwrap();
        assert_eq!(parse(text.trim()).unwrap()["event"], "start");
        let mut buf = [0u8; 4096];
        socket.read_exact(&mut buf[..4]).await.unwrap();
        socket
            .write_all(b"HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let result = execute_saved(&batch, &token, &path).await.unwrap();
    server.await.unwrap();
    assert_eq!(result["sent"], 1);
    assert_eq!(result["stopped"], "delivery_error");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
    }
    assert!(execute_saved(&batch, &token, &path).await.is_err());
    let events = std::fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|s| parse(s).unwrap())
        .collect();
    assert_eq!(Value::Array(events), result["checkpoint"]);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn final_delivery_and_route_stops_survive_replay_and_block_regression_pass() {
    let exp = suite();
    let profiles = json!({"control":local(8080),"candidate":local(8081)});
    for reason in ["delivery_error", "route_mismatch"] {
        let b = Batch::new(&exp, &profiles, 1, &json!([])).unwrap();
        let live = b
            .dispatch(
                now(),
                &[None, None],
                |_| Ok(()),
                |req| async move {
                    let req = req.build().unwrap();
                    let body: Value =
                        serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                    let mut v = reply();
                    if body["messages"][0]["content"] == "private prompt two" {
                        if reason == "delivery_error" {
                            return (Some(503), Err("http_error"));
                        }
                        v["model"] = json!("unexpected")
                    }
                    (Some(200), Ok(v))
                },
            )
            .await
            .unwrap();
        assert_eq!(live["sent"], 4);
        assert_eq!(live["stopped"], reason);
        let restored = Batch::new(&exp, &profiles, 1, &live["checkpoint"]).unwrap();
        let snapshot = restored.snapshot();
        assert_eq!(snapshot["stopped"], reason);
        assert_eq!(snapshot, live);
        assert_eq!(report(&exp, &snapshot).unwrap()["regression_free"], false);
        assert!(restored.preview(now())["approval"].is_null());
    }
}

#[tokio::test]
async fn resume_only_dispatches_unaffected_profiles_after_a_stop() {
    let exp = suite();
    let profiles = json!({"a":local(8080),"b":local(8081)});
    let b = Batch::new(&exp, &profiles, 1, &json!([])).unwrap();
    let first = b
        .dispatch(
            now(),
            &[None, None],
            |_| Ok(()),
            |_| async { (Some(503), Err("http_error")) },
        )
        .await
        .unwrap();
    // Restore only the prefix through the first failed request. The other
    // profile still has two calls available, the failed one must remain halted.
    let prefix = json!([first["checkpoint"][0], first["checkpoint"][1]]);
    let resumed = Batch::new(&exp, &profiles, 1, &prefix).unwrap();
    let preview = resumed.preview(now());
    assert!(preview["approval"].is_string());
    assert_eq!(preview["calls"], 2);
    assert_eq!(preview["profiles"]["a"]["stopped"], "delivery_error");
    assert_eq!(preview["profiles"]["a"]["requests"], json!([]));
    let result = resumed
        .dispatch(
            now(),
            &[None, None],
            |_| Ok(()),
            |r| async move {
                assert_eq!(r.build().unwrap().url().port(), Some(8081));
                (Some(200), Ok(reply()))
            },
        )
        .await
        .unwrap();
    assert_eq!(result["stopped"], "delivery_error");
    assert_eq!(result["sent"], 3);
    let restored = Batch::new(&exp, &profiles, 1, &result["checkpoint"]).unwrap();
    assert_eq!(restored.snapshot(), result);
    assert!(restored.preview(now())["approval"].is_null());
    assert_eq!(restored.preview(now())["calls"], 0);
}
