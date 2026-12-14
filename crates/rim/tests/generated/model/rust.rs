//! The Rust that the spec says a program means.
//!
//! Every operand is put in parentheses, so that no rule of Rust's precedence
//! is needed here: the comparison takes parentheses off before it looks.
//! Where a `;` goes follows spec 7, "Values and statements".

use super::ast::*;
use std::collections::BTreeSet;

/// Words that Rust reserves and Rustim does not, and `do`, which both do:
/// a name spelled with one of them is a raw identifier in Rust.
pub const RUST_ONLY: &[&str] = &[
    "abstract", "become", "box", "do", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized",
    "virtual", "yield",
];

pub fn ident(name: &str) -> String {
    if RUST_ONLY.contains(&name) || super::rim::BOTH.contains(&name) { format!("r#{name}") } else { name.to_string() }
}

/// The words Rust reserves in every edition, strict and reserved ones (the
/// Rust reference, "Keywords").
const RESERVED: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
    "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
    "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract", "become",
    "box", "do", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
];

/// The functions of Rust's prelude, which a test named the same would hide
/// from the tests.
const PRELUDE_FNS: &[&str] = &["drop", "size_of", "size_of_val", "align_of", "align_of_val"];

/// The function of a test that says `says`, before `_test` or `_` (spec 6,
/// "Tests"): its letters lowercased and its digits 0 to 9 kept, each run of
/// anything else one `_`, none at either end, and `test_` first where it
/// would be empty, start with a digit or be a word Rust reserves.
pub fn test_fn(says: &str) -> String {
    let mut name = String::new();
    let mut gap = false;
    for c in says.chars() {
        if c.is_alphabetic() || c.is_ascii_digit() {
            if gap && !name.is_empty() {
                name.push('_');
            }
            gap = false;
            name.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    if name.is_empty() || name.starts_with(|c: char| c.is_ascii_digit()) || RESERVED.contains(&name.as_str()) {
        name.insert_str(0, "test_");
    }
    name
}

/// What a module defines, declares or imports by name, which a test named
/// the same would hide from the tests.
fn module_names(items: &[Item]) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Item::Fixed { rim, .. } => out.extend(super::shrink::declared_name(rim).map(str::to_string)),
            Item::Fn(f) => out.push(f.name.clone()),
            Item::Type(t) => out.push(t.name.clone()),
            Item::Trait(t) => out.push(t.name.clone()),
            Item::Value(v) => out.push(v.name.clone()),
            Item::Alias(a) => out.push(a.name.clone()),
            Item::Mod(m) => out.push(m.name.clone()),
            Item::Use(u) => imported(&u.tree, None, &mut out),
            Item::Extern(b) => out.extend(b.items.iter().map(|f| f.name.clone())),
            Item::ExternCrate { name, rename, .. } => out.push(rename.unwrap_or(name).to_string()),
            // Raw Rust and macros declare what nobody reads before Rust does.
            Item::Impl(_) | Item::Inner(_) | Item::Test(_) | Item::Raw(_) | Item::MacroRules(..) | Item::Macro(..) => {}
        }
    }
    out
}

/// The names a `use` imports by name: the last of a path, or its `as`;
/// `self` in a list imports the list's module. A glob imports none by name.
fn imported(tree: &UseTree, list: Option<&String>, out: &mut Vec<String>) {
    match tree {
        UseTree::Name(path, rename) => {
            let last = match path.as_slice() {
                [only] if only == "self" => list,
                [.., module, last] if last == "self" => Some(module),
                [.., last] => Some(last),
                [] => None,
            };
            out.extend(rename.as_ref().or(last).cloned());
        }
        UseTree::Glob(_) => {}
        UseTree::List(path, trees) => {
            let list = path.last().or(list);
            trees.iter().for_each(|t| imported(t, list, out));
        }
    }
}

/// The Rust of a program, whose Rustim is `rim`.
pub fn file(f: &File, rim: &str) -> String {
    let mut p = Printer::new();
    p.words = words(rim);
    let items = f.all_items();
    p.program_items = f.script.is_some();
    p.items(&items, "\n");
    // A single-file program (spec 12): its items first, its tests, then
    // `main`, whose body is its statements.
    if let Some(stmts) = &f.script {
        let stmts: Vec<Stmt> = stmts.iter().filter(|s| !matches!(s, Stmt::Item(_))).cloned().collect();
        let tail = (!never_ends(&stmts, &items)).then_some("Ok(()) ");
        p.w("fn main() -> Result<(), Box<dyn std::error::Error>> ");
        p.script_main = true;
        p.block_then(&Block { stmts }, false, tail);
        p.script_main = false;
        p.w("\n");
    }
    p.out
}

/// Whether the last of a program's statements never ends, so that no
/// `Ok(())` follows it (spec 12). The locals are those of the statements
/// before it.
fn never_ends(stmts: &[Stmt], items: &[Item]) -> bool {
    let Some((Stmt::Expr(last), before)) = stmts.split_last() else { return false };
    let locals: Vec<String> = before
        .iter()
        .flat_map(|s| match s {
            Stmt::Let { pat, .. } => pat.names(),
            _ => Vec::new(),
        })
        .collect();
    expr_never_ends(last, items, &locals)
}

/// A `return`; a call of the builtin `panic`, `todo`, `unimplemented` or
/// `unreachable`; of `std.process.exit` or `abort`, or of `process.exit`
/// or `abort` where the file imports `std.process` under its own name and
/// no local is named `process`; of a function defined at the top of the
/// file that returns `!`, with generic arguments or without; a `loop` with
/// no `break` in it; any of them in parentheses.
fn expr_never_ends(e: &Expr, items: &[Item], locals: &[String]) -> bool {
    let local = |name: &str| locals.iter().any(|l| l == name);
    match e {
        // A trailing closure is the call's last argument (spec 7).
        Expr::Paren(inner) | Expr::Trailing { call: inner, .. } => expr_never_ends(inner, items, locals),
        // A pipe is a call of its target.
        Expr::Pipe(value, target) => expr_never_ends(&pipe_call(value, target), items, locals),
        Expr::Return(_) | Expr::FormatCall(FormatMacro::Panic, _) => true,
        Expr::Builtin(name, _) => matches!(*name, "todo" | "unimplemented" | "unreachable"),
        Expr::Call(callee, _) => {
            let Expr::Path(segs) = &**callee else { return false };
            match segs.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().as_slice() {
                ["std", "process", "exit" | "abort"] => !local("std"),
                ["", "std", "process", "exit" | "abort"] => true,
                ["process", "exit" | "abort"] => imports_std_process(items) && !local("process"),
                [name] => {
                    !local(name)
                        && items.iter().any(|i| matches!(i, Item::Fn(f) if f.name == *name && matches!(f.ret, Some(Type::Never))))
                }
                _ => false,
            }
        }
        // A `break` anywhere in it, also one of a loop inside it.
        Expr::Loop { body, .. } => !format!("{body:?}").contains("Break {"),
        _ => false,
    }
}

/// Whether a `use` of these items brings in `std.process` as `process`.
fn imports_std_process(items: &[Item]) -> bool {
    fn brings(tree: &UseTree, prefix: &[String]) -> bool {
        match tree {
            UseTree::Name(path, rename) => {
                let full: Vec<&str> = prefix.iter().chain(path).map(String::as_str).collect();
                let full = full.strip_suffix(&["self"][..]).unwrap_or(&full);
                let full = full.strip_prefix(&[""][..]).unwrap_or(full);
                full == ["std", "process"] && rename.as_deref().is_none_or(|r| r == "process")
            }
            UseTree::Glob(_) => false,
            UseTree::List(path, trees) => {
                let prefix: Vec<String> = prefix.iter().chain(path).cloned().collect();
                trees.iter().any(|t| brings(t, &prefix))
            }
        }
    }
    items.iter().any(|i| matches!(i, Item::Use(u) if brings(&u.tree, &[])))
}

