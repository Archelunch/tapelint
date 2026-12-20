use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;
use rustpython_parser::ast::{self, Constant, Expr, Ranged, Stmt, StmtClassDef};
use rustpython_parser::{Mode, parse};
use serde_json::Value;
use tapelint_core::{FieldRole, SchemaDocument, SchemaField, SourceSpan, infer_role};

use crate::ParseError;
use crate::span::LineIndex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PyClassKind {
    Pydantic,
    Dataclass,
    TypedDict,
    DspySignature,
}

#[derive(Debug, Clone)]
struct RawPyField {
    name: String,
    type_expr: String,
    referenced_type: Option<String>,
    is_array_ref: bool,
    description: String,
    constraints: IndexMap<String, Value>,
    explicit_role: Option<FieldRole>,
    span: SourceSpan,
}

#[derive(Debug, Clone)]
struct RawPyClass {
    name: String,
    docstring: String,
    fields: Vec<RawPyField>,
    span: SourceSpan,
}

fn expr_tail_name(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Name(n) => Some(n.id.to_string()),
        Expr::Attribute(a) => Some(a.attr.to_string()),
        Expr::Call(c) => expr_tail_name(&c.func),
        Expr::Subscript(s) => expr_tail_name(&s.value),
        _ => None,
    }
}

fn has_dataclass_decorator(class_def: &StmtClassDef) -> bool {
    class_def.decorator_list.iter().any(|dec| {
        matches!(
            expr_tail_name(dec).as_deref(),
            Some("dataclass" | "pydantic_dataclass")
        )
    })
}

fn classify_class(
    class_def: &StmtClassDef,
    known_kinds: &HashMap<String, PyClassKind>,
) -> Option<PyClassKind> {
    if has_dataclass_decorator(class_def) {
        return Some(PyClassKind::Dataclass);
    }
    for base in &class_def.bases {
        if let Some(name) = expr_tail_name(base) {
            match name.as_str() {
                "BaseModel" => return Some(PyClassKind::Pydantic),
                "TypedDict" => return Some(PyClassKind::TypedDict),
                "Signature" => return Some(PyClassKind::DspySignature),
                other => {
                    if let Some(&inherited) = known_kinds.get(other) {
                        return Some(inherited);
                    }
                }
            }
        }
    }
    None
}

fn extract_string_const(expr: &Expr) -> Option<String> {
    match expr {
        Expr::Constant(c) => match &c.value {
            Constant::Str(s) => Some(s.clone()),
            _ => None,
        },
        Expr::JoinedStr(js) => {
            let mut out = String::new();
            for val in &js.values {
                if let Some(s) = extract_string_const(val) {
                    out.push_str(&s);
                }
            }
            if out.is_empty() { None } else { Some(out) }
        }
        Expr::BinOp(b) => {
            let l = extract_string_const(&b.left)?;
            let r = extract_string_const(&b.right)?;
            Some(format!("{l}{r}"))
        }
        _ => None,
    }
}

fn extract_json_const(expr: &Expr) -> Option<Value> {
    match expr {
        Expr::Constant(c) => match &c.value {
            Constant::Str(s) => Some(Value::String(s.clone())),
            Constant::Int(i) => i.to_string().parse::<i64>().ok().map(Value::from),
            Constant::Float(f) => serde_json::Number::from_f64(*f).map(Value::Number),
            Constant::Bool(b) => Some(Value::Bool(*b)),
            Constant::None => Some(Value::Null),
            _ => None,
        },
        Expr::UnaryOp(u) => {
            if matches!(u.op, ast::UnaryOp::USub)
                && let Some(val) = extract_json_const(&u.operand)
            {
                if let Some(i) = val.as_i64() {
                    return Some(Value::from(-i));
                }
                if let Some(f) = val.as_f64() {
                    return serde_json::Number::from_f64(-f).map(Value::Number);
                }
            }
            None
        }
        _ => None,
    }
}

fn extract_docstring(body: &[Stmt]) -> String {
    if let Some(Stmt::Expr(expr_stmt)) = body.first()
        && let Some(s) = extract_string_const(&expr_stmt.value)
    {
        return s.trim().to_string();
    }
    String::new()
}

