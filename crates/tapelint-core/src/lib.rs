//! Core static schema linter engine, causal autofixer, formatters, and reserve-tail budget advisor.

pub mod budget;
pub mod config;
pub mod fixer;
pub mod format;
pub mod model;
pub mod rules;

pub use budget::{BudgetAdvice, BudgetError, BudgetTarget, compute_reserve_budget};
pub use config::{BudgetConfig, CausalPairConfig, ConfigError, RuleOverride, TapelintConfig};
pub use fixer::{FixError, FixResult, fix_json_schema_order};
pub use format::{format_json, format_json_with_status, format_sarif, format_text};
pub use model::{
    FieldRole, LintIssue, LintReport, LintSeverity, SchemaDocument, SchemaField, SourceSpan,
    infer_role, norm_key, tokenize_identifier,
};
pub use rules::{ALL_RULES, RuleMeta, lint_document, lint_document_with_config};

#[cfg(test)]
mod tests {
    use super::*;

    fn field_with_children(
        name: &str,
        type_expr: &str,
        pos: usize,
        children: Vec<SchemaField>,
        is_array: bool,
    ) -> SchemaField {
        let mut f = SchemaField::new(name, type_expr, pos);
        f.children = children;
        f.nested_is_array = is_array;
        f
    }

    #[test]
    fn alphabetical_ledger_triggers_tl001() {
        let step_children = vec![
            SchemaField::new("after", "int", 0),
            SchemaField::new("before", "int", 1),
            SchemaField::new("delta", "int", 2),
            SchemaField::new("op", "str", 3),
            SchemaField::new("rule", "str", 4),
            SchemaField::new("step", "int", 5),
        ];
        let doc = SchemaDocument::new(
            "AlphabeticalLedger",
            vec![
                SchemaField::new("final_answer", "int", 0),
                field_with_children("steps", "list[object]", 1, step_children, true),
            ],
        );
        let report = lint_document(&doc);
        assert!(report.passed(false));
        assert!(!report.passed(true));
        let findings: Vec<_> = report
            .issues
            .iter()
            .filter(|i| i.rule_id == "TL001")
            .collect();
        assert_eq!(findings.len(), 2);
        assert!(findings.iter().all(|i| i.severity == LintSeverity::Warning));
    }

    #[test]
    fn causal_ledger_passes_cleanly() {
        let step_children = vec![
            SchemaField::new("step", "int", 0),
            SchemaField::new("rule", "str", 1),
            SchemaField::new("before", "int", 2),
            SchemaField::new("op", "str", 3),
            SchemaField::new("delta", "int", 4),
            SchemaField::new("after", "int", 5),
        ];
        let doc = SchemaDocument::new(
            "CausalLedger",
            vec![
                field_with_children("steps", "list[object]", 0, step_children, true),
                SchemaField::new("final_answer", "int", 1),
            ],
        );
        let report = lint_document(&doc);
        assert_eq!(report.error_count(), 0);
        assert_eq!(report.warning_count(), 0);
        assert_eq!(report.info_count(), 0);
    }

    #[test]
    fn non_alphabetical_nested_inversion_triggers_tl002() {
        let step_children = vec![
            SchemaField::new("step", "int", 0),
            SchemaField::new("lhs", "float", 1),
            SchemaField::new("op", "str", 2),
            SchemaField::new("result", "float", 3),
            SchemaField::new("rhs", "float", 4),
        ];
        let doc = SchemaDocument::new(
            "ResultBeforeRhs",
            vec![
                field_with_children("steps", "list[object]", 0, step_children, true),
                SchemaField::new("final_answer", "float", 1),
            ],
        );
        let report = lint_document(&doc);
        assert!(report.passed(false));
        assert!(!report.passed(true));
        assert!(
            report
                .issues
                .iter()
                .any(|i| i.rule_id == "TL002" && i.severity == LintSeverity::Warning)
        );
    }

    #[test]
    fn terse_list_threshold_counts_unicode_characters() {
        for length in [39, 40] {
            let mut field = SchemaField::new("reasoning", "list[str]", 0);
            field.description = "é".repeat(length);
            let report = lint_document(&SchemaDocument::new("Notes", vec![field]));
            let terse = report.issues.iter().find(|i| i.rule_id == "TL006");
            assert_eq!(terse.is_some(), length < 40);
            if let Some(issue) = terse {
                assert!(issue.message.contains("39 chars"));
            }
        }
    }

