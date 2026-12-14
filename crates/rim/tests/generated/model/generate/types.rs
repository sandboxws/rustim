//! Types, generic parameters and `where` clauses: spec 4 and 5.
//!
//! A lifetime is used only where a parameter list around declared it, and
//! a type parameter only in the function that declared it. `_` as a
//! generic argument is the anonymous lifetime in a signature and a type to
//! infer in a body (spec 5), so a type knows where it is made.

use super::*;

/// Where a type is made, which decides what it may contain.
#[derive(Clone, Copy)]
pub(super) struct Place {
    /// In a signature: `_` as a generic argument is `'_`, and nothing is
    /// inferred.
    pub sig: bool,
    /// Where an `impl` type may stand: the parameters and the return type
    /// of a function, outside function types and bounds.
    pub impls: bool,
    /// In the return type, where an `impl` may end in `use[...]`.
    pub ret: bool,
    /// Where the anonymous lifetime may stand: not in the type of a field,
    /// a constant or an associated type.
    pub anon: bool,
}

pub(super) const BODY: Place = Place { sig: false, impls: false, ret: false, anon: true };
/// The type of a field, a constant or an associated type.
pub(super) const ITEM: Place = Place { sig: true, impls: false, ret: false, anon: false };
/// A signature, outside the places where `impl` may stand.
pub(super) const SIG: Place = Place { sig: true, impls: false, ret: false, anon: true };

/// Whether the arguments of a type have an anonymous lifetime.
fn has_anon(t: &Type) -> bool {
    matches!(t, Type::Generic(_, args) if args.iter().any(|a| matches!(a, GenericArg::Lifetime(Lifetime::Anon { .. }))))
}

/// A type's anonymous lifetimes as they are written in a signature, where
/// `_` may be one, or elsewhere, where `_` is a type to infer and only
/// `'_` is the lifetime (spec 4).
fn anon_where(t: Type, sig: bool) -> Type {
    match t {
        Type::Generic(segs, args) => Type::Generic(
            segs,
            args.into_iter()
                .map(|a| match a {
                    GenericArg::Lifetime(Lifetime::Anon { underscore }) => {
                        GenericArg::Lifetime(Lifetime::Anon { underscore: underscore && sig })
                    }
                    a => a,
                })
                .collect(),
        ),
        t => t,
    }
}

/// Inside a function type or a bound, where `impl` cannot stand.
fn inner(place: Place) -> Place {
    Place { impls: false, ret: false, ..place }
}

/// Lowercase names for lifetimes: mostly short ones, a few that are also a
/// module, a word of Rustim or a closure's `it`.
const LIFETIMES: &[&str] = &["a", "b", "c", "de", "src"];
const TRICKY_LIFETIMES: &[&str] = &["m0", "it", "raw", "own", "out"];
const TYPE_PARAMS: &[&str] = &["T", "U", "V", "K", "W", "E"];
const CONST_PARAMS: &[&str] = &["N", "M", "SIZE", "LEN"];
const LEAVES: &[&str] = &["i32", "u8", "u64", "usize", "f64", "bool", "char", "String", "Point", "Shape"];
/// Names that a function type gives its parameters, to document them.
const FN_PARAM_NAMES: &[&str] = &["width", "height", "n", "_"];
/// Traits with no arguments.
const PLAIN_TRAITS: &[&[&str]] = &[
    &["Clone"],
    &["Copy"],
    &["Default"],
    &["Send"],
    &["Sync"],
    &["PartialEq"],
    &["std", "fmt", "Debug"],
    &["std", "fmt", "Display"],
    &["std", "hash", "Hash"],
];
/// Types that take one type argument.
const CONTAINERS: &[&[&str]] = &[&["Vec"], &["Box"], &["Option"], &["std", "rc", "Rc"]];
/// Traits that a `dyn` may add to its first.
const AUTO_TRAITS: &[&[&str]] = &[&["Send"], &["Sync"]];
/// Traits with one type argument.
const CONVERSIONS: &[&[&str]] = &[&["AsRef"], &["Into"], &["From"], &["std", "borrow", "Borrow"]];
/// A trait and one of its associated types, for `(T as Trait).Item`.
const ASSOCIATED: &[(&[&str], &str)] = &[
    (&["IntoIterator"], "Item"),
    (&["IntoIterator"], "IntoIter"),
    (&["Iterator"], "Item"),
    (&["std", "ops", "Deref"], "Target"),
    (&["std", "str", "FromStr"], "Err"),
];

