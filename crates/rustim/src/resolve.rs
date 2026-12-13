//! Lexical scope tracking and the name-based classifications the emitter needs.
//!
//! Rustim has no type checker, so everything here is decided from the text:
//! which names are local bindings, which names a file defines or imports, and
//! what a dotted name denotes (a value, a module or a type).

use std::collections::HashSet;

use crate::ast::*;
use crate::parser::{PRIMITIVES, is_all_caps, is_capitalized, is_type_name};

/// What a path-like expression denotes. This decides whether the next `.`
/// is field access or a `::` path step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Value,
    Module,
    Type,
}

/// Std macros that are called like functions, without `!`.
pub const BUILTINS: &[&str] = &[
    "print", "println", "eprint", "eprintln", "format", "panic", "assert", "assert_eq", "assert_ne",
    "debug_assert", "debug_assert_eq", "debug_assert_ne", "todo", "unimplemented", "unreachable",
    "vec", "write", "writeln", "dbg",
];

/// For a formatting builtin, the index of its format string argument.
pub fn format_arg_index(name: &str) -> Option<usize> {
    match name {
        "print" | "println" | "eprint" | "eprintln" | "format" | "panic" | "todo" | "unimplemented"
        | "unreachable" => Some(0),
        "write" | "writeln" | "assert" | "debug_assert" => Some(1),
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => Some(2),
        _ => None,
    }
}

/// The shape of an operator function, which decides how it is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OperatorKind {
    /// `fn +(own self, other: T) -> R`
    Binary,
    /// `fn -(own self) -> R`
    Unary,
    /// `fn +=(mut self, other: T)`
    Assign,
    /// `fn [](self, i: I) -> &R`
    Index,
    /// `fn ==(self, other: &T) -> bool`
    Equal,
}

/// The trait and method that an operator function stands for.
#[derive(Clone, Copy, Debug)]
pub struct Operator {
    pub kind: OperatorKind,
    pub trait_path: &'static str,
    pub method: &'static str,
}

/// The names an operator function can have.
pub const OPERATOR_NAMES: &[&str] = &[
    "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "+=", "-=", "*=", "/=", "%=", "&=", "|=",
    "^=", "<<=", ">>=", "==", "[]", "not",
];

/// Look up an operator function by its name and the number of parameters
/// after the receiver.
pub fn operator(name: &str, params: usize) -> Option<Operator> {
    use OperatorKind::*;
    let (kind, trait_path, method) = match (name, params) {
        ("+", 1) => (Binary, "core::ops::Add", "add"),
        ("-", 1) => (Binary, "core::ops::Sub", "sub"),
        ("*", 1) => (Binary, "core::ops::Mul", "mul"),
        ("/", 1) => (Binary, "core::ops::Div", "div"),
        ("%", 1) => (Binary, "core::ops::Rem", "rem"),
        ("&", 1) => (Binary, "core::ops::BitAnd", "bitand"),
        ("|", 1) => (Binary, "core::ops::BitOr", "bitor"),
        ("^", 1) => (Binary, "core::ops::BitXor", "bitxor"),
        ("<<", 1) => (Binary, "core::ops::Shl", "shl"),
        (">>", 1) => (Binary, "core::ops::Shr", "shr"),
        ("-", 0) => (Unary, "core::ops::Neg", "neg"),
        ("not", 0) => (Unary, "core::ops::Not", "not"),
        ("+=", 1) => (Assign, "core::ops::AddAssign", "add_assign"),
        ("-=", 1) => (Assign, "core::ops::SubAssign", "sub_assign"),
        ("*=", 1) => (Assign, "core::ops::MulAssign", "mul_assign"),
        ("/=", 1) => (Assign, "core::ops::DivAssign", "div_assign"),
        ("%=", 1) => (Assign, "core::ops::RemAssign", "rem_assign"),
        ("&=", 1) => (Assign, "core::ops::BitAndAssign", "bitand_assign"),
        ("|=", 1) => (Assign, "core::ops::BitOrAssign", "bitor_assign"),
        ("^=", 1) => (Assign, "core::ops::BitXorAssign", "bitxor_assign"),
        ("<<=", 1) => (Assign, "core::ops::ShlAssign", "shl_assign"),
        (">>=", 1) => (Assign, "core::ops::ShrAssign", "shr_assign"),
        ("[]", 1) => (Index, "core::ops::Index", "index"),
        ("==", 1) => (Equal, "core::cmp::PartialEq", "eq"),
        _ => return None,
    };
    Some(Operator { kind, trait_path, method })
}

