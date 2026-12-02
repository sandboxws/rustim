//! Recursive-descent parser for Rustim.
//!
//! The parser also tracks two pieces of lexical scope, both purely syntactic:
//! the lifetimes declared by enclosing generics lists (so that `&a str` and
//! `Parser[a]` can be told apart from types), and loop labels (so that
//! `break outer` can be told apart from `break value`).

mod expr;
mod item;
mod pattern;
mod ty;

use crate::ast::*;
use crate::lexer::{Comment, Tok, Token, lex, lex_with_comments};
use crate::span::{Diag, Span};

pub type PResult<T> = Result<T, Diag>;

pub const KEYWORDS: &[&str] = &[
    "fn", "let", "mut", "pub", "use", "mod", "struct", "enum", "trait", "impl", "type", "const",
    "static", "if", "then", "else", "match", "for", "in", "while", "loop", "break", "continue",
    "return", "and", "or", "not", "as", "async", "await", "move", "unsafe", "where", "dyn", "true",
    "false", "do",
];

pub const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64",
    "i128", "isize", "f32", "f64",
];

/// `Foo`, `T`, `Self`: a name that denotes a type or enum variant.
pub fn is_capitalized(name: &str) -> bool {
    name.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
}

/// `MAX_SIZE`, `PI`: a constant or static. Single letters count as type names.
pub fn is_all_caps(name: &str) -> bool {
    name.chars().count() >= 2
        && name.chars().all(|c| c.is_uppercase() || c.is_ascii_digit() || c == '_')
        && name.chars().any(|c| c.is_uppercase())
}

pub fn is_type_name(name: &str) -> bool {
    (is_capitalized(name) && !is_all_caps(name)) || PRIMITIVES.contains(&name)
}

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    lifetimes: Vec<Vec<String>>,
    labels: Vec<String>,
    /// Greater than zero while parsing inside a function body.
    body_depth: usize,
    /// True while parsing a match guard, where `(cond) -> body` ends the
    /// guard and is not a closure with a return type.
    in_guard: bool,
}

pub fn parse(src: &str) -> Result<File, Diag> {
    parse_with_comments(src).map(|(file, _)| file)
}

/// Parse a file and also return its comments, which are not part of the tree.
pub fn parse_with_comments(src: &str) -> Result<(File, Vec<Comment>), Diag> {
    let (toks, comments) = lex_with_comments(src)?;
    Ok((Parser::new(toks).file()?, comments))
}