fn path(segs: &[&str]) -> Vec<String> {
    segs.iter().map(|s| s.to_string()).collect()
}

fn generic(segs: &[&str], args: Vec<GenericArg>) -> Type {
    Type::Generic(path(segs), args)
}

impl Gen {
    fn pick_path(&mut self, from: &[&[&str]]) -> Vec<String> {
        path(self.r.pick::<&[&str]>(from))
    }

    /// A type in a body.
    pub(super) fn ty(&mut self, depth: usize) -> Type {
        self.ty_in(depth, BODY)
    }

    /// The type of a parameter (`ret` false) or the return type.
    pub(super) fn sig_ty(&mut self, depth: usize, ret: bool) -> Type {
        if ret && self.r.one_in(30) {
            return Type::Never;
        }
        self.ty_in(depth, Place { sig: true, impls: true, ret, anon: true })
    }

    pub(super) fn leaf(&mut self, place: Place) -> Type {
        if !self.ty_params.is_empty() && self.r.one_in(3) {
            let names = self.ty_params.clone();
            return Type::Name(self.r.pick(&names).clone());
        }
        if !place.sig && self.r.one_in(20) {
            return Type::Infer;
        }
        if self.self_ty.is_some() && self.r.one_in(8) {
            // Where `Self` would mean a reference, the type as written
            // (spec 6), where its anonymous lifetimes may stand.
            match &self.own_ty {
                Some(t) if self.not_self && (place.anon || !has_anon(t)) => return anon_where(t.clone(), place.sig),
                _ if self.not_self => {}
                _ => return Type::Name("Self".into()),
            }
        }
        if let Some(t) = self.assoc_ty() {
            return t;
        }
        if (!self.types.is_empty() || !self.aliases.is_empty()) && self.r.one_in(8) {
            return self.declared_ty(place);
        }
        Type::Name(self.r.pick(LEAVES).to_string())
    }

    /// `Self.Item`, in a trait that has an associated type.
    fn assoc_ty(&mut self) -> Option<Type> {
        let Some(SelfTy::Trait(names)) = &self.self_ty else { return None };
        if names.is_empty() || !self.r.one_in(4) {
            return None;
        }
        let names = names.clone();
        let name = self.r.pick(&names).clone();
        Some(Type::Path(vec!["Self".into(), name]))
    }

    /// A type the file defines or names with an alias, with arguments for
    /// its parameters, perhaps leaving out those with defaults.
    pub(super) fn declared_ty(&mut self, place: Place) -> Type {
        let k = self.r.below(self.types.len() + self.aliases.len());
        let (name, generics) = match self.types.get(k) {
            Some(t) => (t.name.clone(), t.generics.clone()),
            None => self.aliases[k - self.types.len()].clone(),
        };
        let mut args = Vec::new();
        for g in &generics {
            match g {
                GenericParam::Lifetime(..) => args.push(GenericArg::Lifetime(self.lifetime(place, true))),
                GenericParam::Type(_, _, default) => {
                    if default.is_some() && self.r.one_in(2) {
                        break;
                    }
                    let t = self.leaf(place);
                    args.push(GenericArg::Type(t));
                }
                GenericParam::Const(_, t, default) => {
                    if default.is_some() && self.r.one_in(2) {
                        break;
                    }
                    let value = if matches!(t, Type::Name(n) if n == "bool") { "true" } else { "3" };
                    args.push(GenericArg::Const(value.into()));
                }
            }
        }
        if args.is_empty() { Type::Name(name) } else { Type::Generic(vec![name], args) }
    }

