//! Writes a program as Rustim, the way docs/spec.md allows it.
//!
//! Precedence is the table of Appendix A.7, and a pair of parentheses goes
//! where that table needs one. An expression that reaches as far to the
//! right as it can (a closure, `if ... then ... else`, `return`, a range
//! without an end) is put in parentheses when something follows it. Blocks
//! are written as spec 2 says, and only where a line can end.

use super::ast::*;

/// Words that Rustim reserves and Rust does not, and `do`: a name spelled
/// with one of them is a raw identifier in Rustim (spec 3).
pub const RIM_ONLY: &[&str] = &["then", "and", "or", "not", "do"];

pub fn ident(name: &str) -> String {
    if RIM_ONLY.contains(&name) { format!("r#{name}") } else { name.to_string() }
}

/// A name after a dot, which is plain, except `do`.
pub fn member(name: &str) -> String {
    if name == "do" { "r#do".to_string() } else { name.to_string() }
}

const LOWEST: u8 = 0;
const ASSIGN: u8 = 1;
const CLOSURE: u8 = 2;
const RANGE: u8 = 4;
const OR: u8 = 5;
const AND: u8 = 6;
const NOT: u8 = 7;
const CMP: u8 = 8;
const BOR: u8 = 9;
const BXOR: u8 = 10;
const BAND: u8 = 11;
const SHIFT: u8 = 12;
const ADD: u8 = 13;
const MUL: u8 = 14;
const AS: u8 = 15;
const PREFIX: u8 = 16;
const POSTFIX: u8 = 17;

fn binprec(op: BinOp) -> u8 {
    match op {
        BinOp::Or => OR,
        BinOp::And => AND,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => CMP,
        BinOp::BitOr => BOR,
        BinOp::BitXor => BXOR,
        BinOp::BitAnd => BAND,
        BinOp::Shl | BinOp::Shr => SHIFT,
        BinOp::Add | BinOp::Sub => ADD,
        BinOp::Mul | BinOp::Div | BinOp::Rem => MUL,
    }
}

pub fn binop(op: BinOp) -> &'static str {
    match op {
        BinOp::Or => "or",
        BinOp::And => "and",
        other => super::rust::binop(other),
    }
}

fn prec(e: &Expr) -> u8 {
    match e {
        Expr::Assign(..) | Expr::Compound(..) => ASSIGN,
        Expr::Closure { .. } | Expr::ClosureBlock { .. } | Expr::Return(_) | Expr::Break { .. } | Expr::Continue(_) => {
            CLOSURE
        }
        Expr::Range { .. } => RANGE,
        Expr::Binary(op, ..) => binprec(*op),
        Expr::Unary(UnOp::Not, _) => NOT,
        Expr::Unary(..) | Expr::Ref { .. } => PREFIX,
        Expr::Cast(..) => AS,
        _ => POSTFIX,
    }
}

/// Whether an expression takes in what follows it on its line.
fn right_open(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Closure { .. }
            | Expr::ClosureBlock { .. }
            | Expr::IfThen(..)
            | Expr::Return(_)
            | Expr::Break { .. }
            | Expr::Continue(_)
            | Expr::Range { end: None, .. }
    )
}

/// An expression written with an indented block, which ends its line.
pub fn block_form(e: &Expr) -> bool {
    match e {
        Expr::If(..)
        | Expr::Match(..)
        | Expr::While { .. }
        | Expr::For { .. }
        | Expr::Loop { .. }
        | Expr::Do { .. }
        | Expr::Unsafe(_)
        | Expr::ClosureBlock { .. } => true,
        Expr::Return(Some(v)) => block_form(v),
        Expr::Break { value: Some(v), .. } => block_form(v),
        Expr::Assign(_, v) | Expr::Compound(_, _, v) => block_form(v),
        _ => false,
    }
}

/// Where an expression stands: the least precedence it may have without
/// parentheses, and whether something follows it on the line.
#[derive(Clone, Copy)]
struct Ctx {
    min: u8,
    follows: bool,
}

const FREE: Ctx = Ctx { min: LOWEST, follows: false };

/// Where a type stands.
#[derive(Clone, Copy, PartialEq)]
pub enum TyCtx {
    Top,
    /// Where `T ! E` needs parentheses: either side of `!`.
    NoResult,
    /// Before `?`, which applies to everything on its left.
    Optional,
    /// After `&`, where `T?` and `T ! E` need parentheses.
    Referent,
    /// After the `->` of a function type or of `Fn(...)`.
    FnReturn,
}

