//! Fixed, offline controls for one named structured-output route.
use crate::{Evaluator, Record, parse, strict, study::Study};
use serde_json::{Value, json};

pub struct Audit {
    plan: Value,
}
const SIMPLE: [&str; 4] = ["left", "right", "combined", "extra"];
const COUNTERS: [&str; 4] = ["z_left", "m_right", "t_combined", "a_extra"];
const THIRD: [usize; 4] = [0, 1, 2, 3];
const REVERSE: [usize; 4] = [1, 0, 3, 2];

fn counters() -> (String, i32, i32) {
    let mut prompt = String::from(
        "Process two counters independently. Apply each signed update in sequence, skipping an update if its result would be outside 0..90 inclusive.",
    );
    let mut run = |name: &str, start: i32, changes: &[i32]| {
        prompt.push_str(&format!(" {name} starts at {start}, updates {changes:?}."));
        changes.iter().fold(start, |x, d| {
            if (0..=90).contains(&(x + d)) {
                x + d
            } else {
                x
            }
        })
    };
    let l = run(COUNTERS[0], 24, &[31, 49, -14, -55, 22, -27]);
    let r = run(COUNTERS[1], 76, &[30, -38, -52, 24, 50, -11]);
    prompt.push_str(" Return the final counters. Set t_combined to z_left minus m_right and copy t_combined into a_extra. Return only JSON.");
    (prompt, l, r)
}

