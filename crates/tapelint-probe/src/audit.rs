//! Explicitly approved, sequential execution of a fixed synthetic audit.
use crate::doctor::{contains_secret, content_state, now, send};
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::time::Duration;
use tapelint_eval::audit::{Audit, micros};
use url::{Host, Url};

pub struct Run {
    audit: Audit,
    plan: Value,
    local: bool,
    reserve: Option<u64>,
    stop: Option<u64>,
    expires: Option<u64>,
}
impl Run {
    pub fn new(
        audit: Audit,
        base_url: Option<&str>,
        reverse: bool,
        reserve: Option<u64>,
        stop: Option<u64>,
        expires: Option<u64>,
    ) -> Result<Self, &'static str> {
        let mut plan = audit.plan();
        let local = plan["provider"] == "local";
        let base = match (local, base_url) {
            (true, Some(base)) => {
                let url = Url::parse(base).map_err(|_| "invalid base URL")?;
                let loopback = match url.host() {
                    Some(Host::Ipv4(ip)) => ip.is_loopback(),
                    Some(Host::Ipv6(ip)) => ip.is_loopback(),
                    _ => false,
                };
                if !loopback
                    || !matches!(url.scheme(), "http" | "https")
                    || url.as_str() != base
                    || url.password().is_some()
                    || !url.username().is_empty()
                    || url.query().is_some()
                    || url.fragment().is_some()
                {
                    return Err(
                        "local audits require a numeric loopback URL without credentials, query or fragment",
                    );
                }
                base
            }
            (false, None) => "https://openrouter.ai/api/v1",
            _ => return Err("use --base-url only with provider local"),
        };
        if reverse {
            plan["tasks"].as_array_mut().unwrap().reverse();
        }
        plan["reverse"] = json!(reverse);
        plan["destination"] = json!(format!("{}/chat/completions", base.trim_end_matches('/')));
        plan["reserve_micros"] = json!(reserve);
        plan["stop_micros"] = json!(stop);
        plan["price_expires"] = json!(expires);
        plan["planned_reserve_micros"] =
            json!(reserve.and_then(|n| n.checked_mul(plan["calls"].as_u64()?)));
        Ok(Self {
            audit,
            plan,
            local,
            reserve,
            stop,
            expires,
        })
    }

    fn token(&self, time: u64) -> String {
        let hash = digest(&SHA256, json!([time, self.plan]).to_string().as_bytes());
        let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!("{time}-{hex}")
    }
    fn allowed(&self, time: u64) -> bool {
        self.local
            || matches!((self.reserve,self.stop,self.expires),(Some(r),Some(s),Some(t))if r>0 && r<=s && s<=1_000_000_000_000 && time<t)
    }
    pub fn preview(&self, time: u64) -> Value {
        let mut p = self.plan.clone();
        p["approval"] = if self.allowed(time) {
            json!(self.token(time))
        } else {
            Value::Null
        };
        p["expires"] = json!(time.saturating_add(600));
        p
    }

    pub async fn execute(
        &self,
        token: &str,
        save: Option<&std::path::Path>,
    ) -> Result<Value, String> {
        let start = token
            .split_once('-')
            .and_then(|(t, _)| t.parse::<u64>().ok())
            .ok_or("invalid approval")?;
        if !self.allowed(now())
            || self.token(start) != token
            || !matches!(now().checked_sub(start), Some(0..600))
        {
            return Err("preview again, approval or price is invalid or expired".into());
        }
        let key = if self.local {
            None
        } else {
            Some(
                std::env::var("OPENROUTER_API_KEY")
                    .ok()
                    .filter(|k| !k.trim().is_empty())
                    .ok_or("missing OPENROUTER_API_KEY")?,
            )
        };
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|_| "client unavailable")?;
        let mut file = if let Some(path) = save {
            let mut options = std::fs::OpenOptions::new();
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            Some(
                options
                    .write(true)
                    .create_new(true)
                    .open(path)
                    .map_err(|_| "select a new writable file")?,
            )
        } else {
            None
        };
        self.dispatch(
            start,
            file.as_mut().map(|f| f as &mut dyn std::io::Write),
            client,
            key,
            send,
        )
        .await
    }

    async fn dispatch<F, Fut>(
        &self,
        start: u64,
        mut save: Option<&mut dyn std::io::Write>,
        client: reqwest::Client,
        key: Option<String>,
        send: F,
    ) -> Result<Value, String>
    where
        F: Fn(reqwest::RequestBuilder) -> Fut,
        Fut: Future<Output = (Option<u16>, Value, &'static str)>,
    {
        let mut records = String::new();
        let mut stopped = None;
        let mut spent = 0;
        for t in self.plan["tasks"].as_array().unwrap() {
            let time = now();
            if !self.allowed(time) || !matches!(time.checked_sub(start), Some(0..600)) {
                stopped = Some("expired");
                break;
            }
            if !self.local && self.reserve.unwrap() > self.stop.unwrap().saturating_sub(spent) {
                stopped = Some("stop_threshold");
                break;
            }
            let mut req = client
                .post(self.plan["destination"].as_str().unwrap())
                .json(&t["request"]);
            if let Some(k) = &key {
                req = req.bearer_auth(k)
            }
            let (status, mut body, mut state) = send(req).await;
            if key.as_ref().is_some_and(|s| contains_secret(&body, s)) {
                body = Value::Null;
                state = "credential_echo";
            }
            let usage = &body["usage"];
            let cost = if self.local {
                Some(0.)
            } else {
                usage["cost"].as_f64().filter(|v| micros(*v).is_ok())
            };
            let choice = &body["choices"][0];
            let msg = &choice["message"];
            let text = msg["content"].as_str();
            let finish = choice["finish_reason"].as_str();
            if state != "ok" || status != Some(200) {
                stopped = Some("delivery_error")
            } else if body["choices"].as_array().map(Vec::len) != Some(1)
                || !msg.is_object()
                || finish.is_none()
                || (!msg["content"].is_null() && text.is_none())
                || !msg["tool_calls"].is_null()
                || !msg["function_call"].is_null()
            {
                state = "malformed_response";
                stopped = Some(state);
            } else if msg["refusal"].as_str().is_some_and(|s| !s.is_empty())
                || finish == Some("content_filter")
            {
                state = "refused";
                stopped = Some(state);
            } else if !body["error"].is_null()
                || !choice["error"].is_null()
                || !matches!(finish, Some("stop" | "length"))
            {
                state = "provider_error";
                stopped = Some(state);
            } else if body["model"] != self.plan["model"]
                || (!self.local && body["provider"] != self.plan["provider_name"])
            {
                stopped = Some("route_mismatch");
            } else if text.is_none() && finish != Some("length") {
                stopped = Some("missing_content")
            }
            if let Some(cost) = cost {
                let charge = micros(cost)?;
                spent += charge;
                if !self.local && charge > self.reserve.unwrap() {
                    stopped = Some("over_reserve")
                }
            } else if stopped.is_none() {
                stopped = Some("unpriced")
            }
            let record = json!({"version":1,"case":{"id":t["id"],"schema":t["schema"],"expected":t["expected"]},
                "attempt":{"raw":text,"content_state":content_state(msg),"transport":state,"finish":finish,"http":status,
                "request":t["request"],"requested":self.plan["provider"],"provider":body["provider"].as_str(),
                "reported_model":body["model"].as_str(),"input_tokens":usage["prompt_tokens"].as_u64(),
                "output_tokens":usage["completion_tokens"].as_u64(),"cost":cost,"date":time.to_string(),
                "reasoning_tokens":usage["completion_tokens_details"]["reasoning_tokens"].as_u64().or_else(||usage["reasoning_tokens"].as_u64()),
                "variant":"dependencies@1"}});
            let line = format!("{record}\n");
            if let Some(w) = save.as_deref_mut() {
                w.write_all(line.as_bytes())
                    .map_err(|_| "cannot save audit, stopped")?;
            }
            records += &line;
            if stopped.is_some() {
                break;
            }
        }
        let mut report = self.audit.score(&records)?;
        report["reverse"] = self.plan["reverse"].clone();
        report["stopped"] = json!(stopped);
        Ok(report)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn hosted_guard_stops_before_any_followup() {
        for (cost, model, reason) in [
            (Value::Null, "example/model", "unpriced"),
            (json!(0.000021), "example/model", "over_reserve"),
            (json!(0.000010), "elsewhere", "route_mismatch"),
            (json!(0.000010), "sensitive-test-key", "delivery_error"),
            (json!(0.000010), "example/model", "stop_threshold"),
        ] {
            let r = Run::new(
                Audit::new("example/model", "test", "Test", "default").unwrap(),
                None,
                false,
                Some(20),
                Some(20),
                Some(now() + 100),
            )
            .unwrap();
            let result=r.dispatch(now(),None,reqwest::Client::new(),Some("sensitive-test-key".into()),|req|{
                let req=req.build().unwrap();
                assert_eq!(req.url().as_str(),"https://openrouter.ai/api/v1/chat/completions");
                let body=json!({"choices":[{"message":{"content":"{}"},"finish_reason":"stop"}],"usage":{"cost":cost},"model":model,"provider":"Test"});
                async move{(Some(200),body,"ok")}
            }).await.unwrap();
            assert_eq!(result["sent"], 1);
            assert_eq!(result["stopped"], reason);
            assert!(!result.to_string().contains("sensitive-test-key"));
        }
    }
    #[tokio::test]
    async fn stop_on_error_inside_successful_envelope() {
        for choice in [
            json!({"message":{"content":""},"finish_reason":"error"}),
            json!({"message":{"content":"{}"},"finish_reason":"stop","error":{"code":500}}),
        ] {
            let mut r = run(false);
            r.expires = Some(now() + 90);
            let result=r.dispatch(now(),None,reqwest::Client::new(),None,|_|{
                let body=json!({"choices":[choice],"model":"example/model","provider":"Test","usage":{"cost":0}});
                async move{(Some(200),body,"ok")}
            }).await.unwrap();
            assert_eq!(result["sent"], 1);
            assert_eq!(result["stopped"], "provider_error");
        }
    }
    fn run(reverse: bool) -> Run {
        Run::new(
            Audit::new("example/model", "test", "Test", "default").unwrap(),
            None,
            reverse,
            Some(20),
            Some(160),
            Some(100),
        )
        .unwrap()
    }
    #[test]
    fn approvals_bind_sequence_and_expire() {
        let r = run(false);
        assert!(r.preview(99)["approval"].is_string());
        assert!(r.preview(100)["approval"].is_null());
        assert_ne!(r.token(98), run(true).token(98));
        for url in [
            "https://example.org/v1",
            "http://user@127.0.0.1/v1",
            "http://localhost/v1",
        ] {
            assert!(
                Run::new(
                    Audit::new("m", "local", "local", "default").unwrap(),
                    Some(url),
                    false,
                    None,
                    None,
                    None
                )
                .is_err()
            );
        }
    }
}
