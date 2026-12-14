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

/// Some of the words that are keywords in Rust and in Rustim alike: a
/// name spelled with one is a raw identifier in both, after a dot too
/// (spec 3).
pub const BOTH: &[&str] = &["match", "type", "ref", "loop"];

pub fn ident(name: &str) -> String {
    if RIM_ONLY.contains(&name) || BOTH.contains(&name) { format!("r#{name}") } else { name.to_string() }
}

/// A name after a dot, which is plain, except `do` and the keywords of
/// both languages.
pub fn member(name: &str) -> String {
    if name == "do" || BOTH.contains(&name) { format!("r#{name}") } else { name.to_string() }
}

const LOWEST: u8 = 0;
const ASSIGN: u8 = 1;
const CLOSURE: u8 = 2;
/// `|>` binds looser than every other operator, ranges included, and
/// tighter than assignment (spec 7).
const PIPE: u8 = 3;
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
        Expr::Attributed(_, x) => prec(x),
        Expr::Assign(..) | Expr::Compound(..) => ASSIGN,
        Expr::Closure { .. }
        | Expr::ClosureBlock { .. }
        | Expr::Shorthand(_)
        | Expr::Return(_)
        | Expr::Break { .. }
        | Expr::Continue(_) => CLOSURE,
        Expr::Range { .. } => RANGE,
        Expr::Pipe(..) => PIPE,
        Expr::Binary(op, ..) => binprec(*op),
        Expr::Unary(UnOp::Not, _) => NOT,
        Expr::Unary(..) | Expr::Ref { .. } => PREFIX,
        Expr::Cast(..) => AS,
        _ => POSTFIX,
    }
}

/// Whether an expression takes in what follows it on its line.
fn right_open(e: &Expr) -> bool {
    if let Expr::Attributed(_, x) = e {
        return right_open(x);
    }
    matches!(
        e,
        Expr::Closure { .. }
            | Expr::ClosureBlock { .. }
            | Expr::Shorthand(_)
            | Expr::IfThen(..)
            | Expr::Return(_)
            | Expr::Break { .. }
            | Expr::Continue(_)
            | Expr::Range { end: None, .. }
            | Expr::ConstLine(_)
    ) || matches!(e, Expr::Trailing { call, .. } if matches!(trailing_closure(call), Some(Expr::Closure { .. })))
        || matches!(e, Expr::Pipe(_, t) if t.closure.is_some())
}

/// The closure that a trailing call passes last, if it is one.
pub fn trailing_closure(call: &Expr) -> Option<&Expr> {
    let args = match call {
        Expr::Call(_, args) | Expr::Method { args, .. } => args,
        _ => return None,
    };
    args.last().filter(|a| matches!(a, Expr::Closure { .. } | Expr::ClosureBlock { .. }))
}

/// An expression written with an indented block, which ends its line.
pub fn block_form(e: &Expr) -> bool {
    match e {
        Expr::Attributed(_, x) => block_form(x),
        Expr::If(..)
        | Expr::Match(..)
        | Expr::While { .. }
        | Expr::For { .. }
        | Expr::Loop { .. }
        | Expr::Do { .. }
        | Expr::Unsafe(_)
        | Expr::Async { .. }
        | Expr::ConstBlock(_)
        | Expr::ClosureBlock { .. } => true,
        Expr::Return(Some(v)) => block_form(v),
        Expr::Break { value: Some(v), .. } => block_form(v),
        Expr::Assign(_, v) | Expr::Compound(_, _, v) => block_form(v),
        Expr::Trailing { call, .. } => matches!(trailing_closure(call), Some(Expr::ClosureBlock { .. })),
        Expr::Macro(_, MacroArgs::Block(_)) => true,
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
    /// A closure in shorthand whose body does not start with its dot, so
    /// that the Rustim is not the program: the generator should not make
    /// one, and a smaller program that has one is no smaller case.
    pub misprinted: bool,
    /// The labels of the comments written, `k0`, `k1`, ...: each is in one
    /// comment, and in nothing else of the program.
    pub comments: Vec<String>,
}

pub fn file(f: &File) -> Printed {
    let all = f.all_items();
    let types = all
        .iter()
        .filter_map(|item| match item {
            Item::Type(t) => Some(t.name.clone()),
            Item::Alias(a) => Some(a.name.clone()),
            _ => None,
        })
        .collect();
    let mut values = Vec::new();
    declared_values(&all, &mut values);
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false, depth: 0, parens: 0, clauses: Vec::new(), heads: Vec::new(), types, values, misprinted: false, layout: f.layout, comments: Vec::new(), code_line: 0, flat: None, no_break: 0 };
    for (i, item) in f.items.iter().enumerate() {
        if i > 0 {
            p.w("\n");
        }
        p.own_line(0);
        p.item(item);
    }
    // A single-file program's statements, with items among them.
    if let Some(stmts) = &f.script {
        if !f.items.is_empty() {
            p.w("\n");
        }
        for s in stmts {
            p.own_line(0);
            p.stmt(s, 0);
        }
    }
    p.own_line(0);
    Printed { text: p.out, names: p.names, misprinted: p.misprinted, comments: p.comments }
}

/// A type alone, as Rustim.
pub fn ty_text(t: &Type) -> String {
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false, depth: 0, parens: 0, clauses: Vec::new(), heads: Vec::new(), types: Vec::new(), values: Vec::new(), misprinted: false, layout: 0, comments: Vec::new(), code_line: 0, flat: None, no_break: 0 };
    p.ty(t, TyCtx::Top);
    p.out
}

/// The generic parameters of a function (`[a, T: Clone]`) and its `where`
/// clause, as Rustim.
pub fn generics_text(ps: &[GenericParam], preds: &[Pred]) -> (String, String) {
    let mut p = Printer { out: String::new(), names: Vec::new(), in_string: false, depth: 0, parens: 0, clauses: Vec::new(), heads: Vec::new(), types: Vec::new(), values: Vec::new(), misprinted: false, layout: 0, comments: Vec::new(), code_line: 0, flat: None, no_break: 0 };
    p.generics(ps);
    let generics = std::mem::take(&mut p.out);
    p.preds(preds);
    (generics, p.out)
}

struct Printer {
    out: String,
    names: Vec<(usize, String)>,
    in_string: bool,
    /// How many brackets of the code are open in `out`: those of literals
    /// and of the text of format strings do not count.
    depth: isize,
    /// The depth at which each comprehension clause being written began,
    /// innermost last.
    clauses: Vec<isize>,
    /// How many parentheses are open, of those `depth` counts.
    parens: isize,
    /// How many parentheses were open when the head of each `if`, `while`,
    /// `for` or `match` being written began: a trailing closure there
    /// needs parentheses opened inside it, where brackets and braces do
    /// not do (spec 7).
    heads: Vec<isize>,
    /// The types the file defines: types whatever their names look like.
    types: Vec<String>,
    /// The constants and statics the file declares: values whatever their
    /// names look like.
    values: Vec<String>,
    /// See `File`.
    layout: u64,
    /// See `Printed`.
    comments: Vec<String>,
    /// Where the line of code being written starts: a string over several
    /// lines is part of the line it starts on (spec 2).
    code_line: usize,
    /// The indentation of the line being written, while it may be broken
    /// where it goes on (spec 2): a line with no block of its own.
    flat: Option<usize>,
    /// While above zero, the line is not broken: in the condition of an `if
    /// ... then ... else`, where a deeper line inside brackets would open a
    /// block before `then` comes.
    no_break: usize,
    /// See `Printed`.
    misprinted: bool,
}

