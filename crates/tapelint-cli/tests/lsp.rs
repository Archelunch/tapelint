use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn session(messages: Vec<Value>) -> Vec<Value> {
    let mut server = Command::new(env!("CARGO_BIN_EXE_tapelint"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = server.stdin.take().unwrap();
    let writer = std::thread::spawn(move || {
        for message in messages {
            let body = message.to_string();
            write!(stdin,"Content-Type: application/vscode-jsonrpc; charset=utf-8\r\nContent-Length: {}\r\n\r\n{body}",body.len()).unwrap();
        }
    });
    let mut stdout = BufReader::new(server.stdout.take().unwrap());
    let mut results = Vec::new();
    loop {
        let mut header = String::new();
        if stdout.read_line(&mut header).unwrap() == 0 {
            break;
        }
        let size = header
            .trim()
            .strip_prefix("Content-Length: ")
            .unwrap()
            .parse()
            .unwrap();
        let mut blank = String::new();
        stdout.read_line(&mut blank).unwrap();
        assert_eq!(blank, "\r\n");
        let mut body = vec![0; size];
        stdout.read_exact(&mut body).unwrap();
        results.push(serde_json::from_slice(&body).unwrap());
    }
    writer.join().unwrap();
    assert!(server.wait().unwrap().success());
    results
}

fn initialize(versioned: bool) -> Value {
    json!({"jsonrpc":"2.0","method":"initialize","id":0,"params":{"capabilities":{"workspace":{"workspaceEdit":{"documentChanges":versioned}}}}})
}

fn open(uri: &str, text: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"text":text,"languageId":"python"}}})
}

fn action(uri: &str, kind: &str) -> Value {
    json!({"jsonrpc":"2.0","method":"textDocument/codeAction","id":"a","params":{"textDocument":{"uri":uri},
        "range":{"start":{"line":0,"character":0},"end":{"line":10,"character":0}},"context":{"diagnostics":[],"only":[kind]}}})
}

