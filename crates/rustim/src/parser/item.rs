//! Items: functions, types, traits, impls, imports, modules and tests.

use super::*;

impl Parser {
    /// Doc comments and attributes in front of an item, field, variant or arm.
    pub(super) fn meta(&mut self) -> Vec<Meta> {
        let mut meta = Vec::new();
        loop {
            match self.peek().clone() {
                Tok::Doc { inner, text } => {
                    self.bump();
                    meta.push(Meta::Doc { inner, text });
                }
                Tok::Attr { inner, text } => {
                    self.bump();
                    meta.push(Meta::Attr { inner, text });
                }
                _ => return meta,
            }
        }
    }

    /// `pub`, `pub(crate)`, `pub(super)`, `pub(in path)`, or nothing.
    fn vis(&mut self) -> PResult<String> {
        if !self.eat_kw("pub") {
            return Ok(String::new());
        }
        let restricted = self.at("(")
            && (self.kw_at(1, "crate") || self.kw_at(1, "super") || self.kw_at(1, "self") || self.kw_at(1, "in"));
        if !restricted {
            return Ok("pub".into());
        }
        self.bump();
        let mut text = String::from("pub(");
        if self.eat_kw("in") {
            text.push_str("in ");
        }
        let mut first = true;
        while !self.at(")") {
            if self.eat(".") || self.eat("::") {
                continue;
            }
            if !first {
                text.push_str("::");
            }
            first = false;
            text.push_str(&self.ident_any()?);
        }
        self.expect(")")?;
        text.push(')');
        Ok(text)
    }

    pub(super) fn item(&mut self) -> PResult<Item> {
        let _held = self.deeper()?;
        let start = self.span();
        let meta = self.meta();
        let vis = self.vis()?;
        let kind = self.item_kind()?;
        Ok(Item { meta, vis, kind, span: start.to(self.prev_span()) })
    }

    /// `static [mut] NAME: Type [= value]`, after `safe` or `unsafe` in an
    /// `unsafe extern` block.
    fn static_item(&mut self, qualifiers: String) -> PResult<ItemKind> {
        self.expect_kw("static")?;
        let mutable = self.eat_kw("mut");
        let name = self.ident()?;
        self.expect(":")?;
        let ty = self.ty()?;
        let value = self.item_value()?;
        Ok(ItemKind::Static { qualifiers, mutable, name, ty, value })
    }

    /// `= value` of a `const` or `static`. It is a body, where `_` is a type
    /// to infer, as in `collect[Vec[_]]()`.
    fn item_value(&mut self) -> PResult<Option<Expr>> {
        if !self.eat("=") {
            return Ok(None);
        }
        self.body_depth += 1;
        let value = self.expr();
        self.body_depth -= 1;
        value.map(Some)
    }

    /// `const`, `async`, `unsafe`, `extern "C"` in front of `fn`, `impl` or `trait`.
    fn qualifiers(&mut self) -> String {
        let mut q = String::new();
        loop {
            if self.at_kw("const") && !matches!(self.peek_at(1), Tok::Ident(s) if s == "fn" || s == "async" || s == "unsafe" || s == "extern")
            {
                break;
            }
            if self.eat_kw("const") {
                q.push_str("const ");
            } else if self.eat_kw("async") {
                q.push_str("async ");
            } else if self.eat_kw("unsafe") {
                q.push_str("unsafe ");
            } else if self.eat_kw("extern") {
                q.push_str("extern ");
                if let Tok::Str { raw, .. } = self.peek().clone() {
                    self.bump();
                    q.push_str(&raw);
                    q.push(' ');
                }
            } else {
                break;
            }
        }
        q
    }

