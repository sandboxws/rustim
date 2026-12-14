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

use std::collections::HashSet;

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
    /// The token where the match guard being read starts. At its top level
    /// `(cond) -> body` ends the guard and is not a closure with a return
    /// type; inside a bracket it is a closure again.
    guard_at: Option<usize>,
    /// Types the file declares under a name that is not spelled like a type
    /// (`struct c_string`, `type handle = ...`).
    declared_types: HashSet<String>,
    /// Constants and statics the file declares under a name that is spelled
    /// like a type (`const C: [f32; 4]`), so `C[0]` is an element of it.
    declared_values: HashSet<String>,
    /// True while parsing the iterable or condition of a comprehension
    /// clause, where a `for` or `if` after a complete expression starts the
    /// next clause.
    in_clause: bool,
    /// True while parsing the first expression in parentheses or among the
    /// arguments of a call, where a `for` after it makes it the element of
    /// a comprehension.
    in_element: bool,
    /// True while parsing a call argument that began with `.`, where a `.`
    /// in operand position is the argument's implicit parameter.
    in_dot: bool,
    /// True while parsing the head of `if`, `while`, `for` or `match`, where
    /// a trailing closure's block could not be told from the body.
    in_header: bool,
    /// The `{` of a match with no arms while the head before it is read
    /// again, so that `{}` is not read as a struct literal there.
    empty_match_at: Option<usize>,
    /// Where each line of the source starts. Empty when the source is not
    /// known, and then everything counts as one line.
    line_starts: Vec<usize>,
}

/// Names that follow `struct`, `enum`, `union`, `trait` or `type` and would
/// not be read as type names by their spelling.
fn declared_types(toks: &[Token]) -> HashSet<String> {
    let mut names = HashSet::new();
    for pair in toks.windows(2) {
        if let (Tok::Ident(keyword), Tok::Ident(name)) = (&pair[0].tok, &pair[1].tok)
            && matches!(keyword.as_str(), "struct" | "enum" | "union" | "trait" | "type")
            && !is_type_name(name)
            && !KEYWORDS.contains(&name.as_str())
        {
            names.insert(name.clone());
        }
    }
    names
}

/// Names that follow `const` or `static` and would be read as type names
/// by their spelling. Associated constants are left out, and so are the
/// types of a pointer or reference: `where *const T: Send`, `&static T`.
fn declared_values(toks: &[Token]) -> HashSet<String> {
    let mut names = HashSet::new();
    // For each open block, whether it is the body of a type, an impl or a
    // trait. A constant there belongs to the type and is not named alone.
    let mut of_type: Vec<bool> = Vec::new();
    // The word that says what this line is, and the one for the line before.
    let mut head: Option<&str> = None;
    let mut last_head: Option<&str> = None;
    for (i, tok) in toks.iter().enumerate() {
        let keyword = match &tok.tok {
            Tok::Newline => {
                last_head = head.take();
                continue;
            }
            Tok::Indent => {
                of_type.push(matches!(last_head, Some("impl" | "trait" | "struct" | "enum" | "union")));
                continue;
            }
            Tok::Dedent => {
                of_type.pop();
                continue;
            }
            Tok::Ident(word) => word,
            _ => continue,
        };
        if head.is_none() && !matches!(keyword.as_str(), "pub" | "crate" | "super" | "self" | "in" | "unsafe" | "default") {
            head = Some(keyword);
        }
        if !matches!(keyword.as_str(), "const" | "static") || of_type.last() == Some(&true) {
            continue;
        }
        if i > 0 && matches!(&toks[i - 1].tok, Tok::Punct("*" | "&" | "&&")) {
            continue;
        }
        let mut next = i + 1;
        if matches!(toks.get(next).map(|t| &t.tok), Some(Tok::Ident(word)) if word == "mut") {
            next += 1;
        }
        if let (Some(Tok::Ident(name)), Some(Tok::Punct(":"))) =
            (toks.get(next).map(|t| &t.tok), toks.get(next + 1).map(|t| &t.tok))
            && is_type_name(name)
        {
            names.insert(name.clone());
        }
    }
    names
}

/// Whether an expression is `macro_rules! name ...`, which defines a macro.
fn defines_macro(e: &Expr) -> bool {
    matches!(&e.kind, ExprKind::MacroCall { path, body: MacroBody::Raw(_) }
        if matches!(&path.kind, ExprKind::Ident(name) if name == "macro_rules"))
}

pub fn parse(src: &str) -> Result<File, Diag> {
    parse_with_comments(src).map(|(file, _)| file)
}

