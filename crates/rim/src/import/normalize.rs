//! Decides whether two pieces of Rust are the same program.
//!
//! An imported item is accepted only if translating it back gives the Rust
//! it came from. "The same" allows what cannot change a program's meaning:
//! redundant parentheses, a trailing comma outside a macro call, the braces
//! around a one-expression closure or match arm, and the `;` after a
//! statement whose value nobody uses.
//!
//! The last expression of a block is another matter: with a `;` the block
//! is `()`, without one it is that expression's value. So the comparison
//! follows the translator's own rule for where a value is used (a function
//! with a return type, a closure, an initializer, an argument) and keeps
//! that `;` exactly as it was there.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use quote::ToTokens;
use syn::punctuated::Punctuated;
use syn::visit_mut::{self, VisitMut};
use syn::*;

/// One item, in a form that is equal for equal programs.
pub fn item(item: &Item) -> String {
    let mut item = item.clone();
    Normalizer.visit_item_mut(&mut item);
    canon(item.to_token_stream())
}

/// One member of an impl, in the same form.
pub fn impl_member(member: &ImplItem) -> String {
    let mut member = member.clone();
    Normalizer.visit_impl_item_mut(&mut member);
    canon(member.to_token_stream())
}

pub fn attrs(attrs: &[Attribute]) -> String {
    let mut tokens = TokenStream::new();
    for a in attrs {
        let mut a = a.clone();
        Normalizer.visit_attribute_mut(&mut a);
        a.to_tokens(&mut tokens);
    }
    canon(tokens)
}

/// The tokens, one space apart, without the comma before a closing bracket.
fn canon(tokens: TokenStream) -> String {
    let mut out = String::new();
    write(tokens, &mut out, false);
    out
}

/// The text of `[doc = "text"]`.
fn doc_text(tree: Option<&TokenTree>) -> Option<String> {
    let Some(TokenTree::Group(g)) = tree else { return None };
    if g.delimiter() != Delimiter::Bracket {
        return None;
    }
    let inner: Vec<TokenTree> = g.stream().into_iter().collect();
    match &inner[..] {
        [TokenTree::Ident(name), TokenTree::Punct(eq), TokenTree::Literal(text)] if name == "doc" && eq.as_char() == '=' => {
            syn::parse_str::<LitStr>(&text.to_string()).ok().map(|l| l.value())
        }
        _ => None,
    }
}

