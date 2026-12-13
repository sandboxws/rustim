//! `extern` blocks, with the functions and statics they declare, and
//! `extern crate` (spec 6). A function an `extern` block declares takes
//! priority over a builtin macro of its name, as one defined does (spec 9),
//! and a static it declares is a value, whatever its name looks like
//! (spec 3).

use super::attrs::Place;
use super::*;

const ABIS: &[&str] = &["extern \"C\"", "extern \"C\"", "extern", "extern \"system\""];

/// `extern crate` and what it may rename the crate to.
const CRATES: &[(&str, Option<&str>)] =
    &[("alloc", None), ("core", None), ("core", Some("kern")), ("self", Some("me")), ("std", Some("_"))];

impl Gen {
    /// `extern` blocks and `extern crate` at the top of the file: the first
    /// declares the function that takes a builtin's name, if one is due.
    pub(super) fn externs(&mut self, items: &mut Vec<Item>) {
        if self.pending_extern.is_some() || self.r.one_in(4) {
            let b = self.extern_block();
            items.push(Item::Extern(Box::new(b)));
        }
        if self.r.one_in(6) {
            let &(name, rename) = self.r.pick(CRATES);
            let public = if self.r.one_in(3) { Some("pub") } else { None };
            items.push(Item::ExternCrate { public, name, rename });
        }
    }

    /// `unsafe extern "C"` with one to three functions and statics, whose
    /// names go where the code finds them: the functions with those of the
    /// modules, the statics with the values.
    pub(super) fn extern_block(&mut self) -> ExternBlock {
        self.clear_generics();
        let is_unsafe = !self.r.one_in(5);
        let abi = *self.r.pick(ABIS);
        let mut items = Vec::new();
        if let Some(name) = self.pending_extern.take() {
            let arity = self.imports.iter().find(|(n, _)| *n == name).map_or(1, |&(_, a)| a);
            items.push(self.foreign_fn(name, arity, is_unsafe, abi));
        }
        for _ in 0..self.r.below(3) + 1 {
            let f = if self.r.one_in(4) {
                self.foreign_static(is_unsafe)
            } else {
                let name = self.fn_name();
                let arity = self.r.below(3);
                self.foreign_fn(name, arity, is_unsafe, abi)
            };
            items.push(f);
        }
        let attrs = self.attrs(Place::Extern);
        ExternBlock { attrs, is_unsafe, abi, items }
    }

    /// A function an `extern` block declares, with `arity` parameters and
    /// perhaps `...` after them.
    fn foreign_fn(&mut self, name: String, arity: usize, is_unsafe: bool, abi: &str) -> Foreign {
        let params = (0..arity).map(|i| (format!("a{i}"), self.ffi_type())).collect();
        let variadic = arity > 0 && abi == "extern \"C\"" && self.r.one_in(5);
        let ret = if self.r.one_in(2) { Some(self.ffi_type()) } else { None };
        let mut path = self.mod_path.clone();
        path.push(name.clone());
        self.mod_fns.push((path, arity));
        Foreign {
            attrs: self.attrs(Place::Foreign),
            public: self.foreign_visibility(),
            safety: self.safety(is_unsafe),
            name,
            kind: ForeignKind::Fn { params, variadic, ret },
        }
    }

    /// A static an `extern` block declares, under a name of any spelling.
    fn foreign_static(&mut self, is_unsafe: bool) -> Foreign {
        self.next_fn += 1;
        let n = self.next_fn - 1;
        let name = match self.r.below(4) {
            0 => format!("lim{n}"),
            1 => format!("Lim{n}"),
            _ => format!("LIM_{n}"),
        };
        if self.mod_path.is_empty() {
            self.values.push(name.clone());
        } else {
            let mut path = self.mod_path.clone();
            path.push(name.clone());
            self.mod_values.push(path);
        }
        let mutable = self.r.one_in(3);
        let ty = self.ffi_type();
        Foreign {
            attrs: self.attrs(Place::Foreign),
            public: self.foreign_visibility(),
            safety: self.safety(is_unsafe),
            name,
            kind: ForeignKind::Static { mutable, ty },
        }
    }

    /// A type of a C interface, as what an `extern` block declares has.
    /// The types of spec 4 are made elsewhere; syn keeps a `safe fn` as
    /// tokens, in which `normalize` cannot take the parentheses that need
    /// not be there off a type.
    fn ffi_type(&mut self) -> Type {
        let name = |n: &str| Type::Name(n.into());
        match self.r.below(8) {
            0 => name("i32"),
            1 => name("u8"),
            2 => name("f64"),
            3 => name("usize"),
            4 => Type::Ptr { mutable: false, inner: Box::new(name("u8")) },
            5 => Type::Ptr { mutable: true, inner: Box::new(name("i32")) },
            6 => Type::Option(Box::new(Type::Ref { lifetime: None, mutable: false, inner: Box::new(name("i32")) })),
            _ => Type::Array(Box::new(name("u8")), "4".into()),
        }
    }

    fn foreign_visibility(&mut self) -> Option<&'static str> {
        if self.mod_path.is_empty() { None } else { *self.r.pick(&[None, Some("pub"), Some("pub(crate)")]) }
    }

    /// `safe` or `unsafe` before a declaration, which only an `unsafe
    /// extern` block takes.
    fn safety(&mut self, is_unsafe: bool) -> Option<&'static str> {
        if !is_unsafe {
            return None;
        }
        *self.r.pick(&[None, None, Some("safe"), Some("unsafe")])
    }

    /// An `extern` block in a block, which declares a builtin's name there.
    pub(super) fn block_extern(&mut self, name: &str) -> ExternBlock {
        let saved = (
            std::mem::take(&mut self.lifetimes),
            std::mem::take(&mut self.ty_params),
            std::mem::take(&mut self.const_params),
            self.self_ty.take(),
            std::mem::take(&mut self.mod_fns),
        );
        let is_unsafe = !self.r.one_in(5);
        let abi = *self.r.pick(ABIS);
        let arity = self.r.below(3);
        self.imports.push((name.to_string(), arity));
        let items = vec![self.foreign_fn(name.to_string(), arity, is_unsafe, abi)];
        let attrs = self.attrs(Place::Extern);
        (self.lifetimes, self.ty_params, self.const_params, self.self_ty, self.mod_fns) = saved;
        ExternBlock { attrs, is_unsafe, abi, items }
    }
}
