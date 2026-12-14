//! Expressions and statements.

use super::*;

/// The operators that cannot follow the right side of `|>`, which binds
/// looser than all of them.
const PIPE_ENDERS: &[&str] =
    &["==", "!=", "<", "<=", ">", ">=", "|", "^", "&", "<<", ">>", "+", "-", "*", "/", "%", "..", "..="];

const ASSIGN_OPS: &[&str] =
    &["=", "+=", "-=", "*=", "/=", "%=", "^=", "&=", "|=", "<<=", ">>="];

/// Would this type, written as a generic argument, be mistaken for an index
/// expression? Lowercase names look like variables, so they do not count as types.
fn type_like(t: &Type, names_type: &dyn Fn(&str) -> bool) -> bool {
    match &t.kind {
        TypeKind::Path(p) => {
            let first = &p.segments[0];
            let last = p.segments.last().unwrap();
            names_type(&first.name) || first.name == "Self" || (p.segments.len() > 1 && names_type(&last.name))
        }
        TypeKind::Ref { inner, .. } | TypeKind::Ptr { inner, .. } => type_like(inner, names_type),
        TypeKind::Slice(inner) | TypeKind::Paren(inner) | TypeKind::Array(inner, _) => {
            type_like(inner, names_type)
        }
        TypeKind::Tuple(items) => items.iter().all(|t| type_like(t, names_type)),
        _ => true,
    }
}

fn arg_type_like(a: &GenericArg, names_type: &dyn Fn(&str) -> bool) -> bool {
    match a {
        GenericArg::Type(t) => type_like(t, names_type),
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
        // `(T as Trait)::name` and `([u8])::len`.
        ExprKind::PathSeg { base, .. } if matches!(base.kind, ExprKind::Paren(_)) => true,
        ExprKind::Field { base, .. } | ExprKind::PathSeg { base, .. } | ExprKind::Generic { base, .. } => {
            is_path_like(base)
        }
        _ => false,
    }
}

