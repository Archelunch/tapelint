//! Preview and execute a bounded, single-variable diagnostic.
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tapelint_eval::{Evaluator, Record, parse};
use url::{Host, Url};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u8,
    url: String,
    model: String,
    limits: Vec<u32>,
    #[serde(default)]
    efforts: Vec<String>,
    #[serde(default)]
    caps: Vec<u32>,
    seed: Option<u32>,
    stop: Option<String>,
    backend: Option<String>,
    revision: Option<String>,
    quantization: Option<String>,
    template: Option<String>,
    provider: Option<String>,
    reserve_micros: Option<u64>,
    stop_micros: Option<u64>,
    price_expires: Option<u64>,
    #[serde(default)]
    strict: bool,
    #[serde(default = "one")]
    concurrency: usize,
}
fn one() -> usize {
    1
}
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
pub struct Plan {
    config: Config,
    local: bool,
    requests: Vec<Value>,
}
fn schema() -> Value {
    json!({"type":"object","properties":{"answer":{"type":"integer"}},"required":["answer"],"additionalProperties":false})
}
impl Plan {
    pub fn read(profile: &str, text: &str) -> Result<Self, &'static str> {
        let c: Config =
            serde_json::from_value(parse(text)?).map_err(|_| "invalid profile fields")?;
        let u = Url::parse(&c.url).map_err(|_| "invalid URL")?;
        let local = match profile {
            "local" => true,
            "hosted" => false,
            _ => return Err("unknown profile"),
        };
        let loopback = match u.host() {
            Some(Host::Ipv4(ip)) => ip.is_loopback(),
            Some(Host::Ipv6(ip)) => ip.is_loopback(),
            _ => false,
        };
        if !u.username().is_empty()
            || u.password().is_some()
            || u.query().is_some()
            || u.fragment().is_some()
            || !matches!(u.scheme(), "http" | "https")
            || u.as_str() != c.url
            || (local && !loopback)
            || (!local && (loopback || u.scheme() != "https"))
        {
            return Err(
                "use a canonical numeric loopback URL for local or a credential-free HTTPS base for hosted",
            );
        }
        if c.stop
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 64)
            || c.version != 1
            || c.model.trim().is_empty()
            || c.model.len() > 256
            || !(1..=4).contains(&c.concurrency)
            || c.limits.is_empty()
            || c.limits.iter().any(|l| !(1..=65536).contains(l))
            || (!c.efforts.is_empty() && !c.caps.is_empty())
            || (c.limits.len() > 1 && (!c.efforts.is_empty() || !c.caps.is_empty()))
            || c.caps.iter().any(|cap| *cap == 0 || *cap >= c.limits[0])
            || c.efforts.iter().any(|e| {
                !matches!(
                    e.as_str(),
                    "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
                )
            })
        {
            return Err("check profile, limits and concurrency, vary only one setting");
        }
        let n = c.limits.len() + c.efforts.len() + c.caps.len();
        if !(2..=12).contains(&n) {
            return Err("expected 2 to 12 requests");
        }
        if !local
            && (c.reserve_micros.unwrap_or(0) == 0
                || c.stop_micros.unwrap_or(0) < c.reserve_micros.unwrap_or(0)
                || c.price_expires.is_none())
        {
            return Err(
                "hosted plans require a price expiry, positive per-call reserve and stop threshold",
            );
        }
        let mut requests = Vec::new();
        for i in 0..n {
            let limit = c.limits[i.min(c.limits.len() - 1)];
            let mut b = json!({"model":c.model,"messages":[{"role":"user","content":"Copy this JSON object exactly. Return only this object with no other text. {\"answer\":7}"}],"temperature":0,"max_tokens":limit});
            if let Some(seed) = c.seed {
                b["seed"] = json!(seed)
            }
            if let Some(stop) = &c.stop {
                b["stop"] = json!([stop])
            }
            if c.strict {
                b["response_format"] = json!({"type":"json_schema","json_schema":{"name":"answer","strict":true,"schema":schema()}})
            }
            if let Some(provider) = &c.provider {
                b["provider"] = json!({"only":[provider],"allow_fallbacks":false})
            }
            if i > 0 && !c.efforts.is_empty() {
                b["reasoning"] = json!({"effort":c.efforts[i-1]})
            }
            if i > 0 && !c.caps.is_empty() {
                b["reasoning"] = json!({"max_tokens":c.caps[i-1]})
            }
            if requests.contains(&b) {
                return Err("duplicate settings");
            }
            requests.push(b);
        }
        Ok(Self {
            config: c,
            local,
            requests,
        })
    }
    fn token(&self, t: u64) -> String {
        let bytes = json!([1, t, self.local, self.config, self.requests]).to_string();
        let hash = digest(&SHA256, bytes.as_bytes());
        let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!("{t}-{hex}")
    }
    pub fn approved(&self, token: &str, time: u64) -> bool {
        let Some(t) = token
            .split_once('-')
            .and_then(|(v, _)| v.parse::<u64>().ok())
        else {
            return false;
        };
        t <= time
            && time - t < 600
            && token == self.token(t)
            && (self.local || self.config.price_expires.is_some_and(|x| x > time))
    }
    pub fn preview(&self, time: u64) -> Value {
        let c = &self.config;
        json!({"version":1,"pack":"copy@1","local":self.local,"destination":self.endpoint(),"model":c.model,"provider":c.provider,
            "backend":c.backend,"revision":c.revision,"quantization":c.quantization,"template":c.template,
            "calls":self.requests.len(),"concurrency":c.concurrency,"limits":c.limits,"efforts":c.efforts,"caps":c.caps,
            "strict":c.strict,"seed":c.seed,"stop":c.stop,"payload":"fixed synthetic JSON copy task","outbound_fields":self.requests.iter().map(|b|b.as_object().unwrap().keys().collect::<Vec<_>>()).collect::<Vec<_>>(),
            "reserve_micros":c.reserve_micros,"stop_micros":c.stop_micros,"price_expires":c.price_expires,
            "expires":time.saturating_add(600),"approval":self.token(time)})
    }
    fn endpoint(&self) -> String {
        format!("{}/chat/completions", self.config.url.trim_end_matches('/'))
    }
    pub async fn execute(
        &self,
        approval: &str,
        save: Option<&mut dyn std::io::Write>,
    ) -> Result<Value, &'static str> {
        if save.is_some() && !self.local {
            return Err("only local replies can be saved");
        }
        if !self.approved(approval, now()) {
            return Err("preview again, approval or price is invalid or expired");
        }
        let c = &self.config;
        let key = if self.local {
            None
        } else {
            if std::env::var("TAPELINT_HOSTED_URL").ok().as_ref() != Some(&c.url) {
                return Err("hosted URL must match TAPELINT_HOSTED_URL");
            }
            Some(
                std::env::var("TAPELINT_HOSTED_KEY")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .ok_or("missing hosted credential")?,
            )
        };
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(Duration::from_secs(90))
            .build()
            .map_err(|_| "client unavailable")?;
        self.dispatch(approval, save, client, key, send).await
    }

    async fn dispatch<F, Fut>(
        &self,
        approval: &str,
        mut save: Option<&mut dyn std::io::Write>,
        client: reqwest::Client,
        key: Option<String>,
        send: F,
    ) -> Result<Value, &'static str>
    where
        F: Fn(reqwest::RequestBuilder) -> Fut,
        Fut: std::future::Future<Output = (Option<u16>, Value, &'static str)> + Send + 'static,
    {
        let c = &self.config;
        let reserve = if self.local {
            0
        } else {
            c.reserve_micros.unwrap()
        };
        let stop = if self.local {
            u64::MAX
        } else {
            c.stop_micros.unwrap()
        };
        let mut reports = vec![];
        let mut budget = Budget {
            reserve,
            stop,
            spent: 0,
        };
        let mut stopped = None;
        let mut e = Evaluator::default();
        while reports.len() < self.requests.len() {
            if !self.approved(approval, now()) {
                stopped = Some("expired");
                break;
            }
            let mut tasks = Vec::new();
            for b in self
                .requests
                .iter()
                .skip(reports.len())
                .take(budget.batch_size(c.concurrency))
            {
                let mut req = client.post(self.endpoint()).json(b);
                if let Some(k) = &key {
                    req = req.bearer_auth(k)
                }
                let response = send(req);
                tasks.push(tokio::spawn(async move {
                    let start = Instant::now();
                    (response.await, start.elapsed().as_millis())
                }));
            }
            if tasks.is_empty() {
                stopped = Some("stop_threshold");
                break;
            }
            for task in tasks {
                let ((status, mut body, mut transport), ms) = task
                    .await
                    .unwrap_or(((None, Value::Null, "task_failed"), 0));
                if key.as_ref().is_some_and(|k| contains_secret(&body, k)) {
                    body = Value::Null;
                    transport = "credential_echo";
                }
                let i = reports.len();
                let b = &self.requests[i];
                let u = &body["usage"];
                let cost = if self.local {
                    Some(0.)
                } else {
                    u["cost"].as_f64().filter(|v| *v >= 0.)
                };
                if let Err(reason) = budget.record(cost) {
                    stopped = Some(reason)
                }
                if transport != "ok" {
                    stopped = Some("delivery_error")
                }
                let choice = &body["choices"][0];
                let msg = &choice["message"];
                let raw = msg["content"].as_str();
                let provenance = content_state(msg);
                let finish = choice["finish_reason"].as_str();
                let state = if transport != "ok" {
                    transport
                } else if finish == Some("content_filter")
                    || msg["refusal"].as_str().is_some_and(|s| !s.is_empty())
                {
                    "refused"
                } else if !msg.is_object()
                    || !choice["error"].is_null()
                    || !body["error"].is_null()
                    || (raw.is_none() && (finish != Some("length") || provenance.is_none()))
                    || !matches!(finish, Some("length" | "stop"))
                {
                    stopped = Some("malformed_response");
                    "malformed_response"
                } else {
                    "ok"
                };
                let input = u["prompt_tokens"].as_u64();
                let output = u["completion_tokens"].as_u64();
                let reasoning = u
                    .pointer("/completion_tokens_details/reasoning_tokens")
                    .or(u.get("reasoning_tokens"))
                    .and_then(Value::as_u64);
                let model = body["model"].as_str();
                let provider = body["provider"].as_str();
                let record = json!({
                    "version":1,"case":{"id":format!("copy-{i}"),"schema":schema(),"expected":{"answer":7},"targets":["/answer"]},
                    "attempt":{"backend":c.backend,"revision":c.revision,"quantization":c.quantization,"template":c.template,
                        "model":c.model,"provider":provider,"reported_model":model,"requested":c.provider,
                        "input_tokens":input,"cost":cost,"setting":b["reasoning"]["effort"],"variant":i.to_string(),
                        "raw":raw,"content_state":provenance,"http":status,"transport":state,"finish":finish,"request":b,
                        "limit":b["max_tokens"],"cap":b["reasoning"]["max_tokens"],"output_tokens":output,"reasoning_tokens":reasoning}
                });
                if let Some(writer) = save.as_deref_mut() {
                    if !self.local {
                        return Err("only local replies can be saved");
                    }
                    writeln!(writer, "{record}").map_err(|_| "cannot persist sample")?;
                }
                let report = e.score(&Record::read(&record.to_string())?)?;
                let next = next_test(&report);
                reports.push(json!({"backend":c.backend,"revision":c.revision,"quantization":c.quantization,"template":c.template,
                    "report":report,"duration_ms":ms,"http":status,"finish":finish,"transport":state,
                    "reported_model":model,"provider":provider,"input_tokens":input,"output_tokens":output,
                    "reasoning_tokens":reasoning,"limit":b["max_tokens"],"reasoning":b["reasoning"],"cost":cost,
                    "next_test":next}));
            }
            if stopped.is_some() {
                break;
            }
        }
        Ok(
            json!({"version":1,"pack":"copy@1","config":c,"planned":self.requests.len(),"sent":reports.len(),"unsent":self.requests.len()-reports.len(),
                "unpriced":reports.iter().filter(|r|r["cost"].is_null()).count(),"known_micros":budget.spent,"stopped":stopped,"results":reports}),
        )
    }
}
pub(crate) fn content_state(message: &Value) -> Option<&'static str> {
    match message.get("content") {
        None => Some("absent"),
        Some(Value::Null) => Some("null"),
        _ => None,
    }
}
fn next_test(report: &tapelint_eval::Report) -> Option<&'static str> {
    if report.diagnosis.possible_exhaustion {
        return Some(
            "No answer text was captured at a reasoning-heavy length stop. Check content capture and repeat with only the completion limit increased.",
        );
    }
    Some(match report.diagnosis.symptom {
        "likely_exhaustion" => {
            "The empty answer reached the limit with at least 95% reasoning. Compare a larger total limit first, then test lower effort separately."
        }
        "empty_length" => {
            "The answer was empty at a length stop. Check usage before assigning a cause."
        }
        "length" => {
            "The response reached a length stop. Keep the same request and increase only its completion limit."
        }
        "empty" => {
            "The request returned no visible text. Check the output channel and server stop settings."
        }
        "refused" => {
            "The server refused the task. Inspect the refusal policy before changing token settings."
        }
        "rate_limited" => "The route was rate limited. Check quota and pacing before repeating.",
        "content" if report.parse == "fail" => {
            "The text is not strict JSON. Inspect delimiters and the template before changing the schema."
        }
        "content" if report.schema == "fail" => {
            "The reply violates the schema. Inspect invalid paths and the server's supported constraints."
        }
        "content" if report.full == "fail" => {
            "The JSON shape passed but a reference value differs. Inspect the recorded paths."
        }
        "content" => return None,
        _ => {
            "Delivery was incomplete. Check the endpoint and transport before changing the token limit."
        }
    })
}

