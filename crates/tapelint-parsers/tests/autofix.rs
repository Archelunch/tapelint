use std::path::Path;

use tapelint_core::{TapelintConfig, lint_document};
use tapelint_parsers::{fix_source, parse_source};

fn round_trip(file: &str, src: &str, expected: &str) {
    let path = Path::new(file);
    let config = TapelintConfig::default();
    let fixed = fix_source(path, src, &config).unwrap();
    assert_eq!(fixed.text, expected);
    assert_eq!(fixed.edits.is_empty(), src == expected);
    let again = fix_source(path, &fixed.text, &config).unwrap();
    assert!(again.edits.is_empty());
    assert_eq!(again.text, expected);
    if src != expected {
        let docs = parse_source(path, &fixed.text, "").unwrap();
        assert!(!docs.is_empty());
        for doc in docs {
            let report = lint_document(&doc);
            assert!(
                !report
                    .issues
                    .iter()
                    .any(|i| matches!(i.rule_id.as_str(), "TL001" | "TL002" | "TL004")),
                "{report:?}"
            );
        }
    }
}

#[test]
fn pydantic_preserves_metadata_comments_crlf_and_no_final_newline() {
    let head = "class Step(BaseModel):\r\n    \"\"\"Événements\"\"\"\r\n    ";
    let after = "after: int = Field(\r\n        description='résultat',\r\n    )  # keep";
    let before = "before: int  # input";
    round_trip(
        "step.py",
        &format!("{head}{after}\r\n    {before}"),
        &format!("{head}{before}\r\n    {after}"),
    );
}

#[test]
fn dspy_reorders_only_output_slots() {
    round_trip(
        "sig.py",
        r#"class Solve(dspy.Signature):
    answer = dspy.OutputField(desc="answer")
    question: str = dspy.InputField()
    reasoning: str = dspy.OutputField()
"#,
        r#"class Solve(dspy.Signature):
    reasoning: str = dspy.OutputField()
    question: str = dspy.InputField()
    answer = dspy.OutputField(desc="answer")
"#,
    );
}

#[test]
fn zod_nested_inline_and_parent_edits_preserve_separators() {
    round_trip(
        "z.ts",
        r#"export const X = z.object({
  "final_answer": z.number().int(),
  steps: z.array(z.strictObject({after: z.number(), before: z.number().describe("ä")})),
}).strict();"#,
        r#"export const X = z.object({
  steps: z.array(z.strictObject({before: z.number().describe("ä"), after: z.number()})),
  "final_answer": z.number().int(),
}).strict();"#,
    );
}

#[test]
fn ax_preserves_input_and_quoted_description_delimiters() {
    round_trip(
        "sig.js",
        r#"const f = ax('q:string "x -> y" -> answer:number "A, B",  reasoning:string "why, 🦋"');"#,
        r#"const f = ax('q:string "x -> y" -> reasoning:string "why, 🦋",  answer:number "A, B"');"#,
    );
    round_trip(
        "sig.ts",
        "const s = new AxSignature(`q -> final_answer:number, steps:string[]`);",
        "const s = new AxSignature(`q -> steps:string[], final_answer:number`);",
    );
}

#[test]
fn unsafe_or_unsupported_declarations_are_untouched() {
    for src in [
        "class C(BaseModel):\n    after: int = 1\n    before: int = after",
        "class C(BaseModel):\n    after: int = Field(default_factory=read)\n    before: int",
        "class C(BaseModel):\n    after: int\n    # important\n    before: int",
        "class C(BaseModel):\n    after: int; before: int",
        "class C(TypedDict):\n    after: int\n    before: int",
        "@dataclass\nclass C:\n    after: int\n    before: int",
    ] {
        round_trip("schema.py", src, src);
    }
    for src in [
        "const C = z.object({after: z.number(), ...more, before: z.number()});",
        "const C = z.object({after: z.number(), /* why */ before: z.number()});",
        "const C = z.object({after: z.number(), [foo]: z.string(), before: z.number()});",
        "const C = z.object({after: build(), before: z.number()});",
        "const C = z.object({after: z.number(), after: z.string(), before: z.number()});",
        "const C = ax(`q -> answer, reasoning ${detail}`);",
        "interface C { after: number; before: number; }",
    ] {
        round_trip("schema.ts", src, src);
    }
}

#[test]
fn invalid_source_is_never_fixed() {
    for (file, src) in [
        (
            "a.ts",
            "const s = z.object({after:z.number(),before:z.number()}); const x = ;",
        ),
        (
            "a.py",
            "class X(BaseModel):\n    after: int\n    before: int\n    x:",
        ),
        ("a.json", "{"),
    ] {
        assert!(fix_source(Path::new(file), src, &TapelintConfig::default()).is_err());
    }
}

