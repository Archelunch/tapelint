use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::config::TapelintConfig;
use crate::model::{
    FieldRole, LintIssue, LintReport, LintSeverity, SchemaDocument, SchemaField, SourceSpan,
    norm_key, tokenize_identifier,
};

/// Metadata for every static lint rule, used in SARIF and documentation.
#[derive(Debug, Clone, Copy)]
pub struct RuleMeta {
    pub id: &'static str,
    pub name: &'static str,
    pub default_severity: LintSeverity,
    pub short_description: &'static str,
    pub help_text: &'static str,
}

pub const ALL_RULES: &[RuleMeta] = &[
    RuleMeta {
        id: "TL001",
        name: "L1_ALPHABETICAL_ORDER",
        default_severity: LintSeverity::Error,
        short_description: "Alphabetical key sorting inverts causal computation order",
        help_text: "A multi-field computation or decision object has keys in strict alphabetical order that emit outputs before inputs/operands. Reorder keys causally (inputs/operands before outputs) and ensure serializers/routers preserve key order.",
    },
    RuleMeta {
        id: "TL002",
        name: "L1_NESTED_CAUSAL_ORDER",
        default_severity: LintSeverity::Error,
        short_description: "Nested object declares output key before input/operand key",
        help_text: "The output appears before the fields it depends on. Move the inputs earlier.",
    },
    RuleMeta {
        id: "TL003",
        name: "L1_NESTED_POSTHOC_JUSTIFICATION",
        default_severity: LintSeverity::Info,
        short_description: "Nested justification/rule field appears after computed fields",
        help_text: "Advisory check: move rule/reason/rationale earlier only when it selects a conditional branch used by the computed field. For unconditional arithmetic, post-hoc rationale can remain last.",
    },
    RuleMeta {
        id: "TL004",
        name: "L1_ORDER_HAZARD",
        default_severity: LintSeverity::Warning,
        short_description: "Top-level auxiliary reasoning field declared after target field",
        help_text: "Place the supporting fields before the answer if the decoder follows declaration order.",
    },
    RuleMeta {
        id: "TL005",
        name: "L2_CONCLUSION_COLLAPSE",
        default_severity: LintSeverity::Error,
        short_description: "Auxiliary step collapses derivation into a bare scalar or conclusion",
        help_text: "Use textual/structured derivation entries that carry explicit operands rather than scalar or conclusion-only intermediate fields.",
    },
    RuleMeta {
        id: "TL006",
        name: "L3_OPERAND_OMISSION",
        default_severity: LintSeverity::Warning,
        short_description: "Reasoning field asks for terse output without naming required operands",
        help_text: "Specify which operands each step must include.",
    },
    RuleMeta {
        id: "TL007",
        name: "L5_UNBOUNDED_LOOP",
        default_severity: LintSeverity::Error,
        short_description: "Field description specifies unbounded fixpoint iteration",
        help_text: "Bound iteration explicitly (for example, one entry per input item or at most N passes) to avoid runaway token generation and truncation.",
    },
    RuleMeta {
        id: "TL008",
        name: "C1_PROMPT_SCHEMA_CONFLICT",
        default_severity: LintSeverity::Error,
        short_description: "Prompt instructions contradict schema field contract",
        help_text: "Keep commentary rules, missing-value sentinels (null vs 'none'), and evidence constraints consistent between prompt and schema.",
    },
    RuleMeta {
        id: "TL009",
        name: "C2_HARD_CONSTRAINT_ON_REASONING",
        default_severity: LintSeverity::Error,
        short_description: "Hard length/pattern constraint placed on auxiliary reasoning field",
        help_text: "Remove hard maxLength/minLength/pattern/maxItems constraints from reasoning/justification fields and express soft budgets in descriptions instead.",
    },
    RuleMeta {
        id: "TL010",
        name: "D1_DECODER_HAZARD",
        default_severity: LintSeverity::Warning,
        short_description: "Schema uses nesting or union constructs fragile in guided decoders",
        help_text: "Deep nesting (> 3), recursive $ref, multi-branch allOf, and multi-way unions can bloat or break XGrammar/Outlines constrained decoding.",
    },
];

const CONCLUSION_TOKENS: &[&str] = &[
    "final",
    "finals",
    "bitstring",
    "bitmask",
    "mask",
    "masks",
    "board",
    "boards",
    "grid",
    "row",
    "rows",
    "index",
    "indices",
    "needed",
    "required",
    "selected",
    "answer",
    "answers",
    "result",
    "results",
    "solution",
    "summary",
    "totals",
    "counts",
    "skipped",
    "table",
    "matrix",
    "vector",
    "vectors",
    "map",
    "mapping",
    "assignments",
    "assignment",
];

const SCALAR_COLLAPSE_TYPES: &[&str] = &[
    "int",
    "integer",
    "list[int]",
    "bool",
    "boolean",
    "float",
    "number",
];

const HARD_REASONING_CONSTRAINTS: &[&str] = &["maxLength", "minLength", "pattern", "maxItems"];

const BUSINESS_FIELD_SUFFIXES: &[&str] = &[
    "id",
    "ids",
    "number",
    "num",
    "no",
    "date",
    "time",
    "timestamp",
    "hours",
    "price",
    "cost",
    "rate",
    "code",
    "url",
    "email",
    "phone",
    "name",
    "notes",
    "note",
    "memo",
    "comment",
    "description",
];

