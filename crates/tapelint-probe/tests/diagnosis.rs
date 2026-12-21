use serde_json::json;
use tapelint_probe::doctor::Plan;
#[test]
fn approvals_bind_destination_and_limits() {
    let mut config =
        json!({"version":1,"url":"http://127.0.0.1:7777/v1","model":"tiny","limits":[1,64]});
    let p = Plan::read("local", &config.to_string()).unwrap();
    let token = p.preview(100)["approval"].as_str().unwrap().to_string();
    assert!(p.approved(&token, 101));
    assert!(!p.approved(&token, 1000));
    config["limits"][1] = json!(72);
    assert!(
        !Plan::read("local", &config.to_string())
            .unwrap()
            .approved(&token, 101)
    );
    config["url"] = json!("http://localhost.invalid/v1");
    assert!(Plan::read("local", &config.to_string()).is_err());
}

#[test]
fn symptoms_preserve_unknown_usage_and_partial_answers() {
    use tapelint_eval::{Attempt, diagnosis::diagnose};
    for (raw, finish, reasoning, http, transport, expected) in [
        ("", "length", Some(95), 200, "ok", "likely_exhaustion"),
        ("", "length", Some(101), 200, "ok", "empty_length"),
        ("", "length", None, 200, "ok", "empty_length"),
        ("{", "length", Some(100), 200, "ok", "length"),
        ("", "stop", Some(100), 200, "ok", "empty"),
        ("", "length", Some(100), 429, "ok", "rate_limited"),
        ("", "length", Some(100), 404, "blocked", "blocked"),
        ("", "length", Some(100), 200, "refused", "refused"),
        ("", "length", Some(100), 200, "disconnected", "disconnected"),
    ] {
        let a = Attempt {
            raw: Some(raw.into()),
            http: Some(http),
            transport: Some(transport.into()),
            finish: Some(finish.into()),
            output_tokens: Some(100),
            reasoning_tokens: reasoning,
            limit: Some(100),
            cap: Some(94),
            ..Default::default()
        };
        let d = diagnose(&a);
        assert_eq!(d.symptom, expected);
        if reasoning == Some(95) {
            assert_eq!((d.over_cap, d.over_cap_grace), (Some(true), Some(false)))
        }
    }
}
#[tokio::test]
async fn no_dispatch_on_preview_and_no_redirect_followed() {
    use tapelint_probe::doctor::now;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
        time::{Duration, timeout},
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let config = json!({"version":1,"url":url,"model":"local","limits":[1,16]});
    let plan = Plan::read("local", &config.to_string()).unwrap();
    let preview = plan.preview(now());
    assert!(plan.execute("forged", None).await.is_err());
    assert!(
        timeout(Duration::from_millis(25), listener.accept())
            .await
            .is_err()
    );
    let task = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut b = [0; 4096];
        let n = sock.read(&mut b).await.unwrap();
        assert!(
            !String::from_utf8_lossy(&b[..n])
                .to_lowercase()
                .contains("authorization:")
        );
        sock.write_all(format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {url}/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
        drop(sock);
        assert!(
            timeout(Duration::from_millis(100), listener.accept())
                .await
                .is_err()
        );
    });
    let result = plan
        .execute(preview["approval"].as_str().unwrap(), None)
        .await
        .unwrap();
    assert_eq!(result["sent"], 1);
    assert_eq!(result["results"][0]["http"], 307);
    task.await.unwrap();
}

#[test]
fn no_unpriced_or_expired_hosted_dispatch() {
    let mut c =
        json!({"version":1,"url":"https://example.invalid/v1","model":"test","limits":[1,20]});
    assert!(Plan::read("hosted", &c.to_string()).is_err());
    c["reserve_micros"] = json!(1);
    c["stop_micros"] = json!(2);
    c["price_expires"] = json!(100);
    let p = Plan::read("hosted", &c.to_string()).unwrap();
    assert!(!p.approved(p.preview(90)["approval"].as_str().unwrap(), 100));
}