#[test]
fn chained_custom_dependencies_override_bucket_priority_and_cycles_skip() {
    let path = Path::new("custom.py");
    let raw = "class C(BaseModel):\n    step: str\n    center: str\n    root: str\n";
    let pairs = r#"
        [[causal_pairs]]
        inputs = ["root"]
        outputs = ["center"]
        [[causal_pairs]]
        inputs = ["center"]
        outputs = ["step"]
    "#;
    let cfg = TapelintConfig::from_toml_str(pairs).unwrap();
    let fixed = fix_source(path, raw, &cfg).unwrap();
    assert_eq!(
        fixed.text,
        "class C(BaseModel):\n    root: str\n    center: str\n    step: str\n"
    );
    assert!(
        fix_source(path, &fixed.text, &cfg)
            .unwrap()
            .edits
            .is_empty()
    );
    let cycle = TapelintConfig::from_toml_str(&format!(
        "{pairs}\n[[causal_pairs]]\ninputs=['step']\noutputs=['root']"
    ))
    .unwrap();
    assert_eq!(fix_source(path, raw, &cycle).unwrap().text, raw);
}

#[test]
fn local_pointers_follow_full_path_and_preserve_shared_source_spans() {
    let src = r##"{"type":"json_schema","json_schema":{"name":"example","schema":{
        "$ref":"#/$defs/Root",
        "$defs":{
            "Root":{"properties":{
                "steps":{"type":"array","items":{"$ref":"#/definitions/Alias"}},
                "audit":{"anyOf":[{"type":"null"},{"$ref":"#/$defs/A~1B~0C"}]},
                "external":{"$ref":"https://example.org/other#/$defs/Root"}
            }},
            "A/B~C":{"properties":{
                "after":{"type":"integer"},
                "before":{"type":"integer"}
            },"required":["after","before"]}
        },
        "definitions":{"Alias":{"$ref":"#/$defs/A~1B~0C"}}
    }}}"##;
    let path = Path::new("ledger.json");
    let docs = parse_source(path, src, "").unwrap();
    let doc = &docs[0];
    assert!(doc.fields[0].nested_is_array);
    for field in &doc.fields[..2] {
        assert_eq!(field.children[0].name, "after");
        assert_eq!(field.children[0].span.as_ref().unwrap().line, 10);
    }
    assert!(doc.fields[2].children.is_empty());
    assert_eq!(
        lint_document(doc)
            .issues
            .iter()
            .filter(|i| i.rule_id == "TL001")
            .count(),
        2
    );
    let fixed = fix_source(path, src, &TapelintConfig::default()).unwrap();
    assert_eq!(fixed.edits.len(), 1);
    let parsed: serde_json::Value = serde_json::from_str(&fixed.text).unwrap();
    let step = &parsed["json_schema"]["schema"]["$defs"]["A/B~C"];
    assert_eq!(step["required"], serde_json::json!(["before", "after"]));
    assert_eq!(
        step["properties"]
            .as_object()
            .unwrap()
            .keys()
            .next()
            .unwrap(),
        "before"
    );
    assert!(lint_document(&parse_source(path, &fixed.text, "").unwrap()[0]).passed(true));
    assert!(
        fix_source(path, &fixed.text, &TapelintConfig::default())
            .unwrap()
            .edits
            .is_empty()
    );
}

#[test]
fn recursive_nullable_edges_terminate_and_report_tl010() {
    for src in [
        r##"{"$ref":"#"}"##,
        r##"{"$ref":"#/$defs/Node","$defs":{"Node":{"properties":{
        "child":{"anyOf":[{"type":"null"},{"$ref":"#/$defs/Node"}]}
    }}}}"##,
    ] {
        let docs = parse_source(Path::new("node.json"), src, "").unwrap();
        assert!(
            lint_document(&docs[0])
                .issues
                .iter()
                .any(|i| i.rule_id == "TL010" && i.message.contains("recursive"))
        );
    }
}

#[test]
fn json_fix_refuses_to_erase_duplicate_keys_even_with_unicode_escapes() {
    let raw =
        r#"{"properties":{"after":{},"before":{}},"title":"original","titl\u0065":"replacement"}"#;
    assert!(fix_source(Path::new("dup.json"), raw, &TapelintConfig::default()).is_err());
}

#[test]
fn shared_schema_graphs_have_a_bounded_expansion() {
    let mut python = "class S0(BaseModel):\n    value: int\n".to_owned();
    let mut ts = "interface S0 { value: number }\n".to_owned();
    for i in 1..24 {
        let prev = i - 1;
        python.push_str(&format!(
            "class S{i}(BaseModel):\n    a: S{prev}\n    b: S{prev}\n"
        ));
        ts.push_str(&format!("interface S{i} {{ a: S{prev}; b: S{prev} }}\n"));
    }
    for (path, src) in [("schema.py", python), ("schema.ts", ts)] {
        let error = parse_source(Path::new(path), &src, "").unwrap_err();
        assert!(error.to_string().contains("expansion limit"));
    }
}