const JUSTIFICATION_EXACT_NAMES: &[&str] = &[
    "rule",
    "rules",
    "applied_rule",
    "rule_applied",
    "policy_rule",
    "policy",
    "reason",
    "reasons",
    "reasoning",
    "rationale",
    "explanation",
    "justification",
    "why",
    "derivation",
    "condition",
    "thought",
    "thoughts",
    "scratchpad",
    "trace",
    "chain_of_thought",
    "cot",
    "analysis",
    "verification",
];

const JUSTIFICATION_SUFFIXES: &[&str] = &[
    "rule",
    "reason",
    "reasoning",
    "rationale",
    "explanation",
    "justification",
    "derivation",
];

const COMPUTED_STEP_NAMES: &[&str] = &[
    "op",
    "operator",
    "operation",
    "delta",
    "diff",
    "change",
    "after",
    "next",
    "new_value",
    "updated",
    "result",
    "output",
    "computed",
    "final_answer",
    "answer",
    "net",
    "net_delta",
    "balance",
    "new_balance",
    "score",
    "value",
    "penalty",
    "penalty_amount",
    "adjusted_dose",
    "adjusted_dose_mg",
];

const DECISION_STEP_NAMES: &[&str] = &[
    "decision",
    "verdict",
    "action",
    "action_taken",
    "outcome",
    "label",
    "prediction",
    "category",
    "classification",
    "approved",
    "is_approved",
    "eligible",
    "is_eligible",
    "valid",
    "is_valid",
    "passed",
    "selected",
    "conclusion",
    "status",
    "safe_to_administer",
    "contraindicated",
    "breach_detected",
    "is_breach",
    "sla_breach",
    "dosing_verdict",
    "firewall_action",
    "allow",
    "allowed",
];

const INPUT_OR_INDEX_NAMES: &[&str] = &[
    "step",
    "step_id",
    "step_num",
    "step_number",
    "index",
    "idx",
    "id",
    "event",
    "event_id",
    "before",
    "prev",
    "previous",
    "initial",
    "lhs",
    "rhs",
    "operand",
    "operands",
    "input",
    "inputs",
    "source",
    "item",
    "dose",
    "dosage",
    "patient_weight",
    "patient_weight_kg",
    "weight_kg",
    "renal_clearance",
    "creatinine_clearance",
    "egfr",
    "measured_value",
    "observed_value",
    "threshold",
    "sla_threshold",
    "limit",
    "condition",
    "conditions",
    "premise",
    "evidence",
];

const STEP_CONTAINER_TOKENS: &[&str] = &[
    "step",
    "steps",
    "trace",
    "audit",
    "calc",
    "calcs",
    "derivation",
    "reasoning",
    "decision",
    "decisions",
    "check",
    "checks",
    "policy",
    "ledger",
    "dosing",
    "sla",
    "firewall",
    "rule",
    "rules",
];

/// Built-in `(input_keys, output_keys)` causal pairs. Emitting any output key before any input key
/// in the same object is a causal inversion.
pub const BUILTIN_CAUSAL_PAIRS: &[(&[&str], &[&str])] = &[
    (
        &[
            "before",
            "prev",
            "previous",
            "initial",
            "old_value",
            "start_balance",
            "initial_value",
        ],
        &[
            "after",
            "next",
            "new_value",
            "updated",
            "end_balance",
            "final_value",
        ],
    ),
    (
        &["lhs", "rhs", "operand", "operands"],
        &["result", "output", "value", "answer", "computed"],
    ),
    (
        &["op", "operator", "operation"],
        &["after", "result", "output"],
    ),
    (
        &["delta", "change", "net_delta"],
        &["after", "new_balance", "end_balance"],
    ),
    (
        &[
            "input",
            "inputs",
            "premise",
            "evidence",
            "condition",
            "conditions",
        ],
        &[
            "output",
            "outputs",
            "result",
            "verdict",
            "conclusion",
            "decision",
            "action",
            "action_taken",
            "firewall_action",
            "final_answer",
        ],
    ),
    (
        &[
            "dose",
            "dosage",
            "patient_weight",
            "patient_weight_kg",
            "weight_kg",
            "renal_clearance",
            "creatinine_clearance",
            "egfr",
        ],
        &[
            "safe_to_administer",
            "adjusted_dose",
            "adjusted_dose_mg",
            "contraindicated",
            "dosing_verdict",
        ],
    ),
    (
        &[
            "measured_value",
            "observed_value",
            "threshold",
            "sla_threshold",
            "limit",
        ],
        &[
            "breach_detected",
            "is_breach",
            "sla_breach",
            "penalty",
            "penalty_amount",
        ],
    ),
    (
        &[
            "steps",
            "calc_steps",
            "arithmetic_steps",
            "policy_steps",
            "reasoning",
            "rationale",
            "derivation",
            "trace",
            "thought",
            "thoughts",
            "scratchpad",
            "chain_of_thought",
            "cot",
            "working",
        ],
        &[
            "final_answer",
            "answer",
            "final_result",
            "final_total",
            "final_balance",
            "verdict",
            "decision",
            "prediction",
            "conclusion",
        ],
    ),
];

static DERIVATION_CUES_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:->|=>|\||\b(?:before|after|because|therefore|step\s+by\s+step|one\s+(?:line|entry|step)\s+per|for\s+each\s+(?:event|edge|step|tool|clue|item|node)|relax|settle|recheck|re-check|verify|audit|trace|derive|deduce|subtract|add|equals?)\b)",
    )
    .expect("valid regex")
});