pub(crate) async fn send(req: reqwest::RequestBuilder) -> (Option<u16>, Value, &'static str) {
    let mut r = match req.send().await {
        Err(e) => {
            return (
                None,
                Value::Null,
                if e.is_timeout() {
                    "timeout"
                } else {
                    "disconnected"
                },
            );
        }
        Ok(r) => r,
    };
    let code = Some(r.status().as_u16());
    if !r.status().is_success() {
        return (code, Value::Null, "http_error");
    }
    let mut bytes = vec![];
    loop {
        match r.chunk().await {
            Ok(None) => break,
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= 1048576 => {
                bytes.extend_from_slice(&chunk)
            }
            _ => return (code, Value::Null, "disconnected"),
        }
    }
    match std::str::from_utf8(&bytes).ok().and_then(|s| parse(s).ok()) {
        Some(v) if v.pointer("/choices/0/message").is_some() => (code, v, "ok"),
        _ => (code, Value::Null, "malformed_response"),
    }
}

pub(crate) fn contains_secret(value: &Value, secret: &str) -> bool {
    match value {
        Value::String(text) => text.contains(secret),
        Value::Array(items) => items.iter().any(|v| contains_secret(v, secret)),
        Value::Object(obj) => obj
            .iter()
            .any(|(k, v)| k.contains(secret) || contains_secret(v, secret)),
        _ => false,
    }
}
#[test]
fn rejects_echoed_headers_and_keys() {
    assert!(contains_secret(
        &json!({"choices":[{"content":"Bearer sample-token"}]}),
        "sample-token"
    ));
    assert!(contains_secret(
        &json!({"sample-token":true}),
        "sample-token"
    ));
}

