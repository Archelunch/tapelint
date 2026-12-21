//! Zero-code-execution Rust AST parsers for JSON Schema, Python, and TypeScript/JavaScript.

mod fix;
pub use fix::{SourceFix, fix_source, fix_source_at};
pub mod json_schema;
pub mod python;
pub mod span;
pub mod typescript;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tapelint_core::SchemaDocument;
use thiserror::Error;

pub use json_schema::parse_json_schema_str;
pub use python::parse_python_str;
pub use typescript::parse_typescript_str;

// A short chain of types with two references per level can expand exponentially.
struct Expansion {
    remaining: usize,
    helpers: HashSet<String>,
}

impl Expansion {
    fn new() -> Self {
        Self {
            remaining: 50_000,
            helpers: HashSet::new(),
        }
    }

    fn reserve(&mut self, count: usize, depth: usize) -> Option<()> {
        if depth >= 64 {
            return None;
        }
        self.remaining = self.remaining.checked_sub(count)?;
        Some(())
    }

    fn roots(self, mut docs: Vec<SchemaDocument>) -> Vec<SchemaDocument> {
        if docs.iter().any(|doc| !self.helpers.contains(&doc.name)) {
            docs.retain(|doc| !self.helpers.contains(&doc.name));
        }
        docs
    }
}

#[derive(Debug, Error)]
pub enum ParseError {
    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("JSON parse error in {file}: {message}")]
    Json { file: String, message: String },
    #[error("Python parse error in {file}: {message}")]
    Python { file: String, message: String },
    #[error("TypeScript/JavaScript parse error in {file}: {message}")]
    TypeScript { file: String, message: String },
    #[error("unsupported file extension for {0}")]
    UnsupportedExtension(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceKind {
    Json,
    Python,
    TypeScript,
}

impl SourceKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "json" => Some(Self::Json),
            "py" | "pyi" => Some(Self::Python),
            "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => Some(Self::TypeScript),
            _ => None,
        }
    }
}

/// Parse a schema file from disk without executing any user code.
pub fn parse_file(
    path: &Path,
    extra_instructions: &str,
) -> Result<Vec<SchemaDocument>, ParseError> {
    let content = std::fs::read_to_string(path).map_err(|source| ParseError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    parse_source(path, &content, extra_instructions)
}

pub fn parse_source(
    path: &Path,
    content: &str,
    extra_instructions: &str,
) -> Result<Vec<SchemaDocument>, ParseError> {
    let kind = SourceKind::from_path(path)
        .ok_or_else(|| ParseError::UnsupportedExtension(path.to_path_buf()))?;
    let file_str = path.to_string_lossy();
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Schema");
    match kind {
        SourceKind::Json => {
            parse_json_schema_str(content, Some(&file_str), stem, extra_instructions)
        }
        SourceKind::Python => parse_python_str(content, Some(&file_str), extra_instructions),
        SourceKind::TypeScript => {
            parse_typescript_str(content, Some(&file_str), extra_instructions)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tapelint_core::lint_document;

    #[test]
    fn python_pydantic_nested_alphabetical_caught_with_line_numbers() {
        let src = r#"
from pydantic import BaseModel, Field

class LedgerStep(BaseModel):
    after: int
    before: int
    delta: int
    op: str
    rule: str
    step: int

class LedgerResponse(BaseModel):
    """Apply policy rules strictly."""
    final_answer: int
    steps: list[LedgerStep]
"#;
        let docs = parse_python_str(src, Some("ledger.py"), "").expect("python parses");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].name, "LedgerResponse");
        assert_eq!(docs[0].fields.len(), 2);
        assert_eq!(docs[0].fields[1].children.len(), 6);
        assert!(docs[0].fields[0].span.as_ref().unwrap().line > 10);

        let report = lint_document(&docs[0]);
        assert!(report.passed(false));
        assert!(report.warning_count() >= 2);
        assert!(report.issues.iter().any(|i| i.rule_id == "TL001"));
    }

    #[test]
    fn python_dspy_signature_respects_output_field_order() {
        let src = r#"
import dspy

class PolicySolver(dspy.Signature):
    """Solve policy arithmetic."""
    prompt: str = dspy.InputField(desc="Transaction table")
    final_answer: int = dspy.OutputField(desc="Final balance")
    reasoning: str = dspy.OutputField(desc="Step by step derivation")
"#;
        let docs = parse_python_str(src, Some("sig.py"), "").expect("dspy parses");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].fields.len(), 2);
        assert_eq!(docs[0].fields[0].name, "final_answer");
        assert_eq!(docs[0].fields[1].name, "reasoning");

        let report = lint_document(&docs[0]);
        assert!(report.issues.iter().any(|i| i.rule_id == "TL004"));
    }

    #[test]
    fn typescript_zod_nested_and_constraints_caught() {
        let src = r#"
import { z } from "zod";

const StepSchema = z.object({
  step: z.number().int(),
  lhs: z.number(),
  op: z.string(),
  result: z.number(),
  rhs: z.number(),
  rationale: z.string().max(40).describe("Brief note"),
});

export const LedgerSchema = z.object({
  steps: z.array(StepSchema),
  final_answer: z.number(),
});
"#;
        let docs = parse_typescript_str(src, Some("ledger.ts"), "").expect("ts parses");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].name, "LedgerSchema");
        let report = lint_document(&docs[0]);
        assert!(
            report.issues.iter().any(|i| i.rule_id == "TL002"),
            "expected TL002 in {:?}",
            report.issues
        );
        assert!(
            report.issues.iter().any(|i| i.rule_id == "TL009"),
            "expected TL009 in {:?}",
            report.issues
        );
    }

    #[test]
    fn typescript_ax_signature_parsed() {
        let src = r#"
import { ax } from "@ax-llm/ax";

export const solver = ax('question:string -> final_answer:number "Result", steps:string[] "Trace"');
"#;
        let docs = parse_typescript_str(src, Some("ax_sig.ts"), "").expect("ax parses");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].fields[0].name, "final_answer");
        assert_eq!(docs[0].fields[1].name, "steps");
        let report = lint_document(&docs[0]);
        assert!(report.issues.iter().any(|i| i.rule_id == "TL004"));
    }

    #[test]
    fn json_schema_with_refs_and_spans() {
        let src = r##"{
  "title": "InvoiceExtraction",
  "type": "object",
  "properties": {
    "check_number": { "type": "string" },
    "plan_id": { "type": "string" },
    "work_hours": { "type": "number" },
    "customer_notes": { "type": "string" },
    "billing_address": { "$ref": "#/$defs/Address" },
    "line_items": { "type": "array", "items": { "$ref": "#/$defs/LineItem" } }
  },
  "$defs": {
    "Address": {
      "type": "object",
      "properties": {
        "city": { "type": "string" },
        "country": { "type": "string" },
        "postal_code": { "type": "string" },
        "street": { "type": "string" }
      }
    },
    "LineItem": {
      "type": "object",
      "properties": {
        "description": { "type": "string" },
        "quantity": { "type": "integer" },
        "sku": { "type": "string" },
        "unit_price": { "type": "number" }
      }
    }
  }
}"##;
        let docs =
            parse_json_schema_str(src, Some("invoice.json"), "Invoice", "").expect("json parses");
        assert_eq!(docs.len(), 1);
        let report = lint_document(&docs[0]);
        assert_eq!(report.error_count(), 0);
        assert_eq!(report.warning_count(), 0);
    }
}
