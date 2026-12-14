//! Makes programs at random, from a seed.
//!
//! The generator keeps track of what each name is (a local, a module, a
//! type, a constant, a label), because spec 3 decides from that how a
//! chain of dots is read. It makes only programs that the spec says are
//! valid Rustim, and gives every name a spelling the rules of spec 3 read
//! the intended way. The programs need not type-check: nothing here is
//! compiled by rustc.

mod attrs;
mod externs;
mod items;
mod modules;
mod raw;
mod scripts;
mod tests;
mod types;

use super::ast::*;
use super::random::Random;
use attrs::Place;

/// What `Self` is where the code is made.
#[derive(Clone)]
enum SelfTy {
    /// In the body of a type the file defines, or in an impl of one.
    Def(Box<TypeDef>),
    /// In a trait, with the names of its associated types.
    Trait(Vec<String>),
}

/// The declarations that the generated functions refer to.
pub const PRELUDE: &[(&str, &str)] = &[
    (
        "mod m0\n  pub fn f0(a: i32) -> i32 = a\n  pub const LIMIT_0: i32 = 3\n  pub struct Unit0\n  pub mod inner\n    pub fn f1() -> i32 = 1\n",
        "mod m0 { pub fn f0(a: i32) -> i32 { a } pub const LIMIT_0: i32 = 3; pub struct Unit0; pub mod inner { pub fn f1() -> i32 { 1 } } }",
    ),
    (
        "@derive(Clone, Copy)\nstruct Point\n  x: i32\n  y: i32\n",
        "#[derive(Clone, Copy)] struct Point { x: i32, y: i32 }",
    ),
    (
        "enum Shape\n  Circle(f64)\n  Rect { w: f64, h: f64 }\n  Empty\n",
        "enum Shape { Circle(f64), Rect { w: f64, h: f64 }, Empty }",
    ),
    ("const LIMIT: usize = 10\n", "const LIMIT: usize = 10;"),
    ("static TABLE: [u8; 4] = [1, 2, 3, 4]\n", "static TABLE: [u8; 4] = [1, 2, 3, 4];"),
    ("fn helper(a: i32, b: i32) -> i32 = a + b\n", "fn helper(a: i32, b: i32) -> i32 { a + b }"),
    (
        "struct Grid[T, const N: usize]\n  cells: [T; N]\n",
        "struct Grid<T, const N: usize> { cells: [T; N] }",
    ),
    ("struct Wrap[a, T]\n  r: &a T\n", "struct Wrap<'a, T> { r: &'a T }"),
];

/// Names that take a rule of their own: Rustim's reserved words, Rust's
/// reserved words, words that are keywords only in some places, a module
/// and a function of the prelude, and names the translator uses for itself.
const TRICKY: &[&str] = &[
    "then", "and", "or", "not", "do", "gen", "try", "yield", "box", "final", "macro", "priv", "own", "test", "rust",
    "union", "safe", "raw", "m0", "helper", "it", "out", "iter", "dbg", "todo", "matches",
];

const INTEGERS: &[&str] =
    &["0", "1", "2", "7", "42", "1_000", "0xff", "0o17", "0b1010", "7u8", "300i64", "5usize", "9_u32"];
const FLOATS: &[&str] = &["1.5", "2.0", "1e9", "2.5e-3", "3.0f32", "0.5_f64"];
const CHARS: &[&str] = &["'a'", "'\\n'", "'\\u{1F600}'", "b'a'", "'\\''", "'\"'", "'{'", "'é'"];
/// Literals of patterns besides numbers and strings.
const PAT_LITERALS: &[&str] = &["'a'", "'\\n'", "b'a'", "b\"ab\"", "\"\"", "'é'"];
const STRINGS: &[&str] = &[
    "\"text\"",
    "\"\"",
    "\"with {braces} and {{doubled}}\"",
    "\"tab\\tnewline\\n\"",
    "\"quote \\\" inside\"",
    "\"back\\\\slash\"",
    "r\"raw {x} \\d\"",
    "r#\"raw \"quoted\" {y}\"#",
    "b\"bytes\"",
    "c\"cstr\"",
    "\"é名😀\"",
    "\"// not a comment\"",
    // Words the translation would take for names of its own (spec 7).
    "\"out, out2 and iter\"",
    "\"it and it2\"",
    "\"a\\u{1F600}b\"",
    // Over several lines, which are text and no lines of code (spec 2).
    "\"first\n  second\"",
    "\"looks like code\n.x and y\n// no comment\nmatch z\"",
    "\"ends with a newline\n\"",
    "\"deep\n            last line\"",
    "\"trailing spaces   \nkept\"",
    "\"a line \\\n      joined\"",
    "r\"raw\n    lines\"",
    "b\"bytes\nover lines\"",
    "c\"a C string\n  over lines\"",
];
/// Fields of the parameter of a closure shorthand: Rustim's words, plain
/// after a dot; Rust's, which are raw there; and `do` and the keywords of
/// both, raw in both.
const IT_FIELDS: &[&str] =
    &["x", "y", "name", "len", "then", "and", "or", "not", "gen", "try", "do", "match", "type", "ref"];
const SPECS: &[&str] = &["", "", "", "?", ">5", "<3", "^7", "#?", "x", "08.3", "+", "e"];

/// What a `break` or a `continue` can reach.
struct Breakable {
    label: Option<String>,
    /// `loop`, or a labeled `do`: a `break` there may carry a value.
    takes_value: bool,
    /// A loop, which `continue` can go to the start of.
    is_loop: bool,
}

pub struct Gen {
    r: Random,
    next_name: usize,
    next_label: usize,
    scopes: Vec<Vec<String>>,
    /// The loops and labeled blocks around, innermost last; `None` marks
    /// the body of a closure, which a `break` cannot leave.
    breakables: Vec<Option<Breakable>>,
    returns: bool,
    /// Whether a `return` may stand here: in a body, not in a constant's
    /// value, nor in a lazy comprehension (spec 7).
    can_return: bool,
    /// In a lazy comprehension, outside the closures in it: no `?` there.
    in_lazy: bool,
    /// How many format strings the code being made is inside.
    strings: usize,
    /// The lifetimes that parameter lists around declared, innermost last.
    lifetimes: Vec<String>,
    /// The type parameters and const parameters of the item being made.
    ty_params: Vec<String>,
    const_params: Vec<String>,
    /// The types the file defines, before the code being made.
    types: Vec<TypeDef>,
    /// The trait the file defines, if any.
    traits: Vec<TraitDef>,
    self_ty: Option<SelfTy>,
    next_fn: usize,
    next_type: usize,
    /// The constants and statics the file declares, whatever their names.
    values: Vec<String>,
    /// The type aliases the file declares, with their parameters.
    aliases: Vec<(String, Vec<GenericParam>)>,
    next_mod: usize,
    /// The module whose items are being made, from the crate's root.
    mod_path: Vec<String>,
    /// The functions of modules made so far, from the crate's root, with
    /// how many parameters they take.
    mod_fns: Vec<(Vec<String>, usize)>,
    /// The constants and statics of modules made so far.
    mod_values: Vec<Vec<String>>,
    /// Builtin macros' names that a function takes over where the code is
    /// made (spec 9), with how many arguments it takes: in the whole file,
    /// then in the blocks around.
    imports: Vec<(String, usize)>,
    /// A `use` at the top of the file that gives a function a builtin's
    /// name, and a function a module defines under one, still to be made.
    pending_use: Option<(Vec<String>, String)>,
    pending_fn: Option<String>,
    /// A builtin's name that a function an `extern` block declares takes.
    pending_extern: Option<String>,
    /// Whether the code is that of a function declared in a block.
    in_block_fn: bool,
    /// How many closures in shorthand the code being made is inside: a
    /// value there may be a member of the innermost one's parameter.
    shorthands: usize,
    /// The type whose body or `impl` block is being made, as written there.
    own_ty: Option<Type>,
    /// In an operator implemented for a reference, where `Self` would mean
    /// the reference: the code names the type instead (spec 6).
    not_self: bool,
}

/// The signature of a function to make.
enum Sig {
    /// Any, a method's if `method` says so.
    Any { method: bool },
    /// An operator function's, with the receiver chosen already (spec 6).
    Op(Op, Receiver),
}

