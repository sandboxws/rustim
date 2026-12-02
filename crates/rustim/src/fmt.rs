//! The formatter behind `rim fmt`.
//!
//! It works on tokens, not on the syntax tree, and it keeps the author's line
//! breaks. What it changes:
//!
//! - indentation becomes two spaces per level;
//! - spacing inside a line is normalized (`a+b` becomes `a + b`);
//! - trailing whitespace goes, runs of blank lines collapse to one.
//!
//! Safety: the result is lexed again and must produce exactly the tokens of
//! the input (layout tokens included) and the same comments. Since the parser
//! sees nothing but tokens, a formatted file cannot mean something different.
//! If the check fails the formatter returns an error instead of text.

use std::collections::HashMap;

use crate::lexer::{Comment, Lexed, Tok, lex_full};
use crate::parser::KEYWORDS;
use crate::span::{Diag, Span};

const INDENT: usize = 2;

/// Something that takes up room on a line: a token or a comment.
struct Piece {
    start: usize,
    /// End of the text this piece prints.
    end: usize,
    kind: Kind,
}

#[derive(Clone, PartialEq)]
enum Kind {
    Tok(Tok),
    Comment { line: bool },
    /// The indented body of a macro: printed with its header line, not here.
    RawBody,
}

/// Indentation contexts, mirroring the lexer's.
#[derive(Clone, Copy)]
enum Ctx {
    Block(usize),
    Bracket(usize),
}

struct LineInfo {
    orig_indent: usize,
    level: usize,
    /// A line continuing a comma-separated list outside brackets (a `where`
    /// clause): it keeps its alignment with the line above.
    aligned: bool,
    /// True when the line begins a statement rather than continuing one.
    starts_stmt: bool,
}

fn is_keyword(t: &Tok) -> bool {
    matches!(t, Tok::Ident(s) if KEYWORDS.contains(&s.as_str()))
}

fn punct(t: &Tok) -> Option<&'static str> {
    match t {
        Tok::Punct(p) => Some(p),
        _ => None,
    }
}

/// A word-like token: one that needs a space between it and another word.
fn is_word(t: &Tok) -> bool {
    matches!(t, Tok::Ident(_) | Tok::Num(_) | Tok::Str { .. } | Tok::Char(_) | Tok::Attr { .. } | Tok::Doc { .. })
}

/// Whether an expression or type can end with this token, which makes a
/// following `-`, `*`, `&`, `!` or `?` a binary or postfix operator.
fn ends_operand(t: &Tok) -> bool {
    match t {
        Tok::Ident(s) => !KEYWORDS.contains(&s.as_str()) || matches!(s.as_str(), "true" | "false" | "await"),
        Tok::Num(_) | Tok::Str { .. } | Tok::Char(_) | Tok::RawGroup(_) => true,
        Tok::Punct(p) => matches!(*p, ")" | "]" | "}" | "?"),
        _ => false,
    }
}

const BINARY: &[&str] = &[
    "+", "/", "%", "^", "|", "<<", ">>", "==", "!=", "<", "<=", ">", ">=", "=", "+=", "-=", "*=", "/=", "%=",
    "^=", "&=", "|=", "<<=", ">>=", "=>", "->", "@",
];

/// What the surrounding tokens say about one token.
#[derive(Clone, Copy, Default)]
struct Flags {
    /// A prefix operator: the `-` of `-x`, the `&` of `&x`, the `?` of `?Sized`.
    prefix: bool,
    /// A brace of a `use` group, which has no inner spaces: `a.{b, c}`.
    tight: bool,
    /// A name after `.`, which is never a keyword: the `or` of `x.or(y)`.
    member: bool,
}