/// Parse a file and also return its comments, which are not part of the tree.
pub fn parse_with_comments(src: &str) -> Result<(File, Vec<Comment>), Diag> {
    let (toks, comments) = lex_with_comments(src)?;
    Ok((Parser::new(toks).with_source(src).file()?, comments))
}

/// Parse a single-file program: a file whose top-level statements are the
/// body of `main`.
pub fn parse_script_with_comments(src: &str) -> Result<(File, Vec<Comment>), Diag> {
    let (toks, comments) = lex_with_comments(src)?;
    Ok((Parser::new(toks).with_source(src).script()?, comments))
}

/// Parse a single expression, as found inside a `{...}` of a format string.
pub fn parse_expr_fragment(src: &str) -> Result<Expr, Diag> {
    parse_expr_fragment_in(src, &Declared::default(), &[], &[], false)
}

/// Parse the code of a `{...}` of a format string as it is read where the
/// string is: with what the file declares, and the lifetimes and loop
/// labels in scope, so that `{break outer}` leaves `outer`; and, in a
/// closure shorthand, with `.` as its parameter, so that `{.name}` is
/// `it.name` (spec 7).
pub fn parse_expr_fragment_in(
    src: &str,
    declared: &Declared,
    lifetimes: &[String],
    labels: &[String],
    in_shorthand: bool,
) -> Result<Expr, Diag> {
    let toks = lex(src)?;
    let mut p = Parser::new(toks);
    p.declared_types.extend(declared.types.iter().cloned());
    p.declared_values.extend(declared.values.iter().cloned());
    p.lifetimes.push(lifetimes.to_vec());
    p.labels.extend(labels.iter().cloned());
    p.in_dot = in_shorthand;
    p.body_depth = 1;
    let e = p.expr()?;
    match p.peek() {
        Tok::Newline | Tok::Eof => Ok(e),
        _ => p.err("unexpected text after expression"),
    }
}

impl Parser {
    pub fn new(toks: Vec<Token>) -> Self {
        let declared_types = declared_types(&toks);
        let declared_values = declared_values(&toks);
        Parser {
            toks,
            pos: 0,
            lifetimes: Vec::new(),
            labels: Vec::new(),
            body_depth: 0,
            guard_at: None,
            declared_types,
            declared_values,
            in_clause: false,
            in_element: false,
            in_dot: false,
            in_header: false,
            empty_match_at: None,
            line_starts: Vec::new(),
        }
    }

    /// Tell the parser where lines start, for the rules that depend on it.
    pub fn with_source(mut self, src: &str) -> Self {
        self.line_starts = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
        self
    }