/// Analyze a Python type annotation into `(type_expr, referenced_model_name, is_array)`.
fn analyze_annotation(expr: &Expr) -> (String, Option<String>, bool) {
    match expr {
        Expr::Name(n) => {
            let id = n.id.as_str();
            match id {
                "str" => ("str".to_string(), None, false),
                "int" => ("int".to_string(), None, false),
                "float" => ("float".to_string(), None, false),
                "bool" => ("bool".to_string(), None, false),
                "None" => ("null".to_string(), None, false),
                "list" | "List" | "Sequence" | "tuple" | "Tuple" => {
                    ("list".to_string(), None, false)
                }
                "dict" | "Dict" => ("object".to_string(), None, false),
                other => (other.to_string(), Some(other.to_string()), false),
            }
        }
        Expr::Constant(c) => match &c.value {
            Constant::None => ("null".to_string(), None, false),
            Constant::Str(s) => (s.clone(), Some(s.clone()), false),
            _ => ("unknown".to_string(), None, false),
        },
        Expr::Attribute(a) => {
            let attr = a.attr.to_string();
            (attr.clone(), Some(attr), false)
        }
        Expr::BinOp(b) if matches!(b.op, ast::Operator::BitOr) => {
            let mut branches = Vec::new();
            collect_bitor_branches(expr, &mut branches);
            format_union_branches(&branches)
        }
        Expr::Subscript(s) => {
            let base = expr_tail_name(&s.value).unwrap_or_default();
            match base.as_str() {
                "list" | "List" | "Sequence" | "MutableSequence" | "Iterable" | "set" | "Set" => {
                    let (inner_ty, inner_ref, _) = analyze_annotation(&s.slice);
                    (format!("list[{inner_ty}]"), inner_ref, true)
                }
                "Optional" => {
                    let (inner_ty, inner_ref, is_arr) = analyze_annotation(&s.slice);
                    (format!("optional[{inner_ty}]"), inner_ref, is_arr)
                }
                "Annotated" => {
                    if let Expr::Tuple(t) = s.slice.as_ref()
                        && let Some(first) = t.elts.first()
                    {
                        return analyze_annotation(first);
                    }
                    analyze_annotation(&s.slice)
                }
                "Union" => {
                    let branches: Vec<&Expr> = match s.slice.as_ref() {
                        Expr::Tuple(t) => t.elts.iter().collect(),
                        other => vec![other],
                    };
                    format_union_branches(&branches)
                }
                "Literal" => ("literal".to_string(), None, false),
                "dict" | "Dict" | "Mapping" => ("object".to_string(), None, false),
                other => (other.to_string(), Some(other.to_string()), false),
            }
        }
        _ => ("unknown".to_string(), None, false),
    }
}

fn collect_bitor_branches<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    if let Expr::BinOp(b) = expr
        && matches!(b.op, ast::Operator::BitOr)
    {
        collect_bitor_branches(&b.left, out);
        collect_bitor_branches(&b.right, out);
        return;
    }
    out.push(expr);
}

fn format_union_branches(branches: &[&Expr]) -> (String, Option<String>, bool) {
    let analyzed: Vec<(String, Option<String>, bool)> =
        branches.iter().map(|e| analyze_annotation(e)).collect();
    let has_null = analyzed.iter().any(|(t, _, _)| t == "null");
    let non_null: Vec<&(String, Option<String>, bool)> =
        analyzed.iter().filter(|(t, _, _)| t != "null").collect();
    if has_null && non_null.len() == 1 {
        let (t, r, arr) = non_null[0];
        return (format!("optional[{t}]"), r.clone(), *arr);
    }
    let joined = analyzed
        .iter()
        .map(|(t, _, _)| t.as_str())
        .collect::<Vec<_>>()
        .join("|");
    (format!("union[{joined}]"), None, false)
}

#[derive(Debug, Default)]
struct FieldCallMeta {
    is_dspy_input: bool,
    is_dspy_output: bool,
    description: String,
    constraints: IndexMap<String, Value>,
}

