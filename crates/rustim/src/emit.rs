//! Emitter: writes a Rustim syntax tree out as Rust source and records, for
//! every node, which bytes of the output came from which span of the input.

use crate::ast::*;
use crate::lexer::{Comment, StrKind};
use crate::parser::parse_expr_fragment;
use crate::resolve::{Kind, Scopes, format_arg_index};
use crate::sourcemap::{Segment, SourceMap};
use crate::span::{Diag, Span};

/// Whether the value of an expression is used. In `Unit` position the emitter
/// adds the `;` that Rustim source leaves out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Value,
    Unit,
}

struct Emitter {
    out: String,
    indent: usize,
    segments: Vec<Segment>,
    scopes: Scopes,
    /// Greater than zero while emitting an `if`/`while`/`match`/`for` head,
    /// where Rust needs struct literals wrapped in parentheses.
    cond_depth: usize,
    errors: Vec<Diag>,
    comments: Vec<Pending>,
    /// Offsets at which each source line starts, to find a position's column.
    line_starts: Vec<usize>,
    /// Set after a `//` comment is written: nothing else may follow on that line.
    after_comment: bool,
}

/// A source comment waiting to be written to the output.
struct Pending {
    comment: Comment,
    state: State,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// Belongs to a `test` block, which is emitted after its siblings.
    Held,
    Done,
}

pub fn emit(file: &File) -> Result<(String, SourceMap), Diag> {
    emit_with_comments(file, "", Vec::new())
}

/// Emit Rust for `file`, carrying the comments of `src` over to the output.
pub fn emit_with_comments(file: &File, src: &str, comments: Vec<Comment>) -> Result<(String, SourceMap), Diag> {
    let mut line_starts = vec![0];
    line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let mut em = Emitter {
        out: String::new(),
        indent: 0,
        segments: Vec::new(),
        scopes: Scopes::for_file(file),
        cond_depth: 0,
        errors: Vec::new(),
        comments: comments.into_iter().map(|comment| Pending { comment, state: State::Waiting }).collect(),
        line_starts,
        after_comment: false,
    };
    for m in &file.inner {
        em.fresh_line();
        em.meta(m);
    }
    em.items(&file.items);
    em.comments_before(usize::MAX);
    if let Some(d) = em.errors.into_iter().next() {
        return Err(d);
    }
    let mut out = em.out;
    out.push('\n');
    Ok((out, SourceMap { segments: em.segments }))
}

fn block_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::While { .. } | ExprKind::Loop { .. } | ExprKind::For { .. } => true,
        ExprKind::Block { prefix, .. } => prefix.is_empty() || *prefix == "unsafe ",
        ExprKind::LabeledBlock { .. } => true,
        _ => false,
    }
}

fn unparen(ty: &Type) -> &Type {
    match &ty.kind {
        TypeKind::Paren(inner) => unparen(inner),
        _ => ty,
    }
}

/// For each line of a piece of Rust source, whether the line starts inside a
/// string literal that began on an earlier line.
fn lines_inside_strings(text: &str) -> Vec<bool> {
    let b = text.as_bytes();
    let mut marks = vec![false];
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'\n' => marks.push(false),
            b'/' if b.get(i + 1) == Some(&b'/') => {
                while i + 1 < b.len() && b[i + 1] != b'\n' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0;
                while i < b.len() {
                    if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                        depth += 1;
                        i += 1;
                    } else if b[i] == b'*' && b.get(i + 1) == Some(&b'/') {
                        depth -= 1;
                        i += 1;
                        if depth == 0 {
                            break;
                        }
                    } else if b[i] == b'\n' {
                        marks.push(false);
                    }
                    i += 1;
                }
            }
            b'\'' => {
                // A char literal ('a', '\n'); anything else is a lifetime.
                if b.get(i + 1) == Some(&b'\\') {
                    i += 2;
                    while i < b.len() && b[i] != b'\'' && b[i] != b'\n' {
                        i += 1;
                    }
                } else if let Some(c) = text[i + 1..].chars().next()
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
                let hashes = if raw { hashes } else { 0 };
                i += 1;
                while i < b.len() {
                    match b[i] {
                        b'\\' if !raw => i += 1,
                        b'"' if b[i + 1..].iter().take(hashes).filter(|&&c| c == b'#').count() == hashes => break,
                        b'\n' => marks.push(true),
                        _ => {}
                    }
                    i += 1;
                }
                i += hashes;
            }
            _ => {}
        }
        i += 1;
    }
    marks
}

fn is_plain_capture(s: &str) -> bool {
    if s == "self" {
        return false;
    }
    s.chars().all(|c| c.is_ascii_digit()) || s.chars().all(|c| c == '_' || c.is_alphanumeric())
}

/// Split the inside of `{expr:spec}` at the first top-level `:`.
fn split_spec(content: &str) -> (&str, Option<&str>) {
    let b = content.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b':' if depth == 0 => {
                if b.get(i + 1) == Some(&b':') {
                    i += 2;
                    continue;
                }
                return (&content[..i], Some(&content[i + 1..]));
            }
            _ => {}
        }
        i += 1;
    }
    (content, None)
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        if c.is_alphanumeric() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('_') && !s.is_empty() {
            s.push('_');
        }
    }
    let s = s.trim_end_matches('_').to_string();
    if s.is_empty() || s.chars().next().unwrap().is_ascii_digit() { format!("test_{s}") } else { s }
}

impl Emitter {
    // ---- writing -------------------------------------------------------

    fn w(&mut self, s: &str) {
        if self.after_comment && !s.is_empty() {
            self.nl();
        }
        self.out.push_str(s);
    }

    // ---- comments ------------------------------------------------------