fn is_punct(tree: Option<&TokenTree>, c: char) -> bool {
    matches!(tree, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

/// `exact` is set inside a macro call that was not read as expressions:
/// the macro sees every token, a last comma included.
fn write(tokens: TokenStream, out: &mut String, exact: bool) {
    let trees: Vec<TokenTree> = tokens.into_iter().collect();
    let mut i = 0;
    while i < trees.len() {
        // Doc comments on following lines are one text: `/** a\n b */` and
        // two `///` lines say the same.
        if is_punct(trees.get(i), '#') {
            let inner = is_punct(trees.get(i + 1), '!');
            let step = if inner { 3 } else { 2 };
            let mut lines = Vec::new();
            let mut next = i;
            while is_punct(trees.get(next), '#')
                && is_punct(trees.get(next + 1), '!') == inner
                && let Some(text) = doc_text(trees.get(next + step - 1))
            {
                lines.push(text);
                next += step;
            }
            if !lines.is_empty() {
                out.push_str(&format!("# {}[ doc = {:?} ] ", if inner { "! " } else { "" }, lines.join("\n")));
                i = next;
                continue;
            }
        }
        match &trees[i] {
            // A comma before a closing bracket, or before the `>` that ends
            // a list of generics, separates nothing.
            TokenTree::Punct(p)
                if !exact && p.as_char() == ',' && (i + 1 == trees.len() || is_punct(trees.get(i + 1), '>')) => {}
            TokenTree::Group(g) => {
                // The normalizer leaves square brackets on the macro calls
                // whose tokens it could not read: `name![...]` and
                // `macro_rules! name [...]`. `#![...]` is an attribute.
                let after_bang = i >= 1
                    && ((is_punct(trees.get(i - 1), '!') && !(i >= 2 && is_punct(trees.get(i - 2), '#')))
                        || (i >= 2 && is_punct(trees.get(i - 2), '!')));
                let exact = exact || (g.delimiter() == Delimiter::Bracket && after_bang);
                let (open, close) = match g.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::Brace => ("{", "}"),
                    Delimiter::None => ("", ""),
                };
                out.push_str(open);
                out.push(' ');
                write(g.stream(), out, exact);
                out.push_str(close);
                out.push(' ');
            }
            // `r#then` and `then` are one name.
            TokenTree::Ident(i) => {
                let name = i.to_string();
                out.push_str(name.strip_prefix("r#").filter(|n| RESERVED.contains(n)).unwrap_or(&name));
                out.push(' ');
            }
            // A string with `\` at the end of a line: the spaces the next
            // line starts with are not part of it, so they may differ.
            TokenTree::Literal(l) if l.to_string().contains("\\\n") => {
                let text = l.to_string();
                match syn::parse_str::<LitStr>(&text) {
                    Ok(lit) => out.push_str(&format!("{:?}", lit.value())),
                    Err(_) => out.push_str(&text),
                }
                out.push(' ');
            }
            other => {
                out.push_str(&other.to_string());
                out.push(' ');
            }
        }
        i += 1;
    }
}

/// Names that Rust allows as identifiers and Rustim reserves.
pub const RESERVED: &[&str] = &["then", "and", "or", "not", "do"];

/// The attributes written on an expression.
pub fn attrs_of(e: &Expr) -> &[Attribute] {
    macro_rules! attrs {
        ($($variant:ident),*) => {
            match e {
                $(Expr::$variant(x) => &x.attrs,)*
                _ => &[],
            }
        };
    }
    attrs!(
        Array, Assign, Async, Await, Binary, Block, Break, Call, Cast, Closure, Const, Continue, Field, ForLoop,
        Group, If, Index, Infer, Let, Lit, Loop, Macro, Match, MethodCall, Paren, Path, Range, RawAddr, Reference,
        Repeat, Return, Struct, Try, TryBlock, Tuple, Unary, Unsafe, While, Yield
    )
}

/// Whether a line of a doc comment ends in a line break, in Markdown: two
/// spaces or more after its text.
pub fn is_hard_break(line: &str) -> bool {
    line.ends_with("  ") && !line.trim().is_empty()
}

struct Normalizer;

fn paren(e: &mut Expr) {
    let inner = std::mem::replace(e, Expr::PLACEHOLDER);
    *e = Expr::Paren(ExprParen { attrs: Vec::new(), paren_token: Default::default(), expr: Box::new(inner) });
}

fn paren_pat(p: &mut Pat) {
    let inner = std::mem::replace(p, Pat::Wild(PatWild { attrs: Vec::new(), underscore_token: Default::default() }));
    *p = Pat::Paren(PatParen { attrs: Vec::new(), paren_token: Default::default(), pat: Box::new(inner) });
}

fn is_unit(e: &Expr) -> bool {
    matches!(e, Expr::Tuple(t) if t.elems.is_empty() && t.attrs.is_empty())
}

/// Whether an attribute list has `#[cfg(...)]`, which can take a statement
/// away and leave the one before it as the last.
fn has_cfg(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| a.path().is_ident("cfg"))
}

fn stmt_attrs(s: &Stmt) -> &[Attribute] {
    match s {
        Stmt::Local(l) => &l.attrs,
        Stmt::Macro(m) => &m.attrs,
        Stmt::Expr(e, _) => attrs_of(e),
        Stmt::Item(_) => &[],
    }
}

/// The index of the first statement that can turn out to be the last one:
/// the last, and those before it while each is under `#[cfg]`.
pub fn first_possible_last(stmts: &[Stmt]) -> usize {
    let mut first = stmts.len().saturating_sub(1);
    while first > 0 && has_cfg(stmt_attrs(&stmts[first])) && has_cfg(stmt_attrs(&stmts[first - 1])) {
        first -= 1;
    }
    first
}

