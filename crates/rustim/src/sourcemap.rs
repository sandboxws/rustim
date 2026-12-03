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

/// The identifier that `offset` is in, or at the end of.
pub fn word_at(text: &str, offset: usize) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    let offset = offset.min(bytes.len());
    let mut start = offset;
    while start > 0 && is_word(bytes[start - 1]) {
        start -= 1;
    }
    let mut end = offset;
    while end < bytes.len() && is_word(bytes[end]) {
        end += 1;
    }
    (start < end && !bytes[start].is_ascii_digit()).then_some((start, end))
}

/// Where `word` occurs as a whole identifier in `text`.
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b >= 0x80;
    text.match_indices(word)
        .map(|(i, _)| i)
        .filter(|&i| (i == 0 || !is_word(bytes[i - 1])) && bytes.get(i + word.len()).is_none_or(|b| !is_word(*b)))
        .collect()
}

/// Given the `nth` of `total` occurrences on one side, choose among `found`
/// on the other side.
fn matching(found: &[usize], nth: usize, total: usize) -> Option<usize> {
    if found.len() == total || nth < found.len() { found.get(nth).copied() } else { found.last().copied() }
}

impl SourceMap {
    /// The emitted nodes whose source span contains `start..end`, smallest first.
    fn by_source(&self, start: usize, end: usize) -> Vec<&Segment> {
        let mut found: Vec<&Segment> = self
            .segments
            .iter()
            .filter(|s| s.span.start <= start && end <= s.span.end && s.end > s.start)
            .collect();
        found.sort_by_key(|s| (s.span.end - s.span.start, s.end - s.start));
        found
    }

    /// The emitted nodes whose generated range contains `start..end`, smallest first.
    fn by_generated(&self, start: usize, end: usize) -> Vec<&Segment> {
        let mut found: Vec<&Segment> = self
            .segments
            .iter()
            .filter(|s| s.start <= start && end <= s.end && s.span.end > s.span.start)
            .collect();
        found.sort_by_key(|s| (s.end - s.start, s.span.end - s.span.start));
        found
    }

    /// The place in the `.rim` source for a place in the generated Rust
    /// where an emitted node starts, or with `end` where one ends: the start
    /// or the end of what the node was emitted from. This is how a position
    /// that is not on a name is translated, such as the start of an argument.
    pub fn edge_to_source(&self, at: usize, end: bool) -> Option<usize> {
        self.segments
            .iter()
            .filter(|s| s.end > s.start && s.span.end > s.span.start)
            .filter(|s| if end { s.end == at } else { s.start == at })
            .min_by_key(|s| s.end - s.start)
            .map(|s| if end { s.span.end } else { s.span.start })
    }

    /// Find the `.rim` span for a byte range of generated Rust, as `lookup`
    /// does, but exactly when the range is a single name: a message about an
    /// unused function then points at its name, not at the whole function.
    pub fn locate(&self, src: &str, rust: &str, start: usize, end: usize) -> Option<Span> {
        if word_at(rust, start) == Some((start, end))
            && let Some(name) = self.to_source(src, rust, start)
            && name.end > name.start
        {
            return Some(name);
        }
        self.lookup(start, end)
    }

    /// Translate the position of a name in the `.rim` source to the position
    /// of the same name in the generated Rust.
    ///
    /// Names are emitted as written and in the order written, so within the
    /// smallest node around the name, its n-th occurrence in the source is
    /// its n-th occurrence in the output.
    pub fn to_generated(&self, src: &str, rust: &str, offset: usize) -> Option<usize> {
        let (start, end) = word_at(src, offset)?;
        let word = &src[start..end];
        self.by_source(start, end).into_iter().find_map(|seg| {
            let before = occurrences(src.get(seg.span.start..seg.span.end)?, word);
            let nth = before.iter().position(|&i| seg.span.start + i == start)?;
            let found = occurrences(rust.get(seg.start..seg.end)?, word);
            let at = matching(&found, nth, before.len())?;
            Some(seg.start + at + (offset.clamp(start, end) - start))
        })
    }