struct Printer {
    out: String,
    /// In a test's body, which sits in `rim_tests`.
    in_test: bool,
    /// In the statements of a single-file program, outside closures and
    /// items: a bare `return` returns `Ok(())` from `main`.
    script_main: bool,
    /// About to print a single-file program's items, whose module has the
    /// `main` written for it.
    program_items: bool,
    /// The words of the Rustim, which the names the translation takes for
    /// itself avoid (spec 7).
    words: BTreeSet<String>,
    /// Where the expression of the statement being written starts.
    stmt_start: Option<usize>,
    /// Where a macro called with braces at that start ends.
    braced_end: Option<usize>,
}

impl Printer {
    fn new() -> Printer {
        Printer {
            out: String::new(),
            in_test: false,
            script_main: false,
            program_items: false,
            words: BTreeSet::new(),
            stmt_start: None,
            braced_end: None,
        }
    }

    /// A name for the translation's own use: the first of `base`, `base2`,
    /// ... that is no word of the file (spec 7).
    fn fresh(&self, base: &str) -> String {
        (1..)
            .map(|n| if n == 1 { base.to_string() } else { format!("{base}{n}") })
            .find(|name| !self.words.contains(name))
            .expect("a name the file does not use")
    }
}

/// The words of a text: runs of letters, digits and `_`, in comments and
/// strings too (spec 7).
fn words(text: &str) -> BTreeSet<String> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(String::from).collect()
}

/// A type alone, as Rust.
pub fn ty_text(t: &Type) -> String {
    let mut p = Printer::new();
    p.ty(t);
    p.out
}

/// The generic parameters of a function (`<'a, T: Clone>`) and its
/// `where` clause, as Rust.
pub fn generics_text(ps: &[GenericParam], preds: &[Pred]) -> (String, String) {
    let mut p = Printer::new();
    p.generics(ps);
    let generics = std::mem::take(&mut p.out);
    p.preds(preds);
    (generics, p.out)
}

/// Where Rust takes a type without bounds (after `&`, `*` and `->`), a
/// `dyn` or an `impl` goes in parentheses. One with a single bound need
/// not, but the normalizer takes parentheses off before it compares.
fn bare_bounds(t: &Type) -> bool {
    matches!(t, Type::Dyn(_) | Type::Impl(_))
}

/// A parameter of a type, as its impls declare it again.
fn without_default(g: &GenericParam) -> GenericParam {
    match g {
        GenericParam::Type(n, bounds, _) => GenericParam::Type(n.clone(), bounds.clone(), None),
        GenericParam::Const(n, t, _) => GenericParam::Const(n.clone(), t.clone(), None),
        other => other.clone(),
    }
}

/// The parameters of an impl that takes those of a function after those
/// around it, as a nested `impl` does: lifetimes first, without defaults.
fn joined_params(outer: &[GenericParam], inner: &[GenericParam]) -> Vec<GenericParam> {
    let lifetime = |g: &&GenericParam| matches!(g, GenericParam::Lifetime(..));
    let all = || outer.iter().chain(inner);
    all().filter(lifetime).chain(all().filter(|g| !lifetime(g))).map(without_default).collect()
}

fn is_cfg(a: &Attr) -> bool {
    a.rust.starts_with("#[cfg(")
}

fn is_doc(a: &Attr) -> bool {
    a.rust.starts_with("///")
}

/// Whether an attribute of a function of an extension trait is the trait's:
/// its doc comments and `@doc` attributes, `@deprecated` and `@must_use`.
/// A `cfg` is both halves'; the others are the impl's (spec 6).
fn of_trait(a: &Attr) -> bool {
    is_doc(a) || ["#[doc", "#[deprecated", "#[must_use"].iter().any(|p| a.rust.starts_with(p))
}

/// A function of an extension trait as the trait declares it, without a
/// body, or as the impl has it (spec 6). The declaration takes no pattern:
/// a name without its `mut`, `own mut self` as `self`, and `_` for others.
fn extension_half(f: &Func, declared: bool) -> Func {
    let attrs = f.attrs.iter().filter(|a| is_cfg(a) || of_trait(a) == declared).copied().collect();
    if !declared {
        return Func { attrs, ..f.clone() };
    }
    let receiver = f.receiver.clone().map(|r| if matches!(r, Receiver::OwnMut) { Receiver::Own } else { r });
    let params = f
        .params
        .iter()
        .map(|p| {
            let pat = match &p.pat {
                Pat::Bind { name, by_ref: false, sub: None, .. } => {
                    Pat::Bind { name: name.clone(), by_ref: false, mutable: false, sub: None }
                }
                _ => Pat::Wild,
            };
            Param { pat, ..p.clone() }
        })
        .collect();
    Func { attrs, receiver, params, body: Body::Decl, ..f.clone() }
}

/// An expression that ends in a block of its own, as a statement.
fn block_like(e: &Expr) -> bool {
    matches!(
        e,
        Expr::If(..)
            | Expr::IfThen(..)
            | Expr::Match(..)
            | Expr::While { .. }
            | Expr::For { .. }
            | Expr::Loop { .. }
            | Expr::Do { .. }
            | Expr::Unsafe(_)
            | Expr::ConstBlock(_)
            | Expr::MatchNone(_)
    )
}

/// An expression that needs no parentheses around it anywhere.
fn atomic(e: &Expr) -> bool {
    matches!(e, Expr::Lit(_) | Expr::Local(_) | Expr::Path(_) | Expr::It)
}

impl Printer {
    fn w(&mut self, s: &str) {
        self.out.push_str(s);
    }

    /// Attributes, each on a line of its own, which a doc comment needs.
    fn attrs(&mut self, attrs: &[Attr]) {
        for a in attrs {
            self.w(a.rust);
            self.w("\n");
        }
    }

    /// The items of a file or a module, then its tests, in order, in a
    /// module of their own at its end (spec 6, "Tests").
    fn items(&mut self, items: &[Item], sep: &str) {
        // Those of a program's top, not of a module in it.
        let program = std::mem::take(&mut self.program_items);
        for item in items.iter().filter(|i| !matches!(i, Item::Test(_))) {
            self.item(item);
            self.w(sep);
        }
        let tests: Vec<&TestDef> = items
            .iter()
            .filter_map(|i| match i {
                Item::Test(t) => Some(&**t),
                _ => None,
            })
            .collect();
        if tests.is_empty() {
            return;
        }
        let mut taken = module_names(items);
        taken.extend(PRELUDE_FNS.iter().map(|f| f.to_string()));
        // A program's `main` (spec 6).
        if program {
            taken.push("main".to_string());
        }
        let mut used: Vec<String> = Vec::new();
        self.w("#[cfg(test)] mod rim_tests { #[allow(unused_imports)] use super::*; ");
        for t in tests {
            let mut name = test_fn(&t.says);
            if taken.contains(&name) {
                name.push_str("_test");
            }
            while taken.contains(&name) || used.contains(&name) {
                name.push('_');
            }
            used.push(name.clone());
            self.attrs(&t.attrs);
            self.w(&format!("#[test] fn {name}() "));
            self.in_test = true;
            self.block(&t.body, false);
            self.in_test = false;
            self.w(" ");
        }
        self.w("}");
        self.w(sep);
    }

