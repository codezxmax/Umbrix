use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub col: usize,
    /// Source file this span belongs to: 0 is the entry file, other ids are
    /// assigned by whoever loads the modules (see `Interpreter::source_file`).
    pub file: u32,
}

impl Span {
    pub fn new(start: usize, end: usize, line: usize, col: usize) -> Self {
        Self {
            start,
            end,
            line,
            col,
            file: 0,
        }
    }

    pub fn merge(self, other: Span) -> Span {
        Span {
            start: self.start.min(other.start),
            end: self.end.max(other.end),
            line: self.line,
            col: self.col,
            file: self.file,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiagnosticKind {
    LexError,
    ParseError,
    TypeError,
    RuntimeError,
}

impl fmt::Display for DiagnosticKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiagnosticKind::LexError => write!(f, "Error léxico"),
            DiagnosticKind::ParseError => write!(f, "Error de sintaxis"),
            DiagnosticKind::TypeError => write!(f, "Error de tipos"),
            DiagnosticKind::RuntimeError => write!(f, "Error de ejecución"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub kind: DiagnosticKind,
    pub message: String,
    pub span: Span,
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn new(kind: DiagnosticKind, message: impl Into<String>, span: Span) -> Self {
        Self {
            kind,
            message: message.into(),
            span,
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn format_with_source(&self, filename: &str, source: &str) -> String {
        let mut out = String::new();
        out.push_str(&format!("{}: {}\n", self.kind, self.message));

        if self.span.line == 0 {
            if let Some(hint) = &self.hint {
                out.push_str(&format!("  ayuda: {}\n", hint));
            }
            return out;
        }

        out.push_str(&format!(
            "  --> {}:{}:{}\n",
            filename, self.span.line, self.span.col
        ));

        if let Some(line_str) = source.lines().nth(self.span.line.saturating_sub(1)) {
            let line_num = self.span.line.to_string();
            let pad = " ".repeat(line_num.len());
            out.push_str(&format!("  {} |\n", pad));
            out.push_str(&format!("  {} | {}\n", line_num, line_str));

            let col_offset = self.span.col.saturating_sub(1);
            let caret_len = self.span.end.saturating_sub(self.span.start).max(1);
            let max_len = line_str.chars().count().saturating_sub(col_offset).max(1);
            let carets = "^".repeat(caret_len.min(max_len));

            out.push_str(&format!("  {} | {}{}\n", pad, " ".repeat(col_offset), carets));
        }

        if let Some(hint) = &self.hint {
            out.push_str(&format!("  ayuda: {}\n", hint));
        }

        out
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} ({}:{}): {}",
            self.kind, self.span.line, self.span.col, self.message
        )
    }
}

impl std::error::Error for Diagnostic {}
