//! Expressions and statements.

use super::*;

const ASSIGN_OPS: &[&str] =
    &["=", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|=", "<<=", ">>="];

/// Would this type, written as a generic argument, be mistaken for an index
/// expression? Lowercase names look like variables, so they do not count as types.
fn type_like(t: &Type) -> bool {
    match &t.kind {
        TypeKind::Path(p) => {
            let first = &p.segments[0];
            let last = p.segments.last().unwrap();
            is_type_name(&first.name) || first.name == "Self" || (p.segments.len() > 1 && is_type_name(&last.name))
        }
        TypeKind::Ref { inner, .. } | TypeKind::Ptr { inner, .. } => type_like(inner),
        TypeKind::Slice(inner) | TypeKind::Paren(inner) | TypeKind::Array(inner, _) => type_like(inner),
        TypeKind::Tuple(items) => items.iter().all(type_like),
        _ => true,
    }
}

fn arg_type_like(a: &GenericArg) -> bool {
    match a {
        GenericArg::Type(t) => type_like(t),
        GenericArg::Const(_) => false,
        GenericArg::Lifetime(_) | GenericArg::Binding(..) | GenericArg::Constraint(..) => true,
    }
}

/// The final name of a path-like expression, if it has no generic arguments yet.
fn last_segment(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(n) => Some(n),
        ExprKind::Field { name, .. } | ExprKind::PathSeg { name, .. } => Some(name),
        _ => None,
    }
}

fn is_path_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Ident(_) => true,
        ExprKind::Field { base, .. } | ExprKind::PathSeg { base, .. } | ExprKind::Generic { base, .. } => {
            is_path_like(base)
        }
        _ => false,
    }
}

/// Can `Name { ... }` after this expression be a struct literal?
fn is_struct_path(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Generic { base, .. } => is_struct_path(base),
        _ => is_path_like(e) && last_segment(e).map(|n| is_capitalized(n) && !is_all_caps(n)).unwrap_or(false),
    }
}

impl Parser {
    fn mk(&self, kind: ExprKind, start: Span) -> Expr {
        Expr { kind, span: start.to(self.prev_span()) }
    }

    /// True right after an indented block. An expression that ends in a block
    /// (`if`, `match`, a loop, a block-bodied closure) is complete: whatever
    /// follows on the next line is a new statement, even if it starts with an
    /// operator such as `*` or `-`.
    fn after_block(&self) -> bool {
        self.pos > 0 && matches!(self.toks[self.pos - 1].tok, Tok::Dedent)
    }

    fn can_start_expr(&self) -> bool {
        match self.peek() {
            Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof => false,
            Tok::Punct(p) => !matches!(*p, ")" | "]" | "}" | "," | ";" | "=>" | "->" | "=" | ":"),
            Tok::Ident(s) => !matches!(s.as_str(), "then" | "else"),
            _ => true,
        }
    }

    // ---- statements ----------------------------------------------------

    fn at_item_keyword(&self) -> bool {
        match self.peek() {
            Tok::Ident(s) => match s.as_str() {
                "fn" | "struct" | "enum" | "trait" | "impl" | "use" | "mod" | "type" | "static"
                | "pub" | "const" => true,
                "unsafe" | "async" => {
                    self.kw_at(1, "fn") || self.kw_at(1, "impl") || self.kw_at(1, "trait")
                        || (self.kw_at(1, "unsafe") && self.kw_at(2, "fn"))
                }
                "extern" => true,
                _ => false,
            },
            _ => false,
        }
    }

    pub(super) fn stmt(&mut self) -> PResult<Stmt> {
        let start = self.span();
        // Attributes may sit above an item or above a plain statement.
        let mut attrs = Vec::new();
        if matches!(self.peek(), Tok::Doc { .. } | Tok::Attr { .. }) {
            let save = self.pos;
            attrs = self.meta();
            if self.at_item_keyword() || matches!(self.peek(), Tok::RawRust(_)) {
                self.pos = save;
                attrs = Vec::new();
            }
        }
        let kind = match self.peek().clone() {
            Tok::RawRust(_) | Tok::Doc { .. } | Tok::Attr { .. } => StmtKind::Item(Box::new(self.item()?)),
            Tok::Ident(s) if s == "let" => self.let_stmt()?,
            Tok::Ident(_) if self.at_item_keyword() => StmtKind::Item(Box::new(self.item()?)),
            Tok::Ident(label)
                if self.at_n(1, ":")
                    && (self.kw_at(2, "loop") || self.kw_at(2, "while") || self.kw_at(2, "for") || self.kw_at(2, "do")) =>
            {
                self.bump();
                self.bump();
                StmtKind::Expr(self.loop_expr(Some(label))?)
            }
            _ => StmtKind::Expr(self.expr()?),
        };
        Ok(Stmt { attrs, kind, span: start.to(self.prev_span()) })
    }