static BARE_CONCLUSION_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:only\s+(?:the\s+)?(?:names?|ids?|numbers?|values?|counts?|final|list)|bare\s+list|without\s+(?:explanation|reasoning|details|steps)|no\s+(?:explanation|reasoning|work|steps|branches|eliminations|prose)|just\s+(?:the\s+)?(?:final|names?|ids?|counts?|answers?)|comma[- ]separated\s+(?:list|names?|ids?)|solve\s+internally|compute\s+(?:internally|mentally)|only\s+materialize\s+state)\b",
    )
    .expect("valid regex")
});

static TERSE_CUE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:\b(?:keep\s+\w+\s+(?:concise|brief|short)|one\s+short\s+(?:free[- ]?form\s+)?paragraph|concise\s+brief|brief\s+summary|concise\s+(?:summary|explanation))\b|each\s*(?:<=|≤|under|at\s+most)\s*[1-9]\b\s*words?)",
    )
    .expect("valid regex")
});

static OPERAND_CUE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)(?:->|=>|\||\b(?:before|after|operand|operands|requires?|produces?|weight|dist|distance|cost|count|delta|change|from|to|quote|verbatim|span|source|edge|clue|because)\b)",
    )
    .expect("valid regex")
});

static UNBOUNDED_LOOP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?is)(?:\buntil\b.{0,40}\b(?:no\s+change|nothing\s+changes?|stable|converg\w*|fixed\s*point|no\s+more\s+(?:updates?|changes?|eliminations?)|exhausted)\b|\brepeat\s+indefinitely\b|\bkeep\s+(?:cycling|repeating)\s+until\b|\bloop\s+until\b|\bwhile\s+[A-Za-z_]\w*\s+(?:is\s+(?:not\s+empty|nonempty)|contains|remains|has)\b|\bfor\s+[a-z]\s*=\s*0\s*,\s*1\s*,\s*\.\.\.|\brepeatedly\s+(?:add|apply|scan|update|check)\b)",
    )
    .expect("valid regex")
});

static NO_COMMENTARY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:no\s+(?:commentary|prose|explanation|markdown|extra\s+text)|only\s+(?:a\s+single\s+)?json|bare\s+(?:json|yaml|data)|strict\s+json)\b",
    )
    .expect("valid regex")
});

static ALLOW_COMMENTARY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:optional\s+commentary|may\s+include\s+(?:prose|commentary|explanation)|markdown\s+(?:fenced?|block)|free[- ]?form\s+commentary)\b",
    )
    .expect("valid regex")
});

static NULL_STR_NONE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)(?:use|emit|write|return)\s+['"]none['"]"#).expect("valid regex")
});

static NULL_JSON_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:json\s+null|use\s+null|emit\s+null|null\s+when\s+absent)\b")
        .expect("valid regex")
});

static EVIDENCE_ONLY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:only\s+(?:from|using)\s+(?:the\s+)?(?:provided|given)\s+(?:context|text|passages?|evidence)|do\s+not\s+use\s+(?:external|prior|world)\s+knowledge)\b",
    )
    .expect("valid regex")
});

static EXTERNAL_KNOWLEDGE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:prior\s+knowledge|world\s+knowledge|general\s+knowledge|internal\s+knowledge)\b",
    )
    .expect("valid regex")
});

pub(crate) fn is_justification_field(field: &SchemaField) -> bool {
    let norm = norm_key(&field.name);
    if JUSTIFICATION_EXACT_NAMES.contains(&norm.as_str()) {
        return true;
    }
    let tokens = tokenize_identifier(&field.name);
    let Some(last) = tokens.last() else {
        return false;
    };
    if BUSINESS_FIELD_SUFFIXES.contains(&last.as_str()) {
        return false;
    }
    JUSTIFICATION_SUFFIXES.contains(&last.as_str())
}

pub(crate) fn is_computed_or_decision_field(field: &SchemaField) -> bool {
    let norm = norm_key(&field.name);
    if INPUT_OR_INDEX_NAMES.contains(&norm.as_str()) || is_justification_field(field) {
        return false;
    }
    if COMPUTED_STEP_NAMES.contains(&norm.as_str()) || DECISION_STEP_NAMES.contains(&norm.as_str())
    {
        return true;
    }
    let tokens = tokenize_identifier(&field.name);
    let Some(last) = tokens.last() else {
        return false;
    };
    if BUSINESS_FIELD_SUFFIXES.contains(&last.as_str()) {
        return false;
    }
    matches!(
        last.as_str(),
        "after" | "delta" | "result" | "output" | "decision" | "verdict" | "answer" | "score"
    )
}

fn iter_nested_fields<'a>(
    fields: &'a [SchemaField],
    prefix: &str,
) -> Vec<(String, &'a SchemaField)> {
    let mut out = Vec::new();
    for f in fields {
        let path = if prefix.is_empty() {
            f.name.clone()
        } else {
            format!("{prefix}.{}", f.name)
        };
        if !prefix.is_empty() {
            out.push((path.clone(), f));
        }
        if !f.children.is_empty() {
            let child_prefix = if f.nested_is_array {
                format!("{path}[]")
            } else {
                path
            };
            out.extend(iter_nested_fields(&f.children, &child_prefix));
        }
    }
    out
}

