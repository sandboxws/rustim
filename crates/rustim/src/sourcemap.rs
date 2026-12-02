//! Maps positions in generated Rust back to positions in the `.rim` source.

use crate::span::Span;

/// One emitted syntax node: bytes `start..end` of the generated Rust came from `span`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Segment {
    pub start: usize,
    pub end: usize,
    pub span: Span,
}

#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    pub segments: Vec<Segment>,
}

impl SourceMap {
    /// Find the `.rim` span for a byte range of generated Rust: the smallest
    /// emitted node that contains the whole range, or failing that its start.
    pub fn lookup(&self, start: usize, end: usize) -> Option<Span> {
        let smallest = |pred: &dyn Fn(&Segment) -> bool| {
            self.segments
                .iter()
                .filter(|s| pred(s))
                .min_by_key(|s| s.end - s.start)
                .map(|s| s.span)
        };
        smallest(&|s| s.start <= start && end <= s.end && s.end > s.start)
            .or_else(|| smallest(&|s| s.start <= start && start < s.end))
    }
}