/// Macros of the standard library that are `()` or never return, so that
/// `;` after one changes nothing.
pub fn unit_macro(mac: &Macro) -> bool {
    mac.path.get_ident().is_some_and(|name| {
        matches!(
            name.to_string().as_str(),
            "panic"
                | "unreachable"
                | "todo"
                | "unimplemented"
                | "assert"
                | "assert_eq"
                | "assert_ne"
                | "debug_assert"
                | "debug_assert_eq"
                | "debug_assert_ne"
                | "println"
                | "eprintln"
                | "print"
                | "eprint"
        )
    })
}

/// Whether an expression means the same as the last statement of a block
/// with and without `;`: it never returns, or it is `()` by its form.
pub fn same_with_semi(e: &Expr) -> bool {
    match e {
        Expr::Return(_) | Expr::Break(_) | Expr::Continue(_) | Expr::Assign(_) | Expr::While(_) | Expr::ForLoop(_) => true,
        Expr::Binary(b) => matches!(
            b.op,
            BinOp::AddAssign(_)
                | BinOp::SubAssign(_)
                | BinOp::MulAssign(_)
                | BinOp::DivAssign(_)
                | BinOp::RemAssign(_)
                | BinOp::BitXorAssign(_)
                | BinOp::BitAndAssign(_)
                | BinOp::BitOrAssign(_)
                | BinOp::ShlAssign(_)
                | BinOp::ShrAssign(_)
        ),
        Expr::Macro(m) => unit_macro(&m.mac),
        Expr::Paren(p) => same_with_semi(&p.expr),
        _ => false,
    }
}

/// Whether an expression names a place: a variable, a field, an element.
/// `place;` moves what is there and drops it, and `_ = place` does not, so
/// the two are not the same statement. For any other expression they are.
pub fn is_place(e: &Expr) -> bool {
    match e {
        Expr::Path(_) | Expr::Field(_) | Expr::Index(_) => true,
        Expr::Unary(u) => matches!(u.op, UnOp::Deref(_)),
        Expr::Paren(p) => is_place(&p.expr),
        Expr::Group(g) => is_place(&g.expr),
        _ => false,
    }
}

fn one_statement(e: Expr) -> Expr {
    Expr::Block(ExprBlock {
        attrs: Vec::new(),
        label: None,
        block: Block { brace_token: Default::default(), stmts: vec![Stmt::Expr(e, Some(Default::default()))] },
    })
}

/// One form for the body of a closure or a match arm. `{ expr }` and
/// `expr` are the same body, and so are `{}` and `()`. Where the value is
/// used, `{ expr; }` and `_ = expr` are a different one: they throw it away.
fn body_form(body: &mut Box<Expr>, value: bool) {
    if is_unit(body) {
        **body = Expr::Block(ExprBlock {
            attrs: Vec::new(),
            label: None,
            block: Block { brace_token: Default::default(), stmts: Vec::new() },
        });
        return;
    }
    if let Expr::Assign(a) = &mut **body
        && a.attrs.is_empty()
        && matches!(&*a.left, Expr::Paren(p) if matches!(*p.expr, Expr::Infer(_)))
        && !is_place(&a.right)
    {
        let right = match std::mem::replace(&mut *a.right, Expr::PLACEHOLDER) {
            Expr::Paren(p) => *p.expr,
            other => other,
        };
        **body = if value && !same_with_semi(&right) { one_statement(right) } else { right };
        return;
    }
    if let Expr::Block(b) = &mut **body
        && b.label.is_none()
        && b.attrs.is_empty()
        && b.block.stmts.len() == 1
        && let Stmt::Expr(inner, semi) = &mut b.block.stmts[0]
        && (semi.is_none() || !value || same_with_semi(inner))
    {
        let inner = std::mem::replace(inner, Expr::PLACEHOLDER);
        **body = inner;
    }
}

impl Normalizer {
    fn attributes(&mut self, attrs: &mut [Attribute]) {
        for a in attrs {
            self.visit_attribute_mut(a);
        }
    }