    fn item(&mut self, item: &Item) {
        match item {
            // Only in what `items` writes.
            Item::Test(_) => {}
            Item::Fixed { rust, .. } => self.w(rust),
            Item::Raw(lines) => self.raw_lines(lines),
            Item::MacroRules(name, rules) => {
                self.w(&format!("macro_rules! {name} "));
                match rules {
                    MacroRules::Block(lines) => {
                        self.w("{\n");
                        self.raw_lines(lines);
                        self.w("}\n");
                    }
                    // Rust ends a rule set in parentheses or brackets with `;`.
                    MacroRules::Tree(open, body) => {
                        let close = match open {
                            '(' => ");",
                            '[' => "];",
                            _ => "}",
                        };
                        self.w(&format!("{open}{body}{close}\n"));
                    }
                }
            }
            Item::Macro(path, args) => self.macro_item(path, args),
            Item::Inner(a) => {
                self.w(a.rust);
                self.w("\n");
            }
            Item::Extern(b) => {
                self.attrs(&b.attrs);
                if b.is_unsafe {
                    self.w("unsafe ");
                }
                self.w(b.abi);
                self.w(" { ");
                for f in &b.items {
                    self.attrs(&f.attrs);
                    self.public(f.public);
                    if let Some(s) = f.safety {
                        self.w(s);
                        self.w(" ");
                    }
                    match &f.kind {
                        ForeignKind::Fn { params, variadic, ret } => {
                            self.w(&format!("fn {}(", ident(&f.name)));
                            for (i, (n, t)) in params.iter().enumerate() {
                                if i > 0 {
                                    self.w(", ");
                                }
                                self.w(&format!("{n}: "));
                                self.ty(t);
                            }
                            if *variadic {
                                self.w(", ...");
                            }
                            self.w(")");
                            if let Some(r) = ret {
                                self.w(" -> ");
                                self.ty(r);
                            }
                        }
                        ForeignKind::Static { mutable, ty } => {
                            self.w(if *mutable { "static mut " } else { "static " });
                            self.w(&ident(&f.name));
                            self.w(": ");
                            self.ty(ty);
                        }
                    }
                    self.w("; ");
                }
                self.w("}\n");
            }
            Item::ExternCrate { public, name, rename } => {
                self.public(*public);
                self.w(&format!("extern crate {name}"));
                if let Some(r) = rename {
                    self.w(&format!(" as {r}"));
                }
                self.w(";\n");
            }
            Item::Fn(f) => self.func(f),
            Item::Type(t) => self.type_def(t),
            Item::Trait(t) => self.trait_def(t),
            Item::Impl(i) => self.impl_def(i),
            Item::Value(v) => {
                self.attrs(&v.attrs);
                self.public(v.public);
                self.w(&format!("{} {}: ", v.keyword, v.name));
                self.ty(&v.ty);
                self.w(" = ");
                self.sub(&v.value);
                self.w(";");
            }
            // A module with nothing in it is in a file of its own.
            Item::Mod(m) if m.items.is_empty() => {
                self.attrs(&m.attrs);
                self.public(m.public);
                self.w(&format!("mod {};", m.name));
            }
            Item::Mod(m) => {
                self.attrs(&m.attrs);
                self.public(m.public);
                self.w(&format!("mod {} {{ ", m.name));
                self.items(&m.items, " ");
                self.w("}");
            }
            Item::Use(u) => {
                self.attrs(&u.attrs);
                self.public(u.public);
                self.w("use ");
                self.use_tree(&u.tree);
                self.w(";");
            }
            // A type alias has its `where` clause before the `=` in Rust,
            // wherever the Rustim has it (spec 6).
            Item::Alias(a) => {
                self.attrs(&a.attrs);
                self.public(a.public);
                self.w(&format!("type {}", a.name));
                self.generics(&a.generics);
                self.preds(&a.preds);
                self.w(" = ");
                self.ty(&a.ty);
                self.w(";");
            }
        }
    }

    /// `pub(in crate.m1)` has a path, with `::` in Rust.
    fn public(&mut self, v: Option<&str>) {
        if let Some(v) = v {
            self.w(&v.replace('.', "::"));
            self.w(" ");
        }
    }

