use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use oxc_allocator::Allocator;
use oxc_ast::ast::{
    Argument, BindingPattern, CallExpression, Declaration, Expression, ObjectExpression,
    ObjectPropertyKind, PropertyKey, Statement, TSInterfaceDeclaration, TSSignature, TSType,
    TSTypeAliasDeclaration, TSTypeName, VariableDeclaration,
};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use serde_json::Value;
use tapelint_core::{SchemaDocument, SchemaField, SourceSpan, infer_role};

use crate::ParseError;
use crate::span::LineIndex;

#[derive(Debug, Clone)]
struct RawTsField {
    name: String,
    type_expr: String,
    referenced_type: Option<String>,
    inline_children: Vec<RawTsField>,
    is_array_ref: bool,
    description: String,
    constraints: IndexMap<String, Value>,
    span: SourceSpan,
}

#[derive(Debug, Clone)]
struct RawTsSchema {
    name: String,
    fields: Vec<RawTsField>,
    instructions: String,
    span: SourceSpan,
}

fn prop_key_name(key: &PropertyKey<'_>) -> Option<String> {
    match key {
        PropertyKey::StaticIdentifier(id) => Some(id.name.to_string()),
        PropertyKey::StringLiteral(s) => Some(s.value.to_string()),
        PropertyKey::NumericLiteral(n) => Some(n.value.to_string()),
        _ => None,
    }
}

fn string_literal_value(expr: &Expression<'_>) -> Option<String> {
    match expr {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => {
            let mut out = String::new();
            for q in &t.quasis {
                out.push_str(q.value.cooked.as_deref().unwrap_or(q.value.raw.as_str()));
            }
            Some(out)
        }
        _ => None,
    }
}

fn number_literal_value(expr: &Expression<'_>) -> Option<Value> {
    match expr {
        Expression::NumericLiteral(n) => {
            if n.value.fract() == 0.0 {
                Some(Value::from(n.value as i64))
            } else {
                serde_json::Number::from_f64(n.value).map(Value::Number)
            }
        }
        _ => None,
    }
}

fn is_zod_root(expr: &Expression<'_>) -> bool {
    match expr {
        Expression::Identifier(id) => matches!(id.name.as_str(), "z" | "zod"),
        _ => false,
    }
}

fn unwrap_ts_expr<'a>(mut expr: &'a Expression<'a>) -> &'a Expression<'a> {
    loop {
        match expr {
            Expression::ParenthesizedExpression(p) => expr = &p.expression,
            Expression::TSAsExpression(a) => expr = &a.expression,
            Expression::TSSatisfiesExpression(s) => expr = &s.expression,
            Expression::TSNonNullExpression(n) => expr = &n.expression,
            _ => return expr,
        }
    }
}

#[derive(Debug, Default)]
struct ZodFieldInfo {
    type_expr: String,
    referenced_type: Option<String>,
    inline_children: Vec<RawTsField>,
    is_array: bool,
    description: String,
    constraints: IndexMap<String, Value>,
}

fn parse_zod_object_fields(
    obj: &ObjectExpression<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
) -> Vec<RawTsField> {
    let mut fields = Vec::new();
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            continue;
        };
        let Some(fname) = prop_key_name(&p.key) else {
            continue;
        };
        let info = analyze_zod_expr(&p.value, line_idx, file);
        let span = line_idx.span(file, p.span().start as usize);
        fields.push(RawTsField {
            name: fname,
            type_expr: if info.type_expr.is_empty() {
                "unknown".to_string()
            } else {
                info.type_expr
            },
            referenced_type: info.referenced_type,
            inline_children: info.inline_children,
            is_array_ref: info.is_array,
            description: info.description,
            constraints: info.constraints,
            span,
        });
    }
    fields
}