/// Decide the space between two neighbouring tokens. `None` keeps what the
/// author wrote.
fn space(p: &Tok, pf: Flags, n: &Tok, nf: Flags) -> Option<bool> {
    let (pp, np) = (punct(p), punct(n));
    let (p_prefix, n_prefix) = (pf.prefix, nf.prefix);

    // Closing punctuation hugs what comes before it.
    if matches!(np, Some("," | ";" | ")" | "]")) {
        return Some(false);
    }
    if np == Some("?") && !n_prefix {
        return Some(false);
    }
    if np == Some("}") {
        return Some(pp != Some("{") && !nf.tight);
    }
    if matches!(pp, Some("(" | "[")) {
        return Some(false);
    }
    if pp == Some("{") {
        return Some(!pf.tight);
    }

    // Paths and member access.
    if matches!(pp, Some("." | "::")) || matches!(np, Some("." | "::")) {
        return Some(false);
    }
    // Ranges bind tightly to their operands.
    if matches!(pp, Some(".." | "..=" | "...")) {
        return Some(false);
    }
    if matches!(np, Some(".." | "..=" | "...")) {
        if ends_operand(p) {
            return Some(false);
        }
        if matches!(pp, Some("," | "@" | "=" | "|" | "=>" | "->")) || is_keyword(p) {
            return Some(true);
        }
        return None;
    }

    if np == Some(":") {
        return Some(false);
    }
    if matches!(pp, Some(":" | "," | ";")) {
        return Some(true);
    }

    // Macro calls: `name!(...)`, `name![...]`, `name! { ... }`.
    if matches!(n, Tok::MacroBang) {
        return Some(false);
    }
    if matches!(p, Tok::MacroBang) {
        return Some(matches!(n, Tok::RawGroup(_)));
    }

    // A prefix operator hugs its operand.
    if p_prefix {
        return Some(false);
    }
    if n_prefix {
        // After another operator or a keyword, a prefix operator stands apart.
        return Some(true);
    }

    if np == Some("(") {
        return match p {
            Tok::Ident(s) if matches!(s.as_str(), "fn" | "pub") => Some(false),
            Tok::Ident(_) if is_keyword(p) && !pf.member => Some(true),
            Tok::Ident(_) => Some(false),
            Tok::Punct(")" | "]") => Some(false),
            Tok::Punct(_) => Some(true),
            _ => None,
        };
    }
    if np == Some("[") {
        return match p {
            Tok::Ident(_) if is_keyword(p) && !pf.member => None,
            Tok::Ident(_) | Tok::Punct(")" | "]") => Some(false),
            Tok::Punct(_) => Some(true),
            _ => None,
        };
    }
    if np == Some("{") {
        return Some(true);
    }

    let binary = |t: Option<&str>| t.map(|t| BINARY.contains(&t) || matches!(t, "-" | "*" | "&" | "!")).unwrap_or(false);
    if binary(pp) || binary(np) {
        return Some(true);
    }

    if is_word(p) && is_word(n) {
        return Some(true);
    }
    if matches!(pp, Some(")" | "]" | "}" | "?")) && is_word(n) {
        return Some(true);
    }
    None
}

struct Formatter<'a> {
    src: &'a str,
    line_starts: Vec<usize>,
    pieces: Vec<Piece>,
    flags: Vec<Flags>,
    /// Keyed by line number, for lines whose first token starts on them.
    lines: HashMap<usize, LineInfo>,
    /// Line ranges (inclusive) of raw bodies, with the line of their header.
    raw: Vec<(usize, usize, usize)>,
}

/// An output line. Verbatim lines come from inside strings and raw blocks
/// and are never trimmed or collapsed.
struct OutLine {
    text: String,
    verbatim: bool,
}

