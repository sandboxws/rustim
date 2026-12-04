//! Line wrapping for the formatter.
//!
//! The formatter keeps the author's line breaks. This pass adds breaks to
//! lines that are wider than [`MAX_WIDTH`], at the places a person would
//! choose: between the links of a method chain, before `|>`, `or` and `and`,
//! and between the elements of a bracketed list. It works on formatted text
//! and only proposes edits; the formatter applies one only if the tokens of
//! the file stay exactly the same.

use std::collections::HashSet;

use crate::lexer::{Lexed, Tok, Token};
use crate::parser::KEYWORDS;

pub const MAX_WIDTH: usize = 100;
const INDENT: usize = 2;

/// A replacement for one line of the text.
pub struct Edit {
    /// Zero-based line number.
    pub line: usize,
    pub text: String,
}

/// A token on the line, or a bracketed group that opens and closes on it.
#[derive(Clone, Copy)]
enum Part {
    Tok(usize),
    /// The index of the opening bracket.
    Group(usize),
}

struct Line<'a> {
    src: &'a str,
    toks: &'a [Token],
    indent: usize,
}

fn is_layout(t: &Tok) -> bool {
    matches!(t, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof)
}

fn ends_operand(t: &Tok) -> bool {
    match t {
        Tok::Ident(s) => !KEYWORDS.contains(&s.as_str()) || matches!(s.as_str(), "true" | "false" | "self"),
        Tok::Num(_) | Tok::Str { .. } | Tok::Char(_) => true,
        Tok::Punct(p) => matches!(*p, ")" | "]" | "}" | "?"),
        _ => false,
    }
}

