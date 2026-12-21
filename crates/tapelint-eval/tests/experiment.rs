use serde_json::{Value, json};
use tapelint_eval::experiment::Experiment;

fn suite() -> Value {
    json!({"schema":{"type":"object","properties":{"z":{"type":"integer"},"a":{"type":"integer"},"total":{"type":"integer"}},"required":["z","a","total"],"additionalProperties":false},
 "prompt":"Add {input}", "dataset":[{"id":"bill","input":"2 and 4","expected":{"z":2,"a":4,"total":6}}],
 "variants":["original","alphabetical","answer_first"],"answer_fields":["total"],"repeats":2,
 "checks":["full",{"name":"arithmetic","op":"sum","path":"/total","args":["/z","/a"]}]})
}
#[test]
fn run_and_compare_custom_predictions() {
    let exp = Experiment::new(&suite()).unwrap();
    let r = exp
        .run(|t| {
            assert_eq!(t["prompt"], "Add 2 and 4");
            assert!(t.get("expected").is_none());
            assert_eq!(t["schema"]["required"], json!(["z", "a", "total"]));
            let raw = if t["variant"] == "original" {
                r#"{"z":1,"a":4,"total":5}"#
            } else {
                r#"{"a":4,"z":2,"total":6}"#
            };
            Ok(json!({"raw":raw}))
        })
        .unwrap();
    assert_eq!(r["planned"], 6);
    assert_eq!(r["rows"][0]["checks"]["arithmetic"], true);
    assert_eq!(r["rows"][0]["passed"], false);
    assert_eq!(r["comparisons"][0]["gain"], 2);
    assert_eq!(r["comparisons"][0]["cases"], 1);
    assert_eq!(r["comparisons"][0]["recommendation"], "inconclusive");
}