/// Can `Name { ... }` after this expression be a struct literal?
fn is_struct_path(e: &Expr, declared: &HashSet<String>) -> bool {
    match &e.kind {
        ExprKind::Generic { base, .. } => is_struct_path(base, declared),
        _ => {
            is_path_like(e)
                && last_segment(e)
                    .map(|n| (is_capitalized(n) && !is_all_caps(n)) || declared.contains(n))
                    .unwrap_or(false)
        }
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
            Tok::Ident(s) => !matches!(s.as_str(), "then" | "else" | "and" | "or" | "as"),
            _ => true,
        }
    }

    // ---- statements ----------------------------------------------------

    pub(super) fn at_item_keyword(&self) -> bool {
        match self.peek() {
            Tok::Ident(s) => match s.as_str() {
                "fn" | "struct" | "enum" | "trait" | "impl" | "use" | "mod" | "type" | "static" | "pub" => true,
                // `const` on a line of its own starts a block that runs at
                // compile time, not an item.
                "const" => !(matches!(self.peek_at(1), Tok::Newline) && matches!(self.peek_at(2), Tok::Indent)),
                "unsafe" | "async" => {
                    self.kw_at(1, "fn") || self.kw_at(1, "impl") || self.kw_at(1, "trait") || self.kw_at(1, "extern")
                        || (self.kw_at(1, "unsafe") && self.kw_at(2, "fn"))
                }
                "extern" => true,
                "union" => self.at_union(),
                "test" => matches!(self.peek_at(1), Tok::Str { .. }),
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
        // `[first, @cfg(unix) second]`: an attribute on one element.
        if matches!(self.peek(), Tok::Attr { inner: false, .. }) {
            let meta = self.meta();
            let expr = self.expr()?;
            return Ok(self.mk(ExprKind::Meta { meta, expr: Box::new(expr) }, start));
        }
        let lhs = self.range()?;
        let lhs = self.pipes(lhs, start)?;
        let op: Option<&'static str> = match self.peek() {
            Tok::Punct(p) if !self.after_block() => ASSIGN_OPS.iter().copied().find(|o| o == p),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            // `a = b = c` nests to the right.
            let _held = self.deeper()?;
            let rhs = self.expr()?;
            return Ok(self.mk(ExprKind::Assign { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }, start));
        }
        Ok(lhs)
    }

    /// `value |> f |> g(x)?`: each stage is a function name or a call of
    /// one, and receives the value so far as its first argument.
    pub(super) fn pipes(&mut self, mut value: Expr, start: Span) -> PResult<Expr> {
        let mut chain = self.chain();
        let mut piped = false;
        while !self.after_block() && self.at("|>") {
            self.link(&mut chain)?;
            self.bump();
            // `matches` is always the macro (section 9), also where a local
            // takes its name, whose methods are still the local's:
            // `x |> matches.max`.
            if matches!(self.peek(), Tok::Ident(s) if s == "matches") && !self.at_n(1, ".") && !self.at_n(1, "::") {
                return Err(Diag::new("`matches` is a macro and cannot be the target of `|>`", self.span())
                    .with_help("call it directly: `matches(value, pattern)`"));
            }
            let target = self.unary()?;
            let call = Self::pipe_into(value, target)?;
            value = self.mk(ExprKind::Pipe(Box::new(call)), start);
            piped = true;
        }
        // `|>` binds looser than every other operator, so one after the
        // target would take the target for its left side.
        let op = match self.peek() {
            Tok::Punct(p) if PIPE_ENDERS.contains(p) => Some(*p),
            Tok::Ident(s) if s == "as" => Some("as"),
            _ => None,
        };
        if piped
            && !self.after_block()
            && let Some(op) = op
        {
            let example = if op.starts_with("..") { format!("(value |> f){op}") } else { format!("(value |> f) {op} ...") };
            return Err(Diag::new(format!("`{op}` cannot follow the right side of `|>`"), self.span())
                .with_help(format!("`|>` binds looser than `{op}`: put the pipeline in parentheses, `{example}`")));
        }
        Ok(value)
    }

    fn pipe_into(value: Expr, target: Expr) -> PResult<Expr> {
        let span = target.span;
        let whole = value.span.to(span);
        let kind = match target.kind {
            ExprKind::Try(inner) => ExprKind::Try(Box::new(Self::pipe_into(value, *inner)?)),
            ExprKind::Await(inner) => ExprKind::Await(Box::new(Self::pipe_into(value, *inner)?)),
            ExprKind::Call { callee, mut args, semi: false } if is_path_like(&callee) => {
                args.insert(0, value);
                ExprKind::Call { callee, args, semi: false }
            }
            kind => {
                let target = Expr { kind, span };
                if !is_path_like(&target) {
                    return Err(Diag::new("the right side of `|>` is a function name or a call of one", span)
                        .with_help(
                            "to do more with the result, put the pipeline in parentheses: `(value |> f).len()`",
                        ));
                }
                ExprKind::Call { callee: Box::new(target), args: vec![value], semi: false }
            }
        };
        Ok(Expr { kind, span: whole })
    }

    /// Parse what stands inside brackets that are not a comprehension's
    /// own: its clauses do not reach in there, so `for` and `if` are no
    /// clauses: `vec(x for x in xs if f(1, ..if a then 2 else 3))`.
    fn bracketed<T>(&mut self, f: impl FnOnce(&mut Self) -> PResult<T>) -> PResult<T> {
        let clause = std::mem::replace(&mut self.in_clause, false);
        let element = std::mem::replace(&mut self.in_element, false);
        let result = f(self);
        self.in_clause = clause;
        self.in_element = element;
        result
    }

    /// Whether a comprehension's next clause starts here, after a complete
    /// expression: `for` after its element, `for` or `if` after a clause
    /// (spec 7).
    fn at_clause(&self) -> bool {
        (self.at_kw("for") && (self.in_element || self.in_clause)) || (self.at_kw("if") && self.in_clause)
    }

    /// Whether an expression follows `..`. Not where a comprehension's next
    /// clause starts: `(x for x in 1.. if odd(x))`. Nor does `|>` start one:
    /// `x.. |> f` is `f(x..)`.
    fn range_has_end(&self) -> bool {
        self.can_start_expr() && !self.at("|>") && !self.at_clause()
    }

    /// Whether a value follows `return` or `break`. Not where a
    /// comprehension's next clause starts: `vec(return for x in xs)`.
    fn jump_has_value(&self) -> bool {
        self.can_start_expr() && !self.at_clause()
    }

    /// Whether a comprehension starts with `move`, which would otherwise
    /// begin a closure: `(move x * k for x in xs)` against `(move x => x)`.
    fn eat_comprehension_move(&mut self) -> bool {
        if !self.at_kw("move") {
            return false;
        }
        self.pos += 1;
        let closure = self.at_n(1, "=>") || (self.at("(") && self.paren_is_closure());
        if closure {
            self.pos -= 1;
        }
        !closure
    }

    /// The clauses of a comprehension, after its element: `for x in xs`,
    /// then any mix of `if cond` and further `for`s. `bare` when it has no
    /// parentheses of its own, as the only argument of a call.
    fn comprehension(&mut self, element: Expr, moves: bool, bare: bool, start: Span) -> PResult<Expr> {
        let outer = std::mem::replace(&mut self.in_clause, true);
        let result = (|| -> PResult<Vec<Clause>> {
            let mut clauses = Vec::new();
            loop {
                if self.eat_kw("for") {
                    let pat = self.pattern()?;
                    self.expect_kw("in")?;
                    let start = self.span();
                    let iter = self.range().and_then(|e| self.pipes(e, start))?;
                    clauses.push(Clause::For { pat, iter });
                } else if self.eat_kw("if") {
                    // A condition, as `if` takes one: a range, or a pipe.
                    let start = self.span();
                    let cond = self.range().and_then(|e| self.pipes(e, start))?;
                    clauses.push(Clause::If(cond));
                } else {
                    return Ok(clauses);
                }
            }
        })();
        self.in_clause = outer;
        Ok(self.mk(ExprKind::Comprehension { element: Box::new(element), clauses: result?, moves, bare }, start))
    }

    fn range(&mut self) -> PResult<Expr> {
        self.range_of(0)
    }

    /// A range whose ends are operations of precedence `min` or tighter, or
    /// one such operation.
    /// A range, or what binds tighter. A range with `..=` has its end, as in
    /// Rust, so what follows is that end even where it could be a clause:
    /// `(x for x in ..=if a then 1 else 2)`.
    fn range_of(&mut self, min: u8) -> PResult<Expr> {
        let start = self.span();
        if self.at("..") || self.at("..=") {
            let inclusive = self.at("..=");
            self.bump();
            let hi = if inclusive || self.range_has_end() { Some(Box::new(self.binary(min)?)) } else { None };
            return Ok(self.mk(ExprKind::Range { lo: None, hi, inclusive }, start));
        }
        let lhs = self.binary(min)?;
        if !self.after_block() && (self.at("..") || self.at("..=")) {
            let inclusive = self.at("..=");
            self.bump();
            let hi = if inclusive || self.range_has_end() { Some(Box::new(self.binary(min)?)) } else { None };
            return Ok(self.mk(ExprKind::Range { lo: Some(Box::new(lhs)), hi, inclusive }, start));
        }
        Ok(lhs)
    }

    /// Binary operators by precedence climbing. Levels, loosest first:
    /// `or`, `and`, comparisons, `|`, `^`, `&`, shifts, `+ -`, `* / %`, `as`.
    pub(super) fn binary(&mut self, min: u8) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.unary()?;
        let mut chain = self.chain();
        loop {
            if self.after_block() {
                break;
            }
            self.link(&mut chain)?;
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
            let op_span = self.bump().span;
            // Rust's `&&` and `||` are `and` and `or`. `&&` would otherwise
            // be `&` and a reference, which Rust takes for `bool` and
            // evaluates both sides of.
            if matches!(op, "&" | "|") && self.at(op) && self.span().start == op_span.end {
                let word = if op == "&" { "and" } else { "or" };
                let diag = Diag::new(
                    format!("`{op}{op}` is not an operator of Rustim: write `{word}`"),
                    Span::new(op_span.start, op_span.end + 1),
                );
                return Err(if op == "&" {
                    diag.with_help("for `&` and a reference, put a space between them: `a & &b`")
                } else {
                    diag
                });
            }
            if op == "as" {
                let ty = self.ty_prefix()?;
                lhs = self.mk(ExprKind::Cast { expr: Box::new(lhs), ty }, start);
                continue;
            }
            let rhs = self.binary(prec + 1)?;
            lhs = self.mk(ExprKind::Binary { op, op_span, lhs: Box::new(lhs), rhs: Box::new(rhs) }, start);
        }
        Ok(lhs)
    }

    pub(super) fn unary(&mut self) -> PResult<Expr> {
        let _held = self.deeper()?;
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
                    // `&raw mut const 1` takes a `const` block.
                    let op = if self.eat_kw("mut") {
                        "&raw mut "
                    } else {
                        self.eat_kw("const");
                        "&raw const "
                    };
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
        let mut chain = self.chain();
        loop {
            if self.after_block() {
                break;
            }
            self.link(&mut chain)?;
            if self.trailing_closure_follows(&e) {
                e = self.trailing_closure(e, start)?;
                break;
            }
            match self.peek().clone() {
                Tok::Punct("=>") if matches!(e.kind, ExprKind::Call { .. }) => {
                    return Err(Diag::new("expected the closure's parameters before `=>`", self.span()).with_help(
                        "a trailing closure names its parameters after the call: `f(a) x => ...`, or `f(a) () => ...` for none",
                    ));
                }
                Tok::Punct(".") => {
                    self.bump();
                    match self.peek().clone() {
                        Tok::Ident(n) if n == "await" => {
                            self.bump();
                            e = self.mk(ExprKind::Await(Box::new(e)), start);
                        }
                        // `::name` starts a path; after `.` it is no member.
                        Tok::Ident(n) if n.starts_with("::") => {
                            return self.err(format!("expected a name after `.`, found `{n}`"));
                        }
                        Tok::Ident(_) => {
                            let name = self.member_name()?;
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
                        let name = self.member_name()?;
                        e = self.mk(ExprKind::PathSeg { base: Box::new(e), name }, start);
                    }
                }
                Tok::Punct("(") => {
                    self.bump();
                    let mut args = Vec::new();
                    let mut semi = false;
                    let outer_header = std::mem::replace(&mut self.in_header, false);
                    let outer = (std::mem::replace(&mut self.in_clause, false), std::mem::replace(&mut self.in_element, false));
                    let arg_start = self.span();
                    let moves = self.eat_comprehension_move();
                    if moves || !self.at(")") {
                        self.in_element = true;
                        // After `move` the argument is a comprehension that
                        // does not start with a dot: a dot in its element is
                        // the parameter of a shorthand around (spec 7).
                        let first = if moves { self.expr() } else { self.call_arg() };
                        self.in_element = false;
                        let first = first?;
                        if self.at_kw("for") && matches!(first.kind, ExprKind::DotClosure(_)) {
                            return Err(Diag::new(
                                "the element of a comprehension cannot be a `.name` shorthand",
                                first.span,
                            )
                            .with_help("name the variable: `(w.len() for w in words)`"));
                        }
                        if self.at_kw("for") {
                            // `f(x * x for x in xs)`: the only argument.
                            let comprehension = self.comprehension(first, moves, true, arg_start)?;
                            if self.at(",") {
                                return Err(Diag::new(
                                    "a comprehension without parentheses is the only argument of its call",
                                    comprehension.span,
                                )
                                .with_help("to pass more arguments, put the comprehension in parentheses"));
                            }
                            args.push(comprehension);
                        } else if moves {
                            return self.err(format!(
                                "expected `for` after the element of a comprehension, found {}",
                                self.describe()
                            ));
                        } else {
                            args.push(first);
                            if self.eat(";") {
                                semi = true;
                            } else if !self.at(")") {
                                self.expect(",")?;
                            }
                        }
                    }
                    while !self.at(")") {
                        args.push(self.call_arg()?);
                        if self.eat(";") {
                            semi = true;
                            continue;
                        }
                        if !self.eat(",") {
                            break;
                        }
                    }
                    self.expect(")")?;
                    (self.in_clause, self.in_element) = outer;
                    self.in_header = outer_header;
                    e = self.mk(ExprKind::Call { callee: Box::new(e), args, semi }, start);
                }
                Tok::Punct("[") => {
                    if let Some(args) = self.try_generic_args(&e)? {
                        e = self.mk(ExprKind::Generic { base: Box::new(e), args }, start);
                        continue;
                    }
                    self.bump();
                    let index = self.bracketed(|p| p.expr())?;
                    self.expect("]")?;
                    e = self.mk(ExprKind::Index { base: Box::new(e), index: Box::new(index) }, start);
                }
                Tok::Punct("?") => {
                    self.bump();
                    e = self.mk(ExprKind::Try(Box::new(e)), start);
                }
                // A name that reads as a type, or any path when what is in
                // the braces can only be the fields of a struct.
                Tok::Punct("{")
                    if self.empty_match_at != Some(self.pos)
                        && (is_struct_path(&e, &self.declared_types)
                            || (is_path_like(&e) && self.struct_fields_follow())) =>
                {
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
        // An element of a constant, whatever its name looks like, behind a
        // module too: `m.Table[0]`.
        if self.declared_values.contains(name) {
            return Ok(None);
        }
        if is_type_name(name) || name == "Self" {
            return Ok(Some(self.generic_args()?));
        }
        // A name the file declares as a type (`type buf = [u8; 4]`) takes
        // generic arguments, but a local or a field may have that name too:
        // `buf[0]` and `c.buf[i]` are elements.
        let declared = self.declared_types.contains(name);
        if is_all_caps(name) && !declared {
            return Ok(None);
        }
        if !declared && !self.closing(0).is_some_and(|end| self.at_n(end + 1, "(")) {
            return Ok(None);
        }
        let save = self.pos;
        // A constant is a value whatever its spelling: `fs[N]()` is an
        // element, called.
        let type_named = |p: &Self, n: &str| p.names_type(n) && !p.declared_values.contains(n);
        if let Ok(args) = self.generic_args()
            && (declared || self.at("("))
            && args.iter().all(|a| arg_type_like(a, &|n| type_named(self, n)))
        {
            return Ok(Some(args));
        }
        self.pos = save;
        Ok(None)
    }

    /// Whether the `{` here starts `{}`, `{ ..base }`, `{ name: value }` or
    /// `{ name, ... }`. Blocks are indented in Rustim, so braces after a
    /// path that hold this are a struct literal whatever the path's
    /// spelling: `libc.timeval { tv_sec: 0, tv_usec: 0 }`, `RGB { r, g, b }`.
    fn struct_fields_follow(&self) -> bool {
        match self.peek_at(1) {
            Tok::Punct("}" | "..") | Tok::Attr { .. } => true,
            Tok::Ident(_) | Tok::Num(_) => matches!(self.peek_at(2), Tok::Punct(":" | "," | "}")),
            _ => false,
        }
    }

    fn struct_literal(&mut self, path: Expr, start: Span) -> PResult<Expr> {
        self.bracketed(|p| p.struct_literal_fields(path, start))
    }

    fn struct_literal_fields(&mut self, path: Expr, start: Span) -> PResult<Expr> {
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
            let meta = self.meta();
            let numbered = matches!(self.peek(), Tok::Num(_));
            let name = match self.peek().clone() {
                Tok::Num(n) => {
                    self.bump();
                    n
                }
                _ => self.ident()?,
            };
            let value = if self.eat(":") { Some(self.expr()?) } else { None };
            // A field may be named alone when a variable holds its value,
            // and no variable is named `0`.
            if numbered && value.is_none() {
                return Err(Diag::new(format!("the field `{name}` needs a value"), self.prev_span())
                    .with_help(format!("write `{name}: value`")));
            }
            fields.push(FieldInit { meta, name, value });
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
                // Inside parentheses a trailing closure is no head's.
                let outer_header = self.in_header;
                self.in_header = outer_header && open == "[";
                let args = self.macro_args(close);
                self.in_header = outer_header;
                let (args, seps) = args?;
                Ok(MacroBody::Args { open: open.chars().next().unwrap(), args, seps })
            }
            _ => self.err("expected macro arguments"),
        }
    }

    /// The arguments of a macro up to `close`, and what separates them.
    fn macro_args(&mut self, close: &str) -> PResult<(Vec<Expr>, Vec<char>)> {
        let mut args = Vec::new();
        let mut seps = Vec::new();
        let raw_form = |d: Diag| match d.help {
            Some(_) => d,
            None => d.with_help("macro arguments that are not expressions need the raw form: `name! { ... }`"),
        };
        while !self.at(close) {
            let arg = self.expr().map_err(raw_form)?;
            args.push(arg);
            if self.eat(",") {
                seps.push(',');
            } else if self.eat(";") {
                seps.push(';');
            } else {
                break;
            }
        }
        self.expect(close).map_err(raw_form)?;
        Ok((args, seps))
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
                            Some(Tok::Punct("->")) if !self.at_guard_level() => self.arrow_follows(i + 2),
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

    /// Whether the cursor is in a match guard and in no bracket opened since
    /// the guard started: `_ if (cond) -> body` against
    /// `_ if f((x) -> bool => x) -> body`.
    fn at_guard_level(&self) -> bool {
        let Some(from) = self.guard_at else { return false };
        let mut depth = 0usize;
        for t in &self.toks[from..self.pos] {
            match &t.tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        depth == 0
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
                let outer_header = std::mem::replace(&mut self.in_header, false);
                let rest = self.bracketed(|p| {
                    let moves = p.eat_comprehension_move();
                    p.in_element = true;
                    let first = p.expr();
                    p.in_element = false;
                    p.paren_rest(first?, moves, start)
                });
                self.in_header = outer_header;
                rest
            }
            Tok::Punct("[") => {
                self.bump();
                if self.eat("]") {
                    return Ok(self.mk(ExprKind::Array(Vec::new()), start));
                }
                self.bracketed(|p| {
                    let first = p.expr()?;
                    if p.eat(";") {
                        let len = p.expr()?;
                        p.expect("]")?;
                        return Ok(p.mk(ExprKind::ArrayRepeat(Box::new(first), Box::new(len)), start));
                    }
                    let mut items = vec![first];
                    while p.eat(",") {
                        if p.at("]") {
                            break;
                        }
                        items.push(p.expr()?);
                    }
                    p.expect("]")?;
                    Ok(p.mk(ExprKind::Array(items), start))
                })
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
            // The parameter of a `.name` shorthand. The dot itself is left
            // for the member access that follows.
            Tok::Punct(".") if self.in_dot => Ok(Expr { kind: ExprKind::It, span: Span::new(start.start, start.start) }),
            Tok::Punct(".") => Err(Diag::new("expected an expression, found `.`", start).with_help(
                "the `.name` shorthand for a closure is written at the start of a call argument: `f(.name)`; elsewhere write `x => x.name`",
            )),
            // A line indented more than the one above it, which opens no block.
            Tok::Indent => Err(Diag::new("unexpected indentation", start)
                .with_help("this line is indented more than the line above, which does not open a block")),
            _ => self.err(format!("expected an expression, found {}", self.describe())),
        }
    }

    /// What follows the first expression inside parentheses: the clauses of
    /// a comprehension, the closing parenthesis, or the rest of a tuple.
    fn paren_rest(&mut self, first: Expr, moves: bool, start: Span) -> PResult<Expr> {
        if self.at_kw("for") {
            let comprehension = self.comprehension(first, moves, false, start)?;
            self.expect(")")?;
            return Ok(comprehension);
        }
        if moves {
            return self.err(format!("expected `for` after the element of a comprehension, found {}", self.describe()));
        }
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

    /// Whether a closure follows a call, or a function's name, on the same
    /// line: `route("/users") req => ...`, `thread.spawn move () => ...`.
    fn trailing_closure_follows(&mut self, e: &Expr) -> bool {
        let call = matches!(e.kind, ExprKind::Call { semi: false, .. });
        let name = matches!(e.kind, ExprKind::Ident(_) | ExprKind::Field { .. } | ExprKind::PathSeg { .. });
        if !(call || name) || self.pos == 0 {
            return false;
        }
        let before = self.toks[self.pos - 1].span.end.saturating_sub(1);
        if self.line_of(before) != self.line_of(self.span().start) {
            return false;
        }
        match self.peek() {
            Tok::Ident(s) if s == "move" => {
                self.pos += 1;
                let closure = (matches!(self.peek(), Tok::Ident(_)) && self.at_n(1, "=>"))
                    || (self.at("(") && self.paren_is_closure());
                self.pos -= 1;
                closure
            }
            Tok::Ident(s) if !KEYWORDS.contains(&s.as_str()) => self.at_n(1, "=>"),
            // After a name, `(` opens the arguments. After a call it can
            // only be a closure's parameters.
            Tok::Punct("(") => call && self.paren_is_closure(),
            _ => false,
        }
    }

    /// Parse the closure that follows `e` and make it the last argument.
    fn trailing_closure(&mut self, e: Expr, start: Span) -> PResult<Expr> {
        if self.in_header {
            return Err(Diag::new(
                "a trailing closure cannot be used in the head of `if`, `while`, `for` or `match`",
                self.span(),
            )
            .with_help("pass the closure in parentheses: `f(x => ...)`"));
        }
        let head = self.pos;
        let closure = if self.eat_kw("move") { self.closure("move ".into())? } else { self.closure(String::new())? };
        self.check_closure_fits(head)?;
        let kind = match e.kind {
            ExprKind::Call { callee, mut args, semi } => {
                args.push(closure);
                ExprKind::Call { callee, args, semi }
            }
            kind => ExprKind::Call { callee: Box::new(Expr { kind, span: e.span }), args: vec![closure], semi: false },
        };
        Ok(self.mk(kind, start))
    }

    /// A trailing closure is the end of its statement. Its body is an
    /// indented block, or an expression that stays on the line; a body that
    /// went on over further lines would swallow whatever was meant to
    /// follow the call.
    fn check_closure_fits(&self, head: usize) -> PResult<()> {
        let mut depth = 0usize;
        // The line of the arrow, which a string over several lines that
        // starts on it runs on to (spec 2).
        let mut arrow = None;
        for i in head..self.pos {
            if let Some(line) = arrow
                && matches!(self.toks[i].tok, Tok::Str { .. })
                && self.line_of(self.toks[i].span.start) <= line
            {
                arrow = Some(self.line_of(self.toks[i].span.end.saturating_sub(1)).max(line));
            }
            match &self.toks[i].tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => depth = depth.saturating_sub(1),
                Tok::Punct("=>") if depth == 0 && arrow.is_none() => {
                    if matches!(self.toks.get(i + 1).map(|t| &t.tok), Some(Tok::Newline)) {
                        return Ok(());
                    }
                    arrow = Some(self.line_of(self.toks[i].span.start));
                }
                Tok::Newline | Tok::Indent | Tok::Dedent => {}
                _ if depth == 0 && arrow.is_some_and(|line| self.line_of(self.toks[i].span.start) > line) => {
                    return Err(Diag::new("a trailing closure with a one-line body ends on that line", self.toks[i].span)
                        .with_help(
                            "put the body in an indented block after `=>`, or pass the closure in parentheses to go on after the call",
                        ));
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// One argument of a call. An argument that starts with `.` is a closure
    /// of one parameter: `.name.len()` is `x => x.name.len()`.
    fn call_arg(&mut self) -> PResult<Expr> {
        if !self.at(".") {
            return self.expr();
        }
        let start = self.span();
        let outer = std::mem::replace(&mut self.in_dot, true);
        let body = self.expr();
        self.in_dot = outer;
        Ok(self.mk(ExprKind::DotClosure(Box::new(body?)), start))
    }

    fn keyword_or_ident(&mut self, name: String, start: Span) -> PResult<Expr> {
        match name.as_str() {
            "if" => self.if_expr(),
            "match" => self.match_expr(),
            "while" | "loop" | "for" => self.loop_expr(None),
            "return" => {
                self.bump();
                let value = if self.jump_has_value() { Some(Box::new(self.expr()?)) } else { None };
                Ok(self.mk(ExprKind::Return(value), start))
            }
            "break" => {
                self.bump();
                let label = self.loop_label();
                let value = if self.jump_has_value() { Some(Box::new(self.expr()?)) } else { None };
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
                // The value ends before `and` and `or`, which join a chain
                // of conditions; it may be a range of such values, and a
                // pipe of one.
                let value_start = self.span();
                let expr = self.range_of(3).and_then(|e| self.pipes(e, value_start))?;
                Ok(self.mk(ExprKind::Let { pat, expr: Box::new(expr) }, start))
            }
            "matches" if self.at_n(1, "(") => {
                self.bump();
                self.bump();
                // Inside the parentheses a trailing closure is no head's.
                let outer_header = std::mem::replace(&mut self.in_header, false);
                let matches = self.bracketed(|p| {
                    let expr = p.expr()?;
                    p.expect(",")?;
                    let pat = p.pattern()?;
                    let guard = if p.eat_kw("if") { Some(Box::new(p.expr()?)) } else { None };
                    p.eat(",");
                    p.expect(")")?;
                    Ok(p.mk(ExprKind::Matches { expr: Box::new(expr), pat, guard }, start))
                });
                self.in_header = outer_header;
                matches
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
        let _held = self.deeper_by(1)?;
        let start = self.span();
        self.expect_kw("if")?;
        let cond_start = self.span();
        let outer_header = std::mem::replace(&mut self.in_header, true);
        let cond = self.range();
        let cond = cond.and_then(|e| self.pipes(e, cond_start));
        self.in_header = outer_header;
        let cond = cond?;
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

    /// The `{` of each `{}` after the first token of a `match` head at
    /// `from`, outside brackets, up to the end of the line or a bracket the
    /// head did not open.
    fn empty_braces(&self, from: usize) -> Vec<usize> {
        let mut found = Vec::new();
        let mut depth = 0usize;
        let mut i = from;
        while let Some(t) = self.toks.get(i) {
            match &t.tok {
                Tok::Punct("{") if depth == 0 && i > from && matches!(self.toks.get(i + 1).map(|t| &t.tok), Some(Tok::Punct("}"))) => {
                    found.push(i);
                    i += 1;
                }
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") if depth > 0 => depth -= 1,
                Tok::Punct(")" | "]" | "}") | Tok::Newline | Tok::Indent | Tok::Dedent | Tok::Eof => break,
                _ => {}
            }
            i += 1;
        }
        found
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.expect_kw("match")?;
        let scrutinee_start = self.span();
        let head = self.pos;
        let outer_header = std::mem::replace(&mut self.in_header, true);
        let mut scrutinee = self.range().and_then(|e| self.pipes(e, scrutinee_start));
        // `{}` after a path is a struct literal, in a head too, but when the
        // head ends with it and no arms follow, it is the block of a match
        // with no arms: `match never {}`. The head is then read again
        // without it.
        if scrutinee.is_ok()
            && !self.at_block()
            && !(self.at("{") && self.at_n(1, "}"))
            && self.pos >= head + 2
            && matches!(self.toks[self.pos - 2].tok, Tok::Punct("{"))
            && matches!(self.toks[self.pos - 1].tok, Tok::Punct("}"))
        {
            let outer_empty = self.empty_match_at.replace(self.pos - 2);
            self.pos = head;
            scrutinee = self.range().and_then(|e| self.pipes(e, scrutinee_start));
            self.empty_match_at = outer_empty;
        } else if scrutinee.is_err() {
            // A head that cannot be read with it as a struct literal, as in
            // `match x |> f {}`, is read again with each `{}` of its line as
            // the block, until one ends the head with no arms after it.
            let failed_at = self.pos;
            for at in self.empty_braces(head) {
                let outer_empty = self.empty_match_at.replace(at);
                self.pos = head;
                let again = self.range().and_then(|e| self.pipes(e, scrutinee_start));
                self.empty_match_at = outer_empty;
                let arms = match self.toks.get(at + 2).map(|t| &t.tok) {
                    Some(Tok::Indent) => true,
                    Some(Tok::Newline) => matches!(self.toks.get(at + 3).map(|t| &t.tok), Some(Tok::Indent)),
                    _ => false,
                };
                if again.is_ok() && self.pos == at && !arms {
                    scrutinee = again;
                    break;
                }
            }
            if scrutinee.is_err() {
                self.pos = failed_at;
            }
        }
        self.in_header = outer_header;
        let scrutinee = scrutinee?;
        // `match never {}`: nothing can get here, so there are no arms.
        if self.at("{") && self.at_n(1, "}") {
            self.bump();
            self.bump();
            return Ok(self.mk(ExprKind::Match { scrutinee: Box::new(scrutinee), arms: Vec::new() }, start));
        }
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
                let outer = self.guard_at.replace(self.pos);
                let g_start = self.span();
                let g = self.range().and_then(|e| self.pipes(e, g_start));
                self.guard_at = outer;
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
            let cond_start = self.span();
            let outer_header = std::mem::replace(&mut self.in_header, true);
            let cond = self.range();
            let cond = cond.and_then(|e| self.pipes(e, cond_start));
            self.in_header = outer_header;
            let cond = cond?;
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
            let iter_start = self.span();
            let outer_header = std::mem::replace(&mut self.in_header, true);
            let iter = self.range();
            let iter = iter.and_then(|e| self.pipes(e, iter_start));
            self.in_header = outer_header;
            let iter = iter?;
            let body = self.block()?;
            Ok(self.mk(ExprKind::For { label, pat, iter: Box::new(iter), body }, start))
        }
    }
}