#[derive(Default)]
pub struct Scopes {
    locals: Vec<HashSet<String>>,
    /// Functions declared, or imported by name, in each block that is open,
    /// next to `locals`: they are seen in the whole of their block.
    block_fns: Vec<HashSet<String>>,
    /// Functions defined in the file and names it imports explicitly. These
    /// shadow the builtin macros of the same name.
    file_names: HashSet<String>,
    /// Types the file declares. Only the ones whose spelling does not
    /// already say "type" matter.
    file_types: HashSet<String>,
    /// Constants and statics the file declares.
    file_values: HashSet<String>,
    /// The same, with the name of the module that declares them (`crate`
    /// at the top), for a path such as `cfg.limit`.
    module_values: HashSet<(String, String)>,
    /// Constants and statics declared in each block that is open, next to
    /// `locals`: they are values in the whole block, items in it included.
    block_values: Vec<HashSet<String>>,
}

impl Scopes {
    pub fn for_file(file: &File) -> Self {
        let mut scopes = Scopes::default();
        collect_names(&file.items, "crate", &mut scopes);
        scopes
    }

    pub fn push(&mut self) {
        self.locals.push(HashSet::new());
        self.block_fns.push(HashSet::new());
        self.block_values.push(HashSet::new());
    }

    pub fn pop(&mut self) {
        self.locals.pop();
        self.block_fns.pop();
        self.block_values.pop();
    }

    /// Note the functions that the statements of a block declare or import
    /// by name, which shadow a builtin macro anywhere in the block.
    pub fn declare_block_items(&mut self, stmts: &[Stmt]) {
        let mut names = HashSet::new();
        let mut values = HashSet::new();
        for stmt in stmts {
            if let StmtKind::Item(item) = &stmt.kind {
                match &item.kind {
                    ItemKind::Fn(f) => {
                        names.insert(f.name.clone());
                    }
                    ItemKind::Extern { items, .. } => names.extend(item_fn_names(items)),
                    ItemKind::Use(tree) => collect_use(tree, None, &mut names),
                    ItemKind::Const { name, .. } | ItemKind::Static { name, .. } => {
                        values.insert(name.clone());
                    }
                    _ => {}
                }
            }
        }
        if self.block_fns.is_empty() {
            self.push();
        }
        self.block_fns.last_mut().unwrap().extend(names);
        self.block_values.last_mut().unwrap().extend(values);
    }

    /// Set aside the locals of the bodies around, for an item inside one,
    /// which does not see them; the items of those blocks it does see.
    /// `restore_locals` puts them back.
    pub fn hide_locals(&mut self) -> Vec<HashSet<String>> {
        let open = self.locals.len();
        std::mem::replace(&mut self.locals, vec![HashSet::new(); open])
    }

    pub fn restore_locals(&mut self, locals: Vec<HashSet<String>>) {
        self.locals = locals;
    }

    pub fn declare(&mut self, name: &str) {
        if self.locals.is_empty() {
            self.locals.push(HashSet::new());
        }
        self.locals.last_mut().unwrap().insert(name.to_string());
    }

    pub fn is_local(&self, name: &str) -> bool {
        self.locals.iter().any(|s| s.contains(name))
    }

    pub fn is_builtin_macro(&self, name: &str) -> bool {
        BUILTINS.contains(&name)
            && !self.is_local(name)
            && !self.file_names.contains(name)
            && !self.block_fns.iter().any(|s| s.contains(name))
    }

    pub fn declare_pattern(&mut self, pat: &Pat) {
        match &pat.kind {
            PatKind::Binding { name, sub, .. } => {
                self.declare(name);
                if let Some(sub) = sub {
                    self.declare_pattern(sub);
                }
            }
            PatKind::TupleStruct { pats, .. } | PatKind::Tuple(pats) | PatKind::Slice(pats) | PatKind::Or(pats) => {
                for p in pats {
                    self.declare_pattern(p);
                }
            }
            PatKind::Struct { fields, .. } => {
                for (_, name, sub) in fields {
                    match sub {
                        Some(p) => self.declare_pattern(p),
                        None => self.declare(name),
                    }
                }
            }
            PatKind::Ref { pat, .. } | PatKind::Paren(pat) => self.declare_pattern(pat),
            PatKind::Wild | PatKind::Rest | PatKind::Lit(_) | PatKind::Range { .. } | PatKind::Path(_) => {}
        }
    }

