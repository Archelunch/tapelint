use serde_json::{Value, json};
use tapelint_eval::experiment::Experiment;

fn design() -> Value {
    let dataset: Vec<_> = (0..40)
        .map(|i| json!({"id":format!("case-{i}"),"input":{"n":i},"expected":{"n":i,"m":2}}))
        .collect();
    json!({"schema":{"type":"object","properties":{"n":{"type":"integer"},"m":{"type":"integer"}},"required":["m","n"]},
      "dataset":dataset,"variants":["original","reverse"],"targets":["/n"],"checks":["target"]})
}

fn predict(exp: &Experiment, provider: &str, correct: bool) -> Value {
    exp.predict(|task|{
        let n=if correct {task["input"]["n"].clone()} else {json!(-1)};
        Ok(json!({"provider":provider,"reported_model":"M","request":{"model":"M","min_p":0.05,
          "messages":[{"role":"user","content":task["prompt"]}],"response_format":{"json_schema":{"schema":task["schema"]}}},
          "raw":json!({"n":n,"m":2}).to_string()}))
    }).unwrap()
}

#[test]
fn relaxing_a_schema_changes_acceptance_only() {
    let mut cfg = design();
    cfg["variants"] = json!(["original",{"name":"loose","schema":{"type":"object"}}]);
    cfg["checks"] = json!(["schema"]);
    let exp = Experiment::new(&cfg).unwrap();
    let mut records = predict(&exp, "A", true);
    for r in records.as_array_mut().unwrap() {
        r["attempt"]["raw"] = json!(r#"{"n":2}"#);
    }
    let result = exp.score(&records).unwrap();
    let pair = &result["comparisons"][0];
    assert_eq!(pair["gain"], 40);
    assert_eq!(pair["acceptance"]["gain"], 40);
    assert_eq!(pair["correctness"]["unknown"], 40);
    assert_eq!(pair["reason"], "no_independent_check");
    assert_eq!(pair["recommendation"], "inconclusive");
    cfg["checks"] = json!(["target"]);
    let labelled = Experiment::new(&cfg).unwrap().score(&records).unwrap();
    assert_eq!(labelled["comparisons"][0]["correctness"]["delta"], 0.0);
    assert_eq!(labelled["summary"][0]["correctness"]["passed"], 1);
    assert_eq!(labelled["summary"][0]["acceptance"]["passed"], 0);
    assert_eq!(labelled["comparisons"][0]["recommendation"], "inconclusive");
}

#[test]
fn lost_and_mismatched_receipts_and_sampling_confounds() {
    let exp = Experiment::new(&design()).unwrap();
    let good = predict(&exp, "A", true);
    let bad = predict(&exp, "B", false);
    let r = exp.compare_runs(&good, &bad).unwrap();
    let p = &r["comparisons"][0];
    assert_eq!(p["scope"], "provider");
    assert_eq!(p["recommendation"], "prefer_baseline");
    assert_eq!(
        p["losses"][0],
        json!({"id":"case-0","replicate":0,"stage":"values","failed_checks":["target"],"paths":["/n"]})
    );
    assert_eq!(p["correctness"]["losses"], p["losses"]);
    let mut candidate = bad.clone();
    for row in candidate.as_array_mut().unwrap() {
        row["attempt"]["request"]["min_p"] = json!(0.9);
    }
    let r = exp.compare_runs(&good, &candidate).unwrap();
    assert_eq!(r["comparisons"][0]["scope"], "whole_run");
    assert_eq!(r["comparisons"][0]["evidence"]["provider_only"], 0);
    for mode in [
        "missing",
        "unobserved",
        "prompt",
        "schema",
        "mixed",
        "same",
        "route",
    ] {
        let mut x = bad.clone();
        match mode {
            "missing" => x = json!([]),
            "unobserved" => x[0]["attempt"]["request"] = Value::Null,
            "prompt" => {
                x[0]["attempt"]["request"]["messages"][0]["content"] =
                    json!("not the assigned task")
            }
            "schema" => {
                x[0]["attempt"]["request"]["response_format"]["json_schema"]["schema"] = json!(true)
            }
            "mixed" => x[0]["attempt"]["provider"] = json!("C"),
            "same" => x = predict(&exp, "A", false),
            "route" => x[0]["attempt"]["reported_model"] = Value::Null,
            _ => unreachable!(),
        }
        let r = exp.compare_runs(&good, &x).unwrap();
        let p = &r["comparisons"][0];
        assert_eq!(
            p["scope"],
            if mode == "same" {
                "same_configuration"
            } else {
                "unverified"
            },
            "{mode}"
        );
        assert_eq!(p["recommendation"], "inconclusive", "{mode}");
        assert_eq!(r["passed"], false);
        if mode == "missing" {
            assert_eq!(p["unknown"], 40);
        } else {
            assert_eq!(p["loss"], 40);
        }
    }
    let records = exp.records(&json!([good[1]])).unwrap();
    assert_eq!(records.len(), 80);
    assert_eq!(records[0].attempt.transport.as_deref(), Some("skipped"));
    assert_eq!(records[1].attempt.variant, "reverse");
}

#[test]
fn a_shared_wrong_prompt_does_not_establish_case_exposure() {
    let exp = Experiment::new(&design()).unwrap();
    let mut a = predict(&exp, "A", false);
    let b = predict(&exp, "A", true);
    for (i, r) in a.as_array_mut().unwrap().iter_mut().enumerate() {
        if i % 4 == 2 || i % 4 == 1 {
            r["attempt"]["raw"] = b[i]["attempt"]["raw"].clone()
        }
        r["attempt"]["request"]["messages"][0]["content"] = json!("wrong");
    }
    let r = exp.score(&a).unwrap();
    let p = &r["comparisons"][0];
    assert_eq!(p["gain"], 40);
    assert_eq!(p["reason"], "request_prompt_mismatch");
    assert_eq!(p["recommendation"], "inconclusive");
}

#[test]
fn grader_controls_are_offline_and_must_challenge_values() {
    let mut cfg = design();
    cfg["controls"] = json!([{"id":"case-0","output":{"n":-1,"m":2},"should_pass":false}]);
    let exp = Experiment::new(&cfg).unwrap();
    let valid = exp.validate_grader().unwrap();
    assert_eq!(valid["passed"], true);
    assert_eq!(valid["gold"], 80);
    assert_eq!(valid["negative"], 2);
    assert!(!exp.plan().to_string().contains("should_pass"));
    let good = predict(&exp, "A", true);
    let bad = predict(&exp, "B", false);
    for output in [json!({"n":0,"m":99}), json!({})] {
        cfg["controls"][0]["output"] = output;
        let invalid = Experiment::new(&cfg).unwrap();
        let validation = invalid.validate_grader().unwrap();
        assert_eq!(validation["passed"], false);
        let comparison = invalid.compare_runs(&good, &bad).unwrap();
        assert_eq!(
            comparison["comparisons"][0]["reason"],
            "grader_validation_failed"
        );
        assert_eq!(
            comparison["comparisons"][0]["recommendation"],
            "inconclusive"
        );
        assert_eq!(comparison["comparisons"][0]["correctness"]["loss"], 40);
    }
}

#[test]
fn bundled_graders_reject_schema_valid_wrong_answers() {
    for name in ["invoices", "support", "inventory", "stock", "ledger"] {
        let config = tapelint_eval::experiment::suite(name).unwrap();
        let validation = Experiment::new(&config).unwrap().validate_grader().unwrap();
        assert_eq!(validation["passed"], true, "{name}: {validation}");
        assert!(validation["negative"].as_u64().unwrap() > 0);
    }
}

#[test]
fn missing_reply_evidence_is_distinct_from_recorded_delivery_failure() {
    let exp = Experiment::new(&design()).unwrap();
    let baseline = predict(&exp, "A", true);
    let mut candidate = baseline.clone();
    for r in candidate.as_array_mut().unwrap() {
        r["attempt"]["raw"] = Value::Null
    }
    let r = exp.compare_runs(&baseline, &candidate).unwrap();
    assert_eq!(r["passed"], false);
    for outcome in [
        &r["comparisons"][0],
        &r["comparisons"][0]["acceptance"],
        &r["comparisons"][0]["correctness"],
    ] {
        assert_eq!(outcome["unknown"], 40);
        assert_eq!(outcome["loss"], 0);
    }
    for row in candidate.as_array_mut().unwrap() {
        row["attempt"]["content_state"] = json!("absent")
    }
    let r = exp.compare_runs(&baseline, &candidate).unwrap();
    for outcome in [
        &r["comparisons"][0],
        &r["comparisons"][0]["acceptance"],
        &r["comparisons"][0]["correctness"],
    ] {
        assert_eq!(outcome["unknown"], 0);
        assert_eq!(outcome["loss"], 40);
    }
}

#[test]
fn a_broken_business_rule_cannot_reject_gold_silently() {
    let mut cfg = tapelint_eval::experiment::suite("invoices").unwrap();
    cfg["checks"][2]["op"] = json!("difference");
    let report = Experiment::new(&cfg).unwrap().validate_grader().unwrap();
    assert_eq!(report["passed"], false);
    assert_eq!(report["rows"][0]["kind"], "gold");
    assert_eq!(report["rows"][0]["failed_checks"], json!(["adds_up"]));
}

#[test]
fn missing_model_output_cannot_be_replaced_by_an_application_value() {
    for check in ["application", "application_target"] {
        let mut cfg = design();
        cfg["checks"] = json!([check]);
        let exp = Experiment::new(&cfg).unwrap();
        let records = exp
            .predict(|task| Ok(json!({"application":{"n":task["input"]["n"],"m":2}})))
            .unwrap();
        let report = exp.score(&records).unwrap();
        assert_eq!(report["rows"][0]["checks"][check], true);
        assert!(report["rows"][0]["correct"].is_null());
        assert_eq!(report["summary"][0]["correctness"]["unknown"], 40);
        assert_eq!(report["comparisons"][0]["correctness"]["unknown"], 40);
    }
}

#[test]
fn a_wrong_target_still_regresses_when_both_responses_fail_schema() {
    let cfg = json!({"dataset":[{"id":"one","input":"pair","expected":{"x":1,"y":2}}],
        "schema":{"type":"object","properties":{"x":{"type":"integer"},"y":{"type":"integer"}},"required":["x","y"]},
        "checks":["target"],"targets":["/x"]});
    let exp = Experiment::new(&cfg).unwrap();
    let a = exp.predict(|_| Ok(json!(r#"{"x":1}"#))).unwrap();
    let b = exp.predict(|_| Ok(json!(r#"{"x":0}"#))).unwrap();
    let result = exp.compare_runs(&a, &b).unwrap();
    let pair = &result["comparisons"][0];
    assert_eq!(pair["acceptance"]["both_fail"], 1);
    assert_eq!(pair["both_fail"], 1);
    assert_eq!(pair["correctness"]["loss"], 1);
    assert_eq!(result["passed"], false);
    assert_eq!(
        pair["correctness"]["losses"][0],
        json!({"id":"one","replicate":0,"failed_checks":["target"],"stage":"values","paths":["/x"]})
    );
    let records = exp.study_records(&a, None).unwrap();
    let replay = tapelint_eval::study::Study::read(records[0].to_string().as_bytes())
        .unwrap()
        .replay();
    assert_eq!(replay["cases"][0]["eventual_target"], "fail");
    assert_eq!(replay["cases"][0]["eventual_raw_target"], "pass");
    assert_eq!(replay["cases"][0]["first_raw_full"], "fail");
}

#[test]
fn removing_the_provider_selector_does_not_reorder_remaining_conditions() {
    let exp = Experiment::new(&design()).unwrap();
    let mut a = predict(&exp, "A", true);
    let mut b = predict(&exp, "B", true);
    for row in a.as_array_mut().unwrap() {
        row["attempt"]["request"]["provider"] =
            json!({"order":["A"],"allow_fallbacks":false,"require_parameters":true});
    }
    for row in b.as_array_mut().unwrap() {
        row["attempt"]["request"]["provider"] =
            json!({"allow_fallbacks":false,"require_parameters":true,"order":["B"]});
    }
    assert_eq!(
        exp.compare_runs(&a, &b).unwrap()["comparisons"][0]["scope"],
        "provider"
    );
}
