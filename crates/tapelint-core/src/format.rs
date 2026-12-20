use serde_json::json;

use crate::model::{LintReport, LintSeverity};
use crate::rules::ALL_RULES;

/// Format lint reports as concise human-readable text with `file:line:col` locations.
pub fn format_text(reports: &[LintReport], use_color: bool) -> String {
    let (red, yellow, cyan, bold, dim, green, reset) = if use_color {
        (
            "\x1b[31m", "\x1b[33m", "\x1b[36m", "\x1b[1m", "\x1b[2m", "\x1b[32m", "\x1b[0m",
        )
    } else {
        ("", "", "", "", "", "", "")
    };

    let mut out = String::new();
    let mut total_errors = 0usize;
    let mut total_warnings = 0usize;
    let mut total_infos = 0usize;

    for report in reports {
        total_errors += report.error_count();
        total_warnings += report.warning_count();
        total_infos += report.info_count();

        for issue in &report.issues {
            let sev_color = match issue.severity {
                LintSeverity::Error => red,
                LintSeverity::Warning => yellow,
                LintSeverity::Info => cyan,
            };
            let loc = match (&issue.file, issue.line, issue.col) {
                (Some(f), Some(l), Some(c)) => format!("{f}:{l}:{c}"),
                (Some(f), Some(l), None) => format!("{f}:{l}:1"),
                (Some(f), None, _) => f.clone(),
                (None, _, _) => report.schema_name.clone(),
            };
            let field_suffix = issue
                .field_path
                .as_deref()
                .map(|fp| format!(" ({fp})"))
                .unwrap_or_default();

            out.push_str(&format!(
                "{bold}{loc}{reset}: {sev_color}{bold}{}[{}/{}]{reset} {}{field_suffix}\n",
                issue.severity.as_str(),
                issue.rule_id,
                issue.rule_name,
                issue.message
            ));
            out.push_str(&format!("  {dim}help: {}{reset}\n", issue.suggestion));
        }
    }

    if total_errors == 0 && total_warnings == 0 && total_infos == 0 {
        out.push_str(&format!(
            "{green}ok{reset}: checked {} schema(s), 0 issues found.\n",
            reports.len()
        ));
    } else {
        out.push_str(&format!(
            "\nChecked {} schema(s): {} error(s), {} warning(s), {} info(s).\n",
            reports.len(),
            total_errors,
            total_warnings,
            total_infos
        ));
    }

    out
}

/// Format lint reports as machine-readable JSON.
pub fn format_json(reports: &[LintReport]) -> String {
    format_json_with_status(reports, reports.iter().all(|r| r.passed(false)))
}

/// Include strict-mode, parse and edit failures in the command status.
pub fn format_json_with_status(reports: &[LintReport], passed: bool) -> String {
    let total_errors: usize = reports.iter().map(LintReport::error_count).sum();
    let total_warnings: usize = reports.iter().map(LintReport::warning_count).sum();
    let total_infos: usize = reports.iter().map(LintReport::info_count).sum();
    let payload = json!({
        "tool": "tapelint",
        "version": env!("CARGO_PKG_VERSION"),
        "passed": passed,
        "summary": {
            "schemas": reports.len(),
            "errors": total_errors,
            "warnings": total_warnings,
            "infos": total_infos,
        },
        "reports": reports,
    });
    serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
}

/// Format lint reports as valid SARIF 2.1.0 for GitHub Code Scanning and IDE diagnostics.
pub fn format_sarif(reports: &[LintReport]) -> String {
    let rules: Vec<serde_json::Value> = ALL_RULES
        .iter()
        .map(|r| {
            json!({
                "id": r.id,
                "name": r.name,
                "shortDescription": { "text": r.short_description },
                "help": { "text": r.help_text },
                "defaultConfiguration": { "level": r.default_severity.sarif_level() },
                "properties": {
                    "tags": ["llm", "structured-outputs", "schema-order"]
                }
            })
        })
        .collect();

    let mut results = Vec::new();
    for report in reports {
        for issue in &report.issues {
            let uri = issue
                .file
                .as_deref()
                .or(report.file.as_deref())
                .unwrap_or(&report.schema_name);
            let start_line = issue.line.unwrap_or(1).max(1);
            let start_column = issue.col.unwrap_or(1).max(1);

            results.push(json!({
                "ruleId": issue.rule_id,
                "level": issue.severity.sarif_level(),
                "message": {
                    "text": format!("{} ({})", issue.message, issue.suggestion)
                },
                "locations": [
                    {
                        "physicalLocation": {
                            "artifactLocation": {
                                "uri": uri
                            },
                            "region": {
                                "startLine": start_line,
                                "startColumn": start_column
                            }
                        }
                    }
                ],
                "properties": {
                    "schemaName": report.schema_name,
                    "ruleName": issue.rule_name,
                    "fieldPath": issue.field_path,
                    "penalty": issue.penalty
                }
            }));
        }
    }

    let sarif = json!({
        "$schema": "https://json.schemastore.org/sarif-2.1.0.json",
        "version": "2.1.0",
        "runs": [
            {
                "tool": {
                    "driver": {
                        "name": "tapelint",
                        "version": env!("CARGO_PKG_VERSION"),
                        "informationUri": "https://github.com/Archelunch/tapelint",
                        "rules": rules
                    }
                },
                "results": results
            }
        ]
    });
    serde_json::to_string_pretty(&sarif).unwrap_or_else(|_| "{}".to_string())
}