struct Budget {
    reserve: u64,
    stop: u64,
    spent: u64,
}
impl Budget {
    fn batch_size(&self, concurrency: usize) -> usize {
        let available = self.stop.saturating_sub(self.spent);
        available
            .checked_div(self.reserve)
            .map_or(concurrency, |n| n.min(concurrency as u64) as usize)
    }
    fn record(&mut self, cost: Option<f64>) -> Result<(), &'static str> {
        let Some(cost) = cost else {
            return Err("missing_cost");
        };
        let actual = (cost * 1e6).ceil() as u64;
        self.spent = self.spent.saturating_add(actual);
        if actual > self.reserve {
            Err("reserve_exceeded")
        } else {
            Ok(())
        }
    }
}
#[test]
fn reserve_concurrent_costs_before_dispatch() {
    let mut budget = Budget {
        reserve: 100,
        stop: 250,
        spent: 0,
    };
    assert_eq!(budget.batch_size(4), 2);
    assert!(budget.record(Some(0.0001)).is_ok());
    assert_eq!(budget.batch_size(4), 1);
    assert_eq!(budget.record(None), Err("missing_cost"));
    assert_eq!(budget.record(Some(0.0002)), Err("reserve_exceeded"));
    assert_eq!(budget.batch_size(4), 0);
}