    /// A block. `value` says whether its value is used.
    fn block(&mut self, b: &mut Block, value: bool) {
        let first_last = first_possible_last(&b.stmts);
        let stmts = std::mem::take(&mut b.stmts);
        let mut out = Vec::with_capacity(stmts.len());
        for (i, s) in stmts.into_iter().enumerate() {
            let last_place = value && i >= first_last;
            match s {
                Stmt::Expr(e, semi) => {
                    // `_ = expr` throws a value away, as `expr;` does.
                    let (mut e, semi) = match e {
                        Expr::Assign(a) if a.attrs.is_empty() && matches!(*a.left, Expr::Infer(_)) && !is_place(&a.right) => {
                            (*a.right, true)
                        }
                        other => (other, semi.is_some()),
                    };
                    let is_value = last_place && !semi && !same_with_semi(&e);
                    self.statement(&mut e, is_value);
                    // `()` and a `;` on its own are no statements at all.
                    let empty = matches!(&e, Expr::Verbatim(tokens) if tokens.is_empty());
                    if !is_unit(&e) && !empty {
                        out.push(Stmt::Expr(e, (!is_value).then(Default::default)));
                    }
                }
                Stmt::Macro(mut m) => {
                    let is_value = last_place && m.semi_token.is_none() && !unit_macro(&m.mac);
                    self.attributes(&mut m.attrs);
                    self.visit_macro_mut(&mut m.mac);
                    let e = Expr::Macro(ExprMacro { attrs: m.attrs, mac: m.mac });
                    out.push(Stmt::Expr(e, (!is_value).then(Default::default)));
                }
                Stmt::Local(mut l) => {
                    self.attributes(&mut l.attrs);
                    self.visit_pat_mut(&mut l.pat);
                    if let Some(init) = &mut l.init {
                        self.visit_expr_mut(&mut init.expr);
                        // The block after `else` never ends, so it has no value.
                        if let Some((_, diverge)) = &mut init.diverge {
                            match &mut **diverge {
                                Expr::Block(b) => self.block(&mut b.block, false),
                                other => self.visit_expr_mut(other),
                            }
                        }
                    }
                    out.push(Stmt::Local(l));
                }
                mut other => {
                    self.visit_stmt_mut(&mut other);
                    out.push(other);
                }
            }
        }
        b.stmts = out;
    }

    /// An expression that is a statement, or the body of a match arm.
    /// `value` says whether its value is used.
    fn statement(&mut self, e: &mut Expr, value: bool) {
        match e {
            Expr::Block(b) => {
                self.attributes(&mut b.attrs);
                self.block(&mut b.block, value);
            }
            Expr::Unsafe(u) => {
                self.attributes(&mut u.attrs);
                self.block(&mut u.block, value);
            }
            Expr::Const(c) => {
                self.attributes(&mut c.attrs);
                self.block(&mut c.block, value);
            }
            Expr::If(i) => self.if_else(i, value),
            Expr::Match(m) => self.match_arms(m, value),
            _ => self.visit_expr_mut(e),
        }
    }

    fn if_else(&mut self, i: &mut ExprIf, value: bool) {
        self.attributes(&mut i.attrs);
        self.visit_expr_mut(&mut i.cond);
        // Without an `else` there is no value to speak of.
        self.block(&mut i.then_branch, value && i.else_branch.is_some());
        if let Some((_, other)) = &mut i.else_branch {
            match &mut **other {
                Expr::If(inner) => self.if_else(inner, value),
                Expr::Block(b) => self.block(&mut b.block, value),
                other => self.visit_expr_mut(other),
            }
        }
    }

    fn match_arms(&mut self, m: &mut ExprMatch, value: bool) {
        self.attributes(&mut m.attrs);
        self.visit_expr_mut(&mut m.expr);
        for arm in &mut m.arms {
            self.attributes(&mut arm.attrs);
            self.visit_pat_mut(&mut arm.pat);
            if let Some((_, guard)) = &mut arm.guard {
                self.visit_expr_mut(guard);
            }
            self.statement(&mut arm.body, value);
            body_form(&mut arm.body, value);
            arm.comma = Some(Default::default());
        }
    }
}

