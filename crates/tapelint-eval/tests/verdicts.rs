use serde_json::json;
use tapelint_eval::Evaluator;

#[test]
fn a_correct_target_can_hide_a_broken_ledger() {
    let input = json!({"version":1,"case":{"id":"stock","schema":{"type":"object"},"expected":{"steps":[{"before":5,"delta":0,"after":5}],"total":5},"targets":["/total"],"balance":"/steps"},"attempt":{"raw":r#"{"steps":[{"before":5,"delta":-7,"after":5}],"total":5}"#}});
    let r = Evaluator::default().evaluate(&input.to_string()).unwrap();
    assert_eq!(r.target, "pass");
    assert_eq!(r.full, "fail");
    assert_eq!(r.diff, ["/steps/0/delta"]);
    assert_eq!(r.balance, "fail");
}

#[test]
fn reject_precision_loss_and_external_references() {
    for raw in [
        "1.0000000000000000001",
        "1e-400",
        "18446744073709551616",
        r#"{"x":1,"x":2}"#,
    ] {
        assert!(tapelint_eval::parse(raw).is_err(), "{raw}");
    }
    for raw in [
        "1.00",
        "1e-5",
        "-0.03",
        "9007199254740993",
        "0.0",
        "true",
        "null",
    ] {
        assert!(tapelint_eval::parse(raw).is_ok(), "{raw}");
    }
    let row = json!({"version":1,"case":{"id":"a","schema":{"$ref":"file:///untrusted"}},"attempt":{"raw":"null"}});
    assert!(Evaluator::default().evaluate(&row.to_string()).is_err());
}
#[test]
fn a_late_capture_does_not_establish_a_first_success() {
    use tapelint_eval::study::Study;
    let s = |index, app| {
        Study::read(json!({"version":1,"case":{"id":"x","schema":true,"expected":1},"attempt":{"index":index,"raw":"1","application":app}}).to_string().as_bytes()).unwrap()
    };
    let after = s(1, 2);
    assert_eq!(after.replay()["cases"][0]["first"], "unknown");
    let cmp = s(0, 1).compare(&after, false).unwrap();
    assert_eq!(cmp["first_full"]["unknown"], 1);
    assert_eq!(cmp["application"]["loss"], 1);
}

#[test]
fn compare_numeric_values_without_rounding_large_integers() {
    for (reference, raw, expected) in [
        ("1.0", "1", "pass"),
        ("-1", "-1.0", "pass"),
        ("0", "-0.0", "pass"),
        ("1", "-1.0", "fail"),
        ("1", "true", "fail"),
        ("1", r#""1""#, "fail"),
        ("9007199254740993", "9007199254740992.0", "fail"),
        ("18446744073709551615", "18446744073709552000.0", "fail"),
    ] {
        let raw = format!(r#"{{"x":[{raw}]}}"#);
        let input = json!({"version":1,"case":{"id":"numeric","schema":true,"expected":{"x":[tapelint_eval::parse(reference).unwrap()]},"targets":["/x"]},"attempt":{"application":tapelint_eval::parse(&raw).unwrap(),"raw":raw}});
        let r = Evaluator::default().evaluate(&input.to_string()).unwrap();
        for actual in [r.target, r.full, r.application, r.application_target] {
            assert_eq!(actual, expected, "{input}");
        }
    }
    let input = json!({"version":1,"case":{"id":"zero","schema":true,"balance":""},"attempt":{"raw":r#"[{"before":1,"delta":-0.0,"after":1e0}]"#}});
    assert_eq!(
        Evaluator::default()
            .evaluate(&input.to_string())
            .unwrap()
            .balance,
        "pass"
    );
}
