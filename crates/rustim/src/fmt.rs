//! The formatter behind `rim fmt`.
//!
//! It works on tokens, not on the syntax tree, and it keeps the author's line
//! breaks. What it changes:
//!
//! - indentation becomes two spaces per level;
//! - spacing inside a line is normalized (`a+b` becomes `a + b`);
//! - trailing whitespace goes, runs of blank lines collapse to one;
//! - blank lines go where a block of several lines ends, and around items,
//!   and out from the start of a block (the `blank` module has the rules).
//!
//! Safety: the result is lexed again and must produce exactly the tokens of
//! the input (layout tokens included) and the same comments. Since the parser
//! sees nothing but tokens, a formatted file cannot mean something different.
//! If the check fails the formatter returns an error instead of text.

use std::collections::HashMap;

use crate::lexer::{Comment, Lexed, Tok, Token, lex_full};
use crate::parser::KEYWORDS;
use crate::span::{Diag, Span};

/// The width past which the formatter breaks a line.
pub use crate::wrap::MAX_WIDTH;

mod blank;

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
    /// Inside a `where` clause, the line where the predicate before this
    /// line starts: a predicate lines up with that one, and a line that
    /// continues a predicate stays to the right of it.
    anchor: Option<usize>,
    /// The line starts with `where`.
    where_head: bool,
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
    "^=", "&=", "|=", "<<=", ">>=", "=>", "->", "@", "|>",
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
    /// A name right after a prefix `&`: a variable (`&items[0]`) or a
    /// lifetime (`&a [u8]`).
    borrowed: bool,
    /// The name of an operator function: the `+` of `fn +(own self, ...)`.
    fn_name: bool,
    /// The `(` of a trailing closure's parameters: `fold(1, 2) (a, b) => ...`.
    closure_head: bool,
}

/// Whether the statement that token `from` is part of ends by opening an
/// indented block.
fn opens_block(toks: &[Token], from: usize) -> bool {
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(from) {
        match &t.tok {
            Tok::Punct("(" | "[" | "{") => depth += 1,
            Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
            Tok::Indent if depth == 0 => return true,
            Tok::Newline if depth == 0 => return matches!(toks.get(i + 1).map(|t| &t.tok), Some(Tok::Indent)),
            Tok::Dedent | Tok::Eof if depth == 0 => return false,
            _ => {}
        }
    }
    false
}

/// Whether the `(` at `open` closes just before `=>`, with a call's `)`
/// right before it: the parameters of a trailing closure.
fn opens_trailing_closure(toks: &[Token], open: usize) -> bool {
    if !matches!(open.checked_sub(1).map(|i| &toks[i].tok), Some(Tok::Punct(")"))) {
        return false;
    }
    let mut depth = 0usize;
    for (i, t) in toks.iter().enumerate().skip(open) {
        match &t.tok {
            Tok::Punct("(" | "[" | "{") => depth += 1,
            Tok::Punct(")" | "]" | "}") => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    // `=>` at once, or after a return type: `(x: u8) -> u8 =>`.
                    let mut rest = toks[i + 1..].iter().map(|t| &t.tok);
                    return match rest.next() {
                        Some(Tok::Punct("=>")) => true,
                        Some(Tok::Punct("->")) => rest
                            .take_while(|t| !matches!(t, Tok::Newline | Tok::Eof | Tok::Punct("," | "=")))
                            .any(|t| matches!(t, Tok::Punct("=>"))),
                        _ => false,
                    };
                }
            }
            Tok::Newline | Tok::Eof => return false,
            _ => {}
        }
    }
    false
}