#[test]
fn utf16_diagnostics_versioned_edits_and_document_lifecycle() {
    let uri = "file:///C:/tmp/ledger%20example.json";
    let raw = r#"{"title":"🧮","properties":{"after":{},"before":{}}}"#;
    let changed = |version: i64, text: &str| {
        json!({"method":"textDocument/didChange","jsonrpc":"2.0",
        "params":{"textDocument":{"uri":uri,"version":version},"contentChanges":[{"text":text}]}})
    };
    let mut stale = action(uri, "quickfix");
    stale["params"]["context"]["diagnostics"] = json!([{"source":"tapelint","data":{"version":0}}]);
    let responses = session(vec![
        initialize(true),
        json!({"method":"initialized","jsonrpc":"2.0","params":{}}),
        open(uri, raw),
        action(uri, "quickfix"),
        action(uri, "refactor"),
        stale,
        changed(2, "{"),
        changed(1, raw),
        changed(3, r#"{"properties":{"before":{},"after":{}}}"#),
        action(uri, "quickfix"),
        json!({"method":"textDocument/didClose","jsonrpc":"2.0","params":{"textDocument":{"uri":uri}}}),
        json!({"method":"shutdown","jsonrpc":"2.0","id":2}),
        json!({"method":"exit","jsonrpc":"2.0"}),
    ]);
    assert_eq!(responses.len(), 10);
    assert_eq!(
        responses[0]["result"]["capabilities"]["textDocumentSync"]["change"],
        1
    );
    let issue = &responses[1]["params"]["diagnostics"][0];
    assert_eq!(issue["code"], "TL001");
    assert_eq!(issue["severity"], 2);
    assert_eq!(
        issue["range"]["start"]["character"],
        raw.split("\"after\"")
            .next()
            .unwrap()
            .encode_utf16()
            .count()
    );
    let change = &responses[2]["result"][0]["edit"]["documentChanges"][0];
    assert_eq!(change["textDocument"], json!({"uri":uri,"version":1}));
    let edit = &change["edits"][0];
    assert_eq!(
        edit["range"]["end"]["character"],
        raw.encode_utf16().count()
    );
    let fixed = edit["newText"].as_str().unwrap();
    assert!(fixed.find("before") < fixed.find("after"));
    for i in [3, 4, 7] {
        assert_eq!(responses[i]["result"], json!([]));
    }
    assert_eq!(responses[5]["params"]["diagnostics"][0]["code"], "parse");
    assert_eq!(responses[6]["params"]["version"], 3);
    for i in [6, 8] {
        assert_eq!(responses[i]["params"]["diagnostics"], json!([]));
    }
    assert_eq!(responses[9], json!({"jsonrpc":"2.0","id":2,"result":null}));
}

#[test]
fn unsaved_configured_files_and_untitled_buffers_use_shared_fixes() {
    let dir = std::env::temp_dir().join(format!("tapelint lsp {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tapelint.toml"), "[rules]\nTL001='error'").unwrap();
    let file = dir.join("a.ts");
    std::fs::write(&file, "// saved").unwrap();
    let uri = url::Url::from_file_path(&file).unwrap().to_string();
    let other = "untitled:signature.py";
    let results = session(vec![
        initialize(false),
        open(
            &uri,
            "const X = z.object({ after: z.number(), before: z.number() });",
        ),
        open(
            other,
            "class X(BaseModel):\r\n    after: int\r\n    before: int\r\n",
        ),
        action(&uri, "source.fixAll"),
        action(other, "quickfix"),
        json!({"jsonrpc":"2.0","method":"shutdown","id":2}),
        json!({"jsonrpc":"2.0","method":"exit"}),
    ]);
    assert_eq!(results[1]["params"]["diagnostics"][0]["severity"], 1);
    assert_eq!(results[2]["params"]["diagnostics"][0]["severity"], 2);
    assert_eq!(results[3]["result"][0]["kind"], "source.fixAll.tapelint");
    for (i, u) in [(3, uri.as_str()), (4, other)] {
        let edit = &results[i]["result"][0]["edit"]["changes"][u][0];
        let text = edit["newText"].as_str().unwrap();
        assert!(text.find("before") < text.find("after"));
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "// saved");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn quickfix_must_address_the_requested_declaration() {
    let uri = "untitled:models.py";
    let text = "class A(BaseModel):\n    after: int\n    # documented\n    before: int\n\nclass B(BaseModel):\n    after: int\n    before: int\n";
    let mut one = action(uri, "quickfix");
    one["params"]["range"]["end"]["line"] = json!(3);
    let replies = session(vec![
        initialize(false),
        open(uri, text),
        one,
        action(uri, "source.fixAll.tapelint"),
        json!({"method":"shutdown","jsonrpc":"2.0","id":2}),
        json!({"method":"exit","jsonrpc":"2.0"}),
    ]);
    assert_eq!(
        replies[1]["params"]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(replies[2]["result"], json!([]));
    assert_eq!(
        replies[3]["result"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn saved_attempts_get_diagnostics_and_never_offer_reply_edits() {
    let file = std::env::temp_dir().join("stock.tapelint.jsonl");
    let uri = url::Url::from_file_path(file).unwrap();
    let uri = uri.as_str();
    let responses = session(vec![
        initialize(true),
        open(uri, include_str!("../../../examples/replay/after.jsonl")),
        json!({"method":"textDocument/didSave","params":{"textDocument":{"uri":uri}}}),
        action(uri, "quickfix"),
    ]);
    assert_eq!(responses.len(), 4);
    assert_eq!(
        responses[1]["params"]["diagnostics"],
        responses[2]["params"]["diagnostics"]
    );
    assert!(
        responses[1]["params"]["diagnostics"][0]["message"]
            .as_str()
            .unwrap()
            .contains("/steps/0/delta")
    );
    assert_eq!(responses[3]["result"], json!([]));
}

#[test]
fn quick_fix_does_not_reorder_the_next_declaration() {
    let uri = "untitled:two.py";
    let a = "class A(BaseModel):\n    after: int\n    before: int\n";
    let b = "class B(BaseModel):\n    after: int\n    before: int\n";
    let mut one = action(uri, "quickfix");
    one["params"]["range"]["end"]["line"] = json!(3);
    let r = session(vec![
        initialize(false),
        open(uri, &format!("{a}\n{b}")),
        one,
        action(uri, "source.fixAll"),
        json!({"method":"shutdown","jsonrpc":"2.0","id":2}),
        json!({"method":"exit","jsonrpc":"2.0"}),
    ]);
    let changed = |i: usize| {
        r[i]["result"][0]["edit"]["changes"][uri][0]["newText"]
            .as_str()
            .unwrap()
    };
    assert!(changed(2).ends_with(b));
    assert!(!changed(2).starts_with(a));
    assert!(!changed(3).ends_with(b));
}
