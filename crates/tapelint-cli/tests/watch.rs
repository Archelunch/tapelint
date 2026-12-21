use serde_json::{Value, json};
use std::process::Command;
#[test]
fn default_only_watch_and_stale_prices() {
    let path = std::env::temp_dir().join(format!("tl-watch-{}.json", std::process::id()));
    let mut c = json!({"version":1,"date":"2026-06-02","phase":"discovery","routes":[{"model":"tiny","provider":"a","levels":["default"],"baseline":"default","numeric":false,"price_until":"2026-06-01","reserve_micros":100}],"candidates":["new"]});
    for stale in [true, false] {
        std::fs::write(&path, c.to_string()).unwrap();
        let output = Command::new(env!("CARGO_BIN_EXE_tapelint"))
            .args(["run", "--suite", "watch", "--plan", "--catalog"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let v: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(v["planned"], 8);
        assert_eq!(v["eligible"], if stale { 0 } else { 8 });
        assert!(v["slots"][0]["effort"].is_null());
        c["routes"][0]["price_until"] = json!("2026-06-02");
    }
    std::fs::remove_file(path).unwrap();
}
#[test]
fn no_attempts_is_a_gap_and_unsupported_routes_keep_their_slots() {
    let d = std::env::temp_dir().join(format!("watch-gap-{}", std::process::id()));
    std::fs::create_dir(&d).unwrap();
    let catalog = d.join("catalog");
    let today = d.join("empty");
    let last = d.join("last");
    std::fs::write(&today, "").unwrap();
    let c = json!({"version":1,"date":"2026-06-08","phase":"confirmation","routes":[
      {"model":"small","provider":"a","levels":["default","high"],"baseline":"default","unsupported":["high"],"numeric":false,"price_until":"2026-06-30","reserve_micros":100},
      {"model":"small","provider":"b","levels":["default"],"baseline":"default","blocked":true,"numeric":false}]});
    std::fs::write(&catalog, c.to_string()).unwrap();
    std::fs::write(&last,json!({"version":1,"case":{"id":"small/bounded/default/2048","schema":true,"expected":1},"attempt":{"date":"2026-06-01","raw":"1","requested":"a"}}).to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_tapelint"))
        .args(["run", "--suite", "watch", "--catalog"])
        .arg(&catalog)
        .arg("--previous")
        .arg(&last)
        .arg("--current")
        .arg(&today)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let v: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(v["planned"], 20);
    assert_eq!(v["eligible"], 8);
    assert_eq!(v["observed"], 0);
    assert_eq!(v["current"]["summary"]["full"], 0);
    assert_eq!(v["comparison"]["missing"], 1);
    assert_eq!(v["slots"][4]["skip"], "unsupported");
    assert_eq!(v["slots"][12]["skip"], "blocked");
    std::fs::remove_dir_all(d).unwrap();
}
