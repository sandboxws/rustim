//! Where the formatter puts blank lines, and where it takes them out.
//!
//! Rust closes a block with a `}` on a line of its own; Rustim does not, so
//! nothing but a blank line shows where a block of several lines ends. The
//! rules follow the languages Rustim draws on: Rust's style guide and
//! rustfmt, PEP 8, RuboCop, ktlint and the Elixir style guide.
//!
//! 1. A blank line goes around an item of several lines, or one with docs
//!    or annotations. Items of one line may stay together. A blank line goes
//!    after the last `use`, and between a type's fields and what follows
//!    them. Fields and variants stay as they are written.
//! 2. A blank line goes after a statement or match arm of several lines that
//!    another one follows in its block.
//! 3. No blank line goes between docs or annotations and what they are on.
//! 4. No blank line goes at the start of a block, or before `else`.
//!
//! Every other blank line is the author's and stays; runs of them were
//! squeezed to one before this pass. A comment directly above a line goes
//! with it: a blank line that the line needs goes above the comment.
//!
//! The pass reads the formatted text line by line, with the levels and the
//! starts of statements that the formatter found, and the blocks of the
//! lexer's layout tokens: it needs no parse. Blank lines are not tokens, so
//! the result has the tokens of the text it was given; if it ever had not,
//! the text would be given back as it was.

use std::collections::HashMap;

use super::{Formatter, mismatch};
use crate::lexer::{Lexed, Tok, Token, lex_full};
use crate::span::Span;

/// A rule about blank lines, named when `rim fmt --check` meets a file that
/// breaks it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    AroundItem,
    AfterUse,
    AfterFields,
    AfterBlock,
    DocsOnItem,
    BlockStart,
    BeforeElse,
}

impl Rule {
    pub fn describe(self) -> &'static str {
        match self {
            Rule::AroundItem => "a blank line goes around an item of several lines, or one with docs or annotations",
            Rule::AfterUse => "a blank line goes after the last `use`",
            Rule::AfterFields => "a blank line goes between a type's fields and what follows them",
            Rule::AfterBlock => "a blank line goes after a statement of several lines",
            Rule::DocsOnItem => "no blank line goes between docs or annotations and what they are on",
            Rule::BlockStart => "no blank line goes at the start of a block",
            Rule::BeforeElse => "no blank line goes before `else`",
        }
    }
}