/// What an operator function defines.
#[derive(Clone, Copy)]
enum Op {
    /// `+`, `<<`, and the other symbols of `OPERATORS`.
    Binary(&'static str),
    /// `+=` and the rest: the symbol before the `=`.
    Assign(&'static str),
    /// `-` with no parameter, or `not`.
    Unary(&'static str),
    /// `[]`.
    Index,
    /// `==`.
    Eq,
}

/// A trailing call as the call it stands for, before what would follow it.
fn untrail(e: Expr) -> Expr {
    match e {
        Expr::Trailing { call, .. } => *call,
        e => e,
    }
}

pub fn file(seed: u64) -> File {
    let mut g = Gen {
        r: Random::new(seed),
        next_name: 0,
        next_label: 0,
        scopes: Vec::new(),
        breakables: Vec::new(),
        returns: false,
        can_return: false,
        in_lazy: false,
        strings: 0,
        lifetimes: Vec::new(),
        ty_params: Vec::new(),
        const_params: Vec::new(),
        types: Vec::new(),
        traits: Vec::new(),
        self_ty: None,
        next_fn: 0,
        next_type: 0,
        values: Vec::new(),
        aliases: Vec::new(),
        next_mod: 1,
        mod_path: Vec::new(),
        mod_fns: Vec::new(),
        mod_values: Vec::new(),
        imports: Vec::new(),
        pending_use: None,
        pending_fn: None,
        pending_extern: None,
        in_block_fn: false,
        shorthands: 0,
        own_ty: None,
        not_self: false,
    };
    let mut items: Vec<Item> = g.inner(true).into_iter().map(Item::Inner).collect();
    items.extend(PRELUDE.iter().map(|&(rim, rust)| Item::Fixed { rim, rust }));
    g.shadow();
    g.items(&mut items);
    g.externs(&mut items);
    g.modules(&mut items);
    for _ in 0..g.r.below(3) + 1 {
        items.push(Item::Fn(Box::new(g.func())));
    }
    g.tests(&mut items);
    let script = g.r.one_in(6).then(|| g.script(&mut items));
    let layout = if g.r.one_in(8) { 0 } else { g.r.next() | 1 };
    File { items, script, layout }
}

impl Gen {
    /// Code that a `return` may leave, a function's body or a closure's,
    /// whose `?` is its own too. Gives back what to restore after it.
    fn body(&mut self, can_return: bool) -> (bool, bool) {
        let outer = (self.can_return, self.in_lazy);
        self.can_return = can_return;
        self.in_lazy = false;
        outer
    }

    fn restore_body(&mut self, (can_return, in_lazy): (bool, bool)) {
        self.can_return = can_return;
        self.in_lazy = in_lazy;
    }

    fn fresh(&mut self) -> String {
        self.next_name += 1;
        format!("v{}", self.next_name - 1)
    }

    /// A name for a new local: most are fresh, a few are tricky.
    fn local_name(&mut self) -> String {
        if self.r.one_in(12) {
            let name = self.r.pick(TRICKY).to_string();
            if !self.in_scope(&name) {
                return name;
            }
        }
        self.fresh()
    }

    fn label(&mut self) -> String {
        self.next_label += 1;
        format!("l{}", self.next_label - 1)
    }

    fn in_scope(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|n| n == name))
    }

    fn bind(&mut self, name: &str) {
        if let Some(s) = self.scopes.last_mut() {
            s.push(name.to_string());
        }
    }

    fn locals(&self) -> Vec<String> {
        let mut all: Vec<String> = self.scopes.iter().flatten().cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    fn fn_name(&mut self) -> String {
        self.next_fn += 1;
        format!("g{}", self.next_fn - 1)
    }

    /// A function at the top of the file.
    fn func(&mut self) -> Func {
        self.lifetimes.clear();
        self.ty_params.clear();
        self.const_params.clear();
        let (public, quals) = self.quals();
        let name = self.fn_name();
        self.function(name, public, quals, false, true)
    }

    /// A function with the generic parameters around in scope, which its
    /// own join until it ends: a method if it has a receiver, a required
    /// method if it has no body.
    fn function(&mut self, name: String, public: Option<&'static str>, quals: Quals, method: bool, body: bool) -> Func {
        self.function_of(name, public, quals, Sig::Any { method }, body)
    }

    /// A function of the signature `sig` asks for.
    fn function_of(&mut self, name: String, public: Option<&'static str>, quals: Quals, sig: Sig, body: bool) -> Func {
        let outer = (self.lifetimes.len(), self.ty_params.len(), self.const_params.len());
        self.scopes.push(Vec::new());
        let (generics, preds) = self.generics();
        let receiver = match &sig {
            Sig::Any { method } => method.then(|| self.receiver()),
            Sig::Op(_, r) => Some(r.clone()),
        };
        if receiver.is_some() {
            self.bind("self");
        }
        let count = match &sig {
            Sig::Any { .. } => self.r.below(3),
            Sig::Op(Op::Unary(_), _) => 0,
            Sig::Op(..) => 1,
        };
        let mut params = Vec::new();
        for _ in 0..count {
            let name = self.fresh();
            let ty = match &sig {
                // `==` compares with a reference.
                Sig::Op(Op::Eq, _) => {
                    let lifetime = self.maybe_named_lifetime();
                    Type::Ref { lifetime, mutable: false, inner: Box::new(self.sig_ty(2, false)) }
                }
                _ => self.sig_ty(2, false),
            };
            let attrs = self.attrs(Place::Param);
            params.push(Param { attrs, pat: Pat::Bind { name: name.clone(), by_ref: false, mutable: false, sub: None }, ty });
            self.bind(&name);
        }
        let ret = match &sig {
            Sig::Any { .. } => {
                if self.r.one_in(3) {
                    None
                } else {
                    Some(self.sig_ty(2, true))
                }
            }
            Sig::Op(Op::Assign(_), _) => None,
            Sig::Op(Op::Eq, _) => Some(Type::Name("bool".into())),
            // A reference to the element, `&mut` from `mut self`.
            Sig::Op(Op::Index, r) => {
                let lifetime = self.maybe_named_lifetime();
                let mutable = matches!(r, Receiver::RefMut);
                Some(Type::Ref { lifetime, mutable, inner: Box::new(self.sig_ty(2, true)) })
            }
            Sig::Op(..) => Some(self.sig_ty(2, true)),
        };
        self.returns = ret.is_some();
        let outer_body = self.body(true);
        let body = if !body {
            Body::Decl
        } else if ret.is_some() && self.r.one_in(5) {
            Body::Expr(self.tail_expr(3))
        } else {
            let mut b = self.block(4, ret.is_some());
            // `@!allow(unused)`: of the function, at the top of its body.
            let inner = self.inner(false).into_iter().map(|a| Stmt::Item(Box::new(Item::Inner(a))));
            b.stmts.splice(0..0, inner);
            Body::Block(b)
        };
        self.restore_body(outer_body);
        let attrs = self.attrs(Place::Fn);
        self.scopes.pop();
        self.lifetimes.truncate(outer.0);
        self.ty_params.truncate(outer.1);
        self.const_params.truncate(outer.2);
        Func { attrs, name, public, quals, generics, receiver, params, ret, preds, body }
    }

    // Statements and blocks.

    fn block(&mut self, depth: usize, value: bool) -> Block {
        self.scopes.push(Vec::new());
        let outer_imports = self.imports.len();
        // A `use` of the block, which counts in all of it.
        let import = if depth > 0 && self.r.one_in(12) { self.block_import() } else { None };
        let n = if depth == 0 { 1 } else { self.r.below(4) + 1 };
        let mut stmts = Vec::new();
        for _ in 0..n - 1 {
            // A `rust` block holds whole statements, and is no block's
            // value.
            let s = if self.r.one_in(25) { self.raw_stmt() } else { self.stmt(depth.saturating_sub(1)) };
            stmts.push(s);
        }
        if value {
            if self.r.one_in(10) {
                if stmts.is_empty() {
                    let s = self.stmt(depth.saturating_sub(1));
                    stmts.push(s);
                }
                stmts.push(Stmt::Unit);
            } else {
                let e = self.tail_expr(depth.saturating_sub(1));
                stmts.push(Stmt::Expr(e));
            }
        } else {
            let s = self.stmt(depth.saturating_sub(1));
            stmts.push(s);
        }
        if let Some(s) = import {
            let at = self.r.below(stmts.len());
            stmts.insert(at, s);
        }
        self.imports.truncate(outer_imports);
        self.scopes.pop();
        Block { stmts }
    }

    fn stmt(&mut self, depth: usize) -> Stmt {
        match self.r.weighted(&[30, 22, 10, 16, 8, 4, 4]) {
            0 => self.let_stmt(depth),
            1 => Stmt::Expr(self.expr(depth)),
            2 => match self.assign(depth) {
                Some(e) => Stmt::Expr(e),
                None => Stmt::Expr(self.expr(depth)),
            },
            3 if depth > 0 && self.r.one_in(4) => Stmt::Expr(self.blocks_in_brackets(depth)),
            3 => Stmt::Expr(self.block_expr(depth, false)),
            4 => Stmt::Expr(self.format_call(depth)),
            5 => Stmt::Discard(self.expr(depth)),
            _ => match self.jump(depth) {
                Some(e) => Stmt::Expr(e),
                None => Stmt::Expr(self.expr(depth)),
            },
        }
    }

    fn let_stmt(&mut self, depth: usize) -> Stmt {
        let ty = if self.r.one_in(3) { Some(self.ty(2)) } else { None };
        if self.r.one_in(8) {
            // `let ... else`, with a pattern that can fail.
            let init = self.expr(depth);
            let (pat, names) = self.refutable_pat(1);
            // `let` takes no `|` at the top of its pattern, in Rust and in
            // Rustim alike.
            let pat = if matches!(pat, Pat::Or(_)) { Pat::TupleStruct(vec!["Some".into()], vec![pat]) } else { pat };
            let els = self.diverging_block(depth);
            for n in &names {
                self.bind(n);
            }
            let attrs = self.attrs(Place::Let);
            return Stmt::Let { attrs, pat, ty: None, init: Some(init), els: Some(els) };
        }
        if self.r.one_in(12) {
            let name = self.local_name();
            self.bind(&name);
            let attrs = self.attrs(Place::Let);
            let pat = Pat::Bind { name, by_ref: false, mutable: true, sub: None };
            return Stmt::Let { attrs, pat, ty, init: None, els: None };
        }
        let init = if self.r.one_in(5) { self.tail_expr(depth) } else { self.expr(depth) };
        let (pat, names) = self.irrefutable_pat(1);
        for n in &names {
            self.bind(n);
        }
        let attrs = self.attrs(Place::Let);
        Stmt::Let { attrs, pat, ty, init: Some(init), els: None }
    }

    /// A block that never ends normally, for `let ... else`.
    fn diverging_block(&mut self, depth: usize) -> Block {
        self.scopes.push(Vec::new());
        let mut stmts = Vec::new();
        if depth > 0 && self.r.one_in(2) {
            let s = self.stmt(depth - 1);
            stmts.push(s);
        }
        let last = match self.r.below(3) {
            0 if self.returns => Expr::Return(Some(Box::new(self.expr(depth.min(1))))),
            0 => Expr::Return(None),
            1 => {
                let f = Format { pieces: vec![Piece::Text("no".into())], args: Vec::new(), named: Vec::new() };
                Expr::FormatCall(FormatMacro::Panic, f)
            }
            _ => match self.jump(0) {
                Some(e @ (Expr::Break { .. } | Expr::Continue(_))) => e,
                _ => Expr::Return(None),
            },
        };
        stmts.push(Stmt::Expr(last));
        self.scopes.pop();
        Block { stmts }
    }

    /// `return`, `break` or `continue`, where they can go.
    fn jump(&mut self, depth: usize) -> Option<Expr> {
        let inner = self.breakables.iter().rev().take_while(|b| b.is_some()).flatten().collect::<Vec<_>>();
        match self.r.below(3) {
            0 => {
                if !self.can_return {
                    return None;
                }
                let value = if self.returns { Some(Box::new(self.expr(depth))) } else { None };
                Some(Expr::Return(value))
            }
            1 => {
                let target = inner.get(self.r.below(inner.len().max(1)))?;
                // An unlabeled `break` goes to the innermost loop only.
                let label = target.label.clone();
                let innermost_loop = inner.first().is_some_and(|b| b.is_loop) && std::ptr::eq(*target, inner[0]);
                if label.is_none() && !innermost_loop {
                    return None;
                }
                let takes_value = target.takes_value;
                let value = if takes_value && self.r.one_in(2) { Some(Box::new(self.expr(depth))) } else { None };
                let value = match value {
                    Some(v) if label.is_some() && starts_global(&v) => Some(Box::new(Expr::Paren(v))),
                    v => v,
                };
                Some(Expr::Break { label, value })
            }
            _ => {
                let loops: Vec<&&Breakable> = inner.iter().filter(|b| b.is_loop).collect();
                let target = loops.get(self.r.below(loops.len().max(1)))?;
                if target.label.is_none() && !std::ptr::eq(**target, inner[0]) {
                    return None;
                }
                Some(Expr::Continue(target.label.clone()))
            }
        }
    }

    /// An assignment to a place that exists.
    fn assign(&mut self, depth: usize) -> Option<Expr> {
        let locals = self.locals();
        if locals.is_empty() {
            return None;
        }
        let base = Expr::Local(self.r.pick(&locals).clone());
        let place = match self.r.below(5) {
            0 => Expr::Field(Box::new(base), "x".into()),
            1 => Expr::Index(Box::new(base), Box::new(self.expr(0))),
            2 => Expr::Unary(UnOp::Deref, Box::new(base)),
            _ => base,
        };
        let value = if self.r.one_in(6) { self.block_expr(depth, true) } else { self.expr(depth) };
        const OPS: &[BinOp] = &[
            BinOp::Add,
            BinOp::Sub,
            BinOp::Mul,
            BinOp::Div,
            BinOp::Rem,
            BinOp::BitAnd,
            BinOp::BitOr,
            BinOp::BitXor,
            BinOp::Shl,
            BinOp::Shr,
        ];
        Some(if self.r.one_in(3) {
            Expr::Compound(*self.r.pick(OPS), Box::new(place), Box::new(value))
        } else {
            Expr::Assign(Box::new(place), Box::new(value))
        })
    }

    /// An expression that ends its line: most often one on the line, now
    /// and then one with a block.
    fn tail_expr(&mut self, depth: usize) -> Expr {
        match self.r.below(12) {
            0..3 if depth > 0 => self.block_expr(depth, true),
            3 if depth > 0 => self.blocks_in_brackets(depth),
            _ => self.expr(depth),
        }
    }

    /// A call, a struct literal, a tuple, a list or parentheses, with
    /// elements written with an indented block inside the brackets (spec
    /// 2): `clamp(if wide`, the block, and `, 100)` on the line after it.
    /// Now and then a method is called on what it gives.
    fn blocks_in_brackets(&mut self, depth: usize) -> Expr {
        let d = depth - 1;
        match self.r.below(8) {
            0 => {
                let (path, names): (Vec<String>, [&str; 2]) =
                    if self.r.one_in(2) { (vec!["Point".into()], ["x", "y"]) } else { (vec!["Shape".into(), "Rect".into()], ["w", "h"]) };
                let block = self.r.below(2);
                let mut fields = Vec::new();
                for (i, name) in names.into_iter().enumerate() {
                    let value = if i == block || self.r.one_in(3) { self.block_value(depth) } else { self.expr(d) };
                    fields.push(FieldInit { attr: None, name: name.into(), value: Some(value) });
                }
                let base = if path.len() == 1 && self.r.one_in(4) {
                    fields.truncate(1);
                    Some(Box::new(self.expr(d)))
                } else {
                    None
                };
                return Expr::Struct { path, fields, base };
            }
            1 | 2 => {
                let n = self.r.below(3) + 1;
                let block = self.r.below(n);
                let items = (0..n)
                    .map(|i| match i {
                        _ if i == block || self.r.one_in(4) => self.block_value(depth),
                        _ if i + 1 == block && self.r.one_in(3) => self.lines_string(),
                        _ => self.expr(d),
                    })
                    .collect();
                return match self.r.below(3) {
                    0 => Expr::Tuple(items),
                    // `vec` is the macro where no function takes its name.
                    2 if !self.taken("vec") => Expr::Vec(items),
                    _ => Expr::Array(items),
                };
            }
            3 => return Expr::Paren(Box::new(self.block_value(depth))),
            _ => {}
        }
        let (f, n) = self.callee();
        let n = n.max(1);
        let block = self.r.below(n);
        let mut args = Vec::new();
        for i in 0..n {
            if i == block || self.r.one_in(4) {
                args.push(self.block_value(depth));
            } else if i + 1 == block && self.r.one_in(3) {
                args.push(self.lines_string());
            } else {
                let e = self.expr(d);
                args.push(self.element(e));
            }
        }
        let call = if self.r.one_in(3) {
            let recv = Box::new(self.expr(d));
            let name = *self.r.pick(&["max", "unwrap_or", "push", "contains"]);
            Expr::Method { recv, name: name.into(), args_ty: Vec::new(), args }
        } else {
            Expr::Call(Box::new(f), args)
        };
        if self.r.one_in(4) { self.method_on(call, d) } else { call }
    }

    /// A string over several lines, which is part of the line it starts
    /// on: a block keyword after it opens a block deeper than that line,
    /// whatever the string's last line looks like (spec 2).
    fn lines_string(&mut self) -> Expr {
        let strings: Vec<&str> = STRINGS.iter().copied().filter(|s| s.contains('\n')).collect();
        Expr::Lit(Lit::Text(self.r.pick(&strings).to_string()))
    }

    /// An expression with a value, written with an indented block: no
    /// macro's body, and no `const` block, which spec 2 does not open
    /// inside brackets.
    fn block_value(&mut self, depth: usize) -> Expr {
        loop {
            let e = self.block_expr(depth, true);
            if !matches!(e, Expr::Macro(..) | Expr::ConstBlock(_)) {
                return e;
            }
        }
    }

    /// An expression written with indented blocks. `value` says whether
    /// its value is used.
    fn block_expr(&mut self, depth: usize, value: bool) -> Expr {
        if self.r.one_in(16) {
            return self.macro_block();
        }
        let depth = depth.max(1);
        match self.r.below(if value { 6 } else { 9 }) {
            0 => {
                let cond = self.cond(depth - 1);
                self.scopes.push(Vec::new());
                if let Cond::Let(parts) = &cond {
                    let names: Vec<String> = parts.iter().flat_map(|p| p.names()).collect();
                    for n in names {
                        self.bind(&n);
                    }
                }
                let then = self.block(depth - 1, value);
                self.scopes.pop();
                let els = if value || self.r.one_in(2) { Some(self.else_branch(depth - 1, value)) } else { None };
                Expr::If(Box::new(cond), then, els)
            }
            1 => {
                let x = self.expr(depth - 1);
                let n = self.r.below(3) + 1;
                let mut arms = Vec::new();
                for _ in 0..n {
                    arms.push(self.arm(depth - 1, value));
                }
                // The last arm takes whatever is left.
                if self.r.one_in(2) {
                    let attrs = self.attrs(Place::Arm);
                    arms.push(Arm { attrs, pat: Pat::Wild, guard: None, body: ArmBody::Expr(self.expr(depth - 1)) });
                }
                Expr::Match(Box::new(x), arms)
            }
            2 => {
                let label = if self.r.one_in(2) { Some(self.label()) } else { None };
                self.breakables.push(Some(Breakable { label: label.clone(), takes_value: label.is_some(), is_loop: false }));
                let body = self.block(depth - 1, value);
                self.breakables.pop();
                Expr::Do { label, body }
            }
            3 => match self.r.below(4) {
                // No jump leaves a `const` block, and no `return`.
                0 => {
                    self.breakables.push(None);
                    let can_return = std::mem::replace(&mut self.can_return, false);
                    let body = self.block(depth - 1, value);
                    self.can_return = can_return;
                    self.breakables.pop();
                    Expr::ConstBlock(body)
                }
                // An `async` block is a body of its own, as a closure's
                // is: its last line is its value, and `return` and `?` in
                // it are its own.
                1 => {
                    let moves = self.r.one_in(2);
                    self.breakables.push(None);
                    let saved = std::mem::replace(&mut self.returns, false);
                    let outer_body = self.body(true);
                    let body = self.block(depth - 1, true);
                    self.restore_body(outer_body);
                    self.returns = saved;
                    self.breakables.pop();
                    Expr::Async { moves, body }
                }
                _ => Expr::Unsafe(self.block(depth - 1, value)),
            },
            4 => {
                let label = if self.r.one_in(3) { Some(self.label()) } else { None };
                self.breakables.push(Some(Breakable { label: label.clone(), takes_value: true, is_loop: true }));
                let body = self.block(depth - 1, false);
                self.breakables.pop();
                Expr::Loop { label, body }
            }
            5 => {
                let (moves, params, names) = self.closure_params();
                let ret = if self.r.one_in(4) { Some(self.ty(1)) } else { None };
                self.scopes.push(names);
                self.breakables.push(None);
                let saved = std::mem::replace(&mut self.returns, ret.is_some());
                let outer_body = self.body(true);
                let body = self.block(depth - 1, true);
                self.restore_body(outer_body);
                self.returns = saved;
                self.breakables.pop();
                self.scopes.pop();
                let closure = Expr::ClosureBlock { moves, params, ret, body };
                if self.r.one_in(2) { self.trailing(closure, depth - 1) } else { closure }
            }
            6 => {
                let label = if self.r.one_in(3) { Some(self.label()) } else { None };
                // An unlabeled `break` or `continue` in the condition would
                // be the loop's own, which Rust refuses (E0590).
                self.breakables.push(Some(Breakable { label: None, takes_value: false, is_loop: false }));
                let cond = self.cond(depth - 1);
                self.breakables.pop();
                self.scopes.push(Vec::new());
                if let Cond::Let(parts) = &cond {
                    let names: Vec<String> = parts.iter().flat_map(|p| p.names()).collect();
                    for n in names {
                        self.bind(&n);
                    }
                }
                self.breakables.push(Some(Breakable { label: label.clone(), takes_value: false, is_loop: true }));
                let body = self.block(depth - 1, false);
                self.breakables.pop();
                self.scopes.pop();
                Expr::While { label, cond: Box::new(cond), body }
            }
            _ => {
                let label = if self.r.one_in(3) { Some(self.label()) } else { None };
                let iter = self.expr(depth - 1);
                let (pat, names) = self.irrefutable_pat(1);
                self.scopes.push(names);
                self.breakables.push(Some(Breakable { label: label.clone(), takes_value: false, is_loop: true }));
                let body = self.block(depth - 1, false);
                self.breakables.pop();
                self.scopes.pop();
                Expr::For { label, pat, iter: Box::new(iter), body }
            }
        }
    }

    fn else_branch(&mut self, depth: usize, value: bool) -> Else {
        if depth > 0 && self.r.one_in(3) {
            let cond = self.cond(depth - 1);
            self.scopes.push(Vec::new());
            if let Cond::Let(parts) = &cond {
                let names: Vec<String> = parts.iter().flat_map(|p| p.names()).collect();
                for n in names {
                    self.bind(&n);
                }
            }
            let b = self.block(depth - 1, value);
            self.scopes.pop();
            let more = if value || self.r.one_in(2) { Some(Box::new(self.else_branch(depth - 1, value))) } else { None };
            Else::If(Box::new(cond), b, more)
        } else {
            Else::Block(self.block(depth, value))
        }
    }

    fn arm(&mut self, depth: usize, value: bool) -> Arm {
        let (pat, names) = self.refutable_pat(2);
        self.scopes.push(names);
        let guard = if self.r.one_in(4) { Some(self.expr(depth.min(1))) } else { None };
        let body = if self.r.one_in(4) {
            ArmBody::Block(self.block(depth, value))
        } else if depth > 0 && self.r.one_in(8) {
            ArmBody::Expr(self.block_expr(depth, value))
        } else if !value && self.r.one_in(3) {
            ArmBody::Expr(self.format_call(depth))
        } else {
            ArmBody::Expr(self.expr(depth))
        };
        self.scopes.pop();
        let attrs = self.attrs(Place::Arm);
        Arm { attrs, pat, guard, body }
    }

    fn cond(&mut self, depth: usize) -> Cond {
        if self.r.one_in(3) {
            let n = if self.r.one_in(3) { self.r.below(2) + 2 } else { 1 };
            let mut parts = Vec::new();
            self.scopes.push(Vec::new());
            for i in 0..n {
                if i == 0 || self.r.one_in(2) {
                    let e = self.expr(depth);
                    let (p, names) = self.refutable_pat(1);
                    for name in &names {
                        self.bind(name);
                    }
                    parts.push(CondPart::Let(p, e));
                } else {
                    let e = self.expr(depth);
                    parts.push(CondPart::Expr(e));
                }
            }
            self.scopes.pop();
            Cond::Let(parts)
        } else {
            Cond::Expr(self.expr(depth))
        }
    }

    // Expressions on one line.

    fn atom(&mut self) -> Expr {
        if self.shorthands > 0 && self.r.one_in(4) {
            let it = Box::new(Expr::It);
            return match self.r.below(3) {
                0 => Expr::Field(it, self.r.pick(IT_FIELDS).to_string()),
                1 => Expr::TupleField(it, self.r.below(3)),
                _ => {
                    let name = *self.r.pick(&["len", "clone", "is_empty", "abs", "not"]);
                    Expr::Method { recv: it, name: name.into(), args_ty: Vec::new(), args: Vec::new() }
                }
            };
        }
        let locals = self.locals();
        match self.r.weighted(&[if locals.is_empty() { 0 } else { 40 }, 18, 5, 4, 6, 4, 10]) {
            0 => Expr::Local(self.r.pick(&locals).clone()),
            1 => Expr::Lit(Lit::Text(self.r.pick(INTEGERS).to_string())),
            2 => Expr::Lit(Lit::Text(self.r.pick(FLOATS).to_string())),
            3 => Expr::Lit(Lit::Bool(self.r.one_in(2))),
            4 => {
                // The code in a format string's braces is on one line (spec 9).
                let strings: Vec<&str> = STRINGS.iter().copied().filter(|s| self.strings == 0 || !s.contains('\n')).collect();
                Expr::Lit(Lit::Text(self.r.pick(&strings).to_string()))
            }
            5 => Expr::Lit(Lit::Text(self.r.pick(CHARS).to_string())),
            _ => self.value_path(),
        }
    }

    /// A path that names a value: a constant, a static, a variant.
    fn value_path(&mut self) -> Expr {
        if self.r.one_in(3)
            && let Some(e) = self.type_value()
        {
            return e;
        }
        if !self.values.is_empty() && self.r.one_in(3) {
            let values = self.values.clone();
            let name = self.r.pick(&values).clone();
            return self.top_value(&name);
        }
        if self.r.one_in(5)
            && let Some(e) = self.mod_value()
        {
            return e;
        }
        if self.r.one_in(12) {
            return self.path(&["", "std", "f64", "consts", "PI"], &[]);
        }
        let paths: &[&[&str]] = &[
            &["LIMIT"],
            &["TABLE"],
            &["m0", "LIMIT_0"],
            &["i32", "MAX"],
            &["u8", "MIN"],
            &["std", "f64", "consts", "PI"],
            &["Shape", "Empty"],
            &["None"],
            &["usize", "MAX"],
        ];
        let path = *self.r.pick(paths);
        self.path(path, &[])
    }

    /// A path, its separators chosen as spec 3 allows. A path cannot start
    /// with a local: one that has the name of its first segment hides it,
    /// and then only `::` makes it a path. Nor can it start with `self`,
    /// which spec 3 reads as the receiver, or with the `::` of an empty
    /// first segment.
    fn path(&mut self, segs: &[&str], last_args: &[Type]) -> Expr {
        let hidden = self.in_scope(segs[0]) || segs[0] == "self" || segs[0].is_empty();
        let n = segs.len();
        Expr::Path(
            segs.iter()
                .enumerate()
                .map(|(i, s)| Seg {
                    name: s.to_string(),
                    args: if i + 1 == n { last_args.to_vec() } else { Vec::new() },
                    sep: if i == 1 && hidden || self.r.one_in(10) {
                        Sep::Colons
                    } else {
                        Sep::Dot
                    },
                    turbofish: i + 1 == n && !last_args.is_empty() && self.r.one_in(4),
                })
                .collect(),
        )
    }

    /// A function to call, and how many arguments it takes.
    fn callee(&mut self) -> (Expr, usize) {
        if self.r.one_in(4)
            && let Some(c) = self.type_callee()
        {
            return c;
        }
        if self.r.one_in(8)
            && let Some(c) = self.alias_callee()
        {
            return c;
        }
        if self.r.one_in(5)
            && let Some(c) = self.mod_callee()
        {
            return c;
        }
        if !self.imports.is_empty() && self.r.one_in(6) {
            let (name, arity) = self.imports[self.r.below(self.imports.len())].clone();
            if !self.in_scope(&name) {
                return (self.path(&[&name], &[]), arity);
            }
        }
        if self.r.one_in(16) {
            return (self.path(&["", "std", "mem", "size_of"], &[Type::Name("u64".into())]), 0);
        }
        match self.r.below(12) {
            0 => (self.path(&["helper"], &[]), 2),
            1 => (self.path(&["m0", "f0"], &[]), 1),
            2 => (self.path(&["m0", "inner", "f1"], &[]), 0),
            3 => (self.path(&["Some"], &[]), 1),
            4 => (self.path(&["Ok"], &[]), 1),
            5 => (self.path(&["String", "from"], &[]), 1),
            6 => (self.path(&["Vec", "new"], &[]), 0),
            7 => {
                let t = self.ty(1);
                let mut p = self.path(&["Vec", "with_capacity"], &[]);
                if let Expr::Path(segs) = &mut p {
                    segs[0].args = vec![t];
                    segs[0].turbofish = self.r.one_in(4);
                }
                (p, 1)
            }
            8 => (self.path(&["std", "cmp", "max"], &[]), 2),
            9 => (self.path(&["std", "mem", "size_of"], &[Type::Name("u64".into())]), 0),
            10 => (self.path(&["Shape", "Circle"], &[]), 1),
            // `matches` is the macro, whatever is named so (spec 9).
            _ => match self.locals().into_iter().filter(|n| n != "matches").collect::<Vec<_>>() {
                locals if !locals.is_empty() => (Expr::Local(self.r.pick(&locals).clone()), self.r.below(3)),
                _ => (self.path(&["char", "from_u32"], &[]), 1),
            },
        }
    }

    /// The arguments of a call, or the elements of a list or a tuple, some
    /// with an attribute before them (spec 6).
    fn args(&mut self, n: usize, depth: usize) -> Vec<Expr> {
        (0..n)
            .map(|_| {
                let e = self.expr(depth);
                self.element(e)
            })
            .collect()
    }

    /// The arguments of a call: some are closures in shorthand, which take
    /// no attribute (spec 7).
    fn call_args(&mut self, n: usize, depth: usize) -> Vec<Expr> {
        (0..n)
            .map(|_| {
                if self.r.one_in(8) {
                    return self.shorthand(depth);
                }
                let e = self.expr(depth);
                self.element(e)
            })
            .collect()
    }

    /// The arguments of a builtin macro, which take no attributes. A
    /// builtin is called as a function is (spec A.8): a shorthand may be
    /// one.
    fn values(&mut self, n: usize, depth: usize) -> Vec<Expr> {
        (0..n).map(|_| if self.r.one_in(10) { self.shorthand(depth) } else { self.expr(depth) }).collect()
    }

    /// A closure in shorthand (spec 7), `.x + 1` for `|it| it.x + 1`: a
    /// member of its parameter, postfixes after it, and maybe an operator
    /// with all that on its left, so that it starts with the dot. Inside
    /// it, values may be members of its parameter too.
    fn shorthand(&mut self, d: usize) -> Expr {
        // A closure: a `return` there is its own, and no `break` leaves it.
        self.breakables.push(None);
        let saved = std::mem::replace(&mut self.returns, false);
        let outer_body = self.body(true);
        self.shorthands += 1;
        let it = Box::new(Expr::It);
        let mut e = match self.r.weighted(&[4, 2, 3]) {
            0 => Expr::Field(it, self.r.pick(IT_FIELDS).to_string()),
            1 => Expr::TupleField(it, self.r.below(3)),
            _ => self.method_on(Expr::It, d),
        };
        for _ in 0..self.r.weighted(&[6, 3, 1]) {
            // What follows a trailing closure would be its body's.
            e = untrail(e);
            e = match self.r.below(5) {
                0 => Expr::Field(Box::new(e), self.r.pick(IT_FIELDS).to_string()),
                1 => Expr::TupleField(Box::new(e), self.r.below(3)),
                2 => self.method_on(e, d),
                3 => Expr::Index(Box::new(e), Box::new(self.expr(d))),
                _ => Expr::Try(Box::new(e)),
            };
        }
        let top = self.r.weighted(&[4, 5, 1, 1, 1]);
        if top > 0 {
            e = untrail(e);
        }
        let e = match top {
            0 => e,
            1 => {
                const OPS: &[BinOp] = &[
                    BinOp::Eq,
                    BinOp::Lt,
                    BinOp::Ge,
                    BinOp::Add,
                    BinOp::Mul,
                    BinOp::BitAnd,
                    BinOp::Shl,
                    BinOp::And,
                    BinOp::Or,
                ];
                let op = *self.r.pick(OPS);
                let e = Expr::Binary(op, Box::new(e), Box::new(self.expr(d)));
                // `.age >= 18 and .active`: what binds tighter stays
                // without parentheses on the left.
                if !matches!(op, BinOp::And | BinOp::Or) && self.r.one_in(3) {
                    let op = if self.r.one_in(2) { BinOp::And } else { BinOp::Or };
                    Expr::Binary(op, Box::new(e), Box::new(self.expr(d)))
                } else {
                    e
                }
            }
            2 => {
                const CASTS: &[&str] = &["u8", "i64", "usize", "f64"];
                Expr::Cast(Box::new(e), Type::Name(self.r.pick(CASTS).to_string()))
            }
            3 => {
                let end = if self.r.one_in(3) { None } else { Some(Box::new(self.expr(d))) };
                let inclusive = end.is_some() && self.r.one_in(3);
                Expr::Range { start: Some(Box::new(e)), end, inclusive }
            }
            _ => {
                let target = self.pipe_target(d);
                Expr::Pipe(Box::new(e), Box::new(target))
            }
        };
        self.shorthands -= 1;
        self.restore_body(outer_body);
        self.returns = saved;
        self.breakables.pop();
        Expr::Shorthand(Box::new(e))
    }

    pub fn expr(&mut self, depth: usize) -> Expr {
        if depth == 0 {
            return self.atom();
        }
        let d = depth - 1;
        let weights = [12, 16, 6, 4, 4, 3, 12, 14, 5, 3, 3, 4, 4, 3, 3, 3, 3, 2, 2, 2, 3, 2, 4, 4, 2, 2, 1, 1, 1];
        match self.r.weighted(&weights) {
            0 => self.atom(),
            1 => {
                const OPS: &[BinOp] = &[
                    BinOp::Or,
                    BinOp::And,
                    BinOp::Eq,
                    BinOp::Ne,
                    BinOp::Lt,
                    BinOp::Le,
                    BinOp::Gt,
                    BinOp::Ge,
                    BinOp::BitOr,
                    BinOp::BitXor,
                    BinOp::BitAnd,
                    BinOp::Shl,
                    BinOp::Shr,
                    BinOp::Add,
                    BinOp::Sub,
                    BinOp::Mul,
                    BinOp::Div,
                    BinOp::Rem,
                ];
                let op = *self.r.pick(OPS);
                Expr::Binary(op, Box::new(self.expr(d)), Box::new(self.expr(d)))
            }
            2 => {
                let op = *self.r.pick(&[UnOp::Neg, UnOp::Deref, UnOp::Not, UnOp::Not]);
                Expr::Unary(op, Box::new(self.expr(d)))
            }
            3 => Expr::Ref { raw: self.r.one_in(8), mutable: self.r.one_in(3), expr: Box::new(self.expr(d)) },
            4 => {
                const CASTS: &[&str] = &["u8", "i64", "usize", "f64", "char", "u32"];
                Expr::Cast(Box::new(self.expr(d)), Type::Name(self.r.pick(CASTS).to_string()))
            }
            5 => {
                let start = if self.r.one_in(4) { None } else { Some(Box::new(self.expr(d))) };
                let end = if self.r.one_in(4) { None } else { Some(Box::new(self.expr(d))) };
                let inclusive = end.is_some() && self.r.one_in(3);
                Expr::Range { start, end, inclusive }
            }
            6 => {
                let (f, n) = self.callee();
                if n > 0 && self.r.one_in(10) {
                    let mut args = self.call_args(n - 1, d);
                    args.push(self.closure(d));
                    return Expr::Trailing { call: Box::new(Expr::Call(Box::new(f), args)), bare: self.r.one_in(2) };
                }
                let args = if n == 1 && self.r.one_in(6) { vec![self.comprehension(d, true)] } else { self.call_args(n, d) };
                Expr::Call(Box::new(f), args)
            }
            7 => self.method(d),
            8 => {
                if self.r.one_in(2)
                    && let Some(e) = self.self_field()
                {
                    return e;
                }
                let x = self.expr(d);
                if self.r.one_in(2) {
                    Expr::Field(Box::new(x), self.r.pick(&["x", "y"]).to_string())
                } else {
                    Expr::TupleField(Box::new(x), self.r.below(3))
                }
            }
            9 => {
                let x = if self.r.one_in(3) { self.path(&["TABLE"], &[]) } else { self.expr(d) };
                Expr::Index(Box::new(x), Box::new(self.expr(d)))
            }
            // A lazy comprehension runs later, in a closure: no `?` there.
            10 if self.in_lazy => self.expr(d),
            10 => Expr::Try(Box::new(self.expr(d))),
            11 => self.closure(d),
            12 => {
                let c = self.cond(d);
                self.scopes.push(Vec::new());
                if let Cond::Let(parts) = &c {
                    let names: Vec<String> = parts.iter().flat_map(|p| p.names()).collect();
                    for n in names {
                        self.bind(&n);
                    }
                }
                let a = self.expr(d);
                self.scopes.pop();
                let b = self.expr(d);
                Expr::IfThen(Box::new(c), Box::new(a), Box::new(b))
            }
            13 => self.struct_lit(d),
            14 => {
                let n = self.r.below(4);
                Expr::Tuple(self.args(n, d))
            }
            15 => {
                if self.r.one_in(3) {
                    Expr::Repeat(Box::new(self.expr(d)), Box::new(self.expr(d)))
                } else {
                    let n = self.r.below(4);
                    Expr::Array(self.args(n, d))
                }
            }
            16 => {
                let n = self.r.below(3);
                if self.taken("vec") {
                    return self.call_taken("vec", d).expect("taken");
                }
                Expr::Vec(self.values(n, d))
            }
            17 if self.r.one_in(3) && !self.taken("format") => {
                Expr::FormatCall(FormatMacro::Format, self.format(d, true))
            }
            17 => Expr::FString(self.format(d, false)),
            18 => {
                let x = self.expr(d);
                let (p, names) = self.refutable_pat(2);
                self.scopes.push(names);
                let guard = if self.r.one_in(3) { Some(Box::new(self.expr(d))) } else { None };
                self.scopes.pop();
                Expr::Matches(Box::new(x), p, guard)
            }
            19 => Expr::Paren(Box::new(self.expr(d))),
            20 => self.literal_receiver(),
            21 => self.builtin(d),
            22 => {
                let value = self.expr(d);
                let target = self.pipe_target(d);
                Expr::Pipe(Box::new(value), Box::new(target))
            }
            23 => self.comprehension(d, false),
            24 => self.macro_call(d),
            // A lazy comprehension runs later, in a closure: no `.await`
            // there.
            25 if self.in_lazy => self.expr(d),
            25 => Expr::Await(Box::new(self.expr(d))),
            26 => {
                self.breakables.push(None);
                let can_return = std::mem::replace(&mut self.can_return, false);
                let x = self.expr(d);
                self.can_return = can_return;
                self.breakables.pop();
                Expr::ConstLine(Box::new(x))
            }
            27 => Expr::MatchNone(Box::new(self.expr(d))),
            // A jump in the middle of a line, where one may go.
            _ => self.jump(d).unwrap_or_else(|| self.atom()),
        }
    }

    /// A comprehension (spec 7): lazy, in parentheses or, if `bare`, as the
    /// only argument of a call; or eager, where `vec` is the builtin. The
    /// first iterable is evaluated where it stands, and the rest inside:
    /// in a closure for the lazy form, in loops for the eager one, which
    /// no `break` or `continue` without a label may leave.
    fn comprehension(&mut self, d: usize, bare: bool) -> Expr {
        let eager = !bare && !self.taken("vec") && self.r.one_in(2);
        let moves = self.r.one_in(5);
        let first = self.expr(d);
        let (pat, names) = self.irrefutable_pat(1);
        self.scopes.push(names);
        let lazy = !eager;
        self.breakables.push(if lazy { None } else { Some(Breakable { label: None, takes_value: false, is_loop: false }) });
        let outer = (self.can_return, self.in_lazy);
        if lazy {
            self.can_return = false;
            self.in_lazy = true;
        }
        let mut clauses = vec![Clause::For(pat, first)];
        let fors = if lazy { 1 } else { self.r.weighted(&[6, 3, 1]) + 1 };
        for i in 0..fors {
            if i > 0 {
                let iter = self.expr(d);
                let (pat, names) = self.irrefutable_pat(1);
                for n in &names {
                    self.bind(n);
                }
                clauses.push(Clause::For(pat, iter));
            }
            for _ in 0..self.r.weighted(&[5, 3, 1]) {
                let cond = self.cond(d);
                if let Cond::Let(parts) = &cond {
                    for n in parts.iter().flat_map(|p| p.names()) {
                        self.bind(&n);
                    }
                }
                clauses.push(Clause::If(cond));
            }
        }
        let element = self.expr(d);
        self.restore_body(outer);
        self.breakables.pop();
        self.scopes.pop();
        Expr::Comprehension { eager, moves, bare, element: Box::new(element), clauses }
    }

    /// The right side of `|>` (spec 7): a function by its path or in a
    /// local, a method of a local value or of its field, or `dbg`; with the
    /// arguments after the value, or no parentheses; and any `?` after it.
    fn pipe_target(&mut self, d: usize) -> PipeTarget {
        let (func, arity) = match self.r.below(8) {
            0 | 1 => match self.pipe_method() {
                Some(m) => m,
                None => self.pipe_fn(),
            },
            2 if !self.taken("dbg") => (PipeFn::Dbg, 1 + self.r.below(2)),
            // A builtin's name, which a function of the file takes over.
            3 => {
                let names: Vec<&str> = TAKEN_OVER.iter().copied().filter(|n| self.taken(n)).collect();
                match names[..] {
                    [] => self.pipe_fn(),
                    _ => {
                        let name = *self.r.pick(&names);
                        if self.in_scope(name) {
                            (PipeFn::Local(name.to_string()), 1)
                        } else {
                            let Expr::Path(segs) = self.path(&[name], &[]) else { unreachable!() };
                            (PipeFn::Path(segs), 1)
                        }
                    }
                }
            }
            _ => self.pipe_fn(),
        };
        let rest = arity.saturating_sub(1);
        let args = if rest > 0 || self.r.one_in(3) { Some(self.call_args(rest, d)) } else { None };
        // Now and then a closure follows the call, its last argument
        // (spec 7). Its body goes as far as the pipe does, so no `?`
        // follows, and with no parentheses it follows a plain name.
        let closure = if !matches!(func, PipeFn::Dbg) && self.r.one_in(8) { Some(Box::new(self.closure(d))) } else { None };
        let mut t = PipeTarget { func, args, tries: 0, closure };
        if t.closure.is_some() && t.args.is_none() && !bare_target(&t) {
            t.args = Some(Vec::new());
        }
        // With no call after it, `f[T]` is an index: generic arguments
        // there are written `f::[T]` (spec 5).
        if t.args.is_none()
            && let PipeFn::Path(segs) = &mut t.func
        {
            for s in segs.iter_mut().filter(|s| !s.args.is_empty() && s.name.starts_with(|c: char| c.is_lowercase())) {
                s.turbofish = true;
            }
        }
        let tries = self.r.weighted(&[8, 2, 1]);
        // No `?` in a lazy comprehension.
        t.tries = if self.in_lazy || t.closure.is_some() { 0 } else { tries };
        t
    }

    /// A function to pipe into: one to call, by its path or in a local.
    fn pipe_fn(&mut self) -> (PipeFn, usize) {
        match self.callee() {
            (Expr::Path(segs), n) => (PipeFn::Path(segs), n),
            (Expr::Local(name), n) => (PipeFn::Local(name), n),
            (other, _) => unreachable!("a callee is a path or a local: {other:?}"),
        }
    }

    /// A method to pipe into: of `self` in a method of a type, of a field
    /// of `self`, or of a local, with the arguments it takes.
    fn pipe_method(&mut self) -> Option<(PipeFn, usize)> {
        if self.r.one_in(3)
            && let Some(Expr::Method { recv, name, args_ty, args }) = self.self_method(0)
        {
            return Some((PipeFn::Method { recv, name, args_ty }, args.len()));
        }
        let recv = match self.r.one_in(3).then(|| self.self_field()).flatten() {
            Some(field) => field,
            None => {
                let locals = self.locals();
                if locals.is_empty() {
                    return None;
                }
                Expr::Local(self.r.pick(&locals).clone())
            }
        };
        let (name, arity, args_ty): (&str, usize, Vec<Type>) = match self.r.below(10) {
            0 => ("push", 1, vec![]),
            1 => ("contains", 1, vec![]),
            2 => ("get", 1, vec![]),
            3 => ("max", 1, vec![]),
            4 => ("pow", 1, vec![]),
            5 => ("unwrap_or", 1, vec![]),
            6 => ("extend", 1, vec![]),
            7 => ("convert", 1, vec![Type::Name("i32".into())]),
            // Names that are words of Rustim: plain after a dot.
            8 => ("and", 1, vec![]),
            _ => ("or", 2, vec![]),
        };
        Some((PipeFn::Method { recv: Box::new(recv), name: name.into(), args_ty }, arity))
    }

    /// A method called on a literal, which the lexer must not read as a
    /// number with a fraction.
    fn literal_receiver(&mut self) -> Expr {
        let (lit, name) = *self.r.pick(&[("1i32", "abs"), ("2.5f64", "floor"), ("7u8", "count_ones"), ("'a'", "is_alphabetic"), ("\"x\"", "len")]);
        Expr::Method { recv: Box::new(Expr::Lit(Lit::Text(lit.into()))), name: name.into(), args_ty: Vec::new(), args: Vec::new() }
    }

    fn method(&mut self, d: usize) -> Expr {
        if self.r.one_in(4)
            && let Some(e) = self.self_method(d)
        {
            return e;
        }
        let recv = self.expr(d);
        self.method_on(recv, d)
    }

    /// A method of `recv`, with its arguments: the closure of `map`,
    /// `filter` and `then` is in shorthand now and then.
    fn method_on(&mut self, recv: Expr, d: usize) -> Expr {
        let recv = Box::new(recv);
        let (name, args_ty, n, closure): (&str, Vec<Type>, usize, bool) = match self.r.below(22) {
            0 => ("len", vec![], 0, false),
            1 => ("is_empty", vec![], 0, false),
            2 => ("abs", vec![], 0, false),
            3 => ("pow", vec![], 1, false),
            4 => ("max", vec![], 1, false),
            5 => ("clone", vec![], 0, false),
            6 => ("to_string", vec![], 0, false),
            7 => ("unwrap", vec![], 0, false),
            8 => ("unwrap_or", vec![], 1, false),
            9 => ("map", vec![], 0, true),
            10 => ("filter", vec![], 0, true),
            11 => ("iter", vec![], 0, false),
            12 => ("sum", vec![Type::Name("i32".into())], 0, false),
            13 => ("collect", vec![Type::Generic(vec!["Vec".into()], vec![GenericArg::Type(Type::Infer)])], 0, false),
            14 => ("parse", vec![Type::Name("i32".into())], 0, false),
            15 => ("contains", vec![], 1, false),
            16 => ("push", vec![], 1, false),
            17 => ("get", vec![], 1, false),
            // Names that are words of Rustim: plain after a dot.
            18 => ("then", vec![], 0, true),
            19 => ("and", vec![], 1, false),
            20 => ("or", vec![], 1, false),
            _ => ("not", vec![], 0, false),
        };
        let mut args = if n == 1 && self.r.one_in(6) { vec![self.comprehension(d, true)] } else { self.call_args(n, d) };
        let mut trails = false;
        if closure {
            let f = if self.r.one_in(3) {
                self.shorthand(d)
            } else {
                trails = self.r.one_in(3);
                self.closure(d)
            };
            args.push(f);
        }
        let call = Expr::Method { recv, name: name.into(), args_ty, args };
        if trails { Expr::Trailing { call: Box::new(call), bare: self.r.one_in(2) } } else { call }
    }

    /// A call whose last argument is `closure`, written after it (spec 7):
    /// a method that takes a closure, or a function with arguments before
    /// it or none.
    fn trailing(&mut self, closure: Expr, d: usize) -> Expr {
        let call = if self.r.one_in(2) {
            let recv = Box::new(self.expr(d));
            let name = *self.r.pick(&["map", "for_each", "retain", "then", "and_then", "spawn"]);
            let mut args = if self.r.one_in(4) { self.call_args(1, d) } else { Vec::new() };
            args.push(closure);
            Expr::Method { recv, name: name.into(), args_ty: Vec::new(), args }
        } else {
            let (f, n) = self.callee();
            let mut args = self.call_args(n.saturating_sub(1), d);
            args.push(closure);
            Expr::Call(Box::new(f), args)
        };
        Expr::Trailing { call: Box::new(call), bare: self.r.one_in(2) }
    }

    fn closure_params(&mut self) -> (bool, Params, Vec<String>) {
        let moves = self.r.one_in(5);
        let n = self.r.weighted(&[2, 6, 3]);
        let mut params = Vec::new();
        let mut names = Vec::new();
        for _ in 0..n {
            let (p, bound) = if self.r.one_in(6) { self.irrefutable_pat(1) } else {
                let name = self.local_name();
                (Pat::Bind { name: name.clone(), by_ref: false, mutable: false, sub: None }, vec![name])
            };
            let ty = if self.r.one_in(4) { Some(self.ty(1)) } else { None };
            names.extend(bound);
            params.push((p, ty));
        }
        (moves, params, names)
    }

    fn closure(&mut self, d: usize) -> Expr {
        let (moves, params, names) = self.closure_params();
        let ret = if self.r.one_in(6) { Some(self.ty(1)) } else { None };
        self.scopes.push(names);
        self.breakables.push(None);
        let saved = std::mem::replace(&mut self.returns, ret.is_some());
        let outer_body = self.body(true);
        let body = self.expr(d);
        self.restore_body(outer_body);
        self.returns = saved;
        self.breakables.pop();
        self.scopes.pop();
        Expr::Closure { moves, params, ret, body: Box::new(body) }
    }

    fn struct_lit(&mut self, d: usize) -> Expr {
        if self.r.one_in(2)
            && let Some(e) = self.type_struct_lit(d)
        {
            return e;
        }
        if self.r.one_in(4) {
            let mut fields = Vec::new();
            for name in ["w", "h"] {
                let (attr, value) = (self.field_attr(), Some(self.expr(d)));
                fields.push(FieldInit { attr, name: name.into(), value });
            }
            return Expr::Struct { path: vec!["Shape".into(), "Rect".into()], fields, base: None };
        }
        let mut fields = Vec::new();
        for f in ["x", "y"] {
            if self.r.one_in(4) {
                continue;
            }
            // The shorthand needs a local of the field's name.
            let value = if self.in_scope(f) && self.r.one_in(2) { None } else { Some(self.expr(d)) };
            let attr = self.field_attr();
            fields.push(FieldInit { attr, name: f.into(), value });
        }
        let base = if fields.len() < 2 || self.r.one_in(5) { Some(Box::new(self.expr(d))) } else { None };
        Expr::Struct { path: vec!["Point".into()], fields, base }
    }

    fn format_call(&mut self, d: usize) -> Expr {
        let m = *self.r.pick(&[
            FormatMacro::Println,
            FormatMacro::Println,
            FormatMacro::Print,
            FormatMacro::Eprintln,
            FormatMacro::Eprint,
            FormatMacro::Format,
            FormatMacro::Panic,
        ]);
        // A function that has the builtin's name is called instead.
        if self.taken(super::rust::format_macro(m)) {
            return self.call_taken(super::rust::format_macro(m), d).expect("taken");
        }
        if self.r.one_in(8) {
            if self.taken("assert_eq") {
                return self.call_taken("assert_eq", d).expect("taken");
            }
            let a = self.expr(d);
            let b = self.expr(d);
            return Expr::AssertEq(Box::new(a), Box::new(b));
        }
        Expr::FormatCall(m, self.format(d, true))
    }

    /// A format string: text, explicit arguments, plain names, and code.
    /// `arguments` says whether explicit arguments may follow the string,
    /// as they may in a call of a formatting builtin and not in `f"..."`.
    fn format(&mut self, d: usize, arguments: bool) -> Format {
        let explicit = if arguments { self.r.weighted(&[6, 2, 1]) } else { 0 };
        let args: Vec<Expr> = (0..explicit).map(|_| self.expr(d)).collect();
        let named: Vec<(String, Expr)> =
            if arguments && self.r.one_in(6) { vec![("w".to_string(), self.expr(d))] } else { Vec::new() };
        let mut pieces = Vec::new();
        let mut implicit = 0;
        let mut used = vec![false; explicit];
        let locals: Vec<String> = self.locals().into_iter().filter(|n| !super::rim::RIM_ONLY.contains(&n.as_str())).collect();
        for _ in 0..self.r.below(4) + 1 {
            let spec = self.r.pick(SPECS).to_string();
            match self.r.below(8) {
                0 | 1 => pieces.push(Piece::Text(
                    self.r.pick(&["a ", " b", "{x}", "}", " = ", "\"q\"", "\\", "\n", "\u{17d2}\u{1f}"]).to_string(),
                )),
                2 if implicit < explicit => {
                    used[implicit] = true;
                    implicit += 1;
                    pieces.push(Piece::Next(spec));
                }
                3 if explicit > 0 => {
                    let i = self.r.below(explicit);
                    used[i] = true;
                    pieces.push(Piece::Index(i, spec));
                }
                4 if !locals.is_empty() => pieces.push(Piece::Name(self.r.pick(&locals).clone(), spec)),
                5 if !named.is_empty() => pieces.push(Piece::Name("w".into(), spec)),
                _ => {
                    self.strings += 1;
                    let e = self.expr(d.min(2));
                    self.strings -= 1;
                    // `{1}` is the explicit argument 1, as in Rust; an
                    // `f"..."` string has none, and there it is code.
                    let e = if arguments && index_like(&e) { Expr::Paren(Box::new(e)) } else { e };
                    pieces.push(Piece::Code(e, spec));
                }
            }
        }
        // Every explicit argument is used, as rustc wants.
        for (i, u) in used.iter().enumerate() {
            if !u {
                pieces.push(Piece::Index(i, String::new()));
            }
        }
        if !named.is_empty() && !pieces.iter().any(|p| matches!(p, Piece::Name(n, _) if n == "w")) {
            pieces.push(Piece::Name("w".into(), String::new()));
        }
        Format { pieces, args, named }
    }

    // Patterns. Each returns the names it binds.

    fn bind_pat(&mut self) -> (Pat, Vec<String>) {
        let name = self.local_name();
        let p = Pat::Bind { name: name.clone(), by_ref: self.r.one_in(8), mutable: self.r.one_in(5), sub: None };
        (p, vec![name])
    }

    fn irrefutable_pat(&mut self, depth: usize) -> (Pat, Vec<String>) {
        if depth == 0 {
            return if self.r.one_in(6) { (Pat::Wild, vec![]) } else { self.bind_pat() };
        }
        if self.r.one_in(6)
            && let Some(p) = self.type_pat(depth, false)
        {
            return p;
        }
        match self.r.below(8) {
            0 => {
                let n = self.r.below(3) + 1;
                let mut ps = Vec::new();
                let mut names = Vec::new();
                for _ in 0..n {
                    let (p, ns) = self.irrefutable_pat(depth - 1);
                    ps.push(p);
                    names.extend(ns);
                }
                // `(a, ..)`, `(.., b)`, `(a, .., b)`.
                if self.r.one_in(4) {
                    let at = self.r.below(ps.len() + 1);
                    ps.insert(at, Pat::Rest);
                }
                (Pat::Tuple(ps), names)
            }
            1 => {
                let (p, names) = self.irrefutable_pat(depth - 1);
                (Pat::Ref { mutable: self.r.one_in(4), pat: Box::new(p) }, names)
            }
            2 if !self.in_scope("x") => {
                // The shorthand binds the field's name.
                let (yp, _) = self.irrefutable_pat(0);
                let path = self.top_path(&["Point"]);
                let x = self.field_pat("x", None);
                let fields = if self.r.one_in(3) {
                    vec![x]
                } else {
                    let y = self.field_pat("y", Some(yp));
                    vec![x, y]
                };
                let rest = fields.len() < 2;
                let p = Pat::Struct(path, fields, rest);
                let names = p.names();
                (p, names)
            }
            3 => (Pat::Wild, vec![]),
            _ => self.bind_pat(),
        }
    }

    fn refutable_pat(&mut self, depth: usize) -> (Pat, Vec<String>) {
        if depth == 0 {
            return match self.r.below(7) {
                0 => (Pat::Lit(Lit::Text(self.r.pick(INTEGERS).to_string())), vec![]),
                1 => (Pat::Lit(Lit::Text(self.r.pick(STRINGS[..6].as_ref()).to_string())), vec![]),
                2 => (Pat::Wild, vec![]),
                3 => (Pat::Lit(Lit::Text(self.r.pick(PAT_LITERALS).to_string())), vec![]),
                4 => (Pat::Lit(Lit::Bool(self.r.one_in(2))), vec![]),
                _ => self.bind_pat(),
            };
        }
        if self.r.one_in(5)
            && let Some(p) = self.type_pat(depth, true)
        {
            return p;
        }
        match self.r.below(18) {
            0 => {
                let (p, names) = self.refutable_pat(depth - 1);
                // `Some(..)`.
                let p = if self.r.one_in(6) { Pat::Rest } else { p };
                let names = if matches!(p, Pat::Rest) { Vec::new() } else { names };
                (Pat::TupleStruct(vec!["Some".into()], vec![p]), names)
            }
            1 => {
                let (p, names) = self.refutable_pat(depth - 1);
                (Pat::TupleStruct(vec![self.r.pick(&["Ok", "Err"]).to_string()], vec![p]), names)
            }
            2 => {
                let (p, names) = self.refutable_pat(depth - 1);
                let path = self.top_path(&["Shape", "Circle"]);
                if self.r.one_in(5) {
                    let field = self.field_pat("0", Some(p));
                    return (Pat::Struct(path, vec![field], false), names);
                }
                (Pat::TupleStruct(path, vec![p]), names)
            }
            3 => (Pat::Path(self.top_path(&["Shape", "Empty"])), vec![]),
            4 => (Pat::Path(vec!["None".into()]), vec![]),
            5 => {
                let alts = (0..self.r.below(2) + 2).map(|_| Pat::Lit(Lit::Text(self.r.pick(INTEGERS).to_string()))).collect();
                (Pat::Or(alts), vec![])
            }
            6 => {
                let lit = |t: &str| Some(RangeEnd::Lit(t.to_string()));
                let (start, end) = match self.r.below(8) {
                    0 => (lit("1"), lit("5")),
                    1 => (lit("'a'"), lit("'z'")),
                    2 => (None, lit("9")),
                    3 => (lit("3"), None),
                    4 => (lit("-5"), lit("-1")),
                    5 => (lit("b'a'"), lit("b'z'")),
                    6 => (lit("0"), Some(RangeEnd::Path(self.const_path()))),
                    _ => (Some(RangeEnd::Path(self.const_path())), if self.r.one_in(2) { None } else { lit("100") }),
                };
                let inclusive = end.is_some() && self.r.one_in(2);
                (Pat::Range { start, end, inclusive }, vec![])
            }
            7 => {
                let n = self.r.below(3) + 1;
                let mut ps = Vec::new();
                let mut names = Vec::new();
                let rest_at = if self.r.one_in(2) { Some(self.r.below(n + 1)) } else { None };
                for i in 0..=n {
                    if rest_at == Some(i) {
                        // `[first, rest @ ..]` binds what the `..` matches.
                        if self.r.one_in(3) {
                            let name = self.local_name();
                            names.push(name.clone());
                            ps.push(Pat::Bind { name, by_ref: false, mutable: false, sub: Some(Box::new(Pat::Rest)) });
                        } else {
                            ps.push(Pat::Rest);
                        }
                    }
                    if i < n {
                        let (p, ns) = self.refutable_pat(depth - 1);
                        // syn reads no range at the top of a slice pattern
                        // (rustc does), and `[3.., x]` is unstable.
                        let p = if matches!(p, Pat::Range { .. }) { Pat::TupleStruct(vec!["Some".into()], vec![p]) } else { p };
                        ps.push(p);
                        names.extend(ns);
                    }
                }
                (Pat::Slice(ps), names)
            }
            8 => {
                let (p, mut names) = self.refutable_pat(depth - 1);
                let name = self.local_name();
                names.push(name.clone());
                let (by_ref, mutable) = (self.r.one_in(6), self.r.one_in(6));
                (Pat::Bind { name, by_ref, mutable, sub: Some(Box::new(p)) }, names)
            }
            9 => (Pat::Neg(self.r.pick(&["1", "2.5"]).to_string()), vec![]),
            10 => {
                let (p, names) = self.refutable_pat(depth - 1);
                let path = self.top_path(&["Shape", "Rect"]);
                let w = self.field_pat("w", Some(p));
                let fields = if self.r.one_in(3) {
                    vec![w]
                } else {
                    let h = self.field_pat("h", Some(Pat::Wild));
                    vec![w, h]
                };
                let rest = fields.len() < 2;
                (Pat::Struct(path, fields, rest), names)
            }
            11 => {
                let (p, names) = self.refutable_pat(depth - 1);
                let path = self.top_path(&["Point"]);
                let y = self.field_pat("y", Some(p));
                (Pat::Struct(path, vec![y], true), names)
            }
            12 => {
                // Alternatives that bind nothing, of any kind: `None | Some(0)`.
                let alts = (0..self.r.below(2) + 2).map(|_| self.refutable_pat(depth - 1).0.unbound()).collect();
                (Pat::Or(alts), vec![])
            }
            // A constant, which a pattern compares with: of the file, of a
            // module, of a type.
            13 => match self.r.one_in(3).then(|| self.assoc_const()).flatten() {
                Some(path) => (Pat::Path(path), vec![]),
                None => (Pat::Path(self.const_path()), vec![]),
            },
            // The standard library's variants, by a path or not.
            14 => {
                let path = self
                    .r
                    .pick::<&[&str]>(&[
                        &["std", "cmp", "Ordering", "Less"],
                        &["", "std", "cmp", "Ordering", "Greater"],
                        &["core", "cmp", "Ordering", "Equal"],
                        &["Option", "None"],
                    ])
                    .to_vec();
                (Pat::Path(modules::path_of(&path)), vec![])
            }
            15 => {
                let (p, names) = self.refutable_pat(depth - 1);
                let path = self
                    .r
                    .pick::<&[&str]>(&[
                        &["Option", "Some"],
                        &["", "core", "option", "Option", "Some"],
                        &["std", "result", "Result", "Err"],
                    ])
                    .to_vec();
                (Pat::TupleStruct(modules::path_of(&path), vec![p]), names)
            }
            _ => self.irrefutable_pat(depth),
        }
    }

    /// A field of a struct pattern: the shorthand, perhaps `ref` or `mut`,
    /// or a pattern; now and then with an attribute.
    fn field_pat(&mut self, name: &str, pat: Option<Pat>) -> FieldPat {
        let shorthand = pat.is_none();
        let attrs = self.attrs(Place::FieldPat);
        FieldPat { attrs, by_ref: shorthand && self.r.one_in(6), mutable: shorthand && self.r.one_in(6), name: name.to_string(), pat }
    }

    /// A path to one of the file's types, or to a variant of one, from
    /// where the code is: perhaps through `crate`, `self` or `super`.
    fn top_path(&mut self, segs: &[&str]) -> Vec<String> {
        let prefix: &[&str] = match self.r.below(8) {
            0 => &["crate"],
            1 if self.mod_path.is_empty() => &["self"],
            2 if self.mod_path.len() == 1 => &["super"],
            _ => &[],
        };
        modules::path_of(&[prefix, segs].concat())
    }

    /// A path to a constant from where the code is: `LIMIT`, `self.LIMIT`,
    /// `crate.m0.LIMIT_0`, `super.LIMIT`, `i32.MIN`.
    fn const_path(&mut self) -> Vec<String> {
        let top = self.mod_path.is_empty();
        let path: &[&str] = match self.r.below(8) {
            0 if top => &["LIMIT"],
            1 if top => &["self", "LIMIT"],
            2 if top => &["m0", "LIMIT_0"],
            3 if top => &["self", "m0", "LIMIT_0"],
            4 if self.mod_path.len() == 1 => &["super", "LIMIT"],
            5 => &["crate", "m0", "LIMIT_0"],
            6 => &[*self.r.pick::<&str>(&["i32", "u8"]), *self.r.pick::<&str>(&["MIN", "MAX"])],
            _ => &["crate", "LIMIT"],
        };
        modules::path_of(path)
    }
}

/// Whether code in braces would read as the index of an explicit argument.
pub fn index_like(e: &Expr) -> bool {
    matches!(e, Expr::Lit(Lit::Text(t)) if t.chars().all(|c| c.is_ascii_digit()))
}

impl CondPart {
    fn names(&self) -> Vec<String> {
        match self {
            CondPart::Expr(_) => Vec::new(),
            CondPart::Let(p, _) => p.names(),
        }
    }
}

impl Pat {
    /// The names a pattern binds.
    pub fn names(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<String>) {
        match self {
            Pat::Bind { name, sub, .. } => {
                out.push(name.clone());
                if let Some(s) = sub {
                    s.collect(out);
                }
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) => ps.iter().for_each(|p| p.collect(out)),
            Pat::Or(ps) => {
                if let Some(p) = ps.first() {
                    p.collect(out);
                }
            }
            Pat::Struct(_, fields, _) => {
                for f in fields {
                    match &f.pat {
                        Some(p) => p.collect(out),
                        None => out.push(f.name.clone()),
                    }
                }
            }
            Pat::Ref { pat, .. } => pat.collect(out),
            _ => {}
        }
    }

    /// The same pattern with no name bound in it: for the alternatives of
    /// an or-pattern, which would have to bind the same ones.
    fn unbound(self) -> Pat {
        let all = |ps: Vec<Pat>| ps.into_iter().map(Pat::unbound).collect();
        match self {
            Pat::Bind { sub: Some(sub), .. } => sub.unbound(),
            Pat::Bind { sub: None, .. } => Pat::Wild,
            Pat::Tuple(ps) => Pat::Tuple(all(ps)),
            Pat::TupleStruct(path, ps) => Pat::TupleStruct(path, all(ps)),
            Pat::Slice(ps) => Pat::Slice(all(ps)),
            Pat::Or(ps) => Pat::Or(all(ps)),
            Pat::Struct(path, fields, rest) => {
                let fields = fields
                    .into_iter()
                    .map(|f| FieldPat { pat: Some(f.pat.map_or(Pat::Wild, Pat::unbound)), by_ref: false, mutable: false, ..f })
                    .collect();
                Pat::Struct(path, fields, rest)
            }
            Pat::Ref { mutable, pat } => Pat::Ref { mutable, pat: Box::new(pat.unbound()) },
            other => other,
        }
    }
}