fn analyze_zod_expr(
    raw_expr: &Expression<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
) -> ZodFieldInfo {
    let expr = unwrap_ts_expr(raw_expr);
    match expr {
        Expression::Identifier(id) => ZodFieldInfo {
            type_expr: id.name.to_string(),
            referenced_type: Some(id.name.to_string()),
            ..Default::default()
        },
        Expression::CallExpression(call) => {
            let Expression::StaticMemberExpression(member) = unwrap_ts_expr(&call.callee) else {
                return ZodFieldInfo {
                    type_expr: "unknown".to_string(),
                    ..Default::default()
                };
            };
            let method = member.property.name.as_str();
            if is_zod_root(unwrap_ts_expr(&member.object)) {
                match method {
                    "string" => ZodFieldInfo {
                        type_expr: "str".to_string(),
                        ..Default::default()
                    },
                    "number" => ZodFieldInfo {
                        type_expr: "float".to_string(),
                        ..Default::default()
                    },
                    "bigint" => ZodFieldInfo {
                        type_expr: "int".to_string(),
                        ..Default::default()
                    },
                    "boolean" => ZodFieldInfo {
                        type_expr: "bool".to_string(),
                        ..Default::default()
                    },
                    "enum" | "nativeEnum" | "literal" => ZodFieldInfo {
                        type_expr: "literal".to_string(),
                        ..Default::default()
                    },
                    "object" | "strictObject" => {
                        let mut children = Vec::new();
                        if let Some(arg) = call.arguments.first().and_then(Argument::as_expression)
                            && let Expression::ObjectExpression(obj) = unwrap_ts_expr(arg)
                        {
                            children = parse_zod_object_fields(obj, line_idx, file);
                        }
                        ZodFieldInfo {
                            type_expr: "object".to_string(),
                            inline_children: children,
                            ..Default::default()
                        }
                    }
                    "array" => {
                        let mut info = call
                            .arguments
                            .first()
                            .and_then(Argument::as_expression)
                            .map(|a| analyze_zod_expr(a, line_idx, file))
                            .unwrap_or_default();
                        let inner_ty = if info.type_expr.is_empty() {
                            "unknown".to_string()
                        } else {
                            info.type_expr.clone()
                        };
                        info.type_expr = format!("list[{inner_ty}]");
                        info.is_array = true;
                        info
                    }
                    "union" | "discriminatedUnion" => ZodFieldInfo {
                        type_expr: "union[zod]".to_string(),
                        ..Default::default()
                    },
                    "nullable" | "optional" => {
                        let mut info = call
                            .arguments
                            .first()
                            .and_then(Argument::as_expression)
                            .map(|a| analyze_zod_expr(a, line_idx, file))
                            .unwrap_or_default();
                        let inner = if info.type_expr.is_empty() {
                            "unknown".to_string()
                        } else {
                            info.type_expr.clone()
                        };
                        info.type_expr = format!("optional[{inner}]");
                        info
                    }
                    _ => ZodFieldInfo {
                        type_expr: "unknown".to_string(),
                        ..Default::default()
                    },
                }
            } else {
                // Chained modifier on an existing Zod expression: `.describe(...)`, `.max(...)`, `.int()`, etc.
                let mut base = analyze_zod_expr(&member.object, line_idx, file);
                match method {
                    "describe" => {
                        if let Some(arg) = call.arguments.first().and_then(Argument::as_expression)
                            && let Some(s) = string_literal_value(unwrap_ts_expr(arg))
                        {
                            base.description = s;
                        }
                    }
                    "int" => {
                        if base.type_expr == "float" {
                            base.type_expr = "int".to_string();
                        }
                    }
                    "max" => {
                        if let Some(arg) = call.arguments.first().and_then(Argument::as_expression)
                            && let Some(v) = number_literal_value(unwrap_ts_expr(arg))
                        {
                            let key = if base.is_array || base.type_expr.starts_with("list") {
                                "maxItems"
                            } else if base.type_expr == "str" {
                                "maxLength"
                            } else {
                                "maximum"
                            };
                            base.constraints.insert(key.to_string(), v);
                        }
                    }
                    "min" => {
                        if let Some(arg) = call.arguments.first().and_then(Argument::as_expression)
                            && let Some(v) = number_literal_value(unwrap_ts_expr(arg))
                        {
                            let key = if base.is_array || base.type_expr.starts_with("list") {
                                "minItems"
                            } else if base.type_expr == "str" {
                                "minLength"
                            } else {
                                "minimum"
                            };
                            base.constraints.insert(key.to_string(), v);
                        }
                    }
                    "regex" => {
                        base.constraints
                            .insert("pattern".to_string(), Value::String("<regex>".to_string()));
                    }
                    "nullable" | "optional" | "nullish" => {
                        if !base.type_expr.starts_with("optional[") {
                            base.type_expr = format!("optional[{}]", base.type_expr);
                        }
                    }
                    "array" => {
                        base.type_expr = format!("list[{}]", base.type_expr);
                        base.is_array = true;
                    }
                    _ => {}
                }
                base
            }
        }
        _ => ZodFieldInfo {
            type_expr: "unknown".to_string(),
            ..Default::default()
        },
    }
}