    fn use_tree(&mut self, t: &UseTree) {
        match t {
            UseTree::Name(segs, rename) => {
                self.w(&segs.join("::"));
                if let Some(r) = rename {
                    self.w(&format!(" as {r}"));
                }
            }
            UseTree::Glob(segs) if segs.is_empty() => self.w("*"),
            UseTree::Glob(segs) => self.w(&format!("{}::*", segs.join("::"))),
            UseTree::List(segs, trees) => {
                if !segs.is_empty() {
                    self.w(&format!("{}::", segs.join("::")));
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

    /// `@derive(Debug)` as Rust.
    fn attr(&mut self, a: &str) {
        self.w(&format!("#[{}] ", &a[1..]));
    }

    fn field(&mut self, f: &Field) {
        self.attrs(&f.attrs);
        self.public(f.public);
        self.w(&ident(&f.name));
        self.w(": ");
        self.ty(&f.ty);
    }

    fn fields(&mut self, fs: &[Field]) {
        self.w(" { ");
        for f in fs {
            self.field(f);
            self.w(", ");
        }
        self.w("}");
    }

    fn members(&mut self, ms: &[Member]) {
        self.w(" { ");
        for m in ms {
            match m {
                Member::Fn(f) => self.func(f),
                // An impl of its own, which `op_impl` writes.
                Member::Op(_) => continue,
                Member::Raw(lines) => self.raw_lines(lines),
                Member::Macro(path, args) => self.macro_item(path, args),
                Member::Const { public, name, ty, value } => {
                    self.public(*public);
                    self.w(&format!("const {name}: "));
                    self.ty(ty);
                    if let Some(e) = value {
                        self.w(" = ");
                        self.sub(e);
                    }
                    self.w(";");
                }
                Member::Type { name, bounds, value } => {
                    self.w(&format!("type {name}"));
                    if !bounds.is_empty() {
                        self.w(": ");
                        self.bounds(bounds);
                    }
                    if let Some(t) = value {
                        self.w(" = ");
                        self.ty(t);
                    }
                    self.w(";");
                }
            }
            self.w(" ");
        }
        self.w("}\n");
    }

    /// The type, then the impls of its operator functions in the order
    /// written, one inherent impl for the other functions and constants of
    /// its body, and one impl per nested `impl`, each with the parameters
    /// of the type without their defaults and its `where` clause, and its
    /// `cfg` (spec 6).
    fn type_def(&mut self, t: &TypeDef) {
        self.attrs(&t.docs);
        for a in t.attrs.iter().chain(&t.cfg) {
            self.attr(a);
        }
        self.public(t.public);
        let keyword = match &t.shape {
            Shape::Enum(_) => "enum",
            Shape::Union(_) => "union",
            _ => "struct",
        };
        self.w(&format!("{keyword} {}", t.name));
        self.generics(&t.generics);
        match &t.shape {
            Shape::Fields(fs) | Shape::Union(fs) => {
                self.preds(&t.preds);
                self.fields(fs);
            }
            Shape::Tuple(fs) => {
                self.w("(");
                for (v, ty) in fs {
                    self.public(*v);
                    self.ty(ty);
                    self.w(", ");
                }
                self.w(")");
                self.preds(&t.preds);
                self.w(";");
            }
            Shape::Unit => {
                self.preds(&t.preds);
                self.w(";");
            }
            Shape::Braces => {
                self.preds(&t.preds);
                self.w(" {}");
            }
            Shape::Enum(vs) => {
                self.preds(&t.preds);
                self.w(" { ");
                for v in vs {
                    self.attrs(&v.attrs);
                    self.w(&v.name);
                    match &v.shape {
                        VariantShape::Unit => {}
                        VariantShape::Tuple(ts) => {
                            self.w("(");
                            self.types(ts);
                            self.w(")");
                        }
                        VariantShape::Fields(fs) => self.fields(fs),
                    }
                    if let Some(value) = &v.value {
                        self.w(&format!(" = {value}"));
                    }
                    self.w(", ");
                }
                self.w("}");
            }
        }
        self.w("\n");
        let (lifetimes, others): (Vec<GenericParam>, Vec<GenericParam>) =
            t.generics.iter().map(without_default).partition(|g| matches!(g, GenericParam::Lifetime(..)));
        let mut me = t.name.clone();
        if !t.generics.is_empty() {
            let args: Vec<String> = t
                .generics
                .iter()
                .map(|g| match g {
                    GenericParam::Lifetime(n, _) => format!("'{n}"),
                    GenericParam::Type(n, ..) | GenericParam::Const(n, ..) => n.clone(),
                })
                .collect();
            me = format!("{me}<{}>", args.join(", "));
        }
        let me_ty = own_type(&t.name, &t.generics);
        for m in &t.members {
            if let Member::Op(f) = m {
                self.op_impl(t.cfg, &[], &t.generics, &t.preds, &me_ty, f);
            }
        }
        if t.members.iter().any(|m| !matches!(m, Member::Op(_))) {
            if let Some(c) = t.cfg {
                self.attr(c);
            }
            self.w("impl");
            self.generics(&[lifetimes.clone(), others.clone()].concat());
            self.w(&format!(" {me}"));
            self.preds(&t.preds);
            self.members(&t.members);
        }
        for i in &t.impls {
            if let Some(d) = i.doc {
                self.w(&format!("/// {d}\n"));
            }
            if let Some(c) = t.cfg {
                self.attr(c);
            }
            if i.is_unsafe {
                self.w("unsafe ");
            }
            self.w("impl");
            let (own_lifetimes, own_others): (Vec<GenericParam>, Vec<GenericParam>) =
                i.generics.iter().cloned().partition(|g| matches!(g, GenericParam::Lifetime(..)));
            self.generics(&[lifetimes.clone(), own_lifetimes, others.clone(), own_others].concat());
            self.w(" ");
            self.trait_ref(&i.trait_ref);
            self.w(&format!(" for {me}"));
            self.preds(&[t.preds.clone(), i.preds.clone()].concat());
            self.members(&i.members);
        }
    }

    fn trait_def(&mut self, t: &TraitDef) {
        self.attrs(&t.attrs);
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
        self.preds(&t.preds);
        let Some(ty) = &t.for_ty else {
            self.members(&t.members);
            return;
        };
        // An extension trait (spec 6): the trait declares the functions,
        // and its impl for the type, right after it, has their bodies.
        let declared: Vec<Member> = t
            .members
            .iter()
            .map(|m| match m {
                Member::Fn(f) => Member::Fn(extension_half(f, true)),
                _ => panic!("an extension trait with more than functions: {m:?}"),
            })
            .collect();
        self.members(&declared);
        let cfgs: Vec<Attr> = t.attrs.iter().filter(|a| is_cfg(a)).copied().collect();
        self.attrs(&cfgs);
        if t.is_unsafe {
            self.w("unsafe ");
        }
        self.w("impl");
        self.generics(&t.generics.iter().map(without_default).collect::<Vec<_>>());
        self.w(" ");
        self.ty(&own_type(&t.name, &t.generics));
        self.w(" for ");
        self.ty(ty);
        self.preds(&t.preds);
        let bodies: Vec<Member> = t
            .members
            .iter()
            .map(|m| match m {
                Member::Fn(f) => Member::Fn(extension_half(f, false)),
                _ => unreachable!("checked above"),
            })
            .collect();
        self.members(&bodies);
    }

    /// The impl, then one per operator function, each with the block's
    /// attributes; its doc comments go on the first impl written (spec 6).
    fn impl_def(&mut self, i: &ImplDef) {
        let ops: Vec<&Func> = i
            .members
            .iter()
            .filter_map(|m| match m {
                Member::Op(f) => Some(f),
                _ => None,
            })
            .collect();
        let inherent = ops.is_empty() || i.members.iter().any(|m| !matches!(m, Member::Op(_)));
        if inherent {
            self.attrs(&i.attrs);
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
            self.ty(&i.self_ty);
            self.preds(&i.preds);
            self.members(&i.members);
        }
        for (n, f) in ops.into_iter().enumerate() {
            let docs = n == 0 && !inherent;
            let attrs: Vec<Attr> = i.attrs.iter().filter(|a| docs || !is_doc(a)).cloned().collect();
            self.op_impl(None, &attrs, &i.generics, &i.preds, &i.self_ty, f);
        }
    }

    /// The impl an operator function is (spec 6): the attributes of the
    /// type or the block around it, then the function's `cfg`; the
    /// parameters and `where` clauses of both. Its other attributes and
    /// its doc comments stay on the method.
    fn op_impl(&mut self, cfg: Option<&str>, attrs: &[Attr], generics: &[GenericParam], preds: &[Pred], me: &Type, f: &Func) {
        let Some(op) = op_impl(f) else { panic!("an operator function the table does not allow: {f:?}") };
        if let Some(c) = cfg {
            self.attr(c);
        }
        self.attrs(attrs);
        let (cfgs, rest): (Vec<Attr>, Vec<Attr>) = f.attrs.iter().cloned().partition(is_cfg);
        self.attrs(&cfgs);
        self.w("impl");
        self.generics(&joined_params(generics, &f.generics));
        self.w(&format!(" {}", op.path));
        if let Some(t) = &op.arg {
            self.w("<");
            self.ty(t);
            self.w(">");
        }
        self.w(" for ");
        if op.for_ref {
            self.w("&");
        }
        self.ty(me);
        self.preds(&[preds, &f.preds].concat());
        self.w(" { ");
        if let Some(t) = &op.output {
            self.w("type Output = ");
            self.ty(t);
            self.w("; ");
        }
        let method = Func {
            attrs: rest,
            name: op.method.clone(),
            public: None,
            quals: Quals::default(),
            generics: Vec::new(),
            receiver: Some(op.receiver),
            params: f.params.clone(),
            ret: f.ret.clone(),
            preds: Vec::new(),
            body: f.body.clone(),
        };
        self.func(&method);
        self.w(" }\n");
    }

    fn self_param(&mut self, r: &Receiver) {
        match r {
            Receiver::Ref => self.w("&self"),
            Receiver::RefMut => self.w("&mut self"),
            Receiver::Own => self.w("self"),
            Receiver::OwnMut => self.w("mut self"),
            Receiver::RefLife(l, mutable) => self.w(&format!("&'{l} {}self", if *mutable { "mut " } else { "" })),
            Receiver::Typed(t) => {
                self.w("self: ");
                self.ty(t);
            }
        }
    }

    fn func(&mut self, f: &Func) {
        self.attrs(&f.attrs);
        self.public(f.public);
        let q = &f.quals;
        for (on, word) in [(q.is_const, "const "), (q.is_async, "async "), (q.is_unsafe, "unsafe ")] {
            if on {
                self.w(word);
            }
        }
        if let Some(abi) = q.abi {
            self.w(abi);
            self.w(" ");
        }
        self.w(&format!("fn {}", ident(&f.name)));
        self.generics(&f.generics);
        self.w("(");
        if let Some(r) = &f.receiver {
            self.self_param(r);
        }
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 || f.receiver.is_some() {
                self.w(", ");
            }
            self.attrs(&p.attrs);
            self.pat(&p.pat);
            self.w(": ");
            self.ty(&p.ty);
        }
        self.w(")");
        if let Some(ret) = &f.ret {
            self.w(" -> ");
            self.ty(ret);
        }
        self.preds(&f.preds);
        self.w(" ");
        let value = f.ret.is_some();
        match &f.body {
            Body::Block(b) => self.block(b, value),
            Body::Expr(e) => {
                self.w("{ ");
                self.value(e, value);
                self.w(" }");
            }
            Body::Decl => self.w(";"),
        }
    }

    fn generics(&mut self, ps: &[GenericParam]) {
        if ps.is_empty() {
            return;
        }
        self.w("<");
        for (i, p) in ps.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match p {
                GenericParam::Lifetime(n, bounds) => {
                    self.w(&format!("'{n}"));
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
                        self.ty(t);
                    }
                }
                GenericParam::Const(n, t, default) => {
                    self.w(&format!("const {n}: "));
                    self.ty(t);
                    if let Some(v) = default {
                        self.w(&format!(" = {v}"));
                    }
                }
            }
        }
        self.w(">");
    }

    fn lifetime_bounds(&mut self, bounds: &[Lifetime]) {
        for (i, l) in bounds.iter().enumerate() {
            self.w(if i == 0 { ": " } else { " + " });
            self.lifetime(l);
        }
    }

    fn preds(&mut self, preds: &[Pred]) {
        for (i, p) in preds.iter().enumerate() {
            self.w(if i == 0 { " where " } else { ", " });
            match p {
                Pred::Type(t, bounds) => {
                    self.ty(t);
                    self.w(": ");
                    self.bounds(bounds);
                }
                Pred::Lifetime(n, bounds) => {
                    self.w(&format!("'{n}"));
                    self.lifetime_bounds(bounds);
                }
            }
        }
    }

    fn lifetime(&mut self, l: &Lifetime) {
        match l {
            Lifetime::Static => self.w("'static"),
            Lifetime::Anon { .. } => self.w("'_"),
            Lifetime::Named(n) => self.w(&format!("'{n}")),
        }
    }

    fn bounds(&mut self, bounds: &[Bound]) {
        for (i, b) in bounds.iter().enumerate() {
            if i > 0 {
                self.w(" + ");
            }
            match b {
                Bound::Trait(tr) => self.trait_ref(tr),
                Bound::Maybe(n) => self.w(&format!("?{n}")),
                Bound::Lifetime(l) => self.lifetime(l),
                Bound::Use(args) => {
                    self.w("use<");
                    self.generic_args(args);
                    self.w(">");
                }
                Bound::ForAll(names, tr) => {
                    self.binder(names);
                    self.trait_ref(tr);
                }
            }
        }
    }

    fn binder(&mut self, names: &[String]) {
        let names: Vec<String> = names.iter().map(|n| format!("'{n}")).collect();
        self.w(&format!("for<{}> ", names.join(", ")));
    }

    fn trait_ref(&mut self, tr: &TraitRef) {
        match tr {
            TraitRef::Path(segs, args) => {
                self.w(&segs.join("::"));
                if !args.is_empty() {
                    self.w("<");
                    self.generic_args(args);
                    self.w(">");
                }
            }
            TraitRef::Fn(name, args, ret) => {
                self.w(name);
                self.w("(");
                self.types(args);
                self.w(")");
                if let Some(r) = ret {
                    self.w(" -> ");
                    self.no_bounds(r);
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
                GenericArg::Type(t) => self.ty(t),
                GenericArg::Lifetime(l) => self.lifetime(l),
                GenericArg::Binding(n, t) => {
                    self.w(&format!("{n} = "));
                    self.ty(t);
                }
                GenericArg::Constraint(n, bounds) => {
                    self.w(&format!("{n}: "));
                    self.bounds(bounds);
                }
                GenericArg::Const(c) => self.w(c),
            }
        }
    }

    /// A type where Rust takes one without bounds.
    fn no_bounds(&mut self, t: &Type) {
        if bare_bounds(t) {
            self.w("(");
            self.ty(t);
            self.w(")");
        } else {
            self.ty(t);
        }
    }

    pub fn ty(&mut self, t: &Type) {
        match t {
            Type::Name(n) => self.w(n),
            Type::Path(segs) => self.w(&segs.join("::")),
            Type::Generic(segs, args) => {
                self.w(&segs.join("::"));
                self.w("<");
                self.generic_args(args);
                self.w(">");
            }
            Type::Option(t) => {
                self.w("Option<");
                self.ty(t);
                self.w(">");
            }
            Type::Result(t, e) => {
                self.w("Result<");
                self.ty(t);
                self.w(", ");
                self.ty(e);
                self.w(">");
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
                self.no_bounds(inner);
            }
            Type::Ptr { mutable, inner } => {
                self.w(if *mutable { "*mut " } else { "*const " });
                self.no_bounds(inner);
            }
            Type::Slice(t) => {
                self.w("[");
                self.ty(t);
                self.w("]");
            }
            Type::Array(t, n) => {
                self.w("[");
                self.ty(t);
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
            Type::FnPtr(f) => {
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
                        self.w(&format!("{n}: "));
                    }
                    self.ty(t);
                }
                if f.variadic {
                    self.w(", ...");
                }
                self.w(")");
                if let Some(r) = &f.ret {
                    self.w(" -> ");
                    self.no_bounds(r);
                }
            }
            Type::Dyn(bounds) => {
                self.w("dyn ");
                self.bounds(bounds);
            }
            Type::Impl(bounds) => {
                self.w("impl ");
                self.bounds(bounds);
            }
            Type::ForAll(names, inner) => {
                self.binder(names);
                self.ty(inner);
            }
            Type::Qualified(of, tr, name) => {
                self.w("<");
                self.ty(of);
                self.w(" as ");
                self.trait_ref(tr);
                self.w(&format!(">::{name}"));
            }
            Type::Paren(t) => {
                self.w("(");
                self.ty(t);
                self.w(")");
            }
            Type::Never => self.w("!"),
            Type::Infer => self.w("_"),
        }
    }

    fn types(&mut self, ts: &[Type]) {
        for (i, t) in ts.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.ty(t);
        }
    }