fn iter_nested_objects<'a>(
    fields: &'a [SchemaField],
    prefix: &str,
) -> Vec<(String, &'a SchemaField, &'a [SchemaField])> {
    let mut out = Vec::new();
    for f in fields {
        let path = if prefix.is_empty() {
            f.name.clone()
        } else {
            format!("{prefix}.{}", f.name)
        };
        if !f.children.is_empty() {
            let obj_path = if f.nested_is_array {
                format!("{path}[]")
            } else {
                path
            };
            out.push((obj_path.clone(), f, f.children.as_slice()));
            out.extend(iter_nested_objects(&f.children, &obj_path));
        }
    }
    out
}

pub(crate) fn collect_causal_pairs(
    config: &TapelintConfig,
) -> Vec<(HashSet<String>, HashSet<String>)> {
    let mut pairs: Vec<(HashSet<String>, HashSet<String>)> = BUILTIN_CAUSAL_PAIRS
        .iter()
        .map(|(ins, outs)| {
            (
                ins.iter().map(|s| (*s).to_string()).collect(),
                outs.iter().map(|s| (*s).to_string()).collect(),
            )
        })
        .collect();
    for custom in &config.causal_pairs {
        let ins: HashSet<String> = custom.inputs.iter().map(|s| norm_key(s)).collect();
        let outs: HashSet<String> = custom.outputs.iter().map(|s| norm_key(s)).collect();
        if !ins.is_empty() && !outs.is_empty() {
            pairs.push((ins, outs));
        }
    }
    pairs
}

/// Return `(output_field_name, input_field_name, output_span)` triples where output precedes input.
pub(crate) fn find_causal_inversions(
    fields: &[SchemaField],
    pairs: &[(HashSet<String>, HashSet<String>)],
) -> Vec<(String, String, Option<SourceSpan>)> {
    let mut positions: HashMap<String, (usize, &SchemaField)> = HashMap::new();
    for (idx, f) in fields.iter().enumerate() {
        positions.insert(norm_key(&f.name), (idx, f));
    }

    let mut inversions = Vec::new();
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for (in_keys, out_keys) in pairs {
        let present_in: Vec<(usize, &SchemaField)> = in_keys
            .iter()
            .filter_map(|k| positions.get(k).copied())
            .collect();
        let present_out: Vec<(usize, &SchemaField)> = out_keys
            .iter()
            .filter_map(|k| positions.get(k).copied())
            .collect();
        for &(out_pos, out_field) in &present_out {
            for &(in_pos, in_field) in &present_in {
                if out_pos < in_pos {
                    let key = (out_field.name.clone(), in_field.name.clone());
                    if seen.insert(key.clone()) {
                        inversions.push((key.0, key.1, out_field.span.clone()));
                    }
                }
            }
        }
    }
    inversions
}

pub(crate) fn is_computation_or_decision_object(
    parent_field: Option<&SchemaField>,
    fields: &[SchemaField],
    pairs: &[(HashSet<String>, HashSet<String>)],
) -> bool {
    if let Some(pf) = parent_field
        && pf.role == FieldRole::Auxiliary
    {
        return true;
    }
    let norm_names: HashSet<String> = fields.iter().map(|f| norm_key(&f.name)).collect();
    for (in_keys, out_keys) in pairs {
        if !norm_names.is_disjoint(in_keys) && !norm_names.is_disjoint(out_keys) {
            return true;
        }
    }
    let has_computed = fields.iter().any(is_computed_or_decision_field);
    let has_just = fields.iter().any(is_justification_field);
    let has_input = fields
        .iter()
        .any(|f| INPUT_OR_INDEX_NAMES.contains(&norm_key(&f.name).as_str()));
    if has_computed && (has_just || has_input) {
        return true;
    }
    if let Some(pf) = parent_field {
        let parent_tokens = tokenize_identifier(&pf.name);
        if parent_tokens
            .iter()
            .any(|t| STEP_CONTAINER_TOKENS.contains(&t.as_str()))
            && (has_computed || has_just)
        {
            return true;
        }
    }
    false
}

pub(crate) fn is_strictly_alphabetical(fields: &[SchemaField]) -> bool {
    if fields.len() < 2 {
        return false;
    }
    let names: Vec<String> = fields.iter().map(|f| f.name.to_ascii_lowercase()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    let unique: HashSet<&String> = names.iter().collect();
    names == sorted && unique.len() == names.len()
}

#[allow(clippy::too_many_arguments)]
fn make_issue(
    doc: &SchemaDocument,
    span: Option<&SourceSpan>,
    rule_id: &str,
    rule_name: &str,
    severity: LintSeverity,
    field_path: Option<String>,
    message: String,
    suggestion: String,
    penalty: f64,
) -> LintIssue {
    let effective_span = span.or(doc.span.as_ref());
    let file = effective_span
        .and_then(|s| s.file.clone())
        .or_else(|| doc.file.clone());
    let line = effective_span.map(|s| s.line);
    let col = effective_span.map(|s| s.col);
    LintIssue {
        rule_id: rule_id.to_string(),
        rule_name: rule_name.to_string(),
        severity,
        file,
        line,
        col,
        field_path,
        message,
        suggestion,
        penalty,
    }
}

fn check_tl004_order_hazard(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    let mut first_target: Option<&SchemaField> = None;
    for f in &doc.fields {
        if f.role == FieldRole::Target && first_target.is_none() {
            first_target = Some(f);
        } else if f.role == FieldRole::Auxiliary
            && let Some(target) = first_target
        {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL004",
                "L1_ORDER_HAZARD",
                LintSeverity::Warning,
                Some(f.name.clone()),
                format!(
                    "Auxiliary reasoning field '{}' is declared after target field '{}'.",
                    f.name, target.name
                ),
                "Move the supporting fields before the answer and test the result on your model.".to_string(),
                1.0,
            ));
        }
    }
    issues
}