/// A blank line put in (`added`) or taken out, before line `line` of the
/// result, counted from 0.
#[derive(Clone, Copy, Debug)]
pub struct Change {
    pub line: usize,
    pub added: bool,
    pub rule: Rule,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Line {
    Blank,
    /// A line with code on it, or one inside a string, a block comment or
    /// a raw block that began on a line before it.
    Code,
    /// A line that holds only comments.
    Comment,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Use,
    /// Any other item: a function, a type, a test, a `rust` block, a macro
    /// called among items.
    Item,
    /// A field of a struct or union, or a variant of an enum.
    Field,
    /// `//!` or `@!(...)`, which belong to the module and not to what
    /// follows them.
    Inner,
    /// A statement, or an arm of a `match`.
    Stmt,
}

/// An item, field, statement or arm: what starts a line of code in a block.
struct Unit {
    /// Its first line: that of its docs and annotations, if it has any.
    lead: usize,
    /// The line its code starts on, and the token it starts with.
    head: usize,
    code: usize,
    level: usize,
    block: usize,
    kind: Kind,
    /// A struct, enum or union: its block holds fields, then items.
    holds_fields: bool,
    /// Those, and a `mod`, `impl`, `trait` or `extern` block: its block
    /// holds items.
    holds_items: bool,
}

/// Put in and take out blank lines by the rules. The text is formatted
/// already, with `\n` line endings.
pub(super) fn apply(text: &str) -> (String, Vec<Change>) {
    let unchanged = || (text.to_string(), Vec::new());
    let Ok(lexed) = lex_full(text) else { return unchanged() };
    let lines: Vec<&str> = text.lines().collect();
    let n = lines.len();
    if n == 0 {
        return unchanged();
    }
    let f = Formatter::new(text, &lexed);
    let class = classify(&f, &lexed, &lines);
    let indent = |l: usize| lines[l].len() - lines[l].trim_start_matches(' ').len();

    let (units, elses) = units(&f, &lexed, n);
    let is_else = {
        let mut is_else = vec![false; n];
        for &l in &elses {
            is_else[l] = true;
        }
        is_else
    };

    // Whether a unit runs over more than its first line of code: whether the
    // next line of code is its own, deeper than it, going on with it at its
    // level (a closing bracket, `else`), or inside a string it started.
    let several = |u: &Unit| {
        u.lead < u.head
            || (u.head + 1..n).find(|&l| class[l] == Line::Code).is_some_and(|l| match f.lines.get(&l) {
                Some(info) => info.level > u.level || (info.level == u.level && (!info.starts_stmt || is_else[l])),
                None => true,
            })
    };
    // The first line of a unit with the comments directly above it, at its
    // own indentation.
    let top = |u: &Unit| {
        let mut l = u.lead;
        while l > 0 && class[l - 1] == Line::Comment && indent(l - 1) == indent(u.lead) {
            l -= 1;
        }
        l
    };
    let is_item = |k: Kind| matches!(k, Kind::Use | Kind::Item);

    let mut add: HashMap<usize, Rule> = HashMap::new();
    let mut remove: HashMap<usize, Rule> = HashMap::new();

    // Rules 1 and 2, between a unit and the next one of its block.
    let mut last_of_block: HashMap<usize, usize> = HashMap::new();
    let mut first_of_block: Vec<usize> = Vec::new();
    for (i, b) in units.iter().enumerate() {
        let Some(&before) = last_of_block.get(&b.block) else {
            first_of_block.push(i);
            last_of_block.insert(b.block, i);
            continue;
        };
        last_of_block.insert(b.block, i);
        let a = &units[before];
        let rule = match (a.kind, b.kind) {
            (Kind::Field, Kind::Field) | (Kind::Use, Kind::Use) => None,
            (Kind::Field, _) => Some(Rule::AfterFields),
            (Kind::Use, _) => Some(Rule::AfterUse),
            _ if (is_item(a.kind) && several(a)) || (is_item(b.kind) && several(b)) => Some(Rule::AroundItem),
            (Kind::Stmt, _) if several(a) => Some(Rule::AfterBlock),
            _ => None,
        };
        let Some(rule) = rule else { continue };
        let at = top(b);
        if at > 0 && class[at - 1] != Line::Blank {
            add.insert(at, rule);
        }
    }

    // Rule 3: docs and annotations sit on what they are on.
    for u in &units {
        for l in (u.lead + 1..u.head).filter(|&l| class[l] == Line::Blank) {
            remove.insert(l, Rule::DocsOnItem);
        }
    }

    // Rule 4: no blank line right after the line that opens a block, nor
    // before `else`. The file's own block has no such line.
    for &i in &first_of_block {
        let u = &units[i];
        if u.block == 0 {
            continue;
        }
        let at = top(u);
        let Some(header) = (0..at).rev().find(|&l| class[l] == Line::Code) else { continue };
        for l in (header + 1..at).take_while(|&l| class[l] == Line::Blank) {
            remove.insert(l, Rule::BlockStart);
        }
    }
    for &l in &elses {
        for above in (0..l).rev().take_while(|&above| class[above] == Line::Blank) {
            remove.insert(above, Rule::BeforeElse);
        }
    }

    if add.is_empty() && remove.is_empty() {
        return unchanged();
    }
    let mut out = String::with_capacity(text.len() + add.len());
    let mut changes = Vec::new();
    let mut written = 0;
    for (l, line) in lines.iter().enumerate() {
        if let Some(&rule) = remove.get(&l) {
            changes.push(Change { line: written, added: false, rule });
            continue;
        }
        if let Some(&rule) = add.get(&l) {
            changes.push(Change { line: written, added: true, rule });
            out.push('\n');
            written += 1;
        }
        out.push_str(line);
        out.push('\n');
        written += 1;
    }
    // Blank lines are no tokens, so this cannot fail; if it ever did, the
    // text stays as it was rather than change.
    let same = lex_full(&out).ok().is_some_and(|again| mismatch(text, &lexed, &again).is_none());
    debug_assert!(same, "putting in blank lines changed the tokens of:\n{text}");
    if !same {
        return unchanged();
    }
    (out, changes)
}

/// What each line holds.
fn classify(f: &Formatter, lexed: &Lexed, lines: &[&str]) -> Vec<Line> {
    let n = lines.len();
    // Lines inside a string, a comment or an attribute that a line before
    // them started, and the lines of raw blocks.
    let mut covered = vec![false; n];
    let mut cover = |from: usize, to: usize| {
        for line in covered.iter_mut().take(to + 1).skip(from) {
            *line = true;
        }
    };
    for t in &lexed.toks {
        if !matches!(t.tok, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof) && t.span.end > t.span.start {
            cover(f.line_of(t.span.start) + 1, f.line_of(t.span.end - 1));
        }
    }
    for c in &lexed.comments {
        if !c.text.is_empty() {
            cover(f.line_of(c.span.start) + 1, f.line_of(c.span.start + c.text.len() - 1));
        }
    }
    for &(start, end) in &lexed.raw_blocks {
        if end > start {
            cover(f.line_of(start), f.line_of(end - 1));
        }
    }
    (0..n)
        .map(|l| {
            if covered[l] || f.lines.contains_key(&l) {
                Line::Code
            } else if lines[l].trim().is_empty() {
                Line::Blank
            } else {
                Line::Comment
            }
        })
        .collect()
}

/// The units of the text, in order, and the lines that start with `else`.
fn units(f: &Formatter, lexed: &Lexed, n: usize) -> (Vec<Unit>, Vec<usize>) {
    let toks = &lexed.toks;
    let mut units: Vec<Unit> = Vec::new();
    let mut elses = Vec::new();
    // The blocks that are open, innermost last. Block 0 is the file's.
    let mut open = vec![0usize];
    // For each block: the unit whose line opened it, and its last unit.
    let mut owner: Vec<Option<usize>> = vec![None];
    let mut last_in: Vec<Option<usize>> = vec![None];
    // Docs and annotations above a line of code still to come, in a block.
    let mut pending: Option<(usize, usize)> = None;
    let mut last_line: Option<usize> = None;
    for (i, t) in toks.iter().enumerate() {
        match &t.tok {
            Tok::Indent => {
                let block = owner.len();
                owner.push(last_in[*open.last().unwrap_or(&0)]);
                last_in.push(None);
                open.push(block);
                continue;
            }
            Tok::Dedent => {
                if open.len() > 1 {
                    open.pop();
                }
                continue;
            }
            Tok::Newline | Tok::Eof => continue,
            _ => {}
        }
        let line = f.line_of(t.span.start);
        let first = last_line.is_none_or(|l| line > l);
        last_line = Some(f.line_of(t.span.end.max(t.span.start + 1) - 1).max(line));
        if !first || line >= n {
            continue;
        }
        if matches!(&t.tok, Tok::Ident(k) if k == "else") {
            elses.push(line);
            continue;
        }
        let Some(info) = f.lines.get(&line) else { continue };
        // A line that goes on with a statement: a method call on the result
        // of a block, or the bracket that closes the call a block is in.
        if !info.starts_stmt || matches!(t.tok, Tok::Punct(")" | "]" | "}" | ".")) {
            continue;
        }
        let block = *open.last().unwrap_or(&0);
        // Code after the docs and annotations: this line is the unit's.
        let code = toks[i..]
            .iter()
            .position(|t| !matches!(t.tok, Tok::Attr { inner: false, .. } | Tok::Doc { inner: false, .. }))
            .map(|k| i + k)
            .filter(|&k| !matches!(toks[k].tok, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof))
            .filter(|&k| f.line_of(toks[k].span.start) == line);
        let Some(code) = code.or_else(|| matches!(t.tok, Tok::Attr { inner: true, .. } | Tok::Doc { inner: true, .. }).then_some(i)) else {
            if pending.is_none_or(|(_, b)| b != block) {
                pending = Some((line, block));
            }
            continue;
        };
        let lead = match pending.take() {
            Some((at, b)) if b == block => at,
            _ => line,
        };
        let word = item_word(toks, code).map(|(word, _)| word);
        let holds_fields = matches!(word, Some("struct" | "enum" | "union"));
        let holds_items = holds_fields || matches!(word, Some("mod" | "impl" | "trait" | "extern"));
        let among_items = owner[block].map_or(block == 0, |o| units[o].holds_items);
        let kind = match word {
            Some("use") => Kind::Use,
            Some(_) => Kind::Item,
            None if matches!(toks[code].tok, Tok::Attr { inner: true, .. } | Tok::Doc { inner: true, .. }) => Kind::Inner,
            // `macro_rules!` and the like, which make items.
            None if among_items && macro_call(toks, code) => Kind::Item,
            None if owner[block].is_some_and(|o| units[o].holds_fields) => Kind::Field,
            None => Kind::Stmt,
        };
        last_in[block] = Some(units.len());
        units.push(Unit { lead, head: line, code, level: info.level, block, kind, holds_fields, holds_items });
    }
    (units, elses)
}

/// Whether a macro's path and its `!` start at `i`: `macro_rules!`, or
/// `lazy_static.lazy_static!`.
fn macro_call(toks: &[Token], mut i: usize) -> bool {
    while matches!(toks.get(i).map(|t| &t.tok), Some(Tok::Ident(_))) {
        match toks.get(i + 1).map(|t| &t.tok) {
            Some(Tok::MacroBang) => return true,
            Some(Tok::Punct(".")) => i += 2,
            _ => return false,
        }
    }
    false
}

/// The item a line of code starts, by its keyword: `fn`, `struct`, `use`,
/// `test`, `rust` for a `rust` block, and so on, with the keyword's token.
/// `None` for a statement.
fn item_word(toks: &[Token], mut i: usize) -> Option<(&str, usize)> {
    let tok = |i: usize| toks.get(i).map(|t| &t.tok);
    let word = |i: usize| match tok(i) {
        Some(Tok::Ident(s)) => Some(s.as_str()),
        _ => None,
    };
    if matches!(tok(i), Some(Tok::RawRust(_))) {
        return Some(("rust", i));
    }
    // `pub`, `pub(crate)`, `pub(in path)`: a field after it is no item.
    if word(i) == Some("pub") {
        i += 1;
        if matches!(tok(i), Some(Tok::Punct("("))) {
            while i < toks.len() && !matches!(tok(i), Some(Tok::Punct(")"))) {
                i += 1;
            }
            i += 1;
        }
    }
    // What can stand before `fn`, `impl` or `trait`.
    while let Some(w @ ("async" | "unsafe" | "const" | "safe")) = word(i) {
        match word(i + 1) {
            Some("fn" | "async" | "unsafe" | "const" | "extern" | "impl" | "trait") => i += 1,
            // `const NAME: T = ...` is an item; `const`, `unsafe` and
            // `async` with a block are statements.
            _ => return (w == "const" && matches!(tok(i + 1), Some(Tok::Ident(_)))).then_some(("const", i)),
        }
    }
    let word = match word(i)? {
        w @ ("fn" | "struct" | "enum" | "trait" | "impl" | "use" | "mod" | "type" | "static" | "extern") => w,
        "union" if matches!(tok(i + 1), Some(Tok::Ident(_))) => "union",
        "test" if matches!(tok(i + 1), Some(Tok::Str { .. })) => "test",
        _ => return None,
    };
    Some((word, i))
}

/// The body of a function or test, as the lint about long bodies sees it.
pub(crate) struct Body {
    /// `fn name` or `test "what it checks"`.
    pub span: Span,
    pub test: bool,
    /// How many lines it runs, and whether one of them is blank.
    pub lines: usize,
    pub blank: bool,
}

/// The bodies of the functions and tests of a text with `\n` line endings,
/// nested ones too. `fn f() = x`, and a function with no body, have none.
pub(crate) fn bodies(text: &str) -> Vec<Body> {
    let Ok(lexed) = lex_full(text) else { return Vec::new() };
    let lines: Vec<&str> = text.lines().collect();
    let f = Formatter::new(text, &lexed);
    let toks = &lexed.toks;
    let last_line_of = |t: &Token| f.line_of(t.span.end.max(t.span.start + 1) - 1);
    let mut found = Vec::new();
    for unit in units(&f, &lexed, lines.len()).0 {
        let Some((word @ ("fn" | "test"), kw)) = item_word(toks, unit.code) else { continue };
        // The header ends at the first line break outside brackets, and a
        // block opens there; `fn f() = x` has an `=` before it.
        let mut depth = 0usize;
        let mut open = None;
        for (k, t) in toks.iter().enumerate().skip(kw) {
            match t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                Tok::Punct("=") | Tok::Eof if depth == 0 => break,
                Tok::Newline if depth == 0 => {
                    open = matches!(toks.get(k + 1).map(|t| &t.tok), Some(Tok::Indent)).then_some(k + 1);
                    break;
                }
                _ => {}
            }
        }
        let Some(open) = open else { continue };
        // The body ends on the last line of its last token. A `rust`
        // block's token is its keyword, and its lines are raw.
        let mut level = 0usize;
        let mut last = None;
        for t in &toks[open..] {
            match t.tok {
                Tok::Indent => level += 1,
                Tok::Dedent => {
                    level -= 1;
                    if level == 0 {
                        break;
                    }
                }
                Tok::Newline | Tok::Eof => {}
                Tok::RawRust(_) => {
                    let at = f.line_of(t.span.start);
                    let raw = lexed.raw_blocks.iter().find(|&&(start, end)| end > start && f.line_of(start) == at + 1);
                    last = Some(raw.map_or(at, |&(_, end)| f.line_of(end - 1)));
                }
                _ => last = Some(last_line_of(t)),
            }
        }
        // `open - 1` is the line break that ends the header.
        let first = last_line_of(&toks[open - 2]) + 1;
        let Some(last) = last.filter(|&last| last >= first) else { continue };
        // What to point at: the keyword and the name after it.
        let name = toks.get(kw + 1).filter(|t| !matches!(t.tok, Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof));
        found.push(Body {
            span: Span::new(toks[kw].span.start, name.map_or(toks[kw].span.end, |t| t.span.end)),
            test: word == "test",
            lines: last + 1 - first,
            blank: (first..=last).any(|l| lines.get(l).is_some_and(|line| line.trim().is_empty())),
        });
    }
    found
}
