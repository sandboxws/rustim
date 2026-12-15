//! Writes a Rust syntax tree as Rustim: items, types and patterns here,
//! statements and expressions in `expr.rs`.
//!
//! Anything that has no Rustim spelling is an `Err` with the reason. The
//! caller then keeps the enclosing item as Rust, in a `rust` block.

use std::collections::HashSet;

use proc_macro2::{LineColumn, Span};
use syn::spanned::Spanned;
use syn::*;

use super::comments::Comment;

pub type R = std::result::Result<(), String>;

use super::normalize::{RESERVED, is_hard_break};

/// The arguments of an attribute that was written over several lines, on
/// one: `(\n    any(a, b),\n)` is `(any(a, b))`.
fn join_lines(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                loop {
                    let c = chars.next()?;
                    out.push(c);
                    match c {
                        // `\` at the end of a line joins the next line to
                        // it, without the spaces that line starts with.
                        '\\' if chars.peek() == Some(&'\n') => {
                            out.pop();
                            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                                chars.next();
                            }
                        }
                        '\\' => out.push(chars.next()?),
                        '"' => break,
                        '\n' => return None,
                        _ => {}
                    }
                }
            }
            '/' if matches!(chars.peek(), Some('/' | '*')) => return None,
            c if c.is_whitespace() => {
                while chars.peek().is_some_and(|c| c.is_whitespace()) {
                    chars.next();
                }
                // No space inside the brackets, and none before a comma.
                let before = out.chars().last();
                let after = chars.peek().copied();
                let tight = matches!(before, Some('(' | '[')) || matches!(after, Some(')' | ']' | ',') | None);
                if !tight {
                    out.push(' ');
                }
            }
            // `a, b,)`: the last comma was there for the line break.
            ')' | ']' if out.ends_with(',') => {
                out.pop();
                out.push(c);
            }
            c => out.push(c),
        }
    }
    Some(out)
}

/// The arguments of an attribute that must keep their lines, because of a
/// comment between them: each line after the first is moved to sit under
/// the attribute. A string that runs over a line break would be changed by
/// the move, so it is refused.
fn keep_lines(text: &str, pad: &str) -> Option<String> {
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => loop {
                match chars.next()? {
                    '\\' => _ = chars.next(),
                    '"' => break,
                    '\n' => return None,
                    _ => {}
                }
            },
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|&c| c != '\n') {
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            _ => {}
        }
    }
    let mut lines = text.split('\n');
    let mut out = lines.next()?.trim_end().to_string();
    let rest: Vec<&str> = lines.collect();
    let width = |l: &str| l.len() - l.trim_start().len();
    let common = rest.iter().filter(|l| !l.trim().is_empty()).map(|l| width(l)).min().unwrap_or(0);
    for line in rest {
        out.push('\n');
        if !line.trim().is_empty() {
            out.push_str(pad);
            out.push_str(line[common..].trim_end());
        }
    }
    Some(out)
}

pub const PRIMITIVES: &[&str] = &[
    "bool", "char", "str", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32",
    "f64",
];

pub fn no<T>(what: &str) -> std::result::Result<T, String> {
    Err(what.to_string())
}

pub struct Printer<'a> {
    pub out: String,
    pub(super) indent: usize,
    /// An indented block has just ended: what follows starts a new line.
    pub(super) need_break: bool,
    src: &'a str,
    line_starts: Vec<usize>,
    comments: &'a [Comment],
    next_comment: usize,
    /// The last source line written, for keeping blank lines.
    last_line: usize,
    /// Nothing has been written in the current block yet.
    fresh: bool,
    /// Names bound somewhere in the function being printed.
    pub(super) locals: HashSet<String>,
    /// Types and values the file declares, whatever their spelling.
    pub(super) types: HashSet<String>,
    pub(super) values: HashSet<String>,
    /// Functions the file defines or imports by name. One named like a
    /// builtin macro takes the bare name, so the macro keeps its `!`.
    pub(super) names: HashSet<String>,
    /// Where the item being printed is in the file, when its parts (the
    /// members of an impl, the items of a module) can be kept as Rust one
    /// by one: the index of each item on the way down from the top.
    pub at: Option<Vec<usize>>,
    /// The pieces to keep as Rust.
    pub raw: HashSet<Vec<usize>>,
    /// Where each piece is in `out`.
    pub spans: Vec<(Vec<usize>, usize, usize)>,
    /// Pieces that turned out to have no Rustim spelling, and why.
    pub failed: Vec<(Vec<usize>, String)>,
    /// True inside the arguments of a macro that is not a standard one:
    /// it sees every token, so nothing in there may be respelled loosely.
    pub exact: bool,
    /// Macro calls, by line and column, whose arguments are passed through
    /// as tokens even though they would parse as expressions.
    pub raw_macros: HashSet<(usize, usize)>,
    /// String literals, by line and column, that are the format string of
    /// a standard macro: the code in their braces is Rustim.
    pub(super) format_strings: HashSet<(usize, usize)>,
    /// Inside the body of a function, where the translator reads `_`
    /// among generic arguments as a type to infer.
    pub(super) in_body: bool,
}

/// A point to return to when an attempt to print something is abandoned.
pub struct Mark {
    len: usize,
    next_comment: usize,
    need_break: bool,
    last_line: usize,
    fresh: bool,
}

impl<'a> Printer<'a> {
    pub fn new(src: &'a str, comments: &'a [Comment], file: &File) -> Self {
        let mut p = Printer {
            out: String::new(),
            indent: 0,
            need_break: false,
            src,
            line_starts: std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect(),
            comments,
            next_comment: 0,
            last_line: 0,
            fresh: true,
            locals: HashSet::new(),
            types: HashSet::new(),
            values: HashSet::new(),
            names: HashSet::new(),
            at: None,
            exact: false,
            raw: HashSet::new(),
            spans: Vec::new(),
            failed: Vec::new(),
            raw_macros: HashSet::new(),
            format_strings: HashSet::new(),
            in_body: false,
        };
        p.declare(&file.items);
        p
    }

    /// What the items declare, inline modules included: the translator
    /// keeps one set of names for the whole file.
    fn declare(&mut self, items: &[Item]) {
        for item in items {
            match item {
                Item::Struct(i) => _ = self.types.insert(i.ident.to_string()),
                Item::Enum(i) => _ = self.types.insert(i.ident.to_string()),
                Item::Union(i) => _ = self.types.insert(i.ident.to_string()),
                Item::Trait(i) => _ = self.types.insert(i.ident.to_string()),
                Item::Type(i) => _ = self.types.insert(i.ident.to_string()),
                Item::Const(i) => _ = self.values.insert(i.ident.to_string()),
                Item::Static(i) => _ = self.values.insert(i.ident.to_string()),
                Item::Fn(f) => _ = self.names.insert(f.sig.ident.to_string()),
                Item::Use(u) => Self::declare_use(&u.tree, None, &mut self.names),
                Item::Mod(m) => {
                    if let Some((_, items)) = &m.content {
                        self.declare(items);
                    }
                }
                _ => {}
            }
        }
    }

