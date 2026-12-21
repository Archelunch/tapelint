use serde_json::{Value, json};
use tapelint_eval::study::{ComparisonOptions, Study};

fn sample() -> Value {
    json!({"version":1,"case":{"id":"tx","schema":{"type":"object","properties":{"total":{"type":"integer"},"delta":{"type":"integer"}},"required":["total","delta"]},"targets":["/total"]},"attempt":{"raw":"{\"total\":5,\"delta\":0}"}})
}
fn compare(a: &Value, b: &Value, opts: Value) -> Result<Value, &'static str> {
    let read = |r: &Value| Study::read(r.to_string().as_bytes()).unwrap();
    read(a).compare_with(
        &read(b),
        &serde_json::from_value::<ComparisonOptions>(opts).unwrap(),
    )
}
#[test]
fn labels_are_optional_and_format_is_independent() {
    let a = sample();
    let result = compare(&a, &a, json!({})).unwrap();
    assert_eq!(result["passed"], true);
    for (key, value, check) in [
        ("http", json!(429), "delivery"),
        ("raw", json!("{"), "parse"),
        ("raw", json!("{}"), "schema"),
    ] {
        let mut b = a.clone();
        b["attempt"][key] = value;
        let r = compare(&a, &b, json!({"checks":[check]})).unwrap();
        assert_eq!(r[check]["loss"], 1);
        assert_eq!(r["passed"], false);
        assert_eq!(r["full"]["unknown"], 1);
        assert_eq!(r["target"]["after"], 0);
        assert_eq!(
            Study::read(b.to_string().as_bytes()).unwrap().replay()["cases"][0]["eventual_target"],
            "unknown"
        );
    }
}
#[test]
fn reference_equality_preserves_wire_order() {
    let mut a = sample();
    a["case"]["expected"] = json!({"total":5,"delta":0});
    let mut b = a.clone();
    b["case"]["expected"] = json!({"delta":0,"total":5.0});
    b["attempt"]["raw"] = json!(r#"{"delta":0,"total":5}"#);
    let r = compare(&a, &b, json!({})).unwrap();
    assert_eq!(r["passed"], true);
    assert_eq!(r["full"]["both_pass"], 1);
    assert_eq!(r["order"]["loss"], 1);
    assert_eq!(
        compare(&a, &b, json!({"checks":["order"]})).unwrap()["passed"],
        false
    );
    b["case"]["schema"]["properties"] =
        json!({"delta":{"type":"integer"},"total":{"type":"integer"}});
    assert!(compare(&a, &b, json!({})).is_err());
}
#[test]
fn only_one_known_condition_may_change() {
    let mut a = sample();
    a["attempt"]["request"] = json!({"temperature":0,"seed":2});
    let mut b = a.clone();
    let options = json!({"varying":"temperature"});
    b["attempt"]["request"]["temperature"] = json!(1);
    assert_eq!(compare(&a, &b, json!({})).unwrap()["excluded"], 1);
    assert_eq!(compare(&a, &b, options.clone()).unwrap()["matched"], 1);
    b["attempt"]["request"]["seed"] = json!(3);
    assert_eq!(compare(&a, &b, options).unwrap()["excluded"], 1);
    assert_eq!(
        compare(&a, &a, json!({"varying":"provider"})).unwrap()["excluded"],
        1
    );
    assert!(compare(&a, &a, json!({"varying":"nonsense"})).is_err());
    assert!(compare(&a, &a, json!({"checks":["target","target"]})).is_err());
    b = a.clone();
    b["attempt"]["backend"] = json!("example");
    assert_eq!(compare(&a, &b, json!({})).unwrap()["excluded"], 1);
    a["attempt"]["index"] = json!(1);
    let r = compare(&a, &a, json!({})).unwrap();
    assert_eq!(r["first_schema"]["unknown"], 1);
    assert_eq!(r["passed"], false);
}

#[test]
fn wire_settings_and_provider_contrasts_are_checked() {
    let mut a = sample();
    a["attempt"]["request"] =
        json!({"model":"one","max_tokens":128,"reasoning":{"effort":"low","max_tokens":32}});
    for (field, value) in [
        ("model", json!("two")),
        ("max_tokens", json!(64)),
        ("reasoning", json!({"effort":"high","max_tokens":32})),
    ] {
        let mut b = a.clone();
        b["attempt"]["request"][field] = value;
        assert_eq!(compare(&a, &b, json!({})).unwrap()["excluded"], 1);
    }
    a["attempt"]["provider"] = json!("P");
    assert_eq!(
        compare(&a, &a, json!({"varying":"provider"})).unwrap()["pairs"][0]["status"],
        "factor_unchanged"
    );
    a["attempt"]["limit"] = json!(16);
    assert!(Study::read(a.to_string().as_bytes()).is_err());
}
#[test]
fn distinguish_order_agreement_from_sorting_evidence() {
    let mut a = sample();
    a["case"]["schema"]["properties"] =
        json!({"delta":{"type":"integer"},"total":{"type":"integer"}});
    a["attempt"]["raw"] = json!(r#"{"delta":0,"total":5}"#);
    let r = compare(&a, &a, json!({"checks":["order"]})).unwrap();
    assert_eq!(r["pairs"][0]["order_patterns"][0]["ambiguous"], 1);
    assert_eq!(r["pairs"][0]["order"], "both_pass");
}

#[test]
fn changing_min_p_is_a_second_intervention() {
    let mut a = sample();
    a["attempt"]["request"] = json!({"model":"M","messages":[{"role":"user","content":"question"}],"min_p":0.1,"response_format":{"json_schema":{"schema":a["case"]["schema"]}}});
    a["attempt"]["reported_model"] = json!("M");
    a["attempt"]["provider"] = json!("A");
    let mut b = a.clone();
    b["attempt"]["provider"] = json!("B");
    let opts = json!({"varying":"provider"});
    assert_eq!(compare(&a, &b, opts.clone()).unwrap()["scope"], "provider");
    b["attempt"]["request"]["min_p"] = json!(0.9);
    assert_eq!(compare(&a, &b, opts.clone()).unwrap()["excluded"], 1);
    b["attempt"]["provider"] = json!("A");
    assert_eq!(
        compare(&a, &b, json!({"varying":"min_p"})).unwrap()["matched"],
        1
    );
    b = a.clone();
    b["attempt"]["provider"] = json!("B");
    b["attempt"]["request"]["messages"][0]["content"] = json!("different");
    assert_eq!(compare(&a, &b, opts).unwrap()["excluded"], 1);
    b = a.clone();
    a["case"]["expected"] = json!({"total":5,"delta":0});
    b["case"] = a["case"].clone();
    b["attempt"]["raw"] = json!(r#"{"total":3,"delta":0}"#);
    let diff = compare(&a, &b, json!({"checks":["target"]})).unwrap();
    assert_eq!(
        diff["pairs"][0]["losses"][0],
        json!({"id":"tx","replicate":0,"stage":"values","paths":["/total"],"phase":"last","failed_checks":["target"]})
    );
}

#[test]
fn provider_labels_alone_and_mixed_routes_remain_descriptive() {
    let mut a = sample();
    a["attempt"]["provider"] = json!("A");
    let mut b = a.clone();
    b["attempt"]["provider"] = json!("B");
    let opts = json!({"varying":"provider"});
    let r = compare(&a, &b, opts.clone()).unwrap();
    assert_eq!(r["matched"], 1);
    assert_eq!(r["scope"], "unverified");
    let group = |row: &Value, second: &str| {
        let mut next = row.clone();
        next["case"]["id"] = json!("ty");
        next["attempt"]["provider"] = json!(second);
        Study::read(format!("{row}\n{next}").as_bytes()).unwrap()
    };
    let r = group(&a, "A")
        .compare_with(&group(&b, "C"), &serde_json::from_value(opts).unwrap())
        .unwrap();
    assert_eq!(r["matched"], 2);
    assert_eq!(r["mixed_routes"], true);
    assert_eq!(r["scope"], "unverified");
    assert_eq!(r["passed"], false);
}

#[test]
fn provider_isolation_needs_a_real_prompt_and_matching_wire_schema() {
    let mut a = sample();
    a["attempt"]["reported_model"] = json!("M");
    a["attempt"]["provider"] = json!("A");
    let schema = a["case"]["schema"].clone();
    let opts = json!({"varying":"provider"});
    for body in [
        json!({"model":"M","messages":null}),
        json!({"model":"M","messages":[{"role":"user","content":"question"}]}),
        json!({"model":"M","messages":[{"role":"user","content":"  "}],"response_format":{"json_schema":{"schema":schema}}}),
        json!({"model":"M","messages":[{"role":"user","content":"question"}],"response_format":{"json_schema":{"schema":true}}}),
    ] {
        a["attempt"]["request"] = body;
        let mut b = a.clone();
        b["attempt"]["provider"] = json!("B");
        let result = compare(&a, &b, opts.clone()).unwrap();
        assert_eq!(result["scope"], "unverified");
        assert_eq!(result["pairs"][0]["scope"], "unverified");
    }
    a["attempt"]["request"] = json!({"model":"M","messages":[{"role":"user","content":"question"}],
        "response_format":{"json_schema":{"schema":schema}},
        "provider":{"only":["A"],"allow_fallbacks":false,"require_parameters":true}});
    let mut b = a.clone();
    b["attempt"]["provider"] = json!("B");
    b["attempt"]["request"]["provider"] =
        json!({"allow_fallbacks":false,"require_parameters":true,"only":["B"]});
    assert_eq!(compare(&a, &b, opts).unwrap()["scope"], "provider");
}