    pub(super) fn ty_in(&mut self, depth: usize, place: Place) -> Type {
        if depth == 0 || self.r.one_in(3) {
            return self.leaf(place);
        }
        let d = depth - 1;
        let impls = if place.impls { 3 } else { 0 };
        match self.r.weighted(&[4, 4, 3, 6, 2, 2, 2, 2, 3, 1, 3, impls, 1, 2, 1, 1, 1, 1]) {
            0 => {
                let name = self.pick_path(CONTAINERS);
                let arg = self.ty_in(d, place);
                Type::Generic(name, vec![GenericArg::Type(arg)])
            }
            1 => Type::Option(Box::new(self.ty_in(d, place))),
            2 => Type::Result(Box::new(self.ty_in(d, place)), Box::new(self.ty_in(d, place))),
            3 => {
                let lifetime = match self.r.below(6) {
                    0 => Some(self.lifetime(place, false)),
                    1 if !self.lifetimes.is_empty() => Some(self.named_lifetime()),
                    _ => None,
                };
                let inner = match self.r.below(5) {
                    0 => Type::Name("str".into()),
                    1 => self.dyn_ty(d, place),
                    2 if place.impls => self.impl_ty(d, place),
                    _ => self.ty_in(d, place),
                };
                Type::Ref { lifetime, mutable: self.r.one_in(3), inner: Box::new(inner) }
            }
            4 => {
                let inner = if self.r.one_in(3) { self.dyn_ty(d, place) } else { self.ty_in(d, place) };
                Type::Ptr { mutable: self.r.one_in(2), inner: Box::new(inner) }
            }
            5 => Type::Slice(Box::new(self.ty_in(d, place))),
            6 => {
                let len = match self.r.below(4) {
                    0 if !self.const_params.is_empty() => {
                        let names = self.const_params.clone();
                        self.r.pick(&names).clone()
                    }
                    1 => "LIMIT".to_string(),
                    2 if !self.values.is_empty() => {
                        let values = self.values.clone();
                        self.r.pick(&values).clone()
                    }
                    _ => self.r.pick(&["0", "1", "3"]).to_string(),
                };
                Type::Array(Box::new(self.ty_in(d, place)), len)
            }
            7 => {
                let n = self.r.below(4);
                Type::Tuple((0..n).map(|_| self.ty_in(d, place)).collect())
            }
            8 => Type::FnPtr(Box::new(self.fn_ptr(d, place, &[]))),
            9 => {
                let binder = self.binder();
                let f = self.fn_ptr(d, place, &binder);
                self.lifetimes.truncate(self.lifetimes.len() - binder.len());
                Type::ForAll(binder, Box::new(Type::FnPtr(Box::new(f))))
            }
            10 => {
                let t = self.dyn_ty(d, place);
                generic(&["Box"], vec![GenericArg::Type(t)])
            }
            11 => self.impl_ty(d, place),
            12 => {
                let (tr, name) = *self.r.pick(ASSOCIATED);
                let of = if !self.ty_params.is_empty() && self.r.one_in(2) {
                    let names = self.ty_params.clone();
                    Type::Name(self.r.pick(&names).clone())
                } else {
                    self.ty_in(d, inner(place))
                };
                Type::Qualified(Box::new(of), TraitRef::Path(path(tr), Vec::new()), name)
            }
            13 => {
                let l = GenericArg::Lifetime(self.lifetime(place, true));
                match self.r.below(3) {
                    0 => generic(&["std", "fmt", "Formatter"], vec![l]),
                    1 => generic(&["std", "borrow", "Cow"], vec![l, GenericArg::Type(Type::Name("str".into()))]),
                    _ => {
                        let t = self.ty_in(d, place);
                        generic(&["Wrap"], vec![l, GenericArg::Type(t)])
                    }
                }
            }
            14 => Type::Paren(Box::new(self.ty_in(d, place))),
            15 => {
                let (k, v) = (self.ty_in(d, place), self.ty_in(d, place));
                if self.r.one_in(2) {
                    generic(&["std", "collections", "HashMap"], vec![GenericArg::Type(k), GenericArg::Type(v)])
                } else {
                    generic(&["Result"], vec![GenericArg::Type(k), GenericArg::Type(v)])
                }
            }
            16 => {
                let n = match self.r.below(6) {
                    0 if !self.const_params.is_empty() => {
                        let names = self.const_params.clone();
                        self.r.pick(&names).clone()
                    }
                    // Braces that hold more than a negative literal stay in
                    // Rust, also when what they hold starts with `-`.
                    1 if !self.const_params.is_empty() => {
                        let names = self.const_params.clone();
                        format!("{{-{}}}", self.r.pick(&names))
                    }
                    2 => "-1".to_string(),
                    3 => "{2 + 1}".to_string(),
                    4 => "{-(2 - 1)}".to_string(),
                    _ => "3".to_string(),
                };
                let t = self.ty_in(d, place);
                generic(&["Grid"], vec![GenericArg::Type(t), GenericArg::Const(n)])
            }
            _ => Type::Path(path(&["m0", "Unit0"])),
        }
    }