    /// The names a `use` brings in. `self` in a group is the name of the
    /// module the group is of: `use std::panic::{self}` brings in `panic`,
    /// which then is the module and no longer the macro.
    fn declare_use(tree: &UseTree, parent: Option<&syn::Ident>, names: &mut HashSet<String>) {
        match tree {
            UseTree::Path(p) => Self::declare_use(&p.tree, Some(&p.ident), names),
            UseTree::Name(n) if n.ident == "self" => {
                if let Some(parent) = parent {
                    names.insert(parent.to_string());
                }
            }
            UseTree::Name(n) => _ = names.insert(n.ident.to_string()),
            UseTree::Rename(r) => _ = names.insert(r.rename.to_string()),
            UseTree::Group(g) => g.items.iter().for_each(|t| Self::declare_use(t, parent, names)),
            UseTree::Glob(_) => {}
        }
    }

    // ---- Text -------------------------------------------------------------

    pub fn mark(&self) -> Mark {
        Mark {
            len: self.out.len(),
            next_comment: self.next_comment,
            need_break: self.need_break,
            last_line: self.last_line,
            fresh: self.fresh,
        }
    }

    pub fn reset(&mut self, m: &Mark) {
        self.out.truncate(m.len);
        self.next_comment = m.next_comment;
        self.need_break = m.need_break;
        self.last_line = m.last_line;
        self.fresh = m.fresh;
    }

    pub fn w(&mut self, s: &str) {
        if self.need_break {
            self.need_break = false;
            self.newline();
        }
        self.out.push_str(s);
    }

    fn newline(&mut self) {
        self.out.push('\n');
        for _ in 0..self.indent {
            self.out.push_str("  ");
        }
    }

    /// How wide the line being written is so far, in characters.
    fn line_width(&self) -> usize {
        let start = self.out.rfind('\n').map_or(0, |i| i + 1);
        self.out[start..].chars().count()
    }

    /// Print something on one line, or not at all. `Ok(false)` means it
    /// needs more than one line and nothing was written.
    pub fn inline(&mut self, f: impl FnOnce(&mut Self) -> R) -> std::result::Result<bool, String> {
        let mark = self.mark();
        f(self)?;
        if self.need_break || self.out[mark.len..].contains('\n') {
            self.reset(&mark);
            return Ok(false);
        }
        Ok(true)
    }

    /// Run `f` one level deeper. What follows the block starts a new line.
    pub fn indented(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.indent += 1;
        let fresh = std::mem::replace(&mut self.fresh, true);
        self.need_break = false;
        let result = f(self);
        self.indent -= 1;
        self.fresh = fresh;
        self.need_break = true;
        result
    }

    pub fn offset(&self, at: LineColumn) -> usize {
        let start = self.line_starts[at.line - 1];
        let line = &self.src[start..];
        start + line.char_indices().nth(at.column).map_or(line.len(), |(i, _)| i)
    }

