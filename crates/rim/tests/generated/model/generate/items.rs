//! Type definitions, traits and impls: spec 6.
//!
//! A type's body holds its fields or variants, then its functions and
//! constants, then its nested `impl`s. A trait holds associated types,
//! constants and functions, some without a body; an impl, what its trait
//! asks for or what the type gets. In them `Self` is a type, and `self` a
//! local of each method that has a receiver. The code of the file may name
//! what these define: `Data0.new()`, `Kind1.Leaf(x)`, `Self { a: 1 }`.

use super::types::{BODY, ITEM, SIG};
use super::attrs::Place;
use super::*;

/// Names for fields: most plain, a few that are words of Rustim or of Rust.
const FIELDS: &[&str] = &["a", "b", "len", "name", "items", "count", "next"];
const TRICKY_FIELDS: &[&str] =
    &["then", "and", "or", "not", "do", "gen", "try", "own", "test", "union", "safe", "raw", "it", "out"];
const VARIANTS: &[&str] = &["Low", "High", "Leaf", "Node", "Empty", "Other"];
const ASSOC_TYPES: &[&str] = &["Item", "Out", "Key"];
const DERIVES: &[&str] = &["@derive(Debug)", "@derive(Clone, Copy)", "@derive(Debug, Clone, PartialEq)", "@derive(Default)"];
const OTHER_ATTRS: &[&str] = &["@repr(C)", "@allow(dead_code)", "@must_use"];
const CFGS: &[&str] = &["@cfg(unix)", "@cfg(test)", "@cfg(feature = \"extra\")"];
const DOCS: &[&str] = &["Its own.", "Made by hand.", "With `Self`, and `{braces}`."];
const SUPERTRAITS: &[&[&str]] = &[&["Clone"], &["Sized"], &["Send"], &["Sync"], &["std", "fmt", "Debug"], &["PartialEq"]];

fn segs(path: &[&str]) -> Vec<String> {
    path.iter().map(|s| s.to_string()).collect()
}

fn named(name: &str) -> Type {
    Type::Name(name.into())
}

fn plain(path: &[&str]) -> TraitRef {
    TraitRef::Path(segs(path), Vec::new())
}

impl Gen {
    /// The trait, the types and the impl of a file, before its functions.
    pub(super) fn items(&mut self, items: &mut Vec<Item>) {
        for _ in 0..self.r.weighted(&[3, 3, 1]) {
            let v = self.value_def();
            if v.name != "_" {
                self.values.push(v.name.clone());
            }
            items.push(Item::Value(Box::new(v)));
        }
        if self.r.one_in(4) {
            let t = self.trait_def();
            self.traits.push(t.clone());
            items.push(Item::Trait(Box::new(t)));
        }
        for _ in 0..self.r.weighted(&[3, 4, 2, 1]) {
            let t = self.type_def();
            self.types.push(t.clone());
            items.push(Item::Type(Box::new(t)));
        }
        if !self.types.is_empty() && self.r.one_in(3) {
            let i = self.impl_def();
            items.push(Item::Impl(Box::new(i)));
        }
        for _ in 0..self.r.weighted(&[4, 2, 1]) {
            let a = self.alias_def();
            self.aliases.push((a.name.clone(), a.generics.clone()));
            items.push(Item::Alias(Box::new(a)));
        }
        self.raw_items(items);
    }

    /// A constant or a static, under a name of any spelling: what the file
    /// declares this way is a value (spec 3). `const _` names nothing.
    pub(super) fn value_def(&mut self) -> ValueDef {
        self.clear_generics();
        let keyword = *self.r.pick(&["const", "const", "static", "static mut"]);
        self.next_fn += 1;
        let n = self.next_fn - 1;
        let name = match self.r.below(8) {
            0 => format!("lim{n}"),
            1 => format!("Lim{n}"),
            2 if keyword == "const" => "_".to_string(),
            _ => format!("LIM_{n}"),
        };
        let public = self.visibility();
        let ty = self.ty_in(1, ITEM);
        self.scopes.push(Vec::new());
        let value = self.expr(2);
        self.scopes.pop();
        let attrs = self.attrs(Place::Value);
        ValueDef { attrs, public, keyword, name, ty, value }
    }

    /// A type alias, its `where` clause before the `=` or after the type.
    fn alias_def(&mut self) -> AliasDef {
        self.clear_generics();
        let name = self.type_name("Alias");
        let public = self.visibility();
        let (mut generics, preds) = self.generics();
        self.defaults(&mut generics, false);
        let ty = self.ty_in(2, ITEM);
        let where_after = self.r.one_in(2);
        self.clear_generics();
        let attrs = self.attrs(Place::Item);
        AliasDef { attrs, public, name, generics, preds, where_after, ty }
    }

