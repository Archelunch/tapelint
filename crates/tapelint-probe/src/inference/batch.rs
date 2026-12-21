//! One approval covers a frozen schedule and the exact journal prefix reviewed.
//! A start is a durable reservation. Never retry a started slot, even if a process
//! was killed between recording the reservation and posting its request.
use super::{
    Kind, MAX_LINE, MAX_RECEIPTS, Run, SHA256, client, contains_secret, digest, micros, now, send,
};
use reqwest::RequestBuilder;
use serde_json::{Value, json};
use tapelint_eval::experiment::Experiment;
use tokio::task::JoinSet;

const MAX_SPEND: u64 = 1_000_000_000_000;
const EVENT_SPACE: usize = 4096;

fn hash(value: &Value) -> String {
    let bytes = digest(&SHA256, value.to_string().as_bytes());
    bytes.as_ref().iter().map(|b| format!("{b:02x}")).collect()
}

struct Profile {
    name: String,
    run: Run,
}
impl Profile {
    fn plan(&self) -> &[Value] {
        self.run.0.view["requests"].as_array().unwrap()
    }
    fn reserve(&self) -> u64 {
        self.run.0.config.reserve_micros.unwrap_or(0)
    }
    fn limit(&self) -> u64 {
        self.run.0.config.stop_micros.unwrap_or(0)
    }
}

#[derive(Default, Clone)]
struct Account {
    receipts: Vec<Value>,
    known: u64,
    unpriced: u64,
    debited: u64,
    interrupted: usize,
    stopped: Option<&'static str>,
}
impl Account {
    fn start(&mut self, p: &Profile, slot: usize, time: u64) {
        let task = &p.plan()[slot];
        let (mut a, _) =
            p.run
                .capture_attempt(&task["request"], time, None, Err("interrupted"), []);
        self.debited += p.reserve();
        self.interrupted += 1;
        if p.run.0.config.kind == Kind::Local {
            a["cost"] = json!(0);
        } else {
            self.unpriced += 1;
        }
        self.receipts
            .push(json!({"slot":slot,"key":task["key"],"attempt":a}));
    }
    fn finish(&mut self, p: &Profile, slot: usize, a: Value) -> Result<(), String> {
        let prior = &mut self.receipts[slot]["attempt"];
        if prior["transport"] != "interrupted"
            || a["transport"] == "interrupted"
            || !a["transport"].is_string()
            || [
                "date",
                "destination",
                "model",
                "backend",
                "requested",
                "limit",
                "setting",
            ]
            .iter()
            .any(|k| prior[*k] != a[*k])
        {
            return Err("invalid or repeated checkpoint completion".into());
        }
        let config = &p.run.0.config;
        if a["transport"] == "ok"
            && (a["reported_model"] != p.run.0.view["expected_model"]
                || config.kind == Kind::Openrouter
                    && a["provider"] != p.run.0.view["provider_name"])
        {
            return Err("unverified route in checkpoint".into());
        }
        if let Some(cost) = a["cost"].as_f64() {
            let charged = micros(cost)?;
            if config.kind == Kind::Local && charged != 0 {
                return Err("invalid local cost".into());
            }
            self.known += charged;
            self.debited = self.debited - p.reserve() + charged;
            if config.kind != Kind::Local {
                self.unpriced -= 1;
            }
            if charged > p.reserve() {
                self.stopped = Some("over_reserve")
            }
        } else if !a["cost"].is_null() || config.kind == Kind::Local {
            return Err("invalid checkpoint cost".into());
        } else if config.kind == Kind::Openrouter {
            self.stopped = Some("unpriced")
        }
        // Dispatch and replay must make the same decision from the durable
        // receipt, including when the failure was the profile's final slot.
        // Never clear a previous stop when another in-flight call finishes.
        self.stopped = self.stopped.or(match a["transport"].as_str() {
            Some("ok") => None,
            Some("route_mismatch") => Some("route_mismatch"),
            Some("receipt_too_large") => Some("receipt_too_large"),
            Some("receipts_limit") => Some("receipts_limit"),
            _ => Some("delivery_error"),
        });
        self.interrupted -= 1;
        *prior = a;
        Ok(())
    }
}