    /// A lifetime: `static`, `'_`, or one a parameter list declared. In a
    /// signature, as a generic argument (`arg`), `'_` may be written `_`.
    pub(super) fn lifetime(&mut self, place: Place, arg: bool) -> Lifetime {
        match self.r.below(4) {
            0 => Lifetime::Static,
            1 if place.anon => Lifetime::Anon { underscore: arg && place.sig && self.r.one_in(2) },
            _ if !self.lifetimes.is_empty() => self.named_lifetime(),
            _ => Lifetime::Static,
        }
    }

    pub(super) fn named_lifetime(&mut self) -> Lifetime {
        let names = self.lifetimes.clone();
        Lifetime::Named(self.r.pick(&names).clone())
    }

    /// Now and then one of the lifetimes declared around, for a reference.
    pub(super) fn maybe_named_lifetime(&mut self) -> Option<Lifetime> {
        (!self.lifetimes.is_empty() && self.r.one_in(4)).then(|| self.named_lifetime())
    }

    /// A name for a new lifetime, not one already in scope.
    fn new_lifetime(&mut self) -> String {
        let names = if self.r.one_in(6) { TRICKY_LIFETIMES } else { LIFETIMES };
        let free: Vec<&str> = names.iter().copied().filter(|n| !self.lifetimes.iter().any(|l| l == n)).collect();
        if free.is_empty() {
            return format!("l{}", self.lifetimes.len());
        }
        self.r.pick(&free).to_string()
    }

    /// The lifetimes of a `for[...]`, in scope until the caller drops them.
    fn binder(&mut self) -> Vec<String> {
        let n = self.r.below(2) + 1;
        let mut names = Vec::new();
        for _ in 0..n {
            let name = self.new_lifetime();
            self.lifetimes.push(name.clone());
            names.push(name);
        }
        names
    }

    /// A function type. Under a `for[...]` (`binder`), its first parameter
    /// is a reference with the first lifetime of the binder.
    fn fn_ptr(&mut self, depth: usize, place: Place, binder: &[String]) -> FnPtr {
        let place = inner(place);
        let abi = match self.r.below(12) {
            0 => Some("extern \"C\""),
            1 => Some("extern"),
            _ => None,
        };
        let mut params = Vec::new();
        if let Some(l) = binder.first() {
            let t = if self.r.one_in(2) { Type::Name("str".into()) } else { self.ty_in(depth, place) };
            let r = Type::Ref { lifetime: Some(Lifetime::Named(l.clone())), mutable: false, inner: Box::new(t) };
            params.push((None, r));
        }
        for _ in 0..self.r.below(3) {
            let name = if self.r.one_in(3) { Some(*self.r.pick(FN_PARAM_NAMES)) } else { None };
            params.push((name, self.ty_in(depth, place)));
        }
        let variadic = abi == Some("extern \"C\"") && !params.is_empty() && self.r.one_in(3);
        let ret = match self.r.below(8) {
            0 => Some(Type::Never),
            1..=3 => Some(self.ty_in(depth, place)),
            _ => None,
        };
        FnPtr { is_unsafe: self.r.one_in(5), abi, params, variadic, ret }
    }

    /// `dyn` and its bounds: a trait, perhaps `Send`, perhaps a lifetime.
    fn dyn_ty(&mut self, depth: usize, place: Place) -> Type {
        let mut bounds = vec![self.trait_bound(depth, place)];
        if self.r.one_in(3) {
            bounds.push(Bound::Trait(TraitRef::Path(self.pick_path(AUTO_TRAITS), Vec::new())));
        }
        if self.r.one_in(3) {
            bounds.push(Bound::Lifetime(self.lifetime(place, false)));
        }
        let t = Type::Dyn(bounds);
        if self.r.one_in(4) { Type::Paren(Box::new(t)) } else { t }
    }

    /// `impl` and its bounds. In a return type the last may be `use[...]`.
    fn impl_ty(&mut self, depth: usize, place: Place) -> Type {
        let mut bounds = vec![self.trait_bound(depth, place)];
        if self.r.one_in(3) {
            bounds.push(self.trait_bound(depth, place));
        }
        if self.r.one_in(4) {
            bounds.push(Bound::Lifetime(self.lifetime(place, false)));
        }
        if place.ret && self.r.one_in(3) {
            let mut args: Vec<GenericArg> = Vec::new();
            for l in self.lifetimes.clone() {
                if self.r.one_in(2) {
                    args.push(GenericArg::Lifetime(Lifetime::Named(l)));
                }
            }
            for t in self.ty_params.clone() {
                if self.r.one_in(2) {
                    args.push(GenericArg::Type(Type::Name(t)));
                }
            }
            bounds.push(Bound::Use(args));
        }
        let t = Type::Impl(bounds);
        if self.r.one_in(4) { Type::Paren(Box::new(t)) } else { t }
    }