    fn item_kind(&mut self) -> PResult<ItemKind> {
        if let Tok::RawRust(text) = self.peek().clone() {
            self.bump();
            return Ok(ItemKind::RawRust(text));
        }
        let Tok::Ident(kw) = self.peek().clone() else {
            return self.err(format!("expected an item, found {}", self.describe()));
        };
        match kw.as_str() {
            "use" => {
                self.bump();
                Ok(ItemKind::Use(self.use_tree()?))
            }
            "mod" => {
                self.bump();
                let name = self.ident()?;
                let items = if self.at_block() {
                    self.bump();
                    self.bump();
                    let mut items = Vec::new();
                    while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
                        items.push(self.item()?);
                        self.end_stmt()?;
                    }
                    if matches!(self.peek(), Tok::Dedent) {
                        self.bump();
                    }
                    Some(items)
                } else {
                    None
                };
                Ok(ItemKind::Mod { name, items })
            }
            "struct" => Ok(ItemKind::Struct(self.struct_decl()?)),
            // `union` and `safe` are only keywords in these positions.
            "union" if self.at_union() => {
                let start_of_union = self.span();
                self.bump();
                self.lifetimes.push(Vec::new());
                let result = self.struct_rest();
                self.lifetimes.pop();
                let mut decl = result?;
                decl.union = true;
                if !matches!(&decl.fields, Fields::Named(fields) if !fields.is_empty()) {
                    return Err(Diag::new("a union needs named fields", start_of_union)
                        .with_help("write its fields on the lines below it, as for a struct"));
                }
                Ok(ItemKind::Struct(decl))
            }
            "safe" if self.kw_at(1, "fn") => {
                self.bump();
                Ok(ItemKind::Fn(self.fn_decl("safe ".into())?))
            }
            "extern" if self.kw_at(1, "crate") => {
                self.bump();
                self.bump();
                let name = self.ident_any()?;
                let alias = if self.eat_kw("as") { Some(self.ident_any()?) } else { None };
                Ok(ItemKind::ExternCrate { name, alias })
            }
            "enum" => Ok(ItemKind::Enum(self.enum_decl()?)),
            "trait" => Ok(ItemKind::Trait(self.trait_decl(String::new())?)),
            "impl" => Ok(ItemKind::Impl(self.impl_decl(String::new(), false)?)),
            "type" => self.type_alias(),
            "static" => self.static_item(String::new()),
            "safe" if self.kw_at(1, "static") => {
                self.bump();
                self.static_item("safe ".into())
            }
            "test" if matches!(self.peek_at(1), Tok::Str { .. }) => {
                // Rust runs the tests of a module, and none of a function's
                // body, or of a module written in one.
                if self.body_depth > 0 {
                    return Err(Diag::new("a test cannot be inside a function", self.span())
                        .with_help("Rust runs only the tests of a module: write it outside the function"));
                }
                self.bump();
                let string = self.bump();
                let Tok::Str { kind, raw } = string.tok else { unreachable!() };
                // A name is known before the program runs, and is text.
                if kind == crate::lexer::StrKind::Format || raw.starts_with(['b', 'c']) {
                    return Err(Diag::new("a test is named by a plain string", string.span)
                        .with_help("write `test \"what it checks\"`: an `f`, `b` or `c` string names no test"));
                }
                // What the string says: `r#"a"#` is named `a`, and
                // `"caf\u{e9}"` is named `café`.
                let hashes = raw.strip_prefix('r').map_or(0, |r| r.len() - r.trim_start_matches('#').len());
                let quoted = if raw.starts_with('r') { &raw[1 + hashes..raw.len() - hashes] } else { &raw[..] };
                let inside = quoted.strip_prefix('"').and_then(|q| q.strip_suffix('"')).unwrap_or(quoted);
                let name = if raw.starts_with('r') { inside.to_string() } else { string_value(inside) };
                self.body_depth += 1;
                let body = self.block();
                self.body_depth -= 1;
                Ok(ItemKind::Test { name, body: body? })
            }
            "const" | "fn" | "async" | "unsafe" | "extern" => {
                let q = self.qualifiers();
                if self.at_kw("fn") {
                    Ok(ItemKind::Fn(self.fn_decl(q)?))
                } else if self.at_kw("impl") {
                    Ok(ItemKind::Impl(self.impl_decl(q, false)?))
                } else if self.at_kw("trait") {
                    Ok(ItemKind::Trait(self.trait_decl(q)?))
                } else if q.contains("extern ") && self.at_block() {
                    // `unsafe extern "C"` followed by a block of declarations.
                    self.bump();
                    self.bump();
                    let mut items = Vec::new();
                    while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
                        items.push(self.item()?);
                        self.end_stmt()?;
                    }
                    if matches!(self.peek(), Tok::Dedent) {
                        self.bump();
                    }
                    Ok(ItemKind::Extern { header: q, items })
                } else if q == "unsafe " && self.at_kw("static") {
                    self.static_item(q)
                } else if q.is_empty() && self.eat_kw("const") {
                    let name = self.ident_any()?;
                    self.expect(":")?;
                    let ty = self.ty()?;
                    let value = self.item_value()?;
                    Ok(ItemKind::Const { name, ty, value })
                } else {
                    self.err(format!("expected `fn`, found {}", self.describe()))
                }
            }
            _ => {
                let start = self.span();
                let e = self.expr()?;
                if matches!(e.kind, ExprKind::MacroCall { .. }) {
                    Ok(ItemKind::Macro(e))
                } else {
                    Err(Diag::new("expected an item such as `fn`, `struct` or `use`", start)
                        .with_help("statements must be inside a function"))
                }
            }
        }
    }

    fn use_tree(&mut self) -> PResult<UseTree> {
        let mut segments = Vec::new();
        self.eat("::");
        loop {
            if self.eat("*") {
                return Ok(UseTree::Glob { segments });
            }
            if self.eat("{") {
                let _held = self.deeper()?;
                let mut children = Vec::new();
                while !self.at("}") {
                    children.push(self.use_tree()?);
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect("}")?;
                return Ok(UseTree::Group { segments, children });
            }
            segments.push(self.member_name()?);
            if !(self.eat(".") || self.eat("::")) {
                break;
            }
        }
        let alias = if self.eat_kw("as") { Some(self.ident_any()?) } else { None };
        Ok(UseTree::Path { segments, alias })
    }

    fn type_alias(&mut self) -> PResult<ItemKind> {
        self.expect_kw("type")?;
        let name = self.ident()?;
        self.lifetimes.push(Vec::new());
        let result = (|| -> PResult<ItemKind> {
            let mut generics = Generics::default();
            if self.at("[") {
                generics.params = self.generic_params()?;
            }
            let bounds = if self.eat(":") { self.bounds()? } else { Vec::new() };
            // A `where` may come before the `=` or after the type; Rust
            // wants it after, which is where it is written out.
            if self.at_kw("where") {
                generics.where_preds = self.where_clause()?;
            }
            let ty = if self.eat("=") { Some(self.ty()?) } else { None };
            if self.at_kw("where") {
                let after = self.where_clause()?;
                generics.where_preds.extend(after);
            }
            Ok(ItemKind::TypeAlias { name, generics, bounds, ty })
        })();
        self.lifetimes.pop();
        result
    }

    /// The name of an operator function: `fn +(...)`, `fn [](...)`,
    /// `fn not(...)`.
    fn operator_name(&mut self) -> PResult<Option<String>> {
        let name = match self.peek() {
            Tok::Punct("[") if self.at_n(1, "]") => {
                self.bump();
                "[]"
            }
            Tok::Ident(s) if s == "not" => "not",
            Tok::Punct("<" | ">" | "<=" | ">=" | "!=") => {
                return Err(Diag::new("a comparison cannot be defined as an operator function", self.span())
                    .with_help("`fn ==` defines `==` and `!=`; for ordering, derive or implement `PartialOrd`"));
            }
            Tok::Punct(p) if crate::resolve::OPERATOR_NAMES.contains(p) => p,
            _ => return Ok(None),
        };
        self.bump();
        Ok(Some(name.to_string()))
    }

    fn fn_decl(&mut self, qualifiers: String) -> PResult<FnDecl> {
        self.expect_kw("fn")?;
        let name = match self.operator_name()? {
            Some(name) => name,
            None => self.ident()?,
        };
        // Lifetimes, labels and the body depth belong to this function alone.
        self.lifetimes.push(Vec::new());
        let outer_labels = std::mem::take(&mut self.labels);
        let outer_depth = std::mem::replace(&mut self.body_depth, 0);
        let result = self.fn_rest(qualifiers, name);
        self.labels = outer_labels;
        self.body_depth = outer_depth;
        self.lifetimes.pop();
        result
    }

    fn fn_rest(&mut self, qualifiers: String, name: String) -> PResult<FnDecl> {
        let mut generics = Generics::default();
        if self.at("[") {
            generics.params = self.generic_params()?;
        }
        self.expect("(")?;
        let mut params = Vec::new();
        while !self.at(")") {
            params.push(self.param()?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        let ret = if self.eat("->") { Some(self.ty()?) } else { None };
        if self.at_kw("where") {
            generics.where_preds = self.where_clause()?;
        }
        self.body_depth = 1;
        let body = if self.eat("=") {
            Some(Self::single_expr_block(self.expr()?))
        } else if self.at_block() {
            Some(self.block()?)
        } else {
            None
        };
        Ok(FnDecl { qualifiers, name, generics, params, ret, body })
    }

    fn param(&mut self) -> PResult<Param> {
        let meta = self.meta();
        if self.eat("...") {
            return Ok(Param::Variadic);
        }
        let save = self.pos;
        // `&a self`, `&a mut self`: the borrow of `self` with its lifetime named.
        if self.at("&")
            && let Some(Tok::Ident(lifetime)) = self.toks.get(self.pos + 1).map(|t| t.tok.clone())
            && lifetime != "mut"
            && lifetime != "self"
        {
            let mutable = self.kw_at(2, "mut") && self.kw_at(3, "self");
            if mutable || self.kw_at(2, "self") {
                self.pos += if mutable { 4 } else { 3 };
                return Ok(Param::RefReceiver { lifetime, mutable });
            }
        }
        let own = self.at_kw("own") && (self.kw_at(1, "self") || self.kw_at(1, "mut"));
        if own {
            self.bump();
        }
        let mutable = self.at_kw("mut") && self.kw_at(1, "self");
        if mutable {
            self.bump();
        }
        if self.at_kw("self") {
            self.bump();
            let ty = if self.eat(":") { Some(self.ty()?) } else { None };
            return Ok(Param::Receiver { own, mutable, ty });
        }
        self.pos = save;
        let pat = self.pattern_no_alt()?;
        self.expect(":")?;
        let ty = self.ty()?;
        Ok(Param::Typed { meta, pat, ty })
    }

    /// The header shared by `struct` and `enum`: `Name[generics]`.
    fn type_header(&mut self) -> PResult<(String, Generics)> {
        let name = self.ident()?;
        let mut generics = Generics::default();
        if self.at("[") {
            generics.params = self.generic_params()?;
        }
        Ok((name, generics))
    }

    /// The `derive` header clause was removed: derives are ordinary attributes.
    fn reject_derive_clause(&self) -> PResult<()> {
        if self.at_kw("derive") {
            return Err(Diag::new("derives are written as an attribute", self.span())
                .with_help("put `@derive(Debug, Clone)` on the line above the type"));
        }
        Ok(())
    }

    /// A member of a type body: a function, constant, type, nested impl,
    /// macro call or `rust` block, which go to the type's impl.
    fn at_member_start(&self) -> bool {
        matches!(self.peek(), Tok::Ident(s) if matches!(s.as_str(), "fn" | "async" | "unsafe" | "extern" | "type" | "impl" | "const"))
            || matches!(self.peek(), Tok::RawRust(_))
            || self.at_macro_call()
    }

    /// Whether a macro's path and its `!` come next: `forward!`, or
    /// `lazy_static.lazy_static!`, which no field or variant starts like.
    fn at_macro_call(&self) -> bool {
        let mut n = 0;
        while matches!(self.peek_at(n), Tok::Ident(_)) {
            if matches!(self.peek_at(n + 1), Tok::MacroBang) {
                return true;
            }
            if !self.at_n(n + 1, ".") {
                return false;
            }
            n += 2;
        }
        false
    }

    /// A method, constant, type alias or nested `impl Trait` inside a type body.
    fn member(&mut self, meta: Vec<Meta>, vis: String, start: Span) -> PResult<Member> {
        if self.at_kw("impl") || (self.at_kw("unsafe") && self.kw_at(1, "impl")) {
            // A nested impl carries its doc comments, but has nowhere to
            // carry attributes or visibility: they are rejected rather than
            // dropped.
            if !vis.is_empty() || meta.iter().any(|m| matches!(m, Meta::Attr { .. })) {
                return Err(Diag::new("a nested `impl` cannot have attributes or `pub`", start)
                    .with_help("write a top-level `impl Trait for Type` block instead"));
            }
            let q = self.qualifiers();
            let mut imp = self.impl_decl(q, true)?;
            imp.docs = meta;
            imp.span = start.to(self.prev_span());
            return Ok(Member::TraitImpl(imp));
        }
        let kind = self.item_kind()?;
        Ok(Member::Item(Item { meta, vis, kind, span: start.to(self.prev_span()) }))
    }

    fn tuple_fields(&mut self) -> PResult<Vec<Field>> {
        self.expect("(")?;
        let mut fields = Vec::new();
        while !self.at(")") {
            let start = self.span();
            let meta = self.meta();
            let vis = self.vis()?;
            let ty = self.ty()?;
            fields.push(Field { meta, vis, name: None, ty, span: start.to(self.prev_span()) });
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(fields)
    }

    fn braced_fields(&mut self) -> PResult<Vec<Field>> {
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.at("}") {
            let start = self.span();
            let meta = self.meta();
            let vis = self.vis()?;
            let name = self.ident()?;
            self.expect(":")?;
            let ty = self.ty()?;
            fields.push(Field { meta, vis, name: Some(name), ty, span: start.to(self.prev_span()) });
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(fields)
    }

    fn struct_decl(&mut self) -> PResult<StructDecl> {
        self.expect_kw("struct")?;
        self.lifetimes.push(Vec::new());
        let result = self.struct_rest();
        self.lifetimes.pop();
        result
    }

    fn struct_rest(&mut self) -> PResult<StructDecl> {
        let (name, mut generics) = self.type_header()?;
        let mut fields = if self.at("(") { Fields::Tuple(self.tuple_fields()?) } else { Fields::Unit };
        self.reject_derive_clause()?;
        if self.at_kw("where") {
            generics.where_preds = self.where_clause()?;
        }
        // `struct Empty {}` has braces and no fields, which is not the
        // same type as `struct Empty`.
        if matches!(fields, Fields::Unit) && self.at("{") && self.at_n(1, "}") {
            self.bump();
            self.bump();
            fields = Fields::Named(Vec::new());
        }
        let mut named = Vec::new();
        let mut members = Vec::new();
        if self.at_block() {
            self.bump();
            self.bump();
            while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
                let start = self.span();
                let meta = self.meta();
                let vis = self.vis()?;
                if self.at_member_start() {
                    members.push(self.member(meta, vis, start)?);
                } else {
                    if !members.is_empty() {
                        return self.err("fields must come before methods");
                    }
                    let fname = self.ident()?;
                    self.expect(":")?;
                    let ty = self.ty()?;
                    named.push(Field { meta, vis, name: Some(fname), ty, span: start.to(self.prev_span()) });
                }
                self.end_stmt()?;
            }
            if matches!(self.peek(), Tok::Dedent) {
                self.bump();
            }
        }
        if !named.is_empty() {
            if matches!(fields, Fields::Tuple(_)) {
                return self.err("a tuple struct cannot also have named fields");
            }
            if matches!(fields, Fields::Named(_)) {
                return self.err("a struct written with `{}` has no fields");
            }
            fields = Fields::Named(named);
        }
        Ok(StructDecl { union: false, name, generics, fields, members })
    }

    fn enum_decl(&mut self) -> PResult<EnumDecl> {
        self.expect_kw("enum")?;
        self.lifetimes.push(Vec::new());
        let result = self.enum_rest();
        self.lifetimes.pop();
        result
    }

    fn enum_rest(&mut self) -> PResult<EnumDecl> {
        let (name, mut generics) = self.type_header()?;
        self.reject_derive_clause()?;
        if self.at_kw("where") {
            generics.where_preds = self.where_clause()?;
        }
        let mut variants = Vec::new();
        let mut members = Vec::new();
        if self.at_block() {
            self.bump();
            self.bump();
            while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
                let start = self.span();
                let meta = self.meta();
                let vis = self.vis()?;
                if self.at_member_start() {
                    members.push(self.member(meta, vis, start)?);
                } else {
                    if !members.is_empty() {
                        return self.err("variants must come before methods");
                    }
                    let vname = self.ident()?;
                    let fields = if self.at("(") {
                        Fields::Tuple(self.tuple_fields()?)
                    } else if self.at("{") {
                        Fields::Named(self.braced_fields()?)
                    } else {
                        Fields::Unit
                    };
                    let discriminant = if self.eat("=") { Some(self.expr()?) } else { None };
                    variants.push(Variant { meta, name: vname, fields, discriminant, span: start.to(self.prev_span()) });
                }
                self.end_stmt()?;
            }
            if matches!(self.peek(), Tok::Dedent) {
                self.bump();
            }
        }
        Ok(EnumDecl { name, generics, variants, members })
    }

    /// The indented body of a trait or impl: a list of items.
    fn item_block(&mut self) -> PResult<Vec<Item>> {
        let mut items = Vec::new();
        if self.at_block() {
            self.bump();
            self.bump();
            while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
                items.push(self.item()?);
                self.end_stmt()?;
            }
            if matches!(self.peek(), Tok::Dedent) {
                self.bump();
            }
        }
        Ok(items)
    }

    fn trait_decl(&mut self, qualifiers: String) -> PResult<TraitDecl> {
        self.expect_kw("trait")?;
        self.lifetimes.push(Vec::new());
        let result = (|| -> PResult<TraitDecl> {
            let (name, mut generics) = self.type_header()?;
            let supertraits = if self.eat(":") { self.bounds()? } else { Vec::new() };
            let target = if self.eat_kw("for") { Some(self.ty()?) } else { None };
            if self.at_kw("where") {
                generics.where_preds = self.where_clause()?;
            }
            let items = self.item_block()?;
            if target.is_some() {
                // An extension trait is implemented on the spot, so every
                // member is a function with a body.
                for item in &items {
                    match &item.kind {
                        ItemKind::Fn(f) if f.body.is_some() => {}
                        ItemKind::Fn(f) => {
                            return Err(Diag::new(
                                format!("`{}` needs a body: `trait {name} for ...` also implements the trait", f.name),
                                item.span,
                            )
                            .with_help("give the function a body, or declare a plain `trait` and implement it separately"));
                        }
                        _ => {
                            return Err(Diag::new(
                                "a `trait ... for ...` holds only functions",
                                item.span,
                            )
                            .with_help("for associated types or constants, declare a plain `trait` and implement it separately"));
                        }
                    }
                }
            }
            Ok(TraitDecl { qualifiers, name, generics, supertraits, target, items })
        })();
        self.lifetimes.pop();
        result
    }

    /// `impl[G] Type`, `impl[G] Trait for Type`, or, when `nested`, `impl[G] Trait`
    /// inside a type body.
    fn impl_decl(&mut self, qualifiers: String, nested: bool) -> PResult<ImplDecl> {
        let start = self.span();
        self.expect_kw("impl")?;
        self.lifetimes.push(Vec::new());
        let result = (|| -> PResult<ImplDecl> {
            let mut generics = Generics::default();
            if self.at("[") {
                generics.params = self.generic_params()?;
            }
            let first = self.ty()?;
            let (trait_, self_ty) = if nested {
                (Some(first), None)
            } else if self.eat_kw("for") {
                (Some(first), Some(self.ty()?))
            } else {
                (None, Some(first))
            };
            if self.at_kw("where") {
                generics.where_preds = self.where_clause()?;
            }
            let items = self.item_block()?;
            Ok(ImplDecl { qualifiers, generics, trait_, self_ty, items, docs: Vec::new(), span: start.to(self.prev_span()) })
        })();
        self.lifetimes.pop();
        result
    }
}

/// What the inside of a string literal says, its escapes read as Rust reads
/// them: `\n`, `\t`, `\x41`, `\u{e9}`, and a `\` that ends a line, which
/// takes the spaces of the next with it.
fn string_value(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.extend(u8::from_str_radix(&hex, 16).ok().map(char::from));
            }
            Some('u') if chars.next_if_eq(&'{').is_some() => {
                let hex: String = chars.by_ref().take_while(|&c| c != '}').filter(|&c| c != '_').collect();
                out.extend(u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32));
            }
            Some('\n') => {
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}