fn check_tl001_tl002_tl003_causal_order(
    doc: &SchemaDocument,
    pairs: &[(HashSet<String>, HashSet<String>)],
) -> Vec<LintIssue> {
    let mut issues = Vec::new();

    // 1. Top-level alphabetical-order smell on multi-field computation/decision schemas
    let top_inversions = find_causal_inversions(&doc.fields, pairs);
    if is_strictly_alphabetical(&doc.fields) && !top_inversions.is_empty() {
        let is_simple_two_field_answer_reasoning = doc.fields.len() == 2
            && norm_key(&doc.fields[0].name) == "answer"
            && !doc.fields[1].type_expr.starts_with("list")
            && matches!(
                norm_key(&doc.fields[1].name).as_str(),
                "reasoning" | "reason" | "rationale" | "explanation"
            );
        if !is_simple_two_field_answer_reasoning {
            let (out_k, in_k, span) = &top_inversions[0];
            let names: Vec<&str> = doc.fields.iter().map(|f| f.name.as_str()).collect();
            issues.push(make_issue(
                doc,
                span.as_ref(),
                "TL001",
                "L1_ALPHABETICAL_ORDER",
                LintSeverity::Error,
                None,
                format!(
                    "Top-level keys {names:?} are sorted alphabetically, placing output '{out_k}' before '{in_k}'."
                ),
                "Declare input and derivation keys before output keys (for example, 'steps' before 'final_answer') and verify your serializer and API router preserve wire key order.".to_string(),
                2.0,
            ));
        }
    }

    // 2. Recursive nested objects and array-item objects
    for (obj_path, parent_field, children) in iter_nested_objects(&doc.fields, "") {
        if children.len() < 2 {
            continue;
        }
        if !is_computation_or_decision_object(Some(parent_field), children, pairs) {
            continue;
        }

        let inversions = find_causal_inversions(children, pairs);
        let mut posthoc_justifications: Vec<(&SchemaField, Vec<String>)> = Vec::new();
        let mut seen_computed: Vec<String> = Vec::new();
        for child in children {
            if is_justification_field(child) {
                if !seen_computed.is_empty() {
                    posthoc_justifications.push((child, seen_computed.clone()));
                }
            } else if is_computed_or_decision_field(child) {
                seen_computed.push(child.name.clone());
            }
        }

        let is_alpha = is_strictly_alphabetical(children);
        let has_causal_inversion = !inversions.is_empty() || !posthoc_justifications.is_empty();

        if is_alpha && has_causal_inversion && (children.len() >= 3 || !inversions.is_empty()) {
            let (detail, span) = if let Some((out_k, in_k, sp)) = inversions.first() {
                (
                    format!("output '{out_k}' precedes input/step key '{in_k}'"),
                    sp.as_ref().or(parent_field.span.as_ref()),
                )
            } else {
                let (j_field, comp) = &posthoc_justifications[0];
                (
                    format!(
                        "computed field(s) {comp:?} precede justification '{}'",
                        j_field.name
                    ),
                    j_field.span.as_ref().or(parent_field.span.as_ref()),
                )
            };
            let names: Vec<&str> = children.iter().map(|c| c.name.as_str()).collect();
            issues.push(make_issue(
                doc,
                span,
                "TL001",
                "L1_ALPHABETICAL_ORDER",
                LintSeverity::Error,
                Some(obj_path.clone()),
                format!(
                    "Nested object '{obj_path}' has keys {names:?} in strict alphabetical order where {detail}."
                ),
                "Declare the inputs and operation before their result.".to_string(),
                2.0,
            ));
        } else if let Some((out_k, in_k, span)) = inversions.first() {
            issues.push(make_issue(
                doc,
                span.as_ref().or(parent_field.span.as_ref()),
                "TL002",
                "L1_NESTED_CAUSAL_ORDER",
                LintSeverity::Error,
                Some(format!("{obj_path}.{out_k}")),
                format!(
                    "Nested object '{obj_path}' declares output key '{out_k}' before input/operand key '{in_k}'."
                ),
                format!(
                    "Move '{in_k}' before '{out_k}' inside '{obj_path}' so autoregressive decoding emits operands before the computed result."
                ),
                2.0,
            ));
        }

        for (j_field, comp_fields) in posthoc_justifications {
            issues.push(make_issue(
                doc,
                j_field.span.as_ref().or(parent_field.span.as_ref()),
                "TL003",
                "L1_NESTED_POSTHOC_JUSTIFICATION",
                LintSeverity::Info,
                Some(format!("{obj_path}.{}", j_field.name)),
                format!(
                    "Nested justification field '{obj_path}.{}' is declared after computed/decision field(s) {}.",
                    j_field.name,
                    comp_fields.join(", ")
                ),
                format!(
                    "Only move '{}' before '{}' if it selects a conditional rule or branch used by the computed field; for unconditional arithmetic, post-hoc rationale can remain last.",
                    j_field.name, comp_fields[0]
                ),
                0.5,
            ));
        }
    }

    issues
}

