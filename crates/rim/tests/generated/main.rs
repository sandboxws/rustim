//! Programs made at random, checked against a model of the spec.
//!
//! Each case is a program made from a seed and written twice (see `model`):
//! as Rustim, and as the Rust that docs/spec.md says the Rustim means. The
//! compiler's Rust must be the same program as the model's, by the test of
//! sameness that `rim import` uses (`normalize`). The formatter must keep
//! the program, the source map must find each name both ways, and each type
//! that rustc would quote in a message must be respelled as Rustim that
//! means it.
//!
//! The run is the same every time. `RIM_GENERATED=100000` runs that many
//! cases (the default is small enough for every test run),
//! `RIM_GENERATED_SEED` starts somewhere else, and `RIM_GENERATED_THREADS`
//! sets how many threads check them (half the cores by default). A failing
//! case is made as small as it will go and written to
//! `target/generated/case-<n>/`. The cases in `tests/generated/` are bugs
//! found this way, and run first.

#[allow(dead_code)]
#[path = "../../src/import/normalize.rs"]
mod normalize;

mod model;

use model::Case;
use proc_macro2::Span;
use std::cell::RefCell;
use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};
use syn::punctuated::Punctuated;
use syn::visit_mut::{self, VisitMut};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A property that a case breaks.
struct Failure {
    what: &'static str,
    /// The same for two cases that fail the same way.
    key: String,
    detail: String,
}

fn failure(what: &'static str, detail: String) -> Failure {
    Failure { what, key: String::new(), detail }
}

thread_local! {
    /// Where the last panic on this thread happened.
    static PANICKED_AT: RefCell<String> = const { RefCell::new(String::new()) };
}

fn quietly<T>(what: &'static str, f: impl FnOnce() -> T) -> Result<T, Failure> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        let at = PANICKED_AT.with(|p| p.borrow().clone());
        Failure { what, key: at.clone(), detail: format!("{message}\nat {at}") }
    })
}

fn rejected(what: &'static str, src: &str, diag: &rustim::Diag) -> Failure {
    let (line, col) = rustim::line_col(src, diag.span.start);
    let text = src.lines().nth(line - 1).unwrap_or_default();
    Failure { what, key: diag.message.clone(), detail: format!("{}\nat line {line}, column {col}: {text}", diag.message) }
}

/// The macros whose first argument is a format string.
const FORMATS: &[&str] = &["print", "println", "eprint", "eprintln", "format", "panic", "unreachable", "todo", "unimplemented"];

/// Two spellings of Rust in one form, where the normalizer would tell them
/// apart and the spec does not.
///
/// Format strings: each placeholder numbered in order, with an argument of
/// its own. Spec 9 says which code is an argument and which name stays in
/// the string; where the Rust puts an argument and how it numbers it are
/// its own business.
#[derive(Default)]
struct Canonical {
    /// Names a string captures that Rust does not allow there.
    problems: Vec<String>,
}