/// Decide the space between two neighbouring tokens. `None` keeps what the
/// author wrote.
fn space(p: &Tok, pf: Flags, n: &Tok, nf: Flags) -> Option<bool> {
    let (pp, np) = (punct(p), punct(n));
    let (p_prefix, n_prefix) = (pf.prefix, nf.prefix);

    // An open range before a comprehension clause: `for x in 1.. if odd(x)`.
    if matches!(pp, Some(".." | "..=")) && matches!(n, Tok::Ident(k) if k == "if" || k == "for") {
        return Some(true);
    }
    // An operator function is written like any other: `fn +(own self)`.
    if nf.fn_name {
        return Some(true);
    }
    if pf.fn_name && matches!(np, Some("(" | "[")) {
        return Some(false);
    }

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

    // A `.` where an operand starts is the closure shorthand `.name`, and
    // stands apart as any operand would: `f(a, .b)`, `.x > 0 and .ok`.
    if np == Some(".") && !matches!(pp, Some("." | "::")) && !ends_operand(p) && !pf.member {
        return Some(!p_prefix);
    }
    // Paths and member access.
    if matches!(pp, Some("." | "::")) || matches!(np, Some("." | "::")) {
        return Some(false);
    }
    // Ranges bind tightly to their operands, and to nothing else: `3.. = n`
    // would read `3..= n`.
    if matches!(pp, Some(".." | "..=" | "...")) {
        let apart = matches!(np, Some(op) if BINARY.contains(&op))
            || matches!(n, Tok::Ident(k) if matches!(k.as_str(), "then" | "else" | "and" | "or" | "as" | "in"));
        return Some(apart);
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

    if np == Some("(") && nf.closure_head {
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
            // `&items[0]` or `&a [u8]`: only the author knows which.
            Tok::Ident(_) if pf.borrowed => None,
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
    /// For each raw block: the indentation its lines share, and which of
    /// its lines start inside a string. Those are text, not layout.
    raw_shape: Vec<(usize, Vec<bool>)>,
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

    /// The indentation of a line as the lexer counts it: the spaces before
    /// its text, after a stray carriage return if there is one, which starts
    /// the count again.
    fn orig_indent(&self, line: usize) -> usize {
        let text = self.line_text(line);
        let blank = &text[..text.len() - text.trim_start_matches([' ', '\r']).len()];
        blank.len() - blank.rfind('\r').map_or(0, |at| at + 1)
    }

    /// The spaces at the start of a line of raw text. The lexer does not
    /// read such a line, and takes its indentation as it is written: a
    /// carriage return there is the start of the text.
    fn raw_indent(&self, line: usize) -> usize {
        let text = self.line_text(line);
        text.len() - text.trim_start_matches(' ').len()
    }

    fn new(src: &'a str, lexed: &Lexed) -> Self {
        let mut line_starts = vec![0];
        line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
        let mut f = Formatter { src, line_starts, pieces: Vec::new(), flags: Vec::new(), lines: HashMap::new(), raw: Vec::new(), raw_shape: Vec::new() };

        // The line each line belongs to: one that a string over several
        // lines runs on to is part of the line the string starts on (spec 2).
        let mut home: Vec<usize> = (0..f.line_starts.len()).collect();
        for t in &lexed.toks {
            if matches!(t.tok, Tok::Str { .. }) && t.span.end > t.span.start {
                let (from, to) = (f.line_of(t.span.start), f.line_of(t.span.end - 1));
                for line in from + 1..=to {
                    home[line] = home[from];
                }
            }
        }
        for &(start, end) in &lexed.raw_blocks {
            if end > start {
                let first = f.line_of(start);
                let last = f.line_of(end - 1);
                // The header is the line of code before the block.
                f.raw.push((first, last, home[first - 1]));
                let mut scan = crate::lexer::StringLines::default();
                let mut inside = Vec::new();
                let mut min = usize::MAX;
                for line in first..=last {
                    let text = f.line_text(line);
                    inside.push(scan.inside());
                    if !scan.inside() && !text.trim().is_empty() {
                        min = min.min(f.raw_indent(line));
                    }
                    scan.line(text);
                }
                f.raw_shape.push((if min == usize::MAX { 0 } else { min }, inside));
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
        let mut after_ref = false;
        // Inside a `where` clause, the line where its last predicate starts.
        let mut where_pred: Option<usize> = None;
        for (index, t) in lexed.toks.iter().enumerate() {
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
                            // A line that continues the head of a block
                            // stands clear of the block's body.
                            Some(Ctx::Block(l))
                                if !matches!(tok, Tok::Ident(k) if k == "where")
                                    && !matches!(prev_real, Some(Tok::Punct(",")))
                                    && opens_block(&lexed.toks, index) =>
                            {
                                (l + 2, false)
                            }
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
                        let where_head = matches!(tok, Tok::Ident(k) if k == "where");
                        let mut anchor = None;
                        if starts_stmt {
                            where_pred = None;
                        }
                        if where_head {
                            where_pred = Some(line);
                        } else if let Some(pred) = where_pred {
                            anchor = Some(pred);
                            if aligned {
                                where_pred = Some(line);
                            }
                        }
                        f.lines.insert(line, LineInfo { orig_indent: f.orig_indent(line), level, aligned, anchor, where_head, starts_stmt });
                    } else if matches!(tok, Tok::Ident(k) if k == "where") {
                        // A `where` after the start of a line: where its
                        // predicates start is not known here.
                        where_pred = None;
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
                    // `-> !` and `: !` before `=`, `=>`, `,` or the end of
                    // the line: the never type, which has no operand.
                    if matches!(tok, Tok::Punct("!"))
                        && matches!(
                            lexed.toks.get(index + 1).map(|t| &t.tok),
                            None | Some(
                                Tok::Punct("=" | "=>" | "," | ")" | "]" | "}" | ";" | "{")
                                    | Tok::Newline
                                    | Tok::Indent
                                    | Tok::Dedent
                                    | Tok::Eof
                            )
                        )
                    {
                        prefix = false;
                    }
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
                    let borrowed = matches!(tok, Tok::Ident(_)) && after_ref;
                    after_ref = prefix && matches!(tok, Tok::Punct("&"));
                    let fn_name = matches!(prev_real, Some(Tok::Ident(k)) if k == "fn")
                        && match tok {
                            Tok::Punct(p) => *p != "(",
                            Tok::Ident(k) => k == "not",
                            _ => false,
                        };
                    let closure_head =
                        matches!(tok, Tok::Punct("(")) && opens_trailing_closure(&lexed.toks, index);
                    let flags = Flags { prefix, tight, member, borrowed, fn_name, closure_head };
                    let operand = member || (!decl_close && ends_operand(tok));
                    // The indented body of a macro is printed as raw lines.
                    let raw_body = matches!(tok, Tok::RawGroup(_)) && lexed.raw_blocks.iter().any(|&(_, e)| e == t.span.end);
                    let (start, end, kind) = if raw_body {
                        // Keep whatever else is on the header line (a comment),
                        // without the spaces before it: the printer puts its own.
                        let eol = f.line_end(line);
                        let rest = src[t.span.start..eol].trim_end();
                        let spaces = rest.len() - rest.trim_start_matches(' ').len();
                        (t.span.start + spaces, t.span.start + rest.len(), Kind::RawBody)
                    } else {
                        (t.span.start, t.span.end, Kind::Tok(tok.clone()))
                    };
                    last_line = Some(f.line_of(end.max(t.span.start + 1) - 1).max(line));
                    entries.push((Piece { start, end, kind }, flags));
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
        // A comment on the header line of a macro's raw body is printed
        // with the header, which keeps the rest of its line.
        let headers: Vec<(usize, usize)> =
            entries.iter().filter(|(p, _)| matches!(p.kind, Kind::RawBody)).map(|(p, _)| (p.start, p.end)).collect();
        for c in &lexed.comments {
            if headers.iter().any(|&(start, end)| c.span.start >= start && c.span.start < end) {
                continue;
            }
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
        // Deeper than the code that follows: it closes the block above it,
        // the block of a statement line no deeper than the comment that no
        // line after it leaves. A closure's body may be written as far left
        // as the statement it is in (spec 2), and its block ends with the
        // bracket that closes the call.
        let mut lowest = usize::MAX;
        let mut above = None;
        for info in (0..line).rev().filter_map(|l| self.lines.get(&l)) {
            if info.starts_stmt && info.orig_indent <= col && info.level <= lowest {
                above = Some(info);
                break;
            }
            lowest = lowest.min(info.level);
        }
        // Never less deep than the code that follows: there the comment
        // would be read as that code's on the next run, and move again.
        match (above, next) {
            (Some(a), Some(n)) => a.level.max(n.level),
            (Some(a), None) => a.level,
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
        // Where the predicate on a line of a `where` clause starts.
        let mut predicate_column: HashMap<usize, usize> = HashMap::new();
        let mut cur = String::new();
        let mut cur_line: Option<usize> = None;
        let mut cur_verbatim = false;
        let total_lines = self.line_starts.len();

        let emit_gap = |from: usize, to: usize, out: &mut Vec<OutLine>, new_indent: &HashMap<usize, usize>| {
            for line in from..to {
                let text = self.line_text(line);
                match self.raw_block_of(line) {
                    Some(header) => {
                        // One level under the header, keeping the body's own shape.
                        let at = self.raw.iter().position(|r| r.2 == header && line >= r.0 && line <= r.1).unwrap();
                        let (min, inside) = &self.raw_shape[at];
                        let base = new_indent.get(&header).copied().unwrap_or_else(|| self.orig_indent(header));
                        if inside[line - self.raw[at].0] {
                            // A line of a string keeps its text to the letter,
                            // behind the indentation that the block is given.
                            let kept = &text[(*min).min(self.raw_indent(line))..];
                            out.push(OutLine { text: format!("{}{}", " ".repeat(base + INDENT), kept), verbatim: true });
                        } else if text.trim().is_empty() {
                            out.push(OutLine { text: String::new(), verbatim: true });
                        } else {
                            let indent = base + INDENT + self.raw_indent(line) - min;
                            out.push(OutLine { text: format!("{}{}", " ".repeat(indent), text.trim_start_matches(' ')), verbatim: true });
                        }
                    }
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
                        None => self.comment_level(i, self.orig_indent(line)),
                    },
                    _ => self.lines.get(&line).map(|l| l.level).unwrap_or(0),
                };
                let mut indent = level * INDENT;
                if let (Some(info), Some(prev)) = (self.lines.get(&line), cur_line) {
                    // In a `where` clause a predicate lines up with the one
                    // before it, not with a line that continues that one.
                    let from = info.anchor.unwrap_or(prev);
                    if info.aligned
                        && let Some(&above) = new_indent.get(&from)
                    {
                        indent = (above + info.orig_indent).saturating_sub(self.orig_indent(from)).max(indent);
                    } else if let Some(anchor) = info.anchor
                        && let Some(&column) = predicate_column.get(&anchor)
                    {
                        // A predicate continued on more lines: its bounds
                        // stay to the right of where it starts.
                        indent = indent.max(column + INDENT);
                    }
                }
                if let Some(info) = self.lines.get(&line) {
                    if info.where_head {
                        predicate_column.insert(line, indent + "where ".len());
                    } else if info.aligned && info.anchor.is_some() {
                        predicate_column.insert(line, indent);
                    }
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
                    (_, Kind::RawBody) => {
                        // Two spaces before a comment, as on any other line.
                        if text.starts_with("//") {
                            cur.push(' ');
                        }
                        Some(true)
                    }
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
    // A byte order mark stays where it is, and the text after it is formatted.
    if let Some(text) = src.strip_prefix('\u{feff}') {
        let mark = '\u{feff}'.len_utf8();
        return format(text).map(|out| format!("\u{feff}{out}")).map_err(|mut diag| {
            diag.span = Span::new(diag.span.start + mark, diag.span.end + mark);
            diag
        });
    }
    // A file with Windows line endings is formatted as if it had `\n`, and
    // keeps the line endings it had. rustc reads `\r\n` as `\n`, in strings
    // too, so this changes no program.
    if src.contains("\r\n") {
        let crlf = src.find('\n').is_some_and(|at| src[..at].ends_with('\r'));
        return match format_lf(&src.replace("\r\n", "\n")) {
            Ok(text) if crlf => Ok(text.replace('\n', "\r\n")),
            Ok(text) => Ok(text),
            Err(mut diag) => {
                diag.span = Span::new(with_carriage_returns(src, diag.span.start), with_carriage_returns(src, diag.span.end));
                Err(diag)
            }
        };
    }
    format_lf(src)
}

/// Where `offset`, in `src` with each `\r\n` made `\n`, is in `src`.
fn with_carriage_returns(src: &str, offset: usize) -> usize {
    let mut removed = 0;
    for (at, _) in src.match_indices("\r\n") {
        if at - removed > offset {
            break;
        }
        removed += 1;
    }
    offset + removed
}

/// Where formatting first changes `src`, for `rim fmt --check`: the line,
/// counted from 1, and the rule about blank lines that changes it there, if
/// one does. `None` when formatting changes nothing, or cannot be done.
pub fn first_change(src: &str) -> Option<(usize, Option<&'static str>)> {
    let text = src.strip_prefix('\u{feff}').unwrap_or(src).replace("\r\n", "\n");
    let (formatted, changes) = format_noted(&text).ok()?;
    if formatted == text {
        return None;
    }
    let (old, new): (Vec<&str>, Vec<&str>) = (text.lines().collect(), formatted.lines().collect());
    let at = (0..old.len().max(new.len())).find(|&i| old.get(i) != new.get(i)).unwrap_or(old.len().saturating_sub(1));
    // A blank line put in shows as an empty line of the result, one taken
    // out as an empty line of the source.
    let added = new.get(at).is_some_and(|line| line.is_empty());
    Some((at + 1, changes.iter().find(|c| c.line == at && c.added == added).map(|c| c.rule.describe())))
}

/// The bodies of the functions and tests of a file, for the lints, with
/// spans in the file as it is: after its byte order mark, and with its
/// `\r\n` line endings.
pub(crate) fn bodies(src: &str) -> Vec<blank::Body> {
    let mark = if src.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 };
    let text = &src[mark..];
    let mut found = blank::bodies(&text.replace("\r\n", "\n"));
    for body in &mut found {
        body.span = Span::new(mark + with_carriage_returns(text, body.span.start), mark + with_carriage_returns(text, body.span.end));
    }
    found
}

fn format_lf(src: &str) -> Result<String, Diag> {
    format_noted(src).map(|(text, _)| text)
}

/// Format text with `\n` line endings, and say which blank lines the rules
/// put in or took out.
fn format_noted(src: &str) -> Result<(String, Vec<blank::Change>), Diag> {
    let lexed = lex_full(src)?;
    let formatted = Formatter::new(src, &lexed).run();
    let again = lex_full(&formatted)
        .map_err(|d| Diag::new(format!("formatter bug: the result does not lex ({})", d.message), Span::new(0, 0)))?;
    if let Some(span) = mismatch(src, &lexed, &again) {
        return Err(Diag::new("formatter bug: formatting would change the code here", span)
            .with_help("the file was left untouched; please report this"));
    }
    // Blank lines last: `wrap_long_lines` compares what the file compiles
    // to, and the generated Rust has the blank lines of the file.
    Ok(blank::apply(&wrap_long_lines(src, &lexed, formatted, again)))
}

/// What a file means: the Rust it is translated to, as a file of a project
/// or else as a single-file program. `None` if it is neither.
fn meaning(src: &str) -> Option<String> {
    crate::compile(src).or_else(|_| crate::compile_script(src)).ok().map(|out| out.rust)
}

/// Break the lines that are wider than the limit. A break is kept only if
/// the file still has exactly the tokens it had and, if it compiled, still
/// compiles to the same Rust: a few rules of the language look at line
/// breaks (a trailing closure with a one-line body ends on its line), so
/// equal tokens are not enough. The worst this can do is leave a long line
/// as it is.
fn wrap_long_lines(src: &str, original: &Lexed, mut text: String, mut lexed: Lexed) -> String {
    // Translated only once a break is tried, so a file without long lines
    // costs nothing more.
    let before = std::cell::OnceCell::new();
    // Re-indent a candidate, and accept it if nothing but layout changed.
    let accept = |candidate: &str| -> Option<(String, Lexed)> {
        let tokens = lex_full(candidate).ok()?;
        if mismatch(src, original, &tokens).is_some() {
            return None;
        }
        let tidy = Formatter::new(candidate, &tokens).run();
        let tokens = lex_full(&tidy).ok()?;
        if mismatch(src, original, &tokens).is_some() {
            return None;
        }
        match before.get_or_init(|| meaning(src)) {
            Some(rust) if meaning(&tidy).as_ref() != Some(rust) => None,
            _ => Some((tidy, tokens)),
        }
    };
    let mut refused: std::collections::HashSet<String> = std::collections::HashSet::new();
    // Each round breaks a line once; a line that is still too wide is
    // broken further in the next, until nothing changes, so that the result
    // is formatted already. A line can need a break for each level it is
    // nested, and the parser bounds that: the rounds are bounded with it.
    for _ in 0..crate::depth::LIMIT {
        let edits = crate::wrap::edits(&text, &lexed, &refused);
        if edits.is_empty() {
            break;
        }
        let all: Vec<&crate::wrap::Edit> = edits.iter().collect();
        if let Some((tidy, tokens)) = accept(&crate::wrap::apply(&text, &all)) {
            if tidy == text {
                break;
            }
            (text, lexed) = (tidy, tokens);
            continue;
        }
        let (start, refusals) = (text.clone(), refused.len());
        // One of them changes the meaning. Take them one at a time, from
        // the bottom, so the line numbers above stay good.
        for edit in edits.iter().rev() {
            let line = text.split('\n').nth(edit.line).unwrap_or("").trim_start().to_string();
            match accept(&crate::wrap::apply(&text, &[edit])) {
                Some((tidy, tokens)) => (text, lexed) = (tidy, tokens),
                None => {
                    refused.insert(line);
                }
            }
        }
        if text == start && refused.len() == refusals {
            break;
        }
    }
    text
}