/// Whether spec 3 reads a name as a type by its spelling: capitalized,
/// or one capital letter, or a primitive.
fn type_by_spelling(n: &str) -> bool {
    let capital = n.starts_with(|c: char| c.is_ascii_uppercase());
    (capital && (n.len() == 1 || n.chars().any(|c| c.is_ascii_lowercase()))) || primitive(n)
}

fn primitive(n: &str) -> bool {
    const PRIMITIVES: &[&str] = &[
        "i8", "i16", "i32", "i64", "i128", "isize", "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64", "bool",
        "char", "str",
    ];
    PRIMITIVES.contains(&n)
}

/// The constants and statics that items declare, in modules too.
fn declared_values(items: &[Item], out: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Value(v) if v.name != "_" => out.push(v.name.clone()),
            Item::Mod(m) => declared_values(&m.items, out),
            Item::Extern(b) => {
                for f in &b.items {
                    if let ForeignKind::Static { .. } = f.kind {
                        out.push(f.name.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

/// A path of a `use`: `::` for an empty first segment, dots after.
fn use_path(segs: &[String]) -> String {
    let mut out = String::new();
    for (i, s) in segs.iter().enumerate() {
        match i {
            0 => {}
            1 if segs[0].is_empty() => out.push_str("::"),
            _ => out.push('.'),
        }
        out.push_str(s);
    }
    out
}

/// Code after the comments that come first in it: they are no tokens
/// (A.1).
fn code_start(text: &str) -> &str {
    let mut t = text.trim_start();
    loop {
        if let Some(rest) = t.strip_prefix("/*") {
            t = rest[rest.find("*/").map_or(rest.len(), |i| i + 2)..].trim_start();
        } else if let Some(rest) = t.strip_prefix("//") {
            t = rest[rest.find('\n').unwrap_or(rest.len())..].trim_start();
        } else {
            return t;
        }
    }
}

/// Code before the comments that end it.
fn code_end(text: &str) -> &str {
    let mut t = text.trim_end();
    while t.ends_with("*/") {
        t = t[..t.rfind("/*").unwrap_or(0)].trim_end();
    }
    t
}

/// The expression in any parentheses written around it.
fn unparen(e: &Expr) -> &Expr {
    match e {
        Expr::Paren(inner) => unparen(inner),
        _ => e,
    }
}

/// Whether spec 3 reads a name as a constant by its spelling: `UPPER_SNAKE`
/// of two characters or more.
fn constant_by_spelling(n: &str) -> bool {
    n.len() > 1
        && n.starts_with(|c: char| c.is_ascii_uppercase())
        && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// A name the generator made: `v12`, `g3`.
fn generated_name(n: &str) -> bool {
    let mut chars = n.chars();
    matches!(chars.next(), Some('v' | 'g')) && n.len() > 1 && chars.all(|c| c.is_ascii_digit())
}

impl Printer {
    /// Write code, counting the brackets it opens and closes.
    fn w(&mut self, s: &str) {
        if let Some(i) = s.rfind('\n') {
            self.code_line = self.out.len() + i + 1;
        }
        for c in s.chars() {
            match c {
                '(' | '[' | '{' => self.depth += 1,
                ')' | ']' | '}' => self.depth -= 1,
                _ => {}
            }
            match c {
                '(' => self.parens += 1,
                ')' => self.parens -= 1,
                _ => {}
            }
        }
        self.out.push_str(s);
    }

    /// Write a literal, or the text of a format string: its brackets are
    /// none of the code's.
    fn raw(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// Whether to lay something out here, once in `n` times, by the layout
    /// seed and the text from the start of the line before: a smaller
    /// program keeps the choices of the lines it keeps.
    fn chance(&self, what: u64, n: u64) -> bool {
        if self.layout == 0 {
            return false;
        }
        let above = self.out.trim_end_matches(|c| c != '\n').trim_end_matches('\n');
        let from = above.rfind('\n').map_or(0, |i| i + 1);
        let mut h = self.layout ^ what.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        for b in self.out[from..].bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01B3);
        }
        h ^= h >> 29;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 32;
        h.is_multiple_of(n)
    }

    /// A new comment, `// k3` or `/* k3 */`, which spec 2 says the Rust
    /// keeps.
    fn comment(&mut self, line: bool) -> String {
        let label = format!("k{}", self.comments.len());
        let text = if line { format!("// {label}") } else { format!("/* {label} */") };
        self.comments.push(label);
        text
    }

    /// The end of a line of code, now and then with a comment.
    fn eol(&mut self) {
        if self.chance(1, 7) {
            let c = self.comment(self.chance(2, 2));
            self.raw(" ");
            self.raw(&c);
        }
        self.w("\n");
    }

    /// Now and then, a comment on a line of its own, indented by `indent`.
    fn own_line(&mut self, indent: usize) {
        if self.chance(3, 9) {
            let c = self.comment(self.chance(4, 2));
            self.indent(indent);
            self.raw(&c);
            self.w("\n");
        }
    }

    /// Now and then, the end of a line that goes on in the next one, which
    /// is indented deeper (spec 2): where the line ends with an operator, or
    /// the next starts with `.`, `and`, `or` or `|>`, and anywhere inside
    /// brackets. Says whether it broke the line.
    fn brk(&mut self, what: u64) -> bool {
        let Some(indent) = self.flat else { return false };
        // A line that ends with `=>` opens the closure's block, and one of
        // only `rust`, maybe with comments after it, opens a block of Rust
        // when a deeper line follows (spec 10).
        let line = &self.out[self.out.rfind('\n').map_or(0, |i| i + 1)..];
        if self.in_string
            || line.trim().is_empty()
            || self.no_break > 0
            || code_end(&self.out).ends_with("=>")
            || code_end(line.trim_start()) == "rust"
            || !self.chance(10 + what, 7)
        {
            return false;
        }
        self.eol();
        self.indent(indent + 4);
        // Now and then a comment starts the line, which goes on all the
        // same: `/* k3 */ .len()` starts with `.` (spec 2).
        if self.chance(40 + what, 5) {
            let c = self.comment(false);
            self.raw(&c);
            self.raw(" ");
        }
        true
    }

    /// An operator that may end a line: ` + `, or ` +` and a break.
    fn trailing_op(&mut self, op: &str, what: u64) {
        self.w(" ");
        self.w(op);
        if !self.brk(what) {
            self.w(" ");
        }
    }

    /// An operator that may start a line: ` and `, or a break and `and `.
    fn leading_op(&mut self, op: &str, what: u64) {
        if !self.brk(what) {
            self.w(" ");
        }
        self.w(op);
        self.w(" ");
    }

    /// Now and then, a comment between two tokens (A.1), in the code of a
    /// format string too.
    fn between(&mut self) {
        if self.chance(5, 13) {
            let c = self.comment(false);
            self.raw(&c);
            self.raw(" ");
        }
    }

    /// The lines of raw Rust after the line that opens their block, which
    /// is indented by `indent` (spec 10): each after the block's
    /// indentation, but a `LEFT` line as it is.
    fn raw_lines(&mut self, lines: Raw, indent: usize) {
        for line in lines {
            if let Some(rest) = line.strip_prefix(LEFT) {
                self.raw(rest);
            } else if !line.is_empty() {
                self.indent(indent + 2);
                self.raw(line);
            }
            self.w("\n");
        }
    }

    /// A macro's path and `!`, and what follows it on the line (spec 9).
    fn macro_call(&mut self, path: &[String], args: &MacroArgs) {
        self.w(&path.join("."));
        self.w("!");
        match args {
            MacroArgs::List { brackets, args, comma } => {
                self.w(if *brackets { "[" } else { "(" });
                self.arguments(args);
                if *comma {
                    self.w(",");
                }
                self.w(if *brackets { "]" } else { ")" });
            }
            MacroArgs::Repeat(x, n) => {
                self.w("[");
                self.expr(x, FREE);
                self.w("; ");
                self.expr(n, FREE);
                self.w("]");
            }
            MacroArgs::Braces(tokens) => {
                self.raw(" { ");
                self.raw(tokens);
                self.raw(" }");
            }
            MacroArgs::Block(_) => {}
        }
    }

    /// A macro call that ends its line, `indent` deep: its indented block
    /// of raw tokens follows it.
    fn macro_line(&mut self, path: &[String], args: &MacroArgs, indent: usize) {
        self.macro_call(path, args);
        self.eol();
        if let MacroArgs::Block(lines) = args {
            self.raw_lines(lines, indent);
        }
    }

    /// Whether what is written next stands in a comprehension's clause, in
    /// no bracket opened inside it, where an `if` after a complete
    /// expression begins the next clause (spec 7).
    fn in_clause(&self) -> bool {
        self.clauses.last() == Some(&self.depth)
    }

    /// An operand that may be left out: the end of a range with `..`, the
    /// value of `return` or `break`. In a clause, one that begins with `if`
    /// would be the next clause, so it goes in parentheses.
    fn optional_operand(&mut self, e: &Expr, ctx: Ctx) {
        if matches!(e, Expr::IfThen(..)) && self.in_clause() {
            self.w("(");
            self.expr(e, FREE);
            self.w(")");
        } else {
            self.expr(e, ctx);
        }
    }

    /// Writes what `print` writes, with `open` and `close` around it if it
    /// starts with `.`, the parameter of a closure shorthand, where a dot
    /// would be read as something else: at the start of a call argument it
    /// begins a closure of its own, and after `..` it makes `...` (spec 7).
    /// A range with no start, `..x`, is none of them.
    fn guard_dot(&mut self, open: &str, close: &str, print: impl FnOnce(&mut Self)) {
        let at = self.out.len();
        print(self);
        let text = code_start(&self.out[at..]);
        if text.starts_with('.') && !text.starts_with("..") {
            self.out.insert_str(at, open);
            for (pos, _) in self.names.iter_mut().filter(|(pos, _)| *pos >= at) {
                *pos += open.len();
            }
            // A line broken in what it printed moves too.
            if self.code_line > at {
                self.code_line += open.len();
            }
            // Neither bracket is counted, so the depth stays right.
            self.raw(close);
        }
    }

    /// The arguments of a call, which a closure in shorthand may be.
    fn arguments(&mut self, args: &[Expr]) {
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.w(",");
                if !self.brk(5) {
                    self.w(" ");
                }
            } else {
                self.brk(6);
            }
            if block_form(a) {
                self.block_element(a);
            } else {
                self.argument(a);
            }
        }
        if !args.is_empty() {
            self.brk(7);
        }
    }

    /// An element written with an indented block inside brackets (spec 2):
    /// the block is deeper than the line its head is on, and what comes
    /// after it starts the next line, as deep as that line.
    fn block_element(&mut self, e: &Expr) {
        let line = &self.out[self.code_line..];
        let indent = line.len() - line.trim_start_matches(' ').len();
        let flat = self.flat.take();
        self.tail(e, indent);
        self.flat = flat;
        self.indent(indent);
    }

    /// An argument of a call: one that starts with the parameter of the
    /// shorthand around, and is no shorthand itself, goes in parentheses. A
    /// comprehension that is the only argument sees to its element.
    fn argument(&mut self, a: &Expr) {
        match a {
            Expr::Shorthand(_) | Expr::Comprehension { bare: true, .. } => self.expr(a, FREE),
            _ => self.guard_dot("(", ")", |p| p.expr(a, FREE)),
        }
    }

    /// The value of `let` in a condition. It ends before `and`, as in Rust,
    /// and `or` there would be as unclear (spec A.7). It may be a range of
    /// such values, and a pipe of one.
    fn let_value(&mut self, e: &Expr, ctx: Ctx) {
        match e {
            Expr::Range { start, end, inclusive } => {
                if let Some(s) = start {
                    self.expr(s, Ctx { min: NOT, follows: true });
                }
                self.w(if *inclusive { "..=" } else { ".." });
                match end {
                    Some(x) if *inclusive => self.expr(x, Ctx { min: NOT, ..ctx }),
                    Some(x) => self.guard_dot(" ", "", |p| p.optional_operand(x, Ctx { min: NOT, ..ctx })),
                    None => {}
                }
            }
            // A closure after the target could not be told from the body
            // of the head (spec 7).
            Expr::Pipe(_, target) if target.closure.is_some() => {
                self.w("(");
                self.expr(e, FREE);
                self.w(")");
            }
            Expr::Pipe(value, target) => {
                let open = matches!(**value, Expr::Range { end: None, .. });
                self.let_value(value, Ctx { follows: !open, ..ctx });
                self.w(" |> ");
                self.pipe_target(target);
            }
            _ => self.expr(e, Ctx { min: NOT, ..ctx }),
        }
    }

    /// The right side of `|>`.
    fn pipe_target(&mut self, t: &PipeTarget) {
        match &t.func {
            PipeFn::Path(segs) => self.expr(&Expr::Path(segs.clone()), Ctx { min: POSTFIX, follows: true }),
            PipeFn::Local(name) => self.name(name),
            PipeFn::Method { recv, name, args_ty } => {
                self.receiver(recv);
                self.w(".");
                self.w(&member(name));
                if !args_ty.is_empty() {
                    // With no call after it, `f[T]` is an index (spec 5).
                    self.w(if t.args.is_some() { "[" } else { "::[" });
                    self.types(args_ty);
                    self.w("]");
                }
            }
            PipeFn::Dbg => self.w("dbg"),
        }
        if let Some(args) = &t.args {
            self.w("(");
            self.arguments(args);
            self.w(")");
        }
        for _ in 0..t.tries {
            self.w("?");
        }
        if let Some(closure) = &t.closure {
            let Expr::Closure { moves, params, ret, body } = &**closure else {
                self.misprinted = true;
                return;
            };
            if t.tries > 0 || t.args.is_none() && !bare_target(t) {
                self.misprinted = true;
            }
            // Its body stays on the line (spec 7).
            self.w(" ");
            self.closure_head(*moves, params, ret.as_ref());
            self.w(" => ");
            self.no_break += 1;
            self.expr(body, FREE);
            self.no_break -= 1;
        }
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
        self.item_in(item, 0);
    }

    /// Attributes, after the indentation of the line of what they belong
    /// to: each on a line of its own, then those on its line.
    fn attrs(&mut self, attrs: &[Attr], indent: usize) {
        for a in attrs {
            self.w(a.rim);
            if a.on_line {
                self.w(" ");
            } else {
                self.w("\n");
                self.indent(indent);
            }
        }
    }

    /// An item whose first line is indented by `indent`, already written.
    fn item_in(&mut self, item: &Item, indent: usize) {
        match item {
            Item::Fixed { rim, .. } => self.w(rim),
            Item::Raw(lines) => {
                self.w("rust");
                self.eol();
                self.raw_lines(lines, indent);
            }
            Item::MacroRules(name, rules) => {
                self.w(&format!("macro_rules! {name}"));
                match rules {
                    MacroRules::Block(lines) => {
                        self.eol();
                        self.raw_lines(lines, indent);
                    }
                    MacroRules::Tree(open, body) => {
                        let close = match open {
                            '(' => ')',
                            '[' => ']',
                            _ => '}',
                        };
                        self.raw(&format!(" {open}{body}{close}\n"));
                    }
                }
            }
            Item::Macro(path, args) => self.macro_line(path, args, indent),
            Item::Inner(a) => {
                self.w(a.rim);
                self.w("\n");
            }
            Item::Extern(b) => {
                self.attrs(&b.attrs, indent);
                if b.is_unsafe {
                    self.w("unsafe ");
                }
                self.w(b.abi);
                self.eol();
                for f in &b.items {
                    self.indent(indent + 2);
                    self.attrs(&f.attrs, indent + 2);
                    self.public(f.public);
                    if let Some(s) = f.safety {
                        self.w(s);
                        self.w(" ");
                    }
                    match &f.kind {
                        ForeignKind::Fn { params, variadic, ret } => {
                            self.w("fn ");
                            self.name(&f.name);
                            self.w("(");
                            for (i, (n, t)) in params.iter().enumerate() {
                                if i > 0 {
                                    self.w(", ");
                                }
                                self.w(&format!("{n}: "));
                                self.ty(t, TyCtx::Top);
                            }
                            if *variadic {
                                self.w(", ...");
                            }
                            self.w(")");
                            if let Some(r) = ret {
                                self.w(" -> ");
                                self.ty(r, TyCtx::Top);
                            }
                        }
                        ForeignKind::Static { mutable, ty } => {
                            self.w(if *mutable { "static mut " } else { "static " });
                            self.name(&f.name);
                            self.w(": ");
                            self.ty(ty, TyCtx::Top);
                        }
                    }
                    self.eol();
                }
            }
            Item::ExternCrate { public, name, rename } => {
                self.public(*public);
                self.w(&format!("extern crate {name}"));
                if let Some(r) = rename {
                    self.w(&format!(" as {r}"));
                }
                self.eol();
            }
            Item::Fn(f) => self.func(f, indent),
            Item::Type(t) => self.type_def(t),
            Item::Trait(t) => self.trait_def(t),
            Item::Impl(i) => self.impl_def(i),
            Item::Value(v) => {
                self.attrs(&v.attrs, indent);
                self.public(v.public);
                self.w(&format!("{} {}: ", v.keyword, v.name));
                self.ty(&v.ty, TyCtx::Top);
                self.w(" = ");
                self.tail(&v.value, indent);
            }
            Item::Test(t) => {
                self.attrs(&t.attrs, indent);
                self.w("test ");
                self.w(&t.rim);
                self.eol();
                self.block(&t.body, indent + 2);
            }
            Item::Mod(m) => {
                self.attrs(&m.attrs, indent);
                self.public(m.public);
                self.w(&format!("mod {}", m.name));
                self.eol();
                for i in &m.items {
                    self.own_line(indent + 2);
                    self.indent(indent + 2);
                    self.item_in(i, indent + 2);
                }
            }
            Item::Use(u) => {
                self.attrs(&u.attrs, indent);
                self.public(u.public);
                self.w("use ");
                self.use_tree(&u.tree);
                self.eol();
            }
            Item::Alias(a) => {
                self.attrs(&a.attrs, indent);
                self.public(a.public);
                self.w(&format!("type {}", a.name));
                self.generics(&a.generics);
                if !a.where_after {
                    self.preds(&a.preds);
                }
                self.w(" = ");
                self.ty(&a.ty, TyCtx::Top);
                if a.where_after {
                    self.preds(&a.preds);
                }
                self.eol();
            }
        }
    }

    fn use_tree(&mut self, t: &UseTree) {
        match t {
            UseTree::Name(segs, rename) => {
                self.w(&use_path(segs));
                if let Some(r) = rename {
                    self.w(&format!(" as {r}"));
                }
            }
            UseTree::Glob(segs) if segs.is_empty() => self.w("*"),
            UseTree::Glob(segs) => self.w(&format!("{}.*", use_path(segs))),
            UseTree::List(segs, trees) => {
                if !segs.is_empty() {
                    self.w(&format!("{}.", use_path(segs)));
                }
                self.w("{");
                for (i, t) in trees.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.use_tree(t);
                }
                self.w("}");
            }
        }
    }

    fn public(&mut self, v: Option<&str>) {
        if let Some(v) = v {
            self.w(v);
            self.w(" ");
        }
    }

    /// A function whose first line is at `indent`, where the caller has
    /// put the cursor.
    fn func(&mut self, f: &Func, indent: usize) {
        self.func_named(f, indent, false);
    }

    /// A function; one named by an operator when `op` says so, whose name
    /// is the operator as it is, `not` too (spec 6).
    fn func_named(&mut self, f: &Func, indent: usize, op: bool) {
        self.attrs(&f.attrs, indent);
        self.public(f.public);
        self.quals(&f.quals);
        self.w("fn ");
        if op {
            self.w(&f.name);
        } else {
            self.name(&f.name);
        }
        self.generics(&f.generics);
        self.w("(");
        if let Some(r) = &f.receiver {
            self.self_param(r);
        }
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 || f.receiver.is_some() {
                self.w(", ");
            }
            self.attrs(&p.attrs, 0);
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
                self.tail(e, indent);
            }
            Body::Block(b) => {
                self.eol();
                self.block(b, indent + 2);
            }
            Body::Decl => self.eol(),
        }
    }

    fn self_param(&mut self, r: &Receiver) {
        match r {
            Receiver::Ref => self.w("self"),
            Receiver::RefMut => self.w("mut self"),
            Receiver::Own => self.w("own self"),
            Receiver::OwnMut => self.w("own mut self"),
            Receiver::RefLife(l, mutable) => self.w(&format!("&{l} {}self", if *mutable { "mut " } else { "" })),
            Receiver::Typed(t) => {
                self.w("self: ");
                self.ty(t, TyCtx::Top);
            }
        }
    }

    fn member(&mut self, m: &Member, indent: usize) {
        self.own_line(indent);
        self.indent(indent);
        match m {
            Member::Fn(f) => self.func(f, indent),
            Member::Op(f) => self.func_named(f, indent, true),
            Member::Raw(lines) => {
                self.w("rust");
                self.eol();
                self.raw_lines(lines, indent);
            }
            Member::Macro(path, args) => self.macro_line(path, args, indent),
            Member::Const { public, name, ty, value } => {
                self.public(*public);
                self.w(&format!("const {name}: "));
                self.ty(ty, TyCtx::Top);
                match value {
                    Some(e) => {
                        self.w(" = ");
                        self.tail(e, indent);
                    }
                    None => self.eol(),
                }
            }
            Member::Type { name, bounds, value } => {
                self.w(&format!("type {name}"));
                if !bounds.is_empty() {
                    self.w(": ");
                    self.bounds(bounds);
                }
                if let Some(t) = value {
                    self.w(" = ");
                    self.ty(t, TyCtx::Top);
                }
                self.eol();
            }
        }
    }

    fn field(&mut self, f: &Field) {
        self.public(f.public);
        self.w(&ident(&f.name));
        self.w(": ");
        self.ty(&f.ty, TyCtx::Top);
    }

    /// A struct, an enum or a union, its body in the order of spec 6:
    /// fields or variants, functions and constants, nested impls.
    fn type_def(&mut self, t: &TypeDef) {
        self.attrs(&t.docs, 0);
        for a in t.attrs.iter().chain(&t.cfg) {
            self.w(a);
            self.eol();
        }
        self.public(t.public);
        self.w(match &t.shape {
            Shape::Enum(_) => "enum ",
            Shape::Union(_) => "union ",
            _ => "struct ",
        });
        self.w(&t.name);
        self.generics(&t.generics);
        if let Shape::Tuple(fields) = &t.shape {
            self.w("(");
            for (i, (v, ty)) in fields.iter().enumerate() {
                if i > 0 {
                    self.w(", ");
                }
                self.public(*v);
                self.ty(ty, TyCtx::Top);
            }
            self.w(")");
        }
        self.preds(&t.preds);
        if let Shape::Braces = t.shape {
            self.w(" {}");
        }
        self.eol();
        let mut lines = 0;
        match &t.shape {
            Shape::Fields(fs) | Shape::Union(fs) => {
                for f in fs {
                    self.indent(2);
                    self.attrs(&f.attrs, 2);
                    self.field(f);
                    self.eol();
                    lines += 1;
                }
            }
            Shape::Enum(vs) => {
                for v in vs {
                    self.indent(2);
                    self.attrs(&v.attrs, 2);
                    self.w(&v.name);
                    match &v.shape {
                        VariantShape::Unit => {}
                        VariantShape::Tuple(ts) => {
                            self.w("(");
                            self.types(ts);
                            self.w(")");
                        }
                        // A field with a line of its own above it, a doc
                        // comment, puts each field on a line (spec 6).
                        VariantShape::Fields(fs) if fs.iter().any(|f| f.attrs.iter().any(|a| !a.on_line)) => {
                            self.w(" {");
                            self.eol();
                            for (i, f) in fs.iter().enumerate() {
                                self.indent(4);
                                self.attrs(&f.attrs, 4);
                                self.field(f);
                                if i + 1 < fs.len() {
                                    self.w(",");
                                }
                                self.eol();
                            }
                            self.indent(2);
                            self.w("}");
                        }
                        VariantShape::Fields(fs) => {
                            self.w(" { ");
                            for (i, f) in fs.iter().enumerate() {
                                if i > 0 {
                                    self.w(", ");
                                }
                                self.attrs(&f.attrs, 0);
                                self.field(f);
                            }
                            self.w(if fs.is_empty() { "}" } else { " }" });
                        }
                    }
                    if let Some(v) = &v.value {
                        self.w(&format!(" = {v}"));
                    }
                    self.eol();
                    lines += 1;
                }
            }
            _ => {}
        }
        for m in &t.members {
            if lines > 0 && std::ptr::eq(m, &t.members[0]) {
                self.w("\n");
            }
            self.member(m, 2);
            lines += 1;
        }
        for i in &t.impls {
            if lines > 0 {
                self.w("\n");
            }
            if let Some(d) = i.doc {
                self.w(&format!("  /// {d}\n"));
            }
            self.indent(2);
            if i.is_unsafe {
                self.w("unsafe ");
            }
            self.w("impl");
            self.generics(&i.generics);
            self.w(" ");
            self.trait_ref(&i.trait_ref);
            self.preds(&i.preds);
            self.eol();
            for m in &i.members {
                self.member(m, 4);
            }
            lines += 1;
        }
    }

    fn trait_def(&mut self, t: &TraitDef) {
        self.attrs(&t.attrs, 0);
        self.public(t.public);
        if t.is_unsafe {
            self.w("unsafe ");
        }
        self.w(&format!("trait {}", t.name));
        self.generics(&t.generics);
        if !t.supers.is_empty() {
            self.w(": ");
            self.bounds(&t.supers);
        }
        if let Some(ty) = &t.for_ty {
            self.w(" for ");
            self.ty(ty, TyCtx::Top);
        }
        self.preds(&t.preds);
        self.eol();
        for m in &t.members {
            self.member(m, 2);
        }
    }

    fn impl_def(&mut self, i: &ImplDef) {
        self.attrs(&i.attrs, 0);
        if i.is_unsafe {
            self.w("unsafe ");
        }
        self.w("impl");
        self.generics(&i.generics);
        self.w(" ");
        if let Some(tr) = &i.trait_ref {
            self.trait_ref(tr);
            self.w(" for ");
        }
        self.ty(&i.self_ty, TyCtx::Top);
        self.preds(&i.preds);
        self.eol();
        for m in &i.members {
            self.member(m, 2);
        }
    }

    fn block(&mut self, b: &Block, indent: usize) {
        for s in &b.stmts {
            self.own_line(indent);
            self.stmt(s, indent);
        }
        self.own_line(indent);
    }

    fn stmt(&mut self, s: &Stmt, indent: usize) {
        self.indent(indent);
        match s {
            Stmt::Let { attrs, pat, ty, init, els } => {
                self.attrs(attrs, indent);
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
                        self.w(" else");
                        self.eol();
                        self.block(b, indent + 2);
                    }
                    (Some(e), None) if !block_form(e) => {
                        let was = self.flat.replace(indent);
                        self.trailing_op("=", 0);
                        self.flat = was;
                        self.tail(e, indent);
                    }
                    (Some(e), None) => {
                        self.w(" = ");
                        self.tail(e, indent);
                    }
                    (None, _) => self.eol(),
                }
            }
            Stmt::Expr(e) => {
                // A line that starts with `.` continues the one before it,
                // and a statement that starts with `const` and goes on
                // declares a constant (spec 7).
                if matches!(e, Expr::Range { start: None, .. } | Expr::ConstLine(_)) {
                    self.w("(");
                    self.expr(e, FREE);
                    self.w(")");
                    self.eol();
                } else {
                    self.tail(e, indent);
                }
            }
            Stmt::Raw(lines) => {
                self.w("rust");
                self.eol();
                self.raw_lines(lines, indent);
            }
            Stmt::Discard(e) => {
                self.w("_ = ");
                self.tail(e, indent);
            }
            Stmt::Unit => {
                self.w("()");
                self.eol();
            }
            Stmt::Item(item) => self.item_in(item, indent),
        }
    }

    /// An expression that ends its line, which may open a block. `indent`
    /// is that of the line it is on.
    fn tail(&mut self, e: &Expr, indent: usize) {
        match e {
            Expr::If(c, then, els) => {
                self.w("if ");
                self.head(|p| p.cond(c, false));
                self.eol();
                self.block(then, indent + 2);
                let mut els = els.as_ref();
                while let Some(e) = els {
                    self.indent(indent);
                    match e {
                        Else::Block(b) => {
                            self.w("else");
                            self.eol();
                            self.block(b, indent + 2);
                            els = None;
                        }
                        Else::If(c, b, more) => {
                            self.w("else if ");
                            self.head(|p| p.cond(c, false));
                            self.eol();
                            self.block(b, indent + 2);
                            els = more.as_deref();
                        }
                    }
                }
            }
            Expr::Match(x, arms) => {
                self.w("match ");
                self.head(|p| p.expr(x, FREE));
                self.eol();
                for arm in arms {
                    self.own_line(indent + 2);
                    self.indent(indent + 2);
                    self.attrs(&arm.attrs, indent + 2);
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
                            self.w(" ->");
                            self.eol();
                            self.block(b, indent + 4);
                        }
                    }
                }
            }
            Expr::While { label, cond, body } => {
                self.label(label);
                self.w("while ");
                self.head(|p| p.cond(cond, false));
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::For { label, pat, iter, body } => {
                self.label(label);
                self.w("for ");
                self.pat(pat);
                self.w(" in ");
                self.head(|p| p.expr(iter, FREE));
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::Loop { label, body } => {
                self.label(label);
                self.w("loop");
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::Do { label, body } => {
                self.label(label);
                self.w("do");
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::Unsafe(b) => {
                self.w("unsafe");
                self.eol();
                self.block(b, indent + 2);
            }
            Expr::Async { moves, body } => {
                self.w(if *moves { "async move" } else { "async" });
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::ConstBlock(b) => {
                self.w("const");
                self.eol();
                self.block(b, indent + 2);
            }
            Expr::ClosureBlock { moves, params, ret, body } => {
                self.closure_head(*moves, params, ret.as_ref());
                self.w(" =>");
                self.eol();
                self.block(body, indent + 2);
            }
            Expr::Trailing { call, bare } if block_form(e) => self.trailing(call, *bare, Some(indent)),
            Expr::Macro(path, args) => self.macro_line(path, args, indent),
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
                let was = self.flat.replace(indent);
                self.expr(e, FREE);
                self.flat = was;
                self.eol();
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
                            self.let_value(e, ctx);
                        }
                    }
                }
            }
        }
    }

    /// The head of an `if`, a `while`, a `for` or a `match`.
    fn head(&mut self, print: impl FnOnce(&mut Self)) {
        self.heads.push(self.parens);
        print(self);
        self.heads.pop();
    }

    /// A call with its closure after it (spec 7): after the parentheses,
    /// or after the function's name when `bare` asks for it and nothing
    /// else is passed, the function is a name, and the closure starts with
    /// a name, `_` or `move`. `indent` is that of the line, for a closure
    /// with a block.
    fn trailing(&mut self, call: &Expr, bare: bool, indent: Option<usize>) {
        let Some(closure) = trailing_closure(call) else {
            self.misprinted = true;
            return self.expr(call, FREE);
        };
        let (rest, named) = match call {
            Expr::Call(f, args) => {
                match &**f {
                    Expr::Index(x, i) => self.index(x, i, true),
                    _ => self.expr(f, Ctx { min: POSTFIX, follows: true }),
                }
                let named = match &**f {
                    Expr::Local(_) => true,
                    Expr::Path(segs) => segs.iter().all(|s| s.args.is_empty()),
                    _ => false,
                };
                (&args[..args.len() - 1], named)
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
                (&args[..args.len() - 1], args_ty.is_empty())
            }
            _ => unreachable!("a trailing closure is that of a call"),
        };
        let (moves, params, ret) = match closure {
            Expr::Closure { moves, params, ret, .. } | Expr::ClosureBlock { moves, params, ret, .. } => (*moves, params, ret.as_ref()),
            _ => unreachable!("trailing_closure finds closures"),
        };
        if bare && rest.is_empty() && named && (moves || bare_params(params, ret)) {
            self.w(" ");
        } else {
            self.w("(");
            self.arguments(rest);
            self.w(") ");
        }
        self.closure_head(moves, params, ret);
        match (closure, indent) {
            // Its body stays on the line (spec 7).
            (Expr::Closure { body, .. }, _) => {
                self.w(" => ");
                self.no_break += 1;
                self.expr(body, FREE);
                self.no_break -= 1;
            }
            (Expr::ClosureBlock { body, .. }, Some(indent)) => {
                self.w(" =>");
                self.eol();
                self.block(body, indent + 2);
            }
            _ => panic!("a block in the middle of a line: {call:?}"),
        }
    }

    fn closure_head(&mut self, moves: bool, params: &[(Pat, Option<Type>)], ret: Option<&Type>) {
        if moves {
            self.w("move ");
        }
        if bare_params(params, ret) {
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
                self.w(",");
                if !self.brk(5) {
                    self.w(" ");
                }
            } else {
                self.brk(6);
            }
            if block_form(a) {
                self.block_element(a);
            } else {
                self.expr(a, FREE);
            }
        }
    }

    fn is_type(&self, n: &str) -> bool {
        (self.types.iter().any(|t| t == n) || type_by_spelling(n)) && !self.values.iter().any(|v| v == n)
    }

    /// Whether spec 3 reads a path as a value: a member follows a type
    /// name, or it names a constant, or it is `None`. Otherwise a dot after
    /// it would go on with the path.
    fn path_value(&self, segs: &[Seg]) -> bool {
        let mut after_type = false;
        for (i, s) in segs.iter().enumerate() {
            if after_type
                || (constant_by_spelling(&s.name) && !self.types.contains(&s.name))
                || self.values.contains(&s.name)
                || s.name == "None"
            {
                return true;
            }
            // A primitive's name after a module is a module: `std.f64`.
            after_type = self.is_type(&s.name) && !(i > 0 && primitive(&s.name));
        }
        false
    }

    /// Whether the path goes on after a dot: see `path_value`.
    fn unfinished(&self, e: &Expr) -> bool {
        matches!(e, Expr::Path(segs) if !self.path_value(segs))
    }

    /// What goes before `.`: see `bare_number`, and a path that is not yet
    /// a value, such as a unit struct: `(Marker).0`. A cast of one is
    /// written `((Marker) as u8).f()`, since spec 7 reads `(Marker as
    /// u8).f()` as a path, `<Marker as u8>::f()`.
    fn receiver(&mut self, e: &Expr) {
        if bare_number(e) || self.unfinished(e) {
            self.w("(");
            self.expr(e, FREE);
            self.w(")");
        } else if let Expr::Cast(x, t) = unparen(e)
            && self.unfinished(x)
        {
            self.w("((");
            self.expr(x, FREE);
            self.w(") as ");
            self.ty(t, TyCtx::NoResult);
            self.w(")");
        } else {
            self.expr(e, Ctx { min: POSTFIX, follows: true });
        }
    }

    fn expr(&mut self, e: &Expr, ctx: Ctx) {
        self.between();
        if prec(e) < ctx.min || (ctx.follows && right_open(e)) {
            self.w("(");
            self.expr(e, FREE);
            self.w(")");
            return;
        }
        match e {
            Expr::Lit(l) => self.lit(l),
            Expr::Macro(path, args) => {
                if matches!(args, MacroArgs::Block(_)) {
                    self.misprinted = true;
                }
                self.macro_call(path, args);
            }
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
                        self.w(if s.turbofish { "::[" } else { "[" });
                        self.types(&s.args);
                        self.w("]");
                    }
                }
            }
            Expr::Paren(inner) if block_form(inner) => {
                self.w("(");
                self.block_element(inner);
                self.w(")");
            }
            Expr::Paren(inner) => {
                self.w("(");
                self.expr(inner, FREE);
                self.w(")");
            }
            Expr::Attributed(a, x) => {
                self.w(a.rim);
                self.w(" ");
                // A trailing call, a pipe into one and a `match` with no
                // arms go in parentheses there, always: in a head they are
                // needed, and the Rust keeps them (`one_term`).
                if !one_term(x) && matches!(**x, Expr::Trailing { .. } | Expr::Pipe(..) | Expr::MatchNone(_)) {
                    self.w("(");
                    self.expr(x, FREE);
                    self.w(")");
                } else {
                    self.expr(x, ctx);
                }
            }
            Expr::Unary(op, x) => {
                let (text, min) = match op {
                    UnOp::Neg => ("-", PREFIX),
                    UnOp::Deref => ("*", PREFIX),
                    UnOp::Not => ("not", NOT),
                };
                self.w(text);
                // `not` may end a line.
                if text == "not" && !self.brk(8) {
                    self.w(" ");
                }
                self.expr(x, Ctx { min, follows: ctx.follows });
            }
            Expr::Ref { raw, mutable, expr } => {
                self.w(match (raw, mutable) {
                    (true, true) => "&raw mut ",
                    (true, false) => "&raw const ",
                    (false, true) => "&mut ",
                    (false, false) => "&",
                });
                self.expr(expr, Ctx { min: PREFIX, follows: ctx.follows });
            }
            Expr::Binary(op, a, b) => {
                let p = binprec(*op);
                self.expr(a, Ctx { min: p, follows: true });
                let text = binop(*op);
                // `and` and `or` may start a line; any operator may end one.
                if matches!(text, "and" | "or") && self.chance(20, 2) {
                    self.leading_op(text, 1);
                } else {
                    self.trailing_op(text, 1);
                }
                self.expr(b, Ctx { min: p + 1, follows: ctx.follows });
            }
            Expr::Cast(x, t) => {
                self.expr(x, Ctx { min: AS, follows: true });
                self.trailing_op("as", 2);
                self.ty(t, TyCtx::NoResult);
            }
            Expr::Range { start, end, inclusive } => {
                if let Some(s) = start {
                    self.expr(s, Ctx { min: RANGE + 1, follows: true });
                }
                self.w(if *inclusive { "..=" } else { ".." });
                match end {
                    Some(x) if *inclusive => self.expr(x, Ctx { min: RANGE + 1, follows: ctx.follows }),
                    Some(x) => {
                        self.guard_dot(" ", "", |p| p.optional_operand(x, Ctx { min: RANGE + 1, follows: ctx.follows }))
                    }
                    None => {}
                }
            }
            Expr::Assign(a, b) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.trailing_op("=", 0);
                self.expr(b, Ctx { min: ASSIGN, follows: ctx.follows });
            }
            Expr::Compound(op, a, b) => {
                self.expr(a, Ctx { min: CLOSURE + 1, follows: true });
                self.trailing_op(&format!("{}=", super::rust::binop(*op)), 0);
                self.expr(b, Ctx { min: ASSIGN, follows: ctx.follows });
            }
            Expr::Call(f, args) => {
                match &**f {
                    Expr::Index(x, i) => self.index(x, i, true),
                    _ => self.expr(f, Ctx { min: POSTFIX, follows: true }),
                }
                self.w("(");
                self.arguments(args);
                self.w(")");
            }
            Expr::Method { recv, name, args_ty, args } => {
                self.receiver(recv);
                self.brk(3);
                self.w(".");
                self.w(&member(name));
                if !args_ty.is_empty() {
                    self.w("[");
                    self.types(args_ty);
                    self.w("]");
                }
                self.w("(");
                self.arguments(args);
                self.w(")");
            }
            Expr::Field(x, n) => {
                self.receiver(x);
                self.brk(3);
                self.w(".");
                self.w(&member(n));
            }
            Expr::TupleField(x, i) => {
                self.receiver(x);
                self.brk(3);
                self.w(&format!(".{i}"));
            }
            Expr::Index(x, i) => self.index(x, i, false),
            Expr::Try(x) => {
                self.expr(x, Ctx { min: POSTFIX, follows: true });
                self.w("?");
            }
            Expr::Await(x) => {
                self.receiver(x);
                self.brk(3);
                self.w(".await");
            }
            Expr::ConstLine(x) => {
                self.w("const ");
                self.expr(x, FREE);
            }
            // After a path, `{}` is a struct literal unless it ends the
            // head and no arms follow (spec 7), so such a `match` goes in
            // parentheses where more of the line follows it, or in a head.
            Expr::MatchNone(x) => {
                let wrap = ctx.follows || self.heads.last() == Some(&self.parens);
                if wrap {
                    self.w("(");
                    self.parens += 1;
                }
                self.w("match ");
                self.head(|p| p.expr(x, Ctx { min: LOWEST, follows: true }));
                self.w(" {}");
                if wrap {
                    self.parens -= 1;
                    self.w(")");
                }
            }
            Expr::Pipe(value, target) => {
                // A closure after the target could not be told from the
                // body of a head (spec 7).
                let head = target.closure.is_some() && self.heads.last() == Some(&self.parens);
                if head {
                    self.w("(");
                }
                // A range with no end may stand before `|>`, which cannot
                // start one.
                let open = matches!(**value, Expr::Range { end: None, .. });
                self.expr(value, Ctx { min: PIPE, follows: !open });
                if self.chance(21, 2) {
                    self.leading_op("|>", 4);
                } else {
                    self.trailing_op("|>", 4);
                }
                self.pipe_target(target);
                if head {
                    self.w(")");
                }
            }
            Expr::Closure { moves, params, ret, body } => {
                self.closure_head(*moves, params, ret.as_ref());
                self.w(" => ");
                self.expr(body, FREE);
            }
            // In a head, the closure's block could not be told from the
            // body; inside parentheses it can, though not inside brackets
            // or braces alone.
            Expr::Trailing { call, bare } => {
                let head = self.heads.last() == Some(&self.parens);
                if head {
                    self.w("(");
                }
                self.trailing(call, *bare, None);
                if head {
                    self.w(")");
                }
            }
            // The dot is the member's after it.
            Expr::It => {}
            Expr::Shorthand(body) => {
                let at = self.out.len();
                self.expr(body, FREE);
                let text = code_start(&self.out[at..]);
                if !text.starts_with('.') || text.starts_with("..") {
                    self.misprinted = true;
                }
            }
            Expr::IfThen(c, a, b) => {
                self.w("if ");
                self.no_break += 1;
                self.head(|p| p.cond(c, true));
                self.no_break -= 1;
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
                    self.optional_operand(v, FREE);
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
                    self.optional_operand(v, FREE);
                }
            }
            Expr::Struct { path, fields, base } => {
                self.dotted(path);
                self.w(" { ");
                // Whether the last value ended with a block: the next field
                // needs no comma then (spec 2), and the line is new.
                let mut block = false;
                for (i, FieldInit { attr, name, value }) in fields.iter().enumerate() {
                    if i > 0 && !(block && self.chance(30, 2)) {
                        self.w(", ");
                    }
                    block = value.as_ref().is_some_and(block_form);
                    if let Some(a) = attr {
                        self.w(a.rim);
                        self.w(" ");
                    }
                    match value {
                        Some(v) => {
                            self.w(&ident(name));
                            self.w(": ");
                            if block {
                                self.block_element(v);
                            } else {
                                self.expr(v, FREE);
                            }
                        }
                        None => self.name(name),
                    }
                }
                if let Some(b) = base {
                    if !fields.is_empty() {
                        self.w(", ");
                    }
                    block = false;
                    // `....` would be `...` and `.`.
                    self.w("..");
                    self.guard_dot(" ", "", |p| p.expr(b, Ctx { min: RANGE + 1, follows: false }));
                }
                self.w(if block { "}" } else { " }" });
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
                self.arguments(items);
                self.w(")");
            }
            Expr::Builtin(name, args) => {
                self.w(name);
                self.w("(");
                self.arguments(args);
                self.w(")");
            }
            Expr::Comprehension { eager, moves, bare, element, clauses } => {
                let open = if *eager {
                    "vec("
                } else if *bare {
                    ""
                } else {
                    "("
                };
                self.w(open);
                if *moves {
                    self.w("move ");
                }
                // After `move`, `x => y` would be a closure that moves.
                let closure = *moves && matches!(**element, Expr::Closure { .. });
                // `for` and `if` after a complete expression begin the next
                // clause (spec 7): nothing follows the element, an iterable
                // or a condition on the line.
                let ctx = Ctx { min: if closure { POSTFIX } else { LOWEST }, follows: false };
                // After `move`, the element does not start the argument.
                if (*eager || *bare) && !*moves {
                    self.guard_dot("(", ")", |p| p.expr(element, ctx));
                } else {
                    self.expr(element, ctx);
                }
                for clause in clauses {
                    match clause {
                        Clause::For(p, iter) => {
                            self.w(" for ");
                            self.pat(p);
                            self.w(" in ");
                            self.clauses.push(self.depth);
                            self.expr(iter, FREE);
                            self.clauses.pop();
                        }
                        Clause::If(c) => {
                            self.w(" if ");
                            self.clauses.push(self.depth);
                            self.cond(c, false);
                            self.clauses.pop();
                        }
                    }
                }
                if !open.is_empty() {
                    self.w(")");
                }
            }
            Expr::AssertEq(a, b) => {
                self.w("assert_eq(");
                self.argument(a);
                self.w(", ");
                self.argument(b);
                self.w(")");
            }
            // The value of `matches` is no argument that a dot makes a
            // closure (spec 7).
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
            | Expr::Async { .. }
            | Expr::ConstBlock(_)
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
        if name.is_some_and(|n| self.is_type(n) || called) {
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
        self.raw("\"");
        for piece in &f.pieces {
            match piece {
                // A newline is `\n`, or now and then a line break, though
                // not in the code in braces, which is on one line (spec 9).
                Piece::Text(t) => {
                    for c in t.chars() {
                        if c == '\n' && !self.in_string && self.chance(31, 2) {
                            self.raw("\n");
                        } else {
                            self.raw(&super::rust::escape_format(&c.to_string()));
                        }
                    }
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
                        self.raw(":");
                        self.raw(spec);
                    }
                    self.w("}");
                }
            }
        }
        self.raw("\"");
        for a in &f.args {
            self.w(", ");
            self.argument(a);
        }
        // `name = .x` starts with the name.
        for (n, e) in &f.named {
            self.w(&format!(", {n} = "));
            self.expr(e, FREE);
        }
    }

    fn placeholder(&mut self, arg: &str, spec: &str) {
        self.raw("{");
        self.raw(arg);
        if !spec.is_empty() {
            self.raw(":");
            self.raw(spec);
        }
        self.raw("}");
    }

    fn lit(&mut self, l: &Lit) {
        match l {
            Lit::Text(t) => self.raw(t),
            Lit::Bool(b) => self.w(if *b { "true" } else { "false" }),
        }
    }

    fn dotted(&mut self, path: &[String]) {
        // `::std.cmp.Ordering`: from a crate.
        let path = match path.split_first() {
            Some((first, rest)) if first.is_empty() => {
                self.w("::");
                rest
            }
            _ => path,
        };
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
                GenericParam::Type(n, bounds, default) => {
                    self.w(n);
                    if !bounds.is_empty() {
                        self.w(": ");
                        self.bounds(bounds);
                    }
                    if let Some(t) = default {
                        self.w(" = ");
                        self.ty(t, TyCtx::Top);
                    }
                }
                GenericParam::Const(n, t, default) => {
                    self.w(&format!("const {n}: "));
                    self.ty(t, TyCtx::Top);
                    if let Some(v) = default {
                        self.w(&format!(" = {v}"));
                    }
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
        self.between();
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
        self.between();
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
                for (i, f) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.attrs(&f.attrs, 0);
                    match &f.pat {
                        Some(p) => {
                            self.w(&ident(&f.name));
                            self.w(": ");
                            self.pat(p);
                        }
                        None => {
                            if f.by_ref {
                                self.w("ref ");
                            }
                            if f.mutable {
                                self.w("mut ");
                            }
                            self.name(&f.name);
                        }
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
                    self.range_end(s);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(e) = end {
                    self.range_end(e);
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

    fn range_end(&mut self, e: &RangeEnd) {
        match e {
            RangeEnd::Lit(t) => self.w(t),
            RangeEnd::Path(p) => self.dotted(p),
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