    #[test]
    fn business_dto_invoice_extraction_zero_false_positives() {
        let address = vec![
            SchemaField::new("city", "str", 0),
            SchemaField::new("country", "str", 1),
            SchemaField::new("postal_code", "str", 2),
            SchemaField::new("street", "str", 3),
        ];
        let line_item = vec![
            SchemaField::new("description", "str", 0),
            SchemaField::new("quantity", "int", 1),
            SchemaField::new("sku", "str", 2),
            SchemaField::new("unit_price", "float", 3),
        ];
        let doc = SchemaDocument::new(
            "InvoiceExtraction",
            vec![
                SchemaField::new("check_number", "str", 0),
                SchemaField::new("plan_id", "str", 1),
                SchemaField::new("work_hours", "float", 2),
                SchemaField::new("customer_notes", "str", 3),
                field_with_children("billing_address", "object", 4, address, false),
                field_with_children("line_items", "list[object]", 5, line_item, true),
            ],
        );
        let report = lint_document(&doc);
        assert_eq!(
            report.error_count(),
            0,
            "unexpected errors: {:?}",
            report.issues
        );
        assert_eq!(
            report.warning_count(),
            0,
            "unexpected warnings: {:?}",
            report.issues
        );
        assert_eq!(report.info_count(), 0);
    }

    #[test]
    fn clinical_and_sla_domain_inversions_caught() {
        // Non-alphabetical inversion (`weight_kg`, `safe_to_administer`, `dose`) -> TL002
        let clinical = SchemaDocument::new(
            "ClinicalDosing",
            vec![field_with_children(
                "dosing_check",
                "object",
                0,
                vec![
                    SchemaField::new("weight_kg", "float", 0),
                    SchemaField::new("safe_to_administer", "bool", 1),
                    SchemaField::new("dose", "float", 2),
                ],
                false,
            )],
        );
        let r1 = lint_document(&clinical);
        assert!(r1.issues.iter().any(|i| i.rule_id == "TL002"));

        // Strictly alphabetical inversion (`breach_detected`, `measured_value`, `penalty`, `threshold`) -> TL001
        let sla = SchemaDocument::new(
            "ContractSla",
            vec![field_with_children(
                "sla_checks",
                "list[object]",
                0,
                vec![
                    SchemaField::new("breach_detected", "bool", 0),
                    SchemaField::new("measured_value", "float", 1),
                    SchemaField::new("penalty", "float", 2),
                    SchemaField::new("threshold", "float", 3),
                ],
                true,
            )],
        );
        let r2 = lint_document(&sla);
        assert!(r2.issues.iter().any(|i| i.rule_id == "TL001"));
    }

