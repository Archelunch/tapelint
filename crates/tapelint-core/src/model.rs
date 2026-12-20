use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// 1-based source location for a schema or field declaration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceSpan {
    pub file: Option<String>,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LintSeverity {
    Error,
    Warning,
    Info,
}

impl LintSeverity {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }

    pub fn sarif_level(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "note",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum FieldRole {
    Auxiliary,
    Target,
    #[default]
    Unknown,
}

/// Normalized representation of one output schema field in exact declaration order.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaField {
    pub name: String,
    pub type_expr: String,
    pub description: String,
    pub role: FieldRole,
    pub position: usize,
    pub constraints: IndexMap<String, serde_json::Value>,
    pub children: Vec<SchemaField>,
    pub nested_is_array: bool,
    pub span: Option<SourceSpan>,
}

impl SchemaField {
    pub fn new(name: impl Into<String>, type_expr: impl Into<String>, position: usize) -> Self {
        let name = name.into();
        let type_expr = type_expr.into();
        let role = infer_role(&name, None, &type_expr);
        Self {
            name,
            type_expr,
            description: String::new(),
            role,
            position,
            constraints: IndexMap::new(),
            children: Vec::new(),
            nested_is_array: false,
            span: None,
        }
    }
}

/// Normalized LLM output schema contract (fields in declaration order + optional prompt instructions).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaDocument {
    pub name: String,
    pub fields: Vec<SchemaField>,
    pub instructions: String,
    pub file: Option<String>,
    pub span: Option<SourceSpan>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw_json_schema: Option<serde_json::Value>,
}

impl SchemaDocument {
    pub fn new(name: impl Into<String>, fields: Vec<SchemaField>) -> Self {
        Self {
            name: name.into(),
            fields,
            instructions: String::new(),
            file: None,
            span: None,
            raw_json_schema: None,
        }
    }
}

/// One deterministic static finding produced by `tapelint-core`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LintIssue {
    pub rule_id: String,
    pub rule_name: String,
    pub severity: LintSeverity,
    pub file: Option<String>,
    pub line: Option<usize>,
    pub col: Option<usize>,
    pub field_path: Option<String>,
    pub message: String,
    pub suggestion: String,
    pub penalty: f64,
}

/// Aggregated lint outcome for a single `SchemaDocument`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LintReport {
    pub schema_name: String,
    pub file: Option<String>,
    pub issues: Vec<LintIssue>,
}

impl LintReport {
    pub fn error_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == LintSeverity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == LintSeverity::Warning)
            .count()
    }

    pub fn info_count(&self) -> usize {
        self.issues
            .iter()
            .filter(|i| i.severity == LintSeverity::Info)
            .count()
    }

    pub fn passed(&self, strict: bool) -> bool {
        if strict {
            self.error_count() == 0 && self.warning_count() == 0
        } else {
            self.error_count() == 0
        }
    }

    pub fn score(&self) -> f64 {
        -self.issues.iter().map(|i| i.penalty).sum::<f64>()
    }
}

const AUX_EXACT_NAMES: &[&str] = &[
    "reason",
    "reasoning",
    "rationale",
    "thought",
    "thoughts",
    "scratchpad",
    "chain_of_thought",
    "cot",
    "explanation",
    "trace",
    "steps",
    "step_by_step",
    "derivation",
    "working",
    "verification",
    "self_check",
    "analysis",
];

const BUSINESS_SUFFIXES: &[&str] = &[
    "id",
    "ids",
    "number",
    "num",
    "no",
    "date",
    "time",
    "timestamp",
    "hours",
    "amount",
    "total",
    "price",
    "cost",
    "rate",
    "code",
    "url",
    "email",
    "phone",
    "name",
];

const TARGET_HINTS: &[&str] = &[
    "answer",
    "answers",
    "label",
    "labels",
    "category",
    "class",
    "classification",
    "prediction",
    "verdict",
    "decision",
    "response",
    "output",
    "result",
    "results",
    "final",
];

/// Split `snake_case`, `kebab-case`, and `camelCase`/`PascalCase` identifiers into lowercase tokens.
pub fn tokenize_identifier(name: &str) -> Vec<String> {
    let chars: Vec<char> = name.chars().collect();
    let mut spaced = String::with_capacity(name.len() + 8);
    for i in 0..chars.len() {
        let c = chars[i];
        if i > 0 {
            let prev = chars[i - 1];
            let next = chars.get(i + 1).copied();
            let boundary = ((prev.is_ascii_lowercase() || prev.is_ascii_digit())
                && c.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && c.is_ascii_uppercase()
                    && next.is_some_and(|n| n.is_ascii_lowercase()));
            if boundary {
                spaced.push(' ');
            }
        }
        if c.is_ascii_alphanumeric() {
            spaced.push(c.to_ascii_lowercase());
        } else {
            spaced.push(' ');
        }
    }
    spaced.split_whitespace().map(ToString::to_string).collect()
}

pub fn norm_key(name: &str) -> String {
    if !name.starts_with('_')
        && !name.ends_with('_')
        && !name.contains("__")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return name.to_owned();
    }
    tokenize_identifier(name).join("_")
}

/// Infer field role (`auxiliary`, `target`, `unknown`) without misclassifying business DTO fields.
pub fn infer_role(name: &str, explicit_role: Option<&str>, _type_expr: &str) -> FieldRole {
    if let Some(exp) = explicit_role {
        match exp.trim().to_ascii_lowercase().as_str() {
            "auxiliary" => return FieldRole::Auxiliary,
            "target" => return FieldRole::Target,
            "unknown" => return FieldRole::Unknown,
            _ => {}
        }
    }

    let tokens = tokenize_identifier(name);
    let low = tokens.join("_");

    if AUX_EXACT_NAMES.contains(&low.as_str()) {
        return FieldRole::Auxiliary;
    }

    // Never classify scalar business IDs/numbers/dates/hours as reasoning auxiliaries.
    if let Some(last) = tokens.last()
        && BUSINESS_SUFFIXES.contains(&last.as_str())
    {
        return if tokens.iter().any(|t| TARGET_HINTS.contains(&t.as_str())) {
            FieldRole::Target
        } else {
            FieldRole::Unknown
        };
    }

    if tokens.iter().any(|t| {
        matches!(
            t.as_str(),
            "reasoning" | "scratchpad" | "rationale" | "cot" | "derivation"
        )
    }) {
        return FieldRole::Auxiliary;
    }

    if tokens.iter().any(|t| TARGET_HINTS.contains(&t.as_str())) {
        return FieldRole::Target;
    }

    FieldRole::Unknown
}