fn is_top_level_zod_object(expr: &Expression<'_>) -> bool {
    let e = unwrap_ts_expr(expr);
    if let Expression::CallExpression(call) = e
        && let Expression::StaticMemberExpression(member) = unwrap_ts_expr(&call.callee)
    {
        let method = member.property.name.as_str();
        if is_zod_root(unwrap_ts_expr(&member.object)) {
            return matches!(method, "object" | "strictObject");
        }
        return is_top_level_zod_object(&member.object);
    }
    false
}

/// Ranges in the original signature. Commas and arrows inside descriptions
/// are data. Refuse ambiguous or incomplete syntax when editing a literal.
fn ax_output_ranges(sig: &str) -> Option<Vec<std::ops::Range<usize>>> {
    let mut parts = Vec::new();
    let mut start = None;
    let mut quote = None;
    let mut stack = Vec::new();
    let mut escaped = false;
    let mut add_part = |start: usize, end: usize| {
        let raw = &sig[start..end];
        let field = raw.trim();
        if field.is_empty() {
            return None;
        }
        let offset = end - raw.trim_start().len();
        parts.push(offset..offset + field.len());
        Some(())
    };
    for (i, ch) in sig.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if let Some(q) = quote {
            if ch == q {
                quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => quote = Some(ch),
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            '{' => stack.push('}'),
            ')' | ']' | '}' if stack.pop() != Some(ch) => return None,
            '-' if stack.is_empty() && sig[i..].starts_with("->") => {
                if start.is_some() {
                    return None;
                }
                start = Some(i + 2);
            }
            ',' if stack.is_empty() && start.is_some() => {
                add_part(start?, i)?;
                start = Some(i + 1);
            }
            _ => {}
        }
    }
    if escaped || quote.is_some() || !stack.is_empty() {
        return None;
    }
    add_part(start?, sig.len())?;
    Some(parts)
}

/// Parse `@ax-llm/ax` signature string like:
/// `"question:string -> steps:json \"step-by-step trace\", final_answer:number \"final result\""`
fn parse_ax_signature_str(sig: &str, default_name: &str, span: SourceSpan) -> Option<RawTsSchema> {
    let mut fields = Vec::new();
    for range in ax_output_ranges(sig)? {
        let part = &sig[range];
        // Optional trailing description in quotes: `fieldName?:type "description"`
        let (head, desc) = if let Some(q_idx) = part.find(['"', '\'']) {
            let head = part[..q_idx].trim();
            let raw_desc = part[q_idx..].trim();
            let unquoted = raw_desc
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
                .or_else(|| {
                    raw_desc
                        .strip_prefix('\'')
                        .and_then(|s| s.strip_suffix('\''))
                })
                .unwrap_or(raw_desc);
            (head, unquoted.to_string())
        } else {
            (part, String::new())
        };

        let (raw_name, raw_ty) = match head.split_once(':') {
            Some((n, t)) => (n.trim(), t.trim()),
            None => (head.trim(), "string"),
        };
        let fname = raw_name.trim_end_matches('?').trim();
        if fname.is_empty() || !fname.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let type_expr = map_ax_type(raw_ty);
        fields.push(RawTsField {
            name: fname.to_string(),
            type_expr,
            referenced_type: None,
            inline_children: Vec::new(),
            is_array_ref: false,
            description: desc,
            constraints: IndexMap::new(),
            span: span.clone(),
        });
    }

    if fields.is_empty() {
        return None;
    }

    Some(RawTsSchema {
        name: default_name.to_string(),
        fields,
        instructions: String::new(),
        span,
    })
}

