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

#[derive(Default)]
pub struct Scopes {
    locals: Vec<HashSet<String>>,
    /// Functions defined in the file and names it imports explicitly. These
    /// shadow the builtin macros of the same name.
    file_names: HashSet<String>,
}

impl Scopes {
    pub fn for_file(file: &File) -> Self {
        let mut names = HashSet::new();
        collect_names(&file.items, &mut names);
        Scopes { locals: Vec::new(), file_names: names }
    }

    pub fn push(&mut self) {
        self.locals.push(HashSet::new());
    }

    pub fn pop(&mut self) {
        self.locals.pop();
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
        BUILTINS.contains(&name) && !self.is_local(name) && !self.file_names.contains(name)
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
                for (name, sub) in fields {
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
                if n == "self" || n == "None" || self.is_local(n) {
                    Kind::Value
                } else if n == "Self" || is_type_name(n) {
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
                    if is_all_caps(name) {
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
            ExprKind::PathSeg { name, .. } => {
                if is_all_caps(name) {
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
}

fn collect_names(items: &[Item], names: &mut HashSet<String>) {
    for item in items {
        match &item.kind {
            ItemKind::Fn(f) => {
                names.insert(f.name.clone());
            }
            ItemKind::Use(tree) => collect_use(tree, None, names),
            ItemKind::Mod { items: Some(items), .. } => collect_names(items, names),
            _ => {}
        }
    }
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