    fn lit(&mut self, l: &Lit) {
        match l {
            Lit::Text(t) => self.w(t),
            Lit::Bool(b) => self.w(if *b { "true" } else { "false" }),
        }
    }

    fn path(&mut self, segs: &[String]) {
        let names: Vec<String> = segs.iter().map(|s| ident(s)).collect();
        self.w(&names.join("::"));
    }

    pub fn pat(&mut self, p: &Pat) {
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
                self.w(&ident(name));
                if let Some(sub) = sub {
                    self.w(" @ ");
                    self.pat_operand(sub);
                }
            }
            Pat::Lit(l) => self.lit(l),
            Pat::Neg(t) => self.w(&format!("-{t}")),
            Pat::Tuple(ps) => {
                self.w("(");
                self.pats(ps);
                if ps.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            Pat::TupleStruct(path, ps) => {
                self.pat_path(path);
                self.w("(");
                self.pats(ps);
                self.w(")");
            }
            Pat::Struct(path, fields, rest) => {
                self.pat_path(path);
                self.w(" { ");
                for (i, f) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    for a in &f.attrs {
                        self.w(a.rust);
                        self.w(" ");
                    }
                    if f.pat.is_none() {
                        if f.by_ref {
                            self.w("ref ");
                        }
                        if f.mutable {
                            self.w("mut ");
                        }
                    }
                    self.w(&ident(&f.name));
                    if let Some(pat) = &f.pat {
                        self.w(": ");
                        self.pat(pat);
                    }
                }
                if *rest {
                    self.w(if fields.is_empty() { ".." } else { ", .." });
                }
                self.w(" }");
            }
            Pat::Path(path) => self.pat_path(path),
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

    /// A path in a pattern. A test is written in its module and sits in
    /// `rim_tests`: a path that goes past the module goes up once more.
    fn pat_path(&mut self, segs: &[String]) {
        if self.in_test && segs.first().is_some_and(|s| s == "super") {
            self.w("super::");
        }
        self.path(segs);
    }

    fn range_end(&mut self, e: &RangeEnd) {
        match e {
            RangeEnd::Lit(t) => self.w(t),
            RangeEnd::Path(p) => self.pat_path(p),
        }
    }

    /// A pattern after `&` or `@`, where an or-pattern or a range needs
    /// parentheses.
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

    /// A block: `value` says whether its value is used.
    fn block(&mut self, b: &Block, value: bool) {
        self.block_then(b, value, None);
    }