#[derive(Clone)]
struct State {
    accounts: Vec<Account>,
    journal: Vec<Value>,
    bytes: usize,
    stopped: Option<&'static str>,
}
impl State {
    fn debited(&self) -> u64 {
        self.accounts.iter().map(|a| a.debited).sum()
    }
    fn seal(&self, event: &Value) -> String {
        let last = self.journal.last().map(|e| &e["seal"]);
        hash(&json!([last, event]))
    }
    fn store(
        &mut self,
        event: Value,
        sink: &mut impl FnMut(&str) -> Result<(), String>,
    ) -> Result<(), String> {
        let line = format!("{event}\n");
        if line.len() > MAX_LINE || self.bytes + line.len() > MAX_RECEIPTS {
            return Err("checkpoint too large".into());
        }
        sink(&line)?;
        self.bytes += line.len();
        self.journal.push(event);
        Ok(())
    }
}

/// One experiment against named provider profiles. The first profile is the baseline.
pub struct Batch {
    id: String,
    profiles: Vec<Profile>,
    concurrency: usize,
    stop: Option<u64>,
    prior: State,
}

impl Batch {
    /// `checkpoint` is an array of ordered events, or [] for a new batch.
    pub fn new(
        experiment: &Experiment,
        profiles: &Value,
        concurrency: usize,
        checkpoint: &Value,
    ) -> Result<Self, String> {
        let profiles = profiles
            .as_object()
            .filter(|m| (1..=16).contains(&m.len()))
            .ok_or("expected an object with 1–16 named provider profiles")?;
        if !(1..=32).contains(&concurrency) {
            return Err("concurrency must be 1–32".into());
        }
        let events = checkpoint
            .as_array()
            .ok_or("expected an array of checkpoint events")?;
        let mut identity = vec![];
        let mut plans = vec![];
        let mut bytes = 0;
        let mut calls = 0;
        for (name, config) in profiles {
            if name.is_empty()
                || name.len() > 64
                || !name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                || matches!(name.as_str(), "__proto__" | "constructor" | "prototype")
            {
                return Err("invalid profile name, use 1–64 letters, digits, underscores, periods or hyphens".into());
            }
            let run = Run::new(experiment, config).map_err(|e| format!("{name}: {e}"))?;
            bytes += run.0.view.to_string().len();
            calls += run.0.view["requests"].as_array().unwrap().len();
            if bytes > MAX_RECEIPTS || calls > 50_000 {
                return Err(
                    "split the batch into at most 50,000 calls and 64 MiB of requests".into(),
                );
            }
            identity.push(json!([name, run.0.config, hash(&run.0.view)]));
            plans.push(Profile {
                name: name.clone(),
                run,
            });
        }
        let mut batch = Self {
            id: hash(&json!(["batch-v1", identity])),
            profiles: plans,
            concurrency,
            stop: events.first().and_then(|e| e["stop_micros"].as_u64()),
            prior: State {
                accounts: vec![Account::default(); profiles.len()],
                journal: vec![],
                bytes: 0,
                stopped: None,
            },
        };
        if events.len() > calls * 2 || batch.stop.is_some_and(|s| !(1..=MAX_SPEND).contains(&s)) {
            return Err("invalid checkpoint length or threshold".into());
        }
        for event in events {
            batch.restore(event)?;
        }
        for a in &batch.prior.accounts {
            if !a.receipts.is_empty() {
                experiment.records(&json!(a.receipts))?;
            }
        }
        Ok(batch)
    }

    /// An optional aggregate dispatch threshold, in millionths of a US dollar.
    /// On resume an omitted threshold retains the saved threshold.
    pub fn with_stop_micros(mut self, stop: Option<u64>) -> Result<Self, String> {
        if let Some(v) = stop {
            if !(1..=MAX_SPEND).contains(&v)
                || (!self.prior.journal.is_empty() && stop != self.stop)
            {
                return Err("invalid or changed batch spending threshold".into());
            }
            self.stop = stop;
        }
        Ok(self)
    }

