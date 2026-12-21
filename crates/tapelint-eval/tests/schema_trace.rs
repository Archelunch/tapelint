use serde_json::json;
use tapelint_eval::Evaluator;
#[test]
fn all_rows_and_controls() {
    let schema =
        json!({"properties":{"a":{},"rows":{"items":{"properties":{"z":{},"m":{},"a":{}}}}}});
    let mut row = json!({"version":1,"case":{"id":"x","schema":schema},"attempt":{"request":{"response_format":{"json_schema":{"schema":schema}}},"raw":r#"{"a":0,"rows":[{"z":0,"m":0,"a":0},{"m":0,"z":0,"a":0}]}"#}});
    let mut eval = Evaluator::default();
    let r = eval.evaluate(&row.to_string()).unwrap();
    assert_eq!(r.trace.orders[""].pattern, "ambiguous");
    assert_eq!(r.trace.orders["/rows/0"].pattern, "preserved");
    assert_eq!(r.trace.orders["/rows/1"].pattern, "other");
    assert_eq!(r.trace.first.as_deref(), Some("request → reply"));
    row["attempt"]["application"] = json!({"a":0});
    row["attempt"]["raw"] = json!(null);
    let r = eval.evaluate(&row.to_string()).unwrap();
    assert!(r.trace.orders.is_empty());
    assert_eq!(r.order, "unknown");
}

#[test]
fn type_error_precedes_application_repair() {
    let schema = json!({"properties":{"x":{"type":"integer"}}});
    let row = json!({"version":1,"case":{"id":"type","schema":true},"attempt":{"request":{"response_format":{"json_schema":{"schema":schema}}},"raw":"{\"x\":\"7\"}","application":{"x":7}}});
    let r = Evaluator::default().evaluate(&row.to_string()).unwrap();
    assert_eq!(r.trace.first.as_deref(), Some("request → reply"));
    assert_eq!(r.trace.changes["request → reply"], ["/x"]);
}
