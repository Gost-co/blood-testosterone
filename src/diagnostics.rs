//! Source spans and compiler diagnostics.

use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub file: String,
    pub lo: usize,
    pub hi: usize,
    pub line: usize,
}

impl Span {
    pub fn merge(&self, other: &Span) -> Span {
        Span { file: self.file.clone(), lo: self.lo.min(other.lo), hi: self.hi.max(other.hi), line: self.line.min(other.line) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    pub message: String,
    pub span: Span,
    pub hint: Option<String>,
    pub severity: Severity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl Diagnostic {
    pub fn error(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self { code, message: message.into(), span, hint: None, severity: Severity::Error }
    }
    pub fn warning(code: &'static str, message: impl Into<String>, span: Span) -> Self {
        Self { code, message: message.into(), span, hint: None, severity: Severity::Warning }
    }
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    /// Render with line/column information using the source text of the file.
    pub fn render(&self, source: &str) -> String {
        let sev = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        let (line, col, line_text) = line_at(source, self.span.lo);
        let mut out = format!("{}[{}]: {}", sev, self.code, self.message);
        out.push_str(&format!("\n  --> {}:{}:{}", self.span.file, line, col));
        if !line_text.is_empty() {
            out.push_str(&format!("\n   |\n {:>3} | {}\n   | {}^", line, line_text, " ".repeat(col.saturating_sub(1))));
        }
        if let Some(h) = &self.hint {
            out.push_str(&format!("\n   = hint: {}", h));
        }
        out
    }
}

fn line_at(src: &str, offset: usize) -> (usize, usize, String) {
    let mut line = 1usize;
    let mut line_start = 0usize;
    for (i, b) in src.bytes().enumerate() {
        if i >= offset {
            break;
        }
        if b == b'\n' {
            line += 1;
            line_start = i + 1;
        }
    }
    let rest = &src[line_start.min(src.len())..];
    let text = rest.split('\n').next().unwrap_or("").trim_end_matches('\r').to_string();
    (line, offset.saturating_sub(line_start) + 1, text)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics(pub Vec<Diagnostic>);

impl Diagnostics {
    pub fn new() -> Self { Self(Vec::new()) }
    pub fn push(&mut self, d: Diagnostic) { self.0.push(d); }
    pub fn extend(&mut self, other: Diagnostics) { self.0.extend(other.0); }
    pub fn has_errors(&self) -> bool {
        self.0.iter().any(|d| d.severity == Severity::Error)
    }
    pub fn is_empty(&self) -> bool { self.0.is_empty() }
}

impl fmt::Display for Diagnostics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for d in &self.0 {
            writeln!(f, "{}", d.message)?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostics {}