    #[test]
    fn rules_tl003_through_tl010_and_config_overrides() {
        // TL003 post-hoc rationale info
        let posthoc = SchemaDocument::new(
            "PostHoc",
            vec![field_with_children(
                "steps",
                "list[object]",
                0,
                vec![
                    SchemaField::new("step", "int", 0),
                    SchemaField::new("lhs", "float", 1),
                    SchemaField::new("op", "str", 2),
                    SchemaField::new("rhs", "float", 3),
                    SchemaField::new("result", "float", 4),
                    SchemaField::new("rationale", "str", 5),
                ],
                true,
            )],
        );
        let r3 = lint_document(&posthoc);
        assert_eq!(r3.error_count(), 0);
        assert!(r3.issues.iter().any(|i| i.rule_id == "TL003"));

        // TL004 + TL005 + TL006 + TL007 + TL008 + TL009
        let mut bad_aux = SchemaField::new("reasoning", "list[str]", 1);
        bad_aux.description =
            "Keep reasoning brief until nothing changes; may include prose. Use null when absent."
                .to_string();
        bad_aux
            .constraints
            .insert("maxLength".to_string(), serde_json::json!(64));

        let mut scalar_aux = SchemaField::new("scratchpad", "int", 2);
        scalar_aux.role = FieldRole::Auxiliary;

        let mut doc = SchemaDocument::new(
            "KitchenSink",
            vec![SchemaField::new("answer", "str", 0), bad_aux, scalar_aux],
        );
        doc.instructions = "Strict JSON, no commentary. Emit 'none' when missing.".to_string();
        let report = lint_document(&doc);
        let ids: Vec<&str> = report.issues.iter().map(|i| i.rule_id.as_str()).collect();
        assert!(ids.contains(&"TL004"), "missing TL004 in {ids:?}");
        assert!(ids.contains(&"TL005"), "missing TL005 in {ids:?}");
        assert!(ids.contains(&"TL006"), "missing TL006 in {ids:?}");
        assert!(ids.contains(&"TL007"), "missing TL007 in {ids:?}");
        assert!(ids.contains(&"TL008"), "missing TL008 in {ids:?}");
        assert!(ids.contains(&"TL009"), "missing TL009 in {ids:?}");

        // Config override disables TL004 and upgrades TL003
        let cfg = TapelintConfig::from_toml_str(
            r#"
[rules]
TL004 = "off"
TL003 = "warning"
"#,
        )
        .unwrap();
        let r_off = lint_document_with_config(&doc, &cfg);
        assert!(!r_off.issues.iter().any(|i| i.rule_id == "TL004"));
        let r_up = lint_document_with_config(&posthoc, &cfg);
        assert_eq!(r_up.warning_count(), 1);

        // TL010 decoder hazard (deep nesting + union)
        let mut deep_doc = SchemaDocument::new("DeepUnion", vec![]);
        deep_doc.raw_json_schema = Some(serde_json::json!({
            "type": "object",
            "properties": {
                "a": {
                    "type": "object",
                    "properties": {
                        "b": {
                            "type": "object",
                            "properties": {
                                "c": {
                                    "type": "object",
                                    "properties": {
                                        "d": { "anyOf": [{"type": "string"}, {"type": "integer"}] }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }));
        let r10 = lint_document(&deep_doc);
        assert!(r10.issues.iter().filter(|i| i.rule_id == "TL010").count() >= 2);
    }

    #[test]
    fn autofixer_reorders_alphabetical_schema_to_causal() {
        let raw = r#"{
  "type": "object",
  "properties": {
    "final_answer": { "type": "integer" },
    "steps": {
      "type": "array",
      "items": {
        "type": "object",
        "properties": {
          "after": { "type": "integer" },
          "before": { "type": "integer" },
          "delta": { "type": "integer" },
          "op": { "type": "string" },
          "rule": { "type": "string" },
          "step": { "type": "integer" }
        },
        "required": ["after", "before", "delta", "op", "rule", "step"]
      }
    }
  },
  "required": ["final_answer", "steps"]
}"#;
        let res = fix_json_schema_order(raw, &TapelintConfig::default()).expect("fix succeeds");
        assert!(res.changed);
        let parsed: serde_json::Value = serde_json::from_str(&res.fixed_json).unwrap();
        let top_keys: Vec<&str> = parsed["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(top_keys, vec!["steps", "final_answer"]);
        let nested_keys: Vec<&str> = parsed["properties"]["steps"]["items"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            nested_keys,
            vec!["step", "rule", "before", "op", "delta", "after"]
        );
    }

    #[test]
    fn sarif_output_is_valid_2_1_0() {
        let doc = SchemaDocument::new(
            "Broken",
            vec![
                SchemaField::new("answer", "int", 0),
                SchemaField::new("reasoning", "str", 1),
            ],
        );
        let report = lint_document(&doc);
        let sarif_str = format_sarif(&[report]);
        let val: serde_json::Value = serde_json::from_str(&sarif_str).unwrap();
        assert_eq!(val["version"], "2.1.0");
        assert_eq!(val["runs"][0]["tool"]["driver"]["name"], "tapelint");
        assert!(!val["runs"][0]["results"].as_array().unwrap().is_empty());
    }

    #[test]
    fn budget_calculator_warns_when_reserve_too_small() {
        let advice =
            compute_reserve_budget(2048, 64, BudgetTarget::OpenRouter, None).expect("budget ok");
        assert_eq!(advice.reasoning_max_tokens, 1984);
        assert!(!advice.warnings.is_empty());
        assert!(advice.config_snippet.contains("\"max_tokens\": 1984"));
        assert!(advice.upstream_note.contains("vLLM"));

        let vllm = compute_reserve_budget(8192, 256, BudgetTarget::Vllm, None).expect("vllm ok");
        let parsed: serde_json::Value = serde_json::from_str(&vllm.config_snippet).unwrap();
        assert_eq!(parsed["max_tokens"], 8192);
        assert_eq!(parsed["thinking_token_budget"], 7936);
        assert!(parsed.get("chat_template_kwargs").is_none());

        let ax = compute_reserve_budget(8192, 256, BudgetTarget::Ax, None).expect("ax ok");
        assert!(ax.config_snippet.contains("const llm = ai("));
        assert!(!ax.config_snippet.contains("const ai = ai("));
    }
}