impl VisitMut for Normalizer {
    fn visit_expr_mut(&mut self, e: &mut Expr) {
        // Parentheses carry no meaning once the tree is built. Take them
        // off, then put one pair around every operand, so that two trees
        // print alike only if they have the same shape. They come off before
        // the operands are looked at, so each operand is wrapped once.
        loop {
            match e {
                Expr::Paren(p) if p.attrs.is_empty() => *e = std::mem::replace(&mut *p.expr, Expr::PLACEHOLDER),
                Expr::Group(g) => *e = std::mem::replace(&mut *g.expr, Expr::PLACEHOLDER),
                _ => break,
            }
        }
        visit_mut::visit_expr_mut(self, e);
        match e {
            Expr::Binary(b) => {
                paren(&mut b.left);
                paren(&mut b.right);
            }
            Expr::Assign(a) => {
                paren(&mut a.left);
                paren(&mut a.right);
            }
            Expr::Unary(u) => paren(&mut u.expr),
            Expr::Cast(c) => paren(&mut c.expr),
            Expr::Reference(r) => paren(&mut r.expr),
            Expr::RawAddr(r) => paren(&mut r.expr),
            Expr::Field(f) => paren(&mut f.base),
            Expr::MethodCall(m) => paren(&mut m.receiver),
            Expr::Call(c) => paren(&mut c.func),
            Expr::Index(i) => paren(&mut i.expr),
            Expr::Try(t) => paren(&mut t.expr),
            Expr::Await(a) => paren(&mut a.base),
            Expr::Let(l) => paren(&mut l.expr),
            Expr::Range(r) => {
                if let Some(start) = &mut r.start {
                    paren(start);
                }
                if let Some(end) = &mut r.end {
                    paren(end);
                }
            }
            Expr::Closure(c) => body_form(&mut c.body, true),
            _ => {}
        }
    }

    fn visit_type_mut(&mut self, t: &mut Type) {
        visit_mut::visit_type_mut(self, t);
        loop {
            match t {
                Type::Paren(p) => *t = std::mem::replace(&mut *p.elem, Type::Verbatim(TokenStream::new())),
                Type::Group(g) => *t = std::mem::replace(&mut *g.elem, Type::Verbatim(TokenStream::new())),
                _ => break,
            }
        }
    }

    fn visit_pat_mut(&mut self, p: &mut Pat) {
        while let Pat::Paren(inner) = p {
            let empty = Pat::Wild(PatWild { attrs: Vec::new(), underscore_token: Default::default() });
            *p = std::mem::replace(&mut *inner.pat, empty);
        }
        visit_mut::visit_pat_mut(self, p);
        match p {
            Pat::Reference(r) => paren_pat(&mut r.pat),
            Pat::Ident(i) => {
                if let Some((_, sub)) = &mut i.subpat {
                    paren_pat(sub);
                }
            }
            _ => {}
        }
    }

    // Where nothing says otherwise, the value of a block is used: it is an
    // initializer, an argument, the body of a closure.
    fn visit_block_mut(&mut self, b: &mut Block) {
        self.block(b, true);
    }

    fn visit_expr_if_mut(&mut self, i: &mut ExprIf) {
        self.if_else(i, true);
    }

    fn visit_expr_match_mut(&mut self, m: &mut ExprMatch) {
        self.match_arms(m, true);
    }

    // The body of a loop has no value.
    fn visit_expr_while_mut(&mut self, w: &mut ExprWhile) {
        self.attributes(&mut w.attrs);
        self.visit_expr_mut(&mut w.cond);
        self.block(&mut w.body, false);
    }

    fn visit_expr_for_loop_mut(&mut self, f: &mut ExprForLoop) {
        self.attributes(&mut f.attrs);
        self.visit_pat_mut(&mut f.pat);
        self.visit_expr_mut(&mut f.expr);
        self.block(&mut f.body, false);
    }

    fn visit_expr_loop_mut(&mut self, l: &mut ExprLoop) {
        self.attributes(&mut l.attrs);
        self.block(&mut l.body, false);
    }

    // The body of a function has a value when the function returns one.
    fn visit_item_fn_mut(&mut self, f: &mut ItemFn) {
        self.attributes(&mut f.attrs);
        self.visit_visibility_mut(&mut f.vis);
        self.visit_signature_mut(&mut f.sig);
        let value = !matches!(f.sig.output, ReturnType::Default);
        self.block(&mut f.block, value);
    }

