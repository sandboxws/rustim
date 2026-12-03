//! Source positions and compiler diagnostics.

/// A half-open byte range into a `.rim` source file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

impl Span {
    pub fn new(start: usize, end: usize) -> Self {
        Span { start, end }
    }

    pub fn to(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end) }
    }

    /// The span moved onto `text`: inside it, in order, and with whole
    /// characters at both ends.
    pub fn within(self, text: &str) -> Span {
        let mut start = self.start.min(text.len());
        while !text.is_char_boundary(start) {
            start -= 1;
        }
        let mut end = self.end.clamp(start, text.len());
        while !text.is_char_boundary(end) {
            end += 1;
        }
        Span { start, end }
    }
}

/// A syntax error found by Rustim itself, before rustc runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Diag {
    pub message: String,
    pub span: Span,
    pub help: Option<String>,
}

impl Diag {
    pub fn new(message: impl Into<String>, span: Span) -> Self {
        Diag { message: message.into(), span, help: None }
    }

    /// The code of this kind of error: `RIM0007`. Its page says more.
    pub fn code(&self) -> &'static crate::codes::Code {
        crate::codes::of_error(&self.message, self.help.as_deref())
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }
}

/// Convert a byte offset to a 1-based (line, column) pair. Columns count characters.
pub fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(src.len());
    let before = &src[..offset];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let col = src[line_start..offset].chars().count() + 1;
    (line, col)
}
