//! Approved dispatch of one profile or a resumable experiment across named profiles.
mod batch;
mod capture;
mod provider;

use crate::doctor::{contains_secret, now};
pub use batch::{Batch, execute_saved, report};
pub use capture::capture;
use provider::{Kind, Provider};
use reqwest::{Client, RequestBuilder};
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::time::Duration;
use tapelint_eval::{audit::micros, experiment::Experiment, parse};

fn client() -> Result<Client, String> {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(60))
        .build()
        .map_err(|_| "cannot build inference client".into())
}

async fn send(request: RequestBuilder) -> (Option<u16>, Result<Value, &'static str>) {
    let mut r = match request.send().await {
        Ok(r) => r,
        Err(e) => {
            return (
                None,
                Err(if e.is_timeout() {
                    "timeout"
                } else {
                    "disconnected"
                }),
            );
        }
    };
    let code = Some(r.status().as_u16());
    if code != Some(200) {
        return (code, Err("http_error"));
    }
    let mut bytes = Vec::new();
    loop {
        match r.chunk().await {
            Ok(None) => break,
            Ok(Some(chunk)) if bytes.len() + chunk.len() <= 1_048_576 => {
                bytes.extend_from_slice(&chunk)
            }
            _ => return (code, Err("incomplete_response")),
        }
    }
    let value = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|s| parse(s).ok())
        .ok_or("invalid_envelope");
    (code, value)
}

const MAX_LINE: usize = 4 * 1024 * 1024;
const MAX_RECEIPTS: usize = 64 * 1024 * 1024;
// Reserve enough space for one compact failure receipt before dispatching.
const FAILURE_SPACE: usize = 512;

fn retain(
    receipts: &mut Vec<Value>,
    remaining: &mut usize,
    mut row: Value,
    on_receipt: impl FnOnce(&str) -> Result<(), String>,
) -> Result<Option<&'static str>, String> {
    let mut line = format!("{row}\n");
    let bytes = line.len();
    let reason = if bytes > MAX_LINE {
        Some("receipt_too_large")
    } else if bytes > *remaining {
        Some("receipts_limit")
    } else {
        None
    };
    if let Some(reason) = reason {
        let a = &row["attempt"];
        // Slot and key come from the fixed plan. Keep only bounded billing and status fields.
        row["attempt"] =
            json!({"transport":reason,"date":a["date"],"http":a["http"],"cost":a["cost"]});
        line = format!("{row}\n");
        debug_assert!(line.len() <= FAILURE_SPACE);
    }
    on_receipt(&line)?;
    *remaining -= line.len();
    receipts.push(row);
    Ok(reason)
}

struct Plan {
    config: Provider,
    view: Value,
}

impl Plan {
    fn new(c: Provider, requests: Vec<Value>) -> Self {
        let calls = requests.len() as u64;
        let view = json!({"version":1,"kind":c.kind,"local":c.kind==Kind::Local,"model":c.model,
            "expected_model":c.expected_model.as_ref().unwrap_or(&c.model),
            "provider_name":c.provider_name,"destination":c.destination(),"key_env":c.key_name(),
            "calls":calls,"requests":requests,"reserve_micros":c.reserve_micros,
            "planned_reserve_micros":c.reserve_micros.and_then(|r|r.checked_mul(calls)),
            "stop_micros":c.stop_micros,"price_expires":c.price_expires});
        Self { config: c, view }
    }
    fn allowed(&self, time: u64) -> bool {
        let c = &self.config;
        c.kind == Kind::Local
            || matches!((c.reserve_micros,c.stop_micros,c.price_expires),
            (Some(r),Some(s),Some(t)) if r>0 && r<=s && s<=1_000_000_000_000 && t>time)
    }
    fn token(&self, time: u64) -> String {
        let hash = digest(
            &SHA256,
            json!(["inference", time, self.config, self.view])
                .to_string()
                .as_bytes(),
        );
        let hex: String = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        format!("{time}-{hex}")
    }
    fn preview(&self, time: u64) -> Value {
        let mut v = self.view.clone();
        v["approval"] = json!(self.allowed(time).then(|| self.token(time)));
        v["expires"] = json!(time.saturating_add(600));
        v
    }
    fn check(&self, token: &str, time: u64) -> Result<u64, String> {
        if let Some(start) = token
            .split_once('-')
            .and_then(|(s, _)| s.parse::<u64>().ok())
            && matches!(time.checked_sub(start), Some(0..600))
            && self.allowed(time)
            && self.token(start) == token
        {
            Ok(start)
        } else {
            Err("invalid or expired approval, check the price and preview again".into())
        }
    }
}