    /// A block, with `tail` before its `}`.
    fn block_then(&mut self, b: &Block, value: bool, tail: Option<&str>) {
        self.w("{ ");
        let n = b.stmts.len();
        for (i, s) in b.stmts.iter().enumerate() {
            let last = i + 1 == n;
            match s {
                Stmt::Let { attrs, pat, ty, init, els } => {
                    self.attrs(attrs);
                    self.w("let ");
                    self.pat(pat);
                    if let Some(t) = ty {
                        self.w(": ");
                        self.ty(t);
                    }
                    if let Some(e) = init {
                        self.w(" = ");
                        self.sub(e);
                    }
                    if let Some(els) = els {
                        self.w(" else ");
                        self.block(els, false);
                    }
                    self.w("; ");
                }
                Stmt::Expr(e) if last && value => self.value(e, true),
                // A statement that ends in a block needs no `;`, where the
                // block's value is not used. Where it is, the `;` says that
                // this is no value: a last `()` follows.
                Stmt::Expr(e) if !value && block_like(e) => {
                    self.value(e, false);
                    self.w(" ");
                }
                Stmt::Expr(e) => {
                    self.value(e, false);
                    self.w("; ");
                }
                Stmt::Discard(e) => {
                    self.w("_ = ");
                    self.sub(e);
                    self.w("; ");
                }
                Stmt::Unit => {}
                Stmt::Item(item) => {
                    let script_main = std::mem::take(&mut self.script_main);
                    self.item(item);
                    self.script_main = script_main;
                    self.w(" ");
                }
                // Where the block's value is used, a last `()` makes the
                // Rust before it a statement (spec 7): an expression at the
                // end of the lines takes a `;`, which is no statement at all
                // after a `;` or an item. It goes on a line of its own, after
                // any comment.
                Stmt::Raw(lines) => {
                    self.raw_lines(lines);
                    if value {
                        self.w("; ");
                    }
                }
            }
        }
        if let Some(tail) = tail {
            self.w(tail);
        }
        self.w("}");
    }

    /// An expression in a place of its own: a statement, a block's value,
    /// a body. `value` says whether its value is used, which matters to the
    /// blocks inside it. A macro called with braces at the start of a
    /// statement is a statement of its own to Rust, unless `.` or `?`
    /// follows it, so the expression goes in parentheses when more of it
    /// follows.
    fn value(&mut self, e: &Expr, value: bool) {
        let start = self.out.len();
        let outer = (self.stmt_start.replace(start), self.braced_end.take());
        self.value_in(e, value);
        if let Some(end) = self.braced_end.take() {
            let rest = &self.out[end..];
            let goes_on = rest.starts_with('?') || (rest.starts_with('.') && !rest.starts_with(".."));
            if !rest.is_empty() && !goes_on {
                self.out.insert(start, '(');
                self.out.push(')');
            }
        }
        (self.stmt_start, self.braced_end) = outer;
    }

    fn value_in(&mut self, e: &Expr, value: bool) {
        match e {
            Expr::If(c, then, els) => self.if_else(c, then, els.as_ref(), value),
            // Used as a statement, its branches are statements: spec 7.
            Expr::IfThen(c, a, b) => {
                let end = if value { " }" } else { "; }" };
                self.w("if ");
                self.cond(c);
                self.w(" { ");
                self.value(a, value);
                self.w(end);
                // `else if`, as the `else` of an `if` with blocks is written.
                if matches!(**b, Expr::IfThen(..)) {
                    self.w(" else ");
                    self.value(b, value);
                } else {
                    self.w(" else { ");
                    self.value(b, value);
                    self.w(end);
                }
            }
            Expr::Match(x, arms) => self.match_arms(x, arms, value),
            Expr::Do { label, body } => {
                self.label(label);
                self.block(body, value);
            }
            Expr::Unsafe(b) => {
                self.w("unsafe ");
                self.block(b, value);
            }
            Expr::ConstBlock(b) => {
                self.w("const ");
                self.block(b, value);
            }
            Expr::Assign(a, b) => {
                self.place(a);
                self.w(" = ");
                self.sub(b);
            }
            Expr::Compound(op, a, b) => {
                self.place(a);
                self.w(&format!(" {}= ", binop(*op)));
                self.sub(b);
            }
            _ => self.expr(e),
        }
    }

    fn label(&mut self, label: &Option<String>) {
        if let Some(l) = label {
            self.w(&format!("'{l}: "));
        }
    }

    /// The left side of an assignment, which takes no parentheses.
    fn place(&mut self, e: &Expr) {
        self.expr(e);
    }

    /// What goes before `.`: a number in parentheses, unless its suffix
    /// ends it.
    fn receiver(&mut self, e: &Expr) {
        if bare_number(e) {
            self.w("(");
            self.expr(e);
            self.w(")");
        } else {
            self.sub(e);
        }
    }

    /// An operand: in parentheses unless it cannot need them.
    fn sub(&mut self, e: &Expr) {
        if atomic(e) {
            self.expr(e);
        } else {
            self.w("(");
            self.value(e, true);
            self.w(")");
        }
    }

    fn cond(&mut self, c: &Cond) {
        match c {
            Cond::Expr(e) => self.sub(e),
            Cond::Let(parts) => {
                for (i, part) in parts.iter().enumerate() {
                    if i > 0 {
                        self.w(" && ");
                    }
                    match part {
                        CondPart::Expr(e) => self.sub(e),
                        CondPart::Let(p, e) => {
                            self.w("let ");
                            self.pat(p);
                            self.w(" = ");
                            self.sub(e);
                        }
                    }
                }
            }
        }
    }

    /// `if` clauses in a row, which are one condition (spec 7).
    fn conds(&mut self, conds: &[&Cond]) {
        for (i, c) in conds.iter().enumerate() {
            if i > 0 {
                self.w(" && ");
            }
            self.cond(c);
        }
    }

    /// `vec(e for p in it ...)`: a block that fills a `Vec` in loops, each
    /// `for` inside the one before, each run of `if`s around the rest
    /// (spec 7).
    fn eager(&mut self, element: &Expr, clauses: &[Clause]) {
        let out = self.fresh("out");
        if let [Clause::For(pat, iter)] = clauses {
            // One loop and no filter: the length is known up front.
            let name = self.fresh("iter");
            self.w(&format!("{{ let {name} = IntoIterator::into_iter("));
            self.sub(iter);
            self.w(&format!("); let mut {out} = Vec::with_capacity({name}.size_hint().0); for "));
            self.pat(pat);
            self.w(&format!(" in {name} {{ {out}.push("));
            self.sub(element);
            self.w(&format!("); }} {out} }}"));
            return;
        }
        self.w(&format!("{{ let mut {out} = Vec::new(); "));
        let mut open = 0;
        let mut i = 0;
        while i < clauses.len() {
            match &clauses[i] {
                Clause::For(pat, iter) => {
                    self.w("for ");
                    self.pat(pat);
                    self.w(" in ");
                    self.sub(iter);
                    i += 1;
                }
                Clause::If(_) => {
                    let mut conds = Vec::new();
                    while let Some(Clause::If(c)) = clauses.get(i) {
                        conds.push(c);
                        i += 1;
                    }
                    self.w("if ");
                    self.conds(&conds);
                }
            }
            self.w(" { ");
            open += 1;
        }
        self.w(&format!("{out}.push("));
        self.sub(element);
        self.w("); ");
        for _ in 0..open {
            self.w("} ");
        }
        self.w(&format!("{out} }}"));
    }

    fn if_else(&mut self, c: &Cond, then: &Block, els: Option<&Else>, value: bool) {
        self.w("if ");
        self.cond(c);
        self.w(" ");
        // Without an `else` there is no value: spec 7.
        self.block(then, value && els.is_some());
        match els {
            None => {}
            Some(Else::Block(b)) => {
                self.w(" else ");
                self.block(b, value);
            }
            Some(Else::If(c, b, more)) => {
                self.w(" else ");
                self.if_else(c, b, more.as_deref(), value);
            }
        }
    }