    /// Translate the position of a name in the generated Rust back to the
    /// `.rim` source. Returns the range of the name there, or the start of
    /// the node it belongs to if the name is not written in the source (a
    /// derive, say).
    pub fn to_source(&self, src: &str, rust: &str, offset: usize) -> Option<Span> {
        let (start, end) = word_at(rust, offset)?;
        let word = &rust[start..end];
        let nodes = self.by_generated(start, end);
        let exact = nodes.iter().find_map(|seg| {
            let before = occurrences(rust.get(seg.start..seg.end)?, word);
            let nth = before.iter().position(|&i| seg.start + i == start)?;
            let found = occurrences(src.get(seg.span.start..seg.span.end)?, word);
            let at = matching(&found, nth, before.len())?;
            Some(Span::new(seg.span.start + at, seg.span.start + at + word.len()))
        });
        exact.or_else(|| nodes.first().map(|seg| Span::new(seg.span.start, seg.span.start)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "use std.collections.HashMap\n\nstruct Counter[a]\n  name: &a str\n  seen: HashMap[String, u32]\n\n  fn bump(mut self, word: &str) -> u32\n    let count = self.seen.entry(word.to_string()).or_insert(0)\n    *count += 1\n    *count\n\nfn main()\n  let mut counter = Counter { name: \"c\", seen: HashMap.new() }\n  let n = counter.bump(\"x\")\n  println(\"{n} {counter.name}\")\n";

    /// Map the `nth` occurrence of `word` in the source and return the Rust
    /// text from there to the end of its line.
    fn there(word: &str, nth: usize) -> String {
        let out = crate::compile(SRC).unwrap();
        let at = occurrences(SRC, word)[nth];
        let to = out.map.to_generated(SRC, &out.rust, at + 1).unwrap_or_else(|| panic!("{word} #{nth} did not map"));
        assert_eq!(&out.rust[to - 1..to - 1 + word.len()], word, "{word} #{nth} landed on the wrong text");
        // And back again.
        let back = out.map.to_source(SRC, &out.rust, to).unwrap();
        assert_eq!((back.start, back.end), (at, at + word.len()), "{word} #{nth} did not map back");
        out.rust[to - 1..].lines().next().unwrap().to_string()
    }

    #[test]
    fn names_map_to_the_same_name_in_the_output() {
        assert!(there("HashMap", 0).starts_with("HashMap;"));
        assert!(there("HashMap", 1).starts_with("HashMap<String, u32>"));
        assert!(there("HashMap", 2).starts_with("HashMap::new()"));
        assert!(there("bump", 0).starts_with("bump(&mut self, word: &str)"));
        assert!(there("seen", 0).starts_with("seen: HashMap"));
        assert!(there("seen", 1).starts_with("seen.entry("));
        assert!(there("count", 0).starts_with("count = "));
        assert!(there("count", 2).starts_with("count"));
        assert!(there("to_string", 0).starts_with("to_string()"));
        assert!(there("Counter", 1).starts_with("Counter {"));
        assert!(there("counter", 0).starts_with("counter = "));
        assert!(there("counter", 1).starts_with("counter.bump("));
        // Inside an interpolated string, which becomes a format argument.
        assert!(there("counter", 2).starts_with("counter.name"));
        assert!(there("n", 1).starts_with("n} {}\", counter.name)"));
    }

    #[test]
    fn positions_that_are_not_names_do_not_map() {
        let out = crate::compile(SRC).unwrap();
        let blank = SRC.find("\n\n").unwrap() + 1;
        assert_eq!(out.map.to_generated(SRC, &out.rust, blank), None);
        assert_eq!(word_at("a + 12", 5), None);
        assert_eq!(word_at("let total = 1", 6), Some((4, 9)));
    }
}
