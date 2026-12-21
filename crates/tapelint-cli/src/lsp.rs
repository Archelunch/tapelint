//! Full-document synchronization over LSP stdio. Only the client applies edits.
use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};
use std::path::PathBuf;

use serde_json::{Value, json};
use tapelint_core::{LintSeverity, TapelintConfig, lint_document_with_config};
use tapelint_parsers::{SourceKind, fix_source_at, parse_source};
use url::Url;

const MAX_MESSAGE: usize = 32 * 1024 * 1024;

fn read_message(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid LSP header");
    let mut size = None;
    let mut header = String::new();
    let mut budget = 8192;
    loop {
        header.clear();
        let n = input.by_ref().take(budget).read_line(&mut header)?;
        if n == 0 && budget == 8192 {
            return Ok(None);
        }
        budget -= n as u64;
        if n == 0 || budget == 0 || !header.ends_with('\n') {
            return Err(invalid());
        }
        if header.trim().is_empty() {
            break;
        }
        let (name, value) = header.split_once(':').ok_or_else(invalid)?;
        if name.eq_ignore_ascii_case("Content-Length") {
            if size.is_some() {
                return Err(invalid());
            }
            size = Some(value.trim().parse::<usize>().map_err(|_| invalid())?);
        }
    }
    let mut bytes = vec![0; size.filter(|&len| len <= MAX_MESSAGE).ok_or_else(invalid)?];
    input.read_exact(&mut bytes)?;
    Ok(Some(bytes))
}

fn write_message(out: &mut impl Write, msg: Value) -> io::Result<()> {
    let body = serde_json::to_vec(&msg)?;
    write!(out, "Content-Length: {}\r\n\r\n", body.len())?;
    out.write_all(&body)?;
    out.flush()
}

fn position(line: usize, character: usize) -> Value {
    json!({"line":line,"character":character})
}

fn end_position(text: &str) -> Value {
    position(
        text.matches('\n').count(),
        text.rsplit('\n')
            .next()
            .unwrap_or("")
            .encode_utf16()
            .count(),
    )
}

// Parser locations are one-based byte columns. LSP uses zero-based UTF-16 units.
fn issue_range(lines: &[&str], line: usize, column: usize) -> Value {
    let row = line.saturating_sub(1).min(lines.len() - 1);
    let text = lines[row].trim_end_matches('\r');
    let offset = text.floor_char_boundary(column.saturating_sub(1));
    let start = text[..offset].encode_utf16().count();
    let rest = &text[offset..];
    let len: usize = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '"' | '\''))
        .map(char::len_utf16)
        .sum();
    let width = len.max(rest.chars().next().map_or(0, char::len_utf16));
    json!({"start":position(row,start),"end":position(row,start+width)})
}

struct Document {
    path: PathBuf,
    version: i64,
    text: String,
    config: TapelintConfig,
    diagnostics: Vec<Value>,
}

impl Document {
    fn analyze(path: PathBuf, version: i64, text: String) -> Self {
        let mut doc = Self {
            path,
            version,
            text,
            config: TapelintConfig::default(),
            diagnostics: Vec::new(),
        };
        if let Err(message) = doc.lint() {
            doc.diagnostics
                .push(json!({"source":"tapelint","severity":1,"code":"parse",
                "message":message,"range":{"start":position(0,0),"end":position(0,0)}}));
        }
        doc
    }