    fn line_of(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= pos)
    }

    /// Whether the source has a blank line between the node ending at
    /// `prev_end` and the node at `start`, counting that node's own comments.
    /// Without source text the answer is `default`.
    fn gap_before(&self, prev_end: usize, start: usize, default: bool) -> bool {
        if self.line_starts.len() <= 1 {
            return default;
        }
        let lead = self
            .comments
            .iter()
            .find(|p| {
                let at = p.comment.span.start;
                p.state == State::Waiting && p.comment.own_line && at > prev_end && at < start
            })
            .map(|p| p.comment.span.start)
            .unwrap_or(start);
        self.line_of(lead) > self.line_of(prev_end) + 1
    }

    fn col(&self, pos: usize) -> usize {
        let line = self.line_starts.partition_point(|&s| s <= pos).saturating_sub(1);
        pos - self.line_starts[line]
    }

    fn write_comment(&mut self, i: usize) {
        let text = self.comments[i].comment.text.clone();
        self.comments[i].state = State::Done;
        self.fresh_line();
        self.raw_text(&text);
        self.after_comment = true;
    }

    /// Write, each on its own line, the comments that come before `pos`.
    fn comments_before(&mut self, pos: usize) {
        for i in 0..self.comments.len() {
            if self.comments[i].comment.span.start >= pos {
                break;
            }
            if self.comments[i].state == State::Waiting {
                self.write_comment(i);
            }
        }
    }

    /// Write a comment that sits on the same line, right after the node ending at `end`.
    fn trailing_comment(&mut self, end: usize) {
        let found = self.comments.iter().position(|p| p.state == State::Waiting && p.comment.span.start >= end);
        if let Some(i) = found {
            let c = &self.comments[i].comment;
            if !c.own_line && c.prev_code_end == end && !c.text.contains('\n') {
                let text = c.text.clone();
                self.comments[i].state = State::Done;
                self.w(" ");
                self.w(&text);
                self.after_comment = true;
            }
        }
    }

    /// Write the comments that close a block: those after its last statement
    /// that are indented at least as far as the block itself.
    fn comments_at_block_end(&mut self, last_end: usize, block_col: usize) {
        for i in 0..self.comments.len() {
            if self.comments[i].state != State::Waiting {
                continue;
            }
            let c = &self.comments[i].comment;
            if c.span.start >= last_end && c.prev_code_end > last_end {
                break;
            }
            if c.own_line && c.col < block_col {
                break;
            }
            self.write_comment(i);
        }
    }

    fn set_state(&mut self, lo: usize, hi: usize, from: State, to: State) {
        for p in &mut self.comments {
            let at = p.comment.span.start;
            if at >= lo && at < hi && p.state == from {
                p.state = to;
            }
        }
    }

    fn nl(&mut self) {
        self.after_comment = false;
        // Do not leave indentation behind on a line that stays empty.
        let trimmed = self.out.trim_end_matches(' ').len();
        if self.out[..trimmed].ends_with('\n') {
            self.out.truncate(trimmed);
        }
        self.out.push('\n');
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn at_line_start(&self) -> bool {
        let t = self.out.trim_end_matches(' ');
        t.is_empty() || t.ends_with('\n')
    }

    fn fresh_line(&mut self) {
        if !self.at_line_start() {
            self.nl();
        }
    }

    fn blank_line(&mut self) {
        if !self.out.is_empty() {
            while self.out.ends_with(' ') {
                self.out.pop();
            }
            if !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.nl();
        }
    }

    fn seg(&mut self, start: usize, span: Span) {
        self.segments.push(Segment { start, end: self.out.len(), span });
    }

    /// Write raw Rust, indenting each line to the current level. A line that
    /// begins inside a string literal is copied as is, since indenting it
    /// would change the string.
    fn raw_text(&mut self, text: &str) {
        let in_string = lines_inside_strings(text);
        for (i, line) in text.lines().enumerate() {
            if i > 0 && in_string.get(i).copied().unwrap_or(false) {
                self.after_comment = false;
                self.out.push('\n');
            } else if i > 0 {
                self.nl();
            }
            self.w(line);
        }
    }

    fn no_cond<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::take(&mut self.cond_depth);
        let r = f(self);
        self.cond_depth = saved;
        r
    }

    fn cond(&mut self, e: &Expr) {
        self.cond_depth += 1;
        self.expr(e, Ctx::Value);
        self.cond_depth -= 1;
    }

    fn list(&mut self, items: &[Expr]) {
        for (i, a) in items.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.expr(a, Ctx::Value);
        }
    }

    // ---- items ---------------------------------------------------------

    fn meta(&mut self, m: &Meta) {
        match m {
            Meta::Doc { inner, text } => {
                self.w(if *inner { "//!" } else { "///" });
                self.w(text);
            }
            Meta::Attr { inner, text } => {
                self.w(if *inner { "#![" } else { "#[" });
                self.w(text);
                self.w("]");
            }
        }
    }

    fn metas(&mut self, meta: &[Meta]) {
        for m in meta {
            self.fresh_line();
            self.meta(m);
        }
    }

    /// Emit a list of sibling items, then a test module for any `test` blocks.
    fn items(&mut self, items: &[Item]) {
        let mut tests: Vec<(&String, &Block, Span, (usize, usize))> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            if let ItemKind::Test { name, body } = &item.kind {
                // Tests are emitted after their siblings, so their comments wait too.
                let lo = if i > 0 { items[i - 1].span.end } else { 0 };
                let hi = items.get(i + 1).map(|n| n.span.start).unwrap_or(usize::MAX);
                self.set_state(lo, item.span.end, State::Waiting, State::Held);
                // Comments after the last statement belong to the test only
                // while they are indented deeper than the `test` line.
                let test_col = self.col(item.span.start);
                for p in &mut self.comments {
                    let c = &p.comment;
                    if c.span.start >= item.span.end && c.span.start < hi {
                        if !(c.own_line && c.col > test_col) {
                            break;
                        }
                        p.state = State::Held;
                    }
                }
                tests.push((name, body, item.span, (lo, hi)));
                continue;
            }
            // Keep the source's grouping: `use` lines stay together.
            if self.out.trim_end().ends_with('{') {
                self.nl();
            } else if i == 0 || self.gap_before(items[i - 1].span.end, item.span.start, true) {
                self.blank_line();
            } else {
                self.fresh_line();
            }
            self.comments_before(item.span.start);
            self.item(item);
            self.trailing_comment(item.span.end);
        }
        if tests.is_empty() {
            return;
        }
        self.blank_line();
        self.w("#[cfg(test)]");
        self.nl();
        self.w("mod rim_tests {");
        self.indent += 1;
        self.nl();
        self.w("#[allow(unused_imports)]");
        self.nl();
        self.w("use super::*;");
        let mut used: Vec<String> = Vec::new();
        for (name, body, span, (lo, hi)) in tests {
            let mut fn_name = slug(name);
            while used.contains(&fn_name) {
                fn_name.push('_');
            }
            used.push(fn_name.clone());
            self.blank_line();
            self.set_state(lo, hi, State::Held, State::Waiting);
            self.comments_before(span.start);
            self.fresh_line();
            let start = self.out.len();
            self.w("#[test]");
            self.nl();
            self.w("fn ");
            self.w(&fn_name);
            self.w("() ");
            self.scopes.push();
            self.block(body, Ctx::Unit);
            self.scopes.pop();
            self.seg(start, span);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn item(&mut self, item: &Item) {
        // The node starts at its attributes, as its span in the source does.
        self.fresh_line();
        let start = self.out.len();
        self.metas(&item.meta);
        self.fresh_line();
        let vis = if item.vis.is_empty() { String::new() } else { format!("{} ", item.vis) };
        match &item.kind {
            ItemKind::Use(tree) => {
                self.w(&vis);
                self.w("use ");
                let text = use_text(tree);
                self.w(&text);
                self.w(";");
            }
            ItemKind::Mod { name, items } => {
                self.w(&vis);
                self.w("mod ");
                self.w(name);
                match items {
                    None => self.w(";"),
                    Some(items) => {
                        self.w(" {");
                        self.indent += 1;
                        self.items(items);
                        self.indent -= 1;
                        self.nl();
                        self.w("}");
                    }
                }
            }
            ItemKind::ExternCrate { name, alias } => {
                self.w(&vis);
                self.w("extern crate ");
                self.w(name);
                if let Some(a) = alias {
                    self.w(" as ");
                    self.w(a);
                }
                self.w(";");
            }
            ItemKind::Extern { header, items } => {
                self.w(header);
                self.w("{");
                self.indent += 1;
                self.items(items);
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ItemKind::Fn(f) => self.fn_decl(&vis, f),
            ItemKind::Struct(s) => self.struct_decl(&vis, s),
            ItemKind::Enum(e) => self.enum_decl(&vis, e),
            ItemKind::Trait(t) => {
                self.w(&vis);
                self.w(&t.qualifiers);
                self.w("trait ");
                self.w(&t.name);
                self.generic_params(&t.generics.params);
                if !t.supertraits.is_empty() {
                    self.w(": ");
                    self.bounds(&t.supertraits);
                }
                self.where_clause(&t.generics.where_preds);
                self.item_body(&t.items);
            }
            ItemKind::Impl(imp) => {
                self.w(&imp.qualifiers);
                self.w("impl");
                self.generic_params(&imp.generics.params);
                self.w(" ");
                if let Some(t) = &imp.trait_ {
                    self.ty(t);
                    self.w(" for ");
                }
                if let Some(t) = &imp.self_ty {
                    self.ty(t);
                }
                self.where_clause(&imp.generics.where_preds);
                self.item_body(&imp.items);
            }
            ItemKind::TypeAlias { name, generics, bounds, ty } => {
                self.w(&vis);
                self.w("type ");
                self.w(name);
                self.generic_params(&generics.params);
                if !bounds.is_empty() {
                    self.w(": ");
                    self.bounds(bounds);
                }
                if let Some(t) = ty {
                    self.w(" = ");
                    self.ty(t);
                }
                self.where_clause(&generics.where_preds);
                self.w(";");
            }
            ItemKind::Const { name, ty, value } => {
                self.w(&vis);
                self.w("const ");
                self.w(name);
                self.w(": ");
                self.ty(ty);
                if let Some(v) = value {
                    self.w(" = ");
                    self.expr(v, Ctx::Value);
                }
                self.w(";");
            }
            ItemKind::Static { mutable, name, ty, value } => {
                self.w(&vis);
                self.w(if *mutable { "static mut " } else { "static " });
                self.w(name);
                self.w(": ");
                self.ty(ty);
                if let Some(v) = value {
                    self.w(" = ");
                    self.expr(v, Ctx::Value);
                }
                self.w(";");
            }
            ItemKind::Test { .. } => {}
            ItemKind::RawRust(text) => self.raw_text(text),
            ItemKind::Macro(e) => {
                self.expr(e, Ctx::Value);
                if matches!(&e.kind, ExprKind::MacroCall { body: MacroBody::Args { .. }, .. }) {
                    self.w(";");
                }
            }
        }
        self.seg(start, item.span);
    }

    fn item_body(&mut self, items: &[Item]) {
        if items.is_empty() {
            self.w(" {}");
            return;
        }
        self.w(" {");
        self.indent += 1;
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                self.blank_line();
            } else {
                self.nl();
            }
            self.comments_before(item.span.start);
            self.item(item);
            self.trailing_comment(item.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn fn_decl(&mut self, vis: &str, f: &FnDecl) {
        self.w(vis);
        self.w(&f.qualifiers);
        self.w("fn ");
        self.w(&f.name);
        self.generic_params(&f.generics.params);
        self.w("(");
        self.scopes.push();
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.param(p);
        }
        self.w(")");
        if let Some(ret) = &f.ret {
            self.w(" -> ");
            self.ty(ret);
        }
        self.where_clause(&f.generics.where_preds);
        match &f.body {
            Some(body) => {
                self.w(" ");
                let ctx = if f.ret.is_some() { Ctx::Value } else { Ctx::Unit };
                self.no_cond(|s| s.block(body, ctx));
            }
            None => self.w(";"),
        }
        self.scopes.pop();
    }

    fn param(&mut self, p: &Param) {
        match p {
            Param::Receiver { own, mutable, ty: Some(ty) } => {
                let _ = own;
                if *mutable {
                    self.w("mut ");
                }
                self.w("self: ");
                self.ty(ty);
            }
            Param::Receiver { own, mutable, ty: None } => self.w(match (own, mutable) {
                (false, false) => "&self",
                (false, true) => "&mut self",
                (true, false) => "self",
                (true, true) => "mut self",
            }),
            Param::Variadic => self.w("..."),
            Param::Typed { meta, pat, ty } => {
                for m in meta {
                    self.meta(m);
                    self.w(" ");
                }
                self.pat(pat);
                self.w(": ");
                self.ty(ty);
                self.scopes.declare_pattern(pat);
            }
        }
    }

    fn fields_named(&mut self, fields: &[Field], inline: bool) {
        if inline {
            self.w(" { ");
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    self.w(", ");
                }
                for m in &f.meta {
                    self.meta(m);
                    self.w(" ");
                }
                self.field(f);
            }
            self.w(" }");
            return;
        }
        self.w(" {");
        self.indent += 1;
        for f in fields {
            self.comments_before(f.span.start);
            self.metas(&f.meta);
            self.nl();
            self.field(f);
            self.w(",");
            self.trailing_comment(f.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn field(&mut self, f: &Field) {
        if !f.vis.is_empty() {
            self.w(&f.vis);
            self.w(" ");
        }
        if let Some(name) = &f.name {
            self.w(name);
            self.w(": ");
        }
        self.ty(&f.ty);
    }

    fn fields_tuple(&mut self, fields: &[Field]) {
        self.w("(");
        for (i, f) in fields.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            for m in &f.meta {
                self.meta(m);
                self.w(" ");
            }
            self.field(f);
        }
        self.w(")");
    }

    fn struct_decl(&mut self, vis: &str, s: &StructDecl) {
        self.w(vis);
        self.w(if s.union { "union " } else { "struct " });
        self.w(&s.name);
        self.generic_params(&s.generics.params);
        match &s.fields {
            Fields::Unit => {
                self.where_clause(&s.generics.where_preds);
                self.w(";");
            }
            Fields::Tuple(fields) => {
                self.fields_tuple(fields);
                self.where_clause(&s.generics.where_preds);
                self.w(";");
            }
            Fields::Named(fields) => {
                self.where_clause(&s.generics.where_preds);
                self.fields_named(fields, false);
            }
        }
        self.members(&s.name, &s.generics, &s.members);
    }

    fn enum_decl(&mut self, vis: &str, e: &EnumDecl) {
        self.w(vis);
        self.w("enum ");
        self.w(&e.name);
        self.generic_params(&e.generics.params);
        self.where_clause(&e.generics.where_preds);
        self.w(" {");
        self.indent += 1;
        for v in &e.variants {
            self.comments_before(v.span.start);
            self.metas(&v.meta);
            self.nl();
            self.w(&v.name);
            match &v.fields {
                Fields::Unit => {}
                Fields::Tuple(fields) => self.fields_tuple(fields),
                Fields::Named(fields) => self.fields_named(fields, true),
            }
            if let Some(d) = &v.discriminant {
                self.w(" = ");
                self.expr(d, Ctx::Value);
            }
            self.w(",");
            self.trailing_comment(v.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
        self.members(&e.name, &e.generics, &e.members);
    }

    /// Methods and nested trait impls of a type become separate `impl` blocks.
    fn members(&mut self, name: &str, generics: &Generics, members: &[Member]) {
        let inherent: Vec<&Item> = members
            .iter()
            .filter_map(|m| match m {
                Member::Item(i) => Some(i),
                Member::TraitImpl(_) => None,
            })
            .collect();
        if !inherent.is_empty() {
            self.blank_line();
            self.w("impl");
            self.generic_params(&generics.params);
            self.w(" ");
            self.w(name);
            self.params_as_args(&generics.params);
            self.where_clause(&generics.where_preds);
            self.w(" {");
            self.indent += 1;
            for (i, item) in inherent.iter().enumerate() {
                if i > 0 {
                    self.blank_line();
                } else {
                    self.nl();
                }
                self.comments_before(item.span.start);
                self.item(item);
                self.trailing_comment(item.span.end);
            }
            self.indent -= 1;
            self.nl();
            self.w("}");
        }
        for m in members {
            let Member::TraitImpl(imp) = m else { continue };
            self.blank_line();
            let start = self.out.len();
            // Lifetimes must come first in a Rust generics list.
            let mut params: Vec<GenericParam> = generics.params.clone();
            params.extend(imp.generics.params.iter().cloned());
            params.sort_by_key(|p| !matches!(p, GenericParam::Lifetime { .. }));
            let mut preds = generics.where_preds.clone();
            preds.extend(imp.generics.where_preds.iter().cloned());
            self.w(&imp.qualifiers);
            self.w("impl");
            self.generic_params(&params);
            self.w(" ");
            if let Some(t) = &imp.trait_ {
                self.ty(t);
            }
            self.w(" for ");
            self.w(name);
            self.params_as_args(&generics.params);
            self.where_clause(&preds);
            self.item_body(&imp.items);
            self.seg(start, imp.span);
        }
    }

    // ---- generics and types --------------------------------------------

    fn generic_params(&mut self, params: &[GenericParam]) {
        if params.is_empty() {
            return;
        }
        self.w("<");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match p {
                GenericParam::Lifetime { name, bounds } => {
                    self.w("'");
                    self.w(name);
                    if !bounds.is_empty() {
                        self.w(": ");
                        let text = bounds.iter().map(|b| format!("'{b}")).collect::<Vec<_>>().join(" + ");
                        self.w(&text);
                    }
                }
                GenericParam::Type { name, bounds, default } => {
                    self.w(name);
                    if !bounds.is_empty() {
                        self.w(": ");
                        self.bounds(bounds);
                    }
                    if let Some(d) = default {
                        self.w(" = ");
                        self.ty(d);
                    }
                }
                GenericParam::Const { name, ty, default } => {
                    self.w("const ");
                    self.w(name);
                    self.w(": ");
                    self.ty(ty);
                    if let Some(d) = default {
                        self.w(" = ");
                        self.const_arg(d);
                    }
                }
            }
        }
        self.w(">");
    }

    /// The parameters of a declaration, repeated as arguments: `<'a, T, N>`.
    fn params_as_args(&mut self, params: &[GenericParam]) {
        if params.is_empty() {
            return;
        }
        let names: Vec<String> = params
            .iter()
            .map(|p| match p {
                GenericParam::Lifetime { name, .. } => format!("'{name}"),
                GenericParam::Type { name, .. } | GenericParam::Const { name, .. } => name.clone(),
            })
            .collect();
        self.w("<");
        self.w(&names.join(", "));
        self.w(">");
    }

    fn hrtb(&mut self, names: &[String]) {
        if !names.is_empty() {
            self.w("for<");
            let text = names.iter().map(|n| format!("'{n}")).collect::<Vec<_>>().join(", ");
            self.w(&text);
            self.w("> ");
        }
    }

    fn bounds(&mut self, bounds: &[Bound]) {
        for (i, b) in bounds.iter().enumerate() {
            if i > 0 {
                self.w(" + ");
            }
            match b {
                Bound::Use(names) => {
                    let list: Vec<String> =
                        names.iter().map(|(n, lifetime)| if *lifetime { format!("'{n}") } else { n.clone() }).collect();
                    self.w("use<");
                    self.w(&list.join(", "));
                    self.w(">");
                }
                Bound::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                Bound::Trait { maybe, hrtb, path } => {
                    if *maybe {
                        self.w("?");
                    }
                    self.hrtb(hrtb);
                    self.ty(path);
                }
            }
        }
    }

    fn where_clause(&mut self, preds: &[WherePred]) {
        if preds.is_empty() {
            return;
        }
        self.w(" where ");
        for (i, p) in preds.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.hrtb(&p.hrtb);
            match &p.subject {
                WhereSubject::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                WhereSubject::Type(t) => self.ty(t),
            }
            self.w(": ");
            self.bounds(&p.bounds);
        }
    }

    fn const_arg(&mut self, e: &Expr) {
        if matches!(e.kind, ExprKind::Lit(_) | ExprKind::Str { .. } | ExprKind::Unary { .. }) {
            self.expr(e, Ctx::Value);
        } else {
            self.w("{ ");
            self.expr(e, Ctx::Value);
            self.w(" }");
        }
    }

    fn generic_args(&mut self, args: &[GenericArg]) {
        self.w("<");
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match a {
                GenericArg::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                GenericArg::Type(t) => self.ty(t),
                GenericArg::Const(e) => self.const_arg(e),
                GenericArg::Binding(n, t) => {
                    self.w(n);
                    self.w(" = ");
                    self.ty(t);
                }
                GenericArg::Constraint(n, bounds) => {
                    self.w(n);
                    self.w(": ");
                    self.bounds(bounds);
                }
            }
        }
        self.w(">");
    }

    fn type_list(&mut self, types: &[Type]) {
        for (i, t) in types.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.ty(t);
        }
    }

    fn path_seg(&mut self, seg: &PathSeg) {
        self.w(&seg.name);
        if !seg.args.is_empty() {
            self.generic_args(&seg.args);
        }
        if let Some((params, ret)) = &seg.fn_sugar {
            self.w("(");
            self.type_list(params);
            self.w(")");
            if let Some(r) = ret {
                self.w(" -> ");
                self.ty(r);
            }
        }
    }

    fn path(&mut self, p: &Path) {
        for (i, seg) in p.segments.iter().enumerate() {
            if i > 0 {
                self.w("::");
            }
            self.path_seg(seg);
        }
    }

    fn ty(&mut self, t: &Type) {
        let start = self.out.len();
        match &t.kind {
            TypeKind::Path(p) => self.path(p),
            TypeKind::Ref { lifetime, mutable, inner } => {
                self.w("&");
                if let Some(l) = lifetime {
                    self.w("'");
                    self.w(l);
                    self.w(" ");
                }
                if *mutable {
                    self.w("mut ");
                }
                // `&dyn A + B` needs parentheses in Rust.
                let multi = matches!(&inner.kind, TypeKind::Dyn(b) | TypeKind::ImplTrait(b) if b.len() > 1);
                if multi {
                    self.w("(");
                }
                self.ty(inner);
                if multi {
                    self.w(")");
                }
            }
            TypeKind::Ptr { mutable, inner } => {
                self.w(if *mutable { "*mut " } else { "*const " });
                self.ty(inner);
            }
            TypeKind::Slice(inner) => {
                self.w("[");
                self.ty(inner);
                self.w("]");
            }
            TypeKind::Array(inner, len) => {
                self.w("[");
                self.ty(inner);
                self.w("; ");
                self.expr(len, Ctx::Value);
                self.w("]");
            }
            TypeKind::Tuple(items) => {
                self.w("(");
                self.type_list(items);
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            // `&(T?)` needs its parentheses in Rustim but `&Option<T>` does not.
            TypeKind::Paren(inner) if matches!(inner.kind, TypeKind::Option(_) | TypeKind::Result(..)) => {
                self.ty(inner);
            }
            TypeKind::Paren(inner) => {
                self.w("(");
                self.ty(inner);
                self.w(")");
            }
            TypeKind::FnPtr { qualifiers, params, ret } => {
                self.w(qualifiers);
                self.w("fn(");
                self.type_list(params);
                self.w(")");
                if let Some(r) = ret {
                    self.w(" -> ");
                    self.ty(r);
                }
            }
            TypeKind::Dyn(bounds) => {
                self.w("dyn ");
                self.bounds(bounds);
            }
            TypeKind::ImplTrait(bounds) => {
                self.w("impl ");
                self.bounds(bounds);
            }
            // Parentheses written to group a type for `?` or `!` have done
            // their work: `(fn() -> u8)?` is `Option<fn() -> u8>`.
            TypeKind::Option(inner) => {
                self.w("Option<");
                self.ty(unparen(inner));
                self.w(">");
            }
            TypeKind::Result(ok, err) => {
                self.w("Result<");
                self.ty(unparen(ok));
                self.w(", ");
                self.ty(unparen(err));
                self.w(">");
            }
            TypeKind::Never => self.w("!"),
            TypeKind::Infer => self.w("_"),
            TypeKind::Qualified { ty, trait_, rest } => {
                self.w("<");
                self.ty(ty);
                self.w(" as ");
                self.path(trait_);
                self.w(">");
                for seg in rest {
                    self.w("::");
                    self.path_seg(seg);
                }
            }
        }
        self.seg(start, t.span);
    }

    // ---- patterns ------------------------------------------------------

    fn pat_list(&mut self, pats: &[Pat]) {
        for (i, p) in pats.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(p);
        }
    }

    fn pat(&mut self, p: &Pat) {
        let start = self.out.len();
        match &p.kind {
            PatKind::Wild => self.w("_"),
            PatKind::Rest => self.w(".."),
            PatKind::Binding { by_ref, mutable, name, sub } => {
                if *by_ref {
                    self.w("ref ");
                }
                if *mutable {
                    self.w("mut ");
                }
                self.w(name);
                if let Some(s) = sub {
                    self.w(" @ ");
                    self.pat(s);
                }
            }
            PatKind::Lit(text) => self.w(text),
            PatKind::Range { lo, hi, inclusive } => {
                if let Some(lo) = lo {
                    self.pat(lo);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(hi) = hi {
                    self.pat(hi);
                }
            }
            PatKind::Path(segments) => self.w(&segments.join("::")),
            PatKind::TupleStruct { path, pats } => {
                self.w(&path.join("::"));
                self.w("(");
                self.pat_list(pats);
                self.w(")");
            }
            PatKind::Struct { path, fields, rest } => {
                self.w(&path.join("::"));
                self.w(" { ");
                for (i, (name, sub)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.w(name);
                    if let Some(s) = sub {
                        self.w(": ");
                        self.pat(s);
                    }
                }
                if *rest {
                    if !fields.is_empty() {
                        self.w(", ");
                    }
                    self.w("..");
                }
                self.w(" }");
            }
            PatKind::Tuple(pats) => {
                self.w("(");
                self.pat_list(pats);
                if pats.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            PatKind::Slice(pats) => {
                self.w("[");
                self.pat_list(pats);
                self.w("]");
            }
            PatKind::Ref { mutable, pat } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.pat(pat);
            }
            PatKind::Or(alts) => {
                for (i, a) in alts.iter().enumerate() {
                    if i > 0 {
                        self.w(" | ");
                    }
                    self.pat(a);
                }
            }
            PatKind::Paren(inner) => {
                self.w("(");
                self.pat(inner);
                self.w(")");
            }
        }
        self.seg(start, p.span);
    }

    // ---- statements and blocks -----------------------------------------

    fn block(&mut self, b: &Block, ctx: Ctx) {
        if b.stmts.is_empty() {
            self.w("{}");
            return;
        }
        self.w("{");
        self.indent += 1;
        self.scopes.push();
        let saved = std::mem::take(&mut self.cond_depth);
        let n = b.stmts.len();
        for (i, s) in b.stmts.iter().enumerate() {
            // Keep the blank lines that separate groups of statements.
            if i > 0 && self.gap_before(b.stmts[i - 1].span.end, s.span.start, false) {
                self.blank_line();
            }
            self.comments_before(s.span.start);
            self.fresh_line();
            self.stmt(s, i == n - 1 && ctx == Ctx::Value);
            self.trailing_comment(s.span.end);
        }
        let block_col = self.col(b.stmts[0].span.start);
        self.comments_at_block_end(b.stmts[n - 1].span.end, block_col);
        self.cond_depth = saved;
        self.scopes.pop();
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn stmt(&mut self, s: &Stmt, tail_value: bool) {
        for m in &s.attrs {
            self.meta(m);
            self.nl();
        }
        let start = self.out.len();
        match &s.kind {
            StmtKind::Let { pat, ty, init, else_ } => {
                self.w("let ");
                self.pat(pat);
                if let Some(t) = ty {
                    self.w(": ");
                    self.ty(t);
                }
                if let Some(e) = init {
                    self.w(" = ");
                    self.expr(e, Ctx::Value);
                }
                if let Some(b) = else_ {
                    self.w(" else ");
                    self.block(b, Ctx::Unit);
                }
                self.w(";");
                // Declared after the initializer, so `let x = x.len()` sees the old `x`.
                self.scopes.declare_pattern(pat);
            }
            StmtKind::Expr(e) => {
                if tail_value {
                    self.expr(e, Ctx::Value);
                } else {
                    self.expr(e, Ctx::Unit);
                    if !block_like(e) {
                        self.w(";");
                    }
                }
            }
            StmtKind::Item(item) => self.item(item),
        }
        self.seg(start, s.span);
    }

    // ---- expressions ---------------------------------------------------

    fn expr(&mut self, e: &Expr, ctx: Ctx) {
        let start = self.out.len();
        self.expr_inner(e, ctx);
        self.seg(start, e.span);
    }

    /// Emit an expression that is about to be followed by `.`, `?`, `(` or `[`.
    fn operand(&mut self, e: &Expr) {
        let wrap = block_like(e) || matches!(e.kind, ExprKind::Closure { .. } | ExprKind::Block { .. });
        if wrap {
            self.w("(");
        }
        self.expr(e, Ctx::Value);
        if wrap {
            self.w(")");
        }
    }

    /// A macro's name is always a path, whatever is in scope.
    fn macro_path(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Field { base, name } | ExprKind::PathSeg { base, name } => {
                self.macro_path(base);
                self.w("::");
                self.w(name);
            }
            ExprKind::Ident(n) => self.w(n),
            _ => self.expr(e, Ctx::Value),
        }
    }

    fn label(&mut self, label: &Option<String>) {
        if let Some(l) = label {
            self.w("'");
            self.w(l);
            self.w(": ");
        }
    }

    fn expr_inner(&mut self, e: &Expr, ctx: Ctx) {
        match &e.kind {
            ExprKind::Lit(text) => self.w(text),
            ExprKind::Str { kind, raw } => match kind {
                StrKind::Format => {
                    self.w("format!(");
                    self.format_args(raw, &[], e.span);
                    self.w(")");
                }
                _ => self.w(raw),
            },
            ExprKind::Ident(name) => self.w(name),
            ExprKind::Field { base, name } => {
                // `(T as Trait).name` is Rust's `<T as Trait>::name`.
                if let ExprKind::Paren(inner) = &base.kind
                    && let ExprKind::Cast { expr: subject, ty } = &inner.kind
                        && self.scopes.kind(subject) == Kind::Type {
                            self.w("<");
                            self.expr(subject, Ctx::Value);
                            self.w(" as ");
                            self.ty(ty);
                            self.w(">::");
                            self.w(name);
                            return;
                        }
                let kind = self.scopes.kind(base);
                self.operand(base);
                self.w(if kind == Kind::Value { "." } else { "::" });
                self.w(name);
            }
            ExprKind::PathSeg { base, name } => {
                self.expr(base, Ctx::Value);
                self.w("::");
                self.w(name);
            }
            ExprKind::Generic { base, args } => {
                self.expr(base, Ctx::Value);
                self.w("::");
                self.generic_args(args);
            }
            ExprKind::Index { base, index } => {
                self.operand(base);
                self.w("[");
                self.no_cond(|s| s.expr(index, Ctx::Value));
                self.w("]");
            }
            ExprKind::Call { callee, args, semi } => {
                if let ExprKind::Ident(name) = &callee.kind
                    && self.scopes.is_builtin_macro(name) {
                        self.no_cond(|s| s.builtin(name, args, *semi));
                        return;
                    }
                if *semi {
                    self.errors.push(Diag::new("`;` between arguments is only valid in `vec(value; count)`", e.span));
                }
                self.operand(callee);
                self.w("(");
                self.no_cond(|s| s.list(args));
                self.w(")");
            }
            ExprKind::MacroCall { path, body } => {
                self.macro_path(path);
                self.w("!");
                match body {
                    MacroBody::Raw(text) => {
                        self.w(" ");
                        self.raw_text(text);
                    }
                    MacroBody::Args { open, args, seps } => {
                        let close = if *open == '(' { ")" } else { "]" };
                        self.out.push(*open);
                        self.no_cond(|s| {
                            for (i, a) in args.iter().enumerate() {
                                s.expr(a, Ctx::Value);
                                if let Some(sep) = seps.get(i) {
                                    s.out.push(*sep);
                                    if i + 1 < args.len() {
                                        s.w(" ");
                                    }
                                }
                            }
                        });
                        self.w(close);
                    }
                }
            }
            ExprKind::Matches { expr, pat, guard } => {
                self.w("matches!(");
                self.no_cond(|s| {
                    s.expr(expr, Ctx::Value);
                    s.w(", ");
                    s.scopes.push();
                    s.pat(pat);
                    s.scopes.declare_pattern(pat);
                    if let Some(g) = guard {
                        s.w(" if ");
                        s.expr(g, Ctx::Value);
                    }
                    s.scopes.pop();
                });
                self.w(")");
            }
            ExprKind::StructLit { path, fields, base, rest } => {
                let wrap = self.cond_depth > 0;
                if wrap {
                    self.w("(");
                }
                self.expr(path, Ctx::Value);
                if fields.is_empty() && base.is_none() && !rest {
                    self.w(" {}");
                } else {
                    self.w(" { ");
                    self.no_cond(|s| {
                        for (i, (name, value)) in fields.iter().enumerate() {
                            if i > 0 {
                                s.w(", ");
                            }
                            s.w(name);
                            if let Some(v) = value {
                                s.w(": ");
                                s.expr(v, Ctx::Value);
                            }
                        }
                        if base.is_some() || *rest {
                            if !fields.is_empty() {
                                s.w(", ");
                            }
                            s.w("..");
                            if let Some(b) = base {
                                s.expr(b, Ctx::Value);
                            }
                        }
                    });
                    self.w(" }");
                }
                if wrap {
                    self.w(")");
                }
            }
            ExprKind::Unary { op, expr } => {
                self.w(op);
                self.expr(expr, Ctx::Value);
            }
            ExprKind::Not(inner) => {
                let simple = matches!(
                    inner.kind,
                    ExprKind::Lit(_)
                        | ExprKind::Ident(_)
                        | ExprKind::Field { .. }
                        | ExprKind::PathSeg { .. }
                        | ExprKind::Generic { .. }
                        | ExprKind::Call { .. }
                        | ExprKind::Index { .. }
                        | ExprKind::Paren(_)
                        | ExprKind::MacroCall { .. }
                        | ExprKind::Matches { .. }
                        | ExprKind::Try(_)
                        | ExprKind::Await(_)
                );
                self.w("!");
                if !simple {
                    self.w("(");
                }
                self.no_cond(|s| s.expr(inner, Ctx::Value));
                if !simple {
                    self.w(")");
                }
            }
            ExprKind::Ref { mutable, expr } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.expr(expr, Ctx::Value);
            }
            ExprKind::Binary { op, lhs, rhs } => {
                // `x as T < y` would start a generic argument list in Rust, and a
                // leading block would end the statement early.
                let wrap = block_like(lhs) || (matches!(lhs.kind, ExprKind::Cast { .. }) && op.starts_with('<'));
                if wrap {
                    self.w("(");
                }
                self.expr(lhs, Ctx::Value);
                if wrap {
                    self.w(")");
                }
                self.w(" ");
                self.w(op);
                self.w(" ");
                self.expr(rhs, Ctx::Value);
            }
            ExprKind::Assign { op, lhs, rhs } => {
                self.expr(lhs, Ctx::Value);
                self.w(" ");
                self.w(op);
                self.w(" ");
                self.no_cond(|s| s.expr(rhs, Ctx::Value));
            }
            ExprKind::Range { lo, hi, inclusive } => {
                if let Some(lo) = lo {
                    self.expr(lo, Ctx::Value);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(hi) = hi {
                    self.expr(hi, Ctx::Value);
                }
            }
            ExprKind::Cast { expr, ty } => {
                self.expr(expr, Ctx::Value);
                self.w(" as ");
                self.ty(ty);
            }
            ExprKind::Try(inner) => {
                self.operand(inner);
                self.w("?");
            }
            ExprKind::Await(inner) => {
                self.operand(inner);
                self.w(".await");
            }
            ExprKind::Tuple(items) => {
                self.w("(");
                self.no_cond(|s| s.list(items));
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            ExprKind::Array(items) => {
                self.w("[");
                self.no_cond(|s| s.list(items));
                self.w("]");
            }
            ExprKind::ArrayRepeat(value, len) => {
                self.w("[");
                self.no_cond(|s| {
                    s.expr(value, Ctx::Value);
                    s.w("; ");
                    s.expr(len, Ctx::Value);
                });
                self.w("]");
            }
            ExprKind::Paren(inner) => {
                self.w("(");
                self.no_cond(|s| s.expr(inner, Ctx::Value));
                self.w(")");
            }
            ExprKind::Let { pat, expr } => {
                self.w("let ");
                self.pat(pat);
                self.w(" = ");
                self.expr(expr, Ctx::Value);
                self.scopes.declare_pattern(pat);
            }
            ExprKind::If { cond, then, else_ } => {
                // The scope holds bindings made by `if let`.
                self.scopes.push();
                self.w("if ");
                self.cond(cond);
                self.w(" ");
                self.block(then, if else_.is_some() { ctx } else { Ctx::Unit });
                self.scopes.pop();
                if let Some(e) = else_ {
                    self.w(" else ");
                    self.expr(e, ctx);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.w("match ");
                self.cond(scrutinee);
                self.w(" {");
                self.indent += 1;
                let saved = std::mem::take(&mut self.cond_depth);
                for arm in arms {
                    self.comments_before(arm.pat.span.start);
                    self.metas(&arm.meta);
                    self.nl();
                    self.scopes.push();
                    self.pat(&arm.pat);
                    self.scopes.declare_pattern(&arm.pat);
                    if let Some(g) = &arm.guard {
                        self.w(" if ");
                        self.expr(g, Ctx::Value);
                    }
                    self.w(" => ");
                    match &arm.body.kind {
                        ExprKind::Block { prefix: "", block } => self.block(block, ctx),
                        _ if ctx == Ctx::Unit && !block_like(&arm.body) => {
                            self.w("{ ");
                            self.expr(&arm.body, Ctx::Unit);
                            self.w("; }");
                        }
                        _ => {
                            self.expr(&arm.body, ctx);
                            self.w(",");
                        }
                    }
                    self.trailing_comment(arm.body.span.end);
                    self.scopes.pop();
                }
                self.cond_depth = saved;
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ExprKind::While { label, cond, body } => {
                self.label(label);
                self.scopes.push();
                self.w("while ");
                self.cond(cond);
                self.w(" ");
                self.block(body, Ctx::Unit);
                self.scopes.pop();
            }
            ExprKind::Loop { label, body } => {
                self.label(label);
                self.w("loop ");
                self.block(body, Ctx::Unit);
            }
            ExprKind::For { label, pat, iter, body } => {
                self.label(label);
                self.w("for ");
                self.pat(pat);
                self.w(" in ");
                self.cond(iter);
                self.w(" ");
                self.scopes.push();
                self.scopes.declare_pattern(pat);
                self.block(body, Ctx::Unit);
                self.scopes.pop();
            }
            ExprKind::Block { prefix, block } => {
                self.w(prefix);
                let inner = if prefix.starts_with("async") { Ctx::Value } else { ctx };
                self.block(block, inner);
            }
            ExprKind::LabeledBlock { label, block } => {
                self.w("'");
                self.w(label);
                self.w(": ");
                self.block(block, ctx);
            }
            ExprKind::Closure { prefix, params, ret, body } => {
                self.w(prefix);
                self.w("|");
                self.scopes.push();
                for (i, (pat, ty)) in params.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.pat(pat);
                    if let Some(t) = ty {
                        self.w(": ");
                        self.ty(t);
                    }
                    self.scopes.declare_pattern(pat);
                }
                self.w("| ");
                // With a return type Rust requires the body to be a block.
                let needs_block = ret.is_some() && !matches!(body.kind, ExprKind::Block { prefix: "", .. });
                if let Some(t) = ret {
                    self.w("-> ");
                    self.ty(t);
                    self.w(" ");
                }
                if needs_block {
                    self.w("{ ");
                }
                self.no_cond(|s| s.expr(body, Ctx::Value));
                if needs_block {
                    self.w(" }");
                }
                self.scopes.pop();
            }
            ExprKind::Return(value) => {
                self.w("return");
                if let Some(v) = value {
                    self.w(" ");
                    self.no_cond(|s| s.expr(v, Ctx::Value));
                }
            }
            ExprKind::Break { label, value } => {
                self.w("break");
                if let Some(l) = label {
                    self.w(" '");
                    self.w(l);
                }
                if let Some(v) = value {
                    self.w(" ");
                    self.no_cond(|s| s.expr(v, Ctx::Value));
                }
            }
            ExprKind::Continue { label } => {
                self.w("continue");
                if let Some(l) = label {
                    self.w(" '");
                    self.w(l);
                }
            }
        }
    }

    // ---- builtin macros and format strings -----------------------------

    fn builtin(&mut self, name: &str, args: &[Expr], semi: bool) {
        self.w(name);
        self.w("!");
        if name == "vec" {
            self.w("[");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    self.w(if semi { "; " } else { ", " });
                }
                self.expr(a, Ctx::Value);
            }
            self.w("]");
            return;
        }
        self.w("(");
        match format_arg_index(name) {
            Some(i) if i < args.len() && matches!(&args[i].kind, ExprKind::Str { kind: StrKind::Plain, .. }) => {
                for a in &args[..i] {
                    self.expr(a, Ctx::Value);
                    self.w(", ");
                }
                let ExprKind::Str { raw, .. } = &args[i].kind else { unreachable!() };
                self.format_args(raw, &args[i + 1..], args[i].span);
            }
            _ => self.list(args),
        }
        self.w(")");
    }

    /// Emit a format string and its arguments. Any `{expr}` that is more than a
    /// plain name is lifted out into a positional argument, because Rust's own
    /// format strings only capture identifiers.
    fn format_args(&mut self, raw: &str, rest: &[Expr], span: Span) {
        enum Arg {
            Explicit(usize),
            Lifted(String),
        }
        let inner = &raw[1..raw.len() - 1];
        let chars: Vec<char> = inner.chars().collect();
        let mut lit = String::from("\"");
        let mut order: Vec<Arg> = Vec::new();
        let mut next_explicit = 0;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            match c {
                '\\' => {
                    lit.push(c);
                    if let Some(n) = chars.get(i + 1) {
                        lit.push(*n);
                    }
                    i += 2;
                }
                '{' if chars.get(i + 1) == Some(&'{') => {
                    lit.push_str("{{");
                    i += 2;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    lit.push_str("}}");
                    i += 2;
                }
                '{' => {
                    let mut depth = 0i32;
                    let mut close = None;
                    let mut j = i + 1;
                    while j < chars.len() {
                        match chars[j] {
                            '(' | '[' | '{' => depth += 1,
                            ')' | ']' => depth -= 1,
                            '}' => {
                                if depth == 0 {
                                    close = Some(j);
                                    break;
                                }
                                depth -= 1;
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    let Some(close) = close else {
                        lit.extend(&chars[i..]);
                        break;
                    };
                    let content: String = chars[i + 1..close].iter().collect();
                    let (expr_part, spec) = split_spec(&content);
                    let trimmed = expr_part.trim();
                    lit.push('{');
                    if trimmed.is_empty() {
                        order.push(Arg::Explicit(next_explicit));
                        next_explicit += 1;
                        lit.push_str(&content);
                    } else if is_plain_capture(trimmed) {
                        lit.push_str(&content);
                    } else {
                        order.push(Arg::Lifted(trimmed.to_string()));
                        if let Some(s) = spec {
                            lit.push(':');
                            lit.push_str(s);
                        }
                    }
                    lit.push('}');
                    i = close + 1;
                }
                _ => {
                    lit.push(c);
                    i += 1;
                }
            }
        }
        lit.push('"');
        self.w(&lit);
        for arg in order {
            match arg {
                Arg::Explicit(k) => {
                    if let Some(a) = rest.get(k) {
                        self.w(", ");
                        self.expr(a, Ctx::Value);
                    }
                }
                Arg::Lifted(src) => {
                    self.w(", ");
                    // Inside the literal a quote is written `\"`.
                    let src = src.replace("\\\"", "\"");
                    match parse_expr_fragment(&src) {
                        Ok(e) => {
                            // Spans inside the fragment are relative to it; point
                            // everything at the string literal instead.
                            let first = self.segments.len();
                            self.expr(&e, Ctx::Value);
                            for s in &mut self.segments[first..] {
                                s.span = span;
                            }
                        }
                        Err(d) => self.errors.push(Diag::new(
                            format!("in `{{{src}}}` of this format string: {}", d.message),
                            span,
                        )),
                    }
                }
            }
        }
        for a in rest.iter().skip(next_explicit) {
            self.w(", ");
            self.expr(a, Ctx::Value);
        }
    }
}

fn use_text(tree: &UseTree) -> String {
    match tree {
        UseTree::Path { segments, alias } => {
            let mut s = segments.join("::");
            if let Some(a) = alias {
                s.push_str(" as ");
                s.push_str(a);
            }
            s
        }
        UseTree::Glob { segments } => {
            if segments.is_empty() { "*".to_string() } else { format!("{}::*", segments.join("::")) }
        }
        UseTree::Group { segments, children } => {
            let inner = children.iter().map(use_text).collect::<Vec<_>>().join(", ");
            if segments.is_empty() { format!("{{{inner}}}") } else { format!("{}::{{{inner}}}", segments.join("::")) }
        }
    }
}
