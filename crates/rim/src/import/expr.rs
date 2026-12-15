//! Statements, expressions and macro calls, written as Rustim.

use std::collections::HashSet;

use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::*;

use super::normalize::{RESERVED, attrs_of};
use super::print::{Printer, R, no};

/// An expression that is written with an indented block.
pub fn block_like(e: &Expr) -> bool {
    matches!(
        e,
        Expr::If(_)
            | Expr::Match(_)
            | Expr::Block(_)
            | Expr::Unsafe(_)
            | Expr::Loop(_)
            | Expr::While(_)
            | Expr::ForLoop(_)
            | Expr::Async(_)
            | Expr::Const(_)
    )
}

struct Locals<'a>(&'a mut HashSet<String>);

impl<'ast> Visit<'ast> for Locals<'_> {
    fn visit_pat_ident(&mut self, i: &'ast PatIdent) {
        let name = i.ident.to_string();
        // A capitalized name in a pattern is a constant or a variant.
        if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
            self.0.insert(name);
        }
        visit::visit_pat_ident(self, i);
    }
}

/// Every name bound in a function: parameters, `let`s, patterns, closure
/// parameters. The translator treats a chain that starts with one of these
/// as member access.
pub fn collect_locals(sig: &Signature, body: Option<&Block>, out: &mut HashSet<String>) {
    let mut v = Locals(out);
    v.visit_signature(sig);
    if let Some(body) = body {
        v.visit_block(body);
    }
}

/// Whether a statement that ends in `;` has a value to throw away.
fn has_value(e: &Expr) -> bool {
    match e {
        Expr::Binary(b) => !matches!(
            b.op,
            BinOp::AddAssign(_)
                | BinOp::SubAssign(_)
                | BinOp::MulAssign(_)
                | BinOp::DivAssign(_)
                | BinOp::RemAssign(_)
                | BinOp::BitXorAssign(_)
                | BinOp::BitAndAssign(_)
                | BinOp::BitOrAssign(_)
                | BinOp::ShlAssign(_)
                | BinOp::ShrAssign(_)
        ),
        Expr::Tuple(t) => !t.elems.is_empty(),
        Expr::Call(_)
        | Expr::MethodCall(_)
        | Expr::Field(_)
        | Expr::Path(_)
        | Expr::Lit(_)
        | Expr::Unary(_)
        | Expr::Index(_)
        | Expr::Try(_)
        | Expr::Await(_)
        | Expr::Cast(_)
        | Expr::Reference(_)
        | Expr::Array(_)
        | Expr::Struct(_)
        | Expr::Paren(_)
        | Expr::Range(_)
        | Expr::Closure(_)
        | Expr::Repeat(_) => true,
        _ => false,
    }
}