fn check_tl005_conclusion_collapse(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    for f in &doc.fields {
        if f.role != FieldRole::Auxiliary {
            continue;
        }
        let tokens: HashSet<String> = tokenize_identifier(&f.name).into_iter().collect();
        let desc = &f.description;
        let has_derivation = DERIVATION_CUES_RE.is_match(desc);

        if SCALAR_COLLAPSE_TYPES.contains(&f.type_expr.as_str()) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL005",
                "L2_CONCLUSION_COLLAPSE",
                LintSeverity::Error,
                Some(f.name.clone()),
                format!(
                    "Auxiliary step '{}' has non-textual scalar type '{}', forcing the model to emit a bare conclusion without derivation tokens.",
                    f.name, f.type_expr
                ),
                "Use 'list[str]', 'str', or a causally ordered step object carrying explicit operands per entry.".to_string(),
                2.0,
            ));
            continue;
        }

        let mut matched: Vec<&str> = CONCLUSION_TOKENS
            .iter()
            .copied()
            .filter(|tok| tokens.contains(*tok))
            .collect();
        matched.sort_unstable();
        if !matched.is_empty() && !has_derivation {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL005",
                "L2_CONCLUSION_COLLAPSE",
                LintSeverity::Error,
                Some(f.name.clone()),
                format!(
                    "Auxiliary field '{}' looks conclusion-shaped (tokens: {}) without elementary derivation cues.",
                    f.name,
                    matched.join(", ")
                ),
                "Rewrite the step to emit one elementary local inference per entry carrying explicit operands (for example, 'k. <event> | before: a | delta: d | after: b').".to_string(),
                1.5,
            ));
        } else if BARE_CONCLUSION_RE.is_match(desc) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL005",
                "L2_CONCLUSION_COLLAPSE",
                LintSeverity::Error,
                Some(f.name.clone()),
                format!(
                    "Auxiliary field '{}' asks for bare conclusions without derivation.",
                    f.name
                ),
                "Remove 'only names/ids/counts / no explanation' wording from intermediate computation fields so the model derives instead of guessing.".to_string(),
                1.5,
            ));
        }
    }
    issues
}

fn check_tl006_operand_omission(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    for f in &doc.fields {
        if f.role != FieldRole::Auxiliary {
            continue;
        }
        // Structured object arrays (like `steps: list[CalcStep]`) already specify operands via child keys.
        if !f.children.is_empty() {
            continue;
        }
        let desc = f.description.trim();
        let is_list = f.type_expr.starts_with("list");
        if is_list && desc.len() < 40 && !OPERAND_CUE_RE.is_match(desc) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL006",
                "L3_OPERAND_OMISSION",
                LintSeverity::Warning,
                Some(f.name.clone()),
                format!(
                    "List-typed reasoning field '{}' has a terse description ({} chars) with no operand/format specification.",
                    f.name,
                    desc.len()
                ),
                "Specify the exact operands each list entry must restate so compression does not break local computation.".to_string(),
                1.0,
            ));
        } else if TERSE_CUE_RE.is_match(desc) && !OPERAND_CUE_RE.is_match(desc) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL006",
                "L3_OPERAND_OMISSION",
                LintSeverity::Warning,
                Some(f.name.clone()),
                format!(
                    "Auxiliary field '{}' requests concise/brief output without specifying required operands.",
                    f.name
                ),
                "Trim non-operand prose rather than asking for generic brevity, which induces computation collapse.".to_string(),
                0.75,
            ));
        }
    }
    issues
}

fn check_tl007_unbounded_loop(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    let mut all_fields: Vec<(String, &SchemaField)> =
        doc.fields.iter().map(|f| (f.name.clone(), f)).collect();
    all_fields.extend(iter_nested_fields(&doc.fields, ""));
    for (fpath, f) in all_fields {
        if UNBOUNDED_LOOP_RE.is_match(&f.description) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL007",
                "L5_UNBOUNDED_LOOP",
                LintSeverity::Error,
                Some(fpath.clone()),
                format!(
                    "Field '{fpath}' specifies unbounded fixpoint iteration ('until no change / stable / converged')."
                ),
                "Bound iteration explicitly (for example, one entry per input item or at most N passes) to prevent runaway token truncation.".to_string(),
                2.0,
            ));
        }
    }
    issues
}

