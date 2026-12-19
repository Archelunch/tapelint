use tapelint_core::SourceSpan;

/// Fast byte-offset -> 1-based `(line, col)` index for source files.
#[derive(Debug, Clone)]
pub struct LineIndex {
    line_starts: Vec<usize>,
}

impl LineIndex {
    pub fn new(src: &str) -> Self {
        let mut line_starts = vec![0usize];
        for (idx, b) in src.bytes().enumerate() {
            if b == b'\n' {
                line_starts.push(idx + 1);
            }
        }
        Self { line_starts }
    }

    /// Return 1-based `(line, col)` for a byte offset into the source string.
    pub fn line_col(&self, offset: usize) -> (usize, usize) {
        let idx = match self.line_starts.binary_search(&offset) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        };
        let line = idx + 1;
        let col = offset.saturating_sub(self.line_starts[idx]) + 1;
        (line, col)
    }

    pub fn span(&self, file: Option<&str>, offset: usize) -> SourceSpan {
        let (line, col) = self.line_col(offset);
        SourceSpan {
            file: file.map(ToString::to_string),
            line,
            col,
        }
    }
}