/// Dispatch only rendered prompts and schemas from an immutable experiment plan.
pub struct Run(Plan);

impl Run {
    pub fn new(experiment: &Experiment, provider: &Value) -> Result<Self, String> {
        let c = Provider::read(provider)?;
        let plan = experiment.plan();
        let mut requests = vec![];
        for task in plan["tasks"].as_array().ok_or("missing experiment tasks")? {
            let request = c.body(
                task["prompt"].as_str().ok_or("missing prompt")?,
                &task["schema"],
            );
            requests.push(json!({"slot":task["slot"],"key":task["key"],"request":request}));
        }
        if requests.is_empty() {
            return Err("no experiment tasks".into());
        }
        Ok(Self(Plan::new(c, requests)))
    }

    pub fn preview(&self, time: u64) -> Value {
        self.0.preview(time)
    }
    pub fn approved(&self, token: &str, time: u64) -> bool {
        self.0.check(token, time).is_ok()
    }

    pub async fn execute(&self, approval: &str) -> Result<Value, String> {
        self.execute_with_receipts(approval, || Ok(|_: &str| Ok(())))
            .await
    }

    /// Open a sink after approval and credential checks, before sending any requests.
    /// Each callback receives one complete JSONL line. An error stops dispatch immediately.
    pub async fn execute_with_receipts<S>(
        &self,
        approval: &str,
        open: impl FnOnce() -> Result<S, String>,
    ) -> Result<Value, String>
    where
        S: FnMut(&str) -> Result<(), String>,
    {
        let start = self.0.check(approval, now())?;
        let key = self.0.config.key()?;
        if key
            .as_deref()
            .is_some_and(|k| contains_secret(&self.0.view, k))
        {
            return Err("credential present in experiment input".into());
        }
        self.dispatch(start, key.as_deref(), open()?, send).await
    }

    fn capture_attempt<'a>(
        &self,
        body: &Value,
        time: u64,
        status: Option<u16>,
        response: Result<Value, &'static str>,
        keys: impl IntoIterator<Item = &'a str>,
    ) -> (Value, Option<&'static str>) {
        let c = &self.0.config;
        let mut stopped = None;
        let captured = response.and_then(|v| {
            if keys.into_iter().any(|s| contains_secret(&v, s)) {
                return Err("credential_echo");
            }
            capture::extract(c.kind, &v).map_err(|_| "invalid_envelope")
        });
        let mut attempt = match captured {
            Ok(a) => a,
            Err(state) => json!({"http":status,"transport":state}),
        };
        if attempt["transport"] != "ok" {
            stopped = Some("delivery_error");
        } else if attempt["reported_model"] != self.0.view["expected_model"]
            || c.kind == Kind::Openrouter && attempt["provider"] != self.0.view["provider_name"]
        {
            attempt["transport"] = json!("route_mismatch");
            stopped = Some("route_mismatch");
        }
        attempt["request"] = body.clone();
        attempt["date"] = json!(time.to_string());
        attempt["model"] = json!(c.model);
        attempt["backend"] = json!(c.kind);
        attempt["requested"] = json!(c.provider);
        attempt["limit"] = json!(c.max_tokens);
        attempt["setting"] = json!(c.effort.as_deref().filter(|e| *e != "default"));
        attempt["destination"] = self.0.view["destination"].clone();
        (attempt, stopped)
    }

    async fn dispatch<F, Fut>(
        &self,
        start: u64,
        key: Option<&str>,
        mut on_receipt: impl FnMut(&str) -> Result<(), String>,
        send: F,
    ) -> Result<Value, String>
    where
        F: Fn(RequestBuilder) -> Fut,
        Fut: Future<Output = (Option<u16>, Result<Value, &'static str>)>,
    {
        let client = client()?;
        let c = &self.0.config;
        let local = c.kind == Kind::Local;
        let reserve = c.reserve_micros.unwrap_or(0);
        let mut receipts = vec![];
        let mut remaining = MAX_RECEIPTS;
        let (mut known, mut unpriced, mut debited) = (0u64, 0u64, 0u64);
        let mut stopped = None;
        for row in self.0.view["requests"].as_array().unwrap() {
            if remaining < FAILURE_SPACE {
                stopped = Some("receipts_limit");
                break;
            }
            let time = now();
            if !self.0.allowed(time) || !matches!(time.checked_sub(start), Some(0..600)) {
                stopped = Some("expired");
                break;
            }
            if reserve > c.stop_micros.unwrap_or(0).saturating_sub(debited) {
                stopped = Some("stop_threshold");
                break;
            }
            let body = &row["request"];
            let (status, response) = send(c.post(&client, body, key)).await;
            let (mut attempt, reason) = self.capture_attempt(body, time, status, response, key);
            stopped = reason;
            if local {
                attempt["cost"] = json!(0);
            } else if let Some(cost) = attempt["cost"].as_f64() {
                let charged = micros(cost)?;
                known += charged;
                debited += charged;
                if charged > reserve {
                    stopped = Some("over_reserve")
                }
            } else {
                // Native APIs often omit billing data. Hold the full per-call reserve.
                unpriced += 1;
                debited += reserve;
                if c.kind == Kind::Openrouter && stopped.is_none() {
                    stopped = Some("unpriced")
                }
            }
            let receipt = json!({"slot":row["slot"],"key":row["key"],"attempt":attempt});
            stopped = retain(&mut receipts, &mut remaining, receipt, &mut on_receipt)?.or(stopped);
            if stopped.is_some() {
                break;
            }
        }
        Ok(
            json!({"sent":receipts.len(),"receipts":receipts,"stopped":stopped,
            "cost_micros":known,"unpriced":unpriced,"debited_micros":debited}),
        )
    }
}