    /// Classify a path-like expression. See the module docs.
    pub fn kind(&self, e: &Expr) -> Kind {
        match &e.kind {
            ExprKind::Ident(n) => {
                if n == "self"
                    || n == "None"
                    || self.is_local(n)
                    || self.file_values.contains(n)
                    || self.block_values.iter().any(|s| s.contains(n))
                {
                    Kind::Value
                } else if n == "Self" || is_type_name(n) || self.file_types.contains(n) {
                    Kind::Type
                } else if is_all_caps(n) {
                    Kind::Value
                } else {
                    Kind::Module
                }
            }
            ExprKind::Field { base, name } => match self.kind(base) {
                Kind::Value => Kind::Value,
                // After a type comes a variant, constant or function: a value.
                Kind::Type => Kind::Value,
                Kind::Module => {
                    if is_all_caps(name) || self.module_value(base, name) {
                        Kind::Value
                    } else if PRIMITIVES.contains(&name.as_str()) {
                        // `std.f64.consts`: a module named after a primitive.
                        Kind::Module
                    } else if is_capitalized(name) {
                        Kind::Type
                    } else {
                        Kind::Module
                    }
                }
            },
            ExprKind::PathSeg { base, name } => {
                // After a type comes a variant, constant or function, as it
                // does after `.`: `Ordering::Less.reverse()`. After a module
                // comes what the file declares there: `m::limit.pow(2)`.
                // `self::` is the module, not the receiver.
                let base_kind = match &base.kind {
                    ExprKind::Ident(n) if n == "self" => Kind::Module,
                    _ => self.kind(base),
                };
                if is_all_caps(name)
                    || base_kind == Kind::Type
                    || (base_kind == Kind::Module && self.module_value(base, name))
                {
                    Kind::Value
                } else if is_capitalized(name) {
                    Kind::Type
                } else {
                    Kind::Module
                }
            }
            ExprKind::Generic { base, .. } => self.kind(base),
            _ => Kind::Value,
        }
    }

    /// Whether `module.name` is a constant or static the file declares in
    /// that module. `self` and `super` may be any module.
    fn module_value(&self, module: &Expr, name: &str) -> bool {
        let module = match &module.kind {
            ExprKind::Ident(n) | ExprKind::Field { name: n, .. } | ExprKind::PathSeg { name: n, .. } => n.as_str(),
            _ => return false,
        };
        if matches!(module, "self" | "super") {
            return self.module_values.iter().any(|(_, value)| value == name);
        }
        self.module_values.contains(&(module.to_string(), name.to_string()))
    }
}

fn collect_names(items: &[Item], module: &str, scopes: &mut Scopes) {
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) => {
                scopes.file_names.insert(f.name.clone());
            }
            ItemKind::Use(tree) => collect_use(tree, None, &mut scopes.file_names),
            ItemKind::Mod { name, items: Some(items) } => collect_names(items, name, scopes),
            // `unsafe extern "C" { fn write(..) }` declares functions too.
            ItemKind::Extern { items, .. } => collect_names(items, module, scopes),
            ItemKind::Struct(s) => {
                scopes.file_types.insert(s.name.clone());
            }
            ItemKind::Enum(e) => {
                scopes.file_types.insert(e.name.clone());
            }
            ItemKind::Trait(t) => {
                scopes.file_types.insert(t.name.clone());
            }
            ItemKind::TypeAlias { name, .. } => {
                scopes.file_types.insert(name.clone());
            }
            ItemKind::Const { name, .. } | ItemKind::Static { name, .. } => {
                scopes.file_values.insert(name.clone());
                scopes.module_values.insert((module.to_string(), name.clone()));
            }
            _ => {}
        }
    }
}

/// The functions among `items`, those of `extern` blocks included.
fn item_fn_names(items: &[Item]) -> Vec<String> {
    let mut names = Vec::new();
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) => names.push(f.name.clone()),
            ItemKind::Extern { items, .. } => names.extend(item_fn_names(items)),
            _ => {}
        }
    }
    names
}

fn collect_use(tree: &UseTree, parent: Option<&str>, names: &mut HashSet<String>) {
    match tree {
        UseTree::Path { segments, alias } => {
            let name = match (alias, segments.last()) {
                (Some(a), _) => Some(a.as_str()),
                (None, Some(last)) if last == "self" => {
                    if segments.len() > 1 { Some(segments[segments.len() - 2].as_str()) } else { parent }
                }
                (None, last) => last.map(|s| s.as_str()),
            };
            if let Some(n) = name {
                names.insert(n.to_string());
            }
        }
        UseTree::Glob { .. } => {}
        UseTree::Group { segments, children } => {
            let parent = segments.last().map(|s| s.as_str());
            for child in children {
                collect_use(child, parent, names);
            }
        }
    }
}