    pub fn source(&self, span: Span) -> &'a str {
        &self.src[self.offset(span.start())..self.offset(span.end())]
    }

    /// Start the line of an item, statement, field or arm: the comments
    /// above it first, and a blank line if the source had one.
    pub fn lead(&mut self, span: Span) {
        let line = span.start().line;
        self.comments_before(line);
        self.gap(line);
        self.need_break = false;
        if !self.out.is_empty() {
            self.newline();
        }
        self.fresh = false;
        self.last_line = line;
    }

    fn gap(&mut self, line: usize) {
        if !self.fresh && line > self.last_line + 1 && !self.out.is_empty() {
            self.out.push('\n');
        }
    }

    /// Write the comments that stand on lines before `line`.
    pub fn comments_before(&mut self, line: usize) {
        while let Some(c) = self.comments.get(self.next_comment)
            && c.line < line
        {
            self.next_comment += 1;
            self.gap(c.line);
            self.need_break = false;
            if !self.out.is_empty() {
                self.newline();
            }
            let pad = "  ".repeat(self.indent);
            let text = c.text.lines().map(str::trim).collect::<Vec<_>>().join(&format!("\n{pad}"));
            self.out.push_str(&text);
            self.fresh = false;
            self.last_line = c.end_line;
        }
    }

    /// Finish what `lead` started: a comment at the end of the last line
    /// stays there, and comments from inside follow.
    pub fn trail(&mut self, span: Span) {
        let end = span.end().line;
        if let Some(c) = self.comments.get(self.next_comment)
            && c.line == end
            && !c.own_line
            && !self.need_break
            && c.text.starts_with("//")
            && !self.out.ends_with('\n')
        {
            self.next_comment += 1;
            self.out.push_str("  ");
            self.out.push_str(&c.text);
        }
        let broke = self.need_break;
        self.comments_before(end + 1);
        self.need_break = broke;
        self.last_line = end;
    }

    /// Pass over the comments inside a span that is copied as it is. One
    /// after its end, on its last line, is not in the copy and is kept.
    pub fn skip_comments(&mut self, span: Span) {
        let end = self.offset(span.end());
        while self.comments.get(self.next_comment).is_some_and(|c| c.at < end) {
            self.next_comment += 1;
        }
        self.last_line = span.end().line;
    }

    /// Source text as a block of raw lines, one level deeper than here.
    pub fn raw_lines(&mut self, text: &str) {
        let lines: Vec<&str> = text.lines().collect();
        let first = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
        let last = lines.iter().rposition(|l| !l.trim().is_empty()).map_or(0, |i| i + 1);
        let lines = &lines[first..last.max(first)];
        // A line that starts inside a string is part of the string: it is
        // kept to the letter, behind the indentation of the block.
        let mut scan = rustim::lexer::StringLines::default();
        let inside: Vec<bool> = lines
            .iter()
            .map(|l| {
                let inside = scan.inside();
                scan.line(l);
                inside
            })
            .collect();
        let width = |l: &str| l.len() - l.trim_start().len();
        let min = lines
            .iter()
            .zip(&inside)
            .filter(|(l, inside)| !**inside && !l.trim().is_empty())
            .map(|(l, _)| width(l))
            .min()
            .unwrap_or(0);
        self.need_break = false;
        for (l, &inside) in lines.iter().zip(&inside) {
            self.out.push('\n');
            if inside {
                for _ in 0..self.indent + 1 {
                    self.out.push_str("  ");
                }
                self.out.push_str(l);
            } else if !l.trim().is_empty() {
                for _ in 0..self.indent + 1 {
                    self.out.push_str("  ");
                }
                self.out.push_str(&rust_line(&l[min.min(width(l))..]));
            }
        }
        self.need_break = true;
    }

    // ---- Names ------------------------------------------------------------

    pub fn ident(&mut self, i: &Ident) -> R {
        let name = i.to_string();
        // A name that Rustim reserves is written as a raw identifier, which
        // Rust reads as the same name.
        if RESERVED.contains(&name.as_str()) {
            self.w("r#");
        }
        self.w(&name);
        Ok(())
    }

    /// A name after a dot, where keywords are allowed.
    pub fn member_name(&mut self, i: &Ident) {
        self.w(&i.to_string());
    }

    pub fn lifetime(&mut self, l: &Lifetime) {
        self.w(&l.ident.to_string());
    }

    /// A lifetime among generic arguments. Inside a body `_` there is a
    /// type to infer, so the anonymous lifetime is written `'_`.
    fn lifetime_arg(&mut self, l: &Lifetime) {
        if l.ident == "_" && self.in_body {
            self.w("'");
        }
        self.lifetime(l);
    }

    /// Spelled like a type: `Foo`, `T`, `u8`, `Self`, or declared as one.
    pub fn type_like(&self, name: &str) -> bool {
        if self.types.contains(name) || PRIMITIVES.contains(&name) {
            return true;
        }
        if self.values.contains(name) {
            return false;
        }
        name.starts_with(|c: char| c.is_ascii_uppercase()) && !Self::upper_snake(name)
    }

    pub fn upper_snake(name: &str) -> bool {
        name.len() >= 2
            && name.starts_with(|c: char| c.is_ascii_uppercase())
            && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
    }

    /// Spelled like a value: `MAX_LEN`, or declared as a const or static.
    pub fn value_like(&self, name: &str) -> bool {
        self.values.contains(name) || (Self::upper_snake(name) && !self.types.contains(name))
    }

    // ---- Attributes -------------------------------------------------------

    /// Attributes and doc comments, each on its own line, ending on a new one.
    /// The comments among them keep their places: on the lines between
    /// them and before what they are attached to, or at the end of the line
    /// of an attribute.
    pub fn attrs(&mut self, attrs: &[Attribute]) -> R {
        for a in attrs {
            // `#![...]` belongs to what it is inside of: a file or a module.
            if matches!(a.style, AttrStyle::Inner(_)) {
                return no("an inner attribute inside an item");
            }
            self.comments_on_lines_before(a.span().start().line);
            self.attr(a)?;
            let end = self.offset(a.span().end());
            if let Some(c) = self.comments.get(self.next_comment)
                && !c.own_line
                && c.text.starts_with("//")
                && self.src.get(end..c.at).is_some_and(|between| between.trim().is_empty())
            {
                self.next_comment += 1;
                self.out.push_str("  ");
                self.out.push_str(&c.text);
            }
            self.newline();
        }
        if let Some(last) = attrs.last() {
            let next = self.code_line_after(self.offset(last.span().end()));
            self.comments_on_lines_before(next);
        }
        Ok(())
    }

    /// Write, each on a line of its own, the comments not written yet that
    /// stand on lines before `line`. A line is started already.
    fn comments_on_lines_before(&mut self, line: usize) {
        while let Some(c) = self.comments.get(self.next_comment)
            && c.line < line
        {
            self.next_comment += 1;
            let pad = "  ".repeat(self.indent);
            let text = c.text.lines().map(str::trim).collect::<Vec<_>>().join(&format!("\n{pad}"));
            self.out.push_str(&text);
            self.newline();
            self.last_line = c.end_line;
        }
    }

    /// The line of the first thing after `at` that is neither space nor a
    /// comment.
    fn code_line_after(&self, at: usize) -> usize {
        let b = self.src.as_bytes();
        let mut i = at;
        while i < b.len() {
            if b[i].is_ascii_whitespace() {
                i += 1;
            } else if b[i..].starts_with(b"//") {
                i = self.src[i..].find('\n').map_or(b.len(), |n| i + n);
            } else if b[i..].starts_with(b"/*") {
                let mut depth = 0usize;
                while i < b.len() {
                    if b[i..].starts_with(b"/*") {
                        depth += 1;
                        i += 2;
                    } else if b[i..].starts_with(b"*/") {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            } else {
                break;
            }
        }
        self.line_starts.partition_point(|&s| s <= i)
    }

    /// Attributes of a parameter or a field written on one line.
    pub(super) fn attrs_inline(&mut self, attrs: &[Attribute]) -> R {
        for a in attrs {
            if a.path().is_ident("doc") {
                return no("a doc comment inside a line");
            }
            self.attr(a)?;
            self.w(" ");
        }
        Ok(())
    }

    pub fn attr(&mut self, a: &Attribute) -> R {
        let inner = matches!(a.style, AttrStyle::Inner(_));
        if a.path().is_ident("doc")
            && let Meta::NameValue(MetaNameValue { value: Expr::Lit(ExprLit { lit: Lit::Str(text), .. }), .. }) = &a.meta
        {
            let text = text.value();
            let pad = "  ".repeat(self.indent);
            let marker = if inner { "//!" } else { "///" };
            // Two spaces at the end of a line are a line break in Markdown.
            // `///` does not keep them: the line is written as the attribute.
            let lines: Vec<String> = text
                .split('\n')
                .map(|l| if is_hard_break(l) { format!("{}doc = {l:?}", if inner { "@!" } else { "@" }) } else { format!("{marker}{}", l.trim_end()) })
                .collect();
            self.w(&lines.join(&format!("\n{pad}")));
            return Ok(());
        }
        let path = a.path();
        self.w(if inner { "@!" } else { "@" });
        if path.leading_colon.is_some() {
            self.w("::");
        }
        let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        self.w(&names.join("."));
        // Everything after the path is passed through as written.
        let whole = self.source(a.bracket_token.span.join());
        let rest = &whole[1..whole.len() - 1];
        let after_path = self.offset(path.span().end()) - self.offset(a.bracket_token.span.open().start()) - 1;
        let rest = rest.get(after_path..).unwrap_or("");
        if rest.contains('\n') {
            // Written on one line. Text inside a string is left alone, so
            // a string or a comment with a line break in it is refused.
            if let Some(joined) = join_lines(rest) {
                self.w(&joined);
                return Ok(());
            }
            // A comment between the lines: they stay as they are.
            let pad = "  ".repeat(self.indent);
            let kept = if rest.starts_with('(') { keep_lines(rest, &pad) } else { None };
            let Some(kept) = kept else { return no("an attribute with a line break in a string") };
            self.w(&kept);
            self.skip_comments(a.bracket_token.span.join());
            return Ok(());
        }
        self.w(rest.trim_end());
        // The comments in it went with it.
        self.pass_comments_in(self.offset(path.span().end()), self.offset(a.span().end()));
        Ok(())
    }

    /// Pass over the comments from `from` to `to`, which were written with
    /// the text they are in. One before `from` is still to be written, and
    /// so are those after it.
    fn pass_comments_in(&mut self, from: usize, to: usize) {
        while let Some(c) = self.comments.get(self.next_comment)
            && c.at >= from
            && c.at < to
        {
            self.next_comment += 1;
        }
    }

    fn vis(&mut self, v: &Visibility) -> R {
        match v {
            Visibility::Inherited => {}
            Visibility::Public(_) => self.w("pub "),
            Visibility::Restricted(r) => {
                self.w("pub(");
                if r.in_token.is_some() {
                    self.w("in ");
                }
                self.type_path(None, &r.path)?;
                self.w(") ");
            }
        }
        Ok(())
    }

    // ---- Items ------------------------------------------------------------

    /// One item, with the comments around it.
    pub fn item(&mut self, item: &Item) -> R {
        self.lead(item.span());
        self.item_inner(item)?;
        self.trail(item.span());
        Ok(())
    }

    /// An item kept as Rust.
    pub fn raw_item(&mut self, span: Span) {
        self.lead(span);
        self.w("rust");
        // Whole lines, so the block keeps its shape.
        let start = self.line_starts[span.start().line - 1];
        let end = self.offset(span.end());
        let first_col = self.offset(span.start()) - start;
        let text = format!("{}{}", " ".repeat(first_col), &self.src[start + first_col..end]);
        self.raw_lines(&text);
        self.skip_comments(span);
    }

    pub(super) fn item_inner(&mut self, item: &Item) -> R {
        self.locals.clear();
        match item {
            Item::Fn(f) => {
                self.attrs(&f.attrs)?;
                self.vis(&f.vis)?;
                self.function(&f.sig, Some(&f.block))
            }
            Item::Struct(s) => {
                self.attrs(&s.attrs)?;
                self.vis(&s.vis)?;
                self.w("struct ");
                self.ident(&s.ident)?;
                self.generics(&s.generics)?;
                match &s.fields {
                    Fields::Named(named) => {
                        self.where_clause(&s.generics)?;
                        if named.named.is_empty() {
                            self.w(" {}");
                            return Ok(());
                        }
                        self.fields(named)
                    }
                    Fields::Unnamed(unnamed) => {
                        self.tuple_fields(unnamed)?;
                        self.where_clause(&s.generics)
                    }
                    Fields::Unit => self.where_clause(&s.generics),
                }
            }
            Item::Enum(e) => {
                self.attrs(&e.attrs)?;
                self.vis(&e.vis)?;
                self.w("enum ");
                self.ident(&e.ident)?;
                self.generics(&e.generics)?;
                self.where_clause(&e.generics)?;
                if e.variants.is_empty() {
                    return Ok(());
                }
                self.indented(|p| {
                    for v in &e.variants {
                        p.lead(v.span());
                        p.attrs(&v.attrs)?;
                        p.ident(&v.ident)?;
                        match &v.fields {
                            Fields::Named(named) if named.named.iter().any(|f| !f.attrs.is_empty()) => {
                                // Documented or attributed fields take a line each.
                                p.w(" {");
                                let count = named.named.len();
                                p.indented(|p| {
                                    for (i, f) in named.named.iter().enumerate() {
                                        p.fresh_line();
                                        p.attrs(&f.attrs)?;
                                        p.vis(&f.vis)?;
                                        p.ident(f.ident.as_ref().unwrap())?;
                                        p.w(": ");
                                        p.ty(&f.ty, true)?;
                                        if i + 1 < count {
                                            p.w(",");
                                        }
                                    }
                                    Ok(())
                                })?;
                                p.w("}");
                            }
                            Fields::Named(named) => {
                                p.w(" { ");
                                for (i, f) in named.named.iter().enumerate() {
                                    if i > 0 {
                                        p.w(", ");
                                    }
                                    p.attrs_inline(&f.attrs)?;
                                    p.vis(&f.vis)?;
                                    p.ident(f.ident.as_ref().unwrap())?;
                                    p.w(": ");
                                    p.ty(&f.ty, true)?;
                                }
                                p.w(" }");
                            }
                            Fields::Unnamed(unnamed) => p.tuple_fields(unnamed)?,
                            Fields::Unit => {}
                        }
                        if let Some((_, value)) = &v.discriminant {
                            p.w(" = ");
                            p.expr(value)?;
                        }
                        p.trail(v.span());
                    }
                    Ok(())
                })
            }
            Item::Union(u) => {
                self.attrs(&u.attrs)?;
                self.vis(&u.vis)?;
                self.w("union ");
                self.ident(&u.ident)?;
                self.generics(&u.generics)?;
                self.where_clause(&u.generics)?;
                self.fields(&u.fields)
            }
            Item::Impl(i) => self.item_impl(i),
            Item::Trait(t) => self.item_trait(t),
            Item::Type(t) => {
                self.attrs(&t.attrs)?;
                self.vis(&t.vis)?;
                self.w("type ");
                self.ident(&t.ident)?;
                self.generics(&t.generics)?;
                self.w(" = ");
                self.ty(&t.ty, true)?;
                self.where_clause(&t.generics)
            }
            Item::Const(c) => {
                if !c.generics.params.is_empty() {
                    return no("a generic const");
                }
                self.attrs(&c.attrs)?;
                self.vis(&c.vis)?;
                self.w("const ");
                self.ident(&c.ident)?;
                self.w(": ");
                self.ty(&c.ty, true)?;
                self.w(" = ");
                self.expr(&c.expr)
            }
            Item::Static(s) => {
                self.attrs(&s.attrs)?;
                self.vis(&s.vis)?;
                self.w("static ");
                if matches!(s.mutability, StaticMutability::Mut(_)) {
                    self.w("mut ");
                }
                self.ident(&s.ident)?;
                self.w(": ");
                self.ty(&s.ty, true)?;
                self.w(" = ");
                self.expr(&s.expr)
            }
            Item::Mod(m) => {
                if m.unsafety.is_some() {
                    return no("an unsafe module");
                }
                for a in m.attrs.iter().filter(|a| matches!(a.style, AttrStyle::Outer)) {
                    self.attr(a)?;
                    self.newline();
                }
                self.vis(&m.vis)?;
                self.w("mod ");
                self.ident(&m.ident)?;
                let Some((_, items)) = &m.content else {
                    if m.attrs.iter().any(|a| matches!(a.style, AttrStyle::Inner(_))) {
                        return no("an inner attribute on a module in another file");
                    }
                    return Ok(());
                };
                if items.is_empty() {
                    return no("an inline module with nothing in it");
                }
                // A module is a file of its own as far as names go.
                let (types, values) = (self.types.clone(), self.values.clone());
                let result = self.indented(|p| {
                    // `//!` and `#![...]` are the first lines of the body.
                    for a in m.attrs.iter().filter(|a| matches!(a.style, AttrStyle::Inner(_))) {
                        p.fresh_line();
                        p.attr(a)?;
                    }
                    for (j, item) in items.iter().enumerate() {
                        p.piece(j, item.span(), |p| p.item(item));
                    }
                    Ok(())
                });
                (self.types, self.values) = (types, values);
                result
            }
            Item::Use(u) => {
                self.attrs(&u.attrs)?;
                self.vis(&u.vis)?;
                self.w("use ");
                if u.leading_colon.is_some() {
                    self.w("::");
                }
                self.use_tree(&u.tree)
            }
            Item::ExternCrate(e) => {
                self.attrs(&e.attrs)?;
                self.vis(&e.vis)?;
                self.w("extern crate ");
                self.ident(&e.ident)?;
                if let Some((_, name)) = &e.rename {
                    self.w(" as ");
                    self.ident(name)?;
                }
                Ok(())
            }
            Item::ForeignMod(f) => {
                self.attrs(&f.attrs)?;
                if f.unsafety.is_some() {
                    self.w("unsafe ");
                }
                self.abi(&f.abi);
                if f.items.is_empty() {
                    return no("an empty extern block");
                }
                self.indented(|p| {
                    for item in &f.items {
                        p.lead(item.span());
                        match item {
                            ForeignItem::Fn(func) => {
                                p.attrs(&func.attrs)?;
                                p.vis(&func.vis)?;
                                p.function(&func.sig, None)?;
                            }
                            ForeignItem::Static(s) => {
                                p.attrs(&s.attrs)?;
                                p.vis(&s.vis)?;
                                p.w("static ");
                                if matches!(s.mutability, StaticMutability::Mut(_)) {
                                    p.w("mut ");
                                }
                                p.ident(&s.ident)?;
                                p.w(": ");
                                p.ty(&s.ty, true)?;
                            }
                            _ => return no("this kind of item in an extern block"),
                        }
                        p.trail(item.span());
                    }
                    Ok(())
                })
            }
            Item::Macro(m) => {
                self.attrs(&m.attrs)?;
                self.item_macro(&m.mac, m.ident.as_ref())
            }
            _ => no("this kind of item"),
        }
    }

    /// `macro_rules! name` and other macros used as items: the body is
    /// passed through as raw lines.
    pub fn item_macro(&mut self, mac: &Macro, name: Option<&Ident>) -> R {
        if mac.path.leading_colon.is_some() {
            self.w("::");
        }
        let names: Vec<String> = mac.path.segments.iter().map(|s| s.ident.to_string()).collect();
        self.w(&names.join("."));
        self.w("!");
        if let Some(name) = name {
            self.w(" ");
            self.ident(name)?;
        }
        if mac.tokens.is_empty() {
            self.w(" {}");
            return Ok(());
        }
        let span = mac.delimiter.span();
        let body = &self.src[self.offset(span.open().end())..self.offset(span.close().start())];
        // On one line it stays on one line.
        if !body.contains('\n') && !body.contains("//") {
            self.w(" { ");
            self.w(body.trim());
            self.w(" }");
            return Ok(());
        }
        // Keep the first line's place in the block.
        let first_col = self.offset(span.open().end()) - self.line_starts[span.open().start().line - 1];
        let text = format!("{}{}", " ".repeat(first_col), body);
        self.raw_lines(&text);
        self.skip_comments(span.join());
        Ok(())
    }

    fn fields(&mut self, named: &FieldsNamed) -> R {
        self.indented(|p| {
            for f in &named.named {
                p.lead(f.span());
                p.attrs(&f.attrs)?;
                p.vis(&f.vis)?;
                p.ident(f.ident.as_ref().unwrap())?;
                p.w(": ");
                p.ty(&f.ty, true)?;
                p.trail(f.span());
            }
            Ok(())
        })
    }

    fn tuple_fields(&mut self, unnamed: &FieldsUnnamed) -> R {
        self.w("(");
        for (i, f) in unnamed.unnamed.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.attrs_inline(&f.attrs)?;
            self.vis(&f.vis)?;
            self.ty(&f.ty, true)?;
        }
        self.w(")");
        Ok(())
    }

    fn abi(&mut self, abi: &Abi) {
        self.w("extern");
        if let Some(name) = &abi.name {
            self.w(" ");
            self.w(&name.token().to_string());
        }
    }

    fn item_impl(&mut self, i: &ItemImpl) -> R {
        if i.defaultness.is_some() {
            return no("a `default impl`");
        }
        self.attrs(&i.attrs)?;
        if i.unsafety.is_some() {
            self.w("unsafe ");
        }
        self.w("impl");
        self.generics(&i.generics)?;
        self.w(" ");
        if let Some((negative, path, _)) = &i.trait_ {
            if negative.is_some() {
                return no("a negative impl");
            }
            self.type_path(None, path)?;
            self.w(" for ");
        }
        self.ty(&i.self_ty, false)?;
        self.where_clause(&i.generics)?;
        if i.items.is_empty() {
            return Ok(());
        }
        self.indented(|p| {
            for (j, item) in i.items.iter().enumerate() {
                // A member with no Rustim spelling stays as Rust, in a
                // `rust` block of its own, and the rest of the impl is kept.
                p.piece(j, item.span(), |p| {
                    // Nothing inside a member is kept apart from it.
                    p.at = None;
                    p.impl_member(item)
                });
            }
            Ok(())
        })
    }

    /// Print one piece of a file that can be kept as Rust on its own: a
    /// top-level item, an item of a module, a member of an impl. It is
    /// written as Rust when that was asked for, or when it has no Rustim
    /// spelling.
    pub fn piece(&mut self, index: usize, span: Span, f: impl FnOnce(&mut Self) -> R) {
        let key = self.at.as_ref().map(|at| {
            let mut key = at.clone();
            key.push(index);
            key
        });
        let start = self.out.len();
        let forced = key.as_ref().is_some_and(|k| self.raw.contains(k));
        let mark = self.mark();
        let (spans, failed) = (self.spans.len(), self.failed.len());
        let outer = std::mem::replace(&mut self.at, key.clone());
        let result = if forced { Err(String::new()) } else { f(self) };
        self.at = outer;
        if let Err(why) = result {
            self.reset(&mark);
            self.spans.truncate(spans);
            self.failed.truncate(failed);
            self.raw_item(span);
            if let Some(key) = &key
                && !forced
            {
                self.failed.push((key.clone(), why));
            }
        }
        if let Some(key) = key {
            self.spans.push((key, start, self.out.len()));
        }
    }

    fn impl_member(&mut self, item: &ImplItem) -> R {
        self.lead(item.span());
        self.locals.clear();
        match item {
            ImplItem::Fn(f) => {
                if f.defaultness.is_some() {
                    return no("a `default fn`");
                }
                self.attrs(&f.attrs)?;
                self.vis(&f.vis)?;
                self.function(&f.sig, Some(&f.block))?;
            }
            ImplItem::Const(c) => {
                self.attrs(&c.attrs)?;
                self.vis(&c.vis)?;
                self.w("const ");
                self.ident(&c.ident)?;
                self.w(": ");
                self.ty(&c.ty, true)?;
                self.w(" = ");
                self.expr(&c.expr)?;
            }
            ImplItem::Type(t) => {
                self.attrs(&t.attrs)?;
                self.vis(&t.vis)?;
                self.w("type ");
                self.ident(&t.ident)?;
                self.generics(&t.generics)?;
                self.w(" = ");
                self.ty(&t.ty, true)?;
                self.where_clause(&t.generics)?;
            }
            // A macro that writes members.
            ImplItem::Macro(m) => {
                self.attrs(&m.attrs)?;
                self.item_macro(&m.mac, None)?;
            }
            _ => return no("this kind of item in an impl"),
        }
        self.trail(item.span());
        Ok(())
    }

    fn item_trait(&mut self, t: &ItemTrait) -> R {
        if t.auto_token.is_some() {
            return no("an auto trait");
        }
        self.attrs(&t.attrs)?;
        self.vis(&t.vis)?;
        if t.unsafety.is_some() {
            self.w("unsafe ");
        }
        self.w("trait ");
        self.ident(&t.ident)?;
        self.generics(&t.generics)?;
        if !t.supertraits.is_empty() {
            self.w(": ");
            self.bounds(t.supertraits.iter())?;
        }
        self.where_clause(&t.generics)?;
        if t.items.is_empty() {
            return Ok(());
        }
        self.indented(|p| {
            for item in &t.items {
                p.lead(item.span());
                p.locals.clear();
                match item {
                    TraitItem::Fn(f) => {
                        p.attrs(&f.attrs)?;
                        p.function(&f.sig, f.default.as_ref())?;
                    }
                    TraitItem::Const(c) => {
                        if !c.generics.params.is_empty() {
                            return no("a generic const");
                        }
                        p.attrs(&c.attrs)?;
                        p.w("const ");
                        p.ident(&c.ident)?;
                        p.w(": ");
                        p.ty(&c.ty, true)?;
                        if let Some((_, value)) = &c.default {
                            p.w(" = ");
                            p.expr(value)?;
                        }
                    }
                    TraitItem::Type(ty) => {
                        p.attrs(&ty.attrs)?;
                        p.w("type ");
                        p.ident(&ty.ident)?;
                        p.generics(&ty.generics)?;
                        if !ty.bounds.is_empty() {
                            p.w(": ");
                            p.bounds(ty.bounds.iter())?;
                        }
                        if let Some((_, default)) = &ty.default {
                            p.w(" = ");
                            p.ty(default, true)?;
                        }
                        p.where_clause(&ty.generics)?;
                    }
                    TraitItem::Macro(m) => {
                        p.attrs(&m.attrs)?;
                        p.item_macro(&m.mac, None)?;
                    }
                    _ => return no("this kind of item in a trait"),
                }
                p.trail(item.span());
            }
            Ok(())
        })
    }

    fn use_tree(&mut self, tree: &UseTree) -> R {
        match tree {
            UseTree::Path(p) => {
                self.ident(&p.ident)?;
                self.w(".");
                self.use_tree(&p.tree)
            }
            UseTree::Name(n) => self.ident(&n.ident),
            UseTree::Rename(r) => {
                self.ident(&r.ident)?;
                self.w(" as ");
                self.w(&r.rename.to_string());
                Ok(())
            }
            UseTree::Glob(_) => {
                self.w("*");
                Ok(())
            }
            UseTree::Group(g) => {
                self.w("{");
                for (i, t) in g.items.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.use_tree(t)?;
                }
                self.w("}");
                Ok(())
            }
        }
    }

    /// A function's signature and body. Without a body it is a declaration.
    pub fn function(&mut self, sig: &Signature, body: Option<&Block>) -> R {
        let outer = std::mem::replace(&mut self.in_body, false);
        let result = self.function_inner(sig, body);
        self.in_body = outer;
        result
    }

    fn function_inner(&mut self, sig: &Signature, body: Option<&Block>) -> R {
        super::expr::collect_locals(sig, body, &mut self.locals);
        if sig.constness.is_some() {
            self.w("const ");
        }
        if sig.asyncness.is_some() {
            self.w("async ");
        }
        if sig.unsafety.is_some() {
            self.w("unsafe ");
        }
        if let Some(abi) = &sig.abi {
            self.abi(abi);
            self.w(" ");
        }
        self.w("fn ");
        self.ident(&sig.ident)?;
        self.generics(&sig.generics)?;
        self.w("(");
        for (i, input) in sig.inputs.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match input {
                FnArg::Receiver(r) => self.receiver(r)?,
                FnArg::Typed(t) => {
                    self.attrs_inline(&t.attrs)?;
                    self.pat(&t.pat)?;
                    self.w(": ");
                    self.ty(&t.ty, true)?;
                }
            }
        }
        if let Some(v) = &sig.variadic {
            if v.pat.is_some() || !v.attrs.is_empty() {
                return no("a named variadic parameter");
            }
            if !sig.inputs.is_empty() {
                self.w(", ");
            }
            self.w("...");
        }
        self.w(")");
        let returns = match &sig.output {
            ReturnType::Default => false,
            ReturnType::Type(_, ty) => {
                self.w(" -> ");
                self.ty(ty, true)?;
                true
            }
        };
        self.where_clause(&sig.generics)?;
        let Some(body) = body else { return Ok(()) };
        self.in_body = true;
        if body.stmts.is_empty() && !self.comments_inside(body.span()) {
            // No statements: the unit value is the body.
            self.w(" = ()");
            return Ok(());
        }
        // One expression that fits on the line: `fn f() -> T = expr`. One
        // that would fit on a line of its own goes there, rather than be
        // broken at its commas by the formatter.
        if returns
            && sig.generics.where_clause.is_none()
            && let [Stmt::Expr(e, None)] = &body.stmts[..]
            && !super::expr::block_like(e)
            && super::normalize::attrs_of(e).is_empty()
            && !self.comments_inside(body.span())
        {
            let mark = self.mark();
            self.w(" = ");
            let start = self.out.len();
            if self.inline(|p| p.expr(e))? {
                let alone = 2 * (self.indent + 1) + self.out[start..].chars().count();
                if self.line_width() <= rustim::fmt::MAX_WIDTH || alone > rustim::fmt::MAX_WIDTH {
                    return Ok(());
                }
            }
            self.reset(&mark);
        }
        self.block(body, returns)
    }

    pub(super) fn comments_inside(&self, span: Span) -> bool {
        let (start, end) = (span.start().line, span.end().line);
        self.comments[self.next_comment..].iter().take_while(|c| c.line <= end).any(|c| c.line >= start)
    }

    fn receiver(&mut self, r: &Receiver) -> R {
        if !r.attrs.is_empty() {
            return no("an attribute on `self`");
        }
        if r.colon_token.is_some() {
            if r.mutability.is_some() {
                self.w("mut ");
            }
            self.w("self: ");
            return self.ty(&r.ty, true);
        }
        match (&r.reference, r.mutability.is_some()) {
            (Some((_, Some(lifetime))), mutable) => {
                self.w("&");
                self.lifetime(lifetime);
                self.w(if mutable { " mut self" } else { " self" });
            }
            (Some((_, None)), false) => self.w("self"),
            (Some((_, None)), true) => self.w("mut self"),
            (None, false) => self.w("own self"),
            (None, true) => self.w("own mut self"),
        }
        Ok(())
    }

    // ---- Generics ---------------------------------------------------------

    pub fn generics(&mut self, g: &Generics) -> R {
        if g.params.is_empty() {
            return Ok(());
        }
        self.w("[");
        for (i, param) in g.params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match param {
                GenericParam::Lifetime(l) => {
                    if !l.attrs.is_empty() {
                        return no("an attribute on a generic parameter");
                    }
                    self.lifetime(&l.lifetime);
                    if !l.bounds.is_empty() {
                        self.w(": ");
                        for (j, b) in l.bounds.iter().enumerate() {
                            if j > 0 {
                                self.w(" + ");
                            }
                            self.lifetime(b);
                        }
                    }
                }
                GenericParam::Type(t) => {
                    if !t.attrs.is_empty() {
                        return no("an attribute on a generic parameter");
                    }
                    let name = t.ident.to_string();
                    if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
                        return no("a type parameter with a lowercase name");
                    }
                    self.ident(&t.ident)?;
                    if !t.bounds.is_empty() {
                        self.w(": ");
                        self.bounds(t.bounds.iter())?;
                    }
                    if let Some(default) = &t.default {
                        self.w(" = ");
                        self.ty(default, false)?;
                    }
                }
                GenericParam::Const(c) => {
                    if !c.attrs.is_empty() {
                        return no("an attribute on a generic parameter");
                    }
                    self.w("const ");
                    self.ident(&c.ident)?;
                    self.w(": ");
                    self.ty(&c.ty, false)?;
                    if let Some(default) = &c.default {
                        self.w(" = ");
                        self.expr(default)?;
                    }
                }
            }
        }
        self.w("]");
        Ok(())
    }

    pub fn where_clause(&mut self, g: &Generics) -> R {
        let Some(clause) = &g.where_clause else { return Ok(()) };
        if clause.predicates.is_empty() {
            return Ok(());
        }
        self.w(" where ");
        for (i, pred) in clause.predicates.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match pred {
                WherePredicate::Lifetime(l) => {
                    self.lifetime(&l.lifetime);
                    self.w(": ");
                    for (j, b) in l.bounds.iter().enumerate() {
                        if j > 0 {
                            self.w(" + ");
                        }
                        self.lifetime(b);
                    }
                }
                WherePredicate::Type(t) => {
                    self.bound_lifetimes(&t.lifetimes)?;
                    self.ty(&t.bounded_ty, false)?;
                    self.w(": ");
                    self.bounds(t.bounds.iter())?;
                }
                _ => return no("this kind of `where` predicate"),
            }
        }
        Ok(())
    }

    fn bound_lifetimes(&mut self, l: &Option<BoundLifetimes>) -> R {
        let Some(l) = l else { return Ok(()) };
        self.w("for[");
        for (i, param) in l.lifetimes.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            let GenericParam::Lifetime(def) = param else { return no("a non-lifetime `for<..>` binder") };
            if !def.bounds.is_empty() {
                return no("a bound in a `for<..>` binder");
            }
            self.lifetime(&def.lifetime);
        }
        self.w("] ");
        Ok(())
    }

    pub fn bounds<'b>(&mut self, bounds: impl Iterator<Item = &'b TypeParamBound>) -> R {
        for (i, b) in bounds.enumerate() {
            if i > 0 {
                self.w(" + ");
            }
            match b {
                TypeParamBound::Lifetime(l) => self.lifetime(l),
                TypeParamBound::Trait(t) => {
                    if t.paren_token.is_some() {
                        self.w("(");
                    }
                    if matches!(t.modifier, TraitBoundModifier::Maybe(_)) {
                        self.w("?");
                    }
                    self.bound_lifetimes(&t.lifetimes)?;
                    self.type_path(None, &t.path)?;
                    if t.paren_token.is_some() {
                        self.w(")");
                    }
                }
                TypeParamBound::PreciseCapture(c) => {
                    self.w("use[");
                    for (j, param) in c.params.iter().enumerate() {
                        if j > 0 {
                            self.w(", ");
                        }
                        match param {
                            CapturedParam::Lifetime(l) => self.lifetime(l),
                            CapturedParam::Ident(i) => self.ident(i)?,
                            _ => return no("this kind of captured parameter"),
                        }
                    }
                    self.w("]");
                }
                _ => return no("this kind of bound"),
            }
        }
        Ok(())
    }

    // ---- Types ------------------------------------------------------------

    /// A type. `loose` says the type stands where `T ! E` can be written
    /// without parentheses.
    pub fn ty(&mut self, t: &Type, loose: bool) -> R {
        match t {
            Type::Path(p) => {
                if p.qself.is_none()
                    && let Some((name, args)) = sugar_args(&p.path)
                {
                    if name == "Option"
                        && let [inner] = args[..]
                        && simple(inner)
                    {
                        self.ty(inner, false)?;
                        self.w("?");
                        return Ok(());
                    }
                    if name == "Result"
                        && loose
                        && let [ok, err] = args[..]
                        && plain(ok)
                        && plain(err)
                    {
                        self.ty(ok, false)?;
                        self.w(" ! ");
                        return self.ty(err, false);
                    }
                }
                self.type_path(p.qself.as_ref(), &p.path)
            }
            Type::Reference(r) => {
                self.w("&");
                // `&'_ T` keeps its apostrophe: `&_ T` would be no Rustim.
                if let Some(l) = &r.lifetime {
                    if l.ident == "_" {
                        self.w("'");
                    }
                    self.lifetime(l);
                    self.w(" ");
                }
                if r.mutability.is_some() {
                    self.w("mut ");
                }
                self.pointee(&r.elem)
            }
            Type::Ptr(p) => {
                self.w(if p.mutability.is_some() { "*mut " } else { "*const " });
                self.pointee(&p.elem)
            }
            Type::Slice(s) => {
                self.w("[");
                self.ty(&s.elem, true)?;
                self.w("]");
                Ok(())
            }
            Type::Array(a) => {
                self.w("[");
                self.ty(&a.elem, true)?;
                self.w("; ");
                self.expr(&a.len)?;
                self.w("]");
                Ok(())
            }
            Type::Tuple(t) => {
                self.w("(");
                for (i, elem) in t.elems.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.ty(elem, true)?;
                }
                if t.elems.len() == 1 {
                    self.w(",");
                }
                self.w(")");
                Ok(())
            }
            Type::Paren(p) => {
                self.w("(");
                self.ty(&p.elem, true)?;
                self.w(")");
                Ok(())
            }
            Type::Group(g) => self.ty(&g.elem, loose),
            Type::Never(_) => {
                self.w("!");
                Ok(())
            }
            Type::Infer(_) => {
                self.w("_");
                Ok(())
            }
            Type::TraitObject(o) => {
                self.w("dyn ");
                self.bounds(o.bounds.iter())
            }
            Type::ImplTrait(i) => {
                self.w("impl ");
                self.bounds(i.bounds.iter())
            }
            Type::BareFn(f) => {
                self.bound_lifetimes(&f.lifetimes)?;
                if f.unsafety.is_some() {
                    self.w("unsafe ");
                }
                if let Some(abi) = &f.abi {
                    self.abi(abi);
                    self.w(" ");
                }
                self.w("fn(");
                for (i, arg) in f.inputs.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    if !arg.attrs.is_empty() {
                        return no("an attribute in a function pointer type");
                    }
                    if let Some((name, _)) = &arg.name {
                        self.ident(name)?;
                        self.w(": ");
                    }
                    self.ty(&arg.ty, true)?;
                }
                if f.variadic.is_some() {
                    self.w(if f.inputs.is_empty() { "..." } else { ", ..." });
                }
                self.w(")");
                if let ReturnType::Type(_, ret) = &f.output {
                    self.w(" -> ");
                    self.ty(ret, false)?;
                }
                Ok(())
            }
            Type::Macro(m) => {
                for (i, seg) in m.mac.path.segments.iter().enumerate() {
                    if i > 0 {
                        self.w(".");
                    }
                    if !seg.arguments.is_none() {
                        return no("a macro path with generic arguments");
                    }
                    self.ident(&seg.ident)?;
                }
                self.w("!");
                self.mac_tokens(&m.mac)
            }
            _ => no("this kind of type"),
        }
    }

    /// The type behind `&` or `*`. `&T?` is an optional reference, so an
    /// optional pointee takes parentheses: `&(T?)`.
    fn pointee(&mut self, t: &Type) -> R {
        let optional = matches!(t, Type::Path(p) if p.qself.is_none()
            && sugar_args(&p.path).is_some_and(|(name, args)| name == "Option" && args.len() == 1 && simple(args[0])));
        if optional {
            self.w("(");
        }
        self.ty(t, false)?;
        if optional {
            self.w(")");
        }
        Ok(())
    }

    /// A path where only types and modules can stand: every dot is a path.
    pub fn type_path(&mut self, qself: Option<&QSelf>, path: &Path) -> R {
        let mut skip = 0;
        if let Some(q) = qself {
            if q.position == 0 {
                return no("a `<T>::name` path");
            }
            self.w("(");
            self.ty(&q.ty, false)?;
            self.w(" as ");
            let trait_path = Path {
                leading_colon: path.leading_colon,
                segments: path.segments.iter().take(q.position).cloned().collect(),
            };
            self.type_path(None, &trait_path)?;
            self.w(")");
            skip = q.position;
        } else if path.leading_colon.is_some() {
            self.w("::");
        }
        for (i, seg) in path.segments.iter().enumerate().skip(skip) {
            if i > 0 {
                self.w(".");
            }
            if i == 0 {
                self.ident(&seg.ident)?;
            } else {
                self.member_name(&seg.ident);
            }
            match &seg.arguments {
                PathArguments::None => {}
                PathArguments::AngleBracketed(args) => self.generic_args(args)?,
                PathArguments::Parenthesized(args) => {
                    self.w("(");
                    for (j, input) in args.inputs.iter().enumerate() {
                        if j > 0 {
                            self.w(", ");
                        }
                        self.ty(input, true)?;
                    }
                    self.w(")");
                    if let ReturnType::Type(_, ret) = &args.output {
                        self.w(" -> ");
                        self.ty(ret, false)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn generic_args(&mut self, args: &AngleBracketedGenericArguments) -> R {
        self.w("[");
        for (i, arg) in args.args.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match arg {
                GenericArgument::Lifetime(l) => self.lifetime_arg(l),
                GenericArgument::Type(t) => self.ty(t, true)?,
                // `Buf<{ N + 1 }>`: the braces belong to the argument.
                GenericArgument::Const(Expr::Block(b)) => {
                    let [Stmt::Expr(inner, None)] = &b.block.stmts[..] else {
                        return no("a block with statements as a generic argument");
                    };
                    self.w("{ ");
                    self.expr(inner)?;
                    self.w(" }");
                }
                GenericArgument::Const(e) => self.expr(e)?,
                GenericArgument::AssocType(a) => {
                    self.ident(&a.ident)?;
                    if let Some(g) = &a.generics {
                        self.generic_args(g)?;
                    }
                    self.w(" = ");
                    self.ty(&a.ty, true)?;
                }
                GenericArgument::Constraint(c) => {
                    self.ident(&c.ident)?;
                    if let Some(g) = &c.generics {
                        self.generic_args(g)?;
                    }
                    self.w(": ");
                    self.bounds(c.bounds.iter())?;
                }
                _ => return no("this kind of generic argument"),
            }
        }
        self.w("]");
        Ok(())
    }

    // ---- Patterns ---------------------------------------------------------

    /// The path of a pattern, which has no generic arguments in Rustim:
    /// `None::<u8>` is no pattern there.
    fn pat_path(&mut self, qself: Option<&QSelf>, path: &syn::Path) -> R {
        if path.segments.iter().any(|s| !s.arguments.is_none()) {
            return no("a pattern with generic arguments");
        }
        self.type_path(qself, path)
    }

    pub fn pat(&mut self, p: &Pat) -> R {
        match p {
            Pat::Ident(i) => {
                if !i.attrs.is_empty() {
                    return no("an attribute on a pattern");
                }
                if i.by_ref.is_some() {
                    self.w("ref ");
                }
                if i.mutability.is_some() {
                    self.w("mut ");
                }
                self.ident(&i.ident)?;
                if let Some((_, sub)) = &i.subpat {
                    self.w(" @ ");
                    self.pat(sub)?;
                }
                Ok(())
            }
            Pat::Wild(_) => {
                self.w("_");
                Ok(())
            }
            Pat::Rest(_) => {
                self.w("..");
                Ok(())
            }
            Pat::Path(path) => self.pat_path(path.qself.as_ref(), &path.path),
            Pat::TupleStruct(t) => {
                self.pat_path(t.qself.as_ref(), &t.path)?;
                self.w("(");
                self.pat_list(t.elems.iter())?;
                self.w(")");
                Ok(())
            }
            Pat::Struct(s) => {
                self.pat_path(s.qself.as_ref(), &s.path)?;
                self.w(" { ");
                for (i, f) in s.fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    if !f.attrs.is_empty() {
                        return no("an attribute on a field pattern");
                    }
                    if f.colon_token.is_none() {
                        self.pat(&f.pat)?;
                    } else {
                        match &f.member {
                            Member::Named(name) => self.ident(name)?,
                            Member::Unnamed(index) => self.w(&index.index.to_string()),
                        }
                        self.w(": ");
                        self.pat(&f.pat)?;
                    }
                }
                if s.rest.is_some() {
                    self.w(if s.fields.is_empty() { ".." } else { ", .." });
                }
                self.w(" }");
                Ok(())
            }
            Pat::Tuple(t) => {
                self.w("(");
                self.pat_list(t.elems.iter())?;
                if t.elems.len() == 1 && !matches!(t.elems[0], Pat::Rest(_)) {
                    self.w(",");
                }
                self.w(")");
                Ok(())
            }
            Pat::Slice(s) => {
                self.w("[");
                self.pat_list(s.elems.iter())?;
                self.w("]");
                Ok(())
            }
            Pat::Or(o) => {
                for (i, case) in o.cases.iter().enumerate() {
                    if i > 0 {
                        self.w(" | ");
                    }
                    self.pat(case)?;
                }
                Ok(())
            }
            Pat::Lit(l) => self.expr(&Expr::Lit(l.clone())),
            Pat::Range(r) => self.expr(&Expr::Range(r.clone())),
            Pat::Reference(r) => {
                self.w(if r.mutability.is_some() { "&mut " } else { "&" });
                self.pat(&r.pat)
            }
            Pat::Paren(inner) => {
                self.w("(");
                self.pat(&inner.pat)?;
                self.w(")");
                Ok(())
            }
            Pat::Type(t) => {
                self.pat(&t.pat)?;
                self.w(": ");
                self.ty(&t.ty, true)
            }
            _ => no("this kind of pattern"),
        }
    }

    fn pat_list<'b>(&mut self, pats: impl Iterator<Item = &'b Pat>) -> R {
        for (i, p) in pats.enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(p)?;
        }
        Ok(())
    }
}