    fn visit_impl_item_fn_mut(&mut self, f: &mut ImplItemFn) {
        self.attributes(&mut f.attrs);
        self.visit_visibility_mut(&mut f.vis);
        self.visit_signature_mut(&mut f.sig);
        let value = !matches!(f.sig.output, ReturnType::Default);
        self.block(&mut f.block, value);
    }

    fn visit_trait_item_fn_mut(&mut self, f: &mut TraitItemFn) {
        self.attributes(&mut f.attrs);
        self.visit_signature_mut(&mut f.sig);
        let value = !matches!(f.sig.output, ReturnType::Default);
        if let Some(body) = &mut f.default {
            self.block(body, value);
        }
    }

    // `S { a }` is `S { a: a }`, in a pattern and in a value.
    fn visit_field_pat_mut(&mut self, f: &mut FieldPat) {
        visit_mut::visit_field_pat_mut(self, f);
        f.colon_token = Some(Default::default());
    }

    fn visit_field_value_mut(&mut self, f: &mut FieldValue) {
        visit_mut::visit_field_value_mut(self, f);
        f.colon_token = Some(Default::default());
    }

    fn visit_generics_mut(&mut self, g: &mut Generics) {
        visit_mut::visit_generics_mut(self, g);
        if let Some(clause) = &mut g.where_clause {
            clause.predicates.pop_punct();
        }
        if g.where_clause.as_ref().is_some_and(|w| w.predicates.is_empty()) {
            g.where_clause = None;
        }
    }

    fn visit_type_path_mut(&mut self, t: &mut TypePath) {
        visit_mut::visit_type_path_mut(self, t);
        // `Vec::<u8>` in a type is `Vec<u8>`.
        for segment in &mut t.path.segments {
            if let PathArguments::AngleBracketed(args) = &mut segment.arguments {
                args.colon2_token = None;
            }
        }
    }

    // The `;` after a macro used as an item goes with its delimiter.
    fn visit_item_macro_mut(&mut self, m: &mut ItemMacro) {
        visit_mut::visit_item_macro_mut(self, m);
        m.semi_token = None;
    }

    fn visit_impl_item_macro_mut(&mut self, m: &mut ImplItemMacro) {
        visit_mut::visit_impl_item_macro_mut(self, m);
        m.semi_token = None;
    }

    fn visit_trait_item_macro_mut(&mut self, m: &mut TraitItemMacro) {
        visit_mut::visit_trait_item_macro_mut(self, m);
        m.semi_token = None;
    }

    fn visit_foreign_item_macro_mut(&mut self, m: &mut ForeignItemMacro) {
        visit_mut::visit_foreign_item_macro_mut(self, m);
        m.semi_token = None;
    }