/// Whether a type needs parentheses where it stands, to be read as one
/// type.
///
/// Spec 4: `?` applies to everything on its left and `!` binds loosest.
/// A.5: what follows `->` in a function type is a type without bounds.
/// How `?` and `!` after the return type of a function type group is not
/// settled (docs/findings.md, E10), so such a type is put in parentheses
/// before them.
fn needs_parens(t: &Type, ctx: TyCtx) -> bool {
    use TyCtx::*;
    match t {
        Type::Result(..) => return ctx != Top,
        Type::Option(_) if matches!(ctx, Referent | FnReturn) => return true,
        Type::Dyn(_) | Type::Impl(_) if matches!(ctx, FnReturn | Optional | NoResult) => return true,
        Type::ForAll(..) if matches!(ctx, Optional | NoResult) => return true,
        _ => {}
    }
    match ctx {
        Optional | NoResult => ends_in_arrow(t),
        // `Fn() -> &dyn A + Send`: the `+ Send` would go to the `dyn`.
        FnReturn => ends_in_bounds(t),
        _ => false,
    }
}

/// Whether the Rustim of a type ends in the return type of a function type.
fn ends_in_arrow(t: &Type) -> bool {
    match t {
        Type::FnPtr(f) => f.ret.is_some(),
        Type::ForAll(_, inner) | Type::Ref { inner, .. } | Type::Ptr { inner, .. } => ends_in_arrow(inner),
        Type::Dyn(bounds) | Type::Impl(bounds) => matches!(
            bounds.last(),
            Some(Bound::Trait(TraitRef::Fn(_, _, Some(_))) | Bound::ForAll(_, TraitRef::Fn(_, _, Some(_))))
        ),
        _ => false,
    }
}

/// Whether the Rustim of a type ends in the bounds of a `dyn` or an `impl`.
fn ends_in_bounds(t: &Type) -> bool {
    match t {
        Type::Dyn(_) | Type::Impl(_) => true,
        Type::Ref { inner, .. } | Type::Ptr { inner, .. } => ends_in_bounds(inner),
        _ => false,
    }
}

pub struct Printed {
    pub text: String,
    /// Where each generated name is written, outside strings.
    pub names: Vec<(usize, String)>,
}

pub fn file(f: &File) -> Printed {
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false };
    for (i, item) in f.items.iter().enumerate() {
        if i > 0 {
            p.w("\n");
        }
        p.item(item);
    }
    Printed { text: p.out, names: p.names }
}

/// A type alone, as Rustim.
pub fn ty_text(t: &Type) -> String {
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false };
    p.ty(t, TyCtx::Top);
    p.out
}

/// The generic parameters of a function (`[a, T: Clone]`) and its `where`
/// clause, as Rustim.
pub fn generics_text(ps: &[GenericParam], preds: &[Pred]) -> (String, String) {
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false };
    p.generics(ps);
    let generics = std::mem::take(&mut p.out);
    p.preds(preds);
    (generics, p.out)
}

struct Printer {
    out: String,
    names: Vec<(usize, String)>,
    in_string: bool,
}

/// Whether spec 3 reads a name as a type by its spelling: capitalized,
/// or one capital letter, or a primitive.
fn type_by_spelling(n: &str) -> bool {
    const PRIMITIVES: &[&str] = &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool",
        "char", "str",
    ];
    let capital = n.starts_with(|c: char| c.is_ascii_uppercase());
    (capital && (n.len() == 1 || n.chars().any(|c| c.is_ascii_lowercase()))) || PRIMITIVES.contains(&n)
}

/// A name the generator made: `v12`, `g3`.
fn generated_name(n: &str) -> bool {
    let mut chars = n.chars();
    matches!(chars.next(), Some('v' | 'g')) && n.len() > 1 && chars.all(|c| c.is_ascii_digit())
}

impl Printer {
    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    fn name(&mut self, n: &str) {
        if !self.in_string && generated_name(n) {
            self.names.push((self.out.len(), n.to_string()));
        }
        let text = ident(n);
        self.w(&text);
    }

    fn indent(&mut self, n: usize) {
        for _ in 0..n {
            self.out.push(' ');
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Fixed { rim, .. } => self.w(rim),
            Item::Fn(f) => self.func(f),
        }
    }