impl Canonical {
    fn canonical(&mut self, args: &[syn::Expr]) -> Option<Vec<syn::Expr>> {
        let Some(syn::Expr::Lit(syn::ExprLit { lit: syn::Lit::Str(text), .. })) = args.first() else { return None };
        let mut positional = Vec::new();
        let mut named: Vec<(String, syn::Expr)> = Vec::new();
        for a in &args[1..] {
            let name = match a {
                syn::Expr::Assign(assign) => match &*assign.left {
                    syn::Expr::Path(p) => p.path.get_ident().map(|n| (n.to_string(), (*assign.right).clone())),
                    _ => None,
                },
                _ => None,
            };
            match name {
                Some(name) => named.push(name),
                None if named.is_empty() => positional.push(a.clone()),
                None => return None,
            }
        }
        let mut used = vec![false; positional.len()];
        let mut used_named = vec![false; named.len()];
        let mut out = String::new();
        let mut resolved: Vec<syn::Expr> = Vec::new();
        let mut next = 0;
        let chars: Vec<char> = text.value().chars().collect();
        let mut i = 0;
        while i < chars.len() {
            match chars[i] {
                '{' if chars.get(i + 1) == Some(&'{') => {
                    out.push_str("{{");
                    i += 2;
                }
                '}' if chars.get(i + 1) == Some(&'}') => {
                    out.push_str("}}");
                    i += 2;
                }
                '{' => {
                    let close = chars[i..].iter().position(|&c| c == '}')? + i;
                    let inside: String = chars[i + 1..close].iter().collect();
                    let (arg, spec) = match inside.split_once(':') {
                        Some((arg, spec)) => (arg.trim(), Some(spec)),
                        None => (inside.trim(), None),
                    };
                    if spec.is_some_and(|s| s.contains('$') || s.contains('*')) {
                        return None;
                    }
                    let value = if arg.is_empty() {
                        let v = positional.get(next)?.clone();
                        used[next] = true;
                        next += 1;
                        v
                    } else if let Ok(k) = arg.parse::<usize>() {
                        let v = positional.get(k)?.clone();
                        used[k] = true;
                        v
                    } else if let Some(k) = named.iter().position(|(n, _)| n == arg) {
                        used_named[k] = true;
                        named[k].1.clone()
                    } else {
                        // Rust looks a name up as a raw identifier: `{type}`
                        // is `r#type`, and `{true}` is `r#true`, no value.
                        // The words that cannot be raw are read as paths:
                        // `{self}`, `{Self}`, `{crate}` and `{super}`.
                        let word = arg.chars().all(|c| c.is_alphanumeric() || c == '_')
                            && arg.chars().next().is_some_and(|c| !c.is_ascii_digit());
                        if !word || matches!(arg, "_" | "true" | "false") {
                            self.problems.push(format!("the string {:?} takes `{arg}` from the scope, which Rust cannot", text.value()));
                            return None;
                        }
                        let plain = syn::parse_str::<syn::Ident>(arg).is_ok() && !model::rust::RUST_ONLY.contains(&arg);
                        let ident = if matches!(arg, "self" | "Self" | "crate" | "super") || plain {
                            proc_macro2::Ident::new(arg, Span::call_site())
                        } else {
                            proc_macro2::Ident::new_raw(arg, Span::call_site())
                        };
                        syn::Expr::Path(syn::ExprPath { attrs: Vec::new(), qself: None, path: ident.into() })
                    };
                    out.push_str(&format!("{{{}{}}}", resolved.len(), spec.map(|s| format!(":{s}")).unwrap_or_default()));
                    resolved.push(value);
                    i = close + 1;
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        let mut all = vec![syn::Expr::Lit(syn::ExprLit {
            attrs: Vec::new(),
            lit: syn::Lit::Str(syn::LitStr::new(&out, Span::call_site())),
        })];
        all.extend(resolved);
        // What nothing refers to stays, in its place.
        all.extend(positional.into_iter().zip(used).filter(|(_, u)| !u).map(|(e, _)| e));
        for ((name, e), u) in named.into_iter().zip(used_named) {
            if !u {
                let name = proc_macro2::Ident::new(&name, Span::call_site());
                all.push(syn::parse_quote!(#name = #e));
            }
        }
        Some(all)
    }
}

impl Canonical {
    /// A macro that is not a builtin. In parentheses or brackets it takes
    /// Rustim expressions (spec 9), each compared as an expression, in a
    /// string of its own; in braces it takes tokens, which are compared as
    /// they are. A word first says which brackets it was called with, which
    /// `normalize` leaves out.
    fn other_macro(&mut self, m: &mut syn::Macro) {
        let (marker, listed) = match m.delimiter {
            syn::MacroDelimiter::Paren(_) => ("in_parentheses", true),
            syn::MacroDelimiter::Bracket(_) => ("in_brackets", true),
            syn::MacroDelimiter::Brace(_) => ("in_braces", false),
        };
        let marker = proc_macro2::Ident::new(marker, Span::call_site());
        let text = |c: &mut Canonical, mut e: syn::Expr| {
            c.visit_expr_mut(&mut e);
            let mut item: syn::ItemConst = syn::parse_quote!(const _: () = (););
            item.expr = Box::new(e);
            syn::LitStr::new(&normalize::item(&syn::Item::Const(item)), Span::call_site())
        };
        if listed && let Ok(args) = m.parse_body_with(Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated) {
            let comma = args.trailing_punct().then(|| quote::quote!(,));
            let args: Vec<syn::LitStr> = args.into_iter().map(|e| text(self, e)).collect();
            m.tokens = quote::quote!(#marker #(#args),* #comma);
            return;
        }
        if listed
            && let Ok((value, count)) = m.parse_body_with(|input: syn::parse::ParseStream| {
                let value: syn::Expr = input.parse()?;
                input.parse::<syn::Token![;]>()?;
                let count: syn::Expr = input.parse()?;
                Ok((value, count))
            })
        {
            let (value, count) = (text(self, value), text(self, count));
            m.tokens = quote::quote!(#marker #value ; #count);
            return;
        }
        let tokens = std::mem::take(&mut m.tokens);
        m.tokens = quote::quote!(#marker #tokens);
    }
}

impl VisitMut for Canonical {
    fn visit_macro_mut(&mut self, m: &mut syn::Macro) {
        let builtin = |name: &str| name == "matches" || rustim::resolve::BUILTINS.contains(&name);
        let Some(name) = m.path.get_ident().map(|i| i.to_string()).filter(|name| builtin(name)) else {
            return self.other_macro(m);
        };
        if name == "matches" {
            let parsed = m.parse_body_with(|input: syn::parse::ParseStream| {
                let subject: syn::Expr = input.parse()?;
                input.parse::<syn::Token![,]>()?;
                let pat = syn::Pat::parse_multi_with_leading_vert(input)?;
                let guard = if input.peek(syn::Token![if]) {
                    input.parse::<syn::Token![if]>()?;
                    Some(input.parse::<syn::Expr>()?)
                } else {
                    None
                };
                input.parse::<Option<syn::Token![,]>>()?;
                Ok((subject, pat, guard))
            });
            if let Ok((mut subject, pat, guard)) = parsed {
                self.visit_expr_mut(&mut subject);
                let mut tokens = quote::quote!(#subject, #pat);
                if let Some(mut guard) = guard {
                    self.visit_expr_mut(&mut guard);
                    tokens.extend(quote::quote!(if #guard));
                }
                m.tokens = tokens;
            }
            return;
        }
        if let Ok(args) = m.parse_body_with(Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated) {
            let mut args: Vec<syn::Expr> = args.into_iter().collect();
            for a in &mut args {
                self.visit_expr_mut(a);
            }
            if FORMATS.contains(&name.as_str())
                && let Some(canonical) = self.canonical(&args)
            {
                args = canonical;
            }
            m.tokens = quote::quote!(#(#args),*);
        } else if let Ok((mut value, mut count)) = m.parse_body_with(|input: syn::parse::ParseStream| {
            let value: syn::Expr = input.parse()?;
            input.parse::<syn::Token![;]>()?;
            let count: syn::Expr = input.parse()?;
            Ok((value, count))
        }) {
            self.visit_expr_mut(&mut value);
            self.visit_expr_mut(&mut count);
            m.tokens = quote::quote!(#value ; #count);
        }
    }

    // `(if a { 1 } else { 2 });` is the statement `if a { 1; } else { 2; }`:
    // the parentheses only keep Rust from reading the `if` as a statement
    // before it sees the rest. Without them the comparison reads each the
    // same way, as a statement or as a block's value by where it stands.
    // `_ = (if ...)` is the same: the normalizer reads `_ = e` as `e;`.
    fn visit_block_mut(&mut self, b: &mut syn::Block) {
        for s in &mut b.stmts {
            if let syn::Stmt::Expr(e, _) = s {
                unwrap_statement(e);
                if let syn::Expr::Assign(a) = e
                    && matches!(*a.left, syn::Expr::Infer(_))
                {
                    unwrap_statement(&mut a.right);
                }
            }
        }
        visit_mut::visit_block_mut(self, b);
    }

    // The body of an arm is a statement or a value, as a block's last line.
    fn visit_arm_mut(&mut self, arm: &mut syn::Arm) {
        unwrap_statement(&mut arm.body);
        visit_mut::visit_arm_mut(self, arm);
    }

    // `else { if ... }` with nothing else in the block is `else if ...`.
    fn visit_expr_if_mut(&mut self, i: &mut syn::ExprIf) {
        if let Some((_, other)) = &mut i.else_branch
            && let syn::Expr::Block(b) = &mut **other
            && b.attrs.is_empty()
            && b.label.is_none()
            && let [syn::Stmt::Expr(syn::Expr::If(inner), None)] = &b.block.stmts[..]
        {
            **other = syn::Expr::If(inner.clone());
        }
        visit_mut::visit_expr_if_mut(self, i);
    }
}

/// An `if`, `match`, block or `const` block in parentheses, without them.
fn unwrap_statement(e: &mut syn::Expr) {
    let mut inner = &*e;
    while let syn::Expr::Paren(p) = inner
        && p.attrs.is_empty()
    {
        inner = &p.expr;
    }
    let block_like = matches!(
        inner,
        syn::Expr::If(_)
            | syn::Expr::Match(_)
            | syn::Expr::Block(_)
            | syn::Expr::Unsafe(_)
            | syn::Expr::Const(_)
            | syn::Expr::Loop(_)
            | syn::Expr::While(_)
            | syn::Expr::ForLoop(_)
    );
    if block_like && !std::ptr::eq(inner, e) {
        *e = inner.clone();
    }
}

/// Where two texts part, with a little of each around it.
fn parting(a: &str, b: &str) -> String {
    let same = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let from = same.saturating_sub(60);
    let part = |text: &str| text.chars().skip(from).take(160).collect::<String>();
    format!("they part here:\n  model:    …{}\n  compiler: …{}", part(a), part(b))
}

/// Whether the emitted Rust is the program the model wrote.
fn same_program(model: &syn::File, emitted: &syn::File) -> Result<(), String> {
    let (a, b) = (normalize::attrs(&model.attrs), normalize::attrs(&emitted.attrs));
    if a != b {
        return Err(format!("the attributes of the file differ:\n  model:    {a}\n  compiler: {b}"));
    }
    if model.items.len() != emitted.items.len() {
        return Err(format!("the model has {} items, the compiler wrote {}", model.items.len(), emitted.items.len()));
    }
    for (m, e) in model.items.iter().zip(&emitted.items) {
        let mut canonical = Canonical::default();
        let (mut m, mut e) = (m.clone(), e.clone());
        canonical.visit_item_mut(&mut m);
        let model_problems = canonical.problems.len();
        canonical.visit_item_mut(&mut e);
        if canonical.problems.len() > model_problems {
            return Err(canonical.problems[model_problems..].join("\n"));
        }
        let (m, e) = (normalize::item(&m), normalize::item(&e));
        if m != e {
            return Err(parting(&m, &e));
        }
    }
    Ok(())
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Each name the printer wrote, found in the Rust by the source map and
/// back again.
fn names_map(rim: &str, out: &rustim::Output, names: &[(usize, String)]) -> Result<(), Failure> {
    for (at, name) in names {
        let (line, col) = rustim::line_col(rim, *at);
        let place = format!("`{name}` at line {line}, column {col}");
        let found = quietly("the source map panicked", || out.map.to_generated(rim, &out.rust, *at))?;
        let Some(g) = found else {
            return Err(failure("the source map does not find a name in the Rust", place));
        };
        let there = out.rust.get(g..).is_some_and(|r| r.starts_with(name.as_str()))
            && !out.rust[..g].chars().next_back().is_some_and(is_word)
            && !out.rust[g + name.len()..].chars().next().is_some_and(is_word);
        if !there {
            let found: String = out.rust.get(g..).unwrap_or_default().chars().take(30).collect();
            return Err(failure("the source map finds another name in the Rust", format!("{place} goes to {found:?}")));
        }
        let back = quietly("the source map panicked", || out.map.to_source(rim, &out.rust, g))?;
        if back.map(|s| s.start) != Some(*at) {
            return Err(failure("the source map does not come back to a name", format!("{place} comes back to {back:?}")));
        }
    }
    Ok(())
}

/// The words of a text that label comments: `k0`, `k1`, ...
fn labels(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|w| w.len() > 1 && w.starts_with('k') && w[1..].bytes().all(|b| b.is_ascii_digit()))
}

/// Spec 2: comments are carried over. Each label of a comment the printer
/// wrote is in `text` once: none is lost, and none is written twice.
fn comments_once(labels_written: &[String], text: &str, lost: &'static str, twice: &'static str) -> Result<(), Failure> {
    let mut counts = std::collections::HashMap::new();
    for w in labels(text) {
        *counts.entry(w).or_insert(0) += 1;
    }
    let labels = labels_written;
    for label in labels {
        match counts.get(label.as_str()).copied().unwrap_or(0) {
            1 => {}
            0 => return Err(failure(lost, format!("`{label}`"))),
            n => return Err(failure(twice, format!("`{label}`, {n} times"))),
        }
    }
    Ok(())
}

/// A case takes this long at most, without optimizations.
const SLOW: Duration = Duration::from_secs(10);

/// Every property of one case: a single-file program when `script` says so.
fn check(rim: &str, model_rust: &str, names: &[(usize, String)], comments: &[String], script: bool) -> Result<(), Failure> {
    let compile = |src: &str| if script { rustim::compile_script(src) } else { rustim::compile(src) };
    let started = Instant::now();
    let model = syn::parse_file(model_rust).map_err(|e| failure("the model's Rust does not parse (a bug of the model)", e.to_string()))?;
    let out = quietly("the compiler panicked", || compile(rim))?
        .map_err(|d| rejected("the compiler rejects the program", rim, &d))?;
    let emitted = syn::parse_file(&out.rust).map_err(|e| failure("the compiler's Rust does not parse", e.to_string()))?;
    same_program(&model, &emitted).map_err(|d| failure("the compiler's Rust is another program", d))?;
    names_map(rim, &out, names)?;
    comments_once(comments, &out.rust, "the Rust loses a comment", "the Rust has a comment twice")?;
    let formatted = quietly("the formatter panicked", || rustim::fmt::format(rim))?
        .map_err(|d| rejected("the formatter rejects the program", rim, &d))?;
    comments_once(comments, &formatted, "the formatter loses a comment", "the formatter writes a comment twice")?;
    let again = quietly("the formatter panicked on its own output", || rustim::fmt::format(&formatted))?
        .map_err(|d| rejected("the formatter rejects its own output", &formatted, &d))?;
    if again != formatted {
        return Err(failure("formatting twice is not formatting once", format!("once:\n{formatted}\ntwice:\n{again}")));
    }
    let after = quietly("the compiler panicked on formatted text", || compile(&formatted))?
        .map_err(|d| rejected("the compiler rejects the formatted program", &formatted, &d))?;
    comments_once(comments, &after.rust, "the Rust of the formatted program loses a comment", "the Rust of the formatted program has a comment twice")?;
    let after = syn::parse_file(&after.rust).map_err(|e| failure("the compiler's Rust does not parse", e.to_string()))?;
    same_program(&model, &after).map_err(|d| failure("formatting changed the program", format!("{d}\nformatted:\n{formatted}")))?;
    if started.elapsed() > SLOW {
        return Err(failure("a case took too long", format!("{:?}", started.elapsed())));
    }
    Ok(())
}

/// Where types were: the generic parameters and predicates in scope there,
/// and the types, which a function of the same generic parameters takes as
/// parameters, returns, or gives its `let`s.
struct Probe<'a> {
    generics: Vec<model::ast::GenericParam>,
    preds: Vec<model::ast::Pred>,
    params: Vec<&'a model::ast::Type>,
    ret: Option<&'a model::ast::Type>,
    lets: Vec<&'a model::ast::Type>,
}

impl<'a> Probe<'a> {
    fn new(generics: Vec<model::ast::GenericParam>, preds: Vec<model::ast::Pred>, params: Vec<&'a model::ast::Type>) -> Self {
        Probe { generics, preds, params, ret: None, lets: Vec::new() }
    }

    /// A function's types, with the generic parameters of the items it is in.
    fn of_fn(f: &'a model::ast::Func, generics: &[model::ast::GenericParam], preds: &[model::ast::Pred]) -> Self {
        use model::ast::{Body, Receiver};
        let mut params = Vec::new();
        if let Some(Receiver::Typed(t)) = &f.receiver {
            params.push(t);
        }
        params.extend(f.params.iter().map(|p| &p.ty));
        let lets = match &f.body {
            Body::Block(b) => lets(&b.stmts),
            _ => Vec::new(),
        };
        Probe { generics: merged(generics, &f.generics), preds: [preds, &f.preds].concat(), params, ret: f.ret.as_ref(), lets }
    }

    fn is_empty(&self) -> bool {
        self.params.is_empty() && self.ret.is_none() && self.lets.is_empty()
    }
}

/// The types that the `let`s of a block, or of a program, give.
fn lets(stmts: &[model::ast::Stmt]) -> Vec<&model::ast::Type> {
    stmts
        .iter()
        .filter_map(|s| match s {
            model::ast::Stmt::Let { ty: Some(t), .. } => Some(t),
            _ => None,
        })
        .collect()
}

/// The generic parameters of an item and of one inside it as one list, as
/// a function declares them: lifetimes first, and without defaults.
fn merged(outer: &[model::ast::GenericParam], inner: &[model::ast::GenericParam]) -> Vec<model::ast::GenericParam> {
    use model::ast::GenericParam;
    let lifetime = |g: &&GenericParam| matches!(g, GenericParam::Lifetime(..));
    let all = || outer.iter().chain(inner);
    all()
        .filter(lifetime)
        .chain(all().filter(|g| !lifetime(g)))
        .map(|g| match g {
            GenericParam::Type(n, bounds, _) => GenericParam::Type(n.clone(), bounds.clone(), None),
            GenericParam::Const(n, t, _) => GenericParam::Const(n.clone(), t.clone(), None),
            other => other.clone(),
        })
        .collect()
}

/// The types of the members of a type, trait or impl.
fn member_probes<'a>(
    out: &mut Vec<Probe<'a>>,
    generics: &[model::ast::GenericParam],
    preds: &[model::ast::Pred],
    members: &'a [model::ast::Member],
) {
    use model::ast::Member;
    let mut types = Vec::new();
    for m in members {
        match m {
            Member::Fn(f) | Member::Op(f) => out.push(Probe::of_fn(f, generics, preds)),
            Member::Const { ty, .. } => types.push(ty),
            Member::Type { value: Some(t), .. } => types.push(t),
            Member::Type { value: None, .. } | Member::Raw(_) | Member::Macro(..) => {}
        }
    }
    out.push(Probe::new(generics.to_vec(), preds.to_vec(), types));
}

/// Every place of the file with types in it: those of its items, wherever
/// they stand, and of a program's `let`s.
fn probes<'a>(items: &'a [model::ast::Item], script: Option<&'a [model::ast::Stmt]>) -> Vec<Probe<'a>> {
    let mut out = Vec::new();
    item_probes(items, &mut out);
    if let Some(stmts) = script {
        out.push(Probe { lets: lets(stmts), ..Probe::new(Vec::new(), Vec::new(), Vec::new()) });
    }
    out.retain(|p| !p.is_empty());
    out
}

/// The places with types in them of some items, those of modules too.
fn item_probes<'a>(items: &'a [model::ast::Item], out: &mut Vec<Probe<'a>>) {
    use model::ast::{ForeignKind, Item, Shape, VariantShape};
    for item in items {
        match item {
            Item::Fn(f) => out.push(Probe::of_fn(f, &[], &[])),
            Item::Type(t) => {
                let generics = merged(&t.generics, &[]);
                let mut fields = Vec::new();
                match &t.shape {
                    Shape::Fields(fs) | Shape::Union(fs) => fields.extend(fs.iter().map(|f| &f.ty)),
                    Shape::Tuple(ts) => fields.extend(ts.iter().map(|(_, t)| t)),
                    Shape::Enum(vs) => {
                        for v in vs {
                            match &v.shape {
                                VariantShape::Tuple(ts) => fields.extend(ts),
                                VariantShape::Fields(fs) => fields.extend(fs.iter().map(|f| &f.ty)),
                                VariantShape::Unit => {}
                            }
                        }
                    }
                    Shape::Unit | Shape::Braces => {}
                }
                out.push(Probe::new(generics.clone(), t.preds.clone(), fields));
                member_probes(out, &generics, &t.preds, &t.members);
                for imp in &t.impls {
                    let preds = [&t.preds[..], &imp.preds].concat();
                    member_probes(out, &merged(&t.generics, &imp.generics), &preds, &imp.members);
                }
            }
            Item::Trait(tr) => {
                member_probes(out, &merged(&tr.generics, &[]), &tr.preds, &tr.members);
                if let Some(t) = &tr.for_ty {
                    out.push(Probe::new(merged(&tr.generics, &[]), tr.preds.clone(), vec![t]));
                }
            }
            Item::Impl(imp) => {
                out.push(Probe::new(imp.generics.clone(), imp.preds.clone(), vec![&imp.self_ty]));
                member_probes(out, &imp.generics, &imp.preds, &imp.members);
            }
            Item::Value(v) => out.push(Probe::new(Vec::new(), Vec::new(), vec![&v.ty])),
            Item::Alias(a) => out.push(Probe::new(merged(&a.generics, &[]), a.preds.clone(), vec![&a.ty])),
            Item::Mod(m) => item_probes(&m.items, out),
            Item::Extern(b) => {
                for f in &b.items {
                    match &f.kind {
                        ForeignKind::Fn { params, ret, .. } => {
                            let tys = params.iter().map(|(_, t)| t).chain(ret);
                            out.push(Probe::new(Vec::new(), Vec::new(), tys.collect()));
                        }
                        ForeignKind::Static { ty, .. } => out.push(Probe::new(Vec::new(), Vec::new(), vec![ty])),
                    }
                }
            }
            Item::Test(t) => {
                let mut probe = Probe::new(Vec::new(), Vec::new(), Vec::new());
                probe.lets = lets(&t.body.stmts);
                out.push(probe);
            }
            Item::Use(_)
            | Item::Inner(_)
            | Item::ExternCrate { .. }
            | Item::Fixed { .. }
            | Item::Raw(_)
            | Item::MacroRules(..)
            | Item::Macro(..) => {}
        }
    }
}

/// Each type of the file, written in Rust as rustc quotes it and respelled
/// (spec 12, "Errors"), means the same type where it was: in a signature,
/// in a `let` at the top of a body, as a field, as a member's or as the
/// type of an impl. The respelled types are put in functions of the generic
/// parameters in scope where they were, and compiled.
fn respelled(file: &model::ast::File) -> Result<(), Failure> {
    let (mut rim, mut rust, mut pairs) = (String::new(), String::new(), Vec::new());
    let mut respell = |t: &model::ast::Type| -> Result<(String, String), Failure> {
        let quoted = model::rust::ty_text(t);
        let back = quietly("the respeller panicked", || rustim::respell::code(&quoted))?;
        pairs.push(format!("  {}  is  {quoted}  respelled  {back}", model::rim::ty_text(t)));
        Ok((back, quoted))
    };
    let items = file.all_items();
    for (k, probe) in probes(&items, file.script.as_deref()).iter().enumerate() {
        let (rim_generics, rim_where) = model::rim::generics_text(&probe.generics, &probe.preds);
        let (rust_generics, rust_where) = model::rust::generics_text(&probe.generics, &probe.preds);
        let (mut rim_params, mut rust_params) = (Vec::new(), Vec::new());
        for (i, t) in probe.params.iter().enumerate() {
            let (back, quoted) = respell(t)?;
            rim_params.push(format!("p{i}: {back}"));
            rust_params.push(format!("p{i}: {quoted}"));
        }
        rim.push_str(&format!("fn probe{k}{rim_generics}({})", rim_params.join(", ")));
        rust.push_str(&format!("fn probe{k}{rust_generics}({})", rust_params.join(", ")));
        if let Some(r) = probe.ret {
            let (back, quoted) = respell(r)?;
            rim.push_str(&format!(" -> {back}"));
            rust.push_str(&format!(" -> {quoted}"));
        }
        rim.push_str(&format!("{rim_where}\n"));
        rust.push_str(&format!("{rust_where} {{\n"));
        for (i, t) in probe.lets.iter().enumerate() {
            let (back, quoted) = respell(t)?;
            rim.push_str(&format!("  let q{i}: {back}\n"));
            rust.push_str(&format!("let q{i}: {quoted};\n"));
        }
        rim.push_str("  todo()\n");
        rust.push_str(if probe.ret.is_some() { "todo!()\n}\n" } else { "todo!();\n}\n" });
    }
    if rim.is_empty() {
        return Ok(());
    }
    let shown = || format!("{}\nrespelled:\n{rim}", pairs.join("\n"));
    let model = syn::parse_file(&rust)
        .map_err(|e| failure("the model's Rust for respelled types does not parse (a bug of the model)", format!("{e}\n{rust}")))?;
    let out = quietly("the compiler panicked on respelled types", || rustim::compile(&rim))?
        .map_err(|d| failure("a respelled type is not Rustim", format!("{}\n{}", d.message, shown())))?;
    let emitted = syn::parse_file(&out.rust).map_err(|e| failure("the compiler's Rust does not parse", e.to_string()))?;
    same_program(&model, &emitted).map_err(|d| failure("a respelled type means another type", format!("{d}\n{}", shown())))
}

fn check_case(case: &Case) -> Result<(), Failure> {
    // Shrinking keeps the check that refuses it.
    let invalid = |key: String, detail| Failure { what: "the generator made a program it calls invalid (a bug of the model)", key, detail };
    if let Some(at) = model::shrink::invalid(&case.file) {
        return Err(invalid(at.clone(), format!("the model's check at {at} refuses it")));
    }
    if case.rim.misprinted {
        return Err(invalid(String::new(), "the model's printer cannot write it".into()));
    }
    check(&case.rim.text, &case.rust, &case.rim.names, &case.rim.comments, case.file.script.is_some())?;
    respelled(&case.file)
}

/// Rust laid out for a person to read, if it parses and prettyplease
/// knows it all: it panics on what syn keeps as tokens, such as `safe fn`
/// in an `extern` block.
fn pretty(rust: &str) -> String {
    let Ok(file) = syn::parse_file(rust) else { return rust.to_string() };
    panic::catch_unwind(AssertUnwindSafe(|| prettyplease::unparse(&file))).unwrap_or_else(|_| rust.to_string())
}

/// Shrink a failing case, write it out, and say what it is.
fn report(n: u64, seed: u64, case: Case, first: Failure) -> String {
    let (what, key) = (first.what, first.key.clone());
    let small = model::shrink::shrink(
        &case.file,
        &mut |file| {
            let case = Case::new(file.clone());
            matches!(check_case(&case), Err(f) if f.what == what && f.key == key)
        },
        4000,
    );
    let small = Case::new(small);
    let broken = check_case(&small).err().unwrap_or(first);
    let script = small.file.script.is_some();
    let compile = |src: &str| if script { rustim::compile_script(src) } else { rustim::compile(src) };
    let emitted = match quietly("", || compile(&small.rim.text)) {
        Ok(Ok(out)) => pretty(&out.rust),
        Ok(Err(d)) => format!("// {}\n", d.message),
        Err(f) => format!("// the compiler panicked: {}\n", f.detail),
    };
    let dir = root().join("target/generated").join(format!("case-{n}"));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    let _ = fs::write(dir.join("case.rim"), &small.rim.text);
    let _ = fs::write(dir.join("model.rs"), pretty(&small.rust));
    let _ = fs::write(dir.join("emitted.rs"), &emitted);
    let program = if script { "\n\na single-file program: keep it in tests/generated/scripts" } else { "" };
    let _ = fs::write(dir.join("why.txt"), format!("{}\n\n{}{program}\n", broken.what, broken.detail));
    format!(
        "case {n} (seed {seed}): {}\n{}\n\nRustim:\n{}\nthe model's Rust:\n{}\nthe compiler's Rust:\n{}\n(in target/generated/case-{n})",
        broken.what,
        broken.detail,
        small.rim.text,
        pretty(&small.rust),
        emitted,
    )
}

/// The bugs found before, kept with the Rust the model wrote for them:
/// single-file programs in `scripts/`.
fn replay() -> Vec<String> {
    let mut failures = Vec::new();
    for (dir, script) in [("tests/generated", false), ("tests/generated/scripts", true)] {
        let Ok(entries) = fs::read_dir(root().join(dir)) else { continue };
        let mut paths: Vec<PathBuf> =
            entries.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "rim")).collect();
        paths.sort();
        for path in paths {
            let rim = fs::read_to_string(&path).unwrap();
            let rust = fs::read_to_string(path.with_extension("rs")).unwrap_or_default();
            // A case names each of its comments it keeps for spec 2 with a
            // label, once: `/* k1 */`.
            let comments: Vec<String> = labels(&rim).map(str::to_string).collect();
            if let Err(f) = check(&rim, &rust, &[], &comments, script) {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                failures.push(format!("{dir}/{name}: {}\n{}", f.what, f.detail));
            }
        }
    }
    failures
}

/// The seed of case `n` of a run: runs of different seeds share no case.
fn case_seed(seed: u64, n: u64) -> u64 {
    (seed << 32) ^ n
}

/// How many failures to shrink and show before the run stops.
const ENOUGH: usize = 5;

fn run(cases: u64, seed: u64) {
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|info| {
        let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        PANICKED_AT.with(|p| *p.borrow_mut() = at);
    }));
    let started = Instant::now();
    let mut failures = replay();
    let next = AtomicU64::new(0);
    let failed = AtomicUsize::new(failures.len());
    let lines = AtomicU64::new(0);
    let found = Mutex::new(Vec::new());
    let workers = model::workers();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let work = || {
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= cases || failed.load(Ordering::Relaxed) >= ENOUGH {
                        break;
                    }
                    let case = model::case(case_seed(seed, n));
                    lines.fetch_add(case.rim.text.lines().count() as u64, Ordering::Relaxed);
                    if let Err(f) = check_case(&case)
                        && failed.fetch_add(1, Ordering::Relaxed) < ENOUGH
                    {
                        let report = report(n, seed, case, f);
                        found.lock().unwrap().push((n, report));
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).expect("a thread");
        }
    });
    panic::set_hook(hook);
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|(n, _)| *n);
    failures.extend(found.into_iter().map(|(_, r)| r));
    let ran = next.load(Ordering::Relaxed).min(cases);
    eprintln!(
        "{ran} generated programs, {} lines of Rustim, checked in {:.1?} (seed {seed})",
        lines.load(Ordering::Relaxed),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{} failed:\n\n{}", failures.len(), failures.join("\n\n"));
}

#[test]
fn generated_programs_mean_what_the_spec_says() {
    let cases = std::env::var("RIM_GENERATED").ok().and_then(|n| n.parse().ok()).unwrap_or(500);
    let seed = std::env::var("RIM_GENERATED_SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    run(cases, seed);
}
