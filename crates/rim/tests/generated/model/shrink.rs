//! Makes a failing program smaller while it still fails the same way.
//!
//! An edit replaces a node with a part of it or with something simpler, or
//! drops a statement, an argument, an arm, a field or an item. An edited
//! program is tried only if it is still one the generator could have made
//! (see `valid`): a program that means something else in Rustim than the
//! model says would fail for a reason of its own.

use super::ast::*;
use super::rim::block_form;

/// The smallest program found for which `fails` still holds, after at
/// most `budget` tries.
pub fn shrink(file: &File, fails: &mut dyn FnMut(&File) -> bool, budget: usize) -> File {
    let mut best = file.clone();
    let mut tries = 0;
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
            let removable = match &f.items[i] {
                Item::Fn(_) => true,
                Item::Fixed { rim, .. } => declared_name(rim).is_none_or(|name| {
                    let others: Vec<Item> =
                        f.items.iter().enumerate().filter(|&(j, _)| j != i).map(|(_, item)| item.clone()).collect();
                    !mentions(&super::rim::file(&File { items: others }).text, name)
                }),
            };
            if removable {
                let mut smaller = f.clone();
                smaller.items.remove(i);
                options.push(smaller);
            }
        }
        if let Some(smaller) = self.pick(options) {
            *f = smaller;
            return;
        }
        for item in &mut f.items {
            if let Item::Fn(func) = item {
                self.func(func);
            }
            if self.made {
                return;
            }
        }
    }

    fn func(&mut self, f: &mut Func) {
        let mut options = Vec::new();
        for i in 0..f.params.len() {
            let mut g = f.clone();
            g.params.remove(i);
            options.push(g);
        }
        if f.ret.is_some() && matches!(f.body, Body::Block(_)) {
            options.push(Func { ret: None, ..f.clone() });
        }
        if let Some(g) = self.pick(options) {
            *f = g;
            return;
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
            Stmt::Let { pat, ty, init, els } => {
                if ty.is_some() {
                    options.push(Stmt::Let { pat: pat.clone(), ty: None, init: init.clone(), els: els.clone() });
                }
                if els.is_some() {
                    options.push(Stmt::Let { pat: pat.clone(), ty: ty.clone(), init: init.clone(), els: None });
                }
                if let Some(e) = init {
                    options.push(Stmt::Expr(e.clone()));
                }
            }
            Stmt::Discard(e) => options.push(Stmt::Expr(e.clone())),
            Stmt::Expr(_) | Stmt::Unit => {}
        }
        if let Some(t) = self.pick(options) {
            *s = t;
            return;
        }
        match s {
            Stmt::Let { pat, ty, init, els } => {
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
            Stmt::Unit => {}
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
            Expr::Lit(_) | Expr::Local(_) | Expr::Continue(_) => {}
            Expr::Path(segs) => {
                for s in segs {
                    for t in &mut s.args {
                        self.ty(t);
                    }
                }
            }
            Expr::Paren(x) | Expr::Unary(_, x) | Expr::Ref { expr: x, .. } | Expr::Try(x) | Expr::Field(x, _) | Expr::TupleField(x, _) => {
                self.expr(x)
            }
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
            Expr::Method { recv, args_ty, args, .. } => {
                self.expr(recv);
                for t in args_ty {
                    self.ty(t);
                }
                for a in args {
                    self.expr(a);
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
            Expr::If(c, then, els) => {
                self.cond(c);
                self.block(then);
                if let Some(x) = els {
                    self.els(x);
                }
            }
            Expr::Match(x, arms) => {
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
            Expr::Loop { body, .. } | Expr::Do { body, .. } | Expr::Unsafe(body) => self.block(body),
            Expr::Break { value, .. } | Expr::Return(value) => {
                if let Some(v) = value {
                    self.expr(v);
                }
            }
            Expr::Struct { fields, base, .. } => {
                for (_, v) in fields {
                    if let Some(v) = v {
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
                for (_, q) in fields {
                    if let Some(q) = q {
                        self.pat(q);
                    }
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
            Type::Generic(_, ts) | Type::Tuple(ts) => {
                for u in ts {
                    self.ty(u);
                }
            }
            Type::Option(u) | Type::Slice(u) | Type::Array(u, _) | Type::Ref { inner: u, .. } => self.ty(u),
            Type::Result(a, b) => {
                self.ty(a);
                self.ty(b);
            }
            Type::FnPtr(args, ret) => {
                for u in args {
                    self.ty(u);
                }
                if let Some(r) = ret {
                    self.ty(r);
                }
            }
            _ => {}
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
        Expr::Lit(_) | Expr::Local(_) | Expr::Path(_) | Expr::Continue(None) => {}
        Expr::Paren(x)
        | Expr::Unary(_, x)
        | Expr::Ref { expr: x, .. }
        | Expr::Cast(x, _)
        | Expr::Try(x)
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
        Expr::Unsafe(body) => {
            out.extend(last(body));
            out.push(Expr::Do { label: None, body: body.clone() });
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
        Expr::Struct { path, fields, base } => {
            out.extend(fields.iter().filter_map(|(_, v)| v.clone()));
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
            out.extend(fields.iter().filter_map(|(_, q)| q.as_ref().and_then(part)));
            out.extend((0..fields.len()).map(|i| Pat::Struct(path.clone(), without(fields, i), *rest)));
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
        Type::Generic(_, ts) | Type::Tuple(ts) => out.extend(ts.iter().cloned()),
        Type::Option(u) | Type::Slice(u) | Type::Array(u, _) | Type::Ref { inner: u, .. } => out.push((**u).clone()),
        Type::Result(a, b) => {
            out.push((**a).clone());
            out.push((**b).clone());
        }
        Type::FnPtr(args, ret) => {
            out.extend(args.iter().cloned());
            if let Some(r) = ret {
                out.push((**r).clone());
            }
        }
        _ => {}
    }
    out
}

/// The name an item of the prelude declares.
fn declared_name(rim: &str) -> Option<&str> {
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

/// Whether a program is one the generator could have made: every name it
/// uses in scope, a path after a local of its first name written with
/// `::`, every `break` and `continue` inside what it leaves, and a block
/// only where a line can end.
pub fn valid(file: &File) -> bool {
    let mut v = Validator { scopes: Vec::new(), breakables: Vec::new(), ok: true };
    for item in &file.items {
        if let Item::Fn(f) = item {
            v.func(f);
        }
    }
    v.ok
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
    ok: bool,
}

impl Validator {
    fn bound(&self, name: &str) -> bool {
        self.scopes.iter().any(|s| s.iter().any(|n| n == name))
    }

    /// No range at the top of a slice pattern, anywhere in `p`.
    fn slices(&mut self, p: &Pat) {
        match p {
            Pat::Slice(ps) => {
                if ps.iter().any(|q| matches!(q, Pat::Range { .. })) {
                    self.ok = false;
                }
                ps.iter().for_each(|q| self.slices(q));
            }
            Pat::Tuple(ps) | Pat::TupleStruct(_, ps) | Pat::Or(ps) => ps.iter().for_each(|q| self.slices(q)),
            Pat::Struct(_, fields, _) => fields.iter().filter_map(|(_, q)| q.as_ref()).for_each(|q| self.slices(q)),
            Pat::Bind { sub: Some(q), .. } | Pat::Ref { pat: q, .. } => self.slices(q),
            _ => {}
        }
    }

    /// A pattern where `|` cannot be at the top: `let`, `for`, parameters.
    fn single(&mut self, p: &Pat) {
        if matches!(p, Pat::Or(_)) {
            self.ok = false;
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
        self.scopes.push(Vec::new());
        for p in &f.params {
            self.single(&p.pat);
        }
        match &f.body {
            Body::Block(b) => self.block(b),
            Body::Expr(e) => self.tail(e),
        }
        self.scopes.pop();
    }

    fn block(&mut self, b: &Block) {
        if b.stmts.is_empty() {
            self.ok = false;
        }
        self.scopes.push(Vec::new());
        for s in &b.stmts {
            match s {
                Stmt::Let { pat, init, els, .. } => {
                    match (init, els) {
                        (Some(e), Some(b)) => {
                            self.mid(e);
                            self.block(b);
                        }
                        (Some(e), None) => self.tail(e),
                        (None, Some(_)) => self.ok = false,
                        (None, None) => {}
                    }
                    self.single(pat);
                }
                Stmt::Expr(e) | Stmt::Discard(e) => self.tail(e),
                Stmt::Unit => {}
            }
        }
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

    fn jump(&mut self, label: &Option<String>, value: bool, is_continue: bool) {
        let inner: Vec<&Target> = self.breakables.iter().rev().map_while(|b| b.as_ref()).collect();
        let target = match label {
            Some(l) => inner.iter().find(|t| t.label.as_deref() == Some(l.as_str())).copied(),
            None => inner.first().copied().filter(|t| t.is_loop),
        };
        let fine = target.is_some_and(|t| (!is_continue || t.is_loop) && (!value || t.takes_value));
        if !fine {
            self.ok = false;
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
                    self.ok = false;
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
                self.cond(cond);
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
            Expr::ClosureBlock { params, body, .. } => {
                self.scopes.push(Vec::new());
                for (p, _) in params {
                    self.single(p);
                }
                self.breakables.push(None);
                self.block(body);
                self.breakables.pop();
                self.scopes.pop();
            }
            Expr::Return(Some(v)) if block_form(v) => self.tail(v),
            Expr::Break { label, value: Some(v) } if block_form(v) => {
                self.jump(label, true, false);
                self.tail(v);
            }
            Expr::Assign(a, v) | Expr::Compound(_, a, v) if block_form(v) => {
                self.mid(a);
                self.tail(v);
            }
            _ => self.mid(e),
        }
    }

    /// An expression in the middle of a line.
    fn mid(&mut self, e: &Expr) {
        if block_form(e) {
            self.ok = false;
            return;
        }
        match e {
            Expr::Lit(_) => {}
            Expr::Local(n) => {
                if !self.bound(n) {
                    self.ok = false;
                }
            }
            Expr::Path(segs) => {
                if segs.len() > 1 && self.bound(&segs[0].name) && segs[1].sep != Sep::Colons {
                    self.ok = false;
                }
            }
            Expr::Paren(x)
            | Expr::Unary(_, x)
            | Expr::Ref { expr: x, .. }
            | Expr::Cast(x, _)
            | Expr::Try(x)
            | Expr::Field(x, _)
            | Expr::TupleField(x, _) => self.mid(x),
            Expr::Binary(_, a, b)
            | Expr::Assign(a, b)
            | Expr::Compound(_, a, b)
            | Expr::Index(a, b)
            | Expr::Repeat(a, b)
            | Expr::AssertEq(a, b) => {
                self.mid(a);
                self.mid(b);
            }
            Expr::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    self.mid(x);
                }
            }
            Expr::Call(f, args) => {
                self.mid(f);
                for a in args {
                    self.mid(a);
                }
            }
            Expr::Method { recv, args, .. } => {
                self.mid(recv);
                for a in args {
                    self.mid(a);
                }
            }
            Expr::Closure { params, body, .. } => {
                self.scopes.push(Vec::new());
                for (p, _) in params {
                    self.single(p);
                }
                self.breakables.push(None);
                self.mid(body);
                self.breakables.pop();
                self.scopes.pop();
            }
            Expr::IfThen(c, a, b) => {
                self.scopes.push(Vec::new());
                self.cond(c);
                self.mid(a);
                self.scopes.pop();
                self.mid(b);
            }
            Expr::Break { label, value } => {
                self.jump(label, value.is_some(), false);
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
                for (name, v) in fields {
                    match v {
                        Some(v) => self.mid(v),
                        None => {
                            if !self.bound(name) {
                                self.ok = false;
                            }
                        }
                    }
                }
                if let Some(b) = base {
                    self.mid(b);
                }
            }
            Expr::Tuple(xs) | Expr::Array(xs) | Expr::Vec(xs) => {
                for x in xs {
                    self.mid(x);
                }
            }
            Expr::FString(f) | Expr::FormatCall(_, f) => {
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
                                self.ok = false;
                            }
                        }
                        Piece::Index(i, _) => {
                            if *i >= f.args.len() {
                                self.ok = false;
                            }
                        }
                        Piece::Name(n, _) => {
                            if !f.named.iter().any(|(m, _)| m == n) && !self.bound(n) {
                                self.ok = false;
                            }
                        }
                        Piece::Code(x, _) => {
                            if places && super::generate::index_like(x) {
                                self.ok = false;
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
            _ => self.ok = false,
        }
    }
}