impl Audit {
    /// Use the reserved pair local/local for a loopback server.
    pub fn new(
        model: &str,
        provider: &str,
        provider_name: &str,
        effort: &str,
    ) -> Result<Self, &'static str> {
        if [model, provider, provider_name].iter().any(|s| {
            s.is_empty() || s.len() > 192 || s.trim() != *s || s.chars().any(char::is_control)
        }) || [model, provider].iter().any(|s| {
            s.chars()
                .any(|c| !c.is_ascii_alphanumeric() && !"._-:/".contains(c))
        }) || !matches!(
            effort,
            "default" | "none" | "minimal" | "low" | "medium" | "high" | "xhigh" | "max"
        ) || (provider == "local" && provider_name != "local")
        {
            return Err("invalid model, provider, display name or effort");
        }
        let mut tasks = Vec::new();
        let mut add = |id: &str, order: [usize; 4], required: [usize; 4], hard: bool| {
            let (names, prompt, l, r, limit) = if hard {
                let (p, l, r) = counters();
                (COUNTERS, p, l, r, 1024)
            } else {
                (SIMPLE,"Return only JSON. Set left to 38 and right to 57. Set combined to left minus right. Copy combined into extra.".into(),38,57,768)
            };
            let mut properties = json!({});
            let mut expected = json!({});
            for i in order {
                properties[names[i]] = json!({"type":"integer"});
                expected[names[i]] = json!([l, r, l - r, l - r][i]);
            }
            let schema = json!({"type":"object","properties":properties,"required":required.map(|i| names[i]),"additionalProperties":false});
            let mut request = json!({"model":model});
            if provider != "local" {
                request["provider"] = json!({"only":[provider],"order":[provider],"allow_fallbacks":false,"require_parameters":true});
            }
            request["messages"] = json!([{"role":"user","content":prompt}]);
            request["response_format"] = json!({"type":"json_schema","json_schema":{"name":"record","strict":true,"schema":schema}});
            request["max_tokens"] = json!(limit);
            if effort != "default" {
                request["reasoning"] = json!({"effort":effort,"exclude":true});
            }
            tasks.push(json!({"id":id,"fields":names,"request":request,"schema":schema,"expected":expected}));
        };
        let last = [0, 1, 3, 2];
        add("third", THIRD, THIRD, false);
        add("last", last, THIRD, false);
        add("alphabetical", [2, 3, 0, 1], THIRD, false);
        add("required", THIRD, REVERSE, false);
        add("last-repeat", last, THIRD, false);
        add("third-repeat", THIRD, THIRD, false);
        add("counter-third", THIRD, REVERSE, true);
        add("counter-first", [2, 0, 1, 3], REVERSE, true);
        Ok(Self {
            plan: json!({"version":1,"pack":"dependencies@1","model":model,"provider":provider,"provider_name":provider_name,"effort":effort,"calls":tasks.len(),"tasks":tasks}),
        })
    }
    pub fn plan(&self) -> Value {
        self.plan.clone()
    }

    /// Score only controls matching this exact plan, including wire key order.
    pub fn score(&self, records: &str) -> Result<Value, String> {
        let tasks = self.plan["tasks"].as_array().unwrap();
        let mut items = tasks
            .iter()
            .map(|t| json!({"id":t["id"],"sent":false}))
            .collect::<Vec<_>>();
        let mut engine = Evaluator::default();
        Study::visit(records.as_bytes(), |row, _| {
            let i = tasks
                .iter()
                .position(|t| t["id"] == row.case.id)
                .ok_or("unknown task")?;
            if items[i]["sent"] == true {
                return Err("duplicate task");
            }
            items[i] = self.item(&tasks[i], row, &mut engine)?;
            items[i]["position"] = json!(items.iter().filter(|i| i["sent"] == true).count());
            Ok(())
        })?;
        let mut report = self.plan.clone();
        report.as_object_mut().unwrap().shift_remove("tasks");
        let count = |name: &str| items.iter().filter(|i| i[name] == true).count();
        for field in [
            "sent",
            "verified",
            "valid",
            "exact",
            "correct",
            "full",
            "copied_wrong",
            "exhausted",
            "possible_exhaustion",
            "unpriced",
        ] {
            report[field] = json!(count(field));
        }
        let signature = if count("valid") != tasks.len() {
            "incomplete"
        } else if count("exact") == tasks.len() {
            "preserved"
        } else if count("alphabetical") == tasks.len() {
            "alphabetical"
        } else if count("required_order") == tasks.len() {
            "required_order"
        } else {
            "mixed"
        };
        report["signature"] = json!(signature);
        report["planned"] = json!(tasks.len());
        report["cost_micros"] = json!(
            items
                .iter()
                .filter_map(|i| i["cost_micros"].as_u64())
                .try_fold(0u64, u64::checked_add)
                .ok_or("cost overflow")?
        );
        report["stopped"] = Value::Null;
        report["items"] = Value::Array(items);
        Ok(report)
    }
    fn item(&self, t: &Value, row: &Record, engine: &mut Evaluator) -> Result<Value, &'static str> {
        let a = &row.attempt;
        if a.index != 0 || a.transport.as_deref() == Some("skipped") {
            return Err("supply first attempts only and omit skipped tasks");
        }
        // Value equality ignores object order, including the controlled properties.
        let wire = |v: &Value| serde_json::to_vec(v).expect("JSON value");
        if a.request.as_ref().map(wire) != Some(wire(&t["request"]))
            || wire(&row.case.schema) != wire(&t["schema"])
            || row.case.expected.as_ref() != Some(&t["expected"])
            || a.requested.as_deref() != self.plan["provider"].as_str()
            || a.cap.is_some()
            || a.setting.as_deref() != t["request"]["reasoning"]["effort"].as_str()
        {
            return Err("case or request differs from audit plan");
        }
        let r = engine.score(row)?;
        let verified = a.http == Some(200)
            && a.reported_model.as_deref() == self.plan["model"].as_str()
            && (self.plan["provider"] == "local"
                || a.provider.as_deref() == self.plan["provider_name"].as_str());
        let valid = verified
            && a.finish.as_deref() == Some("stop")
            && r.delivery == "pass"
            && r.schema == "pass";
        let requested = t["schema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>();
        let required = &t["schema"]["required"];
        let cost = a.cost.map(micros).transpose()?;
        let mut item = json!({"id":t["id"],"sent":true,"verified":verified,"valid":valid,
            "requested":requested,"required":required,"reported_model":a.reported_model,"provider":a.provider,"date":a.date,
            "http":a.http,"finish":a.finish,"diagnosis":r.diagnosis,"limit":a.limit,"output_tokens":a.output_tokens,
            "reasoning_tokens":a.reasoning_tokens,"input_tokens":a.input_tokens,"cost_micros":cost,"unpriced":cost.is_none(),
            "exhausted":verified && r.diagnosis.symptom=="likely_exhaustion","possible_exhaustion":verified && r.diagnosis.possible_exhaustion});
        if valid {
            let got = parse(a.raw.as_deref().unwrap())?;
            let keys = got.as_object().unwrap().keys().collect::<Vec<_>>();
            let mut sorted = requested.clone();
            sorted.sort();
            let [l, right, c, e] = [0, 1, 2, 3].map(|i| t["fields"][i].as_str().unwrap());
            let same = |k: &str| strict::equivalent(&got[k], &t["expected"][k]);
            let diff = strict::integer(&got[l])
                .zip(strict::integer(&got[right]))
                .and_then(|(x, y)| x.checked_sub(y));
            let consistent = diff.is_some() && diff == strict::integer(&got[c]);
            let copy = strict::equivalent(&got[c], &got[e]);
            let correct = same(c);
            item.as_object_mut().unwrap().extend(json!({"observed":keys,"exact":keys==requested,"alphabetical":keys==sorted,
                "required_order":json!(keys)==*required,"inputs":same(l)&&same(right),"consistent":consistent,"copy":copy,
                "correct":correct,"full":correct&&same(l)&&same(right)&&same(e),"copied_wrong":!correct&&consistent&&copy,
                "diff":r.diff}).as_object().unwrap().clone());
        }
        Ok(item)
    }
}
pub fn micros(cost: f64) -> Result<u64, &'static str> {
    if !(0.0..=1_000_000.0).contains(&cost) {
        return Err("invalid cost");
    }
    Ok((cost * 1e6).ceil() as u64)
}

pub fn demo() -> Value {
    let audit = Audit::new("example/model", "mock", "Mock", "default").unwrap();
    let mut records = String::new();
    for t in audit.plan["tasks"].as_array().unwrap() {
        let mut reply = t["expected"].clone();
        if t["id"] == "counter-third" {
            reply = json!({"z_left":25,"m_right":10,"t_combined":15,"a_extra":15});
        }
        records += &format!(
            "{}\n",
            json!({"version":1,"case":{"id":t["id"],"expected":t["expected"],"schema":t["schema"]},
            "attempt":{"request":t["request"],"requested":"mock","reported_model":"example/model","provider":"Mock","http":200,"finish":"stop","cost":0,"raw":reply.to_string()}})
        );
    }
    let mut result = audit.score(&records).expect("fixed example");
    // Score a separate, correctly valued reply with explicitly changed order.
    let mut order_only = parse(records.lines().next().unwrap()).unwrap();
    let mut reply = order_only["case"]["expected"].clone();
    reply.as_object_mut().unwrap().sort_keys();
    order_only["attempt"]["raw"] = json!(reply.to_string());
    let example = audit.score(&order_only.to_string()).expect("order control");
    result["order_only"] = example["items"][0].clone();
    result["synthetic"] = json!(true);
    result["example"] = json!({"expected":[36,51,-15,-15],"reply":[25,10,15,15]});
    result
}