    fn event(&self, profile: usize, slot: usize, time: u64, attempt: Option<&Value>) -> Value {
        let p = &self.profiles[profile];
        let mut v = json!({"version":1,"batch":self.id,"profile":p.name,"destination":p.run.0.view["destination"],
            "slot":slot,"key":p.plan()[slot]["key"],"time":time,"stop_micros":self.stop,
            "event":if attempt.is_some() {"finish"} else {"start"}});
        if attempt.is_none() {
            v["concurrency"] = json!(self.concurrency);
        }
        if let Some(a) = attempt {
            // The exact request is recoverable from the immutable plan. Avoid
            // duplicating prompts or relying on an SDK preserving schema order.
            v["attempt"] = a.clone();
            v["attempt"]
                .as_object_mut()
                .unwrap()
                .shift_remove("request");
            // JS reserializes integral charges such as 0.0 as integers.
            if let Some(cost) = a["cost"].as_f64()
                && cost.fract() == 0.0
                && (0.0..=1_000_000.0).contains(&cost)
            {
                v["attempt"]["cost"] = json!(cost as u64);
            }
        }
        v
    }

    fn restore(&mut self, e: &Value) -> Result<(), String> {
        let i = self
            .profiles
            .iter()
            .position(|p| e["profile"] == p.name)
            .ok_or("unknown checkpoint profile")?;
        let p = &self.profiles[i];
        let slot = e["slot"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&s| s < p.plan().len())
            .ok_or("invalid checkpoint slot")?;
        let time = e["time"].as_u64().ok_or("invalid checkpoint time")?;
        let attempt = e.get("attempt");
        if attempt.is_some_and(|a| !a.is_object()) {
            return Err("invalid checkpoint attempt".into());
        }
        let mut expected = self.event(i, slot, time, attempt);
        if attempt.is_none() {
            // An operator may lower concurrency when resuming. Preserve and
            // verify the original limit for every previously started slot.
            let concurrency = e["concurrency"]
                .as_u64()
                .filter(|n| (1..=32).contains(n))
                .ok_or("invalid checkpoint concurrency")?;
            expected["concurrency"] = json!(concurrency);
        }
        expected["seal"] = json!(self.prior.seal(&expected));
        if *e != expected {
            return Err(
                "checkpoint changed or does not match the ordered experiment and provider profiles"
                    .into(),
            );
        }
        let total = self.prior.debited();
        let a = &mut self.prior.accounts[i];
        if let Some(value) = attempt {
            if slot >= a.receipts.len()
                || value["date"].as_str().and_then(|t| t.parse::<u64>().ok()) != Some(time)
            {
                return Err("checkpoint completion without matching start".into());
            }
            let mut value = value.clone();
            value["request"] = p.plan()[slot]["request"].clone();
            a.finish(p, slot, value)?;
        } else {
            if slot != a.receipts.len()
                || !p.run.0.allowed(time)
                || p.reserve() > p.limit().saturating_sub(a.debited)
                || p.reserve() > self.stop.unwrap_or(u64::MAX).saturating_sub(total)
                || a.stopped.is_some()
            {
                return Err("invalid checkpoint reservation, duplicate or out of sequence".into());
            }
            a.start(p, slot, time);
        }
        self.prior.store(expected, &mut |_| Ok(()))
    }