fn check_tl008_prompt_schema_conflict(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    let instr = doc.instructions.trim();
    if instr.is_empty() {
        return issues;
    }

    let instr_no_comm = NO_COMMENTARY_RE.is_match(instr);
    let instr_str_none = NULL_STR_NONE_RE.is_match(instr);
    let instr_json_null = NULL_JSON_RE.is_match(instr);
    let instr_evidence_only = EVIDENCE_ONLY_RE.is_match(instr);

    let mut all_fields: Vec<(String, &SchemaField)> =
        doc.fields.iter().map(|f| (f.name.clone(), f)).collect();
    all_fields.extend(iter_nested_fields(&doc.fields, ""));

    for (fpath, f) in all_fields {
        let desc = &f.description;
        if instr_no_comm && ALLOW_COMMENTARY_RE.is_match(desc) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL008",
                "C1_PROMPT_SCHEMA_CONFLICT",
                LintSeverity::Error,
                Some(fpath.clone()),
                format!(
                    "Prompt forbids prose/commentary, but field '{fpath}' permits commentary or markdown wrapping."
                ),
                "Align prompt and schema description into one consistent contract.".to_string(),
                2.0,
            ));
        }
        if (instr_str_none && NULL_JSON_RE.is_match(desc))
            || (instr_json_null && NULL_STR_NONE_RE.is_match(desc))
        {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL008",
                "C1_PROMPT_SCHEMA_CONFLICT",
                LintSeverity::Error,
                Some(fpath.clone()),
                format!(
                    "Null-sentinel conflict between prompt instructions and field '{fpath}' (string 'none' vs JSON null)."
                ),
                "Use one consistent missing-value convention across prompt and schema so models and parsers agree.".to_string(),
                2.0,
            ));
        }
        if instr_evidence_only && EXTERNAL_KNOWLEDGE_RE.is_match(desc) {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL008",
                "C1_PROMPT_SCHEMA_CONFLICT",
                LintSeverity::Error,
                Some(fpath.clone()),
                format!(
                    "Prompt restricts to provided evidence, but field '{fpath}' references external/prior knowledge."
                ),
                "Remove external-knowledge instructions from the field description.".to_string(),
                2.0,
            ));
        }
    }
    issues
}

fn check_tl009_hard_constraints_on_reasoning(doc: &SchemaDocument) -> Vec<LintIssue> {
    let mut issues = Vec::new();
    for f in &doc.fields {
        if f.role != FieldRole::Auxiliary {
            continue;
        }
        let mut bad_keys: Vec<&str> = HARD_REASONING_CONSTRAINTS
            .iter()
            .copied()
            .filter(|k| f.constraints.contains_key(*k))
            .collect();
        bad_keys.sort_unstable();
        if !bad_keys.is_empty() {
            issues.push(make_issue(
                doc,
                f.span.as_ref(),
                "TL009",
                "C2_HARD_CONSTRAINT_ON_REASONING",
                LintSeverity::Error,
                Some(f.name.clone()),
                format!(
                    "Auxiliary reasoning field '{}' carries hard runtime constraints ({}), which may cause truncation.",
                    f.name,
                    bad_keys.join(", ")
                ),
                "Move length bounds to soft guidance in the description and reserve hard schema constraints strictly for target contract fields.".to_string(),
                2.0,
            ));
        }
    }
    for (fpath, nf) in iter_nested_fields(&doc.fields, "") {
        if !(nf.role == FieldRole::Auxiliary || is_justification_field(nf)) {
            continue;
        }
        let mut bad_keys: Vec<&str> = HARD_REASONING_CONSTRAINTS
            .iter()
            .copied()
            .filter(|k| nf.constraints.contains_key(*k))
            .collect();
        bad_keys.sort_unstable();
        if !bad_keys.is_empty() {
            issues.push(make_issue(
                doc,
                nf.span.as_ref(),
                "TL009",
                "C2_HARD_CONSTRAINT_ON_REASONING",
                LintSeverity::Error,
                Some(fpath.clone()),
                format!(
                    "Nested reasoning/justification field '{fpath}' carries hard runtime constraints ({}), risking parse failures or truncation.",
                    bad_keys.join(", ")
                ),
                "Remove hard length/pattern constraints from nested reasoning fields and express guidance in the field description instead.".to_string(),
                2.0,
            ));
        }
    }
    issues
}

/// Resolve a document-local JSON Pointer without fetching or guessing external schemas.
pub fn local_ref<'a>(
    root: &'a serde_json::Value,
    reference: &str,
) -> Option<&'a serde_json::Value> {
    root.pointer(reference.strip_prefix('#')?)
}

fn walk_json_depth_and_hazards(
    node: &serde_json::Value,
    depth: usize,
    seen_refs: &HashSet<String>,
    root: &serde_json::Value,
    remaining: &mut usize,
) -> (usize, Vec<String>) {
    if *remaining == 0 || depth + seen_refs.len() >= 64 {
        return (depth, vec!["schema expansion limit reached".into()]);
    }
    *remaining -= 1;
    let Some(obj) = node.as_object() else {
        return (depth, Vec::new());
    };
    let mut hazards = Vec::new();
    let mut max_d = depth;

    if let Some(arr) = obj.get("allOf").and_then(|v| v.as_array())
        && arr.len() > 1
    {
        hazards.push("multi-branch allOf".to_string());
    }
    if let Some(arr) = obj.get("oneOf").and_then(|v| v.as_array())
        && arr.len() > 1
    {
        hazards.push("oneOf union".to_string());
    }
    if let Some(arr) = obj.get("anyOf").and_then(|v| v.as_array()) {
        let non_null = arr
            .iter()
            .filter(|b| {
                b.as_object()
                    .and_then(|o| o.get("type"))
                    .and_then(|t| t.as_str())
                    != Some("null")
            })
            .count();
        if non_null > 1 {
            hazards.push(format!("{non_null}-way anyOf union"));
        }
    }

    if let Some(ref_str) = obj.get("$ref").and_then(|v| v.as_str()) {
        if seen_refs.contains(ref_str) {
            hazards.push(format!("recursive $ref ({ref_str})"));
            return (max_d + 1, hazards);
        }
        if let Some(target) = local_ref(root, ref_str) {
            let mut next_seen = seen_refs.clone();
            next_seen.insert(ref_str.to_string());
            let (sub_d, mut sub_h) =
                walk_json_depth_and_hazards(target, depth, &next_seen, root, remaining);
            hazards.append(&mut sub_h);
            return (max_d.max(sub_d), hazards);
        }
    }

    if let Some(props) = obj.get("properties").and_then(|v| v.as_object()) {
        for child in props.values() {
            let (sub_d, mut sub_h) =
                walk_json_depth_and_hazards(child, depth + 1, seen_refs, root, remaining);
            max_d = max_d.max(sub_d);
            hazards.append(&mut sub_h);
        }
    }

    if let Some(items) = obj.get("items")
        && items.is_object()
    {
        let (sub_d, mut sub_h) =
            walk_json_depth_and_hazards(items, depth + 1, seen_refs, root, remaining);
        max_d = max_d.max(sub_d);
        hazards.append(&mut sub_h);
    }

    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = obj.get(key).and_then(|v| v.as_array()) {
            for branch in branches {
                let (sub_d, mut sub_h) =
                    walk_json_depth_and_hazards(branch, depth, seen_refs, root, remaining);
                max_d = max_d.max(sub_d);
                hazards.append(&mut sub_h);
            }
        }
    }
    (max_d, hazards)
}