#[cfg(test)]
mod hosted {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Barrier;

    #[tokio::test]
    async fn local_identity_survives_capture_without_changing_requests() {
        let p=Plan::read("local",r#"{"version":1,"url":"http://127.0.0.1:1234/v1","model":"tiny","limits":[128,256],"backend":"local","revision":"v2","quantization":"4bit","template":"chat"}"#).unwrap();
        let mut bytes = Vec::new();
        let result=p.dispatch(&p.token(now()),Some(&mut bytes),reqwest::Client::new(),None,|request|async move{
            let req=request.build().unwrap();
            let body:Value=serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
            assert!(body.get("backend").is_none());
            (Some(200),json!({"choices":[{"finish_reason":"stop","message":{"content":"{\"answer\":7}"}}]}),"ok")
        }).await.unwrap();
        let saved: Value =
            serde_json::from_slice(bytes.split(|&c| c == b'\n').next().unwrap()).unwrap();
        for k in ["backend", "revision", "quantization", "template"] {
            assert_eq!(saved["attempt"][k], p.preview(now())[k]);
            assert!(!result["results"][0][k].is_null());
        }
    }

    fn plan(controls: Value) -> Plan {
        let mut c = json!({"version":1,"url":"https://example.invalid/v1","model":"tiny",
             "limits":[128],"concurrency":4,"reserve_micros":100,"stop_micros":210,"price_expires":now()+120});
        c.as_object_mut()
            .unwrap()
            .extend(controls.as_object().unwrap().clone());
        Plan::read("hosted", &c.to_string()).unwrap()
    }

    #[tokio::test]
    async fn account_for_every_in_flight_call_on_a_bad_receipt() {
        let p = plan(json!({"efforts":["low","high"]}));
        let token = p.token(now());
        let barrier = Arc::new(Barrier::new(2));
        let run=p.dispatch(&token,None,reqwest::Client::new(),Some("fake-receipt-token".into()),move |request|{
            let barrier=barrier.clone();
            async move{
                let req=request.build().unwrap();
                assert_eq!(req.url().as_str(),"https://example.invalid/v1/chat/completions");
                assert_eq!(req.headers()["authorization"],"Bearer fake-receipt-token");
                let body:Value=serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                barrier.wait().await;
                let reply=if body.get("reasoning").is_none(){
                    json!({"choices":[{"finish_reason":"stop","message":{"content":[]}}],"usage":{"prompt_tokens":"unknown"}})
                } else {
                    assert_eq!(body["reasoning"]["effort"],"low");
                    json!({"choices":[{"finish_reason":"stop","message":{"content":"{\"answer\":7}"}}],"usage":{"cost":0.000095}})
                };
                (Some(200),reply,"ok")
            }
        });
        let result = tokio::time::timeout(Duration::from_secs(3), run)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result["sent"], 2);
        assert_eq!(result["unpriced"], 1);
        assert_eq!(result["unsent"], 1);
        assert_eq!(result["known_micros"], 95);
        assert_eq!(result["results"][1]["report"]["full"], "pass");
        assert_eq!(result["stopped"], "malformed_response");
        assert!(!result.to_string().contains("fake-receipt-token"));
    }