    fn visit_macro_mut(&mut self, m: &mut Macro) {
        // Square brackets mark tokens that were not read; see `write`.
        m.delimiter = MacroDelimiter::Bracket(Default::default());
        // A macro sees tokens, so its arguments are compared as tokens. The
        // standard macros that take expressions are the exception: their
        // arguments are compared as expressions.
        let name = m.path.get_ident().map(|name| name.to_string());
        let matches = name.as_deref() == Some("matches");
        if !matches && !name.is_some_and(|name| rustim::resolve::BUILTINS.contains(&name.as_str())) {
            return;
        }
        // `matches!(subject, pattern if guard)`. Its pattern is read as one
        // even where the tokens would make an expression too: `3.. if P {}`
        // is not `3..(if P {})`.
        let matches_form = |input: parse::ParseStream| {
            let subject: Expr = input.parse()?;
            input.parse::<Token![,]>()?;
            let pat = Pat::parse_multi_with_leading_vert(input)?;
            let guard = if input.peek(Token![if]) {
                input.parse::<Token![if]>()?;
                Some(input.parse::<Expr>()?)
            } else {
                None
            };
            input.parse::<Option<Token![,]>>()?;
            Ok((subject, pat, guard))
        };
        if matches && let Ok((mut subject, mut pat, guard)) = m.parse_body_with(matches_form) {
            self.visit_expr_mut(&mut subject);
            self.visit_pat_mut(&mut pat);
            let mut tokens = quote::quote!(#subject, #pat);
            if let Some(mut guard) = guard {
                self.visit_expr_mut(&mut guard);
                tokens.extend(quote::quote!(if #guard));
            }
            m.tokens = tokens;
            m.delimiter = MacroDelimiter::Paren(Default::default());
        } else if let Ok(mut args) = m.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated) {
            let mut tokens = TokenStream::new();
            for arg in args.iter_mut() {
                self.visit_expr_mut(arg);
                arg.to_tokens(&mut tokens);
                tokens.extend(quote::quote!(,));
            }
            m.tokens = tokens;
            m.delimiter = MacroDelimiter::Paren(Default::default());
        } else if let Ok((mut value, mut count)) = m.parse_body_with(|input: parse::ParseStream| {
            // `vec![value; count]`.
            let value: Expr = input.parse()?;
            input.parse::<Token![;]>()?;
            let count: Expr = input.parse()?;
            Ok((value, count))
        }) {
            self.visit_expr_mut(&mut value);
            self.visit_expr_mut(&mut count);
            m.tokens = quote::quote!(#value ; #count);
            m.delimiter = MacroDelimiter::Paren(Default::default());
        }
    }

    // `1.` is `1.0`.
    fn visit_lit_float_mut(&mut self, l: &mut LitFloat) {
        let text = l.to_string();
        if text.ends_with('.') {
            *l = LitFloat::new(&format!("{text}0"), l.span());
        }
    }

    // A string is its value, however it was escaped or broken over lines.
    fn visit_lit_str_mut(&mut self, l: &mut LitStr) {
        if l.suffix().is_empty() {
            *l = LitStr::new(&l.value(), l.span());
        }
    }

    fn visit_attribute_mut(&mut self, a: &mut Attribute) {
        // A doc comment is its text, however the text was quoted.
        if a.path().is_ident("doc")
            && let Meta::NameValue(nv) = &mut a.meta
            && let Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) = &mut nv.value
        {
            // Spaces at the end of a line say nothing, except two or more,
            // which are a line break in Markdown.
            let value: Vec<String> = text
                .value()
                .split('\n')
                .map(|l| if is_hard_break(l) { format!("{}  ", l.trim_end()) } else { l.trim_end().to_string() })
                .collect();
            *text = LitStr::new(&value.join("\n"), text.span());
            return;
        }
        // `#[must_use = "text"]`: the text is a string like any other.
        visit_mut::visit_attribute_mut(self, a);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(rust: &str) -> String {
        item(&syn::parse_str::<Item>(rust).unwrap())
    }

    fn same(a: &str, b: &str) {
        assert_eq!(form(a), form(b), "{a}\n{b}");
    }

    fn different(a: &str, b: &str) {
        assert_ne!(form(a), form(b), "{a}\n{b}");
    }

    #[test]
    fn what_cannot_change_a_program_is_allowed() {
        same("fn f() { g((a), b,) }", "fn f() { g(a, b); }");
        same("fn f() -> u8 { if a { 1 } else { 2 } }", "fn f() -> u8 { (if (a) { 1 } else { 2 }) }");
        same("fn f() { xs.iter().map(|x| { x + 1 }); }", "fn f() { xs.iter().map(|x| x + 1); }");
        same("fn f(s: S) { let S { a } = s; }", "fn f(s: S) { let S { a: a } = s; }");
        same("fn f() { println!(\"{}\", a,); }", "fn f() { println!(\"{}\", a) }");
        same("struct S<T,> { a: Vec::<T>, }", "struct S<T> { a: Vec<T> }");
    }

    #[test]
    fn a_last_semicolon_is_free_where_no_value_is_used() {
        same("fn f() { g() }", "fn f() { g(); }");
        same("fn f() -> u8 { for x in xs { g(x) } 1 }", "fn f() -> u8 { for x in xs { g(x); } 1 }");
        same("fn f() -> u8 { if a { g() } 1 }", "fn f() -> u8 { if a { g(); }; 1 }");
        same("fn f() { match a { A => { g(); } B => {} } }", "fn f() { match a { A => g(), B => (), } }");
        // It never returns, or is `()` by its form: with `;` or without.
        same("fn f() -> u8 { return 1; }", "fn f() -> u8 { return 1 }");
        same("fn f() -> u8 { match a { A => 1, B => { panic!(\"b\"); } } }", "fn f() -> u8 { match a { A => 1, B => panic!(\"b\"), } }");
        same("fn f(v: &mut u8) { let g = || { *v += 1; }; }", "fn f(v: &mut u8) { let g = || *v += 1; }");
        // In parentheses too.
        same("fn f() -> u8 { if a { (return 1) } else { 2 } }", "fn f() -> u8 { if a { return 1; } else { 2 } }");
    }

    #[test]
    fn a_last_semicolon_counts_where_the_value_is_used() {
        different("fn f() -> u8 { g() }", "fn f() -> u8 { g(); }");
        different("fn f() { let a = { g() }; }", "fn f() { let a = { g(); }; }");
        different("fn f() { xs.for_each(|x| { set.insert(x); }); }", "fn f() { xs.for_each(|x| set.insert(x)); }");
        different("fn f() -> u8 { match a { A => { g(); } B => {} } }", "fn f() -> u8 { match a { A => g(), B => (), } }");
        different("fn f() -> R { m!(a); }", "fn f() -> R { m!(a) }");
        // Saying that a value is thrown away is the same as `;`.
        same("fn f() { xs.for_each(|x| { set.insert(x); }); }", "fn f() { xs.for_each(|x| _ = set.insert(x)); }");
        same("fn f() -> R { g(); }", "fn f() -> R { _ = g() }");
        same("fn f() -> R { m!(a); }", "fn f() -> R { m!(a); () }");
        // But not for a variable: `guard;` moves it and drops it here.
        different("fn f(guard: G) { let g = || { guard; }; }", "fn f(guard: G) { let g = || _ = guard; }");
        different("fn f(guard: G) -> R { guard.0; }", "fn f(guard: G) -> R { _ = guard.0 }");
    }

    #[test]
    fn under_cfg_an_earlier_block_can_be_the_value() {
        let two = |first: &str| format!("fn f() -> u32 {{ #[cfg(a)] {{ {first} }} #[cfg(not(a))] {{ w }} }}");
        different(&two("v"), &two("v;"));
        // Not when a statement without `#[cfg]` follows.
        same("fn f() -> u32 { #[cfg(a)] { v() } 1 }", "fn f() -> u32 { #[cfg(a)] { v(); } 1 }");
    }

    #[test]
    fn the_second_argument_of_matches_is_a_pattern() {
        // `3.. if P {}` reads as the expression `3..(if P {})` too, and
        // `..=3 | 7` as `..=(3 | 7)`.
        same("fn f() -> bool { matches!(n, 3.. if P {}) }", "fn f() -> bool { matches!(n, 3.. if (P {})) }");
        same("fn f() -> bool { matches!(n, ..=3 | 7) }", "fn f() -> bool { matches!(n, (..=3) | 7) }");
        different("fn f() -> bool { matches!(n, 3.. if a) }", "fn f() -> bool { matches!(n, 3..) }");
    }

    #[test]
    fn a_macro_sees_every_token() {
        different("static M: [bool; 2] = flags![0, 1,];", "static M: [bool; 2] = flags![0, 1];");
        different("fn f() { check!((a)); }", "fn f() { check!(a); }");
        different("fn f() { check!(a, format!(\"{}\", b,)); }", "fn f() { check!(a, format!(\"{}\", b)); }");
        different("macro_rules! m { ($($x:expr,)*) => {}; }", "macro_rules! m { ($($x:expr),*) => {}; }");
        // Which brackets hold the tokens is not something it sees.
        same("fn f() { check![a, b]; }", "fn f() { check!(a, b); }");
        // An attribute's list may lose the comma that a line break left.
        same("#[derive(Debug, Clone,)] struct S;", "#[derive(Debug, Clone)] struct S;");
    }
}
