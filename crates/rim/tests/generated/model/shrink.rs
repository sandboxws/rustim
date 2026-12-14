//! Makes a failing program smaller while it still fails the same way.
//!
//! An edit replaces a node with a part of it or with something simpler, or
//! drops a statement, an argument, an arm, a field or an item. An edited
//! program is tried only if it is still one the generator could have made
//! (see `valid`): a program that means something else in Rustim than the
//! model says would fail for a reason of its own.

use super::ast::*;
use super::rim::{block_form, trailing_closure};

/// The smallest program found for which `fails` still holds, after at
/// most `budget` tries.
pub fn shrink(file: &File, fails: &mut dyn FnMut(&File) -> bool, budget: usize) -> File {
    let mut best = file.clone();
    let mut tries = 0;
    // Without comments, if they have nothing to do with it.
    if best.layout != 0 {
        let plain = File { layout: 0, ..best.clone() };
        tries += 1;
        if fails(&plain) {
            best = plain;
        }
    }
    loop {
        let mut changed = false;
        let mut k = 0;
        loop {
            if tries >= budget {
                return best;
            }
            let mut candidate = best.clone();
            let mut edit = Edit { skip: k, made: false };
            edit.file(&mut candidate);
            if !edit.made {
                break;
            }
            if valid(&candidate) {
                tries += 1;
                if fails(&candidate) {
                    // The edit at `k` is another one now.
                    best = candidate;
                    changed = true;
                    continue;
                }
            }
            k += 1;
        }
        if !changed {
            return best;
        }
    }
}

/// Counts edits in a fixed order and makes the one at `skip`.
struct Edit {
    skip: usize,
    made: bool,
}

impl Edit {
    fn pick<T>(&mut self, options: Vec<T>) -> Option<T> {
        if self.made {
            return None;
        }
        if self.skip < options.len() {
            self.made = true;
            return options.into_iter().nth(self.skip);
        }
        self.skip -= options.len();
        None
    }