    fn func(&mut self, f: &Func) {
        if let Some(v) = f.public {
            self.w(v);
            self.w(" ");
        }
        self.quals(&f.quals);
        self.w("fn ");
        self.name(&f.name);
        self.generics(&f.generics);
        self.w("(");
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(&p.pat);
            self.w(": ");
            self.ty(&p.ty, TyCtx::Top);
        }
        self.w(")");
        if let Some(r) = &f.ret {
            self.w(" -> ");
            self.ty(r, TyCtx::Top);
        }
        self.preds(&f.preds);
        match &f.body {
            Body::Expr(e) => {
                self.w(" = ");
                self.tail(e, 0);
            }
            Body::Block(b) => {
                self.w("\n");
                self.block(b, 2);
            }
        }
    }

    fn block(&mut self, b: &Block, indent: usize) {
        for s in &b.stmts {
            self.stmt(s, indent);
        }
    }

    fn stmt(&mut self, s: &Stmt, indent: usize) {
        self.indent(indent);
        match s {
            Stmt::Let { pat, ty, init, els } => {
                self.w("let ");
                self.pat(pat);
                if let Some(t) = ty {
                    self.w(": ");
                    self.ty(t, TyCtx::Top);
                }
                match (init, els) {
                    (Some(e), Some(b)) => {
                        self.w(" = ");
                        self.expr(e, Ctx { min: LOWEST, follows: true });
                        self.w(" else\n");
                        self.block(b, indent + 2);
                    }
                    (Some(e), None) => {
                        self.w(" = ");
                        self.tail(e, indent);
                    }
                    (None, _) => self.w("\n"),
                }
            }
            Stmt::Expr(e) => {
                // A line that starts with `.` continues the one before it.
                if matches!(e, Expr::Range { start: None, .. }) {
                    self.w("(");
                    self.expr(e, FREE);
                    self.w(")\n");
                } else {
                    self.tail(e, indent);
                }
            }
            Stmt::Discard(e) => {
                self.w("_ = ");
                self.tail(e, indent);
            }
            Stmt::Unit => self.w("()\n"),
        }
    }

    /// An expression that ends its line, which may open a block. `indent`
    /// is that of the line it is on.
    fn tail(&mut self, e: &Expr, indent: usize) {
        match e {
            Expr::If(c, then, els) => {
                self.w("if ");
                self.cond(c, false);
                self.w("\n");
                self.block(then, indent + 2);
                let mut els = els.as_ref();
                while let Some(e) = els {
                    self.indent(indent);
                    match e {
                        Else::Block(b) => {
                            self.w("else\n");
                            self.block(b, indent + 2);
                            els = None;
                        }
                        Else::If(c, b, more) => {
                            self.w("else if ");
                            self.cond(c, false);
                            self.w("\n");
                            self.block(b, indent + 2);
                            els = more.as_deref();
                        }
                    }
                }
            }
            Expr::Match(x, arms) => {
                self.w("match ");
                self.expr(x, FREE);
                self.w("\n");
                for arm in arms {
                    self.indent(indent + 2);
                    self.pat(&arm.pat);
                    if let Some(g) = &arm.guard {
                        self.w(" if ");
                        self.expr(g, Ctx { min: LOWEST, follows: true });
                    }
                    match &arm.body {
                        ArmBody::Expr(e) => {
                            self.w(" -> ");
                            self.tail(e, indent + 2);
                        }
                        ArmBody::Block(b) => {
                            self.w(" ->\n");
                            self.block(b, indent + 4);
                        }
                    }
                }
            }
            Expr::While { label, cond, body } => {
                self.label(label);
                self.w("while ");
                self.cond(cond, false);
                self.w("\n");
                self.block(body, indent + 2);
            }
            Expr::For { label, pat, iter, body } => {
                self.label(label);
                self.w("for ");
                self.pat(pat);
                self.w(" in ");
                self.expr(iter, FREE);
                self.w("\n");
                self.block(body, indent + 2);
            }
            Expr::Loop { label, body } => {
                self.label(label);
                self.w("loop\n");
                self.block(body, indent + 2);
            }
            Expr::Do { label, body } => {
                self.label(label);
                self.w("do\n");
                self.block(body, indent + 2);
            }
            Expr::Unsafe(b) => {
                self.w("unsafe\n");
                self.block(b, indent + 2);
            }
            Expr::ClosureBlock { moves, params, ret, body } => {
                self.closure_head(*moves, params, ret.as_ref());
                self.w(" =>\n");
                self.block(body, indent + 2);
            }
            Expr::Return(Some(v)) if block_form(v) => {
                self.w("return ");
                self.tail(v, indent);
            }
            Expr::Break { label, value: Some(v) } if block_form(v) => {
                self.w("break ");
                if let Some(l) = label {
                    self.w(l);
                    self.w(" ");
                }
                self.tail(v, indent);
            }
            Expr::Assign(a, v) if block_form(v) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.w(" = ");
                self.tail(v, indent);
            }
            Expr::Compound(op, a, v) if block_form(v) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.w(&format!(" {}= ", super::rust::binop(*op)));
                self.tail(v, indent);
            }
            _ => {
                self.expr(e, FREE);
                self.w("\n");
            }
        }
    }

    fn label(&mut self, label: &Option<String>) {
        if let Some(l) = label {
            self.w(l);
            self.w(": ");
        }
    }

    /// The condition of an `if` or a `while`. `follows` says whether `then`
    /// comes after it on the line.
    fn cond(&mut self, c: &Cond, follows: bool) {
        match c {
            Cond::Expr(e) => self.expr(e, Ctx { min: LOWEST, follows }),
            Cond::Let(parts) => {
                // The parts of a chain are joined by `and`, so each one is
                // written as an operand of `and`.
                let one = parts.len() == 1;
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        self.w(" and ");
                    }
                    let last = i + 1 == parts.len();
                    let ctx = Ctx { min: if one { LOWEST } else { AND + 1 }, follows: follows || !last };
                    match part {
                        CondPart::Expr(e) => self.expr(e, ctx),
                        CondPart::Let(p, e) => {
                            self.w("let ");
                            self.pat(p);
                            self.w(" = ");
                            // What follows `=` ends at `and`, as in Rust,
                            // and `or` there would be as unclear. It may be
                            // a range, whose ends are written the same way.
                            match e {
                                Expr::Range { start, end, inclusive } => {
                                    if let Some(s) = start {
                                        self.expr(s, Ctx { min: NOT, follows: true });
                                    }
                                    self.w(if *inclusive { "..=" } else { ".." });
                                    if let Some(x) = end {
                                        self.expr(x, Ctx { min: NOT, ..ctx });
                                    }
                                }
                                _ => self.expr(e, Ctx { min: NOT, ..ctx }),
                            }
                        }
                    }
                }
            }
        }
    }

    fn closure_head(&mut self, moves: bool, params: &[(Pat, Option<Type>)], ret: Option<&Type>) {
        if moves {
            self.w("move ");
        }
        let bare = params.len() == 1
            && params[0].1.is_none()
            && ret.is_none()
            && matches!(params[0].0, Pat::Wild | Pat::Bind { by_ref: false, mutable: false, sub: None, .. });
        if bare {
            self.pat(&params[0].0);
        } else {
            self.w("(");
            for (i, (p, t)) in params.iter().enumerate() {
                if i > 0 {
                    self.w(", ");
                }
                self.pat(p);
                if let Some(t) = t {
                    self.w(": ");
                    self.ty(t, TyCtx::Top);
                }
            }
            self.w(")");
        }
        if let Some(r) = ret {
            self.w(" -> ");
            self.ty(r, TyCtx::Top);
        }
    }

    fn list(&mut self, items: &[Expr]) {
        for (i, a) in items.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.expr(a, FREE);
        }
    }

    /// What goes before `.`: see `bare_number`.
    fn receiver(&mut self, e: &Expr) {
        if bare_number(e) {
            self.w("(");
            self.expr(e, FREE);
            self.w(")");
        } else {
            self.expr(e, Ctx { min: POSTFIX, follows: true });
        }
    }

    fn expr(&mut self, e: &Expr, ctx: Ctx) {
        if prec(e) < ctx.min || (ctx.follows && right_open(e)) {
            self.w("(");
            self.expr(e, FREE);
            self.w(")");
            return;
        }
        match e {
            Expr::Lit(l) => self.lit(l),
            Expr::Local(n) => self.name(n),
            Expr::Path(segs) => {
                for (i, s) in segs.iter().enumerate() {
                    if i > 0 {
                        self.w(match s.sep {
                            Sep::Dot => ".",
                            Sep::Colons => "::",
                        });
                        self.w(&member(&s.name));
                    } else {
                        self.name(&s.name);
                    }
                    if !s.args.is_empty() {
                        self.w("[");
                        self.types(&s.args);
                        self.w("]");
                    }
                }
            }
            Expr::Paren(inner) => {
                self.w("(");
                self.expr(inner, FREE);
                self.w(")");
            }
            Expr::Unary(op, x) => {
                let (text, min) = match op {
                    UnOp::Neg => ("-", PREFIX),
                    UnOp::Deref => ("*", PREFIX),
                    UnOp::Not => ("not ", NOT),
                };
                self.w(text);
                self.expr(x, Ctx { min, follows: ctx.follows });
            }
            Expr::Ref { mutable, expr } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.expr(expr, Ctx { min: PREFIX, follows: ctx.follows });
            }
            Expr::Binary(op, a, b) => {
                let p = binprec(*op);
                self.expr(a, Ctx { min: p, follows: true });
                self.w(&format!(" {} ", binop(*op)));
                self.expr(b, Ctx { min: p + 1, follows: ctx.follows });
            }
            Expr::Cast(x, t) => {
                self.expr(x, Ctx { min: AS, follows: true });
                self.w(" as ");
                self.ty(t, TyCtx::NoResult);
            }
            Expr::Range { start, end, inclusive } => {
                if let Some(s) = start {
                    self.expr(s, Ctx { min: RANGE + 1, follows: true });
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(x) = end {
                    self.expr(x, Ctx { min: RANGE + 1, follows: ctx.follows });
                }
            }
            Expr::Assign(a, b) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.w(" = ");
                self.expr(b, Ctx { min: ASSIGN, follows: ctx.follows });
            }
            Expr::Compound(op, a, b) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.w(&format!(" {}= ", super::rust::binop(*op)));
                self.expr(b, Ctx { min: ASSIGN, follows: ctx.follows });
            }
            Expr::Call(f, args) => {
                match &**f {
                    Expr::Index(x, i) => self.index(x, i, true),
                    _ => self.expr(f, Ctx { min: POSTFIX, follows: true }),
                }
                self.w("(");
                self.list(args);
                self.w(")");
            }
            Expr::Method { recv, name, args_ty, args } => {
                self.receiver(recv);
                self.w(".");
                self.w(&member(name));
                if !args_ty.is_empty() {
                    self.w("[");
                    self.types(args_ty);
                    self.w("]");
                }
                self.w("(");
                self.list(args);
                self.w(")");
            }
            Expr::Field(x, n) => {
                self.receiver(x);
                self.w(".");
                self.w(&member(n));
            }
            Expr::TupleField(x, i) => {
                self.receiver(x);
                self.w(&format!(".{i}"));
            }
            Expr::Index(x, i) => self.index(x, i, false),
            Expr::Try(x) => {
                self.expr(x, Ctx { min: POSTFIX, follows: true });
                self.w("?");
            }
            Expr::Closure { moves, params, ret, body } => {
                self.closure_head(*moves, params, ret.as_ref());
                self.w(" => ");
                self.expr(body, FREE);
            }
            Expr::IfThen(c, a, b) => {
                self.w("if ");
                self.cond(c, true);
                self.w(" then ");
                self.expr(a, Ctx { min: LOWEST, follows: true });
                self.w(" else ");
                self.expr(b, FREE);
            }
            Expr::Break { label, value } => {
                self.w("break");
                if let Some(l) = label {
                    self.w(" ");
                    self.w(l);
                }
                if let Some(v) = value {
                    self.w(" ");
                    self.expr(v, FREE);
                }
            }
            Expr::Continue(label) => {
                self.w("continue");
                if let Some(l) = label {
                    self.w(" ");
                    self.w(l);
                }
            }
            Expr::Return(v) => {
                self.w("return");
                if let Some(v) = v {
                    self.w(" ");
                    self.expr(v, FREE);
                }
            }
            Expr::Struct { path, fields, base } => {
                self.dotted(path);
                self.w(" { ");
                for (i, (name, value)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    match value {
                        Some(v) => {
                            self.w(&ident(name));
                            self.w(": ");
                            self.expr(v, FREE);
                        }
                        None => self.name(name),
                    }
                }
                if let Some(b) = base {
                    if !fields.is_empty() {
                        self.w(", ");
                    }
                    // `....` would be `...` and `.`.
                    self.w("..");
                    self.expr(b, Ctx { min: RANGE + 1, follows: false });
                }
                self.w(" }");
            }
            Expr::Tuple(items) => {
                self.w("(");
                self.list(items);
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            Expr::Array(items) => {
                self.w("[");
                self.list(items);
                self.w("]");
            }
            Expr::Repeat(v, n) => {
                self.w("[");
                self.expr(v, FREE);
                self.w("; ");
                self.expr(n, FREE);
                self.w("]");
            }
            Expr::FString(f) => {
                self.w("f");
                self.format(f);
            }
            Expr::FormatCall(m, f) => {
                self.w(super::rust::format_macro(*m));
                self.w("(");
                self.format(f);
                self.w(")");
            }
            Expr::Vec(items) => {
                self.w("vec(");
                self.list(items);
                self.w(")");
            }
            Expr::AssertEq(a, b) => {
                self.w("assert_eq(");
                self.expr(a, FREE);
                self.w(", ");
                self.expr(b, FREE);
                self.w(")");
            }
            Expr::Matches(x, p, guard) => {
                self.w("matches(");
                self.expr(x, FREE);
                self.w(", ");
                self.pat(p);
                if let Some(g) = guard {
                    self.w(" if ");
                    self.expr(g, FREE);
                }
                self.w(")");
            }
            // Blocks stand only where a line can end; the generator puts
            // them nowhere else.
            Expr::If(..)
            | Expr::Match(..)
            | Expr::While { .. }
            | Expr::For { .. }
            | Expr::Loop { .. }
            | Expr::Do { .. }
            | Expr::Unsafe(_)
            | Expr::ClosureBlock { .. } => panic!("a block in the middle of a line: {e:?}"),
        }
    }

    /// `x[i]`, which spec 5 reads as generic arguments after a type name,
    /// and after a lowercase name when a call follows and the brackets
    /// could hold types. Parentheses around `x` make it an index.
    fn index(&mut self, x: &Expr, i: &Expr, called: bool) {
        let name = match x {
            Expr::Local(n) | Expr::Field(_, n) => Some(n.as_str()),
            Expr::Path(segs) => segs.last().filter(|s| s.args.is_empty()).map(|s| s.name.as_str()),
            _ => None,
        };
        if name.is_some_and(|n| type_by_spelling(n) || called) {
            self.w("(");
            self.expr(x, FREE);
            self.w(")");
        } else {
            self.expr(x, Ctx { min: POSTFIX, follows: true });
        }
        self.w("[");
        self.expr(i, FREE);
        self.w("]");
    }

    /// The format string and the arguments after it, without brackets.
    fn format(&mut self, f: &Format) {
        self.w("\"");
        for piece in &f.pieces {
            match piece {
                Piece::Text(t) => {
                    let t = super::rust::escape_format(t);
                    self.w(&t);
                }
                Piece::Next(spec) => self.placeholder("", spec),
                Piece::Index(i, spec) => self.placeholder(&i.to_string(), spec),
                Piece::Name(n, spec) => self.placeholder(n, spec),
                Piece::Code(e, spec) => {
                    self.w("{");
                    let was = std::mem::replace(&mut self.in_string, true);
                    self.expr(e, Ctx { min: LOWEST, follows: !spec.is_empty() });
                    self.in_string = was;
                    if !spec.is_empty() {
                        self.w(":");
                        self.w(spec);
                    }
                    self.w("}");
                }
            }
        }
        self.w("\"");
        for a in &f.args {
            self.w(", ");
            self.expr(a, FREE);
        }
        for (n, e) in &f.named {
            self.w(&format!(", {n} = "));
            self.expr(e, FREE);
        }
    }

    fn placeholder(&mut self, arg: &str, spec: &str) {
        self.w("{");
        self.w(arg);
        if !spec.is_empty() {
            self.w(":");
            self.w(spec);
        }
        self.w("}");
    }

    fn lit(&mut self, l: &Lit) {
        match l {
            Lit::Text(t) => self.w(t),
            Lit::Bool(b) => self.w(if *b { "true" } else { "false" }),
        }
    }

    fn dotted(&mut self, path: &[String]) {
        for (i, s) in path.iter().enumerate() {
            if i > 0 {
                self.w(".");
                self.w(&member(s));
            } else {
                self.name(s);
            }
        }
    }

    fn types(&mut self, ts: &[Type]) {
        for (i, t) in ts.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.ty(t, TyCtx::Top);
        }
    }

    pub fn quals(&mut self, q: &Quals) {
        if q.is_const {
            self.w("const ");
        }
        if q.is_async {
            self.w("async ");
        }
        if q.is_unsafe {
            self.w("unsafe ");
        }
        if let Some(abi) = q.abi {
            self.w(abi);
            self.w(" ");
        }
    }

    pub fn generics(&mut self, ps: &[GenericParam]) {
        if ps.is_empty() {
            return;
        }
        self.w("[");
        for (i, p) in ps.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match p {
                GenericParam::Lifetime(n, bounds) => {
                    self.w(n);
                    self.lifetime_bounds(bounds);
                }
                GenericParam::Type(n, bounds) => {
                    self.w(n);
                    if !bounds.is_empty() {
                        self.w(": ");
                        self.bounds(bounds);
                    }
                }
                GenericParam::Const(n, t) => {
                    self.w(&format!("const {n}: "));
                    self.ty(t, TyCtx::Top);
                }
            }
        }
        self.w("]");
    }

    fn lifetime_bounds(&mut self, bounds: &[Lifetime]) {
        for (i, l) in bounds.iter().enumerate() {
            self.w(if i == 0 { ": " } else { " + " });
            self.lifetime(l);
        }
    }

    pub fn preds(&mut self, preds: &[Pred]) {
        for (i, p) in preds.iter().enumerate() {
            self.w(if i == 0 { " where " } else { ", " });
            match p {
                Pred::Type(t, bounds) => {
                    self.ty(t, TyCtx::Top);
                    self.w(": ");
                    self.bounds(bounds);
                }
                Pred::Lifetime(n, bounds) => {
                    self.w(n);
                    self.lifetime_bounds(bounds);
                }
            }
        }
    }

    fn lifetime(&mut self, l: &Lifetime) {
        match l {
            Lifetime::Static => self.w("static"),
            Lifetime::Anon { underscore: true } => self.w("_"),
            Lifetime::Anon { underscore: false } => self.w("'_"),
            Lifetime::Named(n) => self.w(n),
        }
    }

    fn bounds(&mut self, bounds: &[Bound]) {
        for (i, b) in bounds.iter().enumerate() {
            if i > 0 {
                self.w(" + ");
            }
            match b {
                Bound::Trait(tr) => self.trait_ref(tr),
                Bound::Maybe(n) => {
                    self.w("?");
                    self.w(n);
                }
                Bound::Lifetime(l) => self.lifetime(l),
                Bound::Use(args) => {
                    self.w("use[");
                    self.generic_args(args);
                    self.w("]");
                }
                Bound::ForAll(names, tr) => {
                    self.w(&format!("for[{}] ", names.join(", ")));
                    self.trait_ref(tr);
                }
            }
        }
    }

    fn trait_ref(&mut self, tr: &TraitRef) {
        match tr {
            TraitRef::Path(segs, args) => {
                self.w(&segs.join("."));
                if !args.is_empty() {
                    self.w("[");
                    self.generic_args(args);
                    self.w("]");
                }
            }
            TraitRef::Fn(name, args, ret) => {
                self.w(name);
                self.w("(");
                self.types(args);
                self.w(")");
                if let Some(r) = ret {
                    self.w(" -> ");
                    self.ty(r, TyCtx::FnReturn);
                }
            }
        }
    }

    fn generic_args(&mut self, args: &[GenericArg]) {
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match a {
                GenericArg::Type(t) => self.ty(t, TyCtx::Top),
                GenericArg::Lifetime(l) => self.lifetime(l),
                GenericArg::Binding(n, t) => {
                    self.w(n);
                    self.w(" = ");
                    self.ty(t, TyCtx::Top);
                }
                GenericArg::Constraint(n, bounds) => {
                    self.w(n);
                    self.w(": ");
                    self.bounds(bounds);
                }
                GenericArg::Const(c) => self.w(c),
            }
        }
    }

    fn fn_ptr(&mut self, f: &FnPtr) {
        if f.is_unsafe {
            self.w("unsafe ");
        }
        if let Some(abi) = f.abi {
            self.w(abi);
            self.w(" ");
        }
        self.w("fn(");
        for (i, (name, t)) in f.params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            if let Some(n) = name {
                self.w(n);
                self.w(": ");
            }
            self.ty(t, TyCtx::Top);
        }
        if f.variadic {
            self.w(", ...");
        }
        self.w(")");
        if let Some(r) = &f.ret {
            self.w(" -> ");
            self.ty(r, TyCtx::FnReturn);
        }
    }

    pub fn ty(&mut self, t: &Type, ctx: TyCtx) {
        if needs_parens(t, ctx) {
            self.w("(");
            self.ty(t, TyCtx::Top);
            self.w(")");
            return;
        }
        match t {
            Type::Name(n) => self.w(n),
            Type::Path(segs) => self.dotted(segs),
            Type::Generic(segs, args) => {
                self.w(&segs.join("."));
                self.w("[");
                self.generic_args(args);
                self.w("]");
            }
            Type::Option(inner) => {
                self.ty(inner, TyCtx::Optional);
                self.w("?");
            }
            Type::Result(a, b) => {
                self.ty(a, TyCtx::NoResult);
                self.w(" ! ");
                self.ty(b, TyCtx::NoResult);
            }
            Type::Ref { lifetime, mutable, inner } => {
                self.w("&");
                if let Some(l) = lifetime {
                    self.lifetime(l);
                    self.w(" ");
                }
                if *mutable {
                    self.w("mut ");
                }
                self.ty(inner, TyCtx::Referent);
            }
            Type::Ptr { mutable, inner } => {
                self.w(if *mutable { "*mut " } else { "*const " });
                self.ty(inner, TyCtx::Referent);
            }
            Type::Slice(inner) => {
                self.w("[");
                self.ty(inner, TyCtx::Top);
                self.w("]");
            }
            Type::Array(inner, n) => {
                self.w("[");
                self.ty(inner, TyCtx::Top);
                self.w(&format!("; {n}]"));
            }
            Type::Tuple(ts) => {
                self.w("(");
                self.types(ts);
                if ts.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            Type::FnPtr(f) => self.fn_ptr(f),
            Type::Dyn(bounds) => {
                self.w("dyn ");
                self.bounds(bounds);
            }
            Type::Impl(bounds) => {
                self.w("impl ");
                self.bounds(bounds);
            }
            Type::ForAll(names, inner) => {
                self.w(&format!("for[{}] ", names.join(", ")));
                self.ty(inner, TyCtx::Top);
            }
            Type::Qualified(of, tr, name) => {
                self.w("(");
                self.ty(of, TyCtx::Top);
                self.w(" as ");
                self.trait_ref(tr);
                self.w(").");
                self.w(name);
            }
            Type::Paren(inner) => {
                self.w("(");
                self.ty(inner, TyCtx::Top);
                self.w(")");
            }
            Type::Never => self.w("!"),
            Type::Infer => self.w("_"),
        }
    }

    fn pat(&mut self, p: &Pat) {
        match p {
            Pat::Wild => self.w("_"),
            Pat::Rest => self.w(".."),
            Pat::Bind { name, by_ref, mutable, sub } => {
                if *by_ref {
                    self.w("ref ");
                }
                if *mutable {
                    self.w("mut ");
                }
                self.name(name);
                if let Some(sub) = sub {
                    self.w(" @ ");
                    self.pat_operand(sub);
                }
            }
            Pat::Lit(l) => self.lit(l),
            Pat::Neg(t) => {
                self.w("-");
                self.w(t);
            }
            Pat::Tuple(ps) => {
                self.w("(");
                self.pats(ps);
                if ps.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            Pat::TupleStruct(path, ps) => {
                self.dotted(path);
                self.w("(");
                self.pats(ps);
                self.w(")");
            }
            Pat::Struct(path, fields, rest) => {
                self.dotted(path);
                self.w(" { ");
                for (i, (name, pat)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    match pat {
                        Some(p) => {
                            self.w(&ident(name));
                            self.w(": ");
                            self.pat(p);
                        }
                        None => self.name(name),
                    }
                }
                if *rest {
                    self.w(if fields.is_empty() { ".." } else { ", .." });
                }
                self.w(" }");
            }
            Pat::Path(path) => self.dotted(path),
            Pat::Slice(ps) => {
                self.w("[");
                self.pats(ps);
                self.w("]");
            }
            Pat::Ref { mutable, pat } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.pat_operand(pat);
            }
            Pat::Range { start, end, inclusive } => {
                if let Some(s) = start {
                    self.w(s);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(e) = end {
                    self.w(e);
                }
            }
            Pat::Or(ps) => {
                for (i, p) in ps.iter().enumerate() {
                    if i > 0 {
                        self.w(" | ");
                    }
                    self.pat(p);
                }
            }
        }
    }

    fn pat_operand(&mut self, p: &Pat) {
        if matches!(p, Pat::Or(_) | Pat::Range { .. } | Pat::Bind { sub: Some(_), .. }) {
            self.w("(");
            self.pat(p);
            self.w(")");
        } else {
            self.pat(p);
        }
    }

    fn pats(&mut self, ps: &[Pat]) {
        for (i, p) in ps.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(p);
        }
    }
}