impl Printer<'_> {
    pub(super) fn fresh_line(&mut self) {
        self.need_break = true;
        self.w("");
    }

    // ---- Blocks and statements ---------------------------------------------

    /// The statements of a block, one level deeper. `value` says whether
    /// Rustim reads the last expression here as the block's value.
    pub fn block(&mut self, b: &Block, value: bool) -> R {
        self.indented(|p| {
            if b.stmts.is_empty() {
                p.comments_before(b.brace_token.span.close().start().line);
                p.fresh_line();
                p.w("()");
                return Ok(());
            }
            // Under `#[cfg]`, a block before the last statement can turn
            // out to be the last, and then it is the value.
            let first_last = super::normalize::first_possible_last(&b.stmts);
            for (i, s) in b.stmts.iter().enumerate() {
                p.lead(s.span());
                let last = i + 1 == b.stmts.len();
                let in_value = value && (last || (i >= first_last && matches!(s, Stmt::Expr(e, None) if block_like(e))));
                p.stmt(s, in_value)?;
                p.trail(s.span());
            }
            let broke = p.need_break;
            p.comments_before(b.brace_token.span.close().start().line);
            p.need_break = broke;
            Ok(())
        })
    }

    fn stmt(&mut self, s: &Stmt, value: bool) -> R {
        match s {
            Stmt::Local(l) => {
                self.attrs(&l.attrs)?;
                self.w("let ");
                self.pat(&l.pat)?;
                let Some(init) = &l.init else { return Ok(()) };
                self.w(" = ");
                self.expr(&init.expr)?;
                if let Some((_, diverge)) = &init.diverge {
                    let Expr::Block(b) = &**diverge else { return no("a `let ... else` without a block") };
                    self.w(if self.need_break { "else" } else { " else" });
                    self.block(&b.block, false)?;
                }
                Ok(())
            }
            Stmt::Item(item) => {
                let saved = std::mem::take(&mut self.locals);
                // Items inside a body are not kept apart from it.
                let at = self.at.take();
                let result = self.item_inner(item);
                self.locals = saved;
                self.at = at;
                result
            }
            Stmt::Expr(e, semi) => {
                self.attrs(attrs_of(e))?;
                // In a value position the last expression is the value.
                // One that ended in `;` was not: throw it away by name.
                if value && semi.is_some() && has_value(e) {
                    // An attribute belongs to the statement, and `_ = ...`
                    // would give it to the `_`. The statement keeps it and
                    // the block ends in `()` instead.
                    // Neither would it do for a variable: `guard;` moves it
                    // and drops it, and `_ = guard` leaves it where it is.
                    if !attrs_of(e).is_empty() || super::normalize::is_place(e) {
                        self.bare(e, false, true)?;
                        self.fresh_line();
                        self.w("()");
                        return Ok(());
                    }
                    self.w("_ = ");
                    return self.bare(e, true, false);
                }
                // It is `()` here whatever it is made of: a block that
                // ends in `;`, or a macro that may stand for a value.
                if value && semi.is_some() && !super::normalize::same_with_semi(e) {
                    self.bare(e, false, true)?;
                    self.fresh_line();
                    self.w("()");
                    return Ok(());
                }
                self.bare(e, value && semi.is_none(), true)
            }
            Stmt::Macro(m) => {
                self.attrs(&m.attrs)?;
                if value && m.semi_token.is_some() && !super::normalize::unit_macro(&m.mac) {
                    self.stmt_macro(m)?;
                    self.fresh_line();
                    self.w("()");
                    return Ok(());
                }
                self.stmt_macro(m)
            }
        }
    }

    fn stmt_macro(&mut self, m: &StmtMacro) -> R {
        // A body in braces over several lines keeps its lines.
        let span = m.mac.delimiter.span();
        if matches!(m.mac.delimiter, MacroDelimiter::Brace(_))
            && span.open().start().line != span.close().start().line
            && !m.mac.tokens.is_empty()
        {
            return self.item_macro(&m.mac, None);
        }
        self.mac(&m.mac)
    }

    // ---- Expressions -------------------------------------------------------

    /// An expression inside a larger one.
    pub fn expr(&mut self, e: &Expr) -> R {
        // `[first, @cfg(unix) second]`.
        self.attrs_inline(attrs_of(e))?;
        self.bare(e, true, false)
    }

    /// An expression without its attributes. `value` is passed on to its
    /// blocks; `stmt` says it is a statement of its own.
    fn bare(&mut self, e: &Expr, value: bool, stmt: bool) -> R {
        match e {
            Expr::If(i) => self.expr_if(i, value, stmt),
            Expr::Match(m) => self.expr_match(m, value),
            Expr::Block(b) => {
                self.label(&b.label);
                self.w("do");
                self.block(&b.block, value)
            }
            Expr::Unsafe(u) => {
                // `unsafe expr` on one line when that is all there is.
                if !stmt
                    && let [Stmt::Expr(inner, None)] = &u.block.stmts[..]
                    && !block_like(inner)
                    && !self.comments_inside(u.block.span())
                    && self.inline(|p| {
                        p.w("unsafe ");
                        p.expr(inner)
                    })?
                {
                    return Ok(());
                }
                self.w("unsafe");
                self.block(&u.block, value)
            }
            Expr::Loop(l) => {
                self.label(&l.label);
                self.w("loop");
                self.block(&l.body, false)
            }
            Expr::While(w) => {
                self.label(&w.label);
                self.w("while ");
                self.head(&w.cond)?;
                self.block(&w.body, false)
            }
            Expr::ForLoop(f) => {
                self.label(&f.label);
                self.w("for ");
                self.pat(&f.pat)?;
                self.w(" in ");
                self.head(&f.expr)?;
                self.block(&f.body, false)
            }
            Expr::Async(a) => {
                self.w(if a.capture.is_some() { "async move" } else { "async" });
                self.block(&a.block, true)
            }
            Expr::Const(c) => {
                self.w("const");
                self.block(&c.block, true)
            }
            _ => self.plain(e),
        }
    }

    fn label(&mut self, label: &Option<Label>) {
        if let Some(l) = label {
            self.lifetime(&l.name);
            self.w(": ");
        }
    }

    /// The condition of `if` or `while`, the subject of `match`, the
    /// sequence of `for`.
    fn head(&mut self, e: &Expr) -> R {
        if block_like(e) { self.parenthesized(e) } else { self.expr(e) }
    }

    fn parenthesized(&mut self, e: &Expr) -> R {
        self.w("(");
        self.expr(e)?;
        self.w(")");
        Ok(())
    }

    /// An operand of an operator, or the thing a member is taken from.
    /// `not` binds looser in Rustim than `!` does in Rust.
    fn operand(&mut self, e: &Expr) -> R {
        let not = matches!(e, Expr::Unary(u) if matches!(u.op, UnOp::Not(_)));
        if not || block_like(e) { self.parenthesized(e) } else { self.expr(e) }
    }

    /// An operand of `and`, `or` or `not`, which `not` may follow directly.
    fn loose_operand(&mut self, e: &Expr) -> R {
        if block_like(e) { self.parenthesized(e) } else { self.expr(e) }
    }

    fn expr_if(&mut self, i: &ExprIf, value: bool, stmt: bool) -> R {
        // `if c then a else b`, when it is an operand and fits on a line, or
        // is the value of its block and was written on one line.
        let one_line = i.span().start().line == i.span().end().line;
        if (!stmt || (value && one_line))
            && let Some((_, otherwise)) = &i.else_branch
            && let Expr::Block(other) = &**otherwise
            && let ([Stmt::Expr(a, None)], [Stmt::Expr(b, None)]) = (&i.then_branch.stmts[..], &other.block.stmts[..])
            && !block_like(a)
            && !block_like(b)
            && !self.comments_inside(i.span())
            && self.inline(|p| {
                p.w("if ");
                p.head(&i.cond)?;
                p.w(" then ");
                p.expr(a)?;
                p.w(" else ");
                p.expr(b)
            })?
        {
            return Ok(());
        }
        self.w("if ");
        self.head(&i.cond)?;
        self.block(&i.then_branch, value && i.else_branch.is_some())?;
        if let Some((_, otherwise)) = &i.else_branch {
            self.w("else");
            match &**otherwise {
                Expr::If(inner) => {
                    self.w(" ");
                    self.expr_if(inner, value, true)?;
                }
                Expr::Block(b) => self.block(&b.block, value)?,
                _ => return no("an `else` that is not a block"),
            }
        }
        Ok(())
    }

    fn expr_match(&mut self, m: &ExprMatch, value: bool) -> R {
        self.w("match ");
        self.head(&m.expr)?;
        if m.arms.is_empty() {
            self.w(" {}");
            return Ok(());
        }
        self.indented(|p| {
            for arm in &m.arms {
                p.lead(arm.span());
                p.attrs(&arm.attrs)?;
                p.pat(&arm.pat)?;
                if let Some((_, guard)) = &arm.guard {
                    // A guard written with a block is put in parentheses,
                    // as the condition of `if` is: `->` follows it.
                    p.w(" if ");
                    p.head(guard)?;
                }
                p.w(" ->");
                p.arm_body(&arm.body, value)?;
                p.trail(arm.span());
            }
            Ok(())
        })
    }

    /// What follows `->` in an arm or `=>` in a closure: an expression on
    /// the same line, or an indented block.
    fn arm_body(&mut self, body: &Expr, value: bool) -> R {
        match body {
            Expr::Block(b) if b.label.is_none() && b.attrs.is_empty() => {
                let comments = self.comments_inside(b.span());
                if b.block.stmts.is_empty() && !comments {
                    self.w(" ()");
                    return Ok(());
                }
                if let [Stmt::Expr(e, None)] = &b.block.stmts[..]
                    && !block_like(e)
                    && !comments
                    && self.inline(|p| {
                        p.w(" ");
                        p.expr(e)
                    })?
                {
                    return Ok(());
                }
                self.block(&b.block, value)
            }
            body if block_like(body) => self.indented(|p| {
                p.fresh_line();
                p.bare(body, value, true)
            }),
            body => {
                if self.inline(|p| {
                    p.w(" ");
                    p.expr(body)
                })? {
                    return Ok(());
                }
                self.indented(|p| {
                    p.fresh_line();
                    p.expr(body)
                })
            }
        }
    }

    fn plain(&mut self, e: &Expr) -> R {
        match e {
            Expr::Lit(l) => {
                let text = self.source(l.lit.span());
                let at = l.lit.span().start();
                if self.format_strings.contains(&(at.line, at.column)) {
                    self.w(&raw_captures(text));
                    return Ok(());
                }
                self.w(text);
                // `1.` would leave a dot for the next thing to hang on.
                if matches!(l.lit, Lit::Float(_)) && text.ends_with('.') {
                    self.w("0");
                }
                Ok(())
            }
            Expr::Path(p) => self.path(p, false),
            Expr::Call(c) => {
                match &*c.func {
                    Expr::Path(p) => self.path(p, true)?,
                    f => self.operand(f)?,
                }
                self.args(&c.args)
            }
            Expr::MethodCall(m) => {
                self.base(&m.receiver)?;
                self.w(".");
                self.member_name(&m.method);
                if let Some(turbofish) = &m.turbofish {
                    if !self.types_only(turbofish) {
                        self.w("::");
                    }
                    self.generic_args(turbofish)?;
                }
                self.args(&m.args)
            }
            Expr::Field(f) => {
                self.base(&f.base)?;
                self.w(".");
                match &f.member {
                    Member::Named(name) => self.member_name(name),
                    Member::Unnamed(index) => self.w(&index.index.to_string()),
                }
                Ok(())
            }
            Expr::Index(i) => {
                // `Table[0]` would be read as a type with an argument.
                let named_like_a_type = matches!(&*i.expr, Expr::Path(p) if p.path.segments.last().is_some_and(|s| {
                    let name = s.ident.to_string();
                    (rustim::parser::is_type_name(&name) || self.types.contains(&name)) && !self.values.contains(&name)
                }));
                if named_like_a_type {
                    self.w("(");
                    self.expr(&i.expr)?;
                    self.w(")");
                } else {
                    self.operand(&i.expr)?;
                }
                self.w("[");
                self.expr(&i.index)?;
                self.w("]");
                Ok(())
            }
            Expr::Try(t) => {
                self.operand(&t.expr)?;
                self.w("?");
                Ok(())
            }
            Expr::Await(a) => {
                self.base(&a.base)?;
                self.w(".await");
                Ok(())
            }
            Expr::Binary(b) => {
                let assign = !has_value(e);
                let (op, loose) = match &b.op {
                    BinOp::And(_) => ("and".to_string(), true),
                    BinOp::Or(_) => ("or".to_string(), true),
                    op => (quote::ToTokens::to_token_stream(op).to_string(), false),
                };
                if loose { self.loose_operand(&b.left)? } else { self.operand(&b.left)? }
                self.w(&format!(" {op} "));
                if assign {
                    self.expr(&b.right)
                } else if loose {
                    self.loose_operand(&b.right)
                } else {
                    self.operand(&b.right)
                }
            }
            Expr::Unary(u) => {
                match u.op {
                    UnOp::Not(_) => {
                        self.w("not ");
                        return self.loose_operand(&u.expr);
                    }
                    UnOp::Neg(_) => self.w("-"),
                    UnOp::Deref(_) => self.w("*"),
                    _ => return no("this operator"),
                }
                self.operand(&u.expr)
            }
            Expr::Reference(r) => {
                self.w(if r.mutability.is_some() { "&mut " } else { "&" });
                self.operand(&r.expr)
            }
            Expr::RawAddr(r) => {
                self.w(match r.mutability {
                    PointerMutability::Const(_) => "&raw const ",
                    PointerMutability::Mut(_) => "&raw mut ",
                });
                self.operand(&r.expr)
            }
            Expr::Cast(c) => {
                self.operand(&c.expr)?;
                self.w(" as ");
                self.ty(&c.ty, false)
            }
            Expr::Assign(a) => {
                self.operand(&a.left)?;
                self.w(" = ");
                self.expr(&a.right)
            }
            Expr::Paren(p) => self.parenthesized(&p.expr),
            Expr::Group(g) => self.expr(&g.expr),
            Expr::Tuple(t) => {
                self.w("(");
                self.list(t.elems.iter())?;
                if t.elems.len() == 1 {
                    self.w(",");
                }
                self.w(")");
                Ok(())
            }
            Expr::Array(a) => {
                self.w("[");
                self.list(a.elems.iter())?;
                self.w("]");
                Ok(())
            }
            Expr::Repeat(r) => {
                self.w("[");
                self.expr(&r.expr)?;
                self.w("; ");
                self.expr(&r.len)?;
                self.w("]");
                Ok(())
            }
            Expr::Struct(s) => {
                // The name of the struct is read as an expression is.
                match &s.qself {
                    None => self.plain_path(&s.path, false)?,
                    Some(_) => self.type_path(s.qself.as_ref(), &s.path)?,
                }
                if s.fields.is_empty() && s.rest.is_none() {
                    self.w(" {}");
                    return Ok(());
                }
                self.w(" { ");
                for (i, f) in s.fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.attrs_inline(&f.attrs)?;
                    match &f.member {
                        Member::Named(name) => self.ident(name)?,
                        Member::Unnamed(index) => self.w(&index.index.to_string()),
                    }
                    if f.colon_token.is_some() {
                        self.w(": ");
                        self.expr(&f.expr)?;
                    }
                }
                if let Some(rest) = &s.rest {
                    self.w(if s.fields.is_empty() { ".." } else { ", .." });
                    self.operand(rest)?;
                }
                self.w(" }");
                Ok(())
            }
            Expr::Range(r) => {
                if let Some(start) = &r.start {
                    self.operand(start)?;
                }
                self.w(match r.limits {
                    RangeLimits::HalfOpen(_) => "..",
                    RangeLimits::Closed(_) => "..=",
                });
                if let Some(end) = &r.end {
                    self.operand(end)?;
                }
                Ok(())
            }
            Expr::Closure(c) => self.closure(c),
            Expr::Return(r) => {
                self.w("return");
                if let Some(value) = &r.expr {
                    self.w(" ");
                    self.expr(value)?;
                }
                Ok(())
            }
            Expr::Break(b) => {
                self.w("break");
                if let Some(label) = &b.label {
                    self.w(" ");
                    self.lifetime(label);
                }
                if let Some(value) = &b.expr {
                    self.w(" ");
                    self.expr(value)?;
                }
                Ok(())
            }
            Expr::Continue(c) => {
                self.w("continue");
                if let Some(label) = &c.label {
                    self.w(" ");
                    self.lifetime(label);
                }
                Ok(())
            }
            Expr::Macro(m) => self.mac(&m.mac),
            Expr::Let(l) => {
                self.w("let ");
                self.pat(&l.pat)?;
                self.w(" = ");
                self.operand(&l.expr)
            }
            Expr::Infer(_) => {
                self.w("_");
                Ok(())
            }
            e if block_like(e) => self.bare(e, true, false),
            _ => no("this kind of expression"),
        }
    }

    fn list<'b>(&mut self, items: impl Iterator<Item = &'b Expr>) -> R {
        for (i, item) in items.enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.expr(item)?;
        }
        Ok(())
    }

    fn args(&mut self, args: &Punctuated<Expr, Token![,]>) -> R {
        self.w("(");
        self.list(args.iter())?;
        self.w(")");
        Ok(())
    }

    fn closure(&mut self, c: &ExprClosure) -> R {
        if c.constness.is_some() || c.movability.is_some() || c.lifetimes.is_some() {
            return no("this kind of closure");
        }
        if c.asyncness.is_some() {
            self.w("async ");
        }
        if c.capture.is_some() {
            self.w("move ");
        }
        let returns = matches!(c.output, ReturnType::Type(..));
        match c.inputs.first() {
            Some(Pat::Ident(only))
                if c.inputs.len() == 1
                    && !returns
                    && only.by_ref.is_none()
                    && only.mutability.is_none()
                    && only.subpat.is_none() =>
            {
                self.ident(&only.ident)?;
            }
            _ => {
                self.w("(");
                for (i, input) in c.inputs.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.pat(input)?;
                }
                self.w(")");
            }
        }
        if let ReturnType::Type(_, ty) = &c.output {
            self.w(" -> ");
            self.ty(ty, false)?;
        }
        self.w(" =>");
        self.arm_body(&c.body, true)
    }

    // ---- Paths -------------------------------------------------------------

    /// A path in an expression. The translator turns dots into `::` until
    /// the chain reaches a value, so the dots are written only where it will
    /// read them the way Rust did; elsewhere `::` is spelled out.
    fn path(&mut self, p: &ExprPath, called: bool) -> R {
        let path = &p.path;
        if let Some(q) = &p.qself {
            if !reads_as_expr(&q.ty) {
                return no("a path that starts with a type in `<...>`");
            }
            // The translator reads what is in the parentheses as an
            // expression.
            let subject = |p: &mut Self| match &*q.ty {
                Type::Path(t) if t.qself.is_none() => p.plain_path(&t.path, false),
                other => p.ty(other, false),
            };
            let rest = if q.position == 0 {
                // `<[u8]>::len` is `([u8])::len`.
                self.w("(");
                subject(self)?;
                self.w(")::");
                &path.segments.iter().collect::<Vec<_>>()[..]
            } else {
                let trait_path = Path {
                    leading_colon: path.leading_colon,
                    segments: path.segments.iter().take(q.position).cloned().collect(),
                };
                // `(T as Trait).name` when `T` reads as a type. Otherwise the
                // parentheses could be a cast of a value, and `::` says which.
                let reads_as_type = matches!(&*q.ty, Type::Path(t) if t.qself.is_none()
                    && t.path.leading_colon.is_none()
                    && t.path.segments.len() == 1
                    && t.path.segments[0].arguments.is_none()
                    && (t.path.segments[0].ident == "Self" || self.type_like(&t.path.segments[0].ident.to_string()))
                    && !self.locals.contains(&t.path.segments[0].ident.to_string()));
                self.w("(");
                subject(self)?;
                self.w(" as ");
                self.type_path(None, &trait_path)?;
                let more = path.segments.len() > q.position + 1;
                self.w(if reads_as_type && !more { ")." } else { ")::" });
                &path.segments.iter().skip(q.position).collect::<Vec<_>>()[..]
            };
            // What follows is spelled out with `::`.
            for (i, seg) in rest.iter().enumerate() {
                if i > 0 {
                    self.w("::");
                }
                self.member_name(&seg.ident);
                self.path_args(&seg.arguments, false, called && i + 1 == rest.len())?;
            }
            return Ok(());
        }
        self.plain_path(path, called)
    }

    /// A path with no `<T as Trait>` in front, where an expression goes.
    fn plain_path(&mut self, path: &Path, called: bool) -> R {
        // `::name` starts at a crate, in Rustim as in Rust.
        let global = path.leading_colon.is_some();
        if global {
            self.w("::");
        }
        let names: Vec<String> = path.segments.iter().map(|s| s.ident.to_string()).collect();
        // A chain that starts with a local name is member access, so a path
        // that happens to start with one is written with `::` throughout.
        // So is one that starts at `self`, the module.
        let mut explicit = !global && names.len() > 1 && (names[0] == "self" || self.locals.contains(&names[0]));
        for (i, seg) in path.segments.iter().enumerate() {
            if i > 0 {
                self.w(if explicit { "::" } else { "." });
            }
            if i == 0 {
                self.ident(&seg.ident)?;
            } else {
                self.member_name(&seg.ident);
            }
            let last = i + 1 == names.len();
            self.path_args(&seg.arguments, self.type_like(&names[i]), called && last)?;
            // The chain reaches a value at a constant, and at the member
            // that follows a type name. Later dots would be member access.
            if self.value_like(&names[i]) || (i > 0 && self.type_like(&names[i - 1])) {
                explicit = true;
            }
        }
        Ok(())
    }

    /// Generic arguments that are all types, and spelled so that the
    /// translator sees them as types and not as an index.
    fn types_only(&self, args: &AngleBracketedGenericArguments) -> bool {
        args.args.iter().all(|a| match a {
            GenericArgument::Type(t) => self.reads_as_type(t),
            GenericArgument::Lifetime(_) | GenericArgument::AssocType(_) | GenericArgument::Constraint(_) => true,
            _ => false,
        })
    }

    fn reads_as_type(&self, t: &Type) -> bool {
        match t {
            Type::Path(p) if p.qself.is_none() => {
                let name = |i: usize| p.path.segments[i].ident.to_string();
                let last = p.path.segments.len() - 1;
                let first = name(0);
                first == "Self" || self.type_like(&first) || (last > 0 && self.type_like(&name(last)))
            }
            Type::Reference(r) => self.reads_as_type(&r.elem),
            Type::Ptr(p) => self.reads_as_type(&p.elem),
            Type::Slice(s) => self.reads_as_type(&s.elem),
            Type::Array(a) => self.reads_as_type(&a.elem),
            Type::Paren(p) => self.reads_as_type(&p.elem),
            Type::Tuple(t) => t.elems.iter().all(|t| self.reads_as_type(t)),
            _ => false,
        }
    }

    fn path_args(&mut self, args: &PathArguments, after_type: bool, called: bool) -> R {
        match args {
            PathArguments::None => Ok(()),
            PathArguments::AngleBracketed(a) => {
                // After a lowercase name, brackets are generic arguments
                // only when they hold types and a call follows.
                if !(after_type || (called && self.types_only(a))) {
                    self.w("::");
                }
                self.generic_args(a)
            }
            PathArguments::Parenthesized(_) => no("parenthesized arguments in an expression path"),
        }
    }

    /// Whether the translator reads this path, written with dots, as a
    /// value that a member can be taken from.
    fn reaches_value(&self, p: &ExprPath) -> bool {
        if p.qself.is_some() {
            return false;
        }
        let names: Vec<String> = p.path.segments.iter().map(|s| s.ident.to_string()).collect();
        let global = p.path.leading_colon.is_some();
        match &names[..] {
            [_] if global => false,
            [one] => one == "self" || self.locals.contains(one) || self.value_like(one),
            [first, ..] if !global && (first == "self" || self.locals.contains(first)) => false,
            _ => {
                let last = names.len() - 1;
                self.value_like(&names[last]) || self.type_like(&names[last - 1])
            }
        }
    }

    /// The expression a field or a method is taken from.
    fn base(&mut self, e: &Expr) -> R {
        match e {
            Expr::Path(p) if !self.reaches_value(p) => self.parenthesized(e),
            _ => self.operand(e),
        }
    }

    // ---- Macros ------------------------------------------------------------

    pub fn mac(&mut self, mac: &Macro) -> R {
        let mut names: Vec<String> = mac.path.segments.iter().map(|s| s.ident.to_string()).collect();
        let name = names.last().cloned().unwrap_or_default();
        if mac.path.leading_colon.is_some() {
            names[0].insert_str(0, "::");
        }
        let exprs = || mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated).ok();
        // Names bound inside the arguments (a closure's parameters) are
        // locals too; the walk over the function did not see into macros.
        if let Some(args) = exprs() {
            let mut locals = Locals(&mut self.locals);
            args.iter().for_each(|a| locals.visit_expr(a));
        }
        if names.len() == 1 && name == "matches" {
            let parsed = mac.parse_body_with(|input: parse::ParseStream| {
                let subject: Expr = input.parse()?;
                input.parse::<Token![,]>()?;
                let pat = Pat::parse_multi_with_leading_vert(input)?;
                let guard = if input.peek(Token![if]) {
                    input.parse::<Token![if]>()?;
                    Some(input.parse::<Expr>()?)
                } else {
                    None
                };
                input.parse::<Option<Token![,]>>()?;
                Ok((subject, pat, guard))
            });
            let Ok((subject, pat, guard)) = parsed else { return no("these arguments of `matches!`") };
            let mut locals = Locals(&mut self.locals);
            locals.visit_expr(&subject);
            locals.visit_pat(&pat);
            if let Some(guard) = &guard {
                locals.visit_expr(guard);
            }
            self.w("matches(");
            self.expr(&subject)?;
            self.w(", ");
            self.pat(&pat)?;
            if let Some(guard) = guard {
                self.w(" if ");
                self.expr(&guard)?;
            }
            self.w(")");
            return Ok(());
        }
        let shadowed = self.names.contains(&name) || self.locals.contains(&name);
        // `format!("{name}: {n}")` with nothing after the text is `f"{name}: {n}"`.
        let at = mac.path.span().start();
        if names.len() == 1
            && name == "format"
            && !shadowed
            && !self.raw_macros.contains(&(at.line, at.column))
            && let Some(args) = exprs()
            && args.len() == 1
            && let Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) = &args[0]
        {
            let written = self.source(text.span());
            if written.starts_with('"') && !written.contains('\n') {
                self.w("f");
                self.w(&raw_captures(written));
                return Ok(());
            }
        }
        // Inside another macro's arguments a last comma is a token like
        // any other, and the short spelling would drop it.
        let last_comma = self.exact && exprs().is_some_and(|args| args.trailing_punct());
        if names.len() == 1 && rustim::resolve::BUILTINS.contains(&name.as_str()) && !shadowed && !last_comma {
            self.w(&name);
            if name == "vec"
                && let Ok((value, len)) = mac.parse_body_with(|input: parse::ParseStream| {
                    let value: Expr = input.parse()?;
                    input.parse::<Token![;]>()?;
                    let len: Expr = input.parse()?;
                    Ok((value, len))
                })
            {
                self.w("(");
                self.expr(&value)?;
                self.w("; ");
                self.expr(&len)?;
                self.w(")");
                return Ok(());
            }
            let Some(args) = exprs() else { return Err(format!("these arguments of `{name}!`")) };
            if let Some(i) = rustim::resolve::format_arg_index(&name)
                && let Some(Expr::Lit(ExprLit { lit: Lit::Str(text), .. })) = args.iter().nth(i)
            {
                let at = text.span().start();
                self.format_strings.insert((at.line, at.column));
            }
            return self.args(&args);
        }
        self.w(&names.join("."));
        self.w("!");
        let at = mac.path.span().start();
        let as_tokens = self.raw_macros.contains(&(at.line, at.column));
        match (&mac.delimiter, exprs().filter(|_| !as_tokens)) {
            (MacroDelimiter::Paren(_) | MacroDelimiter::Bracket(_), Some(args)) => {
                let paren = matches!(mac.delimiter, MacroDelimiter::Paren(_));
                self.w(if paren { "(" } else { "[" });
                let outer = std::mem::replace(&mut self.exact, true);
                let listed = self.list(args.iter());
                self.exact = outer;
                listed?;
                // A macro can tell `m!(a,)` from `m!(a)`.
                if args.trailing_punct() {
                    self.w(",");
                }
                self.w(if paren { ")" } else { "]" });
                Ok(())
            }
            _ => self.mac_tokens(mac),
        }
    }

    /// The body of a macro with any grammar it likes: passed through as
    /// tokens, as they were written when they fit on a line.
    pub(super) fn mac_tokens(&mut self, mac: &Macro) -> R {
        let span = mac.delimiter.span();
        let written = &self.source(span.join());
        let written = written.get(1..written.len().saturating_sub(1)).unwrap_or("").trim();
        let text = if written.contains('\n') || written.contains("//") {
            mac.tokens.to_string()
        } else {
            written.to_string()
        };
        if text.contains('\n') {
            return no("a macro body with a line break inside a literal");
        }
        if text.is_empty() {
            self.w(" {}");
        } else {
            self.w(" { ");
            self.w(&text);
            self.w(" }");
        }
        Ok(())
    }
}