    fn token(&self, time: u64) -> String {
        let last = self.prior.journal.last().map(|e| &e["seal"]);
        format!(
            "{time}-{}",
            hash(&json!([
                "dispatch-v1",
                self.id,
                last,
                self.stop,
                self.concurrency,
                time
            ]))
        )
    }
    fn can_approve(&self, time: u64) -> bool {
        let remaining = self
            .stop
            .unwrap_or(u64::MAX)
            .saturating_sub(self.prior.debited());
        let mut any = false;
        for (p, a) in self.profiles.iter().zip(&self.prior.accounts) {
            if a.receipts.len() == p.plan().len() || a.stopped.is_some() {
                continue;
            }
            if !p.run.0.allowed(time) {
                return false;
            }
            any |= p.reserve() <= remaining && p.reserve() <= p.limit().saturating_sub(a.debited);
        }
        any && self.prior.bytes + 2 * EVENT_SPACE <= MAX_RECEIPTS
    }
    pub fn approved(&self, token: &str, time: u64) -> bool {
        token
            .split_once('-')
            .and_then(|(t, _)| t.parse::<u64>().ok())
            .is_some_and(|t| {
                matches!(time.checked_sub(t), Some(0..600))
                    && token == self.token(t)
                    && self.can_approve(time)
            })
    }
    /// Review the remaining wire requests. No credentials are read here.
    pub fn preview(&self, time: u64) -> Value {
        let mut profiles = json!({});
        let mut calls = 0;
        let mut planned = 0u64;
        for (p, a) in self.profiles.iter().zip(&self.prior.accounts) {
            let mut view = p.run.0.view.clone();
            let remaining = if a.stopped.is_some() {
                &[][..]
            } else {
                &p.plan()[a.receipts.len()..]
            };
            view["requests"] = json!(remaining);
            view["calls"] = json!(remaining.len());
            view["sent"] = json!(a.receipts.len());
            view["interrupted"] = json!(a.interrupted);
            view["stopped"] = json!(a.stopped);
            view["debited_micros"] = json!(a.debited);
            view["planned_reserve_micros"] = json!(p.reserve().checked_mul(remaining.len() as u64));
            planned =
                planned.saturating_add(view["planned_reserve_micros"].as_u64().unwrap_or(u64::MAX));
            calls += remaining.len();
            profiles[&p.name] = view;
        }
        json!({"version":1,"batch":self.id,"baseline":self.profiles[0].name,"concurrency":self.concurrency,
            "stop_micros":self.stop,"debited_micros":self.prior.debited(),"planned_reserve_micros":planned,
            "calls":calls,"profiles":profiles,"approval":self.can_approve(time).then(||self.token(time)),
            "expires":time.saturating_add(600)})
    }

    fn result(&self, state: State) -> Value {
        let mut profiles = json!({});
        let mut sent = 0;
        let mut interrupted = 0;
        let mut cost = 0;
        let mut unpriced = 0;
        let mut stopped = state.stopped;
        let debited = state.debited();
        let mut limits = Vec::new();
        for event in &state.journal {
            if let Some(n) = event["concurrency"].as_u64()
                && limits.last() != Some(&n)
            {
                limits.push(n);
            }
        }
        let last_limit = limits.last().copied().unwrap_or(self.concurrency as u64);
        for (p, a) in self.profiles.iter().zip(state.accounts) {
            let mut v = p.run.0.view.clone();
            v.as_object_mut().unwrap().shift_remove("requests");
            sent += a.receipts.len();
            interrupted += a.interrupted;
            cost += a.known;
            unpriced += a.unpriced;
            let c = json!(p.run.0.config);
            v["settings"] = json!({"temperature":c["temperature"],"max_tokens":c["max_tokens"],"effort":c["effort"],"params":c["params"],"provider":c["provider"]});
            v["sent"] = json!(a.receipts.len());
            v["stopped"] = json!(a.stopped);
            v["interrupted"] = json!(a.interrupted);
            v["cost_micros"] = json!(a.known);
            v["unpriced"] = json!(a.unpriced);
            v["debited_micros"] = json!(a.debited);
            v["receipts"] = Value::Array(a.receipts);
            profiles[&p.name] = v;
            stopped = stopped.or(a.stopped);
        }
        json!({"version":1,"batch":self.id,"baseline":self.profiles[0].name,"concurrency":last_limit,
            "concurrency_history":limits, "stop_micros":self.stop,"debited_micros":debited,"cost_micros":cost,"unpriced":unpriced,
            "sent":sent,"interrupted":interrupted,"stopped":stopped,"profiles":profiles,"checkpoint":state.journal})
    }

    /// Extract a single profile's restored receipts. These include private requests and replies.
    pub fn profile_receipts(&self, name: &str) -> Result<Value, String> {
        let i = self
            .profiles
            .iter()
            .position(|p| p.name == name)
            .ok_or("unknown batch profile")?;
        Ok(Value::Array(self.prior.accounts[i].receipts.clone()))
    }

    /// Reconstruct every receipt from an existing checkpoint, without dispatch.
    pub fn snapshot(&self) -> Value {
        self.result(self.prior.clone())
    }