    fn file(&mut self, f: &mut File) {
        let mut options = Vec::new();
        for i in 0..f.items.len() {
            // An item that declares a name the others use stays.
            let unused = |name: &str| {
                let others: Vec<Item> =
                    f.items.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, item)| item.clone()).collect();
                !mentions(&super::rim::file(&File { items: others, script: f.script.clone(), layout: f.layout }).text, name)
            };
            let removable = match &f.items[i] {
                Item::Fn(_) | Item::Impl(_) => true,
                Item::Fixed { rim, .. } => declared_name(rim).is_none_or(unused),
                Item::Type(t) => unused(&t.name),
                Item::Trait(t) => unused(&t.name),
                Item::Value(v) => v.name == "_" || unused(&v.name),
                Item::Alias(a) => unused(&a.name),
                Item::Mod(m) => unused(&m.name),
                Item::Extern(b) => b.items.iter().all(|d| unused(&d.name)),
                Item::Use(_)
                | Item::Inner(_)
                | Item::ExternCrate { .. }
                | Item::Test(_)
                | Item::Raw(_)
                | Item::MacroRules(..)
                | Item::Macro(..) => true,
            };
            if removable {
                let mut smaller = f.clone();
                smaller.items.remove(i);
                options.push(smaller);
            }
            if let Some(bare) = without_attrs(&f.items[i]) {
                let mut smaller = f.clone();
                smaller.items[i] = bare;
                options.push(smaller);
            }
        }
        // A declaration of an `extern` block that the rest does not use.
        for (i, item) in f.items.iter().enumerate() {
            let Item::Extern(b) = item else { continue };
            for j in (0..b.items.len()).filter(|_| b.items.len() > 1) {
                let mut smaller = f.clone();
                let Item::Extern(left) = &mut smaller.items[i] else { unreachable!() };
                let taken = left.items.remove(j);
                if !mentions(&super::rim::file(&smaller).text, &taken.name) {
                    options.push(smaller);
                }
            }
        }
        // An item of a module, at any depth, on the same terms.
        for (items, taken) in mod_removals(&f.items) {
            let smaller = File { items, script: f.script.clone(), layout: f.layout };
            let unused = |name: &str| !mentions(&super::rim::file(&smaller).text, name);
            let removable = match &taken {
                Item::Value(v) => v.name == "_" || unused(&v.name),
                Item::Mod(m) => unused(&m.name),
                Item::Extern(b) => b.items.iter().all(|d| unused(&d.name)),
                _ => true,
            };
            if removable {
                options.push(smaller);
            }
        }
        // A single-file program: an item among its statements goes back up
        // with the others, where it is taken out only if nothing uses it;
        // a statement is left out.
        if let Some(stmts) = &f.script {
            for i in 0..stmts.len() {
                let mut smaller = f.clone();
                let script = smaller.script.as_mut().expect("a program");
                if let Stmt::Item(item) = script.remove(i) {
                    smaller.items.push(*item);
                }
                options.push(smaller);
            }
        }
        if let Some(smaller) = self.pick(options) {
            *f = smaller;
            return;
        }
        if let Some(stmts) = &mut f.script {
            for s in stmts.iter_mut().filter(|s| !matches!(s, Stmt::Item(_))) {
                self.stmt(s);
                if self.made {
                    return;
                }
            }
        }
        for item in &mut f.items {
            match item {
                Item::Fn(func) => self.func(func),
                Item::Type(t) => self.type_def(t),
                Item::Trait(t) => self.trait_def(t),
                Item::Impl(i) => self.impl_def(i),
                Item::Value(v) => {
                    self.ty(&mut v.ty);
                    self.expr(&mut v.value);
                }
                Item::Alias(a) => {
                    if let Some(preds) = self.pick(Self::smaller(&a.preds, 0)) {
                        a.preds = preds;
                    }
                    self.params(&mut a.generics, &mut a.preds);
                    self.ty(&mut a.ty);
                }
                Item::Mod(m) => self.mod_items(&mut m.items),
                Item::Extern(b) => self.extern_block(b),
                Item::Test(t) => self.test_def(t),
                Item::Macro(_, args) => self.macro_args(args),
                Item::Use(_)
                | Item::Inner(_)
                | Item::ExternCrate { .. }
                | Item::Fixed { .. }
                | Item::Raw(_)
                | Item::MacroRules(..) => {}
            }
            if self.made {
                return;
            }
        }
    }

    /// A test, with a shorter string, or a smaller body.
    fn test_def(&mut self, t: &mut TestDef) {
        if t.says != "t" && self.pick(vec![()]).is_some() {
            t.rim = "\"t\"".into();
            t.says = "t".into();
            return;
        }
        self.block(&mut t.body);
    }

    /// The items of a module, each made smaller; `file` takes them out.
    fn mod_items(&mut self, items: &mut [Item]) {
        for item in items {
            if let Some(bare) = without_attrs(item)
                && let Some(bare) = self.pick(vec![bare])
            {
                *item = bare;
                return;
            }
            match item {
                Item::Fn(f) => self.func(f),
                Item::Value(v) => {
                    self.ty(&mut v.ty);
                    self.expr(&mut v.value);
                }
                Item::Mod(m) => self.mod_items(&mut m.items),
                Item::Extern(b) => self.extern_block(b),
                Item::Test(t) => self.test_def(t),
                _ => {}
            }
            if self.made {
                return;
            }
        }
    }

    /// The types of what an `extern` block declares, each made smaller.
    fn extern_block(&mut self, b: &mut ExternBlock) {
        for d in &mut b.items {
            match &mut d.kind {
                ForeignKind::Fn { params, ret, .. } => {
                    params.iter_mut().for_each(|(_, t)| self.ty(t));
                    if let Some(r) = ret {
                        self.ty(r);
                    }
                }
                ForeignKind::Static { ty, .. } => self.ty(ty),
            }
        }
    }

    /// Smaller versions of a list, each without one of its elements, as
    /// long as `min` are left.
    fn smaller<T: Clone>(items: &[T], min: usize) -> Vec<Vec<T>> {
        if items.len() <= min {
            return Vec::new();
        }
        (0..items.len()).map(|i| without(items, i)).collect()
    }

    fn type_def(&mut self, t: &mut TypeDef) {
        let mut options = Vec::new();
        let with = |f: &dyn Fn(&mut TypeDef)| {
            let mut c = t.clone();
            f(&mut c);
            c
        };
        for ms in Self::smaller(&t.members, 0) {
            options.push(with(&|c| c.members = ms.clone()));
        }
        for is in Self::smaller(&t.impls, 0) {
            options.push(with(&|c| c.impls = is.clone()));
        }
        for gs in Self::smaller(&t.generics, 0) {
            options.push(with(&|c| c.generics = gs.clone()));
        }
        for ps in Self::smaller(&t.preds, 0) {
            options.push(with(&|c| c.preds = ps.clone()));
        }
        if !t.attrs.is_empty() || t.cfg.is_some() || t.public.is_some() || !t.docs.is_empty() {
            options.push(with(&|c| {
                c.docs.clear();
                c.attrs.clear();
                c.cfg = None;
                c.public = None;
            }));
        }
        let part_attrs = match &t.shape {
            Shape::Fields(fs) | Shape::Union(fs) => fs.iter().any(|f| !f.attrs.is_empty()),
            Shape::Enum(vs) => vs.iter().any(|v| {
                !v.attrs.is_empty() || matches!(&v.shape, VariantShape::Fields(fs) if fs.iter().any(|f| !f.attrs.is_empty()))
            }),
            _ => false,
        };
        if part_attrs {
            options.push(with(&|c| match &mut c.shape {
                Shape::Fields(fs) | Shape::Union(fs) => fs.iter_mut().for_each(|f| f.attrs.clear()),
                Shape::Enum(vs) => {
                    for v in vs {
                        v.attrs.clear();
                        if let VariantShape::Fields(fs) = &mut v.shape {
                            fs.iter_mut().for_each(|f| f.attrs.clear());
                        }
                    }
                }
                _ => {}
            }));
        }
        match &t.shape {
            Shape::Fields(fs) => {
                for fs in Self::smaller(fs, 1) {
                    options.push(with(&|c| c.shape = Shape::Fields(fs.clone())));
                }
            }
            Shape::Union(fs) => {
                for fs in Self::smaller(fs, 1) {
                    options.push(with(&|c| c.shape = Shape::Union(fs.clone())));
                }
            }
            Shape::Tuple(fs) => {
                for fs in Self::smaller(fs, 1) {
                    options.push(with(&|c| c.shape = Shape::Tuple(fs.clone())));
                }
            }
            Shape::Enum(vs) => {
                for vs in Self::smaller(vs, 1) {
                    options.push(with(&|c| c.shape = Shape::Enum(vs.clone())));
                }
                for (i, v) in vs.iter().enumerate() {
                    if !matches!(v.shape, VariantShape::Unit) || v.value.is_some() {
                        let mut vs = vs.clone();
                        vs[i] = Variant { attrs: v.attrs.clone(), name: v.name.clone(), shape: VariantShape::Unit, value: None };
                        options.push(with(&|c| c.shape = Shape::Enum(vs.clone())));
                    }
                }
            }
            Shape::Unit | Shape::Braces => {}
        }
        if let Some(c) = self.pick(options) {
            *t = c;
            return;
        }
        match &mut t.shape {
            Shape::Fields(fs) | Shape::Union(fs) => fs.iter_mut().for_each(|f| self.ty(&mut f.ty)),
            Shape::Tuple(fs) => fs.iter_mut().for_each(|(_, ty)| self.ty(ty)),
            Shape::Enum(vs) => {
                for v in vs {
                    match &mut v.shape {
                        VariantShape::Unit => {}
                        VariantShape::Tuple(ts) => ts.iter_mut().for_each(|ty| self.ty(ty)),
                        VariantShape::Fields(fs) => fs.iter_mut().for_each(|f| self.ty(&mut f.ty)),
                    }
                }
            }
            Shape::Unit | Shape::Braces => {}
        }
        self.params(&mut t.generics, &mut t.preds);
        for m in &mut t.members {
            self.member(m);
        }
        for i in &mut t.impls {
            let mut options = Vec::new();
            for ms in Self::smaller(&i.members, 0) {
                options.push(NestedImpl { members: ms, ..i.clone() });
            }
            if !i.generics.is_empty() || !i.preds.is_empty() || i.doc.is_some() {
                options.push(NestedImpl { generics: Vec::new(), preds: Vec::new(), doc: None, ..i.clone() });
            }
            if let Some(c) = self.pick(options) {
                *i = c;
                return;
            }
            self.trait_ref(&mut i.trait_ref);
            self.params(&mut i.generics, &mut i.preds);
            for m in &mut i.members {
                self.member(m);
            }
        }
    }

    fn trait_def(&mut self, t: &mut TraitDef) {
        let mut options = Vec::new();
        for ms in Self::smaller(&t.members, 0) {
            options.push(TraitDef { members: ms, ..t.clone() });
        }
        for bs in Self::smaller(&t.supers, 0) {
            options.push(TraitDef { supers: bs, ..t.clone() });
        }
        for gs in Self::smaller(&t.generics, 0) {
            options.push(TraitDef { generics: gs, ..t.clone() });
        }
        for ps in Self::smaller(&t.preds, 0) {
            options.push(TraitDef { preds: ps, ..t.clone() });
        }
        if t.public.is_some() || t.is_unsafe {
            options.push(TraitDef { public: None, is_unsafe: false, ..t.clone() });
        }
        if t.for_ty.is_some() {
            options.push(TraitDef { for_ty: None, ..t.clone() });
        }
        if let Some(c) = self.pick(options) {
            *t = c;
            return;
        }
        self.params(&mut t.generics, &mut t.preds);
        if let Some(ty) = &mut t.for_ty {
            self.ty(ty);
        }
        for m in &mut t.members {
            self.member(m);
        }
    }

    fn impl_def(&mut self, i: &mut ImplDef) {
        let mut options = Vec::new();
        for ms in Self::smaller(&i.members, 0) {
            options.push(ImplDef { members: ms, ..i.clone() });
        }
        for gs in Self::smaller(&i.generics, 0) {
            options.push(ImplDef { generics: gs, ..i.clone() });
        }
        for ps in Self::smaller(&i.preds, 0) {
            options.push(ImplDef { preds: ps, ..i.clone() });
        }
        if i.trait_ref.is_some() {
            options.push(ImplDef { trait_ref: None, is_unsafe: false, ..i.clone() });
        }
        if let Some(c) = self.pick(options) {
            *i = c;
            return;
        }
        self.ty(&mut i.self_ty);
        if let Some(tr) = &mut i.trait_ref {
            self.trait_ref(tr);
        }
        self.params(&mut i.generics, &mut i.preds);
        for m in &mut i.members {
            self.member(m);
        }
    }

    fn member(&mut self, m: &mut Member) {
        match m {
            Member::Fn(f) => self.func(f),
            Member::Op(f) => self.func_in(f, true),
            Member::Raw(_) => {}
            Member::Macro(_, args) => self.macro_args(args),
            Member::Const { ty, value, .. } => {
                self.ty(ty);
                if let Some(e) = value {
                    self.expr(e);
                }
            }
            Member::Type { bounds, value, .. } => {
                self.bounds(bounds, 0);
                if let Some(t) = value {
                    self.ty(t);
                }
            }
        }
    }

    /// Into the bounds and defaults of generic parameters, and the `where`
    /// clause.
    fn params(&mut self, generics: &mut [GenericParam], preds: &mut [Pred]) {
        for g in generics {
            if let GenericParam::Type(_, bounds, default) = g {
                self.bounds(bounds, 0);
                if let Some(t) = default {
                    self.ty(t);
                }
            }
        }
        for p in preds {
            if let Pred::Type(t, bounds) = p {
                self.ty(t);
                self.bounds(bounds, 1);
            }
        }
    }

    fn func(&mut self, f: &mut Func) {
        self.func_in(f, false);
    }

    /// A function; an operator function when `op` says so, whose receiver,
    /// parameters and result the table of spec 6 fixes: changing its
    /// receiver could put `Self` where it would mean a reference.
    fn func_in(&mut self, f: &mut Func, op: bool) {
        let mut options = Vec::new();
        for i in 0..f.generics.len() {
            let mut g = f.clone();
            g.generics.remove(i);
            options.push(g);
        }
        for i in 0..f.preds.len() {
            let mut g = f.clone();
            g.preds.remove(i);
            options.push(g);
        }
        if f.quals != Quals::default() {
            options.push(Func { quals: Quals::default(), ..f.clone() });
        }
        if f.public.is_some() {
            options.push(Func { public: None, ..f.clone() });
        }
        if !f.attrs.is_empty() {
            options.push(Func { attrs: Vec::new(), ..f.clone() });
        }
        if f.params.iter().any(|p| !p.attrs.is_empty()) {
            let mut g = f.clone();
            g.params.iter_mut().for_each(|p| p.attrs.clear());
            options.push(g);
        }
        for i in 0..f.params.len() {
            let mut g = f.clone();
            g.params.remove(i);
            options.push(g);
        }
        if f.ret.is_some() && matches!(f.body, Body::Block(_)) {
            options.push(Func { ret: None, ..f.clone() });
        }
        match &f.receiver {
            Some(Receiver::Ref) => options.push(Func { receiver: None, ..f.clone() }),
            Some(_) => options.push(Func { receiver: Some(Receiver::Ref), ..f.clone() }),
            None => {}
        }
        if op {
            options.retain(|g| g.params.len() == f.params.len() && g.ret.is_some() == f.ret.is_some() && g.receiver.is_some());
            options.retain(|g| std::mem::discriminant(g.receiver.as_ref().unwrap()) == std::mem::discriminant(f.receiver.as_ref().unwrap()));
        }
        if let Some(g) = self.pick(options) {
            *f = g;
            return;
        }
        self.params(&mut f.generics, &mut f.preds);
        if let Some(Receiver::Typed(t)) = &mut f.receiver {
            self.ty(t);
        }
        for p in &mut f.params {
            self.pat(&mut p.pat);
            self.ty(&mut p.ty);
        }
        if let Some(t) = &mut f.ret {
            self.ty(t);
        }
        match &mut f.body {
            Body::Block(b) => self.block(b),
            Body::Expr(e) => self.expr(e),
            Body::Decl => {}
        }
    }

    fn block(&mut self, b: &mut Block) {
        let mut options = Vec::new();
        if b.stmts.len() > 1 {
            for i in 0..b.stmts.len() {
                let mut c = b.clone();
                c.stmts.remove(i);
                options.push(c);
            }
        }
        if let Some(c) = self.pick(options) {
            *b = c;
            return;
        }
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        let mut options = Vec::new();
        match &*s {
            Stmt::Let { attrs, pat, ty, init, els } => {
                let attrs = attrs.clone();
                if !attrs.is_empty() {
                    let (pat, ty, init, els) = (pat.clone(), ty.clone(), init.clone(), els.clone());
                    options.push(Stmt::Let { attrs: Vec::new(), pat, ty, init, els });
                }
                if ty.is_some() {
                    let (pat, init, els) = (pat.clone(), init.clone(), els.clone());
                    options.push(Stmt::Let { attrs: attrs.clone(), pat, ty: None, init, els });
                }
                if els.is_some() {
                    options.push(Stmt::Let { attrs, pat: pat.clone(), ty: ty.clone(), init: init.clone(), els: None });
                }
                if let Some(e) = init {
                    options.push(Stmt::Expr(e.clone()));
                }
            }
            Stmt::Discard(e) => options.push(Stmt::Expr(e.clone())),
            Stmt::Expr(_) | Stmt::Unit | Stmt::Item(_) | Stmt::Raw(_) => {}
        }
        if let Some(t) = self.pick(options) {
            *s = t;
            return;
        }
        match s {
            Stmt::Let { pat, ty, init, els, .. } => {
                self.pat(pat);
                if let Some(t) = ty {
                    self.ty(t);
                }
                if let Some(e) = init {
                    self.expr(e);
                }
                if let Some(b) = els {
                    self.block(b);
                }
            }
            Stmt::Expr(e) | Stmt::Discard(e) => self.expr(e),
            Stmt::Item(item) => {
                if let Item::Fn(f) = &mut **item {
                    self.func(f);
                }
            }
            Stmt::Unit | Stmt::Raw(_) => {}
        }
    }

    /// The arguments of a macro: fewer of them, or each smaller.
    fn macro_args(&mut self, args: &mut MacroArgs) {
        match args {
            MacroArgs::List { args, comma, .. } => {
                if let Some(fewer) = self.pick(Self::smaller(args, 0)) {
                    *comma &= !fewer.is_empty();
                    *args = fewer;
                    return;
                }
                args.iter_mut().for_each(|a| self.expr(a));
            }
            MacroArgs::Repeat(x, n) => {
                self.expr(x);
                self.expr(n);
            }
            MacroArgs::Braces(_) | MacroArgs::Block(_) => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        if self.made {
            return;
        }
        if let Some(x) = self.pick(replacements(e)) {
            *e = x;
            return;
        }
        match e {
            Expr::Lit(_) | Expr::Local(_) | Expr::Continue(_) | Expr::It => {}
            Expr::Path(segs) => {
                for s in segs {
                    for t in &mut s.args {
                        self.ty(t);
                    }
                }
            }
            Expr::Paren(x)
            | Expr::Unary(_, x)
            | Expr::Ref { expr: x, .. }
            | Expr::Try(x)
            | Expr::Field(x, _)
            | Expr::TupleField(x, _)
            | Expr::Shorthand(x)
            | Expr::Trailing { call: x, .. } => self.expr(x),
            Expr::Macro(_, args) => self.macro_args(args),
            Expr::Cast(x, t) => {
                self.expr(x);
                self.ty(t);
            }
            Expr::Binary(_, a, b)
            | Expr::Assign(a, b)
            | Expr::Compound(_, a, b)
            | Expr::Index(a, b)
            | Expr::Repeat(a, b)
            | Expr::AssertEq(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            Expr::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.expr(x);
                }
            }
            Expr::Call(f, args) => {
                self.expr(f);
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Builtin(_, args) => {
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Method { recv, args_ty, args, .. } => {
                self.expr(recv);
                for t in args_ty {
                    self.ty(t);
                }
                for a in args {
                    self.expr(a);
                }
            }
            Expr::Pipe(value, target) => {
                self.expr(value);
                match &mut target.func {
                    PipeFn::Path(segs) => {
                        for t in segs.iter_mut().flat_map(|s| &mut s.args) {
                            self.ty(t);
                        }
                    }
                    PipeFn::Method { args_ty, .. } => {
                        for t in args_ty {
                            self.ty(t);
                        }
                    }
                    PipeFn::Local(_) | PipeFn::Dbg => {}
                }
                for a in target.args.iter_mut().flatten() {
                    self.expr(a);
                }
                if let Some(c) = &mut target.closure {
                    self.expr(c);
                }
            }
            Expr::Closure { params, ret, body, .. } => {
                self.closure_params(params);
                if let Some(t) = ret {
                    self.ty(t);
                }
                self.expr(body);
            }
            Expr::ClosureBlock { params, ret, body, .. } => {
                self.closure_params(params);
                if let Some(t) = ret {
                    self.ty(t);
                }
                self.block(body);
            }
            Expr::IfThen(c, a, b) => {
                self.cond(c);
                self.expr(a);
                self.expr(b);
            }
            Expr::Comprehension { element, clauses, .. } => {
                for clause in clauses.iter_mut() {
                    match clause {
                        Clause::For(p, iter) => {
                            self.expr(iter);
                            self.pat(p);
                        }
                        Clause::If(c) => self.cond(c),
                    }
                }
                self.expr(element);
            }
            Expr::If(c, then, els) => {
                self.cond(c);
                self.block(then);
                if let Some(x) = els {
                    self.els(x);
                }
            }
            Expr::Match(x, arms) => {
                if arms.iter().any(|a| !a.attrs.is_empty())
                    && self.pick(vec![()]).is_some()
                {
                    arms.iter_mut().for_each(|a| a.attrs.clear());
                    return;
                }
                self.expr(x);
                for arm in arms {
                    self.pat(&mut arm.pat);
                    if let Some(g) = &mut arm.guard {
                        self.expr(g);
                    }
                    match &mut arm.body {
                        ArmBody::Expr(e) => self.expr(e),
                        ArmBody::Block(b) => self.block(b),
                    }
                }
            }
            Expr::While { cond, body, .. } => {
                self.cond(cond);
                self.block(body);
            }
            Expr::For { pat, iter, body, .. } => {
                self.pat(pat);
                self.expr(iter);
                self.block(body);
            }
            Expr::Loop { body, .. }
            | Expr::Do { body, .. }
            | Expr::Unsafe(body)
            | Expr::Async { body, .. }
            | Expr::ConstBlock(body) => self.block(body),
            Expr::Await(x) | Expr::ConstLine(x) | Expr::MatchNone(x) => self.expr(x),
            Expr::Break { value, .. } | Expr::Return(value) => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Expr::Struct { fields, base, .. } => {
                if fields.iter().any(|f| f.attr.is_some()) && self.pick(vec![()]).is_some() {
                    fields.iter_mut().for_each(|f| f.attr = None);
                    return;
                }
                for f in fields {
                    if let Some(v) = &mut f.value {
                        self.expr(v);
                    }
                }
                if let Some(b) = base {
                    self.expr(b);
                }
            }
            Expr::Tuple(xs) | Expr::Array(xs) | Expr::Vec(xs) => {
                for x in xs {
                    self.expr(x);
                }
            }
            Expr::Attributed(_, x) => self.expr(x),
            Expr::FString(f) | Expr::FormatCall(_, f) => {
                for a in &mut f.args {
                    self.expr(a);
                }
                for (_, a) in &mut f.named {
                    self.expr(a);
                }
                for p in &mut f.pieces {
                    if let Piece::Code(x, _) = p {
                        self.expr(x);
                    }
                }
            }
            Expr::Matches(x, p, g) => {
                self.expr(x);
                self.pat(p);
                if let Some(g) = g {
                    self.expr(g);
                }
            }
        }
    }

    fn closure_params(&mut self, params: &mut [(Pat, Option<Type>)]) {
        for (p, t) in params {
            self.pat(p);
            if let Some(t) = t {
                self.ty(t);
            }
        }
    }

    fn cond(&mut self, c: &mut Cond) {
        match c {
            Cond::Expr(e) => self.expr(e),
            Cond::Let(parts) => {
                for part in parts {
                    match part {
                        CondPart::Expr(e) => self.expr(e),
                        CondPart::Let(p, e) => {
                            self.pat(p);
                            self.expr(e);
                        }
                    }
                }
            }
        }
    }

    fn els(&mut self, e: &mut Else) {
        match e {
            Else::Block(b) => self.block(b),
            Else::If(c, b, more) => {
                self.cond(c);
                self.block(b);
                if let Some(m) = more {
                    self.els(m);
                }
            }
        }
    }

    fn pat(&mut self, p: &mut Pat) {
        if self.made {
            return;
        }
        if let Some(q) = self.pick(pat_replacements(p)) {
            *p = q;
            return;
        }
        match p {
            Pat::Bind { sub: Some(s), .. } => self.pat(s),
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Slice(ps) | Pat::Or(ps) => {
                for q in ps {
                    self.pat(q);
                }
            }
            Pat::Struct(_, fields, _) => {
                for q in fields.iter_mut().filter_map(|f| f.pat.as_mut()) {
                    self.pat(q);
                }
            }
            Pat::Ref { pat, .. } => self.pat(pat),
            _ => {}
        }
    }

    fn ty(&mut self, t: &mut Type) {
        if self.made {
            return;
        }
        if let Some(u) = self.pick(ty_replacements(t)) {
            *t = u;
            return;
        }
        match t {
            Type::Generic(_, args) => self.generic_args(args),
            Type::Tuple(ts) => {
                for u in ts {
                    self.ty(u);
                }
            }
            Type::Option(u) | Type::Slice(u) | Type::Array(u, _) | Type::Paren(u) => self.ty(u),
            Type::Ref { inner, .. } | Type::Ptr { inner, .. } | Type::ForAll(_, inner) => self.ty(inner),
            Type::Result(a, b) => {
                self.ty(a);
                self.ty(b);
            }
            Type::FnPtr(f) => {
                for (_, u) in &mut f.params {
                    self.ty(u);
                }
                if let Some(r) = &mut f.ret {
                    self.ty(r);
                }
            }
            Type::Dyn(bounds) | Type::Impl(bounds) => self.bounds(bounds, 1),
            Type::Qualified(of, tr, _) => {
                self.ty(of);
                self.trait_ref(tr);
            }
            Type::Name(_) | Type::Path(_) | Type::Never | Type::Infer => {}
        }
    }

    /// Drops a bound, keeping `min`, or makes one simpler.
    fn bounds(&mut self, bounds: &mut Vec<Bound>, min: usize) {
        if self.made {
            return;
        }
        let options: Vec<Vec<Bound>> =
            if bounds.len() > min { (0..bounds.len()).map(|i| without(bounds, i)).collect() } else { Vec::new() };
        if let Some(fewer) = self.pick(options) {
            *bounds = fewer;
            return;
        }
        for b in bounds {
            match b {
                Bound::Trait(tr) | Bound::ForAll(_, tr) => self.trait_ref(tr),
                Bound::Use(args) => self.generic_args(args),
                Bound::Maybe(_) | Bound::Lifetime(_) => {}
            }
        }
    }

    fn trait_ref(&mut self, tr: &mut TraitRef) {
        if self.made {
            return;
        }
        match tr {
            TraitRef::Path(_, args) => self.generic_args(args),
            TraitRef::Fn(name, args, ret) => {
                let mut options: Vec<TraitRef> =
                    (0..args.len()).map(|i| TraitRef::Fn(name.clone(), without(args, i), ret.clone())).collect();
                if ret.is_some() {
                    options.push(TraitRef::Fn(name.clone(), args.clone(), None));
                }
                if let Some(simpler) = self.pick(options) {
                    *tr = simpler;
                    return;
                }
                for u in args {
                    self.ty(u);
                }
                if let Some(r) = ret {
                    self.ty(r);
                }
            }
        }
    }

    fn generic_args(&mut self, args: &mut Vec<GenericArg>) {
        if self.made {
            return;
        }
        let options: Vec<Vec<GenericArg>> =
            if args.len() > 1 { (0..args.len()).map(|i| without(args, i)).collect() } else { Vec::new() };
        if let Some(fewer) = self.pick(options) {
            *args = fewer;
            return;
        }
        for a in args {
            match a {
                GenericArg::Type(t) | GenericArg::Binding(_, t) => self.ty(t),
                GenericArg::Constraint(_, bounds) => self.bounds(bounds, 1),
                GenericArg::Lifetime(_) | GenericArg::Const(_) => {}
            }
        }
    }
}

/// The last line of a block, when it is an expression.
fn last(b: &Block) -> Option<Expr> {
    match b.stmts.last() {
        Some(Stmt::Expr(x)) => Some(x.clone()),
        _ => None,
    }
}

fn without<T: Clone>(items: &[T], i: usize) -> Vec<T> {
    let mut v = items.to_vec();
    v.remove(i);
    v
}

/// What an expression can be replaced with: a literal, a part of it, or
/// itself with a part left out.
fn replacements(e: &Expr) -> Vec<Expr> {
    let mut out = Vec::new();
    if !matches!(e, Expr::Lit(Lit::Text(t)) if t == "1") {
        out.push(Expr::Lit(Lit::Text("1".into())));
    }
    match e {
        // A shorthand's body without it would have no parameter.
        Expr::Lit(_) | Expr::Local(_) | Expr::Path(_) | Expr::Continue(None) | Expr::It | Expr::Shorthand(_) => {}
        Expr::Paren(x)
        | Expr::Unary(_, x)
        | Expr::Ref { expr: x, .. }
        | Expr::Cast(x, _)
        | Expr::Try(x)
        | Expr::Await(x)
        | Expr::ConstLine(x)
        | Expr::MatchNone(x)
        | Expr::Field(x, _)
        | Expr::TupleField(x, _) => out.push((**x).clone()),
        Expr::Binary(_, a, b)
        | Expr::Assign(a, b)
        | Expr::Compound(_, a, b)
        | Expr::Index(a, b)
        | Expr::Repeat(a, b)
        | Expr::AssertEq(a, b) => {
            out.push((**a).clone());
            out.push((**b).clone());
        }
        Expr::Range { start, end, inclusive } => {
            for x in [start, end].into_iter().flatten() {
                out.push((**x).clone());
            }
            if start.is_some() {
                out.push(Expr::Range { start: None, end: end.clone(), inclusive: *inclusive });
            }
            if end.is_some() {
                out.push(Expr::Range { start: start.clone(), end: None, inclusive: false });
            }
        }
        Expr::Call(f, args) => {
            out.push((**f).clone());
            out.extend(args.iter().cloned());
            for i in 0..args.len() {
                out.push(Expr::Call(f.clone(), without(args, i)));
            }
        }
        Expr::Builtin(name, args) => {
            out.extend(args.iter().cloned());
            let min = if matches!(*name, "assert" | "debug_assert") { 1 } else { 0 };
            if args.len() > min {
                out.extend((0..args.len()).map(|i| Expr::Builtin(name, without(args, i))));
            }
        }
        Expr::Pipe(value, t) => {
            out.push((**value).clone());
            out.extend(t.args.iter().flatten().cloned());
            out.push(pipe_call(value, t));
            let with = |t2: PipeTarget| Expr::Pipe(value.clone(), Box::new(t2));
            if let Some(args) = &t.args {
                for i in 0..args.len() {
                    out.push(with(PipeTarget { args: Some(without(args, i)), ..(**t).clone() }));
                }
                if args.is_empty() {
                    out.push(with(PipeTarget { args: None, ..(**t).clone() }));
                }
            }
            if t.tries > 0 {
                out.push(with(PipeTarget { tries: t.tries - 1, ..(**t).clone() }));
            }
            if t.closure.is_some() {
                out.push(with(PipeTarget { closure: None, ..(**t).clone() }));
            }
        }
        Expr::Method { recv, name, args_ty, args } => {
            out.push((**recv).clone());
            out.extend(args.iter().cloned());
            for i in 0..args.len() {
                out.push(Expr::Method { recv: recv.clone(), name: name.clone(), args_ty: args_ty.clone(), args: without(args, i) });
            }
            if !args_ty.is_empty() {
                out.push(Expr::Method { recv: recv.clone(), name: name.clone(), args_ty: Vec::new(), args: args.clone() });
            }
        }
        Expr::Macro(_, MacroArgs::List { args, .. }) => out.extend(args.iter().cloned()),
        Expr::Macro(_, MacroArgs::Repeat(x, n)) => {
            out.push((**x).clone());
            out.push((**n).clone());
        }
        Expr::Macro(..) => {}
        Expr::Trailing { call, bare } => {
            out.push((**call).clone());
            if *bare {
                out.push(Expr::Trailing { call: call.clone(), bare: false });
            }
        }
        Expr::Closure { moves, params, ret, body } => {
            out.push((**body).clone());
            for (moves, params, ret) in closure_variants(*moves, params, ret) {
                out.push(Expr::Closure { moves, params, ret, body: body.clone() });
            }
        }
        Expr::ClosureBlock { moves, params, ret, body } => {
            if let Some(x) = last(body) {
                out.push(x.clone());
                if body.stmts.len() == 1 {
                    out.push(Expr::Closure { moves: *moves, params: params.clone(), ret: ret.clone(), body: Box::new(x) });
                }
            }
            for (moves, params, ret) in closure_variants(*moves, params, ret) {
                out.push(Expr::ClosureBlock { moves, params, ret, body: body.clone() });
            }
        }
        Expr::IfThen(c, a, b) => {
            if let Cond::Expr(x) = &**c {
                out.push(x.clone());
            }
            out.push((**a).clone());
            out.push((**b).clone());
        }
        Expr::Comprehension { eager, moves, bare, element, clauses } => {
            out.push((**element).clone());
            for clause in clauses {
                if let Clause::For(_, iter) = clause {
                    out.push(iter.clone());
                }
            }
            let same = |eager: bool, moves: bool, bare: bool, clauses: Vec<Clause>| Expr::Comprehension {
                eager,
                moves,
                bare,
                element: element.clone(),
                clauses,
            };
            for i in 1..clauses.len() {
                out.push(same(*eager, *moves, *bare, without(clauses, i)));
            }
            if *moves {
                out.push(same(*eager, false, *bare, clauses.clone()));
            }
            if *bare {
                out.push(same(*eager, *moves, false, clauses.clone()));
            }
            let fors = clauses.iter().filter(|c| matches!(c, Clause::For(..))).count();
            if *eager && fors == 1 {
                out.push(same(false, *moves, false, clauses.clone()));
            }
        }
        Expr::If(c, then, els) => {
            if let Cond::Expr(x) = &**c {
                out.push(x.clone());
            }
            out.extend(last(then));
            if let Some(Else::Block(b)) = els {
                out.extend(last(b));
            }
            out.push(Expr::Do { label: None, body: then.clone() });
            if els.is_some() {
                out.push(Expr::If(c.clone(), then.clone(), None));
            }
            if let Some(Else::If(_, b, _)) = els {
                out.push(Expr::If(c.clone(), then.clone(), Some(Else::Block(b.clone()))));
            }
        }
        Expr::Match(x, arms) => {
            out.push((**x).clone());
            for arm in arms {
                match &arm.body {
                    ArmBody::Expr(b) => out.push(b.clone()),
                    ArmBody::Block(b) => out.extend(last(b)),
                }
            }
            if arms.len() > 1 {
                for i in 0..arms.len() {
                    out.push(Expr::Match(x.clone(), without(arms, i)));
                }
            }
            for (i, arm) in arms.iter().enumerate() {
                let mut simpler = arms.clone();
                if arm.guard.is_some() {
                    simpler[i].guard = None;
                    out.push(Expr::Match(x.clone(), simpler.clone()));
                }
                if let ArmBody::Block(b) = &arm.body
                    && b.stmts.len() == 1
                    && let Some(e) = last(b)
                {
                    simpler[i].body = ArmBody::Expr(e);
                    out.push(Expr::Match(x.clone(), simpler));
                }
            }
        }
        Expr::While { label, cond, body } => {
            if let Cond::Expr(x) = &**cond {
                out.push(x.clone());
            }
            out.extend(last(body));
            out.push(Expr::Do { label: None, body: body.clone() });
            if label.is_some() {
                out.push(Expr::While { label: None, cond: cond.clone(), body: body.clone() });
            }
        }
        Expr::For { label, pat, iter, body } => {
            out.push((**iter).clone());
            out.extend(last(body));
            out.push(Expr::Do { label: None, body: body.clone() });
            if label.is_some() {
                out.push(Expr::For { label: None, pat: pat.clone(), iter: iter.clone(), body: body.clone() });
            }
        }
        Expr::Loop { label, body } => {
            out.extend(last(body));
            out.push(Expr::Do { label: None, body: body.clone() });
            if label.is_some() {
                out.push(Expr::Loop { label: None, body: body.clone() });
            }
        }
        Expr::Do { label, body } => {
            out.extend(last(body));
            if label.is_some() {
                out.push(Expr::Do { label: None, body: body.clone() });
            }
        }
        Expr::Unsafe(body) | Expr::ConstBlock(body) => {
            out.extend(last(body));
            out.push(Expr::Do { label: None, body: body.clone() });
        }
        Expr::Async { moves, body } => {
            out.extend(last(body));
            if *moves {
                out.push(Expr::Async { moves: false, body: body.clone() });
            }
        }
        Expr::Break { label, value } => {
            if let Some(v) = value {
                out.push((**v).clone());
                out.push(Expr::Break { label: label.clone(), value: None });
            }
            if label.is_some() {
                out.push(Expr::Break { label: None, value: value.clone() });
            }
        }
        Expr::Continue(Some(_)) => out.push(Expr::Continue(None)),
        Expr::Return(v) => {
            if let Some(v) = v {
                out.push((**v).clone());
                out.push(Expr::Return(None));
            }
        }
        Expr::Attributed(_, x) => out.push((**x).clone()),
        Expr::Struct { path, fields, base } => {
            out.extend(fields.iter().filter_map(|f| f.value.clone()));
            if let Some(b) = base {
                out.push((**b).clone());
                out.push(Expr::Struct { path: path.clone(), fields: fields.clone(), base: None });
            }
            for i in 0..fields.len() {
                out.push(Expr::Struct { path: path.clone(), fields: without(fields, i), base: base.clone() });
            }
        }
        Expr::Tuple(xs) => {
            out.extend(xs.iter().cloned());
            out.extend((0..xs.len()).map(|i| Expr::Tuple(without(xs, i))));
        }
        Expr::Array(xs) => {
            out.extend(xs.iter().cloned());
            out.extend((0..xs.len()).map(|i| Expr::Array(without(xs, i))));
        }
        Expr::Vec(xs) => {
            out.extend(xs.iter().cloned());
            out.extend((0..xs.len()).map(|i| Expr::Vec(without(xs, i))));
        }
        Expr::FString(f) => {
            out.extend(format_parts(f));
            out.extend(format_variants(f).into_iter().map(Expr::FString));
        }
        Expr::FormatCall(m, f) => {
            out.extend(format_parts(f));
            out.extend(format_variants(f).into_iter().map(|g| Expr::FormatCall(*m, g)));
        }
        Expr::Matches(x, p, g) => {
            out.push((**x).clone());
            if let Some(g) = g {
                out.push((**g).clone());
                out.push(Expr::Matches(x.clone(), p.clone(), None));
            }
            if !matches!(p, Pat::Wild) {
                out.push(Expr::Matches(x.clone(), Pat::Wild, g.clone()));
            }
        }
    }
    out
}

type ClosureHead = (bool, Vec<(Pat, Option<Type>)>, Option<Type>);

fn closure_variants(moves: bool, params: &[(Pat, Option<Type>)], ret: &Option<Type>) -> Vec<ClosureHead> {
    let mut out = Vec::new();
    if moves {
        out.push((false, params.to_vec(), ret.clone()));
    }
    if ret.is_some() {
        out.push((moves, params.to_vec(), None));
    }
    for i in 0..params.len() {
        out.push((moves, without(params, i), ret.clone()));
        if params[i].1.is_some() {
            let mut untyped = params.to_vec();
            untyped[i].1 = None;
            out.push((moves, untyped, ret.clone()));
        }
    }
    out
}

/// The expressions of a format string.
fn format_parts(f: &Format) -> Vec<Expr> {
    let mut out: Vec<Expr> = f.args.clone();
    out.extend(f.named.iter().map(|(_, e)| e.clone()));
    out.extend(f.pieces.iter().filter_map(|p| match p {
        Piece::Code(e, _) => Some(e.clone()),
        _ => None,
    }));
    out
}

/// A format string with a piece, an argument or a spec left out.
fn format_variants(f: &Format) -> Vec<Format> {
    let mut out = Vec::new();
    if f.pieces.len() > 1 {
        for i in 0..f.pieces.len() {
            out.push(Format { pieces: without(&f.pieces, i), ..f.clone() });
        }
    }
    for (i, p) in f.pieces.iter().enumerate() {
        let mut g = f.clone();
        match p {
            Piece::Code(..) => g.pieces[i] = Piece::Text("c".into()),
            Piece::Next(s) | Piece::Index(_, s) | Piece::Name(_, s) if !s.is_empty() => match &mut g.pieces[i] {
                Piece::Next(s) | Piece::Index(_, s) | Piece::Name(_, s) => s.clear(),
                _ => unreachable!(),
            },
            _ => continue,
        }
        out.push(g);
    }
    if !f.named.is_empty() {
        let mut g = f.clone();
        g.named.clear();
        g.pieces.retain(|p| !matches!(p, Piece::Name(n, _) if f.named.iter().any(|(m, _)| m == n)));
        out.push(g);
    }
    // The last explicit argument, when nothing refers to it.
    if let Some(last) = f.args.len().checked_sub(1) {
        let next = f.pieces.iter().filter(|p| matches!(p, Piece::Next(_))).count();
        let indexed = f.pieces.iter().any(|p| matches!(p, Piece::Index(i, _) if *i == last));
        if next <= last && !indexed {
            let mut g = f.clone();
            g.args.pop();
            out.push(g);
        }
    }
    out
}

fn pat_replacements(p: &Pat) -> Vec<Pat> {
    let mut out = Vec::new();
    if !matches!(p, Pat::Wild | Pat::Rest) {
        out.push(Pat::Wild);
    }
    let part = |q: &Pat| (!matches!(q, Pat::Rest)).then(|| q.clone());
    match p {
        Pat::Bind { name, by_ref, mutable, sub } => {
            if let Some(s) = sub {
                out.extend(part(s));
                out.push(Pat::Bind { name: name.clone(), by_ref: *by_ref, mutable: *mutable, sub: None });
            }
            if *by_ref || *mutable {
                out.push(Pat::Bind { name: name.clone(), by_ref: false, mutable: false, sub: sub.clone() });
            }
        }
        Pat::Tuple(ps) => {
            out.extend(ps.iter().filter_map(part));
            out.extend((0..ps.len()).map(|i| Pat::Tuple(without(ps, i))));
        }
        Pat::Slice(ps) => {
            out.extend(ps.iter().filter_map(part));
            out.extend((0..ps.len()).map(|i| Pat::Slice(without(ps, i))));
        }
        Pat::TupleStruct(path, ps) => {
            out.extend(ps.iter().filter_map(part));
            out.extend((0..ps.len()).map(|i| Pat::TupleStruct(path.clone(), without(ps, i))));
        }
        Pat::Or(ps) => {
            out.extend(ps.iter().filter_map(part));
            if ps.len() > 2 {
                out.extend((0..ps.len()).map(|i| Pat::Or(without(ps, i))));
            }
        }
        Pat::Struct(path, fields, rest) => {
            out.extend(fields.iter().filter_map(|f| f.pat.as_ref().and_then(part)));
            out.extend((0..fields.len()).map(|i| Pat::Struct(path.clone(), without(fields, i), *rest)));
            // The same fields with no attribute, `ref` or `mut`.
            if !fields.iter().all(|f| f.attrs.is_empty() && !f.by_ref && !f.mutable) {
                let fields = fields.iter().map(|f| FieldPat::new(&f.name, f.pat.clone())).collect();
                out.push(Pat::Struct(path.clone(), fields, *rest));
            }
        }
        Pat::Ref { pat, .. } => out.extend(part(pat)),
        _ => {}
    }
    out
}

fn ty_replacements(t: &Type) -> Vec<Type> {
    let mut out = Vec::new();
    if !matches!(t, Type::Name(n) if n == "i32") {
        out.push(Type::Name("i32".into()));
    }
    match t {
        Type::Generic(segs, args) => {
            out.extend(args.iter().filter_map(|a| match a {
                GenericArg::Type(u) => Some(u.clone()),
                _ => None,
            }));
            out.push(if segs.len() == 1 { Type::Name(segs[0].clone()) } else { Type::Path(segs.clone()) });
        }
        Type::Tuple(ts) => out.extend(ts.iter().cloned()),
        Type::Option(u) | Type::Slice(u) | Type::Array(u, _) | Type::Paren(u) | Type::Ptr { inner: u, .. } => {
            out.push((**u).clone())
        }
        Type::Ref { lifetime, mutable, inner } => {
            out.push((**inner).clone());
            if lifetime.is_some() {
                out.push(Type::Ref { lifetime: None, mutable: *mutable, inner: inner.clone() });
            }
            if *mutable {
                out.push(Type::Ref { lifetime: lifetime.clone(), mutable: false, inner: inner.clone() });
            }
        }
        Type::Result(a, b) => {
            out.push((**a).clone());
            out.push((**b).clone());
        }
        Type::FnPtr(f) => {
            out.extend(f.params.iter().map(|(_, u)| u.clone()));
            if let Some(r) = &f.ret {
                out.push(r.clone());
            }
            let simpler = |g: FnPtr| Type::FnPtr(Box::new(g));
            for i in 0..f.params.len() {
                out.push(simpler(FnPtr { params: without(&f.params, i), ..(**f).clone() }));
            }
            if f.ret.is_some() {
                out.push(simpler(FnPtr { ret: None, ..(**f).clone() }));
            }
            if f.is_unsafe || f.abi.is_some() || f.variadic {
                out.push(simpler(FnPtr { is_unsafe: false, abi: None, variadic: false, ..(**f).clone() }));
            }
            if f.params.iter().any(|(name, _)| name.is_some()) {
                let params = f.params.iter().map(|(_, u)| (None, u.clone())).collect();
                out.push(simpler(FnPtr { params, ..(**f).clone() }));
            }
        }
        Type::ForAll(_, inner) | Type::Qualified(inner, ..) => out.push((**inner).clone()),
        Type::Dyn(_) | Type::Impl(_) | Type::Name(_) | Type::Path(_) | Type::Never | Type::Infer => {}
    }
    out
}

/// The name an item of the prelude declares.
pub(super) fn declared_name(rim: &str) -> Option<&str> {
    for line in rim.lines() {
        let words: Vec<&str> = line.split(|c: char| !is_word(c)).filter(|w| !w.is_empty()).collect();
        for pair in words.windows(2) {
            if matches!(pair[0], "mod" | "struct" | "enum" | "const" | "static" | "fn" | "trait" | "type") {
                return Some(pair[1]);
            }
        }
    }
    None
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `word` is in `text` as a whole word.
fn mentions(text: &str, word: &str) -> bool {
    text.match_indices(word).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + word.len()..].chars().next();
        !before.is_some_and(is_word) && !after.is_some_and(is_word)
    })
}

