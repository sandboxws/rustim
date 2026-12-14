//! Modules, `use` declarations, and the builtin macros that a function of
//! the same name takes priority over (spec 9).

use super::attrs::Place;
use super::*;

/// Functions of the prelude, which a `use` can give a builtin's name, and
/// how many arguments they take.
const TARGETS: &[(&[&str], usize)] = &[(&["m0", "f0"], 1), (&["m0", "inner", "f1"], 0), (&["crate", "helper"], 2)];

/// Visibility that names a module: `pub(in crate.m1)`, for the first few.
const IN_MODULE: &[&str] = &["pub(in crate.m1)", "pub(in crate.m2)", "pub(in crate.m3)"];

pub(super) fn path_of(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

impl Gen {
    /// Before any code is made: perhaps a builtin's name that a function
    /// takes over in the whole file, by a `use` at the top or by a function
    /// a module defines.
    pub(super) fn shadow(&mut self) {
        if !self.r.one_in(3) {
            return;
        }
        let name = *self.r.pick(TAKEN_OVER);
        if self.r.one_in(2) {
            let (target, arity) = *self.r.pick(TARGETS);
            self.pending_use = Some((path_of(target), name.to_string()));
            self.imports.push((name.to_string(), arity));
        } else {
            if self.r.one_in(2) {
                self.pending_fn = Some(name.to_string());
            } else {
                self.pending_extern = Some(name.to_string());
            }
            self.imports.push((name.to_string(), 1));
        }
    }

    /// Modules and `use` declarations at the top of the file.
    pub(super) fn modules(&mut self, items: &mut Vec<Item>) {
        let n = if self.pending_fn.is_some() { self.r.below(2) + 1 } else { self.r.weighted(&[3, 3, 1]) };
        for _ in 0..n {
            let m = self.mod_def();
            items.push(Item::Mod(Box::new(m)));
        }
        if let Some((target, name)) = self.pending_use.take() {
            let tree = UseTree::Name(target, Some(name));
            let attrs = self.attrs(Place::Use);
            items.push(Item::Use(Box::new(UseDef { attrs, public: None, tree })));
        }
        if self.r.one_in(6) {
            let m = self.empty_mod();
            items.push(Item::Mod(Box::new(m)));
        }
        for _ in 0..self.r.weighted(&[3, 3, 1]) {
            let u = self.use_def();
            items.push(Item::Use(Box::new(u)));
        }
    }

    fn mod_visibility(&mut self) -> Option<&'static str> {
        match self.r.below(8) {
            0 | 1 => Some("pub"),
            2 => Some("pub(crate)"),
            3 => Some("pub(super)"),
            4 => Some("pub(self)"),
            5 => {
                let top: usize = self.mod_path[0][1..].parse().unwrap_or(0);
                IN_MODULE.get(top.wrapping_sub(1)).copied()
            }
            _ => None,
        }
    }

    /// `mod m1`, with functions, constants, perhaps a module and a `use`.
    fn mod_def(&mut self) -> ModDef {
        let name = format!("m{}", self.next_mod);
        self.next_mod += 1;
        let public = if self.mod_path.is_empty() {
            *self.r.pick(&[None, None, Some("pub"), Some("pub(crate)")])
        } else {
            self.mod_visibility()
        };
        self.mod_path.push(name.clone());
        let mut items: Vec<Item> = self.inner(true).into_iter().map(Item::Inner).collect();
        if let Some(f) = self.pending_fn.take() {
            let func = self.mod_fn(Some(f));
            items.push(Item::Fn(Box::new(func)));
        }
        // The `use` that gives a builtin's name to a function, here rather
        // than at the top: it counts in the whole file all the same.
        if self.mod_path.len() == 1 && self.r.one_in(2)
            && let Some((target, rename)) = self.pending_use.take()
        {
            let tree = UseTree::Name(self.crate_path(target), Some(rename));
            let attrs = self.attrs(Place::Use);
            items.push(Item::Use(Box::new(UseDef { attrs, public: None, tree })));
        }
        for _ in 0..self.r.below(3) + 1 {
            let func = self.mod_fn(None);
            items.push(Item::Fn(Box::new(func)));
        }
        for _ in 0..self.r.weighted(&[3, 2, 1]) {
            let mut v = self.value_def();
            v.public = self.mod_visibility();
            if v.name != "_" {
                let mut path = self.mod_path.clone();
                path.push(v.name.clone());
                self.mod_values.push(path);
            }
            items.push(Item::Value(Box::new(v)));
        }
        if self.r.one_in(6) {
            let b = self.extern_block();
            items.push(Item::Extern(Box::new(b)));
        }
        if self.mod_path.len() == 1 && self.r.one_in(3) {
            let m = if self.r.one_in(4) { self.empty_mod() } else { self.mod_def() };
            items.push(Item::Mod(Box::new(m)));
        }
        if self.r.one_in(3) {
            let u = self.use_def();
            items.push(Item::Use(Box::new(u)));
        }
        self.tests(&mut items);
        self.mod_path.pop();
        let attrs = self.attrs(Place::Mod);
        ModDef { attrs, public, name, items }
    }

    /// `mod m4`, a module in a file of its own.
    fn empty_mod(&mut self) -> ModDef {
        let name = format!("m{}", self.next_mod);
        self.next_mod += 1;
        let public = if self.r.one_in(2) { Some("pub") } else { None };
        let attrs = self.attrs(Place::Mod);
        ModDef { attrs, public, name, items: Vec::new() }
    }

    /// A function of the module being made, which the code made after it
    /// can call by a path.
    fn mod_fn(&mut self, name: Option<String>) -> Func {
        self.clear_generics();
        let public = self.mod_visibility();
        let (_, quals) = self.quals();
        let name = name.unwrap_or_else(|| self.fn_name());
        let f = self.function(name.clone(), public, quals, false, true);
        if let Some(taken) = self.imports.iter_mut().find(|(n, _)| *n == name) {
            taken.1 = f.params.len();
        }
        let mut path = self.mod_path.clone();
        path.push(name);
        self.mod_fns.push((path, f.params.len()));
        f
    }

    /// A path from the top of the crate, as code in a module needs it.
    fn crate_path(&self, mut path: Vec<String>) -> Vec<String> {
        if !self.mod_path.is_empty() && path[0] != "crate" {
            path.insert(0, "crate".into());
        }
        path
    }

    /// A constant or a static of the top of the file, named alone, or by a
    /// path through `crate`, or through `super` from a module there.
    pub(super) fn top_value(&mut self, name: &str) -> Expr {
        match self.r.below(4) {
            0 => self.path(&["crate", name], &[]),
            1 if self.mod_path.len() == 1 => self.path(&["super", name], &[]),
            _ => self.path(&[name], &[]),
        }
    }

    /// A `use`, of the forms of spec 6 and Appendix A.
    fn use_def(&mut self) -> UseDef {
        let public = if self.r.one_in(4) { Some("pub") } else { None };
        let name = |p: &[&str], rename: Option<&str>| UseTree::Name(path_of(p), rename.map(str::to_string));
        let in_mod = !self.mod_path.is_empty();
        let tree = match self.r.below(10) {
            0 => name(&["std", "collections", "HashMap"], None),
            1 => UseTree::List(
                path_of(&["std", "io"]),
                vec![name(&["self"], None), name(&["Read"], None), name(&["Write"], Some("W"))],
            ),
            2 => UseTree::Glob(path_of(&["m0"])),
            3 => name(&["", "std", "mem"], None),
            4 => UseTree::List(path_of(&["m0", "inner"]), vec![name(&["self"], None), name(&["f1"], None)]),
            5 => name(&["m0", "f0"], Some("_")),
            6 if in_mod => UseTree::Glob(path_of(&["super"])),
            6 => name(&["crate", "m0", "Unit0"], None),
            7 if in_mod => name(&["super", "helper"], None),
            7 => UseTree::List(Vec::new(), vec![name(&["std", "fmt"], None), UseTree::Glob(path_of(&["std", "rc"]))]),
            8 => UseTree::List(
                path_of(&["std"]),
                vec![UseTree::List(path_of(&["cmp"]), vec![name(&["Ordering"], None)]), name(&["mem", "swap"], None)],
            ),
            _ => name(&["", "core", "ops", "Add"], Some("Plus")),
        };
        let attrs = self.attrs(Place::Use);
        UseDef { attrs, public, tree }
    }

    /// A function of a module, by a path from where the code is: from the
    /// crate's root, from this module with `self::`, or above it.
    pub(super) fn mod_callee(&mut self) -> Option<(Expr, usize)> {
        if !self.mod_path.is_empty() && self.r.one_in(4) {
            let up = if self.mod_path.len() == 1 && self.r.one_in(2) { "super" } else { "crate" };
            return Some((self.path(&[up, "helper"], &[]), 2));
        }
        if self.mod_fns.is_empty() {
            return None;
        }
        let (path, arity) = self.mod_fns[self.r.below(self.mod_fns.len())].clone();
        Some((self.mod_path_expr(&path), arity))
    }

    /// A constant or a static of a module, by a path from where the code is.
    pub(super) fn mod_value(&mut self) -> Option<Expr> {
        if self.mod_values.is_empty() {
            return None;
        }
        let path = self.mod_values[self.r.below(self.mod_values.len())].clone();
        Some(self.mod_path_expr(&path))
    }

    /// A path to what a module holds: `self::g3` beside it, `crate.m1.g3`,
    /// or `m1.g3` from the top of the file.
    fn mod_path_expr(&mut self, path: &[String]) -> Expr {
        let (last, parent) = path.split_last().expect("a path has a name");
        let segs: Vec<String> = if *parent == self.mod_path[..] && !parent.is_empty() && self.r.one_in(2) {
            vec!["self".into(), last.clone()]
        } else if self.mod_path.is_empty() && self.r.one_in(2) {
            path.to_vec()
        } else {
            let mut p = vec!["crate".to_string()];
            p.extend(path.iter().cloned());
            p
        };
        let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
        self.path(&segs, &[])
    }

    /// Whether a function takes a builtin's name where the code is made:
    /// one the file or a block around defines or imports, or a local.
    pub(super) fn taken(&self, name: &str) -> bool {
        self.in_scope(name) || self.imports.iter().any(|(n, _)| n == name)
    }

    /// A call of what has a builtin's name, which is the function that
    /// takes it, if any: a local, or one defined or imported by name.
    pub(super) fn call_taken(&mut self, name: &str, depth: usize) -> Option<Expr> {
        if self.in_scope(name) {
            let n = self.r.below(3);
            let args = if n == 1 && self.r.one_in(4) { vec![self.comprehension(depth, true)] } else { self.call_args(n, depth) };
            return Some(Expr::Call(Box::new(Expr::Local(name.to_string())), args));
        }
        let &(_, arity) = self.imports.iter().rev().find(|(n, _)| n == name)?;
        let callee = self.path(&[name], &[]);
        // `vec(x for x in xs)` calls the function there, with an iterator.
        let args = if arity == 1 && self.r.one_in(4) { vec![self.comprehension(depth, true)] } else { self.call_args(arity, depth) };
        Some(Expr::Call(Box::new(callee), args))
    }

    /// A builtin macro called like a function, or the function that takes
    /// its name: one imported by name, or a local.
    pub(super) fn builtin(&mut self, depth: usize) -> Expr {
        let name = *self.r.pick(FREE_BUILTINS);
        if let Some(call) = self.call_taken(name, depth) {
            return call;
        }
        let args = match name {
            "dbg" => {
                let n = self.r.below(3);
                self.values(n, depth)
            }
            "assert" | "debug_assert" => vec![self.expr(depth)],
            _ => Vec::new(),
        };
        Expr::Builtin(name, args)
    }

    /// A function a block declares or imports under a builtin's name,
    /// which takes it over in the whole block, before it too (spec 9).
    pub(super) fn block_import(&mut self) -> Option<Stmt> {
        let name = *self.r.pick(TAKEN_OVER);
        if self.taken(name) || self.strings > 0 {
            return None;
        }
        if !self.in_block_fn && self.r.one_in(3) {
            self.imports.push((name.to_string(), 0));
            let at = self.imports.len() - 1;
            let f = self.block_fn(name);
            self.imports[at].1 = f.params.len();
            return Some(Stmt::Item(Box::new(Item::Fn(Box::new(f)))));
        }
        if self.r.one_in(3) {
            let b = self.block_extern(name);
            return Some(Stmt::Item(Box::new(Item::Extern(Box::new(b)))));
        }
        let (target, arity) = *self.r.pick(TARGETS);
        self.imports.push((name.to_string(), arity));
        let tree = UseTree::Name(self.crate_path(path_of(target)), Some(name.to_string()));
        let attrs = self.attrs(Place::Use);
        Some(Stmt::Item(Box::new(Item::Use(Box::new(UseDef { attrs, public: None, tree })))))
    }

    /// A function declared in a block, which sees nothing of the code
    /// around it: no locals, loops, generic parameters or `Self`.
    fn block_fn(&mut self, name: &str) -> Func {
        let scopes = std::mem::take(&mut self.scopes);
        let breakables = std::mem::take(&mut self.breakables);
        let lifetimes = std::mem::take(&mut self.lifetimes);
        let ty_params = std::mem::take(&mut self.ty_params);
        let const_params = std::mem::take(&mut self.const_params);
        let self_ty = self.self_ty.take();
        let returns = self.returns;
        self.in_block_fn = true;
        let f = self.function(name.to_string(), None, Quals::default(), false, true);
        self.in_block_fn = false;
        self.scopes = scopes;
        self.breakables = breakables;
        self.lifetimes = lifetimes;
        self.ty_params = ty_params;
        self.const_params = const_params;
        self.self_ty = self_ty;
        self.returns = returns;
        f
    }
}