    /// A function of a type alias: `Alias3.default`, `alias3[u8].default`.
    pub(super) fn alias_callee(&mut self) -> Option<(Expr, usize)> {
        if self.aliases.is_empty() {
            return None;
        }
        let (name, generics) = self.aliases[self.r.below(self.aliases.len())].clone();
        let types_only = generics.iter().all(|g| matches!(g, GenericParam::Type(..)));
        let args = if !generics.is_empty() && types_only && self.r.one_in(2) {
            generics.iter().map(|_| self.leaf(BODY)).collect()
        } else {
            Vec::new()
        };
        let mut p = self.path(&[&name, "default"], &[]);
        if let Expr::Path(segs) = &mut p {
            segs[0].args = args;
            segs[0].turbofish = self.r.one_in(4);
        }
        Some((p, 0))
    }

    pub(super) fn clear_generics(&mut self) {
        self.lifetimes.clear();
        self.ty_params.clear();
        self.const_params.clear();
    }

    /// A name for a type: mostly a type by its spelling, now and then one
    /// that only its declaration makes a type (spec 3).
    fn type_name(&mut self, stem: &str) -> String {
        self.next_type += 1;
        let n = self.next_type - 1;
        match self.r.below(12) {
            0 => format!("{}{n}", stem.to_lowercase()),
            1 => format!("{}{n}", stem.to_uppercase()),
            _ => format!("{stem}{n}"),
        }
    }