/// The item without its attributes and doc comments, if it has any.
fn without_attrs(item: &Item) -> Option<Item> {
    let mut bare = item.clone();
    if let Item::Extern(b) = &mut bare {
        let had = !b.attrs.is_empty() || b.items.iter().any(|d| !d.attrs.is_empty());
        b.attrs.clear();
        b.items.iter_mut().for_each(|d| d.attrs.clear());
        return had.then_some(bare);
    }
    let attrs = match &mut bare {
        Item::Fn(f) => &mut f.attrs,
        Item::Value(v) => &mut v.attrs,
        Item::Alias(a) => &mut a.attrs,
        Item::Mod(m) => &mut m.attrs,
        Item::Use(u) => &mut u.attrs,
        Item::Trait(t) => &mut t.attrs,
        Item::Impl(i) => &mut i.attrs,
        Item::Type(t) => &mut t.docs,
        Item::Test(t) => &mut t.attrs,
        Item::Extern(_)
        | Item::ExternCrate { .. }
        | Item::Inner(_)
        | Item::Fixed { .. }
        | Item::Raw(_)
        | Item::MacroRules(..)
        | Item::Macro(..) => return None,
    };
    if attrs.is_empty() {
        return None;
    }
    attrs.clear();
    Some(bare)
}

/// Each way to take one item out of a module, at any depth: the items of
/// the file left, and the item taken.
fn mod_removals(items: &[Item]) -> Vec<(Vec<Item>, Item)> {
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let Item::Mod(m) = item else { continue };
        let mut inner: Vec<(Vec<Item>, Item)> = (0..m.items.len())
            .map(|j| {
                let mut left = m.items.clone();
                let taken = left.remove(j);
                (left, taken)
            })
            .collect();
        inner.extend(mod_removals(&m.items));
        for (left, taken) in inner {
            let mut all = items.to_vec();
            all[i] = Item::Mod(Box::new(ModDef { items: left, ..(**m).clone() }));
            out.push((all, taken));
        }
    }
    out
}