/// Two local requests test listing and one non-alphabetical structured reply.
pub struct Detection(Plan);
impl Detection {
    pub fn new(provider: &Value) -> Result<Self, String> {
        let c = Provider::read(provider)?;
        if c.kind != Kind::Local {
            return Err("detection accepts local profiles only".into());
        }
        let models = format!(
            "{}/models",
            c.base_url.as_ref().unwrap().trim_end_matches('/')
        );
        let schema = json!({"type":"object","properties":{"z":{"type":"integer"},"a":{"type":"boolean"}},"required":["z","a"],"additionalProperties":false});
        let request = c.body(
            "Reply with one JSON object. Set z to 7 and a to true.",
            &schema,
        );
        let requests = vec![
            json!({"slot":0,"method":"GET","destination":models}),
            json!({"slot":1,"method":"POST","request":request}),
        ];
        Ok(Self(Plan::new(c, requests)))
    }
    pub fn preview(&self, time: u64) -> Value {
        self.0.preview(time)
    }
    pub fn approved(&self, token: &str, time: u64) -> bool {
        self.0.check(token, time).is_ok()
    }

    pub async fn execute(&self, approval: &str) -> Result<Value, String> {
        self.0.check(approval, now())?;
        let client = client()?;
        let requests = &self.0.view["requests"];
        let c = &self.0.config;
        let (status, listing) =
            send(client.get(requests[0]["destination"].as_str().unwrap())).await;
        let listed = listing.ok().and_then(|v| {
            v["data"]
                .as_array()
                .map(|items| items.iter().any(|row| row["id"] == c.model))
        });
        let mut report = json!({"local":true,"calls":2,"sent":1,"model_list_http":status,"listed":listed,
            "schema_http":null,"stop":false,"model_match":null,"strict_json":false,
            "order_preserved":null,"usage":false,"stopped":null});
        if !matches!(status, Some(200 | 404 | 405)) {
            report["stopped"] = json!("listing_error");
        } else if !self.approved(approval, now()) {
            report["stopped"] = json!("expired");
        } else {
            let (http, result) = send(c.post(&client, &requests[1]["request"], None)).await;
            report["sent"] = json!(2);
            report["schema_http"] = json!(http);
            match result.and_then(|v| capture::extract(Kind::Local, &v)) {
                Ok(a) => {
                    report["stop"] = json!(a["transport"] == "ok" && a["finish"] == "stop");
                    report["model_match"] = json!(
                        a["reported_model"]
                            .as_str()
                            .map(|m| m == self.0.view["expected_model"])
                    );
                    report["usage"] =
                        json!(a["input_tokens"].is_u64() && a["output_tokens"].is_u64());
                    if report["stop"] == true
                        && let Some(got) = a["raw"].as_str().and_then(|s| parse(s).ok())
                        && got == json!({"z":7,"a":true})
                    {
                        report["strict_json"] = json!(true);
                        report["order_preserved"] =
                            json!(got.as_object().unwrap().keys().next().unwrap() == "z");
                    }
                }
                Err(_) => report["stopped"] = json!("schema_error"),
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests;