fn map_ax_type(raw: &str) -> String {
    let low = raw.trim().to_ascii_lowercase();
    if low.ends_with("[]") {
        let inner = map_ax_type(low.trim_end_matches("[]"));
        return format!("list[{inner}]");
    }
    if low.starts_with("class ") {
        return "literal".to_string();
    }
    match low.as_str() {
        "string" | "str" | "code" => "str".to_string(),
        "number" | "float" => "float".to_string(),
        "integer" | "int" => "int".to_string(),
        "boolean" | "bool" => "bool".to_string(),
        "json" | "object" => "object".to_string(),
        other => other.to_string(),
    }
}

fn analyze_ts_type(
    ty: &TSType<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
) -> (String, Option<String>, Vec<RawTsField>, bool) {
    match ty {
        TSType::TSStringKeyword(_) => ("str".to_string(), None, Vec::new(), false),
        TSType::TSNumberKeyword(_) => ("float".to_string(), None, Vec::new(), false),
        TSType::TSBigIntKeyword(_) => ("int".to_string(), None, Vec::new(), false),
        TSType::TSBooleanKeyword(_) => ("bool".to_string(), None, Vec::new(), false),
        TSType::TSNullKeyword(_) | TSType::TSUndefinedKeyword(_) => {
            ("null".to_string(), None, Vec::new(), false)
        }
        TSType::TSLiteralType(_) => ("literal".to_string(), None, Vec::new(), false),
        TSType::TSArrayType(arr) => {
            let (inner_ty, inner_ref, inline, _) =
                analyze_ts_type(&arr.element_type, line_idx, file);
            (format!("list[{inner_ty}]"), inner_ref, inline, true)
        }
        TSType::TSTypeLiteral(lit) => {
            let children = extract_ts_signatures(&lit.members, line_idx, file);
            ("object".to_string(), None, children, false)
        }
        TSType::TSTypeReference(tr) => {
            let name = match &tr.type_name {
                TSTypeName::IdentifierReference(id) => id.name.to_string(),
                TSTypeName::QualifiedName(qn) => qn.right.name.to_string(),
                TSTypeName::ThisExpression(_) => "this".to_string(),
            };
            if matches!(name.as_str(), "Array" | "ReadonlyArray")
                && let Some(params) = &tr.type_arguments
                && let Some(first) = params.params.first()
            {
                let (inner_ty, inner_ref, inline, _) = analyze_ts_type(first, line_idx, file);
                return (format!("list[{inner_ty}]"), inner_ref, inline, true);
            }
            (name.clone(), Some(name), Vec::new(), false)
        }
        TSType::TSUnionType(u) => {
            let analyzed: Vec<_> = u
                .types
                .iter()
                .map(|t| analyze_ts_type(t, line_idx, file))
                .collect();
            let has_null = analyzed.iter().any(|(t, _, _, _)| t == "null");
            let non_null: Vec<_> = analyzed.iter().filter(|(t, _, _, _)| t != "null").collect();
            if has_null && non_null.len() == 1 {
                let (t, r, inline, is_arr) = non_null[0];
                return (format!("optional[{t}]"), r.clone(), inline.clone(), *is_arr);
            }
            if analyzed.iter().all(|(t, _, _, _)| t == "literal") {
                return ("literal".to_string(), None, Vec::new(), false);
            }
            let joined = analyzed
                .iter()
                .map(|(t, _, _, _)| t.as_str())
                .collect::<Vec<_>>()
                .join("|");
            (format!("union[{joined}]"), None, Vec::new(), false)
        }
        TSType::TSParenthesizedType(p) => analyze_ts_type(&p.type_annotation, line_idx, file),
        _ => ("unknown".to_string(), None, Vec::new(), false),
    }
}