/// Whether a program is one the generator could have made: every name it
/// uses in scope, a path after a local of its first name written with
/// `::`, every `break` and `continue` inside what it leaves, a block only
/// where a line can end, and every lifetime declared around it.
pub fn valid(file: &File) -> bool {
    invalid(file).is_none()
}

/// Why `file` is no program the spec allows, if it is not: the line of
/// this file where the first check that refuses it is.
pub fn invalid(file: &File) -> Option<String> {
    let all = file.all_items();
    let types = all
        .iter()
        .filter_map(|item| match item {
            Item::Type(t) => Some(t.name.clone()),
            Item::Alias(a) => Some(a.name.clone()),
            _ => None,
        })
        .collect();
    let mut imports = Vec::new();
    taken_over(&all, &mut imports);
    let mut v = Validator {
        scopes: Vec::new(),
        breakables: Vec::new(),
        lifetimes: Vec::new(),
        types,
        imports,
        fn_body: false,
        in_lazy: false,
        shorthands: 0,
        why: None,
    };
    v.leading_inner(file.items.iter().map(|i| matches!(i, Item::Inner(_))));
    for item in &all {
        v.lifetimes.clear();
        v.item(item);
    }
    // A single-file program: some statements, and no inner attribute among
    // them; its items are the file's, wherever they stand.
    if let Some(stmts) = &file.script {
        let stmts: Vec<Stmt> = stmts.iter().filter(|s| !matches!(s, Stmt::Item(_))).cloned().collect();
        let inner_among = file.script.iter().flatten().any(|s| matches!(s, Stmt::Item(i) if matches!(**i, Item::Inner(_))));
        // At the top of a program a macro call is a statement, and a `rust`
        // block an item.
        let macro_item = all.iter().any(|i| matches!(i, Item::Macro(..)));
        let raw_stmt = stmts.iter().any(|s| matches!(s, Stmt::Raw(_)));
        if stmts.is_empty() || inner_among || macro_item || raw_stmt {
            v.fail();
        }
        v.lifetimes.clear();
        v.block(&Block { stmts });
    }
    v.why.map(|at| format!("{}:{}", std::path::Path::new(at.file()).file_name().unwrap_or_default().to_string_lossy(), at.line()))
}