impl<'a> Formatter<'a> {
    fn line_of(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= pos) - 1
    }

    fn line_end(&self, line: usize) -> usize {
        match self.line_starts.get(line + 1) {
            Some(next) => next - 1,
            None => self.src.len(),
        }
    }

    fn line_text(&self, line: usize) -> &'a str {
        self.src[self.line_starts[line]..self.line_end(line)].trim_end_matches('\r')
    }

    fn orig_indent(&self, line: usize) -> usize {
        let text = self.line_text(line);
        text.len() - text.trim_start_matches(' ').len()
    }

    fn new(src: &'a str, lexed: &Lexed) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
        let mut f = Formatter { src, line_starts, pieces: Vec::new(), flags: Vec::new(), lines: HashMap::new(), raw: Vec::new() };

        for &(start, end) in &lexed.raw_blocks {
            if end > start {
                let first = f.line_of(start);
                f.raw.push((first, f.line_of(end - 1), first - 1));
            }
        }

        // Walk the tokens once to find each line's indentation level and
        // which operators are prefix operators.
        let mut ctx = vec![Ctx::Block(0)];
        let mut stmt_start = true;
        // The level of a block that has just ended, until the next token.
        let mut closed_block: Option<usize> = None;
        let mut last_line: Option<usize> = None;
        let mut cur_level = 0;
        let mut prev_real: Option<&Tok> = None;
        let mut before_prev: Option<&Tok> = None;
        // Whether the previous token can end an expression or a type.
        let mut prev_operand = false;
        let mut entries: Vec<(Piece, Flags)> = Vec::new();
        // For each open bracket: is it a `use` group, and does it hold the
        // parameters of `impl[..]` or `for[..]`?
        let mut braces: Vec<(bool, bool)> = Vec::new();
        for t in &lexed.toks {
            match &t.tok {
                Tok::Newline => {
                    stmt_start = true;
                    prev_real = None;
                    before_prev = None;
                    prev_operand = false;
                }
                Tok::Indent => {
                    let level = match ctx.last() {
                        Some(Ctx::Block(l)) => l + 1,
                        _ => cur_level + 1,
                    };
                    ctx.push(Ctx::Block(level));
                    stmt_start = true;
                    prev_real = None;
                    before_prev = None;
                    prev_operand = false;
                }
                Tok::Dedent => {
                    if let Some(Ctx::Block(l)) = ctx.last().copied()
                        && ctx.len() > 1
                    {
                        ctx.pop();
                        closed_block = Some(l);
                    }
                    stmt_start = true;
                    prev_real = None;
                    before_prev = None;
                    prev_operand = false;
                }
                Tok::Eof => {}
                tok => {
                    let line = f.line_of(t.span.start);
                    if last_line.is_none_or(|l| line > l) {
                        let closing = matches!(tok, Tok::Punct(")" | "]" | "}"));
                        let (level, starts_stmt) = match ctx.last().copied() {
                            Some(Ctx::Block(l)) if stmt_start => (l, true),
                            Some(Ctx::Block(l)) => (l + 1, false),
                            // What follows a block that ended inside brackets
                            // (an `else`, the next argument) must sit to the
                            // left of that block.
                            Some(Ctx::Bracket(l)) if closing => (l, false),
                            Some(Ctx::Bracket(l)) if closed_block.is_some() => {
                                ((l + 1).min(closed_block.unwrap_or(1).saturating_sub(1)), false)
                            }
                            Some(Ctx::Bracket(l)) => (l + 1, false),
                            None => (0, true),
                        };
                        cur_level = level;
                        let aligned = !starts_stmt
                            && matches!(ctx.last(), Some(Ctx::Block(_)))
                            && matches!(prev_real, Some(Tok::Punct(",")));
                        f.lines.insert(line, LineInfo { orig_indent: f.orig_indent(line), level, aligned, starts_stmt });
                    }
                    match tok {
                        Tok::Punct("(" | "[" | "{") => ctx.push(Ctx::Bracket(cur_level)),
                        Tok::Punct(")" | "]" | "}") => {
                            if matches!(ctx.last(), Some(Ctx::Bracket(_))) {
                                ctx.pop();
                            }
                        }
                        _ => {}
                    }
                    let mut prefix = matches!(tok, Tok::Punct("-" | "*" | "&" | "!" | "?")) && !prev_operand;
                    // `break label *x` and `break a * b` look alike without
                    // knowing the labels, so here the author's spacing decides.
                    if matches!(tok, Tok::Punct("-" | "*" | "&"))
                        && matches!(before_prev, Some(Tok::Ident(k)) if k == "break")
                        && matches!(prev_real, Some(Tok::Ident(_)))
                    {
                        let b = src.as_bytes();
                        let space_before = t.span.start > 0 && b[t.span.start - 1] == b' ';
                        let space_after = b.get(t.span.end).is_none_or(|c| c.is_ascii_whitespace());
                        prefix = space_before && !space_after;
                    }
                    let member = matches!(tok, Tok::Ident(_)) && matches!(prev_real, Some(Tok::Punct("." | "::")));
                    let (tight, decl_close) = match tok {
                        Tok::Punct("(" | "[" | "{") => {
                            let tight = matches!(tok, Tok::Punct("{")) && matches!(prev_real, Some(Tok::Punct("." | "::")));
                            let decl = matches!(tok, Tok::Punct("["))
                                && matches!(prev_real, Some(Tok::Ident(k)) if k == "for" || k == "impl");
                            braces.push((tight, decl));
                            (tight, false)
                        }
                        Tok::Punct(")" | "]" | "}") => braces.pop().unwrap_or((false, false)),
                        _ => (false, false),
                    };
                    let flags = Flags { prefix, tight, member };
                    let operand = member || (!decl_close && ends_operand(tok));
                    // The indented body of a macro is printed as raw lines.
                    let raw_body = matches!(tok, Tok::RawGroup(_)) && lexed.raw_blocks.iter().any(|&(_, e)| e == t.span.end);
                    let (end, kind) = if raw_body {
                        // Keep whatever else is on the header line (a comment).
                        let eol = f.line_end(line);
                        let rest = src[t.span.start..eol].trim_end();
                        (t.span.start + rest.len(), Kind::RawBody)
                    } else {
                        (t.span.end, Kind::Tok(tok.clone()))
                    };
                    last_line = Some(f.line_of(end.max(t.span.start + 1) - 1).max(line));
                    entries.push((Piece { start: t.span.start, end, kind }, flags));
                    // Docs and attributes are followed by a new line of code
                    // without a Newline token in between.
                    stmt_start = matches!(tok, Tok::Doc { .. } | Tok::Attr { .. });
                    closed_block = None;
                    before_prev = prev_real;
                    prev_real = if stmt_start { None } else { Some(tok) };
                    prev_operand = !stmt_start && operand;
                }
            }
        }
        for c in &lexed.comments {
            let line = c.text.starts_with("//");
            entries.push((Piece { start: c.span.start, end: c.span.start + c.text.len(), kind: Kind::Comment { line } }, Flags::default()));
        }
        entries.sort_by_key(|(p, _)| p.start);
        for (piece, flags) in entries {
            f.pieces.push(piece);
            f.flags.push(flags);
        }
        f
    }

    /// The level for a comment that starts a line.
    fn comment_level(&self, index: usize, col: usize) -> usize {
        let line = self.line_of(self.pieces[index].start);
        let next = self.pieces[index + 1..]
            .iter()
            .filter(|p| !matches!(p.kind, Kind::Comment { .. }))
            .find_map(|p| self.lines.get(&self.line_of(p.start)));
        if let Some(n) = next
            && col <= n.orig_indent
        {
            return n.level;
        }
        // Deeper than the code that follows: it closes the block above it.
        let above = (0..line)
            .rev()
            .filter_map(|l| self.lines.get(&l))
            .find(|info| info.starts_stmt && info.orig_indent <= col);
        match (above, next) {
            (Some(a), _) => a.level,
            (None, Some(n)) => n.level,
            (None, None) => 0,
        }
    }

    fn raw_block_of(&self, line: usize) -> Option<usize> {
        self.raw.iter().find(|&&(first, last, _)| line >= first && line <= last).map(|&(_, _, header)| header)
    }

    fn run(&self) -> String {
        let mut out: Vec<OutLine> = Vec::new();
        // New indentation of each header line, for shifting raw bodies.
        let mut new_indent: HashMap<usize, usize> = HashMap::new();
        let mut cur = String::new();
        let mut cur_line: Option<usize> = None;
        let mut cur_verbatim = false;
        let total_lines = self.line_starts.len();

        let emit_gap = |from: usize, to: usize, out: &mut Vec<OutLine>, new_indent: &HashMap<usize, usize>| {
            for line in from..to {
                let text = self.line_text(line);
                match self.raw_block_of(line) {
                    Some(header) if !text.trim().is_empty() => {
                        // One level under the header, keeping the body's own shape.
                        let (first, last, _) = *self.raw.iter().find(|r| r.2 == header && line >= r.0 && line <= r.1).unwrap();
                        let min = (first..=last)
                            .filter(|&l| !self.line_text(l).trim().is_empty())
                            .map(|l| self.orig_indent(l))
                            .min()
                            .unwrap_or(0);
                        let base = new_indent.get(&header).copied().unwrap_or_else(|| self.orig_indent(header));
                        let indent = base + INDENT + self.orig_indent(line) - min;
                        out.push(OutLine { text: format!("{}{}", " ".repeat(indent), text.trim_start_matches(' ')), verbatim: true });
                    }
                    Some(_) => out.push(OutLine { text: String::new(), verbatim: true }),
                    None => out.push(OutLine { text: String::new(), verbatim: false }),
                }
            }
        };

        for (i, piece) in self.pieces.iter().enumerate() {
            let line = self.line_of(piece.start);
            let text = &self.src[piece.start..piece.end];
            if cur_line != Some(line) {
                if let Some(prev) = cur_line {
                    out.push(OutLine { text: std::mem::take(&mut cur), verbatim: cur_verbatim });
                    emit_gap(prev + 1, line, &mut out, &new_indent);
                } else {
                    emit_gap(0, line, &mut out, &new_indent);
                }
                cur_verbatim = false;
                let level = match &piece.kind {
                    Kind::Comment { .. } => match self.lines.get(&line) {
                        Some(info) => info.level,
                        None => self.comment_level(i, piece.start - self.line_starts[line]),
                    },
                    _ => self.lines.get(&line).map(|l| l.level).unwrap_or(0),
                };
                let mut indent = level * INDENT;
                if let (Some(info), Some(prev)) = (self.lines.get(&line), cur_line)
                    && info.aligned
                    && let Some(&above) = new_indent.get(&prev)
                {
                    indent = (above + info.orig_indent).saturating_sub(self.orig_indent(prev)).max(indent);
                }
                new_indent.insert(line, indent);
                cur.push_str(&" ".repeat(indent));
                cur_line = Some(line);
            } else if !text.is_empty() {
                let prev = &self.pieces[i - 1];
                let had_space = prev.end < piece.start;
                let wants = match (&prev.kind, &piece.kind) {
                    (_, Kind::Comment { line: true }) => {
                        cur.push_str(if cur.trim().is_empty() { "" } else { "  " });
                        Some(false)
                    }
                    (Kind::Comment { .. }, _) | (_, Kind::Comment { .. }) => Some(true),
                    (Kind::Tok(p), Kind::Tok(n)) => space(p, self.flags[i - 1], n, self.flags[i]),
                    (_, Kind::RawBody) => Some(true),
                    _ => None,
                };
                // Text that began on an earlier line (the tail of a string)
                // is not followed by a new indent, so `cur` may be verbatim.
                if wants.unwrap_or(had_space) {
                    cur.push(' ');
                }
            }
            // A piece spanning lines is copied as written, line by line.
            let mut parts = text.split('\n');
            cur.push_str(parts.next().unwrap_or("").trim_end_matches('\r'));
            for part in parts {
                out.push(OutLine { text: std::mem::take(&mut cur), verbatim: true });
                cur.push_str(part.trim_end_matches('\r'));
                cur_verbatim = true;
                cur_line = cur_line.map(|l| l + 1);
            }
        }
        if let Some(prev) = cur_line {
            out.push(OutLine { text: cur, verbatim: cur_verbatim });
            emit_gap(prev + 1, total_lines, &mut out, &new_indent);
        }

        // Trim, collapse blank lines, and end with exactly one newline.
        let mut result = String::new();
        let mut blank_run = 0;
        let mut any = false;
        for l in &out {
            let text = if l.verbatim { l.text.as_str() } else { l.text.trim_end() };
            if text.is_empty() && !l.verbatim {
                blank_run += 1;
                continue;
            }
            if any && blank_run > 0 {
                result.push('\n');
            }
            blank_run = 0;
            any = true;
            result.push_str(text);
            result.push('\n');
        }
        // Blank lines at the end of a raw block are not part of it.
        while result.ends_with("\n\n") {
            result.pop();
        }
        result
    }
}