    fn match_arms(&mut self, x: &Expr, arms: &[Arm], value: bool) {
        self.w("match ");
        self.sub(x);
        self.w(" { ");
        for arm in arms {
            self.attrs(&arm.attrs);
            self.pat(&arm.pat);
            if let Some(g) = &arm.guard {
                self.w(" if ");
                self.sub(g);
            }
            self.w(" => ");
            match &arm.body {
                ArmBody::Expr(e) => self.arm_value(e, value),
                ArmBody::Block(b) => self.block(b, value),
            }
            self.w(", ");
        }
        self.w("}");
    }

    /// The body of an arm written on one line: its value is the arm's.
    fn arm_value(&mut self, e: &Expr, value: bool) {
        match e {
            _ if block_like(e) => self.value(e, value),
            Expr::Assign(..) | Expr::Compound(..) => {
                self.w("{ ");
                self.value(e, false);
                self.w(" }");
            }
            _ if value => self.sub(e),
            // The value of a statement's arm is not used: a block with the
            // expression as its statement says the same.
            _ => {
                self.w("{ ");
                self.value(e, false);
                self.w("; }");
            }
        }
    }

    /// Raw Rust, passed through (spec 10).
    fn raw_lines(&mut self, lines: Raw) {
        for line in lines {
            self.w(raw_rust(line));
            self.w("\n");
        }
    }

    /// A macro call: its path with `::`, its `!` and what follows it
    /// (spec 9). Its arguments are Rust, its tokens as they are.
    fn macro_call(&mut self, path: &[String], args: &MacroArgs) {
        let at_start = self.stmt_start == Some(self.out.len());
        self.w(&format!("{}!", path.join("::")));
        match args {
            MacroArgs::List { brackets, args, comma } => {
                self.w(if *brackets { "[" } else { "(" });
                self.args(args);
                if *comma {
                    self.w(",");
                }
                self.w(if *brackets { "]" } else { ")" });
            }
            MacroArgs::Repeat(x, n) => {
                self.w("[");
                self.sub(x);
                self.w("; ");
                self.sub(n);
                self.w("]");
            }
            MacroArgs::Braces(tokens) => self.w(&format!(" {{ {tokens} }}")),
            MacroArgs::Block(lines) => {
                self.w(" {\n");
                self.raw_lines(lines);
                self.w("}");
            }
        }
        if at_start && matches!(args, MacroArgs::Braces(_) | MacroArgs::Block(_)) {
            self.braced_end = Some(self.out.len());
        }
    }

    /// A macro call where an item is: Rust ends one in parentheses or
    /// brackets with `;`.
    fn macro_item(&mut self, path: &[String], args: &MacroArgs) {
        self.macro_call(path, args);
        if matches!(args, MacroArgs::List { .. } | MacroArgs::Repeat(..)) {
            self.w(";");
        }
        self.w("\n");
    }