/// A format string of Rust, as Rustim writes it: the code in its braces is
/// Rustim, where `{not}` would be the operator, so a name that Rustim
/// reserves is written raw, `{r#not}`, which stays inline in the Rust.
fn raw_captures(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find(['{', '}']) {
        out.push_str(&rest[..i]);
        let brace = &rest[i..i + 1];
        rest = &rest[i + 1..];
        // `{{` and `}}` are braces of the text.
        if rest.starts_with(brace) {
            out.push_str(brace);
            out.push_str(brace);
            rest = &rest[1..];
            continue;
        }
        out.push_str(brace);
        let end = rest.find(|c: char| !(c == '_' || c.is_alphanumeric())).unwrap_or(rest.len());
        if brace == "{" && RESERVED.contains(&&rest[..end]) && rest[end..].starts_with(['}', ':']) {
            out.push_str("r#");
        }
    }
    out.push_str(rest);
    out
}

/// The places of the macro calls in a piece of syntax.
pub struct MacroCalls(pub Vec<(usize, usize)>);

impl<'ast> Visit<'ast> for MacroCalls {
    fn visit_macro(&mut self, m: &'ast Macro) {
        let at = m.path.span().start();
        self.0.push((at.line, at.column));
        // The calls inside its arguments, when they are expressions.
        if let Ok(args) = m.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) {
            args.iter().for_each(|a| self.visit_expr(a));
        }
    }
}

/// Whether Rustim reads this type the same way where an expression is
/// expected, as it must in `([u8])::len(x)`.
fn reads_as_expr(ty: &Type) -> bool {
    match ty {
        Type::Path(t) => {
            t.qself.is_none()
                && t.path.segments.iter().all(|s| match &s.arguments {
                    PathArguments::None => true,
                    PathArguments::AngleBracketed(a) => a.args.iter().all(|g| match g {
                        GenericArgument::Type(t) => reads_as_expr(t),
                        GenericArgument::Const(_) => true,
                        _ => false,
                    }),
                    PathArguments::Parenthesized(_) => false,
                })
        }
        Type::Slice(s) => reads_as_expr(&s.elem),
        Type::Array(a) => reads_as_expr(&a.elem),
        Type::Reference(r) => r.lifetime.is_none() && reads_as_expr(&r.elem),
        Type::Tuple(t) => t.elems.iter().all(reads_as_expr),
        Type::Paren(p) => reads_as_expr(&p.elem),
        _ => false,
    }
}