    fn lint(&mut self) -> Result<(), String> {
        if is_replay(&self.path) {
            let mut evaluator = tapelint_eval::Evaluator::default();
            for (i, line) in self.text.lines().enumerate() {
                if line.trim().is_empty() {
                    continue;
                }
                let message = match evaluator.evaluate(line) {
                    Err(reason) => reason.to_owned(),
                    Ok(r) if r.delivery != "pass" => {
                        format!("Delivery {} ({})", r.delivery, r.diagnosis.symptom)
                    }
                    Ok(r) if r.parse != "pass" => {
                        r.reason.unwrap_or_else(|| "Unreadable reply".into())
                    }
                    Ok(r) if r.schema == "fail" => format!("Schema mismatch at {:?}", r.invalid),
                    Ok(r) if r.full == "fail" => format!(
                        "Incorrect record at {:?}. Target {}. Balance {}.",
                        r.diff, r.target, r.balance
                    ),
                    Ok(r) if r.balance == "fail" => format!("Balance failed at {:?}", r.broken),
                    Ok(r) if r.application == "fail" => {
                        "Application value differs from reference".into()
                    }
                    Ok(_) => continue,
                };
                self.diagnostics.push(
                    json!({"source":"tapelint","code":"replay","severity":1,"message":message,
                    "range":{"start":position(i,0),"end":position(i,line.encode_utf16().count())}}),
                );
                if self.diagnostics.len() == 100 {
                    break;
                }
            }
            return Ok(());
        }
        if let Some(parent) = self.path.parent().filter(|p| p.is_absolute()) {
            self.config = TapelintConfig::discover(parent)
                .map_err(|_| "Invalid or unreadable tapelint.toml".to_owned())?
                .map(|(_, cfg)| cfg)
                .unwrap_or_default();
        }
        let schemas = parse_source(&self.path, &self.text, "").map_err(|e| e.to_string())?;
        let lines: Vec<_> = self.text.split('\n').collect();
        for schema in schemas {
            for issue in lint_document_with_config(&schema, &self.config).issues {
                let severity = match issue.severity {
                    LintSeverity::Error => 1,
                    LintSeverity::Warning => 2,
                    LintSeverity::Info => 3,
                };
                let range = issue_range(&lines, issue.line.unwrap_or(1), issue.col.unwrap_or(1));
                self.diagnostics.push(json!({"source":"tapelint","code":issue.rule_id,
                    "severity":severity,"range":range,"message":format!("{} {}",issue.message,issue.suggestion),
                    "data":{"version":self.version,"schema":schema.name}}));
            }
        }
        Ok(())
    }

    fn actions(&self, uri: &str, params: &Value, versioned: bool) -> Vec<Value> {
        if is_replay(&self.path) {
            return vec![];
        }
        let only = params["context"]["only"].as_array();
        let accepts = |kind: &str| {
            only.is_none_or(|kinds| {
                kinds
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|k| kind == k || kind.strip_prefix(k).is_some_and(|s| s.starts_with('.')))
            })
        };
        let all = only.is_some() && accepts("source.fixAll.tapelint");
        if !all && !accepts("quickfix") {
            return vec![];
        }
        let context = &params["context"]["diagnostics"];
        if context.as_array().is_some_and(|ds| {
            ds.iter().any(|d| {
                d["source"] == "tapelint"
                    && d["data"]["version"]
                        .as_i64()
                        .is_some_and(|v| v != self.version)
            })
        }) {
            return vec![];
        }
        let point = |v: &Value| {
            (
                v["line"].as_u64().unwrap_or(0),
                v["character"].as_u64().unwrap_or(0),
            )
        };
        let requested = &params["range"];
        let mut relevant: Vec<_> = self
            .diagnostics
            .iter()
            .filter(|d| {
                matches!(d["code"].as_str(), Some("TL001" | "TL002" | "TL004"))
                    && (all
                        || (point(&d["range"]["start"]) <= point(&requested["end"])
                            && point(&requested["start"]) <= point(&d["range"]["end"])))
            })
            .collect();
        if relevant.is_empty() {
            return vec![];
        }
        let focus = if all {
            None
        } else {
            relevant.truncate(1);
            let (line, column) = point(&relevant[0]["range"]["start"]);
            let start = self
                .text
                .split_inclusive('\n')
                .take(line as usize)
                .map(str::len)
                .sum::<usize>();
            let offset = self.text[start..]
                .chars()
                .scan(0, |used, c| {
                    *used += c.len_utf16();
                    (*used <= column as usize).then_some(c.len_utf8())
                })
                .sum::<usize>();
            Some(start + offset)
        };
        let Ok(fix) = fix_source_at(&self.path, &self.text, &self.config, focus) else {
            return vec![];
        };
        if fix.edits.is_empty() {
            return vec![];
        }
        // A different declaration in the same file may be the only editable one.
        let fixed = Self::analyze(self.path.clone(), self.version, fix.text);
        if fixed.diagnostics.iter().any(|d| d["code"] == "parse") {
            return vec![];
        }
        relevant.retain(|d| {
            !fixed.diagnostics.iter().any(|other| {
                other["data"] == d["data"]
                    && other["code"] == d["code"]
                    && other["message"] == d["message"]
            })
        });
        if relevant.is_empty() {
            return vec![];
        }
        let edit = json!({"range":{"start":position(0,0),"end":end_position(&self.text)},"newText":fixed.text});
        let workspace = if versioned {
            json!({"documentChanges":[{"textDocument":{"uri":uri,"version":self.version},"edits":[edit]}]})
        } else {
            json!({"changes":{(uri):[edit]}})
        };
        let kind = if all {
            "source.fixAll.tapelint"
        } else {
            "quickfix"
        };
        let title = if all {
            "Reorder fields in this document"
        } else {
            "Reorder fields in this declaration"
        };
        vec![json!({"title":title,"kind":kind,
            "diagnostics":relevant,"edit":workspace})]
    }
}

