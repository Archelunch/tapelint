use serde_json::{Value, json};
use tapelint_eval::audit::{Audit, demo};
fn audit() -> Audit {
    Audit::new("example/model", "mock/fast", "Mock", "default").unwrap()
}
#[test]
fn demo_exposes_consistent_but_wrong_answer() {
    let report = demo();
    assert_eq!(report["signature"], "preserved");
    assert_eq!(report["valid"], 8);
    assert_eq!(report["order_only"]["exact"], false);
    assert_eq!(report["order_only"]["full"], true);
    assert_eq!(report["copied_wrong"], 1);
    assert_eq!(report["correct"], 7);
    let r = report["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["correct"] == false)
        .unwrap();
    assert_eq!(r["consistent"], true);
    assert_eq!(r["inputs"], false);
    assert_eq!(r["copy"], true);
    assert_eq!(report["synthetic"], true);
}

fn rows(kind: &str) -> Vec<Value> {
    audit().plan()["tasks"].as_array().unwrap().iter().map(|t|{
 let mut keys=t["schema"]["properties"].as_object().unwrap().keys().map(String::as_str).collect::<Vec<_>>();
 match kind{
 "alphabetical"=>keys.sort(),
 "required_order"=>keys=t["schema"]["required"].as_array().unwrap().iter().map(|k|k.as_str().unwrap()).collect(),
 "mixed" if t["id"]=="third"=>keys.reverse(),
 _=>()
 }
 let mut got=json!({});
 for k in keys{got[k]=t["expected"][k].clone();}
 json!({"version":1,"case":{"id":t["id"],"schema":t["schema"],"expected":t["expected"]},"attempt":{"raw":got.to_string(),"http":200,"finish":"stop","provider":"Mock","reported_model":"example/model","requested":"mock/fast","request":t["request"]}})
 }).collect()
}
fn score(rows: &[Value]) -> Result<Value, String> {
    audit().score(
        &rows
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n"),
    )
}
#[test]
fn classify_only_complete_matched_controls() {
    for kind in ["alphabetical", "preserved", "required_order", "mixed"] {
        let r = score(&rows(kind)).unwrap();
        assert_eq!(r["signature"], kind);
        assert_eq!(r["full"], 8);
    }
    let mut rs = rows("preserved");
    assert_eq!(score(&rs[1..]).unwrap()["signature"], "incomplete");
    rs[0]["attempt"]["provider"] = json!("Another");
    let r = score(&rs).unwrap();
    assert_eq!(r["verified"], 7);
    assert_eq!(r["signature"], "incomplete");
    rs[0]["attempt"]["request"]["response_format"]["json_schema"]["schema"]["properties"]
        .as_object_mut()
        .unwrap()
        .sort_keys();
    assert!(score(&rs).is_err());
    assert!(score(&[rs[2].clone(), rs[2].clone()]).is_err());
}
#[test]
fn evidence_is_mutually_exclusive() {
    for (state, text, symptom, possible) in [
        ("null", None, "missing_reply", true),
        ("absent", None, "missing_reply", true),
        ("unknown", None, "missing_reply", true),
        ("empty", Some(""), "likely_exhaustion", false),
        ("partial", Some("{"), "length", false),
    ] {
        let mut rs = rows("preserved");
        let a = &mut rs[0]["attempt"];
        a["finish"] = json!("length");
        a["raw"] = json!(text);
        if matches!(state, "null" | "absent") {
            a["content_state"] = json!(state)
        }
        a["output_tokens"] = json!(768);
        a["reasoning_tokens"] = json!(765);
        let r = score(&rs).unwrap();
        assert_eq!(r["items"][0]["diagnosis"]["content_state"], state);
        assert_eq!(r["items"][0]["diagnosis"]["symptom"], symptom);
        assert_eq!(r["items"][0]["diagnosis"]["possible_exhaustion"], possible);
        assert_eq!(r["signature"], "incomplete");
        rs[0]["attempt"]["reasoning_tokens"] = json!(769);
        assert_eq!(score(&rs).unwrap()["possible_exhaustion"], 0);
        rs[0]["attempt"]["transport"] = json!("refused");
        assert_eq!(
            score(&rs).unwrap()["items"][0]["diagnosis"]["content_state"],
            "refused"
        );
    }
}

#[test]
fn keep_foreign_symptoms_out_of_route_totals() {
    let mut rs = rows("preserved");
    for text in [json!(""), Value::Null] {
        let a = &mut rs[0]["attempt"];
        a["reported_model"] = json!("other");
        a["raw"] = text;
        a["finish"] = json!("length");
        a["output_tokens"] = json!(768);
        a["reasoning_tokens"] = json!(768);
        let r = score(&rs).unwrap();
        assert_eq!(r["exhausted"], 0);
        assert_eq!(r["possible_exhaustion"], 0);
    }
    let mut rs = rows("preserved");
    rs[0]["attempt"]["index"] = json!(1);
    assert!(score(&rs).is_err());
    rs[0]["attempt"]["index"] = json!(0);
    rs[0]["attempt"]["transport"] = json!("skipped");
    assert!(score(&rs).is_err());
}