impl<'a> Line<'a> {
    fn text(&self, from: usize, to: usize) -> &'a str {
        &self.src[self.toks[from].span.start..self.toks[to].span.end]
    }

    fn is(&self, i: usize, p: &str) -> bool {
        matches!(&self.toks[i].tok, Tok::Punct(q) if *q == p)
    }

    fn word(&self, i: usize, w: &str) -> bool {
        matches!(&self.toks[i].tok, Tok::Ident(k) if k == w)
    }

    /// The tokens from `from` to `to` (inclusive), with each bracketed group
    /// as one part. `None` if a bracket in the range has no partner in it.
    fn parts(&self, from: usize, to: usize) -> Option<Vec<Part>> {
        let mut parts = Vec::new();
        let mut i = from;
        while i <= to {
            match &self.toks[i].tok {
                Tok::Punct("(" | "[" | "{") => {
                    let close = self.close_of(i, to)?;
                    parts.push(Part::Group(i));
                    i = close + 1;
                }
                Tok::Punct(")" | "]" | "}") => return None,
                _ => {
                    parts.push(Part::Tok(i));
                    i += 1;
                }
            }
        }
        Some(parts)
    }

    fn close_of(&self, open: usize, to: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (i, tok) in self.toks.iter().enumerate().take(to + 1).skip(open) {
            match &tok.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// The groups that are not inside another group of this line. Brackets
    /// whose partner is on another line are passed over.
    fn outer_groups(&self) -> Vec<(usize, usize)> {
        let mut groups = Vec::new();
        let mut i = 0;
        while i < self.toks.len() {
            if matches!(&self.toks[i].tok, Tok::Punct("(" | "[" | "{"))
                && let Some(close) = self.close_of(i, self.toks.len() - 1)
            {
                groups.push((i, close));
                i = close + 1;
            } else {
                i += 1;
            }
        }
        groups
    }

    /// Break the line before each of the given tokens.
    fn break_before(&self, at: &[usize]) -> String {
        let pad = " ".repeat(self.indent);
        let deeper = " ".repeat(self.indent + INDENT);
        let mut out = String::new();
        let mut start = 0;
        for &i in at.iter().chain(std::iter::once(&self.toks.len())) {
            out.push_str(if start == 0 { &pad } else { &deeper });
            out.push_str(self.text(start, i - 1));
            out.push('\n');
            start = i;
        }
        out.pop();
        out
    }

    /// `a.b().c().d()` at the end of the line: break before each call's dot.
    fn chain(&self, parts: &[Part]) -> Option<String> {
        let mut end = parts.len();
        if let Some(Part::Tok(i)) = parts.last()
            && self.is(*i, ",")
        {
            end -= 1;
        }
        let link = |p: &Part| match p {
            Part::Group(_) => true,
            Part::Tok(i) => match &self.toks[*i].tok {
                Tok::Ident(k) => !KEYWORDS.contains(&k.as_str()) || matches!(k.as_str(), "self" | "Self" | "await" | "crate" | "super"),
                Tok::Num(_) | Tok::Str { .. } | Tok::Char(_) => true,
                Tok::Punct(p) => matches!(*p, "." | "?" | "::"),
                _ => false,
            },
        };
        let mut start = end;
        while start > 0 && link(&parts[start - 1]) {
            start -= 1;
        }
        // What the chain is the value of: nothing, the left of `=`, or the
        // head of a block, whose lines then stand clear of its body.
        if start > 0 {
            let Part::Tok(before) = parts[start - 1] else { return None };
            let allowed = match &self.toks[before].tok {
                Tok::Punct(p) => matches!(*p, "=" | "->" | ":" | "+=" | "-=" | "*=" | "/="),
                Tok::Ident(k) => matches!(k.as_str(), "return" | "in" | "match" | "if" | "while"),
                _ => false,
            };
            if !allowed {
                return None;
            }
        }
        // A call's dot: `.name(`, or `.name[T](`.
        let mut dots = Vec::new();
        for k in start..end {
            let Part::Tok(dot) = parts[k] else { continue };
            if !self.is(dot, ".") || dot == 0 {
                continue;
            }
            let named = matches!(parts.get(k + 1), Some(Part::Tok(n)) if matches!(self.toks[*n].tok, Tok::Ident(_)));
            let called = match (parts.get(k + 2), parts.get(k + 3)) {
                (Some(Part::Group(open)), _) if self.is(*open, "(") => true,
                (Some(Part::Group(generics)), Some(Part::Group(open))) => self.is(*generics, "[") && self.is(*open, "("),
                _ => false,
            };
            if named && called && k < end {
                dots.push(dot);
            }
        }
        (dots.len() >= 2).then(|| self.break_before(&dots))
    }

    /// Break at the operators that bind most loosely: before each `|>`,
    /// `or` or `and`, which may start a line, and after each comparison or
    /// arithmetic operator, which may end one.
    fn operators(&self, parts: &[Part]) -> Option<String> {
        let top = |want: &dyn Fn(usize) -> bool| -> Vec<usize> {
            parts
                .iter()
                .filter_map(|p| match p {
                    Part::Tok(i) if *i > 0 && want(*i) => Some(*i),
                    _ => None,
                })
                .collect()
        };
        // A closure or a match arm on the line: an operator belongs to one
        // side of the arrow, and a break would hide which.
        if !top(&|i| self.is(i, "=>") || self.is(i, "->")).is_empty() {
            return None;
        }
        for at in [top(&|i| self.is(i, "|>")), top(&|i| self.word(i, "or")), top(&|i| self.word(i, "and"))] {
            if !at.is_empty() {
                return Some(self.break_before(&at));
            }
        }
        let binary = |i: usize, ops: &[&str]| {
            ops.iter().any(|op| self.is(i, op)) && ends_operand(&self.toks[i - 1].tok) && i + 1 < self.toks.len()
        };
        for ops in [&["==", "!=", "<", "<=", ">", ">="][..], &["+", "-"], &["*", "/", "%"]] {
            let at: Vec<usize> = top(&|i| binary(i, ops)).into_iter().map(|i| i + 1).collect();
            if !at.is_empty() {
                return Some(self.break_before(&at));
            }
        }
        None
    }

    /// Put each element of one group on a line of its own: the group that
    /// leaves the least on the lines before and after it.
    fn group(&self) -> Option<String> {
        let chars = |from: usize, to: usize| self.text(from, to).chars().count();
        let outside = |&(open, close): &(usize, usize)| chars(0, open).max(chars(close, self.toks.len() - 1));
        let (mut open, mut close) = self
            .outer_groups()
            .into_iter()
            .filter(|&(open, close)| close > open + 1)
            .filter(|group| self.indent + outside(group) <= MAX_WIDTH)
            // Arguments and parameters before generics and literals.
            .min_by_key(|group| (!self.is(group.0, "("), outside(group)))?;
        loop {
            let elements = self.elements(open, close)?;
            if elements.len() > 1 {
                return Some(self.one_per_line(open, close, &elements));
            }
            // A single element that ends in a group of its own:
            // `Some(Point { .. })`, `f(g(a, b))`. Break the inner one.
            let (first, last) = elements[0];
            let inner = matches!(&self.toks[last].tok, Tok::Punct(")" | "]" | "}"))
                .then(|| {
                    (first..last).find(|&i| {
                        matches!(&self.toks[i].tok, Tok::Punct("(" | "[" | "{"))
                            && self.close_of(i, last) == Some(last)
                            && self.depth_between(first, i) == 0
                    })
                })
                .flatten();
            match inner {
                Some(inner_open) if last > inner_open + 1 => {
                    open = inner_open;
                    close = last;
                }
                _ => {
                    // Worth a line of its own only if it then fits.
                    let fits = self.indent + INDENT + self.text(first, last).chars().count() <= MAX_WIDTH;
                    return fits.then(|| self.one_per_line(open, close, &elements));
                }
            }
        }
    }

    /// Bracket depth at token `i`, counted from token `from`.
    fn depth_between(&self, from: usize, i: usize) -> usize {
        let mut depth = 0usize;
        for t in &self.toks[from..i] {
            match &t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        depth
    }

    /// The elements of a group: split at its commas, or, for a comprehension,
    /// before each `for` and `if` clause. Each is a token range that takes its
    /// trailing comma along.
    fn elements(&self, open: usize, close: usize) -> Option<Vec<(usize, usize)>> {
        let parts = self.parts(open + 1, close - 1)?;
        let mut elements = Vec::new();
        let mut start = open + 1;
        for p in &parts {
            if let Part::Tok(i) = p
                && self.is(*i, ",")
            {
                elements.push((start, *i));
                start = i + 1;
            }
        }
        if start < close {
            elements.push((start, close - 1));
        }
        if elements.len() == 1 {
            let mut clauses = Vec::new();
            let mut in_clauses = false;
            for p in &parts {
                let Part::Tok(i) = p else { continue };
                let after_operand = *i > open + 1 && ends_operand(&self.toks[i - 1].tok);
                if after_operand && (self.word(*i, "for") || (in_clauses && self.word(*i, "if"))) {
                    in_clauses = true;
                    clauses.push(*i);
                }
            }
            if !clauses.is_empty() {
                let (first, last) = elements[0];
                let mut split = Vec::new();
                let mut start = first;
                for c in clauses {
                    split.push((start, c - 1));
                    start = c;
                }
                split.push((start, last));
                return Some(split);
            }
        }
        (!elements.is_empty()).then_some(elements)
    }

    fn one_per_line(&self, open: usize, close: usize, elements: &[(usize, usize)]) -> String {
        let pad = " ".repeat(self.indent);
        let deeper = " ".repeat(self.indent + INDENT);
        let mut out = format!("{pad}{}\n", self.text(0, open));
        for &(first, last) in elements {
            out.push_str(&deeper);
            out.push_str(self.text(first, last));
            out.push('\n');
        }
        out.push_str(&pad);
        out.push_str(self.text(close, self.toks.len() - 1));
        out
    }
}

/// Propose a way to break each line that is too wide. `skip` holds lines
/// (without their indentation) that are to be left alone.
pub fn edits(src: &str, lexed: &Lexed, skip: &HashSet<String>) -> Vec<Edit> {
    let line_starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let line_of = |pos: usize| line_starts.partition_point(|&s| s <= pos) - 1;
    let lines: Vec<&str> = src.split('\n').collect();

    // Lines that hold a comment, part of a multi-line token, a raw block, a
    // doc comment or an attribute are never rewritten. The body of a macro
    // on one line, `Token! { , }`, is one token: the line is broken around it.
    let mut fixed = vec![false; lines.len()];
    for c in &lexed.comments {
        for f in &mut fixed[line_of(c.span.start)..=line_of(c.span.start + c.text.len().max(1) - 1)] {
            *f = true;
        }
    }
    for &(start, end) in &lexed.raw_blocks {
        if end > start {
            for f in &mut fixed[line_of(start)..=line_of(end - 1)] {
                *f = true;
            }
        }
    }
    // Token index ranges per line.
    let mut ranges: Vec<Option<(usize, usize)>> = vec![None; lines.len()];
    for (i, t) in lexed.toks.iter().enumerate() {
        if is_layout(&t.tok) {
            continue;
        }
        let first = line_of(t.span.start);
        let last = line_of(t.span.end.max(t.span.start + 1) - 1);
        if last > first || matches!(t.tok, Tok::Doc { .. } | Tok::Attr { .. } | Tok::RawRust(_)) {
            for f in &mut fixed[first..=last] {
                *f = true;
            }
        }
        ranges[first] = Some(match ranges[first] {
            Some((a, _)) => (a, i),
            None => (i, i),
        });
    }

    let mut out = Vec::new();
    for (n, text) in lines.iter().enumerate() {
        if fixed[n] || text.chars().count() <= MAX_WIDTH || skip.contains(text.trim_start()) {
            continue;
        }
        let Some((a, b)) = ranges[n] else { continue };
        let toks = &lexed.toks[a..=b];
        if toks.iter().any(|t| is_layout(&t.tok)) {
            continue;
        }
        let line = Line { src, toks, indent: text.len() - text.trim_start_matches(' ').len() };
        // Breaks outside brackets need a line that is whole.
        let free = line.parts(0, toks.len() - 1);
        let broken = free
            .as_deref()
            .and_then(|parts| {
                let pipes = parts.iter().any(|p| matches!(p, Part::Tok(i) if line.is(*i, "|>")));
                if pipes { line.operators(parts) } else { line.chain(parts).or_else(|| line.operators(parts)) }
            })
            .or_else(|| line.group());
        if let Some(text) = broken {
            out.push(Edit { line: n, text });
        }
    }
    out
}

/// Apply edits to the text. Each replaces one line.
pub fn apply(src: &str, edits: &[&Edit]) -> String {
    let mut lines: Vec<&str> = src.split('\n').collect();
    for e in edits {
        lines[e.line] = &e.text;
    }
    lines.join("\n")
}