    /// A bound that names a trait: plain, with arguments, `Fn(...)`, or
    /// higher-ranked.
    fn trait_bound(&mut self, depth: usize, place: Place) -> Bound {
        let place = inner(place);
        if self.r.one_in(6) {
            let binder = self.binder();
            let l = Lifetime::Named(binder[0].clone());
            let arg = Type::Ref { lifetime: Some(l.clone()), mutable: false, inner: Box::new(Type::Name("str".into())) };
            let ret = if self.r.one_in(2) {
                Some(Box::new(Type::Ref { lifetime: Some(l), mutable: false, inner: Box::new(Type::Name("str".into())) }))
            } else {
                None
            };
            let name = self.r.pick(&["Fn", "FnMut", "FnOnce"]).to_string();
            self.lifetimes.truncate(self.lifetimes.len() - binder.len());
            return Bound::ForAll(binder, TraitRef::Fn(name, vec![arg], ret));
        }
        Bound::Trait(self.trait_ref(depth, place))
    }

    pub(super) fn trait_ref(&mut self, depth: usize, place: Place) -> TraitRef {
        let d = depth.saturating_sub(1);
        match self.r.below(8) {
            0 => {
                let arg = self.ty_in(d, place);
                TraitRef::Path(path(&["Iterator"]), vec![GenericArg::Binding("Item".into(), arg)])
            }
            1 => {
                let b = Bound::Trait(TraitRef::Path(self.pick_path(PLAIN_TRAITS), Vec::new()));
                TraitRef::Path(path(&["Iterator"]), vec![GenericArg::Constraint("Item".into(), vec![b])])
            }
            2 => {
                let name = self.pick_path(CONVERSIONS);
                let arg = self.ty_in(d, place);
                TraitRef::Path(name, vec![GenericArg::Type(arg)])
            }
            3 => {
                let n = self.r.below(3);
                let args = (0..n).map(|_| self.ty_in(d, place)).collect();
                let ret = if self.r.one_in(2) { Some(Box::new(self.ty_in(d, place))) } else { None };
                TraitRef::Fn(self.r.pick(&["Fn", "FnMut", "FnOnce"]).to_string(), args, ret)
            }
            4 => {
                let out = self.ty_in(d, place);
                let mut args = Vec::new();
                if self.r.one_in(2) {
                    args.push(GenericArg::Type(self.ty_in(d, place)));
                }
                args.push(GenericArg::Binding("Output".into(), out));
                TraitRef::Path(path(&["std", "ops", "Add"]), args)
            }
            _ => TraitRef::Path(self.pick_path(PLAIN_TRAITS), Vec::new()),
        }
    }

    /// The bounds of a type parameter, or of a type in a `where` clause.
    pub(super) fn param_bounds(&mut self) -> Vec<Bound> {
        let place = SIG;
        let mut bounds = Vec::new();
        for _ in 0..self.r.below(3) + 1 {
            let b = match self.r.below(8) {
                0 => Bound::Maybe("Sized".into()),
                1 => Bound::Lifetime(self.lifetime(place, false)),
                _ => self.trait_bound(1, place),
            };
            bounds.push(b);
        }
        bounds
    }