/// `Option<T>` or `Result<T, E>` written with the bare name: the name and
/// the type arguments.
fn sugar_args(path: &Path) -> Option<(String, Vec<&Type>)> {
    if path.leading_colon.is_some() || path.segments.len() != 1 {
        return None;
    }
    let seg = &path.segments[0];
    let PathArguments::AngleBracketed(args) = &seg.arguments else { return None };
    let mut types = Vec::new();
    for arg in &args.args {
        let GenericArgument::Type(t) = arg else { return None };
        types.push(t);
    }
    Some((seg.ident.to_string(), types))
}

/// A type that `?` can follow without changing what it applies to.
fn simple(t: &Type) -> bool {
    match t {
        Type::Path(_) | Type::Tuple(_) | Type::Array(_) | Type::Slice(_) | Type::Paren(_) => true,
        Type::Reference(r) => simple(&r.elem),
        _ => false,
    }
}

/// A type that can stand on either side of `!`.
fn plain(t: &Type) -> bool {
    match t {
        Type::ImplTrait(_) | Type::TraitObject(_) | Type::BareFn(_) | Type::Never(_) | Type::Macro(_) => false,
        Type::Reference(r) => plain(&r.elem),
        Type::Ptr(p) => plain(&p.elem),
        _ => true,
    }
}


/// A line of a `rust` block, without the spaces at its end, which a `rust`
/// block does not keep. Those of a doc comment are part of its text, which
/// a macro sees: it is written as the attribute it stands for,
/// `#[doc = " text "]`.
pub(super) fn rust_line(line: &str) -> String {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let trimmed = line.trim_end();
    let indent = trimmed.len() - trimmed.trim_start().len();
    let code = &line[indent..];
    let doc = match code.strip_prefix("//!") {
        Some(text) => Some(("#!", text)),
        None => code.strip_prefix("///").filter(|text| !text.starts_with('/')).map(|text| ("#", text)),
    };
    match doc {
        Some((mark, text)) if trimmed.len() < line.len() => format!("{}{mark}[doc = {text:?}]", &line[..indent]),
        _ => trimmed.to_string(),
    }
}