fn extract_ts_signatures(
    members: &[TSSignature<'_>],
    line_idx: &LineIndex,
    file: Option<&str>,
) -> Vec<RawTsField> {
    let mut fields = Vec::new();
    for sig in members {
        let TSSignature::TSPropertySignature(prop) = sig else {
            continue;
        };
        let Some(fname) = prop_key_name(&prop.key) else {
            continue;
        };
        let (type_expr, referenced_type, inline_children, is_array_ref) = prop
            .type_annotation
            .as_ref()
            .map(|ann| analyze_ts_type(&ann.type_annotation, line_idx, file))
            .unwrap_or_else(|| ("unknown".to_string(), None, Vec::new(), false));
        let span = line_idx.span(file, prop.span().start as usize);
        fields.push(RawTsField {
            name: fname,
            type_expr,
            referenced_type,
            inline_children,
            is_array_ref,
            description: String::new(),
            constraints: IndexMap::new(),
            span,
        });
    }
    fields
}

fn check_ax_call(
    call: &CallExpression<'_>,
    binding_name: Option<&str>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    let callee_name = match unwrap_ts_expr(&call.callee) {
        Expression::Identifier(id) => Some(id.name.as_str()),
        Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    };
    if !matches!(
        callee_name,
        Some("ax" | "s" | "axGen" | "AxGen" | "gen" | "createSignature")
    ) {
        return;
    }
    if let Some(first) = call.arguments.first().and_then(Argument::as_expression)
        && let Some(sig_str) = string_literal_value(unwrap_ts_expr(first))
        && sig_str.contains("->")
    {
        let span = line_idx.span(file, call.span().start as usize);
        let schema_name = binding_name.unwrap_or("AxSignature");
        if let Some(schema) = parse_ax_signature_str(&sig_str, schema_name, span) {
            out.push(schema);
        }
    }
}

fn inspect_variable_decl(
    var_decl: &VariableDeclaration<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    for decl in &var_decl.declarations {
        let name = match &decl.id {
            BindingPattern::BindingIdentifier(id) => id.name.to_string(),
            _ => continue,
        };
        let Some(init) = decl.init.as_ref() else {
            continue;
        };
        let unwrapped = unwrap_ts_expr(init);
        if is_top_level_zod_object(unwrapped) {
            let info = analyze_zod_expr(unwrapped, line_idx, file);
            if !info.inline_children.is_empty() {
                out.push(RawTsSchema {
                    name,
                    fields: info.inline_children,
                    instructions: info.description,
                    span: line_idx.span(file, decl.span().start as usize),
                });
            }
        } else if let Expression::CallExpression(call) = unwrapped {
            check_ax_call(call, Some(&name), line_idx, file, out);
        } else if let Expression::NewExpression(new_expr) = unwrapped {
            let is_ax_ctor = matches!(
                unwrap_ts_expr(&new_expr.callee),
                Expression::Identifier(id) if matches!(id.name.as_str(), "AxGen" | "AxSignature")
            );
            if is_ax_ctor
                && let Some(first) = new_expr.arguments.first().and_then(Argument::as_expression)
                && let Some(sig_str) = string_literal_value(unwrap_ts_expr(first))
                && sig_str.contains("->")
            {
                let span = line_idx.span(file, decl.span().start as usize);
                if let Some(schema) = parse_ax_signature_str(&sig_str, &name, span) {
                    out.push(schema);
                }
            }
        }
    }
}

fn inspect_interface(
    iface: &TSInterfaceDeclaration<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    let fields = extract_ts_signatures(&iface.body.body, line_idx, file);
    if !fields.is_empty() {
        out.push(RawTsSchema {
            name: iface.id.name.to_string(),
            fields,
            instructions: String::new(),
            span: line_idx.span(file, iface.span().start as usize),
        });
    }
}

fn inspect_type_alias(
    alias: &TSTypeAliasDeclaration<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    if let TSType::TSTypeLiteral(lit) = &alias.type_annotation {
        let fields = extract_ts_signatures(&lit.members, line_idx, file);
        if !fields.is_empty() {
            out.push(RawTsSchema {
                name: alias.id.name.to_string(),
                fields,
                instructions: String::new(),
                span: line_idx.span(file, alias.span().start as usize),
            });
        }
    }
}

fn inspect_declaration(
    decl: &Declaration<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    match decl {
        Declaration::VariableDeclaration(v) => inspect_variable_decl(v, line_idx, file, out),
        Declaration::TSInterfaceDeclaration(i) => inspect_interface(i, line_idx, file, out),
        Declaration::TSTypeAliasDeclaration(t) => inspect_type_alias(t, line_idx, file, out),
        _ => {}
    }
}

fn inspect_statement(
    stmt: &Statement<'_>,
    line_idx: &LineIndex,
    file: Option<&str>,
    out: &mut Vec<RawTsSchema>,
) {
    match stmt {
        Statement::VariableDeclaration(v) => inspect_variable_decl(v, line_idx, file, out),
        Statement::TSInterfaceDeclaration(i) => inspect_interface(i, line_idx, file, out),
        Statement::TSTypeAliasDeclaration(t) => inspect_type_alias(t, line_idx, file, out),
        Statement::ExportNamedDeclaration(exp) => {
            if let Some(decl) = &exp.declaration {
                inspect_declaration(decl, line_idx, file, out);
            }
        }
        Statement::ExportDefaultDeclaration(exp) => {
            if let Some(expr) = exp.declaration.as_expression() {
                let unwrapped = unwrap_ts_expr(expr);
                if is_top_level_zod_object(unwrapped) {
                    let info = analyze_zod_expr(unwrapped, line_idx, file);
                    if !info.inline_children.is_empty() {
                        out.push(RawTsSchema {
                            name: "DefaultSchema".to_string(),
                            fields: info.inline_children,
                            instructions: info.description,
                            span: line_idx.span(file, exp.span().start as usize),
                        });
                    }
                } else if let Expression::CallExpression(call) = unwrapped {
                    check_ax_call(call, Some("DefaultAxSignature"), line_idx, file, out);
                }
            }
        }
        Statement::ExpressionStatement(es) => {
            let unwrapped = unwrap_ts_expr(&es.expression);
            if let Expression::CallExpression(call) = unwrapped {
                check_ax_call(call, None, line_idx, file, out);
            }
        }
        _ => {}
    }
}

fn materialize_ts_fields(
    raw_fields: &[RawTsField],
    schema_map: &HashMap<String, &RawTsSchema>,
    visiting: &mut HashSet<String>,
    referenced_helpers: &mut HashSet<String>,
) -> Vec<SchemaField> {
    let mut out = Vec::with_capacity(raw_fields.len());
    for (pos, rf) in raw_fields.iter().enumerate() {
        let mut constraints = rf.constraints.clone();
        let mut children = Vec::new();
        let mut nested_is_array = rf.is_array_ref;
        let mut type_expr = rf.type_expr.clone();

        if !rf.inline_children.is_empty() {
            children = materialize_ts_fields(
                &rf.inline_children,
                schema_map,
                visiting,
                referenced_helpers,
            );
            type_expr = if rf.is_array_ref {
                "list[object]".to_string()
            } else {
                "object".to_string()
            };
        } else if let Some(ref_name) = &rf.referenced_type
            && let Some(target_schema) = schema_map.get(ref_name)
        {
            referenced_helpers.insert(ref_name.clone());
            if visiting.contains(ref_name) {
                constraints.insert("x-recursive".to_string(), Value::Bool(true));
            } else {
                visiting.insert(ref_name.clone());
                children = materialize_ts_fields(
                    &target_schema.fields,
                    schema_map,
                    visiting,
                    referenced_helpers,
                );
                visiting.remove(ref_name);
                nested_is_array = rf.is_array_ref;
                type_expr = if rf.is_array_ref {
                    "list[object]".to_string()
                } else {
                    "object".to_string()
                };
            }
        }

        let role = infer_role(&rf.name, None, &type_expr);
        out.push(SchemaField {
            name: rf.name.clone(),
            type_expr,
            description: rf.description.clone(),
            role,
            position: pos,
            constraints,
            children,
            nested_is_array,
            span: Some(rf.span.clone()),
        });
    }
    out
}

/// Parse TypeScript / JavaScript source code (ZERO execution!) via `oxc_parser`, extracting:
/// - Zod `z.object({ ... })` schemas (including nested variable refs and `.describe`/`.max`)
/// - `@ax-llm/ax` signatures (`ax('...')`, `s('...')`, `new AxGen('...')`)
/// - TypeScript `interface` and `type X = { ... }` object schemas
pub fn parse_typescript_str(
    src: &str,
    file: Option<&str>,
    extra_instructions: &str,
) -> Result<Vec<SchemaDocument>, ParseError> {
    let source_name = file.unwrap_or("schema.ts");
    let source_type = SourceType::from_path(source_name).unwrap_or_else(|_| SourceType::ts());
    let allocator = Allocator::default();
    let ret = Parser::new(&allocator, src, source_type).parse();
    if ret.panicked || (!ret.errors.is_empty() && ret.program.body.is_empty()) {
        let msg = ret
            .errors
            .first()
            .map(|e| e.to_string())
            .unwrap_or_else(|| "failed to parse TypeScript/JavaScript".to_string());
        return Err(ParseError::TypeScript {
            file: source_name.to_string(),
            message: msg,
        });
    }

    let line_idx = LineIndex::new(src);
    let mut raw_schemas = Vec::new();
    for stmt in &ret.program.body {
        inspect_statement(stmt, &line_idx, file, &mut raw_schemas);
    }

    let schema_map: HashMap<String, &RawTsSchema> =
        raw_schemas.iter().map(|s| (s.name.clone(), s)).collect();

    let mut referenced_helpers = HashSet::new();
    let mut materialized = Vec::new();
    for s in &raw_schemas {
        let mut visiting = HashSet::new();
        visiting.insert(s.name.clone());
        let fields = materialize_ts_fields(
            &s.fields,
            &schema_map,
            &mut visiting,
            &mut referenced_helpers,
        );
        let instructions = if !extra_instructions.is_empty() {
            extra_instructions.to_string()
        } else {
            s.instructions.clone()
        };
        materialized.push((
            s.name.clone(),
            SchemaDocument {
                name: s.name.clone(),
                fields,
                instructions,
                file: file.map(ToString::to_string),
                span: Some(s.span.clone()),
                raw_json_schema: None,
            },
        ));
    }

    let root_docs: Vec<SchemaDocument> = materialized
        .iter()
        .filter(|(name, _)| !referenced_helpers.contains(name))
        .map(|(_, doc)| doc.clone())
        .collect();

    if root_docs.is_empty() {
        Ok(materialized.into_iter().map(|(_, d)| d).collect())
    } else {
        Ok(root_docs)
    }
}

fn fix_ax_literal(expr: &Expression<'_>, editor: &mut crate::fix::Editor<'_>) {
    let expr = unwrap_ts_expr(expr);
    let Some(sig) = string_literal_value(expr) else {
        return;
    };
    let start = expr.span().start as usize + 1;
    let end = expr.span().end as usize - 1;
    // Cooked offsets are only source offsets for a verbatim literal.
    if editor.src.get(start..end) != Some(sig.as_str()) {
        return;
    }
    let Some(mut ranges) = ax_output_ranges(&sig) else {
        return;
    };
    let Some(schema) = parse_ax_signature_str(
        &sig,
        "",
        SourceSpan {
            file: None,
            line: 1,
            col: 1,
        },
    ) else {
        return;
    };
    if schema.fields.len() != ranges.len() {
        return;
    }
    for r in &mut ranges {
        r.start += start;
        r.end += start;
    }
    let keys: Vec<_> = schema.fields.into_iter().map(|f| f.name).collect();
    editor.reorder(&keys, &ranges);
}

// Visit nested objects before their containers. Dynamic property keys, spreads,
// arbitrary calls and comments between members make the parent unsafe to move.
fn visit_zod(expr: &Expression<'_>, editor: &mut crate::fix::Editor<'_>) -> bool {
    match unwrap_ts_expr(expr) {
        Expression::Identifier(_)
        | Expression::StringLiteral(_)
        | Expression::NumericLiteral(_)
        | Expression::BooleanLiteral(_)
        | Expression::NullLiteral(_) => true,
        Expression::CallExpression(call) => {
            let Expression::StaticMemberExpression(member) = unwrap_ts_expr(&call.callee) else {
                return false;
            };
            let root = is_zod_root(unwrap_ts_expr(&member.object));
            if !root
                && !matches!(
                    unwrap_ts_expr(&member.object),
                    Expression::CallExpression(_)
                )
            {
                return false;
            }
            let mut safe = root || visit_zod(&member.object, editor);
            for (i, arg) in call.arguments.iter().enumerate() {
                let Some(inner) = arg.as_expression() else {
                    return false;
                };
                if root
                    && i == 0
                    && matches!(member.property.name.as_str(), "object" | "strictObject")
                    && let Expression::ObjectExpression(obj) = unwrap_ts_expr(inner)
                {
                    safe &= fix_zod_object(obj, editor);
                } else {
                    safe &= visit_zod(inner, editor);
                }
            }
            safe
        }
        _ => false,
    }
}

fn fix_zod_object(obj: &ObjectExpression<'_>, editor: &mut crate::fix::Editor<'_>) -> bool {
    let mut names = Vec::new();
    let mut ranges = Vec::new();
    let mut cursor = obj.span.start as usize + 1;
    let mut safe = true;
    for prop in &obj.properties {
        let ObjectPropertyKind::ObjectProperty(p) = prop else {
            return false;
        };
        let Some(key) = prop_key_name(&p.key) else {
            return false;
        };
        if p.computed || p.method || p.shorthand || key.parse::<u32>().is_ok() || key == "__proto__"
        {
            return false;
        }
        let range = p.span.start as usize..p.span.end as usize;
        let gap = editor.src[cursor..range.start].trim();
        safe &= gap == if names.is_empty() { "" } else { "," };
        safe &= visit_zod(&p.value, editor);
        cursor = range.end;
        names.push(key);
        ranges.push(range);
    }
    safe &= matches!(
        editor.src[cursor..obj.span.end as usize - 1].trim(),
        "" | ","
    );
    if safe {
        editor.reorder(&names, &ranges);
    }
    safe
}

fn fix_expression(expr: &Expression<'_>, editor: &mut crate::fix::Editor<'_>) {
    let expr = unwrap_ts_expr(expr);
    if is_top_level_zod_object(expr) {
        visit_zod(expr, editor);
        return;
    }
    let args = match expr {
        Expression::CallExpression(c)
            if matches!(unwrap_ts_expr(&c.callee),
            Expression::Identifier(id) if matches!(id.name.as_str(), "ax" | "AxGen" | "axGen")) =>
        {
            &c.arguments
        }
        Expression::NewExpression(c)
            if matches!(unwrap_ts_expr(&c.callee),
            Expression::Identifier(id) if matches!(id.name.as_str(), "AxGen" | "AxSignature")) =>
        {
            &c.arguments
        }
        _ => return,
    };
    if let Some(first) = args.first().and_then(Argument::as_expression) {
        fix_ax_literal(first, editor);
    }
}

pub(crate) fn fix_typescript(
    file: &str,
    editor: &mut crate::fix::Editor<'_>,
) -> Result<(), ParseError> {
    let source_type = SourceType::from_path(file).unwrap_or_else(|_| SourceType::ts());
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, editor.src, source_type).parse();
    let fail = || ParseError::TypeScript {
        file: file.to_owned(),
        message: "cannot safely edit source with syntax errors".to_owned(),
    };
    if parsed.panicked || !parsed.errors.is_empty() {
        return Err(fail());
    }
    for stmt in &parsed.program.body {
        let vars = match stmt {
            Statement::VariableDeclaration(v) => v,
            Statement::ExportNamedDeclaration(exp) => {
                let Some(Declaration::VariableDeclaration(v)) = &exp.declaration else {
                    continue;
                };
                v
            }
            Statement::ExportDefaultDeclaration(exp) => {
                if let Some(expr) = exp.declaration.as_expression() {
                    fix_expression(expr, editor);
                }
                continue;
            }
            Statement::ExpressionStatement(es) => {
                fix_expression(&es.expression, editor);
                continue;
            }
            _ => continue,
        };
        for decl in &vars.declarations {
            if let Some(init) = &decl.init {
                fix_expression(init, editor);
            }
        }
    }
    if editor.changed() {
        let check = Parser::new(&allocator, editor.text(), source_type).parse();
        if check.panicked || !check.errors.is_empty() {
            return Err(fail());
        }
    }
    Ok(())
}