    /// The generic parameters of a function and its `where` clause. The
    /// parameters stay in scope for the rest of the function.
    pub(super) fn generics(&mut self) -> (Vec<GenericParam>, Vec<Pred>) {
        let mut params = Vec::new();
        let mut preds = Vec::new();
        if self.r.one_in(2) {
            return (params, preds);
        }
        for _ in 0..self.r.weighted(&[4, 4, 1]) {
            let name = self.new_lifetime();
            let mut bounds = Vec::new();
            if !self.lifetimes.is_empty() && self.r.one_in(3) {
                bounds.push(self.named_lifetime());
                if self.r.one_in(3) {
                    bounds.push(Lifetime::Static);
                }
            }
            self.lifetimes.push(name.clone());
            if !bounds.is_empty() && self.r.one_in(3) {
                preds.push(Pred::Lifetime(name.clone(), bounds));
                bounds = Vec::new();
            }
            params.push(GenericParam::Lifetime(name, bounds));
        }
        // Names first, so that a bound may name a parameter after it.
        let mut kinds = Vec::new();
        for _ in 0..self.r.weighted(&[3, 4, 2, 1]) {
            if self.r.one_in(4) {
                let name = self.pick_new(CONST_PARAMS, |g| &g.const_params);
                self.const_params.push(name.clone());
                kinds.push((name, true));
            } else {
                let name = self.pick_new(TYPE_PARAMS, |g| &g.ty_params);
                self.ty_params.push(name.clone());
                kinds.push((name, false));
            }
        }
        for (name, is_const) in kinds {
            if is_const {
                let t = Type::Name(self.r.pick(&["usize", "u8", "bool", "i32"]).to_string());
                params.push(GenericParam::Const(name, t, None));
                continue;
            }
            let bounds = if self.r.one_in(3) { Vec::new() } else { self.param_bounds() };
            if !bounds.is_empty() && self.r.one_in(3) {
                preds.push(Pred::Type(Type::Name(name.clone()), bounds));
                params.push(GenericParam::Type(name, Vec::new(), None));
            } else {
                params.push(GenericParam::Type(name, bounds, None));
            }
        }
        if self.r.one_in(4) {
            let sig = SIG;
            let pred = match self.r.below(3) {
                0 if !self.ty_params.is_empty() => {
                    let names = self.ty_params.clone();
                    let t = Type::Name(self.r.pick(&names).clone());
                    let binder = self.binder();
                    let l = Lifetime::Named(binder[0].clone());
                    let arg = Type::Ref { lifetime: Some(l), mutable: false, inner: Box::new(Type::Name("u8".into())) };
                    let f = TraitRef::Fn("Fn".into(), vec![arg], None);
                    self.lifetimes.truncate(self.lifetimes.len() - binder.len());
                    Pred::Type(Type::ForAll(binder, Box::new(t)), vec![Bound::Trait(f)])
                }
                _ => {
                    let t = self.ty_in(1, sig);
                    let t = if matches!(t, Type::Result(..)) { generic(&["Vec"], vec![GenericArg::Type(t)]) } else { t };
                    Pred::Type(t, self.param_bounds())
                }
            };
            preds.push(pred);
        }
        (params, preds)
    }

    /// Defaults for the last type and const parameters of a type or a
    /// trait: Rust takes them only after the parameters without.
    pub(super) fn defaults(&mut self, params: &mut [GenericParam], in_trait: bool) {
        for p in params.iter_mut().rev() {
            if !self.r.one_in(3) {
                return;
            }
            match p {
                GenericParam::Type(_, _, default) => {
                    *default = Some(if in_trait && self.r.one_in(2) {
                        Type::Name("Self".into())
                    } else {
                        Type::Name(self.r.pick(&["i32", "u8", "String", "Point"]).to_string())
                    });
                }
                GenericParam::Const(_, t, default) => {
                    *default = Some(match t {
                        Type::Name(n) if n == "bool" => "true".to_string(),
                        Type::Name(n) if n == "i32" => self.r.pick(&["-1", "7"]).to_string(),
                        Type::Name(n) if n == "usize" && self.r.one_in(3) => "LIMIT".to_string(),
                        _ => "3".to_string(),
                    });
                }
                GenericParam::Lifetime(..) => return,
            }
        }
    }

    /// One of `names` that is not taken yet, or a name made for the case,
    /// when a method has more parameters than its type leaves free.
    fn pick_new(&mut self, names: &[&str], taken: fn(&Gen) -> &Vec<String>) -> String {
        let free: Vec<&str> = names.iter().copied().filter(|n| !taken(self).iter().any(|t| t == n)).collect();
        if free.is_empty() {
            let n = taken(self).len();
            return if names == CONST_PARAMS { format!("N_{n}") } else { format!("Ty{n}") };
        }
        self.r.pick(&free).to_string()
    }

    /// What comes before `fn`.
    pub(super) fn quals(&mut self) -> (Option<&'static str>, Quals) {
        let public = match self.r.below(10) {
            0..=1 => Some("pub"),
            2 => Some("pub(crate)"),
            _ => None,
        };
        let is_const = self.r.one_in(10);
        let is_async = !is_const && self.r.one_in(8);
        let abi = match self.r.below(20) {
            0 if !is_async => Some("extern \"C\""),
            1 if !is_async => Some("extern"),
            _ => None,
        };
        (public, Quals { is_const, is_async, is_unsafe: self.r.one_in(8), abi })
    }
}