    pub(crate) fn line_of(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&start| start <= pos)
    }

    /// Whether `name` names a type: by its spelling, or because the file
    /// declares a type under that name.
    pub(crate) fn names_type(&self, name: &str) -> bool {
        is_type_name(name) || self.declared_types.contains(name)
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

    /// How far ahead the bracket is that closes the one `n` tokens ahead.
    /// Looking is cheaper than parsing and going back: a parse that is tried
    /// and then made again at each level of nesting takes time that doubles
    /// with each level.
    fn closing(&self, n: usize) -> Option<usize> {
        let mut depth = 0usize;
        for (i, t) in self.toks.iter().enumerate().skip(self.pos + n) {
            match t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth = depth.checked_sub(1)?;
                    if depth == 0 {
                        return Some(i - self.pos);
                    }
                }
                Tok::Eof => return None,
                _ => {}
            }
        }
        None
    }

    /// Whether the `union` here starts a union: it is a keyword only before
    /// a name (`union Bits`), and is a name itself before anything else
    /// (`union as u64`, `union(a, b)`).
    fn at_union(&self) -> bool {
        matches!(self.peek_at(1), Tok::Ident(name) if !KEYWORDS.contains(&name.as_str()))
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
            Tok::Ident(s) if s.starts_with("::") => self.err(format!("expected a name, found the path `{s}`")),
            Tok::Ident(s) if !KEYWORDS.contains(&s.as_str()) => {
                let s = s.clone();
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("expected a name, found {}", self.describe())),
        }
    }

    /// A name after `.` or `::`. A keyword of both languages is a name
    /// only as `r#name` there too, and Rustim's own words `then`, `and`,
    /// `or` and `not` are plain (spec 3). `ref` and `extern` are keywords
    /// of Rust that the parser knows by their place.
    fn member_name(&mut self) -> PResult<String> {
        if let Tok::Ident(s) = self.peek()
            && (KEYWORDS.contains(&s.as_str()) || matches!(s.as_str(), "ref" | "extern"))
            && !matches!(s.as_str(), "then" | "and" | "or" | "not")
        {
            let help = format!("a name that is a keyword is written `r#{s}`");
            return Err(Diag::new(format!("expected a name, found the keyword `{s}`"), self.span()).with_help(help));
        }
        self.ident_any()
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

    /// One level of nesting deeper, for as long as the result is held. Past
    /// the limit this is an error, where it would be a stack overflow.
    fn deeper(&self) -> PResult<crate::depth::Held> {
        self.deeper_by(crate::depth::LEVEL)
    }

    /// The same for what takes less of the stack than a whole expression:
    /// a pattern in a pattern, the `if` after an `else`.
    fn deeper_by(&self, cost: u32) -> PResult<crate::depth::Held> {
        crate::depth::hold(cost).ok_or_else(|| self.too_deep())
    }

    /// The start of a chain (`a + b + c`, `a.b().c()`): each link is taken
    /// from the same budget with [`Parser::link`].
    fn chain(&self) -> crate::depth::Held {
        crate::depth::hold(0).expect("nothing is always left")
    }

    fn link(&self, chain: &mut crate::depth::Held) -> PResult<()> {
        if chain.more(1) { Ok(()) } else { Err(self.too_deep()) }
    }

    fn too_deep(&self) -> Diag {
        let levels = crate::depth::LIMIT / crate::depth::LEVEL;
        Diag::new("this is nested too deeply", self.span()).with_help(format!(
            "the limit is {levels} levels of nesting, or {} links in one chain: give part of it a name with `let` or a function",
            crate::depth::LIMIT
        ))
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
        self.file_head(&mut file);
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
        file.declared = self.declared();
        Ok(file)
    }

    fn declared(&self) -> Declared {
        Declared { types: self.declared_types.clone(), values: self.declared_values.clone() }
    }

    /// A single-file program. Items go where they would in any file; the
    /// statements between them, in order, are the body of `main`.
    pub fn script(&mut self) -> PResult<File> {
        let mut file = File::default();
        self.file_head(&mut file);
        while !matches!(self.peek(), Tok::Eof) {
            if matches!(self.peek(), Tok::Newline) {
                self.bump();
                continue;
            }
            if matches!(self.peek(), Tok::Indent) {
                return self.err("unexpected indentation");
            }
            let test = matches!(self.peek(), Tok::Ident(s) if s == "test")
                && matches!(self.peek_at(1), Tok::Str { .. });
            if test {
                file.items.push(self.item()?);
            } else {
                // What it is shows after its attributes: `@cfg(unix) let a = 1`
                // is a statement of `main`, `@derive(Debug) struct S` an item.
                let save = self.pos;
                if matches!(self.peek(), Tok::Doc { .. } | Tok::Attr { .. }) {
                    self.meta();
                }
                let item = self.at_item_keyword() || matches!(self.peek(), Tok::RawRust(_));
                self.pos = save;
                self.body_depth = if item { 0 } else { 1 };
                let stmt = self.stmt();
                self.body_depth = 0;
                let stmt = stmt?;
                match stmt.kind {
                    StmtKind::Item(item) => file.items.push(*item),
                    // `macro_rules!` is an item wherever it stands, so that the
                    // items of the program see the macro too.
                    StmtKind::Expr(e) if defines_macro(&e) => {
                        let kind = ItemKind::Macro(e);
                        file.items.push(Item { meta: stmt.attrs, vis: String::new(), kind, span: stmt.span });
                    }
                    _ => file.script.push(stmt),
                }
            }
            self.end_stmt()?;
        }
        let main = file.items.iter().find(|i| matches!(&i.kind, ItemKind::Fn(f) if f.name == "main"));
        if let Some(main) = main
            && !file.script.is_empty()
        {
            return Err(Diag::new(
                "a file with top-level statements cannot also define `fn main`",
                main.span,
            )
            .with_help("the top-level statements are the program; move them into `main`, or remove it"));
        }
        file.declared = self.declared();
        Ok(file)
    }

    /// The `//!` lines and `@!attr` attributes at the top of a file.
    fn file_head(&mut self, file: &mut File) {
        loop {
            match self.peek().clone() {
                Tok::Doc { inner: true, text } => {
                    file.inner_spans.push(self.bump().span);
                    file.inner.push(Meta::Doc { inner: true, text });
                }
                Tok::Attr { inner: true, text } => {
                    file.inner_spans.push(self.bump().span);
                    file.inner.push(Meta::Attr { inner: true, text });
                }
                Tok::Newline => {
                    self.bump();
                }
                _ => break,
            }
        }
    }
}