    pub async fn execute(&self, approval: &str) -> Result<Value, String> {
        self.execute_with_checkpoint(approval, || Ok(|_: &str| Ok(())))
            .await
    }

    /// The sink receives the prior prefix followed by new events. Persist each
    /// complete JSONL line before returning; opening a fresh file avoids append races.
    pub async fn execute_with_checkpoint<S>(
        &self,
        approval: &str,
        open: impl FnOnce() -> Result<S, String>,
    ) -> Result<Value, String>
    where
        S: FnMut(&str) -> Result<(), String>,
    {
        if !self.approved(approval, now()) {
            return Err("invalid or expired approval, preview the remaining batch again".into());
        }
        let start = approval.split_once('-').unwrap().0.parse().unwrap();
        let mut keys = vec![];
        for (p, a) in self.profiles.iter().zip(&self.prior.accounts) {
            let key = if a.receipts.len() == p.plan().len() || a.stopped.is_some() {
                None
            } else {
                p.run.0.config.key()?
            };
            if let Some(k) = key.as_deref()
                && (self
                    .profiles
                    .iter()
                    .any(|q| q.name.contains(k) || contains_secret(&q.run.0.view, k))
                    || self.prior.journal.iter().any(|e| contains_secret(e, k)))
            {
                return Err("credential present in batch input".into());
            }
            keys.push(key);
        }
        self.dispatch(start, &keys, open()?, send).await
    }

    // Rotate the leading profile on every task. In-flight reservations count
    // against both thresholds until completion releases any unused portion.
    fn next(&self, state: &State) -> Option<usize> {
        let remaining = self
            .stop
            .unwrap_or(u64::MAX)
            .saturating_sub(state.debited());
        let n = self.profiles.len();
        (0..n)
            .filter(|&i| {
                let (p, a) = (&self.profiles[i], &state.accounts[i]);
                a.stopped.is_none()
                    && a.receipts.len() < p.plan().len()
                    && p.reserve() <= remaining
                    && p.reserve() <= p.limit().saturating_sub(a.debited)
            })
            .min_by_key(|&i| {
                let slot = state.accounts[i].receipts.len();
                (slot, (i + n - slot % n) % n)
            })
    }