fn mismatch(src: &str, a: &Lexed, b: &Lexed) -> Option<Span> {
    // Trailing whitespace in a doc comment is the one thing allowed to change.
    let same = |x: &Tok, y: &Tok| match (x, y) {
        (Tok::Doc { inner: i, text: s }, Tok::Doc { inner: j, text: t }) => i == j && s.trim_end() == t.trim_end(),
        _ => x == y,
    };
    for (i, t) in a.toks.iter().enumerate() {
        match b.toks.get(i) {
            Some(u) if same(&u.tok, &t.tok) => {}
            _ => return Some(t.span),
        }
    }
    if b.toks.len() != a.toks.len() {
        return Some(Span::new(src.len(), src.len()));
    }
    let text = |c: &Comment| c.text.clone();
    for (i, c) in a.comments.iter().enumerate() {
        if b.comments.get(i).map(text) != Some(text(c)) {
            return Some(c.span);
        }
    }
    if b.comments.len() != a.comments.len() {
        return Some(Span::new(src.len(), src.len()));
    }
    None
}

/// Format Rustim source. The result has the same tokens and comments as the
/// input, or an error is returned.
pub fn format(src: &str) -> Result<String, Diag> {
    let lexed = lex_full(src)?;
    let formatted = Formatter::new(src, &lexed).run();
    let again = lex_full(&formatted)
        .map_err(|d| Diag::new(format!("formatter bug: the result does not lex ({})", d.message), Span::new(0, 0)))?;
    if let Some(span) = mismatch(src, &lexed, &again) {
        return Err(Diag::new("formatter bug: formatting would change the code here", span)
            .with_help("the file was left untouched; please report this"));
    }
    Ok(formatted)
}
