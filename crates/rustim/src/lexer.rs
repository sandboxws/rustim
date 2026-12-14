//! Lexer: turns `.rim` text into tokens, including the layout tokens
//! (`Newline`, `Indent`, `Dedent`) that stand in for Rust's braces and semicolons.
//!
//! Layout rules:
//! - Inside `()`, `[]` or `{}` newlines mean nothing, with two exceptions that
//!   open an indented block: a line ending in `=>` (a closure body), and a
//!   line deeper than the one holding a block keyword such as `match` or `if`.
//! - Outside brackets a deeper line opens a block, a shallower line closes blocks.
//! - A line continues the previous one when the previous line ends in a binary
//!   operator, `,` or `=`, or when the line itself starts with `.`, `and`, `or`
//!   or `where`.

use crate::span::{Diag, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum StrKind {
    /// `"..."`
    Plain,
    /// `f"..."`, becomes `format!`
    Format,
    /// `b"..."`, `r"..."`, `r#"..."#`, `c"..."`: passed through untouched
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    Num(String),
    /// `raw` is the literal exactly as Rust wants it (without the `f` of an f-string).
    Str { kind: StrKind, raw: String },
    Char(String),
    Punct(&'static str),
    /// The `!` of a macro call such as `json!(...)`.
    MacroBang,
    /// A macro body captured verbatim as Rust tokens, with its delimiters.
    RawGroup(String),
    /// The body of a `rust` block, verbatim.
    RawRust(String),
    /// An attribute, already in Rust spelling (the part between `#[` and `]`).
    Attr { inner: bool, text: String },
    Doc { inner: bool, text: String },
    Newline,
    Indent,
    Dedent,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

/// A `//` or `/* */` comment. Comments are not tokens: they are collected on
/// the side so the emitter and the formatter can put them back.
#[derive(Clone, Debug, PartialEq)]
pub struct Comment {
    pub span: Span,
    pub text: String,
    /// True when nothing but whitespace precedes the comment on its line.
    pub own_line: bool,
    /// True when code follows the comment on the line it ends on: in
    /// `/* last */ )` the comment stands before the `)`.
    pub code_after: bool,
    /// Column of the comment (its indentation, for an own-line comment).
    pub col: usize,
    /// Where the last real token before the comment ends.
    pub prev_code_end: usize,
}

#[derive(Clone, Copy, Debug)]
enum Ctx {
    Block(usize),
    /// Inside `()`, `[]` or `{}`. `opener` is the indentation of the line on
    /// which a block keyword (`match`, `if`, a loop, ...) was last seen in the
    /// current element, if that keyword can still open an indented block;
    /// `of_if` says that the keyword is `if`.
    /// `then_form` is set once `if ... then` was used, whose `else` does not.
    /// `before_if` is what `opener` and `of_if` were before the last `if`,
    /// which `then` puts back: in `match if c then a else b`, the `match`
    /// opens a block.
    Bracket { opener: Option<usize>, of_if: bool, then_form: bool, before_if: Option<(usize, bool)> },
}

const PUNCTS: &[&str] = &[
    "..=", "...", "<<=", ">>=", "::", "->", "=>", "==", "!=", "<=", ">=", "+=", "-=", "*=", "/=",
    "%=", "^=", "&=", "|=", "|>", "<<", ">>", "..", "(", ")", "[", "]", "{", "}", ",", ":", ";", ".",
    "=", "<", ">", "+", "-", "*", "/", "%", "^", "&", "|", "?", "!", "@", "#", "$", "~",
];

/// Where the block comment that starts at `start` ends, after its `*/`,
/// over as many lines as it takes, if it does. Block comments nest.
fn comment_end_over_lines(src: &str, start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = start;
    while at < src.len() {
        let rest = &src[at..];
        if rest.starts_with("/*") {
            depth += 1;
            at += 2;
        } else if rest.starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return Some(at);
            }
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    pos: usize,
    toks: Vec<Token>,
    /// The brackets open after the tokens so far, innermost last.
    open: Vec<OpenBracket>,
    ctx: Vec<Ctx>,
    line_indent: usize,
    comments: Vec<Comment>,
    raw_blocks: Vec<(usize, usize)>,
}

/// A bracket among the tokens that is not closed yet.
struct OpenBracket {
    /// The index of its token.
    at: usize,
    /// The commas directly inside it so far.
    commas: usize,
    /// Whether a line ended directly inside it.
    broken: bool,
}

/// Everything the lexer learns about a file.
pub struct Lexed {
    pub toks: Vec<Token>,
    /// Comments in source order. They are not tokens.
    pub comments: Vec<Comment>,
    /// Byte ranges of the indented lines captured verbatim by a `rust` block
    /// or by a macro with an indented raw body.
    pub raw_blocks: Vec<(usize, usize)>,
}

/// Follows Rust text line by line, and says whether the next line starts
/// inside a string or a block comment that began on a line before it: such
/// a line is kept as it is, wherever it starts.
#[derive(Default)]
pub struct StringLines {
    /// How many `/* ... */` comments are open.
    comments: usize,
    /// The string that is open: whether it is raw, and its number of `#`s.
    string: Option<(bool, usize)>,
}

impl StringLines {
    pub fn inside(&self) -> bool {
        self.string.is_some() || self.comments > 0
    }

    /// Take one line, without its line break.
    pub fn line(&mut self, line: &str) {
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if let Some((raw, hashes)) = self.string {
                match b[i] {
                    b'\\' if !raw => i += 1,
                    b'"' if b[i + 1..].iter().take(hashes).filter(|&&c| c == b'#').count() == hashes => {
                        self.string = None;
                        i += hashes;
                    }
                    _ => {}
                }
                i += 1;
                continue;
            }
            let next = b.get(i + 1).copied();
            if self.comments > 0 {
                if b[i] == b'/' && next == Some(b'*') {
                    self.comments += 1;
                    i += 1;
                } else if b[i] == b'*' && next == Some(b'/') {
                    self.comments -= 1;
                    i += 1;
                }
                i += 1;
                continue;
            }
            match b[i] {
                b'/' if next == Some(b'/') => return,
                b'/' if next == Some(b'*') => {
                    self.comments = 1;
                    i += 1;
                }
                b'\'' => {
                    // A char literal ('a', '\n'); anything else is a lifetime.
                    if next == Some(b'\\') {
                        i += 2;
                        while i < b.len() && b[i] != b'\'' {
                            i += 1;
                        }
                    } else if let Some(c) = line[i + 1..].chars().next()
                        && b.get(i + 1 + c.len_utf8()) == Some(&b'\'')
                    {
                        i += 1 + c.len_utf8();
                    }
                }
                b'"' => {
                    // Count the `#`s of a raw string: r"..", r#".."#, br##".."##.
                    let mut hashes = 0;
                    while i > hashes && b[i - 1 - hashes] == b'#' {
                        hashes += 1;
                    }
                    let raw = i > hashes && b[i - 1 - hashes] == b'r';
                    self.string = Some((raw, if raw { hashes } else { 0 }));
                }
                _ => {}
            }
            i += 1;
        }
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, Diag> {
    lex_full(src).map(|l| l.toks)
}

/// Like [`lex`], and also returns the comments in source order.
pub fn lex_with_comments(src: &str) -> Result<(Vec<Token>, Vec<Comment>), Diag> {
    lex_full(src).map(|l| (l.toks, l.comments))
}

pub fn lex_full(src: &str) -> Result<Lexed, Diag> {
    let mut lx = Lexer {
        src,
        b: src.as_bytes(),
        // A byte order mark, which some editors write, is not text.
        pos: if src.starts_with('\u{feff}') { '\u{feff}'.len_utf8() } else { 0 },
        toks: Vec::new(),
        open: Vec::new(),
        ctx: vec![Ctx::Block(0)],
        line_indent: 0,
        comments: Vec::new(),
        raw_blocks: Vec::new(),
    };
    // An error is often one byte wide (`at..at + 1`). Where a wider
    // character starts there, or the text ends, that is not a place in the
    // text: a caller that slices the source with it would panic.
    lx.run().map_err(|mut diag| {
        diag.span = diag.span.within(src);
        diag
    })?;
    Ok(Lexed { toks: lx.toks, comments: lx.comments, raw_blocks: lx.raw_blocks })
}

/// Words that Rust reserves and Rustim does not (Appendix A.2): names in
/// Rustim, written `r#gen` in Rust.
const RUST_RESERVED: &[&str] = &[
    "abstract", "become", "box", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual",
    "yield",
];

// ---- The code in the braces of a format string -----------------------------
//
// Spec 9: the braces of a format string hold code on one line, and that code
// may have literals of its own, which are read whole: `"{pad('"')}"`, and
// format strings with braces of their own, `"{f"{x:?}"}"`. The lexer finds
// the end of a format string with these, and the emitter the code in its
// braces, so that the two read it alike.

/// Where the character literal at `at` ends: after `'a'`, `'"'`, `'\''`,
/// `'\x41'` or `'\u{1F600}'`. `None` when none starts there.
pub(crate) fn char_literal_end(s: &str, at: usize) -> Option<usize> {
    let rest = s.get(at + 1..)?;
    let mut chars = rest.char_indices();
    let close = match chars.next()? {
        (_, '\'' | '\n') => return None,
        (_, '\\') => match chars.next()? {
            (i, 'u') => i + rest[i..].find('}')? + 1,
            (i, 'x') => i + 3,
            (i, e) => i + e.len_utf8(),
        },
        (_, c) => c.len_utf8(),
    };
    rest.get(close..)?.starts_with('\'').then_some(at + 1 + close + 1)
}

/// Where the string at `quote`, its opening quote, ends when read plainly:
/// a backslash escapes what follows unless the string is raw, and a raw
/// string ends at a quote followed by its `hashes`.
pub(crate) fn plain_string_end(b: &[u8], quote: usize, raw: bool, hashes: usize) -> Option<usize> {
    let mut p = quote + 1;
    while p < b.len() {
        match b[p] {
            b'\\' if !raw => p += 2,
            b'"' => {
                let tail = &b[p + 1..];
                if tail.len() >= hashes && tail[..hashes].iter().all(|&c| c == b'#') {
                    return Some(p + 1 + hashes);
                }
                p += 1;
            }
            _ => p += 1,
        }
    }
    None
}

/// How deep format strings may stand in the braces of one another. One that
/// is deeper is read plainly, which keeps the reading on the stack.
const FORMAT_NESTING: usize = 16;

/// Where the format string at `quote`, its opening quote, ends: each `{...}`
/// in it holds code, read by `code_end`. `None` when it does not read that
/// way, and it is then read plainly.
pub(crate) fn format_string_end(s: &str, quote: usize) -> Option<usize> {
    format_string_in(s, quote, 0)
}

/// The length of the escape `\u{...}` at `at`, its backslash. Its braces
/// hold the number of a character, and no code.
pub(crate) fn unicode_escape_len(b: &[u8], at: usize) -> Option<usize> {
    if b.get(at + 1) != Some(&b'u') || b.get(at + 2) != Some(&b'{') {
        return None;
    }
    let digits = b.get(at + 3..)?.iter().take_while(|c| c.is_ascii_hexdigit() || **c == b'_').count();
    (b.get(at + 3 + digits) == Some(&b'}')).then_some(4 + digits)
}

/// `format_string_end` for a format string in the braces of `nesting` others.
fn format_string_in(s: &str, quote: usize, nesting: usize) -> Option<usize> {
    if nesting > FORMAT_NESTING {
        return None;
    }
    let b = s.as_bytes();
    let mut p = quote + 1;
    while p < b.len() {
        match b[p] {
            b'\\' => p += unicode_escape_len(b, p).unwrap_or(2),
            b'"' => return Some(p + 1),
            b'{' if b.get(p + 1) == Some(&b'{') => p += 2,
            b'{' => p = read_code_in(s, p + 1, |b, p, depth| depth == 0 && b[p] == b'}', nesting + 1)? + 1,
            _ => p += 1,
        }
    }
    None
}

/// Where the code that starts at `from`, after the `{` of a format string,
/// ends: after its `}`. `None` when the line ends first.
pub(crate) fn code_end(s: &str, from: usize) -> Option<usize> {
    read_code(s, from, |b, p, depth| depth == 0 && b[p] == b'}').map(|p| p + 1)
}

/// Read the code that starts at `from`, on one line, calling `at` with the
/// position of each byte outside its literals and the number of brackets
/// open there. The reading stops at the first place where `at` says so,
/// which is returned. Each literal is read whole, and a string as the lexer
/// would read it where it stands: the first argument of `println(...)` is
/// a format string. `None` when the code ends first: at the end of the line
/// or of the text, or at a bracket it did not open.
pub(crate) fn read_code(s: &str, from: usize, at: impl FnMut(&[u8], usize, usize) -> bool) -> Option<usize> {
    read_code_in(s, from, at, 0)
}

/// `read_code` for code in the braces of `nesting` format strings.
fn read_code_in(
    s: &str,
    from: usize,
    mut at: impl FnMut(&[u8], usize, usize) -> bool,
    nesting: usize,
) -> Option<usize> {
    let b = s.as_bytes();
    // The brackets open. For the `(` of a call of a formatting builtin, the
    // index of its format string among the arguments, and the commas so far.
    let mut open: Vec<(u8, Option<usize>, usize)> = Vec::new();
    let mut p = from;
    while p < b.len() {
        if at(b, p, open.len()) {
            return Some(p);
        }
        let start = p;
        p = match b[p] {
            b'\n' => return None,
            // Rust's spelling of a quote in the code, `{lookup(\"key\")}`, is
            // read too: a backslash goes with what follows it.
            b'\\' => p + 1 + s[p + 1..].chars().next().map_or(0, char::len_utf8),
            b'\'' => char_literal_end(s, p).unwrap_or(p + 1),
            b'"' => {
                let format = matches!(open.last(), Some(&(b'(', Some(index), commas)) if index == commas)
                    && matches!(b[from..p].iter().rev().find(|&&c| c != b' '), Some(b'(' | b','));
                let end = if format { format_string_in(s, p, nesting) } else { None };
                end.or_else(|| plain_string_end(b, p, false, 0))?
            }
            b'f' | b'b' | b'c' | b'r' if !s[..p].chars().next_back().is_some_and(is_ident_char) => {
                prefixed_string_end(s, p, nesting).unwrap_or(p + 1)
            }
            // A comment may hold any text, a bracket or a quote included.
            b'/' if b.get(p + 1) == Some(&b'*') => block_comment_end(b, p)?,
            c @ (b'(' | b'[' | b'{') => {
                let format = if c == b'(' { format_call_before(&s[from..p]) } else { None };
                open.push((c, format, 0));
                p + 1
            }
            b')' | b']' | b'}' => {
                open.pop()?;
                p + 1
            }
            b',' => {
                if let Some(bracket) = open.last_mut() {
                    bracket.2 += 1;
                }
                p + 1
            }
            _ => p + 1,
        };
        if b[start..p.min(b.len())].contains(&b'\n') {
            return None;
        }
    }
    None
}

/// Where the block comment at `p` ends, after its `*/`: block comments
/// nest. `None` when the line ends first.
fn block_comment_end(b: &[u8], p: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut q = p;
    while q < b.len() && b[q] != b'\n' {
        if b[q..].starts_with(b"/*") {
            depth += 1;
            q += 2;
        } else if b[q..].starts_with(b"*/") {
            depth -= 1;
            q += 2;
            if depth == 0 {
                return Some(q);
            }
        } else {
            q += 1;
        }
    }
    None
}

/// Where the code of a line starts in `b`, the line from its first
/// character on: after the block comments that start it, and the spaces
/// after them. A comment that the line does not close is code here.
fn code_after_comments(b: &[u8]) -> usize {
    let mut p = 0;
    while b[p..].starts_with(b"/*")
        && let Some(end) = block_comment_end(b, p)
    {
        p = end;
        while matches!(b.get(p), Some(b' ' | b'\t')) {
            p += 1;
        }
    }
    p
}

/// The comments that are all there is in `text`, the rest of a line, and
/// where each starts and ends in it. `None` when it has code, or a block
/// comment that the line does not close.
fn only_comments(text: &str) -> Option<Vec<(usize, usize)>> {
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut p = 0;
    while p < b.len() {
        match b[p] {
            c if c.is_ascii_whitespace() => p += 1,
            b'/' if b.get(p + 1) == Some(&b'/') => {
                out.push((p, text.trim_end().len()));
                break;
            }
            b'/' if b.get(p + 1) == Some(&b'*') => {
                let end = block_comment_end(b, p)?;
                out.push((p, end));
                p = end;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Where the string with a prefix at `p` ends: `f"..."`, `b"..."`,
/// `c"..."`, `r"..."`, `r#"..."#`, `br"..."` or `cr"..."`. `None` when no
/// such string starts there.
fn prefixed_string_end(s: &str, p: usize, nesting: usize) -> Option<usize> {
    let b = s.as_bytes();
    if b[p] == b'f' {
        return (b.get(p + 1) == Some(&b'"'))
            .then(|| format_string_in(s, p + 1, nesting).or_else(|| plain_string_end(b, p + 1, false, 0)))?;
    }
    let mut q = p + usize::from(matches!(b[p], b'b' | b'c'));
    let raw = b.get(q) == Some(&b'r');
    q += usize::from(raw);
    let hashes = if raw { b[q..].iter().take_while(|&&c| c == b'#').count() } else { 0 };
    q += hashes;
    if b.get(q) != Some(&b'"') {
        return None;
    }
    plain_string_end(b, q, raw, hashes)
}

/// For the code before a `(`, which ends where the `(` stands: the index of
/// the format string among the arguments, if it is the call of a formatting
/// builtin. A method call or a path is none: `out.write(...)`, but a
/// range ends in no method: `0..format(...)`.
fn format_call_before(code: &str) -> Option<usize> {
    let code = code.trim_end_matches(' ');
    let name_at = code.char_indices().rev().find(|&(_, c)| !is_ident_char(c)).map_or(0, |(i, c)| i + c.len_utf8());
    let before = code[..name_at].trim_end_matches(' ');
    let method = before.ends_with('.') && !before.ends_with("..");
    if method || before.ends_with("::") {
        return None;
    }
    crate::resolve::format_arg_index(&code[name_at..])
}

/// The binary operators that may join the operands of an attribute's value,
/// longest first.
const ATTR_VALUE_OPERATORS: &[&str] = &[
    "..=", "==", "!=", "<=", ">=", "&&", "||", "<<", ">>", "..", "+", "-", "*", "/", "%", "^", "&", "|", "<", ">",
    "and", "or", "as",
];

fn is_ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}

fn is_ident_char(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

impl<'a> Lexer<'a> {
    fn push(&mut self, tok: Tok, start: usize, end: usize) {
        match &tok {
            Tok::Punct("(" | "[" | "{") => self.open.push(OpenBracket { at: self.toks.len(), commas: 0, broken: false }),
            Tok::Punct(")" | "]" | "}") => {
                self.open.pop();
            }
            Tok::Punct(",") => {
                if let Some(top) = self.open.last_mut() {
                    top.commas += 1;
                }
            }
            Tok::Newline | Tok::Indent | Tok::Dedent => {
                if let Some(top) = self.open.last_mut() {
                    top.broken = true;
                }
            }
            _ => {}
        }
        self.toks.push(Token { tok, span: Span::new(start, end) });
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn comment(&mut self, start: usize, end: usize) {
        let line_start = self.src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let own_line = self.src[line_start..start].trim().is_empty();
        let code_after = only_comments(&self.src[end..self.eol(end)]).is_none();
        let prev_code_end = self
            .toks
            .iter()
            .rev()
            .find(|t| !matches!(t.tok, Tok::Newline | Tok::Indent | Tok::Dedent))
            .map(|t| t.span.end)
            .unwrap_or(0);
        self.comments.push(Comment {
            span: Span::new(start, end),
            text: self.src[start..end].trim_end().to_string(),
            own_line,
            code_after,
            col: start - line_start,
            prev_code_end,
        });
    }

    fn eol(&self, from: usize) -> usize {
        self.src[from..].find('\n').map(|i| from + i).unwrap_or(self.src.len())
    }

    fn run(&mut self) -> Result<(), Diag> {
        let mut at_line_start = true;
        loop {
            if at_line_start {
                at_line_start = false;
                if !self.line_start()? {
                    break;
                }
            }
            while self.pos < self.b.len() && (self.b[self.pos] == b' ' || self.b[self.pos] == b'\r') {
                self.pos += 1;
            }
            if self.pos >= self.b.len() {
                break;
            }
            let rest = &self.src[self.pos..];
            if rest.starts_with('\n') {
                self.pos += 1;
                at_line_start = true;
            } else if rest.starts_with('\t') {
                self.pos += 1;
            } else if rest.starts_with("//") {
                let end = self.eol(self.pos);
                self.comment(self.pos, end);
                self.pos = end;
            } else if rest.starts_with("/*") {
                let start = self.pos;
                self.block_comment()?;
                self.comment(start, self.pos);
            } else {
                self.token()?;
            }
        }
        let end = self.src.len();
        self.newline_if_needed(end);
        while self.ctx.len() > 1 {
            match self.ctx.pop() {
                Some(Ctx::Block(_)) => self.push(Tok::Dedent, end, end),
                _ => return Err(Diag::new("unclosed bracket at end of file", Span::new(end, end))),
            }
        }
        self.push(Tok::Eof, end, end);
        Ok(())
    }

    fn block_comment(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        self.pos = comment_end_over_lines(self.src, start)
            .ok_or_else(|| Diag::new("unterminated block comment", Span::new(start, start + 2)))?;
        Ok(())
    }

    /// Where a line that starts at `p` ends, if it holds only comments,
    /// block comments and maybe a line comment after them. Such a line is
    /// no line of code: its comments are kept, and its indentation does
    /// not count (spec 2).
    fn comments_only(&mut self, p: usize) -> Option<usize> {
        let mut at = p;
        let mut found = Vec::new();
        let end = loop {
            while at < self.b.len() && matches!(self.b[at], b' ' | b'\t' | b'\r') {
                at += 1;
            }
            let rest = &self.src[at..];
            if rest.is_empty() || rest.starts_with('\n') {
                break at;
            }
            if rest.starts_with("//") {
                let end = self.eol(at);
                found.push((at, end));
                break end;
            }
            if !rest.starts_with("/*") {
                return None;
            }
            let end = comment_end_over_lines(self.src, at)?;
            found.push((at, end));
            at = end;
        };
        for (start, end) in found {
            self.comment(start, end);
        }
        Some(end)
    }

    /// Handle indentation at the start of a line. Returns false at end of file.
    fn line_start(&mut self) -> Result<bool, Diag> {
        loop {
            let mut p = self.pos;
            let mut indent = 0;
            let mut tab_at = None;
            while p < self.b.len() {
                match self.b[p] {
                    b' ' => indent += 1,
                    b'\t' => tab_at = Some(p),
                    _ => break,
                }
                p += 1;
            }
            if p >= self.b.len() {
                self.pos = p;
                return Ok(false);
            }
            if self.b[p] == b'\n' || self.b[p] == b'\r' {
                self.pos = p + 1;
                continue;
            }
            let rest = &self.src[p..];
            let eol = self.eol(p);
            if rest.starts_with("//") {
                let outer_doc = rest.starts_with("///") && !rest.starts_with("////");
                let inner_doc = rest.starts_with("//!");
                if outer_doc || inner_doc {
                    self.layout(indent, rest, p)?;
                    let text = self.src[p + 3..eol].trim_end_matches('\r').to_string();
                    self.push(Tok::Doc { inner: inner_doc, text }, p, eol);
                } else {
                    self.comment(p, eol);
                }
                self.pos = eol;
                continue;
            }
            if rest.starts_with("/*")
                && let Some(end) = self.comments_only(p)
            {
                self.pos = end;
                continue;
            }
            if let Some(t) = tab_at {
                return Err(Diag::new("tabs are not allowed for indentation", Span::new(t, t + 1))
                    .with_help("indent with spaces"));
            }
            self.pos = p;
            self.line_indent = indent;
            self.layout(indent, rest, p)?;
            // `rust`, maybe with comments after it, opens a raw block of the
            // lines deeper than it. With no such lines it is the name `rust`.
            let comments =
                self.src[p..eol].strip_prefix("rust").filter(|after| !after.starts_with(is_ident_char)).and_then(only_comments);
            if let Some(comments) = comments {
                let (text, next) = self.capture_indented(eol, indent);
                if !text.is_empty() {
                    self.raw_blocks.push(((eol + 1).min(self.src.len()), next));
                    self.push(Tok::RawRust(text), p, p + 4);
                    for (start, end) in comments {
                        self.comment(p + 4 + start, p + 4 + end);
                    }
                    self.pos = next;
                    continue;
                }
            }
            return Ok(true);
        }
    }

    fn last_tok(&self) -> Option<&Tok> {
        self.toks.last().map(|t| &t.tok)
    }

    fn newline_if_needed(&mut self, at: usize) {
        match self.last_tok() {
            None
            | Some(Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Doc { .. } | Tok::Attr { .. }) => {}
            _ => self.push(Tok::Newline, at, at),
        }
    }

    fn leading_continuation(rest: &str) -> bool {
        if (rest.starts_with('.') && !rest.starts_with("..")) || rest.starts_with("|>") {
            return true;
        }
        for word in ["and", "or", "where"] {
            if let Some(after) = rest.strip_prefix(word)
                && !after.chars().next().map(is_ident_char).unwrap_or(false) {
                    return true;
                }
        }
        false
    }

    fn trailing_continuation(&self) -> bool {
        let n = self.toks.len();
        match self.last_tok() {
            Some(Tok::Punct(p)) => match *p {
                // `use a.b.*` ends in `*` but is complete.
                "*" => !matches!(
                    n.checked_sub(2).map(|i| &self.toks[i].tok),
                    Some(Tok::Punct("." | "::"))
                ),
                "+" | "-" | "/" | "%" | "^" | "&" | "|" | "<<" | ">>" | "==" | "!=" | "<" | "<="
                | ">" | ">=" | "=" | "+=" | "-=" | "*=" | "/=" | "%=" | "^=" | "&=" | "|="
                | "<<=" | ">>=" | "," | "." | "::" | "|>" => true,
                _ => false,
            },
            // After a dot these are names: `self.not`, `a.cmp(b).or`.
            Some(Tok::Ident(s)) => {
                matches!(s.as_str(), "and" | "or" | "not" | "as")
                    && !matches!(n.checked_sub(2).map(|i| &self.toks[i].tok), Some(Tok::Punct("." | "::")))
            }
            _ => false,
        }
    }

    fn layout(&mut self, indent: usize, rest: &str, at: usize) -> Result<(), Diag> {
        // The comments before the code of the line are none of it:
        // `/* all */ .count()` starts with `.` (spec 2).
        let skipped = code_after_comments(rest.as_bytes());
        let rest = &rest[skipped..];
        let at_code = at + skipped;
        match *self.ctx.last().unwrap() {
            Ctx::Bracket { opener, .. } => {
                let closure = matches!(self.last_tok(), Some(Tok::Punct("=>")));
                // `foo(match x` followed by a deeper line: the arms.
                let keyword = opener.is_some_and(|line| indent > line)
                    && !rest.starts_with([')', ']', '}', ','])
                    && !Self::leading_continuation(rest)
                    && !self.trailing_continuation();
                if closure || keyword {
                    if let Some(Ctx::Bracket { opener, of_if, then_form, .. }) = self.ctx.last_mut() {
                        // An `if` that opens its block is done with its
                        // condition, and with any `if ... then` there: the
                        // `else` after the block is its own.
                        if !closure && *of_if {
                            *then_form = false;
                        }
                        *opener = None;
                        *of_if = false;
                    }
                    self.push(Tok::Newline, at, at);
                    self.push(Tok::Indent, at, at);
                    self.ctx.push(Ctx::Block(indent));
                }
            }
            Ctx::Block(cur) => {
                if self.toks.is_empty() {
                    self.ctx[0] = Ctx::Block(indent);
                    return Ok(());
                }
                let leading = Self::leading_continuation(rest);
                if leading || self.trailing_continuation() {
                    // A continuation line joins the line above. If that line
                    // sits in a deeper block, joining would put this line
                    // inside the block's last statement.
                    if indent < cur {
                        let end = rest.find(|c: char| c.is_whitespace()).unwrap_or(rest.len());
                        let message = if leading {
                            "this line continues the one above, which is inside a deeper block"
                        } else {
                            "the line above is unfinished, but this line is outside its block"
                        };
                        return Err(Diag::new(message, Span::new(at_code, at_code + end.max(1))).with_help(
                            "to continue the whole expression, wrap it in parentheses or name it with `let` first",
                        ));
                    }
                    return Ok(());
                }
                if indent > cur {
                    self.newline_if_needed(at);
                    self.push(Tok::Indent, at, at);
                    self.ctx.push(Ctx::Block(indent));
                } else if indent == cur {
                    self.newline_if_needed(at);
                } else {
                    self.newline_if_needed(at);
                    while self.ctx.len() > 1 {
                        match self.ctx.last() {
                            Some(Ctx::Block(c)) if *c > indent => {
                                self.ctx.pop();
                                self.push(Tok::Dedent, at, at);
                            }
                            _ => break,
                        }
                    }
                    if let Some(Ctx::Block(c)) = self.ctx.last()
                        && *c != indent {
                            return Err(Diag::new(
                                "this line's indentation does not match any enclosing block",
                                Span::new(at, at + 1),
                            ));
                        }
                }
            }
        }
        Ok(())
    }

    /// Capture the lines after `eol` that are indented deeper than `indent`.
    /// Returns the dedented text and the position of the first line not captured.
    ///
    /// The text is Rust, and a string in it may run over lines. Such a line
    /// belongs to the string whatever its indentation, and loses only the
    /// indentation that the block as a whole loses.
    fn capture_indented(&self, eol: usize, indent: usize) -> (String, usize) {
        let mut lines: Vec<(&str, bool)> = Vec::new();
        let mut scan = StringLines::default();
        let mut pos = (eol + 1).min(self.src.len());
        let mut next = pos;
        let mut kept = 0;
        while pos < self.src.len() {
            let end = self.eol(pos);
            let line = self.src[pos..end].trim_end_matches('\r');
            let after = (end + 1).min(self.src.len());
            if scan.inside() {
                lines.push((line, true));
                kept = lines.len();
                next = after;
            } else if line.trim().is_empty() {
                lines.push(("", false));
            } else {
                let ind = line.len() - line.trim_start_matches(' ').len();
                if ind <= indent {
                    break;
                }
                lines.push((line, false));
                kept = lines.len();
                next = after;
            }
            scan.line(line);
            if end >= self.src.len() {
                break;
            }
            pos = after;
        }
        lines.truncate(kept);
        let width = |l: &str| l.len() - l.trim_start_matches(' ').len();
        let min = lines.iter().filter(|(l, inside)| !inside && !l.is_empty()).map(|(l, _)| width(l)).min().unwrap_or(0);
        let text = lines.iter().map(|(l, _)| &l[min.min(width(l))..]).collect::<Vec<_>>().join("\n");
        (text, next)
    }

    /// Scan Rust tokens from an opening delimiter at `open` to its match.
    /// Returns the position just past the closing delimiter.
    fn capture_balanced(&self, open: usize) -> Result<usize, Diag> {
        let mut depth = 0usize;
        let mut p = open;
        while p < self.b.len() {
            let rest = &self.src[p..];
            let c = rest.chars().next().unwrap();
            match c {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(p + 1);
                    }
                }
                '"' => {
                    p = self.string_end(p, false, 0)?;
                    continue;
                }
                // In `r"C:\temp\"` and `r#"a "b"#` a backslash escapes
                // nothing, and the string ends at its own hashes.
                'r' | 'b' | 'c' if self.raw_string_at(p).is_some() => {
                    let (quote, hashes) = self.raw_string_at(p).unwrap();
                    p = self.string_end(quote, true, hashes)?;
                    continue;
                }
                // A comment may hold any text, brackets and quotes included.
                '/' if rest.starts_with("//") => {
                    p = self.eol(p);
                    continue;
                }
                // Block comments nest.
                '/' if rest.starts_with("/*") => {
                    let mut depth = 0usize;
                    while p < self.b.len() {
                        if self.b[p..].starts_with(b"/*") {
                            depth += 1;
                            p += 2;
                        } else if self.b[p..].starts_with(b"*/") {
                            depth -= 1;
                            p += 2;
                            if depth == 0 {
                                break;
                            }
                        } else {
                            p += 1;
                        }
                    }
                    continue;
                }
                '\'' => {
                    // A char literal such as 'a' or '\n'; otherwise a Rust lifetime.
                    let mut it = rest.chars();
                    it.next();
                    let c1 = it.next();
                    let c2 = it.next();
                    if c1 == Some('\\') {
                        if let Some(i) = rest[2..].find('\'') {
                            p += 2 + i + 1;
                            continue;
                        }
                    } else if c2 == Some('\'') {
                        p += 1 + c1.map(|c| c.len_utf8()).unwrap_or(0) + 1;
                        continue;
                    }
                }
                _ => {}
            }
            p += c.len_utf8();
        }
        Err(Diag::new("unclosed delimiter", Span::new(open, open + 1)))
    }

    /// At the start of `r"`, `r#"`, `br"`, `cr#"` and so on, not inside a
    /// word: the position of the opening quote and the number of hashes.
    fn raw_string_at(&self, p: usize) -> Option<(usize, usize)> {
        if self.src[..p].chars().next_back().is_some_and(is_ident_char) {
            return None;
        }
        let mut q = p;
        if matches!(self.b.get(q), Some(b'b' | b'c')) {
            q += 1;
        }
        if self.b.get(q) != Some(&b'r') {
            return None;
        }
        q += 1;
        let hashes = self.b[q..].iter().take_while(|&&c| c == b'#').count();
        (self.b.get(q + hashes) == Some(&b'"')).then_some((q + hashes, hashes))
    }

    /// `quote` is the position of the opening `"`. Returns the position after the literal.
    fn string_end(&self, quote: usize, raw: bool, hashes: usize) -> Result<usize, Diag> {
        plain_string_end(self.b, quote, raw, hashes)
            .ok_or_else(|| Diag::new("unterminated string literal", Span::new(quote, quote + 1)))
    }

    /// Like `string_end`, for a format string: a `{...}` holds code, and that
    /// code may contain string literals of its own. Returns `None` when the
    /// text does not read that way, so the caller can fall back.
    fn format_string_end(&self, quote: usize) -> Option<usize> {
        format_string_end(self.src, quote)
    }

    /// Whether a plain string that starts now is the format string of a
    /// formatting builtin: the first argument of `println(...)`, the second
    /// of `write(...)`, and so on.
    fn in_format_position(&self) -> bool {
        if !matches!(self.last_tok(), Some(Tok::Punct("(" | ","))) {
            return false;
        }
        // The innermost open bracket, which is kept as the tokens are
        // pushed: looking back for it, string after string, takes time.
        let Some(&OpenBracket { at: i, commas, broken: false }) = self.open.last() else {
            return false;
        };
        if !matches!(self.toks[i].tok, Tok::Punct("(")) {
            return false;
        }
        let Some(Tok::Ident(name)) = i.checked_sub(1).map(|k| &self.toks[k].tok) else {
            return false;
        };
        let method = match i.checked_sub(2).map(|k| &self.toks[k].tok) {
            Some(Tok::Punct("." | "::")) => true,
            Some(Tok::Ident(word)) => word == "fn",
            _ => false,
        };
        !method && crate::resolve::format_arg_index(name) == Some(commas)
    }

    fn char_end(&self, quote: usize) -> Result<usize, Diag> {
        let rest = &self.src[quote + 1..];
        let err = || Diag::new("unterminated character literal", Span::new(quote, quote + 1));
        let mut it = rest.char_indices();
        let (_, c) = it.next().ok_or_else(err)?;
        if c == '\\' {
            // Skip the escaped character, then find the closing quote.
            let (i, e) = it.next().ok_or_else(err)?;
            let from = i + e.len_utf8();
            let close = rest[from..].find('\'').ok_or_else(err)?;
            Ok(quote + 1 + from + close + 1)
        } else {
            match it.next() {
                Some((i, '\'')) => Ok(quote + 1 + i + 1),
                _ => Err(err()),
            }
        }
    }

    fn token(&mut self) -> Result<(), Diag> {
        let start = self.pos;
        let c = self.peek_char().unwrap();

        if is_ident_start(c) {
            let mut end = start;
            for ch in self.src[start..].chars() {
                if is_ident_char(ch) {
                    end += ch.len_utf8();
                } else {
                    break;
                }
            }
            let word = &self.src[start..end];
            let next = self.b.get(end).copied();
            // Prefixed string and char literals.
            if next == Some(b'"') && matches!(word, "f" | "b" | "r" | "br" | "c" | "cr") {
                let raw = word.contains('r');
                let nested = if word == "f" { self.format_string_end(end) } else { None };
                let close = match nested {
                    Some(close) => close,
                    None => self.string_end(end, raw, 0)?,
                };
                let (kind, text) = if word == "f" {
                    (StrKind::Format, self.src[end..close].to_string())
                } else {
                    (StrKind::Other, self.src[start..close].to_string())
                };
                self.push(Tok::Str { kind, raw: text }, start, close);
                self.pos = close;
                return Ok(());
            }
            if next == Some(b'#') && matches!(word, "r" | "br" | "cr") {
                let mut h = end;
                while self.b.get(h) == Some(&b'#') {
                    h += 1;
                }
                if self.b.get(h) == Some(&b'"') {
                    let close = self.string_end(h, true, h - end)?;
                    let raw = self.src[start..close].to_string();
                    self.push(Tok::Str { kind: StrKind::Other, raw }, start, close);
                    self.pos = close;
                    return Ok(());
                }
                if word == "r" && h == end + 1 {
                    // Raw identifier: r#type
                    let mut e = h;
                    for ch in self.src[h..].chars() {
                        if is_ident_char(ch) {
                            e += ch.len_utf8();
                        } else {
                            break;
                        }
                    }
                    if e > h {
                        self.push(Tok::Ident(self.src[start..e].to_string()), start, e);
                        self.pos = e;
                        return Ok(());
                    }
                }
            }
            if next == Some(b'\'') && word == "b" {
                let close = self.char_end(end)?;
                self.push(Tok::Char(self.src[start..close].to_string()), start, close);
                self.pos = close;
                return Ok(());
            }
            self.note_block_keyword(word, next);
            // A name that Rust reserves and Rustim does not is a raw
            // identifier in Rust.
            let name = if RUST_RESERVED.contains(&word) { format!("r#{word}") } else { word.to_string() };
            self.push(Tok::Ident(name), start, end);
            self.pos = end;
            return Ok(());
        }

        if c.is_ascii_digit() {
            let end = self.number_end(start);
            self.check_number(start, end)?;
            self.push(Tok::Num(self.src[start..end].to_string()), start, end);
            self.pos = end;
            return Ok(());
        }

        match c {
            '"' => {
                let nested =
                    if self.in_format_position() { self.format_string_end(start) } else { None };
                let close = match nested {
                    Some(close) => close,
                    None => self.string_end(start, false, 0)?,
                };
                let raw = self.src[start..close].to_string();
                self.push(Tok::Str { kind: StrKind::Plain, raw }, start, close);
                self.pos = close;
                return Ok(());
            }
            // `'_`, the anonymous lifetime, where `_` alone would be read as
            // a type to infer.
            '\'' if self.src[start..].starts_with("'_")
                && !self.src[start + 2..].starts_with(|c: char| is_ident_char(c) || c == '\'') =>
            {
                self.push(Tok::Ident("'_".to_string()), start, start + 2);
                self.pos = start + 2;
                return Ok(());
            }
            '\'' => {
                let close = self.char_end(start)?;
                self.push(Tok::Char(self.src[start..close].to_string()), start, close);
                self.pos = close;
                return Ok(());
            }
            // Right after a name, `@` binds it to a pattern: `e@Err(_)`.
            '@' if !matches!(self.toks.last(), Some(Token { tok: Tok::Ident(_), span }) if span.end == start) => {
                if let Some(end) = self.attribute(start)? {
                    self.pos = end;
                    return Ok(());
                }
            }
            '!' if !self.src[start..].starts_with("!=") && self.macro_bang(start)? => {
                return Ok(());
            }
            _ => {}
        }

        let rest = &self.src[start..];
        // `::name` where a path starts names a crate, as in Rust:
        // `::std.mem.swap(a, b)`. It is one token, the first name of its
        // path. A `::` that touches the end of an operand is a separator.
        if let Some(after) = rest.strip_prefix("::")
            && after.chars().next().is_some_and(is_ident_start)
        {
            let separates = match self.toks.last() {
                Some(Token { tok, span }) if span.end == start => {
                    matches!(tok, Tok::Ident(_) | Tok::Punct(")" | "]" | "}"))
                }
                _ => false,
            };
            if !separates {
                let len: usize = after.chars().take_while(|c| is_ident_char(*c)).map(char::len_utf8).sum();
                let end = start + 2 + len;
                self.push(Tok::Ident(self.src[start..end].to_string()), start, end);
                self.pos = end;
                return Ok(());
            }
        }
        for p in PUNCTS {
            if rest.starts_with(p) {
                let end = start + p.len();
                match *p {
                    "(" | "[" | "{" => {
                        self.ctx.push(Ctx::Bracket { opener: None, of_if: false, then_form: false, before_if: None })
                    }
                    ")" | "]" | "}" => {
                        // Close any closure bodies opened inside this bracket.
                        loop {
                            match self.ctx.last() {
                                Some(Ctx::Block(_)) if self.ctx.len() > 1 => {
                                    self.ctx.pop();
                                    self.newline_if_needed(start);
                                    self.push(Tok::Dedent, start, start);
                                }
                                Some(Ctx::Bracket { .. }) => {
                                    self.ctx.pop();
                                    break;
                                }
                                _ => {
                                    return Err(Diag::new(
                                        format!("unmatched `{p}`"),
                                        Span::new(start, end),
                                    ));
                                }
                            }
                        }
                    }
                    "," => {
                        // A comma ends the element a block keyword belonged to.
                        if let Some(Ctx::Bracket { opener, of_if, then_form, before_if }) = self.ctx.last_mut() {
                            *opener = None;
                            *of_if = false;
                            *then_form = false;
                            *before_if = None;
                        }
                    }
                    _ => {}
                }
                self.push(Tok::Punct(p), start, end);
                self.pos = end;
                return Ok(());
            }
        }
        Err(Diag::new(format!("unexpected character `{c}`"), Span::new(start, start + c.len_utf8())))
    }

    /// Inside brackets, remember a keyword that may open an indented block.
    fn note_block_keyword(&mut self, word: &str, next: Option<u8>) {
        if matches!(self.last_tok(), Some(Tok::Punct("." | "::"))) {
            return;
        }
        // After a complete expression, `for` and `if` are the clauses of a
        // comprehension, `(x * x for x in xs if x > 0)`, and open no block.
        // So is a `for` after an element that ended with a block, which is
        // where its clauses start: `(loop\n  break x\nfor x in xs\n  if x > 0)`.
        let after_operand = match self.last_tok() {
            Some(Tok::Ident(s)) => {
                !crate::parser::KEYWORDS.contains(&s.as_str()) || matches!(s.as_str(), "true" | "false")
            }
            Some(Tok::Num(_) | Tok::Str { .. } | Tok::Char(_)) => true,
            Some(Tok::Punct(p)) => matches!(*p, ")" | "]" | "}" | "?"),
            Some(Tok::Dedent) => word == "for",
            _ => false,
        };
        if after_operand && matches!(word, "for" | "if") {
            return;
        }
        let line = self.line_indent;
        let Some(Ctx::Bracket { opener, of_if, then_form, before_if }) = self.ctx.last_mut() else { return };
        match word {
            "match" | "while" | "loop" | "unsafe" | "do" | "async" => (*opener, *of_if) = (Some(line), false),
            // `for[a]` is a higher-ranked bound, not a loop.
            "for" if next != Some(b'[') => (*opener, *of_if) = (Some(line), false),
            "if" => {
                *before_if = opener.map(|o| (o, *of_if));
                (*opener, *of_if) = (Some(line), true);
                *then_form = false;
            }
            // `if c then a else b` opens no block of its own, but what came
            // before it may.
            "then" => {
                let back = before_if.take();
                (*opener, *of_if) = (back.map(|(o, _)| o), back.is_some_and(|(_, i)| i));
                *then_form = true;
            }
            "else" if !*then_form => (*opener, *of_if) = (Some(line), false),
            _ => {}
        }
    }

    /// A number's suffix is a number type, and only a decimal number has a
    /// fraction: `1ewidth` and `0x1.5` are not numbers in Rust.
    fn check_number(&self, start: usize, end: usize) -> Result<(), Diag> {
        let text = &self.src[start..end];
        let radix = text.len() > 1 && text.starts_with('0') && matches!(text.as_bytes()[1], b'x' | b'o' | b'b');
        let suffix_at = if radix {
            let digits = &text[2..];
            let is_digit = |c: char| c == '_' || if text.as_bytes()[1] == b'x' { c.is_ascii_hexdigit() } else { c.is_ascii_digit() };
            2 + digits.find(|c: char| !is_digit(c)).unwrap_or(digits.len())
        } else {
            let mut q = text.find(|c: char| !(c.is_ascii_digit() || c == '_')).unwrap_or(text.len());
            if text[q..].starts_with('.') {
                q += 1 + text[q + 1..].find(|c: char| !(c.is_ascii_digit() || c == '_')).unwrap_or(text.len() - q - 1);
            }
            let exponent = text[q..].strip_prefix(['e', 'E']).map(|r| r.strip_prefix(['+', '-']).unwrap_or(r));
            if let Some(rest) = exponent
                && rest.starts_with(|c: char| c.is_ascii_digit())
            {
                q = end - start - rest.len() + rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            }
            q
        };
        let suffix = text[suffix_at..].trim_start_matches('_');
        const INTEGERS: &[&str] = &["u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize"];
        const FLOATS: &[&str] = &["f16", "f32", "f64", "f128"];
        if !suffix.is_empty() && !INTEGERS.contains(&suffix) && (radix || !FLOATS.contains(&suffix)) {
            return Err(Diag::new(format!("`{suffix}` is not a suffix of a number"), Span::new(start + suffix_at, end))
                .with_help("a number's suffix is its type, such as `1u8` or `2.5f32`; put a space or an operator before a name"));
        }
        if radix && self.b.get(end) == Some(&b'.') && self.b.get(end + 1).is_some_and(u8::is_ascii_digit) {
            return Err(Diag::new("only a decimal number can have a fraction", Span::new(start, end + 2))
                .with_help("write the number in decimal, such as `1.3125`"));
        }
        Ok(())
    }

    fn number_end(&self, start: usize) -> usize {
        let b = self.b;
        let mut p = start;
        let alnum = |p: usize| b.get(p).map(|c| c.is_ascii_alphanumeric() || *c == b'_').unwrap_or(false);
        let digit = |p: usize| b.get(p).map(|c| c.is_ascii_digit()).unwrap_or(false);
        if b[p] == b'0' && matches!(b.get(p + 1), Some(b'x' | b'o' | b'b')) {
            p += 2;
            while alnum(p) {
                p += 1;
            }
            return p;
        }
        while digit(p) || b.get(p) == Some(&b'_') {
            p += 1;
        }
        // After a `.` we are lexing a tuple index such as `pair.0.1`.
        let after_dot = matches!(self.last_tok(), Some(Tok::Punct(".")));
        if after_dot {
            return p;
        }
        if b.get(p) == Some(&b'.') && digit(p + 1) {
            p += 1;
            while digit(p) || b.get(p) == Some(&b'_') {
                p += 1;
            }
        }
        if matches!(b.get(p), Some(b'e' | b'E')) {
            let q = if matches!(b.get(p + 1), Some(b'+' | b'-')) { p + 2 } else { p + 1 };
            if digit(q) {
                p = q;
                while digit(p) {
                    p += 1;
                }
            }
        }
        while alnum(p) {
            p += 1;
        }
        p
    }

    /// `@name`, `@path.name(args)`, `@name = value`, `@!name(...)`.
    fn attribute(&mut self, start: usize) -> Result<Option<usize>, Diag> {
        let mut p = start + 1;
        let inner = self.b.get(p) == Some(&b'!');
        if inner {
            p += 1;
        }
        // `@::krate.name`: the path may start at a crate.
        let first = self.src[p..].strip_prefix("::").unwrap_or(&self.src[p..]);
        match first.chars().next() {
            Some(c) if is_ident_start(c) => {}
            _ => return Ok(None),
        }
        let path_start = p;
        if self.src[p..].starts_with("::") {
            p += 2;
        }
        for ch in self.src[p..].chars() {
            if is_ident_char(ch) || ch == '.' {
                p += ch.len_utf8();
            } else {
                break;
            }
        }
        if self.b.get(p) == Some(&b':') {
            return Err(Diag::new("the names of an attribute's path are joined with `.`", Span::new(p, p + 1))
                .with_help("write `@rustfmt.skip` for Rust's `#[rustfmt::skip]`"));
        }
        let mut text = self.src[path_start..p].replace('.', "::");
        if self.b.get(p) == Some(&b'(') {
            let end = self.capture_balanced(p)?;
            text.push_str(&self.src[p..end]);
            p = end;
        } else {
            let eq = p + self.b[p..].iter().take_while(|&&c| c == b' ').count();
            if self.b.get(eq) == Some(&b'=') {
                let end = self.attr_value_end(eq + 1)?;
                text.push_str(" = ");
                text.push_str(self.src[eq + 1..end].trim());
                p = end;
            }
        }
        self.push(Tok::Attr { inner, text }, start, p);
        Ok(Some(p))
    }

    /// Where the value of `@name = value` ends: after one expression (A.3),
    /// so that what the attribute belongs to may follow on its line, as in
    /// `@must_use = "why" fn f()`. Its strings and brackets may run over
    /// several lines.
    fn attr_value_end(&self, from: usize) -> Result<usize, Diag> {
        let spaces = |p: usize| p + self.b[p..].iter().take_while(|&&c| c == b' ').count();
        let mut p = spaces(from);
        loop {
            while matches!(self.b.get(p), Some(b'-' | b'!' | b'&' | b'*')) {
                p = spaces(p + 1);
            }
            let operand = p;
            p = self.operand_end(p)?;
            // `@must_use =` with nothing after it would be `#[must_use = ]`.
            if p == operand {
                let what = if self.b[from..operand].iter().all(|&c| c == b' ') { "after `=`" } else { "after this operator" };
                let end = self.src[operand..].chars().next().map_or(operand, |c| operand + c.len_utf8());
                return Err(Diag::new(format!("the value of an attribute is missing {what}"), Span::new(operand, end))
                    .with_help("write `@name = value`, as in `@must_use = \"why\"`, or leave out the `=`"));
            }
            // What touches it: `.name`, `::name`, `!(...)`, a call, an index, `?`.
            loop {
                p = match &self.b[p..] {
                    [b'.', c, ..] if is_ident_char(*c as char) => self.word_end(p + 1),
                    [b':', b':', c, ..] if is_ident_char(*c as char) => self.word_end(p + 2),
                    [b'!', b'(' | b'[' | b'{', ..] => self.capture_balanced(p + 1)?,
                    [b'(' | b'[', ..] => self.capture_balanced(p)?,
                    [b'?', ..] => p + 1,
                    _ => break,
                };
            }
            // A binary operator joins another operand: `1 + 2`, `n as u8`.
            let q = spaces(p);
            let rest = &self.src[q..];
            if rest.starts_with("//") || rest.starts_with("/*") {
                return Ok(p);
            }
            let word = |w: &str| rest.strip_prefix(w).is_some_and(|after| !after.starts_with(is_ident_char));
            let op = ATTR_VALUE_OPERATORS.iter().find(|op| {
                if op.starts_with(char::is_alphabetic) { word(op) } else { rest.starts_with(*op) }
            });
            match op {
                Some(op) => p = spaces(q + op.len()),
                None => return Ok(p),
            }
        }
    }

    /// The end of the operand of an attribute's value that starts at `p`: a
    /// literal, a name or a bracket.
    fn operand_end(&self, p: usize) -> Result<usize, Diag> {
        if let Some((quote, hashes)) = self.raw_string_at(p) {
            return self.string_end(quote, true, hashes);
        }
        match &self.b[p..] {
            [b'"', ..] => self.string_end(p, false, 0),
            [b'f', b'"', ..] => self.format_string_end(p + 1).map_or_else(|| self.string_end(p + 1, false, 0), Ok),
            [b'b' | b'c', b'"', ..] => self.string_end(p + 1, false, 0),
            [b'b', b'\'', ..] => self.char_end(p + 1),
            [b'\'', ..] => self.char_end(p),
            [b'(' | b'[' | b'{', ..] => self.capture_balanced(p),
            _ => Ok(self.word_end(p)),
        }
    }

    /// The end of the name or number that starts at `p`, if one does.
    fn word_end(&self, p: usize) -> usize {
        p + self.src[p..].chars().take_while(|&c| is_ident_char(c)).map(char::len_utf8).sum::<usize>()
    }

    /// Decide whether `!` at `start` is a macro bang. A macro bang touches the
    /// identifier before it and is followed by a delimiter or the end of the line.
    fn macro_bang(&mut self, start: usize) -> Result<bool, Diag> {
        let touches_ident = matches!(self.toks.last(), Some(Token { tok: Tok::Ident(_), span }) if span.end == start);
        if !touches_ident {
            return Ok(false);
        }
        let eol = self.eol(start);
        let after = &self.src[start + 1..eol];
        let trimmed = after.trim_start_matches(' ');
        let gap = after.len() - trimmed.len();
        if gap == 0 && (trimmed.starts_with('(') || trimmed.starts_with('[')) {
            self.push(Tok::MacroBang, start, start + 1);
            self.pos = start + 1;
            return Ok(true);
        }
        if trimmed.starts_with('{') {
            let open = start + 1 + gap;
            let end = self.capture_balanced(open)?;
            self.push(Tok::MacroBang, start, start + 1);
            self.push(Tok::RawGroup(self.src[open..end].to_string()), open, end);
            self.pos = end;
            return Ok(true);
        }
        // `macro_rules! name` takes the macro's name before its raw body.
        let defines_macro = matches!(self.toks.last(), Some(Token { tok: Tok::Ident(w), .. }) if w == "macro_rules");
        if defines_macro {
            let name_len = trimmed.chars().take_while(|c| is_ident_char(*c)).map(char::len_utf8).sum::<usize>();
            let (name, tail) = trimmed.split_at(name_len);
            let name_end = start + 1 + gap + name_len;
            if !name.is_empty() && tail.trim_start().starts_with(['{', '(', '[']) {
                let open = name_end + (tail.len() - tail.trim_start().len());
                let end = self.capture_balanced(open)?;
                let mut text = format!("{name} {}", &self.src[open..end]);
                // `macro_rules! m ( ... )` and `[ ... ]` take a `;` in Rust.
                if self.b[open] != b'{' {
                    text.push(';');
                }
                self.push(Tok::MacroBang, start, start + 1);
                self.push(Tok::RawGroup(text), start + 1 + gap, end);
                self.pos = end;
                return Ok(true);
            }
            if let Some(comments) = only_comments(tail).filter(|_| !name.is_empty()) {
                let (text, next) = self.capture_indented(eol, self.line_indent);
                if !text.is_empty() {
                    self.raw_blocks.push(((eol + 1).min(self.src.len()), next));
                    self.push(Tok::MacroBang, start, start + 1);
                    self.push(Tok::RawGroup(format!("{name} {{\n{text}\n}}")), start + 1 + gap, next);
                    for (from, to) in comments {
                        self.comment(name_end + from, name_end + to);
                    }
                    self.pos = next.saturating_sub(1).max(eol);
                    if self.b.get(self.pos) != Some(&b'\n') {
                        self.pos = next;
                    }
                    return Ok(true);
                }
            }
        }
        if let Some(comments) = only_comments(after) {
            let (text, next) = self.capture_indented(eol, self.line_indent);
            if !text.is_empty() {
                self.raw_blocks.push(((eol + 1).min(self.src.len()), next));
                self.push(Tok::MacroBang, start, start + 1);
                self.push(Tok::RawGroup(format!("{{\n{text}\n}}")), start + 1, next);
                // A comment after the `!` is kept, as anywhere else.
                for (from, to) in comments {
                    self.comment(start + 1 + from, start + 1 + to);
                }
                // Leave the position at the end of the captured text so the main
                // loop sees the newline and handles layout for the next line.
                self.pos = next.saturating_sub(1).max(eol);
                if self.b.get(self.pos) != Some(&b'\n') {
                    self.pos = next;
                }
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<String> {
        lex(src)
            .unwrap()
            .into_iter()
            .map(|t| match t.tok {
                Tok::Ident(s) | Tok::Num(s) | Tok::Char(s) => s,
                Tok::Str { raw, .. } => raw,
                Tok::Punct(p) => p.to_string(),
                Tok::MacroBang => "!MACRO".into(),
                Tok::RawGroup(s) => format!("RAW<{s}>"),
                Tok::RawRust(s) => format!("RUST<{s}>"),
                Tok::Attr { text, .. } => format!("#[{text}]"),
                Tok::Doc { text, .. } => format!("DOC<{text}>"),
                Tok::Newline => "NL".into(),
                Tok::Indent => "IN".into(),
                Tok::Dedent => "DE".into(),
                Tok::Eof => "EOF".into(),
            })
            .collect()
    }

    fn joined(src: &str) -> String {
        kinds(src).join(" ")
    }

    #[test]
    fn a_line_of_only_block_comments_is_ignored_too() {
        assert_eq!(
            joined("a\n      /* deeper */\n  b /* tail */\n/* left */ /* and */ // more\n  c\n /* over\nlines */\n  d\n"),
            "a NL IN b NL c NL d NL DE EOF"
        );
        // A comment before code is part of its line.
        assert_eq!(joined("a\n  /* one */ b\n"), "a NL IN b NL DE EOF");
    }

    #[test]
    fn blocks_and_dedents() {
        assert_eq!(joined("if a\n  b\nelse\n  c\nd\n"), "if a NL IN b NL DE else NL IN c NL DE d NL EOF");
    }

    #[test]
    fn nested_blocks_close_together() {
        assert_eq!(joined("a\n  b\n    c\nd"), "a NL IN b NL IN c NL DE DE d NL EOF");
    }

    #[test]
    fn blank_lines_and_comments_are_ignored() {
        assert_eq!(joined("a\n\n  // note\n  b // tail\n"), "a NL IN b NL DE EOF");
    }

    #[test]
    fn method_chain_continues() {
        assert_eq!(joined("let x = a\n  .b()\n  .c()\nd"), "let x = a . b ( ) . c ( ) NL d NL EOF");
    }

    #[test]
    fn trailing_operator_continues() {
        assert_eq!(joined("let x = a +\n  b\nc"), "let x = a + b NL c NL EOF");
    }

    #[test]
    fn leading_star_does_not_continue() {
        assert_eq!(joined("a\n*b = 1"), "a NL * b = 1 NL EOF");
    }

    #[test]
    fn glob_import_is_complete() {
        assert_eq!(joined("use a.b.*\nc"), "use a . b . * NL c NL EOF");
    }

    /// Found by the fuzz test: the error was one byte wide, in the middle
    /// of a character.
    #[test]
    fn an_error_is_at_whole_characters() {
        let src = "fn main()\n  a()\n \u{1F600}b()\n";
        let diag = lex(src).unwrap_err();
        assert_eq!(diag.message, "this line's indentation does not match any enclosing block");
        assert_eq!(&src[diag.span.start..diag.span.end], "\u{1F600}");
        // And never past the end of the text.
        let src = "fn main()\n  f(\"é";
        let diag = lex(src).unwrap_err();
        assert!(diag.span.end <= src.len() && src.is_char_boundary(diag.span.start) && src.is_char_boundary(diag.span.end));
    }

    #[test]
    fn newlines_inside_brackets_are_ignored() {
        assert_eq!(joined("f(a,\n  b,\n)\nc"), "f ( a , b , ) NL c NL EOF");
    }

    #[test]
    fn closure_block_inside_call() {
        assert_eq!(
            joined("f(x =>\n  a\n  b\n)\nc"),
            "f ( x => NL IN a NL b NL DE ) NL c NL EOF"
        );
    }

    #[test]
    fn closure_block_closed_by_bracket_on_same_line() {
        assert_eq!(joined("f(x =>\n  a)\nc"), "f ( x => NL IN a NL DE ) NL c NL EOF");
    }

    #[test]
    fn strings_chars_and_numbers() {
        assert_eq!(
            joined(r##"f"a {x}" b"hi" r#"raw "q""# 'c' '\n' b'x' 1_000u64 2.5e-3 0xFF t.0.1 1..2"##),
            r##""a {x}" b"hi" r#"raw "q""# 'c' '\n' b'x' 1_000u64 2.5e-3 0xFF t . 0 . 1 1 .. 2 NL EOF"##
        );
    }

    #[test]
    fn macro_bang_forms() {
        assert_eq!(joined("json!(a)"), "json !MACRO ( a ) NL EOF");
        assert_eq!(joined("m! { a => 'b' }"), "m !MACRO RAW<{ a => 'b' }> NL EOF");
        assert_eq!(joined("m!\n  a => b,\n  c\nd"), "m !MACRO RAW<{\na => b,\nc\n}> NL d NL EOF");
        assert_eq!(joined("x: u32 ! E"), "x : u32 ! E NL EOF");
        assert_eq!(joined("a != b"), "a != b NL EOF");
    }

    #[test]
    fn attributes_and_docs() {
        assert_eq!(
            joined("/// hi\n@derive(Debug, Clone)\n@tokio.main\n@path = \"x.rs\"\nfn f()"),
            "DOC< hi> #[derive(Debug, Clone)] #[tokio::main] #[path = \"x.rs\"] fn f ( ) NL EOF"
        );
        assert_eq!(joined("n @ 1..=9"), "n @ 1 ..= 9 NL EOF");
    }

    #[test]
    fn raw_rust_block() {
        assert_eq!(
            joined("a\nrust\n  macro_rules! m { () => {} }\n\n  fn x<'a>() {}\nb"),
            "a NL RUST<macro_rules! m { () => {} }\n\nfn x<'a>() {}> NL b NL EOF"
        );
    }

    #[test]
    fn quotes_inside_interpolation() {
        assert_eq!(joined(r#"println("{name("x")}!")"#), r#"println ( "{name("x")}!" ) NL EOF"#);
        assert_eq!(joined(r#"f"{m.get("k")}""#), r#""{m.get("k")}" NL EOF"#);
        assert_eq!(joined(r#"write(out, "{pad('"')}")"#), r#"write ( out , "{pad('"')}" ) NL EOF"#);
        // Only the format string itself reads this way.
        assert_eq!(joined(r#"println("{}{}", "{", "}")"#), r#"println ( "{}{}" , "{" , "}" ) NL EOF"#);
        assert_eq!(joined(r#"wrap("{", "}")"#), r#"wrap ( "{" , "}" ) NL EOF"#);
        assert_eq!(joined(r#"s.format("{", "}")"#), r#"s . format ( "{" , "}" ) NL EOF"#);
        // The old spelling still works.
        assert_eq!(joined(r#"println("{name(\"x\")}")"#), r#"println ( "{name(\"x\")}" ) NL EOF"#);
        // Each literal is read whole, and a format string in the braces
        // has braces of its own.
        assert_eq!(joined(r#"println("{'"'..="a \" b"}")"#), r#"println ( "{'"'..="a \" b"}" ) NL EOF"#);
        assert_eq!(joined(r#"println("{f"{'"'}"}")"#), r#"println ( "{f"{'"'}"}" ) NL EOF"#);
        assert_eq!(joined(r#"println("{f"{"a \" b"}"}")"#), r#"println ( "{f"{"a \" b"}"}" ) NL EOF"#);
        assert_eq!(joined(r#"f"{f"{f"}}"}"}""#), r#""{f"{f"}}"}"}" NL EOF"#);
        assert_eq!(joined(r##"f"{r#"a"b"#}""##), r##""{r#"a"b"#}" NL EOF"##);
        assert_eq!(joined(r#"f"{format("{"}"}")}""#), r#""{format("{"}"}")}" NL EOF"#);
        assert_eq!(joined(r#"f"{out.format("{")}""#), r#""{out.format("{")}" NL EOF"#);
        assert_eq!(joined(r#"f"{fmt::format("{")}""#), r#""{fmt::format("{")}" NL EOF"#);
        assert_eq!(joined(r#"f"{P { x: format("{"\""}") }}""#), r#""{P { x: format("{"\""}") }}" NL EOF"#);
    }

    #[test]
    fn tabs_are_rejected() {
        assert!(lex("a\n\tb").is_err());
    }

    #[test]
    fn bad_dedent_is_rejected() {
        assert!(lex("a\n    b\n  c").is_err());
    }
}