    async fn dispatch<F, Fut>(
        &self,
        start: u64,
        keys: &[Option<String>],
        mut sink: impl FnMut(&str) -> Result<(), String>,
        send: F,
    ) -> Result<Value, String>
    where
        F: Fn(RequestBuilder) -> Fut,
        Fut: Future<Output = (Option<u16>, Result<Value, &'static str>)> + Send + 'static,
    {
        let client = client()?;
        let mut state = self.prior.clone();
        for event in &state.journal {
            sink(&format!("{event}\n"))?;
        }
        let mut pending = JoinSet::new();
        loop {
            while state.stopped.is_none() && pending.len() < self.concurrency {
                let Some(i) = self.next(&state) else { break };
                if state.bytes + (pending.len() + 2) * EVENT_SPACE > MAX_RECEIPTS {
                    state.stopped = Some("receipts_limit");
                    break;
                }
                let p = &self.profiles[i];
                let slot = state.accounts[i].receipts.len();
                let time = now();
                let eligible =
                    |t: u64| p.run.0.allowed(t) && matches!(t.checked_sub(start), Some(0..600));
                if !eligible(time) {
                    state.stopped = Some("expired");
                    break;
                }
                let mut event = self.event(i, slot, time, None);
                event["seal"] = json!(state.seal(&event));
                state.store(event, &mut sink)?;
                state.accounts[i].start(p, slot, time);
                if !eligible(now()) {
                    state.stopped = Some("expired");
                    break;
                }
                let req =
                    p.run
                        .0
                        .config
                        .post(&client, &p.plan()[slot]["request"], keys[i].as_deref());
                let task = send(req);
                pending.spawn(async move { (i, slot, time, task.await) });
            }
            let Some(done) = pending.join_next().await else {
                break;
            };
            let (i, slot, time, (status, response)) =
                done.map_err(|_| "inference worker interrupted")?;
            let p = &self.profiles[i];
            let body = &p.plan()[slot]["request"];
            let (mut attempt, _) = p.run.capture_attempt(
                body,
                time,
                status,
                response,
                keys.iter().filter_map(Option::as_deref),
            );
            if p.run.0.config.kind == Kind::Local {
                attempt["cost"] = json!(0)
            }
            let mut event = self.event(i, slot, time, Some(&attempt));
            event["seal"] = json!(state.seal(&event));
            let bytes = event.to_string().len() + 1;
            if bytes > MAX_LINE || state.bytes + bytes + pending.len() * EVENT_SPACE > MAX_RECEIPTS
            {
                let error = if bytes > MAX_LINE {
                    "receipt_too_large"
                } else {
                    "receipts_limit"
                };
                let (mut failure, _) = p.run.capture_attempt(body, time, status, Err(error), []);
                failure["cost"] = attempt["cost"].clone();
                attempt = failure;
                event = self.event(i, slot, time, Some(&attempt));
                event["seal"] = json!(state.seal(&event));
                state.stopped = Some(error);
            }
            state.store(event, &mut sink)?;
            state.accounts[i].finish(p, slot, attempt)?;
        }
        if state.stopped.is_none() {
            for (p, a) in self.profiles.iter().zip(&mut state.accounts) {
                if a.receipts.len() < p.plan().len() && a.stopped.is_none() {
                    a.stopped = Some("stop_threshold")
                }
            }
        }
        Ok(self.result(state))
    }
}

/// Create a new private journal after validating approval and credentials.
/// Persist starts before dispatch, including when the process is interrupted.
pub async fn execute_saved(
    batch: &Batch,
    approval: &str,
    path: &std::path::Path,
) -> Result<Value, String> {
    use std::io::Write;
    batch
        .execute_with_checkpoint(approval, || {
            let mut options = std::fs::OpenOptions::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .create_new(true)
                .write(true)
                .open(path)
                .map_err(|_| "cannot create checkpoint, choose a fresh path")?;
            Ok(move |line: &str| {
                file.write_all(line.as_bytes())
                    .and_then(|_| file.sync_data())
                    .map_err(|_| "cannot persist checkpoint, dispatch stopped".to_owned())
            })
        })
        .await
}

/// Score each profile and compare the others to the first. Keep private requests,
/// raw receipts, credentials and checkpoint events out of the returned report.
pub fn report(experiment: &Experiment, result: &Value) -> Result<Value, String> {
    let profiles = result["profiles"]
        .as_object()
        .ok_or("missing batch profiles")?;
    let base = result["baseline"]
        .as_str()
        .ok_or("missing batch baseline")?;
    let before = &profiles.get(base).ok_or("unknown batch baseline")?["receipts"];
    let mut out = json!({"profiles":{},"comparisons":{}});
    for field in [
        "version",
        "batch",
        "baseline",
        "concurrency",
        "concurrency_history",
        "stop_micros",
        "debited_micros",
        "cost_micros",
        "unpriced",
        "sent",
        "interrupted",
        "stopped",
    ] {
        out[field] = result[field].clone();
    }
    let mut passed = result["stopped"].is_null();
    let mut regression_free = passed && result["interrupted"] == 0;
    for (name, p) in profiles {
        let mut v = json!({});
        for key in [
            "destination",
            "kind",
            "model",
            "expected_model",
            "provider_name",
            "calls",
            "sent",
            "stopped",
            "interrupted",
            "cost_micros",
            "unpriced",
            "debited_micros",
            "reserve_micros",
            "stop_micros",
            "price_expires",
            "settings",
        ] {
            v[key] = p[key].clone();
        }
        let score = experiment.score(&p["receipts"])?;
        passed &= score["passed"] == true;
        v["report"] = score;
        out["profiles"][name] = v;
        if name != base {
            let comparison = experiment.compare_runs(before, &p["receipts"])?;
            regression_free &= comparison["passed"] == true;
            out["comparisons"][name] = comparison;
        }
    }
    out["passed"] = json!(passed);
    out["regression_free"] = json!(if profiles.len() == 1 {
        passed
    } else {
        regression_free
    });
    Ok(out)
}

#[cfg(test)]
#[path = "batch_tests.rs"]
mod tests;