    fn args(&mut self, args: &[Expr]) {
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.element(a);
        }
    }

    /// An element of a list or a tuple, or an argument, with what comes
    /// before it: an attribute belongs to all of it, in parentheses where
    /// Rust would give it to the first operand alone.
    fn element(&mut self, e: &Expr) {
        match e {
            Expr::Attributed(a, x) => {
                self.w(a.rust);
                self.w(" ");
                match &**x {
                    Expr::Attributed(..) => self.element(x),
                    // Parentheses that hold an attribute stay, to `normalize`
                    // too; those written there are as good as any.
                    Expr::Paren(x) => {
                        self.w("(");
                        self.value(x, true);
                        self.w(")");
                    }
                    x if one_term(x) => self.value(x, true),
                    x => {
                        self.w("(");
                        self.value(x, true);
                        self.w(")");
                    }
                }
            }
            _ => self.sub(e),
        }
    }

    fn closure_head(&mut self, moves: bool, params: &[(Pat, Option<Type>)]) {
        if moves {
            self.w("move ");
        }
        self.w("|");
        for (i, (p, t)) in params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(p);
            if let Some(t) = t {
                self.w(": ");
                self.ty(t);
            }
        }
        self.w("| ");
    }

    fn format(&mut self, f: &Format) {
        // Code is moved out to arguments of its own, after the explicit
        // ones: the indices of those stay as written.
        let mut text = String::new();
        let mut moved = Vec::new();
        for piece in &f.pieces {
            match piece {
                Piece::Text(t) => text.push_str(&escape_format(t)),
                Piece::Next(spec) => text.push_str(&placeholder("", spec)),
                Piece::Index(i, spec) => text.push_str(&placeholder(&i.to_string(), spec)),
                Piece::Name(n, spec) => text.push_str(&placeholder(n, spec)),
                Piece::Code(e, spec) => {
                    text.push_str(&placeholder(&(f.args.len() + moved.len()).to_string(), spec));
                    moved.push(e);
                }
            }
        }
        self.w(&format!("\"{text}\""));
        for a in f.args.iter().chain(moved) {
            self.w(", ");
            self.sub(a);
        }
        for (n, e) in &f.named {
            self.w(&format!(", {n} = "));
            self.sub(e);
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e {
            Expr::Attributed(..) => self.element(e),
            Expr::Lit(l) => self.lit(l),
            Expr::Local(n) => self.w(&ident(n)),
            Expr::Path(segs) => {
                // A test is written in its module and sits in `rim_tests`:
                // a path that goes past the module goes up once more.
                if self.in_test && segs.first().is_some_and(|s| s.name == "super") {
                    self.w("super::");
                }
                for (i, s) in segs.iter().enumerate() {
                    if i > 0 {
                        self.w("::");
                    }
                    self.w(&ident(&s.name));
                    if !s.args.is_empty() {
                        self.w("::<");
                        self.types(&s.args);
                        self.w(">");
                    }
                }
            }
            Expr::Paren(inner) => self.sub(inner),
            Expr::Trailing { call, .. } => self.expr(call),
            Expr::Unary(op, x) => {
                self.w(match op {
                    UnOp::Neg => "-",
                    UnOp::Deref => "*",
                    UnOp::Not => "!",
                });
                self.sub(x);
            }
            Expr::Ref { raw, mutable, expr } => {
                self.w(match (raw, mutable) {
                    (true, true) => "&raw mut ",
                    (true, false) => "&raw const ",
                    (false, true) => "&mut ",
                    (false, false) => "&",
                });
                self.sub(expr);
            }
            Expr::Binary(op, a, b) => {
                self.sub(a);
                self.w(&format!(" {} ", binop(*op)));
                self.sub(b);
            }
            Expr::Cast(x, t) => {
                self.sub(x);
                self.w(" as ");
                self.ty(t);
            }
            Expr::Range { start, end, inclusive } => {
                if let Some(s) = start {
                    self.sub(s);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(e) = end {
                    self.sub(e);
                }
            }
            Expr::Assign(..) | Expr::Compound(..) => {
                self.w("{ ");
                self.value(e, false);
                self.w(" }");
            }
            Expr::Call(f, args) => {
                self.sub(f);
                self.w("(");
                self.args(args);
                self.w(")");
            }
            Expr::Macro(path, args) => self.macro_call(path, args),
            Expr::Method { recv, name, args_ty, args } => {
                self.receiver(recv);
                self.w(&format!(".{}", ident(name)));
                if !args_ty.is_empty() {
                    self.w("::<");
                    self.types(args_ty);
                    self.w(">");
                }
                self.w("(");
                self.args(args);
                self.w(")");
            }
            Expr::Field(x, n) => {
                self.receiver(x);
                self.w(&format!(".{}", ident(n)));
            }
            Expr::TupleField(x, i) => {
                self.receiver(x);
                self.w(&format!(".{i}"));
            }
            Expr::Index(x, i) => {
                self.sub(x);
                self.w("[");
                self.sub(i);
                self.w("]");
            }
            Expr::Try(x) => {
                self.sub(x);
                self.w("?");
            }
            Expr::Pipe(value, target) => self.expr(&pipe_call(value, target)),
            Expr::Comprehension { eager: true, element, clauses, .. } => self.eager(element, clauses),
            Expr::Comprehension { eager: false, moves, element, clauses, .. } => {
                let Some((Clause::For(pat, iter), rest)) = clauses.split_first() else {
                    unreachable!("a comprehension starts with `for`")
                };
                // Spelled as `for` calls it (spec 7).
                self.w("IntoIterator::into_iter(");
                self.sub(iter);
                self.w(")");
                let conds: Vec<&Cond> = rest
                    .iter()
                    .map(|c| match c {
                        Clause::If(c) => c,
                        Clause::For(..) => unreachable!("a lazy comprehension has one `for`"),
                    })
                    .collect();
                self.w(if conds.is_empty() { ".map(" } else { ".filter_map(" });
                // A closure, which a `return` would leave: none is made there.
                let script_main = std::mem::take(&mut self.script_main);
                self.closure_head(*moves, &[(pat.clone(), None)]);
                if conds.is_empty() {
                    self.sub(element);
                } else {
                    self.w("if ");
                    self.conds(&conds);
                    self.w(" { Some(");
                    self.sub(element);
                    self.w(") } else { None }");
                }
                self.script_main = script_main;
                self.w(")");
            }
            // A `return` in a closure is the closure's.
            Expr::Closure { moves, params, ret, body } => {
                let script_main = std::mem::take(&mut self.script_main);
                self.closure_head(*moves, params);
                if let Some(r) = ret {
                    self.w("-> ");
                    self.ty(r);
                    self.w(" { ");
                    self.value(body, true);
                    self.w(" }");
                } else {
                    self.sub(body);
                }
                self.script_main = script_main;
            }
            // `|it| it.x`, its parameter named as no word of the file is,
            // the same in a shorthand inside another (spec 7).
            Expr::Shorthand(body) => {
                let script_main = std::mem::take(&mut self.script_main);
                let it = self.fresh("it");
                self.w(&format!("|{it}| "));
                self.sub(body);
                self.script_main = script_main;
            }
            Expr::It => {
                let it = self.fresh("it");
                self.w(&it);
            }
            Expr::ClosureBlock { moves, params, ret, body } => {
                let script_main = std::mem::take(&mut self.script_main);
                self.closure_head(*moves, params);
                if let Some(r) = ret {
                    self.w("-> ");
                    self.ty(r);
                    self.w(" ");
                }
                self.block(body, true);
                self.script_main = script_main;
            }
            Expr::If(..) | Expr::IfThen(..) | Expr::Match(..) | Expr::Do { .. } | Expr::Unsafe(_) | Expr::ConstBlock(_) => {
                self.value(e, true)
            }
            // Its last line is its value, and a `return` in it is its own,
            // as a closure's (spec 7, 12).
            Expr::Async { moves, body } => {
                let script_main = std::mem::take(&mut self.script_main);
                self.w(if *moves { "async move " } else { "async " });
                self.block(body, true);
                self.script_main = script_main;
            }
            Expr::ConstLine(x) => {
                self.w("const { ");
                self.value(x, true);
                self.w(" }");
            }
            Expr::Await(x) => {
                self.sub(x);
                self.w(".await");
            }
            Expr::MatchNone(x) => {
                self.w("match ");
                self.sub(x);
                self.w(" {}");
            }
            Expr::While { label, cond, body } => {
                self.label(label);
                self.w("while ");
                self.cond(cond);
                self.w(" ");
                self.block(body, false);
            }
            Expr::For { label, pat, iter, body } => {
                self.label(label);
                self.w("for ");
                self.pat(pat);
                self.w(" in ");
                self.sub(iter);
                self.w(" ");
                self.block(body, false);
            }
            Expr::Loop { label, body } => {
                self.label(label);
                self.w("loop ");
                self.block(body, false);
            }
            Expr::Break { label, value } => {
                self.w("break");
                if let Some(l) = label {
                    self.w(&format!(" '{l}"));
                }
                if let Some(v) = value {
                    self.w(" ");
                    self.sub(v);
                }
            }
            Expr::Continue(label) => {
                self.w("continue");
                if let Some(l) = label {
                    self.w(&format!(" '{l}"));
                }
            }
            Expr::Return(v) => {
                self.w("return");
                match v {
                    Some(v) => {
                        self.w(" ");
                        self.sub(v);
                    }
                    // Out of a program's `main` (spec 12).
                    None if self.script_main => self.w(" Ok(())"),
                    None => {}
                }
            }
            Expr::Struct { path, fields, base } => {
                self.path(path);
                self.w(" { ");
                for (i, FieldInit { attr, name, value }) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    if let Some(a) = attr {
                        self.w(a.rust);
                        self.w(" ");
                    }
                    self.w(&ident(name));
                    if let Some(v) = value {
                        self.w(": ");
                        self.sub(v);
                    }
                }
                if let Some(b) = base {
                    if !fields.is_empty() {
                        self.w(", ");
                    }
                    self.w("..");
                    self.sub(b);
                }
                self.w(" }");
            }
            Expr::Tuple(items) => {
                self.w("(");
                self.args(items);
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            Expr::Array(items) => {
                self.w("[");
                self.args(items);
                self.w("]");
            }
            Expr::Repeat(v, n) => {
                self.w("[");
                self.sub(v);
                self.w("; ");
                self.sub(n);
                self.w("]");
            }
            Expr::FString(f) => {
                self.w("format!(");
                self.format(f);
                self.w(")");
            }
            Expr::FormatCall(m, f) => {
                self.w(&format!("{}!(", format_macro(*m)));
                self.format(f);
                self.w(")");
            }
            Expr::Vec(items) => {
                self.w("vec![");
                self.args(items);
                self.w("]");
            }
            Expr::Builtin(name, args) => {
                self.w(&format!("{name}!("));
                self.args(args);
                self.w(")");
            }
            Expr::AssertEq(a, b) => {
                self.w("assert_eq!(");
                self.sub(a);
                self.w(", ");
                self.sub(b);
                self.w(")");
            }
            Expr::Matches(x, p, guard) => {
                self.w("matches!(");
                self.sub(x);
                self.w(", ");
                self.pat(p);
                if let Some(g) = guard {
                    self.w(" if ");
                    self.sub(g);
                }
                self.w(")");
            }
        }
    }
}

pub fn binop(op: BinOp) -> &'static str {
    match op {
        BinOp::Or => "||",
        BinOp::And => "&&",
        BinOp::Eq => "==",
        BinOp::Ne => "!=",
        BinOp::Lt => "<",
        BinOp::Le => "<=",
        BinOp::Gt => ">",
        BinOp::Ge => ">=",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::BitAnd => "&",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
    }
}

pub fn format_macro(m: FormatMacro) -> &'static str {
    match m {
        FormatMacro::Print => "print",
        FormatMacro::Println => "println",
        FormatMacro::Eprint => "eprint",
        FormatMacro::Eprintln => "eprintln",
        FormatMacro::Format => "format",
        FormatMacro::Panic => "panic",
    }
}

/// Literal text inside a format string: Rust's escapes, and braces doubled.
pub fn escape_format(t: &str) -> String {
    let mut out = String::new();
    for c in t.chars() {
        match c {
            '{' => out.push_str("{{"),
            '}' => out.push_str("}}"),
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            // Written as an escape, whose braces are no placeholder (spec 9).
            '\u{1f}' | '\u{17d2}' => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn placeholder(arg: &str, spec: &str) -> String {
    if spec.is_empty() { format!("{{{arg}}}") } else { format!("{{{arg}:{spec}}}") }
}