    fn visibility(&mut self) -> Option<&'static str> {
        match self.r.below(10) {
            0..=2 => Some("pub"),
            3 => Some("pub(crate)"),
            _ => None,
        }
    }

    fn field_name(&mut self, taken: &[String]) -> String {
        let names = if self.r.one_in(6) { TRICKY_FIELDS } else { FIELDS };
        let free: Vec<&str> = names.iter().copied().filter(|n| !taken.iter().any(|t| t == n)).collect();
        if free.is_empty() {
            return format!("f{}", taken.len());
        }
        self.r.pick(&free).to_string()
    }

    /// Fields, at least `min`, each with a visibility if `public`.
    fn fields(&mut self, public: bool, min: usize) -> Vec<Field> {
        let mut fields: Vec<Field> = Vec::new();
        for _ in 0..self.r.below(3) + min {
            let taken: Vec<String> = fields.iter().map(|f| f.name.clone()).collect();
            let name = self.field_name(&taken);
            let public = if public { self.visibility() } else { None };
            let ty = self.ty_in(1, ITEM);
            let attrs = self.attrs(Place::Field);
            fields.push(Field { attrs, public, name, ty });
        }
        fields
    }

    fn variants(&mut self) -> Vec<Variant> {
        let n = self.r.weighted(&[1, 3, 4, 2]);
        // An enum with values has only unit variants.
        let valued = self.r.one_in(4);
        let mut names: Vec<&str> = VARIANTS.to_vec();
        let mut out = Vec::new();
        for i in 0..n {
            let name = names.remove(self.r.below(names.len())).to_string();
            if valued {
                // Values that differ: any for the first variant, then
                // past where the ones left out could reach.
                let value = if self.r.one_in(2) { Some(self.r.pick(&["0", "1", "-2", "7", "0x10"]).to_string()) } else { None };
                let value = value.map(|v| if i == 0 { v } else { format!("{}", 100 + i) });
                let attrs = self.attrs(Place::Variant);
                out.push(Variant { attrs, name, shape: VariantShape::Unit, value });
                continue;
            }
            let shape = match self.r.below(3) {
                0 => VariantShape::Unit,
                1 => VariantShape::Tuple((0..self.r.below(3) + 1).map(|_| self.ty_in(1, ITEM)).collect()),
                _ => VariantShape::Fields(self.fields(false, 0)),
            };
            let attrs = self.attrs(Place::Variant);
            out.push(Variant { attrs, name, shape, value: None });
        }
        out
    }

    fn type_def(&mut self) -> TypeDef {
        self.clear_generics();
        let kind = self.r.weighted(&[6, 3, 1]);
        let name = self.type_name(["Data", "Kind", "Bits"][kind]);
        let public = self.visibility();
        let (mut generics, preds) = self.generics();
        self.defaults(&mut generics, false);
        let mut attrs = Vec::new();
        if self.r.one_in(3) {
            attrs.push(*self.r.pick(DERIVES));
        }
        if self.r.one_in(6) {
            attrs.push(*self.r.pick(OTHER_ATTRS));
        }
        let cfg = if self.r.one_in(6) { Some(*self.r.pick(CFGS)) } else { None };
        let docs = self.attrs(Place::Type);
        let mut def = TypeDef {
            docs,
            attrs,
            cfg,
            public,
            name,
            generics,
            preds,
            shape: Shape::Unit,
            members: Vec::new(),
            impls: Vec::new(),
        };
        // `Self` names the type in its fields too.
        self.self_ty = Some(SelfTy::Def(Box::new(def.clone())));
        def.shape = match kind {
            0 => match self.r.weighted(&[6, 3, 2, 1]) {
                0 => Shape::Fields(self.fields(true, 1)),
                1 => Shape::Tuple(
                    (0..self.r.below(3) + 1)
                        .map(|_| {
                            let public = self.visibility();
                            (public, self.ty_in(1, ITEM))
                        })
                        .collect(),
                ),
                2 => Shape::Unit,
                _ => Shape::Braces,
            },
            1 => Shape::Enum(self.variants()),
            _ => Shape::Union(self.fields(true, 1)),
        };
        // `struct S {}` and `enum Never` take no body.
        let body = match &def.shape {
            Shape::Braces => false,
            Shape::Enum(vs) => !vs.is_empty(),
            _ => true,
        };
        if body {
            self.own_ty = Some(own_type(&def.name, &def.generics));
            for _ in 0..self.r.weighted(&[3, 4, 3, 1]) {
                self.self_ty = Some(SelfTy::Def(Box::new(def.clone())));
                let m = self.member(true);
                def.members.push(m);
            }
            for _ in 0..self.r.weighted(&[6, 3, 1]) {
                self.self_ty = Some(SelfTy::Def(Box::new(def.clone())));
                let i = self.nested_impl();
                def.impls.push(i);
            }
        }
        self.self_ty = None;
        self.own_ty = None;
        self.clear_generics();
        def
    }

    /// A constant or a function of a type body or of an impl. Those of an
    /// inherent impl may be public and have qualifiers.
    fn member(&mut self, inherent: bool) -> Member {
        if inherent && self.r.one_in(6) {
            return self.op_member();
        }
        if inherent && self.r.one_in(12) {
            return self.raw_member(false);
        }
        let public = if inherent { self.visibility() } else { None };
        if self.r.one_in(4) {
            return self.const_member(public, true);
        }
        let quals = if inherent { self.quals().1 } else { Quals::default() };
        let method = !self.r.one_in(4);
        let name = self.fn_name();
        Member::Fn(self.function(name, public, quals, method, true))
    }

    /// A function named by an operator (spec 6): never public, without
    /// qualifiers, its receiver chosen first, since in an operator
    /// implemented for a reference the code names the type, not `Self`.
    fn op_member(&mut self) -> Member {
        let symbol = OPERATORS[self.r.below(OPERATORS.len())].0;
        let op = match self.r.weighted(&[6, 3, 2, 2, 2]) {
            0 => Op::Binary(symbol),
            1 => Op::Assign(symbol),
            2 => Op::Unary(if self.r.one_in(2) { "-" } else { "not" }),
            3 => Op::Index,
            _ => Op::Eq,
        };
        let receiver = match op {
            Op::Binary(_) | Op::Unary(_) => match self.r.weighted(&[3, 1, 3]) {
                0 => Receiver::Own,
                1 => Receiver::OwnMut,
                _ => Receiver::Ref,
            },
            Op::Assign(_) => Receiver::RefMut,
            Op::Index if self.r.one_in(3) => Receiver::RefMut,
            Op::Index | Op::Eq => Receiver::Ref,
        };
        let name = match op {
            Op::Binary(s) | Op::Unary(s) => s.to_string(),
            Op::Assign(s) => format!("{s}="),
            Op::Index => "[]".into(),
            Op::Eq => "==".into(),
        };
        let for_ref = matches!((op, &receiver), (Op::Binary(_) | Op::Unary(_), Receiver::Ref));
        let outer = std::mem::replace(&mut self.not_self, for_ref);
        let f = self.function_of(name, None, Quals::default(), Sig::Op(op, receiver), true);
        self.not_self = outer;
        Member::Op(f)
    }

    fn const_member(&mut self, public: Option<&'static str>, value: bool) -> Member {
        self.next_fn += 1;
        let name = format!("MAX_{}", self.next_fn - 1);
        let ty = self.ty_in(1, ITEM);
        let value = if value { Some(self.expr(1)) } else { None };
        Member::Const { public, name, ty, value }
    }

    /// The receiver of a method (spec 6, "Receivers").
    pub(super) fn receiver(&mut self) -> Receiver {
        match self.r.weighted(&[8, 4, 4, 1, 3, 3]) {
            0 => Receiver::Ref,
            1 => Receiver::RefMut,
            2 => Receiver::Own,
            3 => Receiver::OwnMut,
            4 if !self.lifetimes.is_empty() => {
                let Lifetime::Named(l) = self.named_lifetime() else { unreachable!() };
                Receiver::RefLife(l, self.r.one_in(2))
            }
            _ => {
                let me = named("Self");
                let path = |p: &[&str], t: Type| Type::Generic(segs(p), vec![GenericArg::Type(t)]);
                Receiver::Typed(match self.r.below(6) {
                    0 => path(&["Box"], me),
                    1 => path(&["std", "rc", "Rc"], me),
                    2 => path(&["std", "pin", "Pin"], Type::Ref { lifetime: None, mutable: true, inner: Box::new(me) }),
                    3 => Type::Ref { lifetime: None, mutable: false, inner: Box::new(me) },
                    4 if !self.lifetimes.is_empty() => {
                        let l = self.named_lifetime();
                        Type::Ref { lifetime: Some(l), mutable: self.r.one_in(2), inner: Box::new(me) }
                    }
                    _ => me,
                })
            }
        }
    }

    /// A function with the signature a trait gives it.
    fn trait_fn(&mut self, name: &str, receiver: Option<Receiver>, params: Vec<Type>, ret: Option<Type>) -> Member {
        self.scopes.push(Vec::new());
        if receiver.is_some() {
            self.bind("self");
        }
        let params: Vec<Param> = params
            .into_iter()
            .map(|ty| {
                let name = self.fresh();
                self.bind(&name);
                Param { attrs: Vec::new(), pat: Pat::Bind { name, by_ref: false, mutable: false, sub: None }, ty }
            })
            .collect();
        self.returns = ret.is_some();
        let body = if ret.is_some() && self.r.one_in(3) {
            Body::Expr(self.tail_expr(2))
        } else {
            Body::Block(self.block(3, ret.is_some()))
        };
        self.scopes.pop();
        let name = name.to_string();
        let attrs = self.attrs(Place::Fn);
        Member::Fn(Func {
            attrs,
            name,
            public: None,
            quals: Quals::default(),
            generics: Vec::new(),
            receiver,
            params,
            ret,
            preds: Vec::new(),
            body,
        })
    }

    /// A trait to implement for `Self`, and what the impl holds for it.
    fn implemented(&mut self) -> (bool, TraitRef, Vec<Member>) {
        let me = named("Self");
        match self.r.below(10) {
            0 => (false, plain(&["Clone"]), vec![self.trait_fn("clone", Some(Receiver::Ref), vec![], Some(me))]),
            1 => (false, plain(&["Default"]), vec![self.trait_fn("default", None, vec![], Some(me))]),
            2 => {
                let tr: &[&str] = if self.r.one_in(2) { &["std", "fmt", "Display"] } else { &["std", "fmt", "Debug"] };
                let lifetime = Lifetime::Anon { underscore: self.r.one_in(2) };
                let formatter = Type::Generic(segs(&["std", "fmt", "Formatter"]), vec![GenericArg::Lifetime(lifetime)]);
                let f = Type::Ref { lifetime: None, mutable: true, inner: Box::new(formatter) };
                let ret = Type::Path(segs(&["std", "fmt", "Result"]));
                (false, plain(tr), vec![self.trait_fn("fmt", Some(Receiver::Ref), vec![f], Some(ret))])
            }
            3 => {
                let saved = self.self_ty.take();
                let from = self.leaf(SIG);
                self.self_ty = saved;
                let tr = TraitRef::Path(segs(&["From"]), vec![GenericArg::Type(from.clone())]);
                (false, tr, vec![self.trait_fn("from", None, vec![from], Some(me))])
            }
            4 => {
                let other = Type::Ref { lifetime: None, mutable: false, inner: Box::new(me) };
                (false, plain(&["PartialEq"]), vec![self.trait_fn("eq", Some(Receiver::Ref), vec![other], Some(named("bool")))])
            }
            5 => {
                let item = Member::Type { name: "Item".into(), bounds: Vec::new(), value: Some(self.ty_in(1, ITEM)) };
                let ret = Type::Option(Box::new(Type::Path(segs(&["Self", "Item"]))));
                (false, plain(&["Iterator"]), vec![item, self.trait_fn("next", Some(Receiver::RefMut), vec![], Some(ret))])
            }
            6 => (true, plain(if self.r.one_in(2) { &["Send"] } else { &["Sync"] }), Vec::new()),
            7 => {
                let output = Member::Type { name: "Output".into(), bounds: Vec::new(), value: Some(me.clone()) };
                let add = self.trait_fn("add", Some(Receiver::Own), vec![me.clone()], Some(me));
                (false, plain(&["std", "ops", "Add"]), vec![output, add])
            }
            _ if !self.traits.is_empty() => self.file_trait(),
            _ => (false, plain(&["Clone"]), vec![self.trait_fn("clone", Some(Receiver::Ref), vec![], Some(me))]),
        }
    }

    /// The trait the file defines, with what it asks for.
    fn file_trait(&mut self) -> (bool, TraitRef, Vec<Member>) {
        let t = self.traits[0].clone();
        let saved = self.self_ty.take();
        let mut args = Vec::new();
        for g in &t.generics {
            match g {
                GenericParam::Lifetime(..) => args.push(GenericArg::Lifetime(self.lifetime(SIG, true))),
                GenericParam::Type(_, _, default) => {
                    if default.is_some() && self.r.one_in(2) {
                        break;
                    }
                    args.push(GenericArg::Type(self.leaf(SIG)));
                }
                GenericParam::Const(..) => args.push(GenericArg::Const("3".into())),
            }
        }
        self.self_ty = saved;
        let mut members = Vec::new();
        for m in &t.members {
            match m {
                Member::Type { name, .. } => {
                    members.push(Member::Type { name: name.clone(), bounds: Vec::new(), value: Some(self.ty_in(1, ITEM)) });
                }
                Member::Const { name, value: None, .. } => {
                    let ty = self.ty_in(1, ITEM);
                    let value = Some(self.expr(1));
                    members.push(Member::Const { public: None, name: name.clone(), ty, value });
                }
                Member::Fn(f) if matches!(f.body, Body::Decl) => {
                    let quals = Quals { is_unsafe: f.quals.is_unsafe, ..Quals::default() };
                    members.push(Member::Fn(self.function(f.name.clone(), None, quals, f.receiver.is_some(), true)));
                }
                _ => {}
            }
        }
        (t.is_unsafe, TraitRef::Path(vec![t.name.clone()], args), members)
    }

    /// An `impl Trait` in a type body, now and then with parameters and a
    /// `where` clause of its own.
    fn nested_impl(&mut self) -> NestedImpl {
        let outer = (self.lifetimes.len(), self.ty_params.len(), self.const_params.len());
        let doc = if self.r.one_in(6) { Some(*self.r.pick(DOCS)) } else { None };
        let (generics, preds) = if self.r.one_in(5) { self.generics() } else { (Vec::new(), Vec::new()) };
        let (is_unsafe, trait_ref, members) = self.implemented();
        self.lifetimes.truncate(outer.0);
        self.ty_params.truncate(outer.1);
        self.const_params.truncate(outer.2);
        NestedImpl { doc, is_unsafe, generics, trait_ref, preds, members }
    }

    fn trait_def(&mut self) -> TraitDef {
        self.clear_generics();
        let public = self.visibility();
        let is_unsafe = self.r.one_in(8);
        let name = self.type_name("Tr");
        let (mut generics, preds) = self.generics();
        self.defaults(&mut generics, true);
        let mut supers: Vec<Bound> = Vec::new();
        let mut names: Vec<&[&str]> = SUPERTRAITS.to_vec();
        for _ in 0..self.r.weighted(&[3, 3, 1]) {
            let p = names.remove(self.r.below(names.len()));
            supers.push(Bound::Trait(TraitRef::Path(segs(p), Vec::new())));
        }
        if !self.lifetimes.is_empty() && self.r.one_in(4) {
            let l = self.named_lifetime();
            supers.push(Bound::Lifetime(l));
        }
        // An extension trait (spec 6): for a type, with functions that have
        // bodies alone.
        if self.r.one_in(3) {
            let for_ty = self.ty_in(1, ITEM);
            self.self_ty = Some(SelfTy::Trait(Vec::new()));
            let mut members = Vec::new();
            for _ in 0..self.r.weighted(&[3, 2, 1]) + 1 {
                let quals = Quals { is_unsafe: self.r.one_in(8), is_async: self.r.one_in(10), ..Quals::default() };
                let name = self.fn_name();
                let method = !self.r.one_in(4);
                members.push(Member::Fn(self.function(name, None, quals, method, true)));
            }
            self.self_ty = None;
            self.clear_generics();
            let attrs = self.attrs(Place::Item);
            return TraitDef { attrs, public, is_unsafe, name, generics, supers, preds, members, for_ty: Some(for_ty) };
        }
        let mut assoc: Vec<&str> = ASSOC_TYPES.to_vec();
        let mut members = Vec::new();
        let mut types = Vec::new();
        for _ in 0..self.r.weighted(&[3, 3, 1]) {
            let name = assoc.remove(self.r.below(assoc.len())).to_string();
            let bounds = match self.r.below(4) {
                0 => vec![Bound::Maybe("Sized".into())],
                1 => {
                    let p = self.r.pick(SUPERTRAITS);
                    vec![Bound::Trait(TraitRef::Path(segs(p), Vec::new()))]
                }
                _ => Vec::new(),
            };
            types.push(name.clone());
            members.push(Member::Type { name, bounds, value: None });
        }
        self.self_ty = Some(SelfTy::Trait(types));
        for _ in 0..self.r.below(2) {
            let value = self.r.one_in(3);
            members.push(self.const_member(None, value));
        }
        for _ in 0..self.r.weighted(&[1, 3, 3, 1]) {
            let quals = Quals { is_unsafe: self.r.one_in(8), ..Quals::default() };
            let name = self.fn_name();
            let method = !self.r.one_in(4);
            let body = self.r.one_in(3);
            members.push(Member::Fn(self.function(name, None, quals, method, body)));
        }
        if self.r.one_in(5) {
            let m = self.raw_member(true);
            let at = self.r.below(members.len() + 1);
            members.insert(at, m);
        }
        self.self_ty = None;
        self.clear_generics();
        let attrs = self.attrs(Place::Item);
        TraitDef { attrs, public, is_unsafe, name, generics, supers, preds, members, for_ty: None }
    }

    /// An impl at the top of the file, of a type the file defines: its own
    /// methods, or a trait. Each parameter of the type is declared again, or
    /// given a type (`_` for a lifetime).
    fn impl_def(&mut self) -> ImplDef {
        self.clear_generics();
        let def = self.types[self.r.below(self.types.len())].clone();
        let mut generics = Vec::new();
        let mut args = Vec::new();
        let mut all_declared = true;
        for g in &def.generics {
            let keep = !self.r.one_in(3);
            all_declared &= keep;
            match g {
                GenericParam::Lifetime(n, _) if keep => {
                    self.lifetimes.push(n.clone());
                    generics.push(GenericParam::Lifetime(n.clone(), Vec::new()));
                    args.push(GenericArg::Lifetime(Lifetime::Named(n.clone())));
                }
                GenericParam::Lifetime(..) => {
                    args.push(GenericArg::Lifetime(Lifetime::Anon { underscore: self.r.one_in(2) }));
                }
                GenericParam::Type(n, ..) if keep => {
                    self.ty_params.push(n.clone());
                    generics.push(GenericParam::Type(n.clone(), Vec::new(), None));
                    args.push(GenericArg::Type(named(n)));
                }
                GenericParam::Type(..) => {
                    let t = Type::Name(self.r.pick(&["i32", "u8", "String"]).to_string());
                    args.push(GenericArg::Type(t));
                }
                GenericParam::Const(n, t, _) if keep => {
                    self.const_params.push(n.clone());
                    generics.push(GenericParam::Const(n.clone(), t.clone(), None));
                    args.push(GenericArg::Const(n.clone()));
                }
                GenericParam::Const(_, t, _) => {
                    let value = if matches!(t, Type::Name(n) if n == "bool") { "false" } else { "2" };
                    args.push(GenericArg::Const(value.into()));
                }
            }
        }
        // The type's `where` clause, when every name in it is declared again.
        let preds = if all_declared && self.r.one_in(2) { def.preds.clone() } else { Vec::new() };
        let self_ty = if args.is_empty() { named(&def.name) } else { Type::Generic(vec![def.name.clone()], args) };
        self.self_ty = Some(SelfTy::Def(Box::new(def)));
        self.own_ty = Some(self_ty.clone());
        let (is_unsafe, trait_ref, members) = if self.r.one_in(2) {
            let (u, t, m) = self.implemented();
            (u, Some(t), m)
        } else {
            let members = (0..self.r.below(3) + 1).map(|_| self.member(true)).collect();
            (false, None, members)
        };
        self.self_ty = None;
        self.own_ty = None;
        self.clear_generics();
        let attrs = self.attrs(Place::Item);
        ImplDef { attrs, is_unsafe, generics, trait_ref, self_ty, preds, members }
    }

    // What the code in the bodies may name of the types.

    /// `Self`, inside a type the file defines, or one of those types.
    fn type_ref(&mut self) -> Option<(String, TypeDef)> {
        let own = match &self.self_ty {
            Some(SelfTy::Def(d)) => Some((**d).clone()),
            _ => None,
        };
        if let Some(d) = own
            && (self.types.is_empty() || self.r.one_in(2))
        {
            // Where `Self` would mean a reference, the type's name (spec 6).
            let head = if self.not_self { d.name.clone() } else { "Self".into() };
            return Some((head, d));
        }
        if self.types.is_empty() {
            return None;
        }
        let d = self.r.pick(&self.types).clone();
        Some((d.name.clone(), d))
    }

    /// A path to a constant of a type: `Self.MAX_1`, `Data0.lim1`.
    pub(super) fn assoc_const(&mut self) -> Option<Vec<String>> {
        let (head, def) = self.type_ref()?;
        let consts: Vec<String> = def
            .members
            .iter()
            .filter_map(|m| match m {
                Member::Const { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        if consts.is_empty() {
            return None;
        }
        Some(vec![head, self.r.pick(&consts).clone()])
    }

    /// A value a type names: a constant, a unit variant, a unit struct.
    pub(super) fn type_value(&mut self) -> Option<Expr> {
        let (head, def) = self.type_ref()?;
        let mut options: Vec<Vec<String>> = def
            .members
            .iter()
            .filter_map(|m| match m {
                Member::Const { name, .. } => Some(vec![head.clone(), name.clone()]),
                _ => None,
            })
            .collect();
        match &def.shape {
            Shape::Unit => options.push(vec![head.clone()]),
            Shape::Enum(vs) => {
                for v in vs.iter().filter(|v| matches!(v.shape, VariantShape::Unit)) {
                    options.push(vec![head.clone(), v.name.clone()]);
                }
            }
            _ => {}
        }
        if options.is_empty() {
            return None;
        }
        let p = self.r.pick(&options).clone();
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        Some(self.path(&p, &[]))
    }

    /// A function of a type, a constructor or a variant to call, with the
    /// number of its arguments. A method called this way takes its
    /// receiver first.
    pub(super) fn type_callee(&mut self) -> Option<(Expr, usize)> {
        let (head, def) = self.type_ref()?;
        let mut options: Vec<(Vec<String>, usize)> = Vec::new();
        for m in &def.members {
            if let Member::Fn(f) = m {
                options.push((vec![head.clone(), f.name.clone()], f.params.len() + usize::from(f.receiver.is_some())));
            }
        }
        match &def.shape {
            Shape::Tuple(ts) => options.push((vec![head.clone()], ts.len())),
            Shape::Enum(vs) => {
                for v in vs {
                    if let VariantShape::Tuple(ts) = &v.shape {
                        options.push((vec![head.clone(), v.name.clone()], ts.len()));
                    }
                }
            }
            _ => {}
        }
        if options.is_empty() {
            return None;
        }
        let (p, n) = self.r.pick(&options).clone();
        let p: Vec<&str> = p.iter().map(String::as_str).collect();
        let mut e = self.path(&p, &[]);
        // `Data0[u8].new()`: the type's arguments on its name.
        let takes_types = def.generics.iter().any(|g| matches!(g, GenericParam::Type(..)));
        if head != "Self" && p.len() > 1 && takes_types && self.r.one_in(4) {
            let args: Vec<Type> = def
                .generics
                .iter()
                .filter(|g| matches!(g, GenericParam::Type(..)))
                .map(|_| Type::Name(self.r.pick(&["u8", "i32", "String"]).to_string()))
                .collect();
            let lifetimes = def.generics.iter().any(|g| matches!(g, GenericParam::Lifetime(..)));
            let consts = def.generics.iter().any(|g| matches!(g, GenericParam::Const(..)));
            if !lifetimes && !consts && let Expr::Path(s) = &mut e {
                s[0].args = args;
                s[0].turbofish = self.r.one_in(4);
            }
        }
        Some((e, n))
    }

    /// A struct literal of `Self` or of a type the file defines: a struct
    /// with fields, a variant with fields, a union with one.
    pub(super) fn type_struct_lit(&mut self, d: usize) -> Option<Expr> {
        let (head, def) = self.type_ref()?;
        let (path, fields): (Vec<String>, Vec<String>) = match &def.shape {
            Shape::Fields(fs) => (vec![head], fs.iter().map(|f| f.name.clone()).collect()),
            Shape::Braces => (vec![head], Vec::new()),
            Shape::Union(fs) => (vec![head], vec![fs[self.r.below(fs.len())].name.clone()]),
            Shape::Enum(vs) => {
                let with: Vec<&Variant> = vs.iter().filter(|v| matches!(v.shape, VariantShape::Fields(_))).collect();
                let v = with.get(self.r.below(with.len().max(1)))?;
                let VariantShape::Fields(fs) = &v.shape else { return None };
                (vec![head, v.name.clone()], fs.iter().map(|f| f.name.clone()).collect())
            }
            _ => return None,
        };
        let mut out = Vec::new();
        for name in fields {
            let value = if self.in_scope(&name) && self.r.one_in(3) { None } else { Some(self.expr(d)) };
            let attr = self.field_attr();
            out.push(FieldInit { attr, name, value });
        }
        Some(Expr::Struct { path, fields: out, base: None })
    }

    /// `self.a` or `self.0`, in a method of a type with fields.
    pub(super) fn self_field(&mut self) -> Option<Expr> {
        if !self.in_scope("self") {
            return None;
        }
        let Some(SelfTy::Def(def)) = &self.self_ty else { return None };
        let me = Box::new(Expr::Local("self".into()));
        match &def.shape {
            Shape::Fields(fs) | Shape::Union(fs) if !fs.is_empty() => {
                let names: Vec<String> = fs.iter().map(|f| f.name.clone()).collect();
                Some(Expr::Field(me, self.r.pick(&names).clone()))
            }
            Shape::Tuple(ts) if !ts.is_empty() => {
                let n = ts.len();
                Some(Expr::TupleField(me, self.r.below(n)))
            }
            _ => None,
        }
    }

    /// `self.g3(...)`: a method of the type, on `self`.
    pub(super) fn self_method(&mut self, d: usize) -> Option<Expr> {
        if !self.in_scope("self") {
            return None;
        }
        let Some(SelfTy::Def(def)) = &self.self_ty else { return None };
        let methods: Vec<(String, usize)> = def
            .members
            .iter()
            .filter_map(|m| match m {
                Member::Fn(f) if f.receiver.is_some() => Some((f.name.clone(), f.params.len())),
                _ => None,
            })
            .collect();
        if methods.is_empty() {
            return None;
        }
        let (name, n) = self.r.pick(&methods).clone();
        let args = self.call_args(n, d);
        Some(Expr::Method { recv: Box::new(Expr::Local("self".into())), name, args_ty: Vec::new(), args })
    }

    /// A pattern of `Self` or of a type the file defines, and the names it
    /// binds: a struct or a tuple struct, or, where a pattern may fail, a
    /// variant.
    pub(super) fn type_pat(&mut self, depth: usize, refutable: bool) -> Option<(Pat, Vec<String>)> {
        let (head, def) = self.type_ref()?;
        let sub = |g: &mut Gen| if refutable { g.refutable_pat(depth.saturating_sub(1)) } else { g.irrefutable_pat(depth.saturating_sub(1)) };
        let fields_pat = |g: &mut Gen, path: Vec<String>, fs: &[Field]| {
            let mut names = Vec::new();
            let mut out = Vec::new();
            for f in fs {
                if g.r.one_in(3) {
                    continue;
                }
                if !g.in_scope(&f.name) && !names.contains(&f.name) && g.r.one_in(2) {
                    names.push(f.name.clone());
                    out.push(g.field_pat(&f.name, None));
                } else {
                    let (p, ns) = sub(g);
                    names.extend(ns);
                    out.push(g.field_pat(&f.name, Some(p)));
                }
            }
            let rest = out.len() < fs.len() || g.r.one_in(4);
            (Pat::Struct(path, out, rest), names)
        };
        let tuple_pat = |g: &mut Gen, path: Vec<String>, n: usize| {
            let mut names = Vec::new();
            let mut ps = Vec::new();
            for _ in 0..n {
                let (p, ns) = sub(g);
                names.extend(ns);
                ps.push(p);
            }
            if g.r.one_in(4) {
                ps.truncate(n / 2);
                ps.push(Pat::Rest);
                names = ps.iter().flat_map(|p| p.names()).collect();
            }
            (Pat::TupleStruct(path, ps), names)
        };
        // Braces with numbered fields: `Pair { 0: a, .. }`.
        let numbered_pat = |g: &mut Gen, path: Vec<String>, n: usize| {
            let mut names = Vec::new();
            let mut fields = Vec::new();
            for i in 0..n {
                if g.r.one_in(3) {
                    continue;
                }
                let (p, ns) = sub(g);
                names.extend(ns);
                fields.push(g.field_pat(&i.to_string(), Some(p)));
            }
            let rest = fields.len() < n || g.r.one_in(4);
            (Pat::Struct(path, fields, rest), names)
        };
        let numbered = self.r.one_in(4);
        match &def.shape {
            Shape::Fields(fs) => Some(fields_pat(self, vec![head], fs)),
            Shape::Tuple(ts) if numbered => Some(numbered_pat(self, vec![head], ts.len())),
            Shape::Tuple(ts) => Some(tuple_pat(self, vec![head], ts.len())),
            // Spec 8: a single lowercase name is a new binding, even one the
            // file declares as a type; such a unit struct is matched with
            // braces.
            Shape::Unit if head.starts_with(|c: char| c.is_ascii_lowercase()) => {
                Some((Pat::Struct(vec![head], Vec::new(), false), Vec::new()))
            }
            Shape::Unit => Some((Pat::Path(vec![head]), Vec::new())),
            Shape::Enum(vs) if refutable && !vs.is_empty() => {
                let v = vs[self.r.below(vs.len())].clone();
                let path = vec![head, v.name.clone()];
                Some(match &v.shape {
                    VariantShape::Unit => (Pat::Path(path), Vec::new()),
                    VariantShape::Tuple(ts) if numbered => numbered_pat(self, path, ts.len()),
                    VariantShape::Tuple(ts) => tuple_pat(self, path, ts.len()),
                    VariantShape::Fields(fs) => fields_pat(self, path, fs),
                })
            }
            _ => None,
        }
    }
}