fn parse_field_call(expr: &Expr) -> FieldCallMeta {
    let mut meta = FieldCallMeta::default();
    let Expr::Call(call) = expr else {
        return meta;
    };
    let func_name = expr_tail_name(&call.func).unwrap_or_default();
    match func_name.as_str() {
        "InputField" => meta.is_dspy_input = true,
        "OutputField" => meta.is_dspy_output = true,
        _ => {}
    }

    for kw in &call.keywords {
        let Some(arg) = kw.arg.as_ref().map(|a| a.as_str()) else {
            continue;
        };
        match arg {
            "description" | "desc" => {
                if let Some(s) = extract_string_const(&kw.value) {
                    meta.description = s;
                }
            }
            "max_length" | "maxLength" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("maxLength".to_string(), v);
                }
            }
            "min_length" | "minLength" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("minLength".to_string(), v);
                }
            }
            "pattern" | "regex" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("pattern".to_string(), v);
                }
            }
            "max_items" | "maxItems" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("maxItems".to_string(), v);
                }
            }
            "min_items" | "minItems" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("minItems".to_string(), v);
                }
            }
            "ge" | "minimum" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("minimum".to_string(), v);
                }
            }
            "le" | "maximum" => {
                if let Some(v) = extract_json_const(&kw.value) {
                    meta.constraints.insert("maximum".to_string(), v);
                }
            }
            _ => {}
        }
    }
    meta
}

fn parse_annotated_field_meta(expr: &Expr) -> Option<FieldCallMeta> {
    if let Expr::Subscript(s) = expr
        && expr_tail_name(&s.value).as_deref() == Some("Annotated")
        && let Expr::Tuple(t) = s.slice.as_ref()
    {
        for elt in t.elts.iter().skip(1) {
            if matches!(elt, Expr::Call(_)) {
                return Some(parse_field_call(elt));
            }
        }
    }
    None
}

fn parse_class(
    class_def: &StmtClassDef,
    kind: PyClassKind,
    line_idx: &LineIndex,
    file: Option<&str>,
) -> RawPyClass {
    let docstring = extract_docstring(&class_def.body);
    let mut fields = Vec::new();

    for stmt in &class_def.body {
        match stmt {
            Stmt::AnnAssign(aa) => {
                let Expr::Name(target_name) = aa.target.as_ref() else {
                    continue;
                };
                let fname = target_name.id.to_string();
                if fname.starts_with('_') || fname == "model_config" {
                    continue;
                }
                let (type_expr, referenced_type, is_array_ref) = analyze_annotation(&aa.annotation);
                let mut meta = aa
                    .value
                    .as_deref()
                    .map(parse_field_call)
                    .unwrap_or_default();
                if let Some(ann_meta) = parse_annotated_field_meta(&aa.annotation) {
                    if meta.description.is_empty() {
                        meta.description = ann_meta.description;
                    }
                    for (k, v) in ann_meta.constraints {
                        meta.constraints.entry(k).or_insert(v);
                    }
                }

                // For `dspy.Signature`, skip InputField declarations; keep OutputField declarations.
                if kind == PyClassKind::DspySignature && meta.is_dspy_input {
                    continue;
                }

                let span = line_idx.span(file, usize::from(aa.range().start()));
                fields.push(RawPyField {
                    name: fname,
                    type_expr,
                    referenced_type,
                    is_array_ref,
                    description: meta.description,
                    constraints: meta.constraints,
                    explicit_role: None,
                    span,
                });
            }
            Stmt::Assign(assign) if kind == PyClassKind::DspySignature => {
                // Support untyped DSPy fields: `steps = dspy.OutputField(desc="...")`
                let meta = parse_field_call(&assign.value);
                if !meta.is_dspy_output {
                    continue;
                }
                if let Some(Expr::Name(target_name)) = assign.targets.first() {
                    let fname = target_name.id.to_string();
                    let span = line_idx.span(file, usize::from(assign.range().start()));
                    fields.push(RawPyField {
                        name: fname,
                        type_expr: "str".to_string(),
                        referenced_type: None,
                        is_array_ref: false,
                        description: meta.description,
                        constraints: meta.constraints,
                        explicit_role: None,
                        span,
                    });
                }
            }
            _ => {}
        }
    }

    let span = line_idx.span(file, usize::from(class_def.range().start()));
    RawPyClass {
        name: class_def.name.to_string(),
        docstring,
        fields,
        span,
    }
}

