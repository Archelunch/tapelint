use serde_json::{Value, json};
use std::{fs, process::Command};

fn cli(args: &[&str]) -> Value {
    let out = Command::new(env!("CARGO_BIN_EXE_tapelint"))
        .args(args)
        .args(["--format", "json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
#[test]
fn diff_and_reproducer() {
    let d = std::env::temp_dir().join(format!("tl-compare-{}", std::process::id()));
    fs::create_dir(&d).unwrap();
    let path = |f: &str| d.join(f).to_str().unwrap().to_owned();
    let (a, b, t) = (path("a"), path("b"), path("test"));
    let case = json!({"id":"stock","schema":{"type":"object"},"expected":{"steps":[{"delta":0}],"total":5},"targets":["/total"]});
    let row = |delta: i32| {
        json!({"version":1,"case":case,"attempt":{"raw":json!({"steps":[{"delta":delta}],"total":5}).to_string()}}).to_string()
    };
    fs::write(&a, row(0)).unwrap();
    fs::write(&b, row(-7)).unwrap();
    let out = cli(&["compare", &a, &b, "--export", &t]);
    assert_eq!(out["full"]["loss"], 1);
    assert_eq!(out["target"]["both_pass"], 1);
    assert_eq!(out["pairs"][0]["paths"][0], "/steps/0/delta");
    assert_eq!(cli(&["replay", &t])["reports"][0]["full"], "fail");
    let mut r: Value = serde_json::from_str(&fs::read_to_string(&t).unwrap()).unwrap();
    r["attempt"]["raw"] = json!(r["case"]["expected"].to_string());
    fs::write(&t, r.to_string()).unwrap();
    assert_eq!(cli(&["replay", &t])["reports"][0]["full"], "pass");
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn strict_sees_a_first_target_loss_even_after_recovery() {
    let d = std::env::temp_dir().join(format!("tl-retry-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let run = |key: &str, total: i32| {
        let row = |index: i32, total: i32, delta: i32| {
            json!({"version":1,"case":{"id":"tx","schema":true,"expected":{"total":5,"delta":0},"targets":["/total"]},"attempt":{"raw":json!({"total":total,"delta":delta}).to_string(),"index":index}}).to_string()
        };
        fs::write(
            d.join(key),
            format!("{}\n{}", row(0, total, -7), row(1, 5, 0)),
        )
        .unwrap();
    };
    run("a", 5);
    run("b", 3);
    let compare = |extra: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_tapelint"))
            .current_dir(&d)
            .args(["compare", "a", "b", "--strict"])
            .args(extra)
            .output()
            .unwrap()
    };
    let result = compare(&[]);
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stdout).contains("first_target"));
    assert!(compare(&["--checks", "full,target"]).status.success());
    assert_eq!(compare(&["--checks", "not_a_check"]).status.code(), Some(2));
    fs::remove_dir_all(d).unwrap();
}

#[test]
fn extra_key_exports_a_replayable_failure() {
    let d = std::env::temp_dir().join(format!("tl-extra-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    let path = |key: &str| d.join(key).display().to_string();
    let (a, b, t) = (path("before"), path("after"), path("repro"));
    for (p, raw) in [(&a, r#"{"total":5}"#), (&b, r#"{"total":5,"extra":1}"#)] {
        fs::write(p,json!({"version":1,"case":{"id":"extra","schema":true,"expected":{"total":5}},"attempt":{"raw":raw}}).to_string()).unwrap();
    }
    assert_eq!(cli(&["compare", &a, &b, "--export", &t])["full"]["loss"], 1);
    assert_eq!(cli(&["replay", &t])["reports"][0]["full"], "fail");
    let mut record: Value = serde_json::from_str(&fs::read_to_string(&t).unwrap()).unwrap();
    record["attempt"]["raw"] = json!(record["case"]["expected"].to_string());
    fs::write(&t, record.to_string()).unwrap();
    assert_eq!(cli(&["replay", &t])["reports"][0]["full"], "pass");
    fs::remove_dir_all(d).unwrap();
}