fn is_replay(path: &std::path::Path) -> bool {
    path.file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.ends_with(".tapelint.jsonl"))
}

fn document_path(uri: &str, language: &Value) -> Option<PathBuf> {
    let url = Url::parse(uri).ok()?;
    if url.scheme() == "file" && url.host_str().is_none() {
        let path = url.to_file_path().ok()?;
        if is_replay(&path) || SourceKind::from_path(&path).is_some() {
            return Some(path);
        }
    }
    let ext = match language.as_str()? {
        "json" => "json",
        "python" => "py",
        "typescript" => "ts",
        "typescriptreact" => "tsx",
        "javascript" => "js",
        "javascriptreact" => "jsx",
        _ => return None,
    };
    Some(PathBuf::from(format!("untitled.{ext}")))
}

#[derive(Default)]
struct Server {
    documents: HashMap<String, Document>,
    initialized: bool,
    shutdown: bool,
    versioned: bool,
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

impl Server {
    fn handle(&mut self, msg: Value) -> Option<Value> {
        let method = msg["method"].as_str()?;
        let p = &msg["params"];
        let td = &p["textDocument"];
        if let Some(id) = msg.get("id") {
            if self.shutdown {
                return Some(error(id, -32600, "Server shut down"));
            }
            let result = match method {
                "initialize" if !self.initialized => {
                    self.initialized = true;
                    self.versioned =
                        p["capabilities"]["workspace"]["workspaceEdit"]["documentChanges"] == true;
                    json!({"capabilities":{"positionEncoding":"utf-16",
                        "textDocumentSync":{"openClose":true,"change":1,"save":true},
                        "codeActionProvider":{"codeActionKinds":["quickfix","source.fixAll.tapelint"]}},
                        "serverInfo":{"name":"tapelint","version":env!("CARGO_PKG_VERSION")}})
                }
                _ if !self.initialized => return Some(error(id, -32002, "Server not initialized")),
                "initialize" => return Some(error(id, -32600, "Server already initialized")),
                "shutdown" => {
                    self.shutdown = true;
                    Value::Null
                }
                "textDocument/codeAction" => {
                    let Some(uri) = td["uri"].as_str() else {
                        return Some(error(id, -32602, "Missing document URI"));
                    };
                    Value::Array(
                        self.documents
                            .get(uri)
                            .map(|d| d.actions(uri, p, self.versioned))
                            .unwrap_or_default(),
                    )
                }
                _ => return Some(error(id, -32601, "Method not found")),
            };
            return Some(json!({"jsonrpc":"2.0","id":id,"result":result}));
        }
        if !self.initialized || self.shutdown {
            return None;
        }
        let uri = td["uri"].as_str()?;
        let doc = match method {
            "textDocument/didOpen" => Document::analyze(
                document_path(uri, &td["languageId"])?,
                td["version"].as_i64()?,
                td["text"].as_str()?.to_owned(),
            ),
            "textDocument/didChange" => {
                let old = self.documents.get(uri)?;
                let version = td["version"].as_i64()?;
                if version <= old.version {
                    return None;
                }
                let change = p["contentChanges"].as_array()?.last()?;
                if !change["range"].is_null() {
                    return None;
                }
                Document::analyze(
                    old.path.clone(),
                    version,
                    change["text"].as_str()?.to_owned(),
                )
            }
            "textDocument/didSave" => {
                let old = self.documents.remove(uri)?;
                Document::analyze(old.path, old.version, old.text)
            }
            "textDocument/didClose" => {
                self.documents.remove(uri)?;
                return Some(
                    json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics","params":{"uri":uri,"diagnostics":[]}}),
                );
            }
            _ => return None,
        };
        let notification = json!({"jsonrpc":"2.0","method":"textDocument/publishDiagnostics",
            "params":{"uri":uri,"version":doc.version,"diagnostics":doc.diagnostics}});
        self.documents.insert(uri.to_owned(), doc);
        Some(notification)
    }
}

pub fn run() -> io::Result<()> {
    let (mut input, mut out) = (io::stdin().lock(), io::stdout().lock());
    let mut server = Server::default();
    while let Some(bytes) = read_message(&mut input)? {
        let Ok(msg) = serde_json::from_slice::<Value>(&bytes) else {
            write_message(&mut out, error(&Value::Null, -32700, "Parse error"))?;
            continue;
        };
        if msg["method"] == "exit" {
            return if server.shutdown {
                Ok(())
            } else {
                Err(io::Error::other("exit before shutdown"))
            };
        }
        if let Some(reply) = server.handle(msg) {
            write_message(&mut out, reply)?;
        }
    }
    Ok(())
}
