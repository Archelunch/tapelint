use serde_json::{Value, json};
use tapelint_eval::{
    experiment::{Experiment, suite},
    study::Study,
};
#[test]
fn receipts_and_attempts_share_one_frozen_design() {
    let config = suite("invoices").unwrap();
    let exp = Experiment::new(&config).unwrap();
    let receipts = exp.predict(|_| Ok(json!("{}"))).unwrap();
    let records = exp.study_records(&receipts, None).unwrap();
    let restored = exp.receipts(&records).unwrap();
    assert_eq!(exp.score(&receipts), exp.score(&restored));
    let rows = exp.study_records(&receipts, Some("original")).unwrap();
    let text = rows
        .as_array()
        .unwrap()
        .iter()
        .map(Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(Study::read(text.as_bytes()).unwrap().reports.len(), 4);
    let mut stale = config.clone();
    stale["prompt"] = json!("different");
    assert!(Experiment::new(&stale).unwrap().receipts(&records).is_err());
    let mut forged = records.clone();
    forged[0]["attempt"]["transport"] = json!("skipped");
    assert!(exp.receipts(&forged).is_err());
    let mut altered = records.clone();
    altered[0]["case"]["schema"] = json!(true);
    assert!(exp.receipts(&altered).is_err());
    let partial = exp.study_records(&json!([receipts[0]]), None).unwrap();
    assert_eq!(exp.receipts(&partial).unwrap().as_array().unwrap().len(), 1);
    assert!(exp.study_records(&receipts, Some("bogus")).is_err());
}

#[test]
fn compare_separately_exported_variants() {
    let exp = Experiment::new(&suite("stock").unwrap()).unwrap();
    let receipts = exp.predict(|_| Ok(json!("{}"))).unwrap();
    let export = |name: &str| {
        let rows = exp.study_records(&receipts, Some(name)).unwrap();
        let text = rows
            .as_array()
            .unwrap()
            .iter()
            .map(Value::to_string)
            .collect::<Vec<_>>()
            .join("\n");
        Study::read(text.as_bytes()).unwrap()
    };
    let result = export("original")
        .compare(&export("answer_first"), true)
        .unwrap();
    assert_eq!(result["matched"], 6);
}