fn materialize_fields(
    raw_fields: &[RawPyField],
    class_map: &HashMap<String, &RawPyClass>,
    visiting: &mut HashSet<String>,
    referenced_helpers: &mut HashSet<String>,
) -> Vec<SchemaField> {
    let mut out = Vec::with_capacity(raw_fields.len());
    for (pos, rf) in raw_fields.iter().enumerate() {
        let mut constraints = rf.constraints.clone();
        let mut children = Vec::new();
        let mut nested_is_array = false;
        let mut type_expr = rf.type_expr.clone();

        if let Some(ref_name) = &rf.referenced_type
            && let Some(target_cls) = class_map.get(ref_name)
        {
            referenced_helpers.insert(ref_name.clone());
            if visiting.contains(ref_name) {
                constraints.insert("x-recursive".to_string(), Value::Bool(true));
            } else {
                visiting.insert(ref_name.clone());
                children =
                    materialize_fields(&target_cls.fields, class_map, visiting, referenced_helpers);
                visiting.remove(ref_name);
                nested_is_array = rf.is_array_ref;
                type_expr = if rf.is_array_ref {
                    "list[object]".to_string()
                } else {
                    "object".to_string()
                };
            }
        }

        let role = rf
            .explicit_role
            .unwrap_or_else(|| infer_role(&rf.name, None, &type_expr));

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

fn collect_classes_from_stmts(
    stmts: &[Stmt],
    line_idx: &LineIndex,
    file: Option<&str>,
    known_kinds: &mut HashMap<String, PyClassKind>,
    out: &mut Vec<RawPyClass>,
) {
    for stmt in stmts {
        if let Stmt::ClassDef(cls) = stmt {
            if let Some(kind) = classify_class(cls, known_kinds) {
                known_kinds.insert(cls.name.to_string(), kind);
                out.push(parse_class(cls, kind, line_idx, file));
            }
            collect_classes_from_stmts(&cls.body, line_idx, file, known_kinds, out);
        }
    }
}

/// Parse Python source code (ZERO execution!) for Pydantic BaseModel, dataclass, TypedDict,
/// and DSPy Signature definitions in exact field declaration order.
pub fn parse_python_str(
    src: &str,
    file: Option<&str>,
    extra_instructions: &str,
) -> Result<Vec<SchemaDocument>, ParseError> {
    let source_name = file.unwrap_or("<memory>.py");
    let ast_mod = parse(src, Mode::Module, source_name).map_err(|e| ParseError::Python {
        file: source_name.to_string(),
        message: e.to_string(),
    })?;
    let ast::Mod::Module(module) = ast_mod else {
        return Ok(Vec::new());
    };

    let line_idx = LineIndex::new(src);
    let mut known_kinds = HashMap::new();
    let mut raw_classes = Vec::new();
    collect_classes_from_stmts(
        &module.body,
        &line_idx,
        file,
        &mut known_kinds,
        &mut raw_classes,
    );

    let class_map: HashMap<String, &RawPyClass> =
        raw_classes.iter().map(|c| (c.name.clone(), c)).collect();

    // First materialize all classes and track which helper models are embedded as nested children.
    let mut referenced_helpers = HashSet::new();
    let mut materialized: Vec<(String, SchemaDocument)> = Vec::new();

    for cls in &raw_classes {
        if cls.fields.is_empty() {
            continue;
        }
        let mut visiting = HashSet::new();
        visiting.insert(cls.name.clone());
        let fields = materialize_fields(
            &cls.fields,
            &class_map,
            &mut visiting,
            &mut referenced_helpers,
        );
        let instructions = if !extra_instructions.is_empty() {
            extra_instructions.to_string()
        } else {
            cls.docstring.clone()
        };
        materialized.push((
            cls.name.clone(),
            SchemaDocument {
                name: cls.name.clone(),
                fields,
                instructions,
                file: file.map(ToString::to_string),
                span: Some(cls.span.clone()),
                raw_json_schema: None,
            },
        ));
    }

    // Drop helper classes that are already embedded inside an outer schema in the same file
    // so we don't double-report nested issues (unless every class is mutually recursive).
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

// A class body runs in declaration order. Only move simple fields and literal
// metadata. A factory, validator, or computed default can depend on earlier fields.
fn safe_annotation(expr: &Expr) -> bool {
    match expr {
        Expr::Name(_) | Expr::Constant(_) => true,
        Expr::Attribute(a) => safe_annotation(&a.value),
        Expr::Subscript(s) => safe_annotation(&s.value) && safe_annotation(&s.slice),
        Expr::Tuple(t) => t.elts.iter().all(safe_annotation),
        Expr::BinOp(b) if matches!(b.op, ast::Operator::BitOr) => {
            safe_annotation(&b.left) && safe_annotation(&b.right)
        }
        _ => false,
    }
}

fn fix_class(cls: &StmtClassDef, kind: PyClassKind, editor: &mut crate::fix::Editor<'_>) {
    let mut names = Vec::new();
    let mut spans = Vec::new();
    let src = editor.src;
    let mut previous = usize::from(cls.range().start());
    for (index, stmt) in cls.body.iter().enumerate() {
        if index == 0 && matches!(stmt, Stmt::Expr(e) if matches!(&*e.value, Expr::Constant(_))) {
            previous = usize::from(stmt.range().end());
            continue;
        }
        let (target, value) = match stmt {
            Stmt::AnnAssign(a) if safe_annotation(&a.annotation) => {
                (&*a.target, a.value.as_deref())
            }
            Stmt::Assign(a) if kind == PyClassKind::DspySignature && a.targets.len() == 1 => {
                (&a.targets[0], Some(&*a.value))
            }
            _ => return,
        };
        let Expr::Name(name) = target else { return };
        if name.id.starts_with('_') || name.id.as_str() == "model_config" {
            return;
        }
        let mut is_input = false;
        match value {
            Some(Expr::Call(c)) => {
                let call = expr_tail_name(&c.func);
                match (kind, call.as_deref()) {
                    (PyClassKind::DspySignature, Some("InputField")) => is_input = true,
                    (PyClassKind::DspySignature, Some("OutputField"))
                    | (PyClassKind::Pydantic, Some("Field")) => {}
                    _ => return,
                }
                if !matches!(&*c.func, Expr::Name(_) | Expr::Attribute(_))
                    || !safe_annotation(&c.func)
                    || !c.args.iter().all(|a| matches!(a, Expr::Constant(_)))
                    || !c.keywords.iter().all(|kw| {
                        kw.arg
                            .as_ref()
                            .is_some_and(|k| k.as_str() != "default_factory")
                            && matches!(kw.value, Expr::Constant(_))
                    })
                {
                    return;
                }
            }
            None | Some(Expr::Constant(_)) if kind == PyClassKind::Pydantic => {}
            _ => return,
        }
        let start = usize::from(stmt.range().start());
        let end = usize::from(stmt.range().end());
        let line_end = src[end..].find(['\r', '\n']).map_or(src.len(), |i| end + i);
        let suffix = src[end..line_end].trim();
        // Keep trailing comments attached. Skip ambiguous leading comments,
        // one-line classes, semicolon suites and continued statements.
        if (!suffix.is_empty() && !suffix.starts_with('#'))
            || src[previous..start].contains('#')
            || !src[previous..start].contains('\n')
            || !src[..start]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .trim()
                .is_empty()
        {
            return;
        }
        previous = line_end;
        if !is_input {
            names.push(name.id.to_string());
            spans.push(start..line_end);
        }
    }
    editor.reorder(&names, &spans);
}

pub(crate) fn fix_python(
    file: &str,
    editor: &mut crate::fix::Editor<'_>,
) -> Result<(), ParseError> {
    let parse_module = |src: &str| {
        parse(src, Mode::Module, file).map_err(|e| ParseError::Python {
            file: file.to_owned(),
            message: e.to_string(),
        })
    };
    let ast::Mod::Module(module) = parse_module(editor.src)? else {
        return Ok(());
    };
    let mut known = HashMap::new();
    for stmt in &module.body {
        if let Stmt::ClassDef(cls) = stmt
            && let Some(kind @ (PyClassKind::Pydantic | PyClassKind::DspySignature)) =
                classify_class(cls, &known)
        {
            known.insert(cls.name.to_string(), kind);
            fix_class(cls, kind, editor);
        }
    }
    if editor.changed() {
        parse_module(editor.text())?;
    }
    Ok(())
}