    fn let_stmt(&mut self) -> PResult<StmtKind> {
        self.expect_kw("let")?;
        let pat = self.pattern_no_alt()?;
        let ty = if self.eat(":") { Some(self.ty()?) } else { None };
        let init = if self.eat("=") { Some(self.expr()?) } else { None };
        let else_ = if init.is_some() && self.at_kw("else") {
            self.bump();
            Some(self.block()?)
        } else {
            None
        };
        Ok(StmtKind::Let { pat, ty, init, else_ })
    }

    // ---- expressions ---------------------------------------------------

    pub(super) fn expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        let lhs = self.range()?;
        let op: Option<&'static str> = match self.peek() {
            Tok::Punct(p) if !self.after_block() => ASSIGN_OPS.iter().copied().find(|o| o == p),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            let rhs = self.expr()?;
            return Ok(self.mk(ExprKind::Assign { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }, start));
        }
        Ok(lhs)
    }

    fn range(&mut self) -> PResult<Expr> {
        let start = self.span();
        if self.at("..") || self.at("..=") {
            let inclusive = self.at("..=");
            self.bump();
            let hi = if self.can_start_expr() { Some(Box::new(self.binary(0)?)) } else { None };
            return Ok(self.mk(ExprKind::Range { lo: None, hi, inclusive }, start));
        }
        let lhs = self.binary(0)?;
        if !self.after_block() && (self.at("..") || self.at("..=")) {
            let inclusive = self.at("..=");
            self.bump();
            let hi = if self.can_start_expr() { Some(Box::new(self.binary(0)?)) } else { None };
            return Ok(self.mk(ExprKind::Range { lo: Some(Box::new(lhs)), hi, inclusive }, start));
        }
        Ok(lhs)
    }

    /// Binary operators by precedence climbing. Levels, loosest first:
    /// `or`, `and`, comparisons, `|`, `^`, `&`, shifts, `+ -`, `* / %`, `as`.
    pub(super) fn binary(&mut self, min: u8) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.unary()?;
        loop {
            if self.after_block() {
                break;
            }
            let (op, prec): (&'static str, u8) = match self.peek() {
                Tok::Ident(s) if s == "or" => ("||", 1),
                Tok::Ident(s) if s == "and" => ("&&", 2),
                Tok::Ident(s) if s == "as" => ("as", 11),
                Tok::Punct(p) => match *p {
                    "==" | "!=" | "<" | "<=" | ">" | ">=" => (*p, 4),
                    "|" => (*p, 5),
                    "^" => (*p, 6),
                    "&" => (*p, 7),
                    "<<" | ">>" => (*p, 8),
                    "+" | "-" => (*p, 9),
                    "*" | "/" | "%" => (*p, 10),
                    _ => break,
                },
                _ => break,
            };
            if prec < min {
                break;
            }
            self.bump();
            if op == "as" {
                let ty = self.ty_prefix()?;
                lhs = self.mk(ExprKind::Cast { expr: Box::new(lhs), ty }, start);
                continue;
            }
            let rhs = self.binary(prec + 1)?;
            lhs = self.mk(ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }, start);
        }
        Ok(lhs)
    }

    pub(super) fn unary(&mut self) -> PResult<Expr> {
        let start = self.span();
        match self.peek() {
            Tok::Punct("-") => {
                self.bump();
                let e = self.unary()?;
                Ok(self.mk(ExprKind::Unary { op: "-", expr: Box::new(e) }, start))
            }
            Tok::Punct("*") => {
                self.bump();
                let e = self.unary()?;
                Ok(self.mk(ExprKind::Unary { op: "*", expr: Box::new(e) }, start))
            }
            Tok::Punct("&") => {
                self.bump();
                // `&raw const x` and `&raw mut x` make raw pointers.
                if self.at_kw("raw") && (self.kw_at(1, "const") || self.kw_at(1, "mut")) {
                    self.bump();
                    let op = if self.eat_kw("mut") { "&raw mut " } else { "&raw const " };
                    self.eat_kw("const");
                    let e = self.unary()?;
                    return Ok(self.mk(ExprKind::Unary { op, expr: Box::new(e) }, start));
                }
                let mutable = self.eat_kw("mut");
                let e = self.unary()?;
                Ok(self.mk(ExprKind::Ref { mutable, expr: Box::new(e) }, start))
            }
            Tok::Ident(s) if s == "not" => {
                // `not` binds looser than comparisons: `not a == b` is `not (a == b)`.
                self.bump();
                let e = self.binary(4)?;
                Ok(self.mk(ExprKind::Not(Box::new(e)), start))
            }
            _ => self.postfix(),
        }
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut e = self.primary()?;
        loop {
            if self.after_block() {
                break;
            }
            match self.peek().clone() {
                Tok::Punct(".") => {
                    self.bump();
                    match self.peek().clone() {
                        Tok::Ident(n) if n == "await" => {
                            self.bump();
                            e = self.mk(ExprKind::Await(Box::new(e)), start);
                        }
                        Tok::Ident(name) => {
                            self.bump();
                            e = self.mk(ExprKind::Field { base: Box::new(e), name }, start);
                        }
                        Tok::Num(name) => {
                            self.bump();
                            e = self.mk(ExprKind::Field { base: Box::new(e), name }, start);
                        }
                        _ => return self.err(format!("expected a name after `.`, found {}", self.describe())),
                    }
                }
                Tok::Punct("::") => {
                    self.bump();
                    if self.at("[") {
                        let args = self.generic_args()?;
                        e = self.mk(ExprKind::Generic { base: Box::new(e), args }, start);
                    } else {
                        let name = self.ident_any()?;
                        e = self.mk(ExprKind::PathSeg { base: Box::new(e), name }, start);
                    }
                }
                Tok::Punct("(") => {
                    self.bump();
                    let mut args = Vec::new();
                    let mut semi = false;
                    while !self.at(")") {
                        args.push(self.expr()?);
                        if self.eat(";") {
                            semi = true;
                            continue;
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect(")")?;
                    e = self.mk(ExprKind::Call { callee: Box::new(e), args, semi }, start);
                }
                Tok::Punct("[") => {
                    if let Some(args) = self.try_generic_args(&e)? {
                        e = self.mk(ExprKind::Generic { base: Box::new(e), args }, start);
                        continue;
                    }
                    self.bump();
                    let index = self.expr()?;
                    self.expect("]")?;
                    e = self.mk(ExprKind::Index { base: Box::new(e), index: Box::new(index) }, start);
                }
                Tok::Punct("?") => {
                    self.bump();
                    e = self.mk(ExprKind::Try(Box::new(e)), start);
                }
                Tok::Punct("{") if is_struct_path(&e) => {
                    e = self.struct_literal(e, start)?;
                }
                Tok::MacroBang if is_path_like(&e) => {
                    self.bump();
                    let body = self.macro_body()?;
                    e = self.mk(ExprKind::MacroCall { path: Box::new(e), body }, start);
                }
                _ => break,
            }
        }
        Ok(e)
    }

    /// Decide whether `base[...]` is a list of generic arguments.
    ///
    /// - After a type name (`Vec[u8]`) it always is.
    /// - After a lowercase name it is only when the contents are types and a
    ///   call follows: `parse[i32](...)`. Otherwise it is indexing.
    fn try_generic_args(&mut self, base: &Expr) -> PResult<Option<Vec<GenericArg>>> {
        let Some(name) = last_segment(base) else { return Ok(None) };
        if !is_path_like(base) && !matches!(base.kind, ExprKind::Field { .. }) {
            return Ok(None);
        }
        if is_type_name(name) || name == "Self" {
            return Ok(Some(self.generic_args()?));
        }
        if is_all_caps(name) {
            return Ok(None);
        }
        let save = self.pos;
        if let Ok(args) = self.generic_args()
            && self.at("(") && args.iter().all(arg_type_like) {
                return Ok(Some(args));
            }
        self.pos = save;
        Ok(None)
    }

    fn struct_literal(&mut self, path: Expr, start: Span) -> PResult<Expr> {
        self.expect("{")?;
        let mut fields = Vec::new();
        let mut base = None;
        let mut rest = false;
        while !self.at("}") {
            if self.eat("..") {
                if self.at("}") {
                    rest = true;
                } else {
                    base = Some(Box::new(self.expr()?));
                }
                break;
            }
            let name = match self.peek().clone() {
                Tok::Num(n) => {
                    self.bump();
                    n
                }
                _ => self.ident()?,
            };
            let value = if self.eat(":") { Some(self.expr()?) } else { None };
            fields.push((name, value));
            // A field whose value ended with an indented block needs no comma.
            if !self.eat(",") && !self.after_block() {
                break;
            }
        }
        self.expect("}")?;
        Ok(self.mk(ExprKind::StructLit { path: Box::new(path), fields, base, rest }, start))
    }

    fn macro_body(&mut self) -> PResult<MacroBody> {
        match self.peek().clone() {
            Tok::RawGroup(text) => {
                self.bump();
                Ok(MacroBody::Raw(text))
            }
            Tok::Punct(open @ ("(" | "[")) => {
                self.bump();
                let close = if open == "(" { ")" } else { "]" };
                let mut args = Vec::new();
                let mut seps = Vec::new();
                while !self.at(close) {
                    let arg = self.expr().map_err(|d| {
                        d.with_help("macro arguments that are not expressions need the raw form: `name! { ... }`")
                    })?;
                    args.push(arg);
                    if self.eat(",") {
                        seps.push(',');
                    } else if self.eat(";") {
                        seps.push(';');
                    } else {
                        break;
                    }
                }
                self.expect(close)?;
                Ok(MacroBody::Args { open: open.chars().next().unwrap(), args, seps })
            }
            _ => self.err("expected macro arguments"),
        }
    }

    /// Is the `(` at the cursor the start of closure parameters, as in `(a, b) => ...`?
    fn paren_is_closure(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth -= 1;
                    if depth == 0 {
                        return match self.toks.get(i + 1).map(|t| &t.tok) {
                            Some(Tok::Punct("=>")) => true,
                            // `(x: u8) -> u8 => body`: a return type, then the arrow.
                            Some(Tok::Punct("->")) if !self.in_guard => self.arrow_follows(i + 2),
                            _ => false,
                        };
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// Whether a `=>` comes before the end of the line, starting at token `i`
    /// and staying outside any brackets.
    fn arrow_follows(&self, mut i: usize) -> bool {
        let mut depth = 0usize;
        while let Some(t) = self.toks.get(i) {
            match &t.tok {
                Tok::Punct("=>") if depth == 0 => return true,
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") if depth == 0 => return false,
                Tok::Punct(")" | "]" | "}") => depth -= 1,
                Tok::Punct("," | "=") if depth == 0 => return false,
                Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn closure(&mut self, prefix: String) -> PResult<Expr> {
        let start = self.span();
        let mut params = Vec::new();
        if self.eat("(") {
            while !self.at(")") {
                let pat = self.pattern_no_alt()?;
                let ty = if self.eat(":") { Some(self.ty()?) } else { None };
                params.push((pat, ty));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
        } else {
            params.push((self.pattern_no_alt()?, None));
        }
        let ret = if self.eat("->") { Some(self.ty()?) } else { None };
        self.expect("=>")?;
        let body = if self.at_block() {
            let b_start = self.span();
            let block = self.block()?;
            self.mk(ExprKind::Block { prefix: "", block }, b_start)
        } else {
            self.expr()?
        };
        Ok(self.mk(ExprKind::Closure { prefix, params, ret, body: Box::new(body) }, start))
    }

    fn block_or_expr(&mut self, prefix: &'static str, start: Span) -> PResult<Expr> {
        let block = if self.at_block() {
            self.block()?
        } else {
            Self::single_expr_block(self.expr()?)
        };
        Ok(self.mk(ExprKind::Block { prefix, block }, start))
    }

    fn primary(&mut self) -> PResult<Expr> {
        let start = self.span();
        match self.peek().clone() {
            Tok::Num(s) | Tok::Char(s) => {
                self.bump();
                Ok(self.mk(ExprKind::Lit(s), start))
            }
            Tok::Str { kind, raw } => {
                self.bump();
                Ok(self.mk(ExprKind::Str { kind, raw }, start))
            }
            Tok::Punct("(") => {
                if self.paren_is_closure() {
                    return self.closure(String::new());
                }
                self.bump();
                if self.eat(")") {
                    return Ok(self.mk(ExprKind::Tuple(Vec::new()), start));
                }
                let first = self.expr()?;
                if self.eat(")") {
                    return Ok(self.mk(ExprKind::Paren(Box::new(first)), start));
                }
                let mut items = vec![first];
                while self.eat(",") {
                    if self.at(")") {
                        break;
                    }
                    items.push(self.expr()?);
                }
                self.expect(")")?;
                Ok(self.mk(ExprKind::Tuple(items), start))
            }
            Tok::Punct("[") => {
                self.bump();
                if self.eat("]") {
                    return Ok(self.mk(ExprKind::Array(Vec::new()), start));
                }
                let first = self.expr()?;
                if self.eat(";") {
                    let len = self.expr()?;
                    self.expect("]")?;
                    return Ok(self.mk(ExprKind::ArrayRepeat(Box::new(first), Box::new(len)), start));
                }
                let mut items = vec![first];
                while self.eat(",") {
                    if self.at("]") {
                        break;
                    }
                    items.push(self.expr()?);
                }
                self.expect("]")?;
                Ok(self.mk(ExprKind::Array(items), start))
            }
            // `outer: loop` used as a value, as in `let found = outer: loop`.
            Tok::Ident(label)
                if self.at_n(1, ":")
                    && !KEYWORDS.contains(&label.as_str())
                    && (self.kw_at(2, "loop") || self.kw_at(2, "while") || self.kw_at(2, "for") || self.kw_at(2, "do")) =>
            {
                self.bump();
                self.bump();
                self.loop_expr(Some(label))
            }
            Tok::Ident(name) => self.keyword_or_ident(name, start),
            _ => self.err(format!("expected an expression, found {}", self.describe())),
        }
    }

    fn keyword_or_ident(&mut self, name: String, start: Span) -> PResult<Expr> {
        match name.as_str() {
            "if" => self.if_expr(),
            "match" => self.match_expr(),
            "while" | "loop" | "for" => self.loop_expr(None),
            "return" => {
                self.bump();
                let value = if self.can_start_expr() { Some(Box::new(self.expr()?)) } else { None };
                Ok(self.mk(ExprKind::Return(value), start))
            }
            "break" => {
                self.bump();
                let label = self.loop_label();
                let value = if self.can_start_expr() { Some(Box::new(self.expr()?)) } else { None };
                Ok(self.mk(ExprKind::Break { label, value }, start))
            }
            "continue" => {
                self.bump();
                let label = self.loop_label();
                Ok(self.mk(ExprKind::Continue { label }, start))
            }
            "unsafe" => {
                self.bump();
                self.block_or_expr("unsafe ", start)
            }
            // `const expr`: evaluated at compile time, Rust's `const { ... }`.
            "const" => {
                self.bump();
                self.block_or_expr("const ", start)
            }
            // A plain scope: Rust's bare `{ ... }` block.
            "do" => {
                self.bump();
                if !self.at_block() {
                    return self.err(format!("expected an indented block after `do`, found {}", self.describe()));
                }
                let block = self.block()?;
                Ok(self.mk(ExprKind::Block { prefix: "", block }, start))
            }
            "async" => {
                self.bump();
                let moving = self.eat_kw("move");
                let closure_next = self.at_n(1, "=>") || (self.at("(") && self.paren_is_closure());
                if closure_next {
                    return self.closure(if moving { "async move ".into() } else { "async ".into() });
                }
                self.block_or_expr(if moving { "async move " } else { "async " }, start)
            }
            "move" => {
                self.bump();
                self.closure("move ".into())
            }
            "true" | "false" => {
                self.bump();
                Ok(self.mk(ExprKind::Lit(name), start))
            }
            "let" => {
                self.bump();
                let pat = self.pattern()?;
                self.expect("=")?;
                let expr = self.binary(3)?;
                Ok(self.mk(ExprKind::Let { pat, expr: Box::new(expr) }, start))
            }
            "matches" if self.at_n(1, "(") => {
                self.bump();
                self.bump();
                let expr = self.expr()?;
                self.expect(",")?;
                let pat = self.pattern()?;
                let guard = if self.eat_kw("if") { Some(Box::new(self.expr()?)) } else { None };
                self.eat(",");
                self.expect(")")?;
                Ok(self.mk(ExprKind::Matches { expr: Box::new(expr), pat, guard }, start))
            }
            _ if self.at_n(1, "=>") => self.closure(String::new()),
            "self" | "Self" | "crate" | "super" => {
                self.bump();
                Ok(self.mk(ExprKind::Ident(name), start))
            }
            _ if KEYWORDS.contains(&name.as_str()) => {
                self.err(format!("expected an expression, found `{name}`"))
            }
            _ => {
                self.bump();
                Ok(self.mk(ExprKind::Ident(name), start))
            }
        }
    }

    fn loop_label(&mut self) -> Option<String> {
        match self.peek() {
            Tok::Ident(s) if self.labels.contains(s) => {
                let s = s.clone();
                self.bump();
                Some(s)
            }
            _ => None,
        }
    }

    fn if_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect_kw("if")?;
        let cond = self.binary(0)?;
        let then;
        let has_else;
        if self.eat_kw("then") {
            then = Self::single_expr_block(self.expr()?);
            // `else` may sit on the same line or start the next one.
            if matches!(self.peek(), Tok::Newline) && self.kw_at(1, "else") {
                self.bump();
            }
            has_else = self.eat_kw("else");
        } else {
            then = self.block()?;
            has_else = self.eat_kw("else");
        }
        let else_ = if has_else {
            let e_start = self.span();
            Some(Box::new(if self.at_kw("if") {
                self.if_expr()?
            } else {
                self.block_or_expr("", e_start)?
            }))
        } else {
            None
        };
        Ok(self.mk(ExprKind::If { cond: Box::new(cond), then, else_ }, start))
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect_kw("match")?;
        let scrutinee = self.binary(0)?;
        if !self.at_block() {
            return self.err(format!("expected indented match arms, found {}", self.describe()));
        }
        self.bump();
        self.bump();
        let mut arms = Vec::new();
        while !matches!(self.peek(), Tok::Dedent | Tok::Eof) {
            let meta = self.meta();
            let pat = self.pattern()?;
            let guard = if self.eat_kw("if") {
                let outer = std::mem::replace(&mut self.in_guard, true);
                let g = self.binary(0);
                self.in_guard = outer;
                Some(g?)
            } else {
                None
            };
            self.expect("->")?;
            let b_start = self.span();
            let body = if self.at_block() {
                let block = self.block()?;
                self.mk(ExprKind::Block { prefix: "", block }, b_start)
            } else {
                self.expr()?
            };
            arms.push(Arm { meta, pat, guard, body });
            self.end_stmt()?;
        }
        if matches!(self.peek(), Tok::Dedent) {
            self.bump();
        }
        Ok(self.mk(ExprKind::Match { scrutinee: Box::new(scrutinee), arms }, start))
    }

    fn loop_expr(&mut self, label: Option<String>) -> PResult<Expr> {
        let start = self.span();
        if let Some(l) = &label {
            self.labels.push(l.clone());
        }
        let result = self.loop_inner(label.clone(), start);
        if label.is_some() {
            self.labels.pop();
        }
        result
    }

    fn loop_inner(&mut self, label: Option<String>, start: Span) -> PResult<Expr> {
        if self.eat_kw("while") {
            let cond = self.binary(0)?;
            let body = self.block()?;
            Ok(self.mk(ExprKind::While { label, cond: Box::new(cond), body }, start))
        } else if self.eat_kw("loop") {
            let body = self.block()?;
            Ok(self.mk(ExprKind::Loop { label, body }, start))
        } else if let Some(label) = label.clone().filter(|_| self.at_kw("do")) {
            self.bump();
            let block = self.block()?;
            Ok(self.mk(ExprKind::LabeledBlock { label, block }, start))
        } else {
            self.expect_kw("for")?;
            let pat = self.pattern()?;
            self.expect_kw("in")?;
            let iter = self.range()?;
            let body = self.block()?;
            Ok(self.mk(ExprKind::For { label, pat, iter: Box::new(iter), body }, start))
        }
    }
}