fn tree_field_depth(fields: &[SchemaField], current_depth: usize) -> usize {
    let mut max_d = current_depth;
    for f in fields {
        let field_depth = current_depth + 1;
        max_d = max_d.max(field_depth);
        if !f.children.is_empty() {
            let container_depth = if f.nested_is_array {
                field_depth + 1
            } else {
                field_depth
            };
            max_d = max_d.max(tree_field_depth(&f.children, container_depth));
        }
    }
    max_d
}

fn check_tl010_decoder_hazards(doc: &SchemaDocument) -> Vec<LintIssue> {
    let (max_depth, raw_hazards) = if let Some(raw) = doc.raw_json_schema.as_ref() {
        walk_json_depth_and_hazards(raw, 0, &HashSet::new(), raw, &mut 100_000)
    } else {
        // Compute depth + union hazards from AST-extracted fields for Python/TS schemas.
        let mut hazards = Vec::new();
        let mut all_fields: Vec<&SchemaField> = doc.fields.iter().collect();
        all_fields.extend(
            iter_nested_fields(&doc.fields, "")
                .into_iter()
                .map(|(_, f)| f),
        );
        for f in all_fields {
            if f.type_expr.starts_with("union[") {
                hazards.push(format!("union type on '{}'", f.name));
            }
            if f.constraints.contains_key("x-recursive") {
                hazards.push(format!("recursive reference on '{}'", f.name));
            }
        }
        (tree_field_depth(&doc.fields, 0), hazards)
    };

    let mut unique_hazards: Vec<String> = raw_hazards
        .into_iter()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    unique_hazards.sort();

    let mut issues = Vec::new();
    if max_depth > 3 {
        issues.push(make_issue(
            doc,
            doc.span.as_ref(),
            "TL010",
            "D1_DECODER_HAZARD",
            LintSeverity::Warning,
            None,
            format!(
                "Schema nesting depth is {max_depth} (> 3), risking constrained-decoder FSM bloat and degradation."
            ),
            "Flatten deeply nested objects into a shallow execution schema and reconstruct nested DTOs in application code.".to_string(),
            1.0,
        ));
    }
    if !unique_hazards.is_empty() {
        issues.push(make_issue(
            doc,
            doc.span.as_ref(),
            "TL010",
            "D1_DECODER_HAZARD",
            LintSeverity::Warning,
            None,
            format!(
                "Schema uses constructs fragile in XGrammar/Outlines/vLLM decoders: {}.",
                unique_hazards.join(", ")
            ),
            "Replace multi-branch unions or recursive references with flat tagged fields where possible.".to_string(),
            1.0,
        ));
    }
    issues
}

/// Run all deterministic static rules against a `SchemaDocument` using the given config.
pub fn lint_document_with_config(doc: &SchemaDocument, config: &TapelintConfig) -> LintReport {
    let pairs = collect_causal_pairs(config);
    let mut raw_issues = Vec::new();
    raw_issues.extend(check_tl004_order_hazard(doc));
    raw_issues.extend(check_tl001_tl002_tl003_causal_order(doc, &pairs));
    raw_issues.extend(check_tl005_conclusion_collapse(doc));
    raw_issues.extend(check_tl006_operand_omission(doc));
    raw_issues.extend(check_tl007_unbounded_loop(doc));
    raw_issues.extend(check_tl008_prompt_schema_conflict(doc));
    raw_issues.extend(check_tl009_hard_constraints_on_reasoning(doc));
    raw_issues.extend(check_tl010_decoder_hazards(doc));

    let mut issues = Vec::with_capacity(raw_issues.len());
    for mut issue in raw_issues {
        if let Some(sev) =
            config.resolve_rule_severity(&issue.rule_id, &issue.rule_name, issue.severity)
        {
            issue.severity = sev;
            issues.push(issue);
        }
    }

    LintReport {
        schema_name: doc.name.clone(),
        file: doc.file.clone(),
        issues,
    }
}

/// Convenience helper using default `TapelintConfig`.
pub fn lint_document(doc: &SchemaDocument) -> LintReport {
    lint_document_with_config(doc, &TapelintConfig::default())
}