/// The builtin macros' names that a function of the file, or one it
/// imports by name, takes over in the whole file (spec 9).
fn taken_over(items: &[Item], out: &mut Vec<String>) {
    for item in items {
        match item {
            Item::Fn(f) if TAKEN_OVER.contains(&f.name.as_str()) => out.push(f.name.clone()),
            Item::Mod(m) => taken_over(&m.items, out),
            Item::Use(u) => imported(&u.tree, out),
            Item::Extern(b) => {
                for d in &b.items {
                    if matches!(d.kind, ForeignKind::Fn { .. }) && TAKEN_OVER.contains(&d.name.as_str()) {
                        out.push(d.name.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

/// The builtin macros' names that a `use` gives a function: by its own
/// name or by `as`. A glob imports none (spec 9).
fn imported(t: &UseTree, out: &mut Vec<String>) {
    match t {
        UseTree::Name(segs, rename) => {
            let name = rename.as_ref().or(segs.last());
            if let Some(n) = name.filter(|n| TAKEN_OVER.contains(&n.as_str())) {
                out.push(n.clone());
            }
        }
        UseTree::Glob(_) => {}
        UseTree::List(_, trees) => trees.iter().for_each(|t| imported(t, out)),
    }
}

impl Validator {
    /// An item of the file, of a module, or of a block.
    fn item(&mut self, item: &Item) {
        let v = self;
        match item {
            Item::Fn(f) => v.func(f),
            Item::Type(t) => v.type_def(t),
            Item::Trait(t) => {
                v.params(&t.generics, &t.preds);
                v.bounds(&t.supers);
                if let Some(ty) = &t.for_ty {
                    v.ty(ty);
                    // Functions with bodies alone (spec 6, RIM0012).
                    if !t.members.iter().all(|m| matches!(m, Member::Fn(f) if !matches!(f.body, Body::Decl))) {
                        v.fail();
                    }
                }
                t.members.iter().for_each(|m| v.member(m));
            }
            Item::Impl(i) => {
                v.params(&i.generics, &i.preds);
                v.ty(&i.self_ty);
                if let Some(tr) = &i.trait_ref {
                    v.trait_ref(tr);
                }
                i.members.iter().for_each(|m| v.member(m));
            }
            Item::Value(d) => {
                v.ty(&d.ty);
                v.scopes.push(Vec::new());
                v.tail(&d.value);
                v.scopes.pop();
            }
            Item::Alias(a) => {
                v.params(&a.generics, &a.preds);
                v.ty(&a.ty);
            }
            Item::Mod(m) => {
                v.leading_inner(m.items.iter().map(|i| matches!(i, Item::Inner(_))));
                for i in &m.items {
                    v.lifetimes.clear();
                    v.item(i);
                }
            }
            Item::Extern(b) => {
                // Something to declare; `safe` and `unsafe` only in an
                // `unsafe extern` block, and `...` only after a parameter
                // of an `extern "C"` function.
                if b.items.is_empty() {
                    v.fail();
                }
                for d in &b.items {
                    if d.safety.is_some() && !b.is_unsafe {
                        v.fail();
                    }
                    match &d.kind {
                        ForeignKind::Fn { params, variadic, ret } => {
                            if *variadic && (params.is_empty() || b.abi != "extern \"C\"") {
                                v.fail();
                            }
                            params.iter().for_each(|(_, t)| v.ty(t));
                            if let Some(r) = ret {
                                v.ty(r);
                            }
                        }
                        ForeignKind::Static { ty, .. } => v.ty(ty),
                    }
                }
            }
            Item::Test(t) => {
                v.scopes.push(Vec::new());
                v.fn_body = true;
                v.block(&t.body);
                v.scopes.pop();
            }
            Item::Macro(_, args) => v.macro_args(args),
            Item::Use(_) | Item::Inner(_) | Item::ExternCrate { .. } | Item::Fixed { .. } | Item::Raw(_) | Item::MacroRules(..) => {}
        }
    }

    /// Inner attributes go first, before the rest of what they are in.
    fn leading_inner(&mut self, inner: impl Iterator<Item = bool>) {
        let mut rest = false;
        for is_inner in inner {
            if is_inner && rest {
                self.fail();
            }
            rest |= !is_inner;
        }
    }
}

struct Target {
    label: Option<String>,
    takes_value: bool,
    is_loop: bool,
}

struct Validator {
    scopes: Vec<Vec<String>>,
    /// `None` marks a closure, which no `break` leaves.
    breakables: Vec<Option<Target>>,
    /// The lifetimes declared around.
    lifetimes: Vec<String>,
    /// The types the file defines, whatever their names look like.
    types: Vec<String>,
    /// The builtin macros' names that a function takes over: in the whole
    /// file, then in the blocks around.
    imports: Vec<String>,
    /// The next block is a function's body, which may begin with inner
    /// attributes.
    fn_body: bool,
    /// In a lazy comprehension, outside the closures in it (spec 7).
    in_lazy: bool,
    /// How many closures in shorthand are around (spec 7).
    shorthands: usize,
    /// Where the first check that refuses the program is.
    why: Option<&'static std::panic::Location<'static>>,
}

impl Validator {
    fn lifetime(&mut self, l: &Lifetime) {
        if let Lifetime::Named(n) = l
            && !self.lifetimes.contains(n)
        {
            self.fail();
        }
    }

    /// Runs `f` with the lifetimes of a `for[...]` declared.
    fn binding(&mut self, names: &[String], f: impl FnOnce(&mut Self)) {
        self.lifetimes.extend(names.iter().cloned());
        f(self);
        self.lifetimes.truncate(self.lifetimes.len() - names.len());
    }

    /// Every lifetime declared, `for[...]` before a function type, and
    /// `...` after a parameter of an `extern "C"` function type.
    fn ty(&mut self, t: &Type) {
        match t {
            Type::Name(_) | Type::Path(_) | Type::Never | Type::Infer => {}
            Type::Generic(_, args) => self.args(args),
            Type::Option(u) | Type::Slice(u) | Type::Array(u, _) | Type::Paren(u) | Type::Ptr { inner: u, .. } => {
                self.ty(u)
            }
            Type::Ref { lifetime, inner, .. } => {
                if let Some(l) = lifetime {
                    self.lifetime(l);
                }
                self.ty(inner);
            }
            Type::Result(a, b) => {
                self.ty(a);
                self.ty(b);
            }
            Type::Tuple(ts) => ts.iter().for_each(|u| self.ty(u)),
            Type::FnPtr(f) => {
                if f.variadic && (f.abi != Some("extern \"C\"") || f.params.is_empty()) {
                    self.fail();
                }
                f.params.iter().for_each(|(_, u)| self.ty(u));
                if let Some(r) = &f.ret {
                    self.ty(r);
                }
            }
            Type::Dyn(bounds) | Type::Impl(bounds) => self.bounds(bounds),
            Type::ForAll(names, inner) => {
                if !matches!(**inner, Type::FnPtr(_)) {
                    self.fail();
                }
                self.binding(names, |v| v.ty(inner));
            }
            Type::Qualified(of, tr, _) => {
                self.ty(of);
                self.trait_ref(tr);
            }
        }
    }

    fn bounds(&mut self, bounds: &[Bound]) {
        for b in bounds {
            match b {
                Bound::Trait(tr) => self.trait_ref(tr),
                Bound::Maybe(_) => {}
                Bound::Lifetime(l) => self.lifetime(l),
                Bound::Use(args) => self.args(args),
                Bound::ForAll(names, tr) => self.binding(names, |v| v.trait_ref(tr)),
            }
        }
    }

    fn trait_ref(&mut self, tr: &TraitRef) {
        match tr {
            TraitRef::Path(_, args) => self.args(args),
            TraitRef::Fn(_, args, ret) => {
                args.iter().for_each(|u| self.ty(u));
                if let Some(r) = ret {
                    self.ty(r);
                }
            }
        }
    }

    fn args(&mut self, args: &[GenericArg]) {
        for a in args {
            match a {
                GenericArg::Type(t) | GenericArg::Binding(_, t) => self.ty(t),
                GenericArg::Lifetime(l) => self.lifetime(l),
                GenericArg::Constraint(_, bounds) => self.bounds(bounds),
                GenericArg::Const(_) => {}
            }
        }
    }

    /// Generic parameters, whose lifetimes stay declared until the caller
    /// drops them, and a `where` clause.
    fn params(&mut self, generics: &[GenericParam], preds: &[Pred]) {
        for g in generics {
            if let GenericParam::Lifetime(n, _) = g {
                self.lifetimes.push(n.clone());
            }
        }
        for g in generics {
            match g {
                GenericParam::Lifetime(_, bounds) => bounds.iter().for_each(|l| self.lifetime(l)),
                GenericParam::Type(_, bounds, default) => {
                    self.bounds(bounds);
                    if let Some(t) = default {
                        self.ty(t);
                    }
                }
                GenericParam::Const(_, t, _) => self.ty(t),
            }
        }
        for p in preds {
            match p {
                // `for[a] T: Fn(&a u8)`: the `for` stands before a type
                // parameter here.
                Pred::Type(Type::ForAll(names, of), bounds) => self.binding(names, |v| {
                    v.ty(of);
                    v.bounds(bounds);
                }),
                Pred::Type(t, bounds) => {
                    self.ty(t);
                    self.bounds(bounds);
                }
                Pred::Lifetime(n, bounds) => {
                    self.lifetime(&Lifetime::Named(n.clone()));
                    bounds.iter().for_each(|l| self.lifetime(l));
                }
            }
        }
    }

    /// The parameters, `where` clause and types of a signature.
    fn signature(&mut self, f: &Func) {
        self.params(&f.generics, &f.preds);
        match &f.receiver {
            Some(Receiver::RefLife(l, _)) => self.lifetime(&Lifetime::Named(l.clone())),
            Some(Receiver::Typed(t)) => self.ty(t),
            _ => {}
        }
        for p in &f.params {
            self.ty(&p.ty);
        }
        if let Some(r) = &f.ret {
            self.ty(r);
        }
    }

    /// A struct, an enum or a union: a shape the spec allows with its body,
    /// and everything in it.
    fn type_def(&mut self, t: &TypeDef) {
        self.params(&t.generics, &t.preds);
        let body = !t.members.is_empty() || !t.impls.is_empty();
        match &t.shape {
            Shape::Fields(fs) | Shape::Union(fs) => {
                if fs.is_empty() {
                    self.fail();
                }
                fs.iter().for_each(|f| self.ty(&f.ty));
            }
            Shape::Tuple(fs) => {
                if fs.is_empty() {
                    self.fail();
                }
                fs.iter().for_each(|(_, ty)| self.ty(ty));
            }
            Shape::Enum(vs) => {
                if body && vs.is_empty() {
                    self.fail();
                }
                for v in vs {
                    match &v.shape {
                        VariantShape::Unit => {}
                        VariantShape::Tuple(ts) => ts.iter().for_each(|ty| self.ty(ty)),
                        VariantShape::Fields(fs) => fs.iter().for_each(|f| self.ty(&f.ty)),
                    }
                }
            }
            Shape::Braces => {
                if body {
                    self.fail();
                }
            }
            Shape::Unit => {}
        }
        t.members.iter().for_each(|m| self.member(m));
        for i in &t.impls {
            let outer = self.lifetimes.len();
            self.params(&i.generics, &i.preds);
            self.trait_ref(&i.trait_ref);
            i.members.iter().for_each(|m| self.member(m));
            self.lifetimes.truncate(outer);
        }
    }

    fn member(&mut self, m: &Member) {
        match m {
            Member::Fn(f) => self.func(f),
            Member::Raw(_) => {}
            Member::Macro(_, args) => self.macro_args(args),
            Member::Op(f) => {
                if op_impl(f).is_none() {
                    self.fail();
                }
                self.func(f);
            }
            Member::Const { ty, value, .. } => {
                self.ty(ty);
                if let Some(e) = value {
                    self.scopes.push(Vec::new());
                    self.tail(e);
                    self.scopes.pop();
                }
            }
            Member::Type { bounds, value, .. } => {
                self.bounds(bounds);
                if let Some(t) = value {
                    self.ty(t);
                }
            }
        }
    }

    fn bound(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|n| n == name))
    }

    /// The right side of `|>`: a function name or a call of one (spec 7).
    fn pipe_target(&mut self, t: &PipeTarget) {
        match &t.func {
            PipeFn::Path(segs) => {
                // A builtin macro cannot be the target, unless a function
                // takes its name; `matches` is always the macro.
                if let [s] = &segs[..]
                    && (s.name == "matches"
                        || TAKEN_OVER.contains(&s.name.as_str()) && !self.imports.contains(&s.name) && !self.bound(&s.name))
                {
                    self.fail();
                }
                self.path(segs, t.args.is_some());
            }
            PipeFn::Local(name) => {
                if name == "matches" || !self.bound(name) {
                    self.fail();
                }
            }
            PipeFn::Method { recv, args_ty, .. } => {
                args_ty.iter().for_each(|t| self.ty(t));
                // Of a local value, or of its field.
                let root = match &**recv {
                    Expr::Field(x, _) | Expr::TupleField(x, _) => &**x,
                    x => x,
                };
                if !matches!(root, Expr::Local(name) if self.bound(name)) {
                    self.fail();
                }
            }
            PipeFn::Dbg => self.builtin_free("dbg"),
        }
        t.args.iter().flatten().for_each(|a| self.argument(a));
        // A closure after the call ends the pipe: no `?` follows it, and
        // with no parentheses it follows a plain name (spec 7).
        if let Some(c) = &t.closure {
            if !matches!(**c, Expr::Closure { .. }) || t.tries > 0 || t.args.is_none() && !bare_target(t) {
                self.fail();
            }
            self.argument(c);
        }
    }

    /// A builtin macro is called only where no function takes its name.
    fn builtin_free(&mut self, name: &str) {
        if self.imports.iter().any(|n| n == name) || self.bound(name) {
            self.fail();
        }
    }

    /// No range at the top of a slice pattern, anywhere in `p`.
    fn slices(&mut self, p: &Pat) {
        match p {
            Pat::Slice(ps) => {
                if ps.iter().any(|q| matches!(q, Pat::Range { .. })) {
                    self.fail();
                }
                ps.iter().for_each(|q| self.slices(q));
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps) => ps.iter().for_each(|q| self.slices(q)),
            Pat::Struct(_, fields, _) => fields.iter().filter_map(|f| f.pat.as_ref()).for_each(|q| self.slices(q)),
            Pat::Bind { sub: Some(q), .. } | Pat::Ref { pat: q, .. } => self.slices(q),
            _ => {}
        }
    }

    /// A pattern where `|` cannot be at the top: `let`, `for`, parameters.
    fn single(&mut self, p: &Pat) {
        if matches!(p, Pat::Or(_)) {
            self.fail();
        }
        self.bind(p);
    }

    fn bind(&mut self, p: &Pat) {
        self.slices(p);
        let names = p.names();
        if let Some(s) = self.scopes.last_mut() {
            s.extend(names);
        }
    }

    fn func(&mut self, f: &Func) {
        let outer = self.lifetimes.len();
        self.signature(f);
        self.scopes.push(Vec::new());
        if f.receiver.is_some() {
            self.scopes.last_mut().unwrap().push("self".into());
        }
        for p in &f.params {
            self.single(&p.pat);
        }
        match &f.body {
            Body::Block(b) => {
                self.fn_body = true;
                self.block(b);
            }
            Body::Expr(e) => self.tail(e),
            Body::Decl => {}
        }
        self.scopes.pop();
        self.lifetimes.truncate(outer);
    }

    fn block(&mut self, b: &Block) {
        let inner = |s: &Stmt| matches!(s, Stmt::Item(i) if matches!(**i, Item::Inner(_)));
        let fn_body = std::mem::take(&mut self.fn_body);
        if b.stmts.iter().all(inner) || (!fn_body && b.stmts.iter().any(inner)) {
            self.fail();
        }
        // A `rust` block holds statements, none of them the block's value.
        if matches!(b.stmts.last(), Some(Stmt::Raw(_))) {
            self.fail();
        }
        self.leading_inner(b.stmts.iter().map(inner));
        self.scopes.push(Vec::new());
        // A function a block imports takes a builtin's name in all of it.
        let outer_imports = self.imports.len();
        for s in &b.stmts {
            if let Stmt::Item(item) = s {
                taken_over(std::slice::from_ref(&**item), &mut self.imports);
            }
        }
        for s in &b.stmts {
            match s {
                Stmt::Let { pat, ty, init, els, .. } => {
                    if let Some(t) = ty {
                        self.ty(t);
                    }
                    match (init, els) {
                        (Some(e), Some(b)) => {
                            self.mid(e);
                            self.block(b);
                        }
                        (Some(e), None) => self.tail(e),
                        (None, Some(_)) => self.fail(),
                        (None, None) => {}
                    }
                    self.single(pat);
                }
                Stmt::Expr(e) | Stmt::Discard(e) => self.tail(e),
                Stmt::Unit | Stmt::Raw(_) => {}
                // An item in a block sees none of the locals, loops and
                // lifetimes around it, only the items of the block.
                Stmt::Item(item) => {
                    // A test belongs to a module (spec 6, "Tests").
                    if matches!(**item, Item::Test(_)) {
                        self.fail();
                    }
                    let scopes = std::mem::take(&mut self.scopes);
                    let breakables = std::mem::take(&mut self.breakables);
                    let lifetimes = std::mem::take(&mut self.lifetimes);
                    self.item(item);
                    self.scopes = scopes;
                    self.breakables = breakables;
                    self.lifetimes = lifetimes;
                }
            }
        }
        self.imports.truncate(outer_imports);
        self.scopes.pop();
    }

    /// An element of a list or a tuple, or an argument, which an attribute
    /// may go before (spec 6).
    fn element(&mut self, e: &Expr) {
        match e {
            Expr::Attributed(_, x) => self.element(x),
            _ => self.mid(e),
        }
    }

    /// The arguments of a call: a lazy comprehension may be the only one
    /// without parentheses of its own (spec 7).
    fn arguments(&mut self, args: &[Expr]) {
        match args {
            [Expr::Comprehension { eager: false, bare: true, element, clauses, .. }] => {
                self.comprehension(false, element, clauses)
            }
            _ => args.iter().for_each(|a| self.argument(a)),
        }
    }

    /// An argument of a call, which may be a closure in shorthand, though
    /// not one with an attribute: that argument starts with the attribute.
    fn argument(&mut self, a: &Expr) {
        match a {
            Expr::Shorthand(body) => self.shorthand(body),
            _ => self.element(a),
        }
    }

    /// An argument of a builtin macro, which takes no attribute.
    fn builtin_argument(&mut self, a: &Expr) {
        match a {
            Expr::Shorthand(body) => self.shorthand(body),
            _ => self.mid(a),
        }
    }

    /// A closure in shorthand: a `return` there is its own, and no `break`
    /// leaves it. That its body starts with the dot is the printer's to
    /// see (`Printed::misprinted`).
    fn shorthand(&mut self, body: &Expr) {
        self.breakables.push(None);
        let lazy = std::mem::take(&mut self.in_lazy);
        self.shorthands += 1;
        self.mid(body);
        self.shorthands -= 1;
        self.in_lazy = lazy;
        self.breakables.pop();
    }

    /// What a field or a method belongs to: the parameter of a shorthand
    /// around, or a value. The parameter stands nowhere else.
    fn member_of(&mut self, x: &Expr) {
        match x {
            Expr::It if self.shorthands == 0 => self.fail(),
            Expr::It => {}
            _ => self.mid(x),
        }
    }

    /// The first iterable where the comprehension stands; the rest in a
    /// closure, for the lazy form, or in loops that no `break` or
    /// `continue` without a label may leave, for the eager one (spec 7).
    fn comprehension(&mut self, eager: bool, element: &Expr, clauses: &[Clause]) {
        if eager {
            self.builtin_free("vec");
        }
        let Some((Clause::For(pat, first), rest)) = clauses.split_first() else {
            self.fail();
            return;
        };
        if !eager && rest.iter().any(|c| matches!(c, Clause::For(..))) {
            self.fail();
        }
        self.mid(first);
        self.scopes.push(Vec::new());
        self.single(pat);
        self.breakables.push(if eager { Some(Target { label: None, takes_value: false, is_loop: false }) } else { None });
        let lazy = self.in_lazy;
        self.in_lazy = lazy || !eager;
        for clause in rest {
            match clause {
                Clause::For(p, iter) => {
                    self.mid(iter);
                    self.single(p);
                }
                Clause::If(c) => self.cond(c),
            }
        }
        self.mid(element);
        self.in_lazy = lazy;
        self.breakables.pop();
        self.scopes.pop();
    }

    /// A condition, whose names go into the scope on top.
    fn cond(&mut self, c: &Cond) {
        match c {
            Cond::Expr(e) => self.mid(e),
            Cond::Let(parts) => {
                for part in parts {
                    match part {
                        CondPart::Expr(e) => self.mid(e),
                        CondPart::Let(p, e) => {
                            self.mid(e);
                            self.bind(p);
                        }
                    }
                }
            }
        }
    }

    /// A path in scope. Brackets after a lowercase name are generic
    /// arguments only before a call (spec 5).
    fn path(&mut self, segs: &[Seg], called: bool) {
        if segs.len() > 1 && self.bound(&segs[0].name) && segs[1].sep != Sep::Colons {
            self.fail();
        }
        // After a lowercase name, `[...]` is generic arguments only when a
        // call follows, and `::[...]` always (spec 5).
        let lowercase = |s: &Seg| s.name.starts_with(|c: char| c.is_lowercase()) && !self.types.contains(&s.name);
        if !called && segs.iter().any(|s| !s.args.is_empty() && !s.turbofish && lowercase(s)) {
            self.fail();
        }
        segs.iter().flat_map(|s| &s.args).for_each(|t| self.ty(t));
    }

    fn closure_types(&mut self, params: &[(Pat, Option<Type>)], ret: &Option<Type>) {
        params.iter().filter_map(|(_, t)| t.as_ref()).for_each(|t| self.ty(t));
        if let Some(r) = ret {
            self.ty(r);
        }
    }

    fn jump(&mut self, label: &Option<String>, value: bool, is_continue: bool) {
        let inner: Vec<&Target> = self.breakables.iter().rev().map_while(|b| b.as_ref()).collect();
        let target = match label {
            Some(l) => inner.iter().find(|t| t.label.as_deref() == Some(l.as_str())).copied(),
            None => inner.first().copied().filter(|t| t.is_loop),
        };
        let fine = target.is_some_and(|t| (!is_continue || t.is_loop) && (!value || t.takes_value));
        if !fine {
            self.fail();
        }
    }

    fn looped(&mut self, label: &Option<String>, takes_value: bool, is_loop: bool, body: &Block) {
        self.breakables.push(Some(Target { label: label.clone(), takes_value, is_loop }));
        self.block(body);
        self.breakables.pop();
    }

    /// An expression that ends its line.
    fn tail(&mut self, e: &Expr) {
        match e {
            Expr::If(c, then, els) => {
                self.scopes.push(Vec::new());
                self.cond(c);
                self.block(then);
                self.scopes.pop();
                let mut els = els.as_ref();
                while let Some(x) = els {
                    match x {
                        Else::Block(b) => {
                            self.block(b);
                            els = None;
                        }
                        Else::If(c, b, more) => {
                            self.scopes.push(Vec::new());
                            self.cond(c);
                            self.block(b);
                            self.scopes.pop();
                            els = more.as_deref();
                        }
                    }
                }
            }
            Expr::Match(x, arms) => {
                self.mid(x);
                if arms.is_empty() {
                    self.fail();
                }
                for arm in arms {
                    self.scopes.push(Vec::new());
                    self.bind(&arm.pat);
                    if let Some(g) = &arm.guard {
                        self.mid(g);
                    }
                    match &arm.body {
                        ArmBody::Expr(e) => self.tail(e),
                        ArmBody::Block(b) => self.block(b),
                    }
                    self.scopes.pop();
                }
            }
            Expr::While { label, cond, body } => {
                self.scopes.push(Vec::new());
                // An unlabeled jump there would be the loop's own (E0590).
                self.breakables.push(Some(Target { label: None, takes_value: false, is_loop: false }));
                self.cond(cond);
                self.breakables.pop();
                self.looped(label, false, true, body);
                self.scopes.pop();
            }
            Expr::For { label, pat, iter, body } => {
                self.mid(iter);
                self.scopes.push(Vec::new());
                self.single(pat);
                self.looped(label, false, true, body);
                self.scopes.pop();
            }
            Expr::Loop { label, body } => self.looped(label, true, true, body),
            Expr::Do { label, body } => self.looped(label, label.is_some(), false, body),
            Expr::Unsafe(b) => self.block(b),
            // No jump leaves these, and `return` and `?` in an `async`
            // block are its own.
            Expr::ConstBlock(b) => {
                self.breakables.push(None);
                self.block(b);
                self.breakables.pop();
            }
            Expr::Async { body, .. } => {
                self.breakables.push(None);
                let lazy = std::mem::take(&mut self.in_lazy);
                self.block(body);
                self.in_lazy = lazy;
                self.breakables.pop();
            }
            Expr::ClosureBlock { params, ret, body, .. } => {
                self.closure_types(params, ret);
                self.scopes.push(Vec::new());
                for (p, _) in params {
                    self.single(p);
                }
                self.breakables.push(None);
                let lazy = std::mem::take(&mut self.in_lazy);
                self.block(body);
                self.in_lazy = lazy;
                self.breakables.pop();
                self.scopes.pop();
            }
            Expr::Return(Some(v)) if block_form(v) => self.tail(v),
            Expr::Macro(_, MacroArgs::Block(_)) => {}
            // The call, with something in the closure's place, and then the
            // closure, whose block ends the line.
            Expr::Trailing { call, .. } if block_form(e) => {
                let mut head = (**call).clone();
                let closure = match &mut head {
                    Expr::Call(_, args) | Expr::Method { args, .. } => args.last_mut().map(|a| std::mem::replace(a, Expr::Lit(Lit::Text("1".into())))),
                    _ => None,
                };
                self.spine(&head);
                if let Some(c) = closure {
                    self.tail(&c);
                }
            }
            Expr::Break { label, value: Some(v) } if block_form(v) => {
                self.jump(label, true, false);
                self.tail(v);
            }
            Expr::Assign(a, v) | Expr::Compound(_, a, v) if block_form(v) => {
                self.mid(a);
                self.tail(v);
            }
            _ => self.spine(e),
        }
    }

    /// An expression that ends its line, whose calls, one after another,
    /// may have arguments written with a block inside their brackets (spec
    /// 2): the calls with `1` in their place, and then each block.
    /// The program is not one the spec allows: the first check to say so
    /// is kept, to name it.
    #[track_caller]
    fn fail(&mut self) {
        self.why.get_or_insert(std::panic::Location::caller());
    }

    fn spine(&mut self, e: &Expr) {
        let mut blocks = Vec::new();
        let head = take_blocks(e, &mut blocks);
        self.mid(&head);
        for b in &blocks {
            // Spec 2 opens no macro's body inside brackets, and no `const`
            // block.
            if matches!(b, Expr::Macro(_, MacroArgs::Block(_)) | Expr::ConstBlock(_)) {
                self.fail();
            }
            self.tail(b);
        }
    }

    /// An expression in the middle of a line.
    /// The arguments of a macro: Rustim expressions in the middle of a
    /// line, or raw tokens. A last comma follows an argument. `mid` refuses
    /// an indented block in the middle of a line.
    fn macro_args(&mut self, args: &MacroArgs) {
        match args {
            MacroArgs::List { args, comma, .. } => {
                if *comma && args.is_empty() {
                    self.fail();
                }
                self.arguments(args);
            }
            MacroArgs::Repeat(x, n) => {
                self.mid(x);
                self.mid(n);
            }
            MacroArgs::Braces(_) | MacroArgs::Block(_) => {}
        }
    }

    fn mid(&mut self, e: &Expr) {
        if block_form(e) {
            self.fail();
            return;
        }
        // A lazy comprehension runs later, in a closure (spec 7).
        let tries = matches!(e, Expr::Pipe(_, t) if t.tries > 0);
        if self.in_lazy && (tries || matches!(e, Expr::Try(_) | Expr::Await(_) | Expr::Return(_))) {
            self.fail();
        }
        match e {
            Expr::Lit(_) => {}
            Expr::Local(n) => {
                if !self.bound(n) {
                    self.fail();
                }
            }
            Expr::Path(segs) => self.path(segs, false),
            Expr::Cast(x, t) => {
                self.ty(t);
                self.mid(x);
            }
            Expr::Paren(x) | Expr::Unary(_, x) | Expr::Ref { expr: x, .. } | Expr::Try(x) | Expr::Await(x) | Expr::MatchNone(x) => {
                self.mid(x)
            }
            Expr::ConstLine(x) => {
                self.breakables.push(None);
                self.mid(x);
                self.breakables.pop();
            }
            Expr::Field(x, _) | Expr::TupleField(x, _) => self.member_of(x),
            Expr::Binary(_, a, b)
            | Expr::Assign(a, b)
            | Expr::Compound(_, a, b)
            | Expr::Index(a, b)
            | Expr::Repeat(a, b)
            | Expr::AssertEq(a, b) => {
                if matches!(e, Expr::AssertEq(..)) {
                    self.builtin_free("assert_eq");
                }
                self.mid(a);
                self.mid(b);
            }
            Expr::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.mid(x);
                }
            }
            Expr::Call(f, args) => {
                match &**f {
                    Expr::Path(segs) => {
                        // A builtin's name is the macro, unless a function
                        // takes it over (spec 9).
                        if let [s] = &segs[..]
                            && TAKEN_OVER.contains(&s.name.as_str())
                            && !self.imports.contains(&s.name)
                            && !self.bound(&s.name)
                        {
                            self.fail();
                        }
                        self.path(segs, true)
                    }
                    // `matches` is the macro, whatever is named so.
                    Expr::Local(n) if n == "matches" => self.fail(),
                    f => self.mid(f),
                }
                self.arguments(args);
            }
            Expr::Builtin(name, args) => {
                self.builtin_free(name);
                for a in args {
                    self.builtin_argument(a);
                }
            }
            Expr::Macro(_, args) => self.macro_args(args),
            // A closure with a block was refused above, as a block form.
            Expr::Trailing { call, .. } => match trailing_closure(call) {
                Some(_) => self.mid(call),
                None => self.fail(),
            },
            Expr::Pipe(value, target) => {
                self.mid(value);
                self.pipe_target(target);
            }
            Expr::Method { recv, args_ty, args, .. } => {
                args_ty.iter().for_each(|t| self.ty(t));
                self.member_of(recv);
                self.arguments(args);
            }
            Expr::Closure { params, ret, body, .. } => {
                self.closure_types(params, ret);
                self.scopes.push(Vec::new());
                for (p, _) in params {
                    self.single(p);
                }
                self.breakables.push(None);
                let lazy = std::mem::take(&mut self.in_lazy);
                self.mid(body);
                self.in_lazy = lazy;
                self.breakables.pop();
                self.scopes.pop();
            }
            // Without parentheses, only as the only argument of a call.
            Expr::Comprehension { bare: true, .. } => self.fail(),
            Expr::Comprehension { eager, element, clauses, .. } => self.comprehension(*eager, element, clauses),
            Expr::IfThen(c, a, b) => {
                self.scopes.push(Vec::new());
                self.cond(c);
                self.mid(a);
                self.scopes.pop();
                self.mid(b);
            }
            Expr::Break { label, value } => {
                self.jump(label, value.is_some(), false);
                // See `starts_global`.
                if label.is_some() && value.as_deref().is_some_and(starts_global) {
                    self.fail();
                }
                if let Some(v) = value {
                    self.mid(v);
                }
            }
            Expr::Continue(label) => self.jump(label, false, true),
            Expr::Return(v) => {
                if let Some(v) = v {
                    self.mid(v);
                }
            }
            Expr::Struct { fields, base, .. } => {
                for f in fields {
                    match &f.value {
                        Some(v) => self.mid(v),
                        None => {
                            if !self.bound(&f.name) {
                                self.fail();
                            }
                        }
                    }
                }
                if let Some(b) = base {
                    self.mid(b);
                }
            }
            Expr::Tuple(xs) | Expr::Array(xs) => xs.iter().for_each(|x| self.element(x)),
            Expr::Vec(xs) => {
                self.builtin_free("vec");
                xs.iter().for_each(|x| self.builtin_argument(x));
            }
            // Only before an element or an argument.
            Expr::Attributed(..) => self.fail(),
            Expr::FString(f) | Expr::FormatCall(_, f) => {
                if let Expr::FormatCall(m, _) = e {
                    self.builtin_free(super::rust::format_macro(*m));
                }
                // A number in braces is an argument's place, but in an
                // `f"..."` string, which has no arguments.
                let places = matches!(e, Expr::FormatCall(..));
                for a in &f.args {
                    self.mid(a);
                }
                for (_, a) in &f.named {
                    self.mid(a);
                }
                let mut next = 0;
                for p in &f.pieces {
                    match p {
                        Piece::Text(_) => {}
                        Piece::Next(_) => {
                            next += 1;
                            if next > f.args.len() {
                                self.fail();
                            }
                        }
                        Piece::Index(i, _) => {
                            if *i >= f.args.len() {
                                self.fail();
                            }
                        }
                        Piece::Name(n, _) => {
                            if !f.named.iter().any(|(m, _)| m == n) && !self.bound(n) {
                                self.fail();
                            }
                        }
                        Piece::Code(x, _) => {
                            if places && super::generate::index_like(x) {
                                self.fail();
                            }
                            self.mid(x);
                        }
                    }
                }
            }
            Expr::Matches(x, p, g) => {
                self.mid(x);
                self.scopes.push(Vec::new());
                self.bind(p);
                if let Some(g) = g {
                    self.mid(g);
                }
                self.scopes.pop();
            }
            _ => self.fail(),
        }
    }
}

/// `e` with the arguments written with a block, of its call and of the
/// calls before it in a chain, put in `blocks` and replaced by `1`.
fn take_blocks(e: &Expr, blocks: &mut Vec<Expr>) -> Expr {
    let mut e = e.clone();
    let elements: Vec<&mut Expr> = match &mut e {
        Expr::Trailing { call, .. } => {
            **call = take_blocks(call, blocks);
            return e;
        }
        Expr::Call(_, args) | Expr::Tuple(args) | Expr::Array(args) | Expr::Vec(args) => args.iter_mut().collect(),
        Expr::Method { recv, args, .. } => {
            **recv = take_blocks(recv, blocks);
            args.iter_mut().collect()
        }
        Expr::Struct { fields, .. } => fields.iter_mut().filter_map(|f| f.value.as_mut()).collect(),
        Expr::Paren(x) => vec![&mut **x],
        _ => return e,
    };
    for a in elements {
        if block_form(a) {
            blocks.push(std::mem::replace(a, Expr::Lit(Lit::Text("1".into()))));
        }
    }
    e
}