/// Parse a single expression, as found inside a `{...}` of a format string.
pub fn parse_expr_fragment(src: &str) -> Result<Expr, Diag> {
    let toks = lex(src)?;
    let mut p = Parser::new(toks);
    p.body_depth = 1;
    let e = p.expr()?;
    match p.peek() {
        Tok::Newline | Tok::Eof => Ok(e),
        _ => p.err("unexpected text after expression"),
    }
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        Parser { toks, pos: 0, lifetimes: Vec::new(), labels: Vec::new(), body_depth: 0, in_guard: false }
    }

    // ---- token helpers -------------------------------------------------

    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos].span
    }

    /// The span of the last real token consumed. Layout tokens are skipped,
    /// so a node that ends with an indented block ends at its last word.
    fn prev_span(&self) -> Span {
        let mut i = self.pos.saturating_sub(1);
        while i > 0 && matches!(self.toks[i].tok, Tok::Newline | Tok::Indent | Tok::Dedent) {
            i -= 1;
        }
        self.toks[i].span
    }

    fn bump(&mut self) -> Token {
        let t = self.toks[self.pos].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn at(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }

    fn at_n(&self, n: usize, p: &str) -> bool {
        matches!(self.peek_at(n), Tok::Punct(q) if *q == p)
    }

    fn eat(&mut self, p: &str) -> bool {
        if self.at(p) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, p: &str) -> PResult<Span> {
        if self.at(p) {
            Ok(self.bump().span)
        } else {
            self.err(format!("expected `{p}`, found {}", self.describe()))
        }
    }

    fn at_kw(&self, kw: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == kw)
    }

    fn kw_at(&self, n: usize, kw: &str) -> bool {
        matches!(self.peek_at(n), Tok::Ident(s) if s == kw)
    }

    fn eat_kw(&mut self, kw: &str) -> bool {
        if self.at_kw(kw) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_kw(&mut self, kw: &str) -> PResult<()> {
        if self.eat_kw(kw) {
            Ok(())
        } else {
            self.err(format!("expected `{kw}`, found {}", self.describe()))
        }
    }

    /// An identifier that is not a keyword.
    fn ident(&mut self) -> PResult<String> {
        match self.peek() {
            Tok::Ident(s) if !KEYWORDS.contains(&s.as_str()) => {
                let s = s.clone();
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("expected a name, found {}", self.describe())),
        }
    }

    /// Any identifier token, keywords included (`self`, `crate`, ...).
    fn ident_any(&mut self) -> PResult<String> {
        match self.peek() {
            Tok::Ident(s) => {
                let s = s.clone();
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("expected a name, found {}", self.describe())),
        }
    }

    fn describe(&self) -> String {
        match self.peek() {
            Tok::Ident(s) => format!("`{s}`"),
            Tok::Num(s) | Tok::Char(s) => format!("`{s}`"),
            Tok::Str { .. } => "a string".into(),
            Tok::Punct(p) => format!("`{p}`"),
            Tok::MacroBang => "`!`".into(),
            Tok::RawGroup(_) => "a macro body".into(),
            Tok::RawRust(_) => "a `rust` block".into(),
            Tok::Attr { .. } => "an attribute".into(),
            Tok::Doc { .. } => "a doc comment".into(),
            Tok::Newline => "the end of the line".into(),
            Tok::Indent => "an indented block".into(),
            Tok::Dedent => "the end of the block".into(),
            Tok::Eof => "the end of the file".into(),
        }
    }

    fn err<T>(&self, msg: impl Into<String>) -> PResult<T> {
        Err(Diag::new(msg, self.span()))
    }

    // ---- layout helpers ------------------------------------------------

    fn at_block(&self) -> bool {
        matches!(self.peek(), Tok::Newline) && matches!(self.peek_at(1), Tok::Indent)
    }

    /// A statement ends at a newline, at the end of its enclosing block, or
    /// immediately after an indented block of its own.
    fn end_stmt(&mut self) -> PResult<()> {
        match self.peek() {
            Tok::Newline => {
                self.bump();
                Ok(())
            }
            Tok::Dedent | Tok::Eof => Ok(()),
            _ if self.pos > 0 && matches!(self.toks[self.pos - 1].tok, Tok::Dedent) => Ok(()),
            _ => self.err(format!("expected the end of the line, found {}", self.describe())),
        }
    }

    fn block(&mut self) -> PResult<Block> {
        let start = self.span();
        if !self.at_block() {
            return self.err(format!("expected an indented block, found {}", self.describe()));
        }
        self.bump();
        self.bump();
        let mut stmts = Vec::new();
        while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
            stmts.push(self.stmt()?);
            self.end_stmt()?;
        }
        if matches!(self.peek(), Tok::Dedent) {
            self.bump();
        }
        Ok(Block { stmts, span: start.to(self.prev_span()) })
    }

    fn single_expr_block(e: Expr) -> Block {
        let span = e.span;
        Block { stmts: vec![Stmt { attrs: Vec::new(), kind: StmtKind::Expr(e), span }], span }
    }

    // ---- scopes --------------------------------------------------------

    fn is_lifetime(&self, name: &str) -> bool {
        name == "static" || self.lifetimes.iter().any(|s| s.iter().any(|n| n == name))
    }

    fn declare_lifetime(&mut self, name: &str) {
        if let Some(scope) = self.lifetimes.last_mut() {
            scope.push(name.to_string());
        }
    }

    // ---- file ----------------------------------------------------------

    pub fn file(&mut self) -> PResult<File> {
        let mut file = File::default();
        loop {
            match self.peek().clone() {
                Tok::Doc { inner: true, text } => {
                    self.bump();
                    file.inner.push(Meta::Doc { inner: true, text });
                }
                Tok::Attr { inner: true, text } => {
                    self.bump();
                    file.inner.push(Meta::Attr { inner: true, text });
                }
                Tok::Newline => {
                    self.bump();
                }
                _ => break,
            }
        }
        while !matches!(self.peek(), Tok::Eof) {
            if matches!(self.peek(), Tok::Newline) {
                self.bump();
                continue;
            }
            if matches!(self.peek(), Tok::Indent) {
                return self.err("unexpected indentation");
            }
            file.items.push(self.item()?);
            self.end_stmt()?;
        }
        Ok(file)
    }
}