    #[tokio::test]
    async fn charge_and_cap_are_independent() {
        for (cost, reason, sent) in [
            (Value::Null, "missing_cost", 1),
            (json!(0.0001), "stop_threshold", 2),
            (json!(0.00015), "reserve_exceeded", 1),
        ] {
            let p = plan(json!({"caps":[32,64],"concurrency":1}));
            let result=p.dispatch(&p.token(now()),None,reqwest::Client::new(),None,|request|{
                let req=request.build().unwrap();
                let body:Value=serde_json::from_slice(req.body().unwrap().as_bytes().unwrap()).unwrap();
                if body.get("reasoning").is_some(){assert_eq!(body["reasoning"],json!({"max_tokens":32}))}
                let response=json!({"choices":[{"finish_reason":"length","message":{"content":null}}],
                    "usage":{"cost":cost,"completion_tokens":128,"completion_tokens_details":{"reasoning_tokens":128}}});
                async move{(Some(200),response,"ok")}
            }).await.unwrap();
            assert_eq!(result["sent"], sent);
            assert_eq!(result["stopped"], reason);
            let d = &result["results"][0]["report"]["diagnosis"];
            assert_eq!(d["symptom"], "missing_reply");
            assert_eq!(d["content_state"], "null");
            assert_eq!(d["possible_exhaustion"], true);
            assert_eq!(d["visible_bytes"], Value::Null);
        }
    }
}
