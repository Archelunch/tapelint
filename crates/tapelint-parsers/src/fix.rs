//! In-memory edits shared by the CLI and editors. No source is evaluated.
use std::ops::Range;
use std::path::Path;

use tapelint_core::{TapelintConfig, fix_json_schema_order, fixer::CausalOrder};

use crate::{ParseError, SourceKind, python, typescript};

pub struct SourceFix {
    pub text: String,
    pub edits: Vec<String>,
}

pub(crate) struct Editor<'a> {
    pub src: &'a str,
    order: CausalOrder,
    result: SourceFix,
    focus: Option<usize>,
}

impl Editor<'_> {
    pub fn changed(&self) -> bool {
        !self.result.edits.is_empty()
    }
    pub fn text(&self) -> &str {
        &self.result.text
    }

    /// Children are visited before parents. Each permutation preserves the total
    /// byte length, so enclosing and sibling AST ranges remain valid.
    pub fn reorder(&mut self, keys: &[String], spans: &[Range<usize>]) {
        if let Some(offset) = self.focus
            && (self.changed() || !spans.iter().any(|s| s.contains(&offset)))
        {
            return;
        }
        let Some(indices) = self.order.permutation(keys) else {
            return;
        };
        let text = &mut self.result.text;
        let mut replacement = String::new();
        let start = spans[0].start;
        let mut cursor = start;
        for (slot, &source) in spans.iter().zip(&indices) {
            replacement.push_str(&text[cursor..slot.start]);
            replacement.push_str(&text[spans[source].clone()]);
            cursor = slot.end;
        }
        text.replace_range(start..cursor, &replacement);
        let new_keys: Vec<_> = indices.iter().map(|&i| &keys[i]).collect();
        self.result
            .edits
            .push(format!("reordered {keys:?} -> {new_keys:?}"));
    }
}

/// Return a complete replacement, after validating source syntax. No file I/O.
pub fn fix_source(
    path: &Path,
    src: &str,
    config: &TapelintConfig,
) -> Result<SourceFix, ParseError> {
    fix_source_at(path, src, config, None)
}

/// Restrict a quick fix to the field list containing the diagnostic byte offset.
pub fn fix_source_at(
    path: &Path,
    src: &str,
    config: &TapelintConfig,
    focus: Option<usize>,
) -> Result<SourceFix, ParseError> {
    let file = path.to_string_lossy();
    let kind = SourceKind::from_path(path)
        .ok_or_else(|| ParseError::UnsupportedExtension(path.to_path_buf()))?;
    if kind == SourceKind::Json {
        let fixed = fix_json_schema_order(src, config).map_err(|e| ParseError::Json {
            file: file.to_string(),
            message: e.to_string(),
        })?;
        if focus.is_some() && fixed.edits.len() > 1 {
            // Nested JSON rewrites without a unique target belong to Fix All.
            return Ok(SourceFix {
                text: src.to_owned(),
                edits: Vec::new(),
            });
        }
        return Ok(SourceFix {
            text: fixed.fixed_json,
            edits: fixed.edits,
        });
    }
    let mut editor = Editor {
        focus,
        src,
        order: CausalOrder::new(config),
        result: SourceFix {
            text: src.to_owned(),
            edits: Vec::new(),
        },
    };
    match kind {
        SourceKind::Python => python::fix_python(&file, &mut editor)?,
        SourceKind::TypeScript => typescript::fix_typescript(&file, &mut editor)?,
        SourceKind::Json => unreachable!(),
    }
    Ok(editor.result)
}