#[test]
fn custom_rules_paths_and_replacements() {
    let mut c = suite();
    c["variants"] = json!(["original",{"name":"user","order":["total","a","z"]},{"name":"wider","schema":{"type":"object"}}]);
    c["checks"] = json!([{"name":"allowed","op":"one_of","path":"/a","values":[4,5]},
 {"name":"bounded","op":"range","path":"/z","min":0,"max":3},{"name":"matches","op":"input","path":"/a","from":"/count"},
 {"name":"tax","op":"equals","path":"/a","value":4},{"name":"has","op":"present","path":"/total"},
 {"name":"copy","op":"copy","path":"/total","from":"/a"},{"name":"diff","op":"difference","path":"/z","args":["/total","/a"]}]);
    c["dataset"][0]["input"] = json!({"count":4});
    let exp = Experiment::new(&c).unwrap();
    let plan = exp.plan();
    assert!(
        plan["tasks"][1]["schema"]["properties"]
            .to_string()
            .starts_with("{\"total\"")
    );
    let receipts = exp
        .predict(|_| Ok(json!(r#"{"z":2,"a":4,"total":6}"#)))
        .unwrap();
    let report = exp
        .score_with(&receipts, |_, r| {
            Ok(json!({"extra":r.case.expected.is_some()}))
        })
        .unwrap();
    assert_eq!(
        report["rows"][0]["checks"],
        json!({"allowed":true,"bounded":true,"matches":true,"tax":true,"has":true,"copy":false,"diff":true,"extra":true})
    );
    assert_eq!(report["passed"], false);
    c["variants"] = json!([{"name":"bad","mode":"reverse","order":["z","a","total"]}]);
    assert!(Experiment::new(&c).is_err());
    c["variants"] = json!([{"name":"bad","order":["z","z","total"]}]);
    assert!(Experiment::new(&c).is_err());
}
#[test]
fn receipts_are_bound_and_missing_is_unknown() {
    let mut c = suite();
    let exp = Experiment::new(&c).unwrap();
    let r = exp
        .predict(|_| Ok(json!(r#"{"z":2,"a":4,"total":6}"#)))
        .unwrap();
    assert!(exp.score(&json!([r[0], r[0]])).is_err());
    let partial = exp.score(&json!([r[1]])).unwrap();
    assert_eq!(partial["rows"][0]["passed"], Value::Null);
    assert_eq!(partial["comparisons"][0]["unknown"], 2);
    assert!(exp.score_with(&r, |_, _| Ok(json!({"full":true}))).is_err());
    c["prompt"] = json!("different");
    assert!(Experiment::new(&c).unwrap().score(&r).is_err());
    c["prompt"] = json!("{input}".repeat(5000));
    c["dataset"][0]["input"] = json!("x".repeat(1000));
    assert!(Experiment::new(&c).is_err());
}
#[test]
fn nested_variant_and_suite_isolation() {
    for name in ["invoices", "inventory", "support"] {
        let cfg = tapelint_eval::experiment::suite(name).unwrap();
        let exp = Experiment::new(&cfg).unwrap();
        assert_eq!(exp.plan()["calls"], 12);
        let r = exp
            .run(|t| {
                let case = cfg["dataset"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|r| r["id"] == t["id"])
                    .unwrap();
                Ok(json!(case["expected"].to_string()))
            })
            .unwrap();
        assert_eq!(r["passed"], true);
    }
    let c = json!({"dataset":[{"id":"n","input":1}],"schema":{"properties":{"o":{"properties":{"x":true,"a":true}}}},"variants":[{"name":"inside","mode":"alphabetical","path":"/properties/o"}]});
    let p = Experiment::new(&c).unwrap().plan();
    assert_eq!(
        p["tasks"][0]["schema"]["properties"]["o"]["properties"].to_string(),
        r#"{"a":true,"x":true}"#
    );
}

#[test]
fn require_a_measured_contrast_for_recommendations() {
    let data: Vec<_> = (0..40)
        .map(|i| json!({"id":i.to_string(),"input":format!("bill {i}"),"expected":{"z":2,"a":4,"total":6}}))
        .collect();
    let mut c = suite();
    c["dataset"] = json!(data);
    c["repeats"] = json!(1);
    c["variants"] = json!(["original", "alphabetical"]);
    let exp = Experiment::new(&c).unwrap();
    let receipts=exp.predict(|task|{
    let raw=if task["variant"]=="original"{r#"{"z":0,"a":0,"total":0}"#}else{r#"{"a":4,"total":6,"z":2}"#};
    Ok(json!({"raw":raw,"provider":"P","reported_model":"same","request":{"model":"same","messages":[{"role":"user","content":task["prompt"]}],"response_format":{"json_schema":{"schema":task["schema"]}}}}))
 }).unwrap();
    let baseline = exp.score(&receipts).unwrap();
    assert_eq!(
        baseline["comparisons"][0]["recommendation"],
        "prefer_variant"
    );
    for (mode, reason) in [
        ("model", "conditions_changed"),
        ("schema", "request_schema_mismatch"),
        ("unknown", "unobserved_request_schema"),
    ] {
        let mut changed = receipts.clone();
        for row in changed.as_array_mut().unwrap() {
            let r = &mut row["attempt"]["request"];
            let first = r["response_format"]["json_schema"]["schema"]["properties"]
                .as_object()
                .unwrap()
                .keys()
                .next()
                .unwrap()
                .clone();
            match mode {
                "model" if first == "a" => r["model"] = json!("different"),
                "schema" => r["response_format"]["json_schema"]["schema"] = c["schema"].clone(),
                "unknown" => *r = Value::Null,
                _ => {}
            }
        }
        let report = exp.score(&changed).unwrap();
        let pair = &report["comparisons"][0];
        assert_eq!(pair["gain"], 40);
        assert_eq!(pair["recommendation"], "inconclusive");
        assert_eq!(pair["reason"], reason);
    }
    let partial = exp.compare_runs(&receipts, &json!([])).unwrap();
    assert_eq!(partial["comparisons"][1]["unknown"], 40);
    assert_eq!(partial["passed"], false);
}
#[test]
fn invalid_json_is_not_a_present_null() {
    let exp = Experiment::new(&json!({"dataset":[{"id":"one","input":1}],"schema":true,
  "checks":[{"name":"root","op":"present","path":""}]}))
    .unwrap();
    let r = exp.run(|_| Ok(json!("malformed"))).unwrap();
    assert_eq!(r["rows"][0]["checks"]["root"], Value::Null);
    assert_eq!(r["passed"], false);
}
