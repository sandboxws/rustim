//! Types, generics, bounds and where clauses.

use super::*;

const FN_TRAITS: &[&str] = &["Fn", "FnMut", "FnOnce", "AsyncFn", "AsyncFnMut", "AsyncFnOnce"];

impl Parser {
    /// A full type, including the `T?` and `T ! E` sugar.
    pub(super) fn ty(&mut self) -> PResult<Type> {
        let lhs = self.ty_opt()?;
        if self.at("!") {
            self.bump();
            let rhs = self.ty_opt()?;
            let span = lhs.span.to(rhs.span);
            return Ok(Type { kind: TypeKind::Result(Box::new(lhs), Box::new(rhs)), span });
        }
        Ok(lhs)
    }

    fn ty_opt(&mut self) -> PResult<Type> {
        let mut t = self.ty_prefix()?;
        let mut chain = self.chain();
        while self.at("?") {
            self.link(&mut chain)?;
            let end = self.bump().span;
            let span = t.span.to(end);
            t = Type { kind: TypeKind::Option(Box::new(t)), span };
        }
        Ok(t)
    }

    /// A type without the trailing `?` / `!` sugar. Used after `as`.
    pub(super) fn ty_prefix(&mut self) -> PResult<Type> {
        let _held = self.deeper()?;
        let start = self.span();
        let kind = match self.peek().clone() {
            Tok::Punct("&") => {
                self.bump();
                let lifetime = match self.peek() {
                    Tok::Ident(n) if self.is_lifetime(n) && !self.at_n(1, ".") && !self.at_n(1, "::") => {
                        let n = n.clone();
                        self.bump();
                        Some(n)
                    }
                    Tok::Ident(n) if n == "'_" => {
                        self.bump();
                        Some("_".to_string())
                    }
                    _ => None,
                };
                let mutable = self.eat_kw("mut");
                let inner = self.ty_prefix()?;
                TypeKind::Ref { lifetime, mutable, inner: Box::new(inner) }
            }
            Tok::Punct("*") => {
                self.bump();
                let mutable = if self.eat_kw("const") {
                    false
                } else {
                    self.expect_kw("mut")?;
                    true
                };
                TypeKind::Ptr { mutable, inner: Box::new(self.ty_prefix()?) }
            }
            Tok::Punct("[") => {
                self.bump();
                let elem = self.ty()?;
                if self.eat(";") {
                    let len = self.expr()?;
                    self.expect("]")?;
                    TypeKind::Array(Box::new(elem), Box::new(len))
                } else {
                    self.expect("]")?;
                    TypeKind::Slice(Box::new(elem))
                }
            }
            Tok::Punct("(") => {
                self.bump();
                if self.eat(")") {
                    TypeKind::Tuple(Vec::new())
                } else {
                    let first = self.ty()?;
                    if self.eat_kw("as") {
                        // (T as Trait).Name
                        let trait_ = self.path()?;
                        self.expect(")")?;
                        let mut rest = Vec::new();
                        while (self.at(".") || self.at("::")) && matches!(self.peek_at(1), Tok::Ident(_)) {
                            self.bump();
                            rest.push(self.path_segment()?);
                        }
                        TypeKind::Qualified { ty: Box::new(first), trait_, rest }
                    } else if self.eat(")") {
                        TypeKind::Paren(Box::new(first))
                    } else {
                        let mut items = vec![first];
                        while self.eat(",") {
                            if self.at(")") {
                                break;
                            }
                            items.push(self.ty()?);
                        }
                        self.expect(")")?;
                        TypeKind::Tuple(items)
                    }
                }
            }
            Tok::Punct("!") => {
                self.bump();
                TypeKind::Never
            }
            Tok::Ident(name) => match name.as_str() {
                "_" => {
                    self.bump();
                    TypeKind::Infer
                }
                "dyn" => {
                    self.bump();
                    TypeKind::Dyn(self.bounds()?)
                }
                "impl" => {
                    self.bump();
                    TypeKind::ImplTrait(self.bounds()?)
                }
                "fn" | "unsafe" | "extern" | "for" => {
                    // `for[a] fn(&a T) -> &a U`
                    let bound = self.at_kw("for");
                    let hrtb = if bound { self.hrtb()? } else { Vec::new() };
                    let mut qualifiers = String::new();
                    if bound {
                        let names: Vec<String> = hrtb.iter().map(|n| format!("'{n}")).collect();
                        qualifiers = format!("for<{}> ", names.join(", "));
                    }
                    // `unsafe` and then `extern`, once each, as Rust has them
                    // (A.5).
                    if self.eat_kw("unsafe") {
                        qualifiers.push_str("unsafe ");
                    }
                    if self.eat_kw("extern") {
                        qualifiers.push_str("extern ");
                        if let Tok::Str { raw, .. } = self.peek().clone() {
                            self.bump();
                            qualifiers.push_str(&raw);
                            qualifiers.push(' ');
                        }
                    }
                    if self.at_kw("unsafe") || self.at_kw("extern") {
                        return Err(Diag::new(
                            "a function pointer type takes `unsafe` and then `extern`, once each",
                            self.span(),
                        )
                        .with_help("write `unsafe extern \"C\" fn(...)`"));
                    }
                    let rest = (|| {
                        self.expect_kw("fn")?;
                        self.expect("(")?;
                        let mut params = Vec::new();
                        let mut variadic = false;
                        while !self.at(")") {
                            if self.eat("...") {
                                variadic = true;
                                break;
                            }
                            let meta = self.meta();
                            // `fn(width: u32, height: u32)`: a name says what
                            // the parameter is for.
                            let name = match self.peek().clone() {
                                Tok::Ident(n) if self.at_n(1, ":") => {
                                    self.bump();
                                    self.bump();
                                    Some(n)
                                }
                                _ => None,
                            };
                            params.push((meta, name, self.ty()?));
                            if !self.eat(",") {
                                break;
                            }
                        }
                        self.expect(")")?;
                        let ret = if self.eat("->") { Some(Box::new(self.ty_opt()?)) } else { None };
                        Ok((params, variadic, ret))
                    })();
                    if bound {
                        self.lifetimes.pop();
                    }
                    let (params, variadic, ret) = rest?;
                    TypeKind::FnPtr { qualifiers, params, variadic, ret }
                }
                _ => {
                    let path = self.path()?;
                    if matches!(self.peek(), Tok::MacroBang) {
                        self.bump();
                        match self.peek().clone() {
                            Tok::RawGroup(body) => {
                                self.bump();
                                TypeKind::Macro { path, body }
                            }
                            _ => {
                                return self.err(
                                    "a macro that stands for a type takes its tokens in braces, as in `Token! { , }`",
                                );
                            }
                        }
                    } else {
                        TypeKind::Path(path)
                    }
                }
            },
            _ => return self.err(format!("expected a type, found {}", self.describe())),
        };
        Ok(Type { kind, span: start.to(self.prev_span()) })
    }

    pub(super) fn path_type(&mut self) -> PResult<Type> {
        let start = self.span();
        let path = self.path()?;
        Ok(Type { kind: TypeKind::Path(path), span: start.to(self.prev_span()) })
    }

    pub(super) fn path(&mut self) -> PResult<Path> {
        let mut segments = vec![self.path_segment()?];
        while (self.at(".") || self.at("::")) && matches!(self.peek_at(1), Tok::Ident(_)) {
            self.bump();
            segments.push(self.path_segment()?);
        }
        Ok(Path { segments })
    }

    fn path_segment(&mut self) -> PResult<PathSeg> {
        let name = self.ident_any()?;
        if KEYWORDS.contains(&name.as_str()) {
            self.pos -= 1;
            return self.err(format!("expected a type, found `{name}`"));
        }
        let mut seg = PathSeg { name, args: Vec::new(), fn_sugar: None };
        if self.at("[") {
            seg.args = self.generic_args()?;
        } else if self.at("(") && FN_TRAITS.contains(&seg.name.as_str()) {
            self.bump();
            let mut params = Vec::new();
            while !self.at(")") {
                params.push(self.ty()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
            let ret = if self.eat("->") { Some(Box::new(self.ty()?)) } else { None };
            seg.fn_sugar = Some((params, ret));
        }
        Ok(seg)
    }

    /// `[T, a, Item = U, 3]` after a type or function name.
    /// `Item[u8] = T` among generic arguments: an associated type that has
    /// generic parameters of its own, bound to a type.
    fn generic_binding(&mut self) -> PResult<Option<GenericArg>> {
        let Tok::Ident(name) = self.peek().clone() else { return Ok(None) };
        if !self.at_n(1, "[") {
            return Ok(None);
        }
        let save = self.pos;
        self.bump();
        match self.generic_args() {
            Ok(args) if self.at("=") => {
                self.bump();
                Ok(Some(GenericArg::Binding(name, args, self.ty()?)))
            }
            _ => {
                self.pos = save;
                Ok(None)
            }
        }
    }

    pub(super) fn generic_args(&mut self) -> PResult<Vec<GenericArg>> {
        self.expect("[")?;
        let mut args = Vec::new();
        while !self.at("]") {
            let ends_arg = |p: &Parser| p.at_n(1, ",") || p.at_n(1, "]");
            if let Some(binding) = self.generic_binding()? {
                args.push(binding);
                if !self.eat(",") {
                    break;
                }
                continue;
            }
            let arg = match self.peek().clone() {
                Tok::Ident(n) if self.is_lifetime(&n) && ends_arg(self) => {
                    self.bump();
                    GenericArg::Lifetime(n)
                }
                // In a signature `_` can only be the anonymous lifetime, because
                // Rust never allows an inferred type there.
                Tok::Ident(n) if n == "_" && self.body_depth == 0 && ends_arg(self) => {
                    self.bump();
                    GenericArg::Lifetime(n)
                }
                // `'_` says so anywhere.
                Tok::Ident(n) if n == "'_" => {
                    self.bump();
                    GenericArg::Lifetime("_".to_string())
                }
                Tok::Ident(n) if self.at_n(1, "=") => {
                    self.bump();
                    self.bump();
                    GenericArg::Binding(n, Vec::new(), self.ty()?)
                }
                Tok::Ident(n) if self.at_n(1, ":") => {
                    self.bump();
                    self.bump();
                    GenericArg::Constraint(n, self.bounds()?)
                }
                Tok::Ident(n) if n == "true" || n == "false" => {
                    let span = self.bump().span;
                    GenericArg::Const(Expr { kind: ExprKind::Lit(n), span })
                }
                Tok::Num(_) | Tok::Char(_) | Tok::Str { .. } | Tok::Punct("-") => {
                    GenericArg::Const(self.unary()?)
                }
                Tok::Punct("{") => {
                    self.bump();
                    let e = self.expr()?;
                    self.expect("}")?;
                    GenericArg::Const(e)
                }
                _ => GenericArg::Type(self.ty()?),
            };
            args.push(arg);
            if !self.eat(",") {
                break;
            }
        }
        self.expect("]")?;
        Ok(args)
    }

    /// `[a, T: Bound, const N: usize]` after a declared name. Lifetimes are
    /// declared into the innermost lifetime scope, which the caller has pushed.
    pub(super) fn generic_params(&mut self) -> PResult<Vec<GenericParam>> {
        self.expect("[")?;
        let mut params = Vec::new();
        while !self.at("]") {
            if self.eat_kw("const") {
                let name = self.ident()?;
                self.expect(":")?;
                let ty = self.ty()?;
                let default = if self.eat("=") { Some(self.unary()?) } else { None };
                params.push(GenericParam::Const { name, ty, default });
            } else {
                let span = self.span();
                let name = self.ident()?;
                if is_capitalized(&name) {
                    let bounds = if self.eat(":") { self.bounds()? } else { Vec::new() };
                    let default = if self.eat("=") { Some(self.ty()?) } else { None };
                    params.push(GenericParam::Type { name, bounds, default });
                } else {
                    if PRIMITIVES.contains(&name.as_str()) {
                        return Err(Diag::new(
                            format!("`{name}` is a primitive type and cannot name a lifetime"),
                            span,
                        ));
                    }
                    self.declare_lifetime(&name);
                    let mut bounds = Vec::new();
                    if self.eat(":") {
                        loop {
                            bounds.push(self.ident_any()?);
                            if !self.eat("+") {
                                break;
                            }
                        }
                    }
                    params.push(GenericParam::Lifetime { name, bounds });
                }
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect("]")?;
        Ok(params)
    }

    /// `for[a, b]`: pushes a lifetime scope that the caller must pop.
    fn hrtb(&mut self) -> PResult<Vec<String>> {
        self.expect_kw("for")?;
        self.expect("[")?;
        let mut names = Vec::new();
        while !self.at("]") {
            names.push(self.ident()?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect("]")?;
        self.lifetimes.push(names.clone());
        Ok(names)
    }

    pub(super) fn bounds(&mut self) -> PResult<Vec<Bound>> {
        let mut bounds = vec![self.bound()?];
        while self.eat("+") {
            bounds.push(self.bound()?);
        }
        Ok(bounds)
    }

    fn bound(&mut self) -> PResult<Bound> {
        if self.eat("(") {
            let _held = self.deeper()?;
            let b = self.bound()?;
            self.expect(")")?;
            return Ok(b);
        }
        if self.eat("?") {
            return Ok(Bound::Trait { maybe: true, hrtb: Vec::new(), path: self.path_type()? });
        }
        if self.at_kw("use") && self.at_n(1, "[") {
            self.bump();
            self.bump();
            let mut names = Vec::new();
            while !self.at("]") {
                let name = self.ident_any()?;
                let lifetime = self.is_lifetime(&name);
                names.push((name, lifetime));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("]")?;
            return Ok(Bound::Use(names));
        }
        if self.at_kw("for") && self.at_n(1, "[") {
            let hrtb = self.hrtb()?;
            let path = self.path_type();
            self.lifetimes.pop();
            return Ok(Bound::Trait { maybe: false, hrtb, path: path? });
        }
        if let Tok::Ident(n) = self.peek().clone() {
            let is_path = self.at_n(1, ".") || self.at_n(1, "::") || self.at_n(1, "[");
            if self.is_lifetime(&n) && !is_path {
                self.bump();
                return Ok(Bound::Lifetime(n));
            }
            // A bound is never a type to infer: `_` is the anonymous lifetime.
            if n == "_" || n == "'_" {
                self.bump();
                return Ok(Bound::Lifetime("_".to_string()));
            }
        }
        Ok(Bound::Trait { maybe: false, hrtb: Vec::new(), path: self.path_type()? })
    }

    pub(super) fn where_clause(&mut self) -> PResult<Vec<WherePred>> {
        self.expect_kw("where")?;
        let mut preds = Vec::new();
        loop {
            let hrtb = if self.at_kw("for") && self.at_n(1, "[") { self.hrtb()? } else { Vec::new() };
            let pred = self.where_pred(hrtb.clone());
            if !hrtb.is_empty() {
                self.lifetimes.pop();
            }
            preds.push(pred?);
            if !self.eat(",") {
                break;
            }
            if matches!(self.peek(), Tok::Newline | Tok::Eof) || self.at("=") {
                break;
            }
        }
        Ok(preds)
    }

    fn where_pred(&mut self, hrtb: Vec<String>) -> PResult<WherePred> {
        let subject = match self.peek().clone() {
            Tok::Ident(n) if self.is_lifetime(&n) && self.at_n(1, ":") => {
                self.bump();
                WhereSubject::Lifetime(n)
            }
            _ => WhereSubject::Type(self.ty()?),
        };
        self.expect(":")?;
        let bounds = self.bounds()?;
        Ok(WherePred { hrtb, subject, bounds })
    }
}
