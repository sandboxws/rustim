//! Emitter: writes a Rustim syntax tree out as Rust source and records, for
//! every node, which bytes of the output came from which span of the input.

use crate::ast::*;
use crate::lexer::{Comment, StrKind};
use crate::parser::parse_expr_fragment_in;
use crate::resolve::{Kind, OPERATOR_NAMES, OperatorKind, Scopes, format_arg_index, operator};
use crate::sourcemap::{Segment, SourceMap};
use crate::span::{Diag, Span};

/// Whether the value of an expression is used. In `Unit` position the emitter
/// adds the `;` that Rustim source leaves out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    Value,
    Unit,
}

struct Emitter {
    out: String,
    indent: usize,
    segments: Vec<Segment>,
    scopes: Scopes,
    /// Greater than zero while emitting an `if`/`while`/`match`/`for` head,
    /// where Rust needs struct literals wrapped in parentheses.
    cond_depth: usize,
    /// Set for the expression about to be written when it may be a `let`:
    /// the condition of `if` or `while`, or an operand of a `&&` that is.
    let_ok: bool,
    /// Set for a `&&` whose operands may be `let`s.
    let_chain: bool,
    /// Set while emitting an operator function that is implemented for a
    /// reference to its type, where `Self` would not mean the type.
    self_is_reference: bool,
    /// Set while emitting the method of an operator's impl, whose name
    /// (`not`) may look like an operator function's.
    operator_method: bool,
    /// Set inside a lazy comprehension, which is a closure: `?`, `.await`
    /// and `return` there would not mean what they say.
    in_lazy: bool,
    /// Where an expression starts at which a block would be cut off from
    /// what follows it: that of a statement or a match arm when it is more
    /// than `vec(... for ...)`, which Rust would take for all of it, or the
    /// end of a range in a head. `vec(... for ...)` written there goes in
    /// parentheses.
    block_start: Option<usize>,
    /// Set in the statements of a single-file program, outside closures,
    /// async blocks and items: a bare `return` there leaves `main`, which
    /// returns a result.
    script_main: bool,
    /// Set inside a comprehension, whose loop the author cannot see: a bare
    /// `break` or `continue` has nothing to refer to.
    in_hidden_loop: bool,
    /// The functions of the file that return `!`: a call of one never ends.
    never_fns: Vec<String>,
    /// Whether the file imports the standard library's `process` module
    /// under its own name, which makes `process.exit` its function.
    std_process: bool,
    /// Whether the items about to be written are those of a single-file
    /// program's top, whose module has the `main` written for it.
    program_items: bool,
    /// The statements of a single-file program, where each is and the
    /// indentation from which a comment after it closes one of its blocks
    /// (`tail_block_col`), until the items among them are written.
    program_stmts: Vec<(Span, Option<usize>)>,
    /// In the body of a test, how many modules deep it is in that body. A
    /// test is written in its module but sits in `rim_tests` inside it: a
    /// path that goes past that module has one more `super`, and one that
    /// stops at it finds its names through `use super::*`.
    test_mods: Option<usize>,
    /// The loops and labeled blocks written inside the innermost
    /// comprehension: their label, and whether it is a loop. A `break` that
    /// refers to one of them belongs to it, and not to the comprehension.
    inner_targets: Vec<(Option<String>, bool)>,
    /// The labels in scope in the function being emitted, as the parser saw
    /// them, for the code in the braces of a format string.
    labels: Vec<String>,
    /// The parameter names of the `.name` shorthand closures being emitted.
    it_names: Vec<String>,
    /// How many `break`s have been written, those in the braces of format
    /// strings too, which the parser leaves as text.
    breaks: usize,
    /// The loops written with a `break` in them: one with none never ends
    /// (spec 12).
    breaking_loops: Vec<Span>,
    /// Every word of the source text, for choosing names it does not use.
    words: std::collections::HashSet<String>,
    errors: Vec<Diag>,
    comments: Vec<Pending>,
    /// Offsets at which each source line starts, to find a position's column.
    line_starts: Vec<usize>,
    /// The column where the statement being written starts.
    stmt_col: usize,
    /// Set after a `//` comment is written: nothing else may follow on that line.
    after_comment: bool,
    /// What the file declares, for the code in braces of a format string.
    declared: Declared,
    /// The lifetimes that the generic parameters of the items around
    /// declare, for the code in braces of a format string.
    lifetimes: Vec<String>,
    /// Set just before an item of a trait or an impl is written, and taken
    /// by it: a type alias there is an associated type.
    assoc: bool,
}

/// A source comment waiting to be written to the output.
struct Pending {
    comment: Comment,
    state: State,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    /// Belongs to a `test` block, which is emitted after its siblings.
    Held,
    /// Belongs to the statements of a single-file program, which are
    /// written after its items, in `main`.
    Main,
    Done,
}

pub fn emit(file: &File) -> Result<(String, SourceMap), Diag> {
    emit_with_comments(file, "", Vec::new())
}

/// Emit Rust for `file`, carrying the comments of `src` over to the output.
pub fn emit_with_comments(file: &File, src: &str, comments: Vec<Comment>) -> Result<(String, SourceMap), Diag> {
    let mut line_starts = vec![0];
    line_starts.extend(src.match_indices('\n').map(|(i, _)| i + 1));
    let mut em = Emitter {
        out: String::new(),
        indent: 0,
        segments: Vec::new(),
        scopes: Scopes::for_file(file),
        cond_depth: 0,
        let_ok: false,
        let_chain: false,
        self_is_reference: false,
        operator_method: false,
        in_lazy: false,
        block_start: None,
        script_main: false,
        in_hidden_loop: false,
        test_mods: None,
        never_fns: file
            .items
            .iter()
            .filter_map(|i| match &i.kind {
                ItemKind::Fn(f) if matches!(f.ret, Some(Type { kind: TypeKind::Never, .. })) => Some(f.name.clone()),
                _ => None,
            })
            .collect(),
        std_process: file.items.iter().any(|i| matches!(&i.kind, ItemKind::Use(tree) if imports_std_process(tree, &[]))),
        program_items: !file.script.is_empty(),
        program_stmts: Vec::new(),
        inner_targets: Vec::new(),
        labels: Vec::new(),
        it_names: Vec::new(),
        breaks: 0,
        breaking_loops: Vec::new(),
        words: src
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect(),
        errors: Vec::new(),
        comments: comments
            .into_iter()
            .map(|mut comment| {
                comment.text = plain_comment(&comment.text);
                Pending { comment, state: State::Waiting }
            })
            .collect(),
        line_starts,
        stmt_col: 0,
        after_comment: false,
        declared: file.declared.clone(),
        lifetimes: Vec::new(),
        assoc: false,
    };
    for (i, m) in file.inner.iter().enumerate() {
        // Comments above the `//!` lines or among the attributes stay there,
        // and so do the blank lines between them.
        if let Some(span) = file.inner_spans.get(i) {
            if i > 0 && em.gap_before(file.inner_spans[i - 1].end, span.start, false) {
                em.blank_line();
            }
            em.comments_before(span.start);
        }
        em.fresh_line();
        em.meta(m);
    }
    em.program_stmts = file.script.iter().map(|s| (s.span, em.tail_block_col(s))).collect();
    em.items(&file.items);
    if let (Some(first), Some(last)) = (file.script.first(), file.script.last()) {
        // A single-file program: its statements are `main`. `main` returns a
        // result so that `?` works at the top level.
        if !file.items.is_empty() {
            em.blank_line();
        }
        em.fresh_line();
        em.w("fn main() -> Result<(), Box<dyn std::error::Error>> ");
        // Its block starts where the first statement's line does.
        let start = em.line_starts[em.line_of(first.span.start) - 1];
        let body = Block { stmts: file.script.clone(), span: Span::new(start, last.span.end) };
        em.set_state(0, usize::MAX, State::Main, State::Waiting);
        em.script_main = true;
        em.block_then(&body, Ctx::Unit, Some("Ok(())"));
        em.script_main = false;
    }
    em.comments_before(usize::MAX);
    if let Some(d) = em.errors.into_iter().next() {
        return Err(d);
    }
    let mut out = em.out;
    out.push('\n');
    Ok((out, SourceMap { segments: em.segments }))
}

fn block_like(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::If { .. } | ExprKind::Match { .. } | ExprKind::While { .. } | ExprKind::Loop { .. } | ExprKind::For { .. } => true,
        ExprKind::Block { prefix, .. } => prefix.is_empty() || *prefix == "unsafe ",
        ExprKind::LabeledBlock { .. } => true,
        // `macro_rules! name { ... }` is an item, wherever it stands.
        ExprKind::MacroCall { path, body: MacroBody::Raw(_) } => {
            matches!(&path.kind, ExprKind::Ident(name) if name.starts_with("macro_rules"))
        }
        _ => false,
    }
}

fn unparen(ty: &Type) -> &Type {
    match &ty.kind {
        TypeKind::Paren(inner) => unparen(inner),
        _ => ty,
    }
}

/// For each line of a piece of Rust source, whether the line starts inside a
/// string literal that began on an earlier line.
fn lines_inside_strings(text: &str) -> Vec<bool> {
    let mut scan = crate::lexer::StringLines::default();
    text.lines()
        .map(|line| {
            let inside = scan.inside();
            scan.line(line);
            inside
        })
        .collect()
}

/// A comment as an ordinary comment of Rust. The doc comments of Rustim
/// are `///` and `//!` at the start of a line, which are not comments but
/// attributes; a comment that reads like a doc comment anywhere else (`///`
/// after code, `/** .. */`, `/*! .. */`) is an ordinary one, and Rust would
/// take it for a doc comment, so its third character goes. `////`, `/***`
/// and `/**/` are ordinary comments in Rust already.
fn plain_comment(text: &str) -> String {
    let doc_line = (text.starts_with("///") && !text.starts_with("////")) || text.starts_with("//!");
    let doc_block = (text.starts_with("/**") && !text.starts_with("/***") && !text.starts_with("/**/")) || text.starts_with("/*!");
    if doc_line || doc_block { format!("{}{}", &text[..2], &text[3..]) } else { text.to_string() }
}

/// Generic parameters as an impl declares them: without defaults, which
/// belong to the declaration of a type or trait only, and lifetimes first,
/// as Rust wants them.
fn impl_params<'p>(params: impl IntoIterator<Item = &'p GenericParam>) -> Vec<GenericParam> {
    let mut params: Vec<GenericParam> = params.into_iter().cloned().collect();
    params.sort_by_key(|p| !matches!(p, GenericParam::Lifetime { .. }));
    for p in &mut params {
        match p {
            GenericParam::Type { default, .. } => *default = None,
            GenericParam::Const { default, .. } => *default = None,
            GenericParam::Lifetime { .. } => {}
        }
    }
    params
}

fn is_comparison(op: &str) -> bool {
    matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=")
}

/// Whether a condition is a `let`, or a chain joined with `&&` that has
/// one: it goes into a chain of conditions as it is, not in parentheses.
fn let_chain(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Let { .. } => true,
        ExprKind::Binary { op: "&&", lhs, rhs, .. } => let_chain(lhs) || let_chain(rhs),
        _ => false,
    }
}

/// Whether an expression, written out, ends with `as Type`.
fn ends_with_cast(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Cast { .. } => true,
        ExprKind::Binary { rhs, .. } => ends_with_cast(rhs),
        _ => false,
    }
}

/// The `cfg` attributes among these. A type's `cfg` is needed by the impls
/// made from its body, and an extension trait's by its impl; its other
/// attributes (`derive`, `repr`, docs) are the declaration's own.
fn cfgs(meta: &[Meta]) -> Vec<Meta> {
    meta.iter().filter(|m| is_cfg(m)).cloned().collect()
}

fn is_cfg(m: &Meta) -> bool {
    matches!(m, Meta::Attr { inner: false, text } if attr_name(text) == "cfg")
}

/// The path of an attribute: `cfg` in `cfg(unix)`, `doc` in `doc = ".."`.
fn attr_name(text: &str) -> &str {
    let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':')).unwrap_or(text.len());
    &text[..end]
}

/// Whether the code in braces stays in the string: the place of an argument
/// (`{0}`), or a name. A number with a suffix or a prefix is not a name, nor
/// is a keyword, which Rust would look up as a variable: `{true}` as
/// `r#true`, `{return}` as `r#return`. A name Rust reserves can stay:
/// `{final}` is `r#final`.
fn is_plain_capture(s: &str) -> bool {
    if s.chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c == '_' || c.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
        && s != "_"
        && !crate::parser::KEYWORDS.contains(&s)
}

/// The name of a raw identifier in a format string's braces that Rust can
/// take inline: one Rust does not reserve, such as `not` of `{r#not}`.
fn raw_capture(s: &str) -> Option<&str> {
    let name = s.strip_prefix("r#")?;
    let mut chars = name.chars();
    let plain = chars.next().is_some_and(|c| c == '_' || c.is_alphabetic()) && chars.all(|c| c == '_' || c.is_alphanumeric());
    (plain && name != "_" && !RUST_KEYWORDS.contains(&name)).then_some(name)
}

/// Split the inside of `{expr:spec}` at the first `:` of the code that is
/// not in a bracket, a literal or a `::`.
fn split_spec(content: &str) -> (&str, Option<&str>) {
    let colon = crate::lexer::read_code(content, 0, |b, p, depth| {
        depth == 0 && b[p] == b':' && b.get(p + 1) != Some(&b':') && (p == 0 || b[p - 1] != b':')
    });
    match colon {
        Some(at) => (&content[..at], Some(&content[at + 1..])),
        None => (content, None),
    }
}

/// The code inside `{...}` of a format string. A quote in it may be written
/// as is, or `\"` as Rust would need; the literals in it are kept whole,
/// with their own escapes.
fn unescape_fragment(src: &str) -> String {
    let mut quotes = Vec::new();
    crate::lexer::read_code(src, 0, |b, p, _| {
        if b[p] == b'\\' && b.get(p + 1) == Some(&b'"') {
            quotes.push(p);
        }
        false
    });
    let mut out = String::new();
    let mut from = 0;
    for at in quotes {
        out.push_str(&src[from..at]);
        from = at + 1;
    }
    out.push_str(&src[from..]);
    out
}

/// The generic parameters an item declares.
fn item_generics(kind: &ItemKind) -> &[GenericParam] {
    match kind {
        ItemKind::Fn(f) => &f.generics.params,
        ItemKind::Struct(s) => &s.generics.params,
        ItemKind::Enum(e) => &e.generics.params,
        ItemKind::Trait(t) => &t.generics.params,
        ItemKind::Impl(imp) => &imp.generics.params,
        ItemKind::TypeAlias { generics, .. } => &generics.params,
        _ => &[],
    }
}

/// The const generic parameters an item declares.
fn const_params(kind: &ItemKind) -> Vec<&str> {
    item_generics(kind)
        .iter()
        .filter_map(|p| match p {
            GenericParam::Const { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// The lifetimes that generic parameters declare.
fn lifetime_params(params: &[GenericParam]) -> impl Iterator<Item = String> + '_ {
    params.iter().filter_map(|p| match p {
        GenericParam::Lifetime { name, .. } => Some(name.clone()),
        _ => None,
    })
}

/// `@path = "other/q.rim"` names the file a module is written in, and
/// Rust reads the `.rs` made of it, next to it: `path = "other/q.rs"`.
fn rim_paths_to_rs(text: &str) -> String {
    let b = text.as_bytes();
    let ident = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'"' {
            // A string not after `path =`: passed over whole.
            i += 1;
            while i < b.len() && b[i] != b'"' {
                i += if b[i] == b'\\' { 2 } else { 1 };
            }
            i += 1;
            continue;
        }
        // Bytes, not text: `i` may be inside a character that is not ASCII.
        if b[i..].starts_with(b"path") && (i == 0 || !ident(b[i - 1])) {
            let mut j = i + 4;
            let skip = |j: &mut usize| while *j < b.len() && b[*j].is_ascii_whitespace() { *j += 1 };
            skip(&mut j);
            if b.get(j) == Some(&b'=') {
                j += 1;
                skip(&mut j);
                if b.get(j) == Some(&b'"') {
                    let open = j + 1;
                    let close = text[open..].find('"').map_or(b.len(), |n| open + n);
                    if let Some(stem) = text[open..close].strip_suffix(".rim") {
                        out.push_str(&text[copied..open]);
                        out.push_str(stem);
                        out.push_str(".rs");
                        copied = close;
                    }
                    i = close + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    out.push_str(&text[copied.min(text.len())..]);
    out
}

fn is_operator_fn(item: &Item) -> bool {
    matches!(&item.kind, ItemKind::Fn(f) if OPERATOR_NAMES.contains(&f.name.as_str()))
}

/// The names that a list of items defines or imports in its module.
fn module_names(items: &[Item]) -> Vec<String> {
    fn imported(tree: &UseTree, parent: Option<&String>, out: &mut Vec<String>) {
        match tree {
            UseTree::Path { segments, alias } => {
                let last = match segments.as_slice() {
                    [.., parent, last] if last == "self" => Some(parent),
                    [only] if only == "self" => parent,
                    [.., last] => Some(last),
                    [] => None,
                };
                out.extend(alias.as_ref().or(last).cloned());
            }
            UseTree::Group { segments, children } => {
                let parent = segments.last().or(parent);
                for child in children {
                    imported(child, parent, out);
                }
            }
            UseTree::Glob { .. } => {}
        }
    }
    let mut out = Vec::new();
    for item in items {
        match &item.kind {
            ItemKind::Use(tree) => imported(tree, None, &mut out),
            ItemKind::Mod { name, .. }
            | ItemKind::TypeAlias { name, .. }
            | ItemKind::Const { name, .. }
            | ItemKind::Static { name, .. } => out.push(name.clone()),
            ItemKind::ExternCrate { name, alias } => out.push(alias.as_ref().unwrap_or(name).clone()),
            ItemKind::Extern { items, .. } => out.extend(module_names(items)),
            ItemKind::Fn(decl) => out.push(decl.name.clone()),
            ItemKind::Struct(decl) => out.push(decl.name.clone()),
            ItemKind::Enum(decl) => out.push(decl.name.clone()),
            ItemKind::Trait(decl) => out.push(decl.name.clone()),
            ItemKind::Impl(_) | ItemKind::Test { .. } | ItemKind::RawRust(_) | ItemKind::Macro(_) => {}
        }
    }
    out
}

/// A function that a `test` block becomes.
#[derive(Clone, Debug, PartialEq)]
pub struct TestFn {
    /// What the test's string says.
    pub name: String,
    /// Where the `test` block is, from its attributes on.
    pub span: Span,
    /// Its path from the module of the file: the inline modules it is in,
    /// `rim_tests` and the function. After the path of the file's module,
    /// it is the name `cargo test` and `rim test` know the test by.
    pub path: Vec<String>,
}

/// The test functions of a file, in the order they are written.
pub fn test_functions(file: &File) -> Vec<TestFn> {
    fn walk(items: &[Item], program: bool, path: &mut Vec<String>, out: &mut Vec<TestFn>) {
        let mut names = test_fn_names(items, program).into_iter();
        for item in items {
            match &item.kind {
                ItemKind::Test { name, .. } => {
                    let Some(function) = names.next() else { return };
                    let mut full = path.clone();
                    full.extend([TEST_MODULE.to_string(), function]);
                    out.push(TestFn { name: name.clone(), span: item.span, path: full });
                }
                ItemKind::Mod { name, items: Some(inner), .. } => {
                    path.push(name.clone());
                    walk(inner, false, path, out);
                    path.pop();
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&file.items, !file.script.is_empty(), &mut Vec::new(), &mut out);
    out
}

/// The module that the tests of a module go in, inside it.
const TEST_MODULE: &str = "rim_tests";

/// The names of the functions that the tests among `items`, the items of
/// one module, become, in order. `program`: they are the items of the top
/// of a single-file program, whose `main` a test may call.
fn test_fn_names(items: &[Item], program: bool) -> Vec<String> {
    // A test named like something of its module would hide it from the
    // tests, which see the module through `use super::*`, and one named
    // like a function of the prelude would hide that.
    let mut taken = module_names(items);
    taken.extend(PRELUDE_FUNCTIONS.iter().map(|f| f.to_string()));
    if program {
        taken.push("main".to_string());
    }
    let mut used: Vec<String> = Vec::new();
    for item in items {
        if let ItemKind::Test { name, .. } = &item.kind {
            let mut fn_name = slug(name);
            if taken.contains(&fn_name) {
                fn_name.push_str("_test");
            }
            while taken.contains(&fn_name) || used.contains(&fn_name) {
                fn_name.push('_');
            }
            used.push(fn_name);
        }
    }
    used
}

fn slug(name: &str) -> String {
    let mut s = String::new();
    for c in name.chars() {
        // Letters, and the digits 0 to 9: Rust takes other digits (`²`,
        // `٣`) in no name, or not at the start of one.
        if c.is_alphabetic() || c.is_ascii_digit() {
            s.extend(c.to_lowercase());
        } else if !s.ends_with('_') && !s.is_empty() {
            s.push('_');
        }
    }
    let s = s.trim_end_matches('_').to_string();
    let starts_well = s.chars().next().is_some_and(char::is_alphabetic);
    if !starts_well || RUST_KEYWORDS.contains(&s.as_str()) { format!("test_{s}") } else { s }
}

/// Whether an attribute or a doc comment is of what it is in: `@!`, `//!`.
/// Whether a `use` brings in the standard library's `process` module under
/// its own name: `use std.process`, `use ::std.process`,
/// `use std.{io, process}`, `use std.process.{self, exit}`.
fn imports_std_process(tree: &UseTree, prefix: &[&str]) -> bool {
    match tree {
        UseTree::Path { segments, alias } => {
            let mut full: Vec<&str> = prefix.iter().copied().chain(segments.iter().map(String::as_str)).collect();
            if full.last() == Some(&"self") {
                full.pop();
            }
            // `::std` is one name.
            matches!(full.as_slice(), ["std" | "::std", "process"]) && alias.as_deref().is_none_or(|a| a == "process")
        }
        UseTree::Glob { .. } => false,
        UseTree::Group { segments, children } => {
            let prefix: Vec<&str> = prefix.iter().copied().chain(segments.iter().map(String::as_str)).collect();
            children.iter().any(|c| imports_std_process(c, &prefix))
        }
    }
}

fn is_inner(m: &Meta) -> bool {
    matches!(m, Meta::Doc { inner: true, .. } | Meta::Attr { inner: true, .. })
}

/// The functions of Rust's prelude, which a function of the same name hides.
const PRELUDE_FUNCTIONS: &[&str] = &["drop", "size_of", "size_of_val", "align_of", "align_of_val"];

/// The words Rust reserves, in every edition: none of them names a function.
const RUST_KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super",
    "trait", "true", "type", "unsafe", "use", "where", "while", "async", "await", "dyn", "abstract", "become", "box",
    "do", "final", "macro", "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

impl Emitter {
    // ---- writing -------------------------------------------------------

    fn w(&mut self, s: &str) {
        if self.after_comment && !s.is_empty() {
            self.nl();
        }
        self.out.push_str(s);
    }

    // ---- comments ------------------------------------------------------

    fn line_of(&self, pos: usize) -> usize {
        self.line_starts.partition_point(|&s| s <= pos)
    }

    /// Whether the source has a blank line between the node ending at
    /// `prev_end` and the node at `start`, counting that node's own comments.
    /// Without source text the answer is `default`.
    fn gap_before(&self, prev_end: usize, start: usize, default: bool) -> bool {
        if self.line_starts.len() <= 1 {
            return default;
        }
        // The comments between the two, which are in source order. One
        // already written, such as one that closes the block before, is
        // where the gap would start.
        let from = self.comments.partition_point(|p| p.comment.span.start < prev_end);
        let between = || self.comments[from..].iter().take_while(|p| p.comment.span.start < start);
        let top = between()
            .filter(|p| p.state == State::Done && p.comment.span.end <= start)
            .map(|p| p.comment.span.end)
            .fold(prev_end, usize::max);
        let lead = between()
            .find(|p| p.state == State::Waiting && p.comment.own_line && p.comment.span.start > top)
            .map_or(start, |p| p.comment.span.start);
        self.line_of(lead) > self.end_line(top) + 1
    }

    /// The line on which a node ending at `end` ends: that of its last
    /// character. A macro body written as an indented block ends where the
    /// line after it starts.
    fn end_line(&self, end: usize) -> usize {
        self.line_of(end.saturating_sub(1))
    }

    /// Whether the source has a blank line between the own-line comment `i`
    /// and the code or comment above it.
    fn blank_above_comment(&self, i: usize) -> bool {
        let c = &self.comments[i].comment;
        if !c.own_line || self.line_starts.len() <= 1 {
            return false;
        }
        let mut above = c.prev_code_end;
        if let Some(p) = i.checked_sub(1).map(|j| &self.comments[j].comment)
            && p.span.end <= c.span.start
        {
            above = above.max(p.span.end);
        }
        self.line_of(c.span.start) > self.end_line(above) + 1
    }

    fn col(&self, pos: usize) -> usize {
        let line = self.line_starts.partition_point(|&s| s <= pos).saturating_sub(1);
        pos - self.line_starts[line]
    }

    fn write_comment(&mut self, i: usize) {
        if self.blank_above_comment(i) {
            self.blank_line_once();
        }
        let text = self.comments[i].comment.text.clone();
        self.comments[i].state = State::Done;
        self.fresh_line();
        self.raw_text(&text);
        self.after_comment = true;
    }

    /// Write, each on its own line, the comments that come before `pos`,
    /// and a blank line after them where the source has one.
    fn comments_before(&mut self, pos: usize) {
        let mut last = None;
        for i in 0..self.comments.len() {
            if self.comments[i].comment.span.start >= pos {
                break;
            }
            if self.comments[i].state == State::Waiting {
                self.write_comment(i);
                last = Some(i);
            }
        }
        if let Some(i) = last
            && pos != usize::MAX
            && self.line_starts.len() > 1
        {
            let c = &self.comments[i].comment;
            if c.own_line && self.line_of(pos) > self.end_line(c.span.end) + 1 {
                self.blank_line_once();
            }
        }
    }

    /// Write a comment that sits on the same line, right after the node ending at `end`.
    fn trailing_comment(&mut self, end: usize) {
        let found = self.comments.iter().position(|p| p.state == State::Waiting && p.comment.span.start >= end);
        if let Some(i) = found {
            let c = &self.comments[i].comment;
            if !c.own_line && c.prev_code_end == end && !c.text.contains('\n') {
                let text = c.text.clone();
                self.comments[i].state = State::Done;
                self.w(" ");
                self.w(&text);
                self.after_comment = true;
            }
        }
    }

    /// Write the comments that close a block: those left in its last
    /// statement, wherever their lines are, and those after it that are
    /// indented at least as far as the block itself, on lines of their own.
    /// One with code after it on its line, as in `/* last */ )`, is in the
    /// middle of what holds the block, whatever its column.
    fn comments_at_block_end(&mut self, last_end: usize, block_col: usize) {
        for i in 0..self.comments.len() {
            if self.comments[i].state != State::Waiting {
                continue;
            }
            let c = &self.comments[i].comment;
            if c.span.start >= last_end && (c.prev_code_end > last_end || c.own_line && (c.col < block_col || c.code_after)) {
                break;
            }
            self.write_comment(i);
        }
    }

    /// Set aside for `main` the comments of the statements of a program
    /// that stand between `lo`, where an item ends or the file starts, and
    /// `hi`, where the next item starts: `main` is written after the items,
    /// and the next would take them. These are the comments above the
    /// first statement, among the statements and in them, at the end of
    /// the last line, and after it those that close one of its blocks. The
    /// others above the item are its own.
    fn keep_for_main(&mut self, stmts: &[(Span, Option<usize>)], lo: usize, hi: usize) {
        let Some(&(last, tail)) = stmts.iter().rfind(|(s, _)| s.start >= lo && s.end <= hi) else {
            return;
        };
        self.set_state(lo, last.end, State::Waiting, State::Main);
        for p in &mut self.comments {
            let c = &p.comment;
            if c.span.start < last.end || p.state != State::Waiting {
                continue;
            }
            let closes = if c.own_line { !c.code_after && tail.is_some_and(|col| c.col >= col) } else { c.prev_code_end == last.end };
            if c.span.start >= hi || !closes {
                break;
            }
            p.state = State::Main;
        }
    }

    /// The least indentation of the blocks that end where the statement
    /// `s` ends, as `block_then` reckons it. A comment on a line of its own
    /// after `s` that is at least as deep closes one of them
    /// (`comments_at_block_end`).
    fn tail_block_col(&self, s: &Stmt) -> Option<usize> {
        let mut least = None;
        self.tail_blocks_of(s, s.span.end, &mut least);
        least
    }

    fn tail_blocks_of(&self, s: &Stmt, end: usize, least: &mut Option<usize>) {
        let stmt_col = self.col(s.span.start);
        match &s.kind {
            StmtKind::Let { else_: Some(b), .. } => self.tail_block(b, end, stmt_col, least),
            StmtKind::Let { init: Some(e), .. } | StmtKind::Expr(e) => self.tail_blocks(e, end, stmt_col, least),
            _ => {}
        }
    }

    fn tail_block(&self, b: &Block, end: usize, stmt_col: usize, least: &mut Option<usize>) {
        let Some(last) = b.stmts.last() else { return };
        if last.span.end != end {
            return;
        }
        let mut col = self.col(b.span.start);
        if b.stmts.len() == 1 && b.span == last.span {
            col = col.max(stmt_col + 1);
        }
        *least = Some(least.map_or(col, |l: usize| l.min(col)));
        self.tail_blocks_of(last, end, least);
    }

    /// The blocks that `e` ends with, if it ends at `end`.
    fn tail_blocks(&self, e: &Expr, end: usize, stmt_col: usize, least: &mut Option<usize>) {
        match &e.kind {
            ExprKind::If { then, else_, .. } => match else_ {
                Some(other) => self.tail_blocks(other, end, stmt_col, least),
                None => self.tail_block(then, end, stmt_col, least),
            },
            ExprKind::Match { arms, .. } => {
                if let Some(arm) = arms.last() {
                    self.tail_blocks(&arm.body, end, stmt_col, least);
                }
            }
            ExprKind::While { body, .. } | ExprKind::Loop { body, .. } | ExprKind::For { body, .. } => {
                self.tail_block(body, end, stmt_col, least);
            }
            ExprKind::Block { block, .. } | ExprKind::LabeledBlock { block, .. } => {
                self.tail_block(block, end, stmt_col, least);
            }
            ExprKind::Closure { body: inner, .. }
            | ExprKind::Unary { expr: inner, .. }
            | ExprKind::Not(inner)
            | ExprKind::Ref { expr: inner, .. }
            | ExprKind::Meta { expr: inner, .. }
            | ExprKind::Pipe(inner)
            | ExprKind::Binary { rhs: inner, .. }
            | ExprKind::Assign { rhs: inner, .. }
            | ExprKind::Range { hi: Some(inner), .. }
            | ExprKind::Return(Some(inner))
            | ExprKind::Break { value: Some(inner), .. } => self.tail_blocks(inner, end, stmt_col, least),
            // A trailing closure is the last argument of its call.
            ExprKind::Call { args, .. } => {
                if let Some(last) = args.last() {
                    self.tail_blocks(last, end, stmt_col, least);
                }
            }
            _ => {}
        }
    }

    fn set_state(&mut self, lo: usize, hi: usize, from: State, to: State) {
        for p in &mut self.comments {
            let at = p.comment.span.start;
            if at >= lo && at < hi && p.state == from {
                p.state = to;
            }
        }
    }

    fn nl(&mut self) {
        self.after_comment = false;
        // Do not leave indentation behind on a line that stays empty.
        let trimmed = self.out.trim_end_matches(' ').len();
        if self.out[..trimmed].ends_with('\n') {
            self.out.truncate(trimmed);
        }
        self.out.push('\n');
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
    }

    fn at_line_start(&self) -> bool {
        let t = self.out.trim_end_matches(' ');
        t.is_empty() || t.ends_with('\n')
    }

    fn fresh_line(&mut self) {
        if !self.at_line_start() {
            self.nl();
        }
    }

    /// A blank line, unless the output has one already, or is where a block
    /// or the file starts.
    fn blank_line_once(&mut self) {
        let t = self.out.trim_end_matches(' ');
        if t.trim_end().is_empty() || t.trim_end().ends_with('{') || t.ends_with("\n\n") {
            return;
        }
        self.blank_line();
    }

    fn blank_line(&mut self) {
        if !self.out.is_empty() {
            while self.out.ends_with(' ') {
                self.out.pop();
            }
            if !self.out.ends_with('\n') {
                self.out.push('\n');
            }
            self.nl();
        }
    }

    fn seg(&mut self, start: usize, span: Span) {
        self.segments.push(Segment { start, end: self.out.len(), span });
    }

    /// Put text into what is written, at `at`, and move what the source
    /// map says is after it.
    fn insert(&mut self, at: usize, text: &str) {
        self.out.insert_str(at, text);
        for s in &mut self.segments {
            if s.start >= at {
                s.start += text.len();
            }
            if s.end >= at {
                s.end += text.len();
            }
        }
    }

    /// Write raw Rust, indenting each line to the current level. A line that
    /// begins inside a string literal is copied as is, since indenting it
    /// would change the string.
    fn raw_text(&mut self, text: &str) {
        let in_string = lines_inside_strings(text);
        for (i, line) in text.lines().enumerate() {
            if i > 0 && in_string.get(i).copied().unwrap_or(false) {
                self.after_comment = false;
                self.out.push('\n');
            } else if i > 0 {
                self.nl();
            }
            self.w(line);
        }
    }

    fn no_cond<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = std::mem::take(&mut self.cond_depth);
        let r = f(self);
        self.cond_depth = saved;
        r
    }

    fn cond(&mut self, e: &Expr) {
        self.cond_depth += 1;
        self.expr(e, Ctx::Value);
        self.cond_depth -= 1;
    }

    /// Open the parentheses that a `return`, or a `break` with a value,
    /// needs in a condition, and say whether it did. Rust reads a value
    /// there as it would anywhere, and would take the condition's block for
    /// a struct literal, `if return p { 1 }`, or for the value of a bare
    /// `return`: `if ok || return { 1 }`. A bare `break` ends before a block.
    fn jump_opens(&mut self, takes_block: bool) -> bool {
        let wrap = takes_block && self.cond_depth > 0;
        if wrap {
            self.w("(");
        }
        wrap
    }

    /// The condition of `if` or `while`, which may be a `let` or a chain of
    /// them joined with `&&`.
    fn let_cond(&mut self, e: &Expr) {
        self.let_ok = true;
        self.cond(e);
    }

    fn list(&mut self, items: &[Expr]) {
        for (i, a) in items.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.expr(a, Ctx::Value);
        }
    }

    // ---- items ---------------------------------------------------------

    fn meta(&mut self, m: &Meta) {
        match m {
            Meta::Doc { inner, text } => {
                self.w(if *inner { "//!" } else { "///" });
                self.w(text);
            }
            Meta::Attr { inner, text } => {
                self.w(if *inner { "#![" } else { "#[" });
                self.w(&rim_paths_to_rs(text));
                self.w("]");
            }
        }
    }

    /// An attribute or doc comment in the middle of a line. `///` would
    /// take the rest of the line with it, so a doc comment is written as
    /// the attribute it stands for.
    fn meta_in_line(&mut self, m: &Meta) {
        match m {
            Meta::Doc { inner: false, text } => self.w(&format!("#[doc = {text:?}]")),
            other => self.meta(other),
        }
    }

    fn metas(&mut self, meta: &[Meta]) {
        for m in meta {
            self.fresh_line();
            self.meta(m);
        }
    }

    /// Attributes over an `impl` made from something else, each on a line.
    fn impl_attrs(&mut self, attrs: &[Meta]) {
        self.metas(attrs);
        self.fresh_line();
    }

    /// Emit a list of sibling items, then a test module for any `test` blocks.
    fn items(&mut self, items: &[Item]) {
        // Those of a program's top, not of a module in it.
        let program = std::mem::take(&mut self.program_items);
        let stmts = std::mem::take(&mut self.program_stmts);
        // Each test, with its body and the range its comments are in.
        let mut tests: Vec<(&Item, &Block, (usize, usize))> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let lo = if i > 0 { items[i - 1].span.end } else { 0 };
            self.keep_for_main(&stmts, lo, item.span.start);
            if let ItemKind::Test { body, .. } = &item.kind {
                // The inner attributes above a test, at the top of what it
                // is in, are that module's: they stay where they are.
                let inner: Vec<&Meta> = item.meta.iter().filter(|m| is_inner(m)).collect();
                if !inner.is_empty() {
                    if self.out.trim_end().ends_with('{') {
                        self.nl();
                    }
                    for m in inner {
                        self.fresh_line();
                        self.meta(m);
                    }
                }
                // Tests are emitted after their siblings, so their comments wait too.
                let hi = items.get(i + 1).map(|n| n.span.start).unwrap_or(usize::MAX);
                self.set_state(lo, item.span.end, State::Waiting, State::Held);
                // So do the comments after its last statement: those at the
                // end of that line, and those on lines of their own while
                // they are indented deeper than the `test` line, up to the
                // next code, which may be a statement of a program.
                let test_col = self.col(item.span.start);
                for p in &mut self.comments {
                    let c = &p.comment;
                    if c.span.start >= item.span.end && c.span.start < hi {
                        let its = if c.own_line { !c.code_after && c.col > test_col } else { c.prev_code_end == item.span.end };
                        if !its || c.prev_code_end > item.span.end {
                            break;
                        }
                        p.state = State::Held;
                    }
                }
                tests.push((item, body, (lo, hi)));
                continue;
            }
            // Keep the source's grouping: `use` lines stay together.
            if self.out.trim_end().ends_with('{') {
                self.nl();
            } else if i == 0 || self.gap_before(items[i - 1].span.end, item.span.start, true) {
                self.blank_line();
            } else {
                self.fresh_line();
            }
            self.comments_before(item.span.start);
            self.item(item);
            self.trailing_comment(item.span.end);
        }
        if tests.is_empty() {
            return;
        }
        self.blank_line();
        self.w("#[cfg(test)]");
        self.nl();
        self.w("mod ");
        self.w(TEST_MODULE);
        self.w(" {");
        self.indent += 1;
        self.nl();
        self.w("#[allow(unused_imports)]");
        self.nl();
        self.w("use super::*;");
        for ((test, body, (lo, hi)), fn_name) in tests.into_iter().zip(test_fn_names(items, program)) {
            let span = test.span;
            self.blank_line();
            self.set_state(lo, hi, State::Held, State::Waiting);
            self.comments_before(span.start);
            self.fresh_line();
            let start = self.out.len();
            // `@should_panic`, `@ignore`, `@cfg(...)` and doc comments, as
            // written, on the test's function.
            for m in test.meta.iter().filter(|m| !is_inner(m)) {
                self.fresh_line();
                self.meta(m);
            }
            self.fresh_line();
            self.w("#[test]");
            self.nl();
            self.w("fn ");
            self.w(&fn_name);
            self.w("() ");
            self.scopes.push();
            let outer = self.test_mods.replace(0);
            self.block(body, Ctx::Unit);
            self.test_mods = outer;
            self.scopes.pop();
            self.seg(start, span);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn item(&mut self, item: &Item) {
        let assoc = std::mem::take(&mut self.assoc);
        // The node starts at its attributes, as its span in the source does.
        self.fresh_line();
        let start = self.out.len();
        self.metas(&item.meta);
        self.fresh_line();
        let vis = if item.vis.is_empty() { String::new() } else { format!("{} ", item.vis) };
        // Its lifetimes are in scope in the whole item, also in the code in
        // braces of a format string.
        let outer_lifetimes = self.lifetimes.len();
        self.lifetimes.extend(lifetime_params(item_generics(&item.kind)));
        // A const parameter is a value for the whole item: `N.max(3)`.
        let consts = const_params(&item.kind);
        if !consts.is_empty() {
            self.scopes.push();
            for name in &consts {
                self.scopes.declare(name);
            }
        }
        match &item.kind {
            ItemKind::Use(tree) => {
                self.w(&vis);
                self.w("use ");
                let text = use_text(tree, self.test_mods);
                self.w(&text);
                self.w(";");
            }
            ItemKind::Mod { name, items } => {
                self.w(&vis);
                self.w("mod ");
                self.w(name);
                match items {
                    None => self.w(";"),
                    Some(items) => {
                        self.w(" {");
                        self.indent += 1;
                        // A module in a test is one more for its paths to leave.
                        let outer = self.test_mods;
                        self.test_mods = outer.map(|n| n + 1);
                        self.items(items);
                        self.test_mods = outer;
                        self.indent -= 1;
                        self.nl();
                        self.w("}");
                    }
                }
            }
            ItemKind::ExternCrate { name, alias } => {
                self.w(&vis);
                self.w("extern crate ");
                self.w(name);
                if let Some(a) = alias {
                    self.w(" as ");
                    self.w(a);
                }
                self.w(";");
            }
            ItemKind::Extern { header, items } => {
                self.w(header);
                self.w("{");
                self.indent += 1;
                self.items(items);
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ItemKind::Fn(f) => {
                if std::mem::take(&mut self.operator_method) {
                    // The method of an operator's impl.
                } else if OPERATOR_NAMES.contains(&f.name.as_str()) {
                    self.errors.push(
                        Diag::new(
                            format!("`fn {}` is an operator function, which belongs to a type", f.name),
                            item.span,
                        )
                        .with_help("put it in the body of the type, or in an `impl Type` block"),
                    );
                }
                self.fn_decl(&vis, f)
            }
            ItemKind::Struct(s) => self.struct_decl(&vis, s, &cfgs(&item.meta)),
            ItemKind::Enum(e) => self.enum_decl(&vis, e, &cfgs(&item.meta)),
            ItemKind::Trait(t) => {
                self.w(&vis);
                self.w(&t.qualifiers);
                self.w("trait ");
                self.w(&t.name);
                self.generic_params(&t.generics.params);
                if !t.supertraits.is_empty() {
                    self.w(": ");
                    self.bounds(&t.supertraits);
                }
                self.where_clause(&t.generics.where_preds);
                match &t.target {
                    None => self.item_body(&t.items),
                    Some(target) => self.extension(t, target, &cfgs(&item.meta)),
                }
            }
            ItemKind::Impl(imp) => {
                // Operator functions leave an `impl Type` block: each is an
                // impl of its own trait.
                let inherent = imp.trait_.is_none();
                let (operators, plain): (Vec<&Item>, Vec<&Item>) =
                    imp.items.iter().partition(|i| inherent && is_operator_fn(i));
                let mut wrote = false;
                if !plain.is_empty() || operators.is_empty() {
                    wrote = true;
                    self.w(&imp.qualifiers);
                    self.w("impl");
                    self.generic_params(&imp.generics.params);
                    self.w(" ");
                    if let Some(t) = &imp.trait_ {
                        self.ty(t);
                        self.w(" for ");
                    }
                    if let Some(t) = &imp.self_ty {
                        self.ty(t);
                    }
                    self.where_clause(&imp.generics.where_preds);
                    let plain: Vec<Item> = plain.into_iter().cloned().collect();
                    self.item_body(&plain);
                }
                // Each operator impl is a part of the block, and has its
                // attributes; the first one written has them already.
                if let Some(self_ty) = &imp.self_ty {
                    let attrs: Vec<Meta> = item.meta.iter().filter(|m| matches!(m, Meta::Attr { .. })).cloned().collect();
                    for op in &operators {
                        if wrote {
                            self.blank_line();
                            self.impl_attrs(&attrs);
                        }
                        self.operator_impl(op, &imp.generics, &|s| s.ty(self_ty));
                        wrote = true;
                    }
                }
            }
            ItemKind::TypeAlias { name, generics, bounds, ty } => {
                self.w(&vis);
                self.w("type ");
                self.w(name);
                self.generic_params(&generics.params);
                if !bounds.is_empty() {
                    self.w(": ");
                    self.bounds(bounds);
                }
                // Rust takes the `where` clause of a type alias before the
                // `=`, and that of an associated type after the type.
                let before = !assoc && ty.is_some();
                if before {
                    self.where_clause(&generics.where_preds);
                }
                if let Some(t) = ty {
                    self.w(" = ");
                    self.ty(t);
                }
                if !before {
                    self.where_clause(&generics.where_preds);
                }
                self.w(";");
            }
            ItemKind::Const { name, ty, value } => {
                self.w(&vis);
                self.w("const ");
                self.w(name);
                self.w(": ");
                self.ty(ty);
                if let Some(v) = value {
                    self.w(" = ");
                    self.expr(v, Ctx::Value);
                }
                self.w(";");
            }
            ItemKind::Static { qualifiers, mutable, name, ty, value } => {
                self.w(&vis);
                self.w(qualifiers);
                self.w(if *mutable { "static mut " } else { "static " });
                self.w(name);
                self.w(": ");
                self.ty(ty);
                if let Some(v) = value {
                    self.w(" = ");
                    self.expr(v, Ctx::Value);
                }
                self.w(";");
            }
            ItemKind::Test { .. } => {}
            ItemKind::RawRust(text) => self.raw_text(text),
            ItemKind::Macro(e) => {
                self.expr(e, Ctx::Value);
                if matches!(&e.kind, ExprKind::MacroCall { body: MacroBody::Args { .. }, .. }) {
                    self.w(";");
                }
            }
        }
        if !consts.is_empty() {
            self.scopes.pop();
        }
        self.lifetimes.truncate(outer_lifetimes);
        self.seg(start, item.span);
    }

    /// The rest of `trait Name for Type`: the trait's body, holding the
    /// signatures, and then the impl for the type, holding the functions.
    fn extension(&mut self, t: &TraitDecl, target: &Type, cfgs: &[Meta]) {
        // Documentation, `deprecated` and `must_use` are about the trait's
        // functions, which callers see. Other attributes (`@inline`) act on
        // the code, which is in the impl. A `cfg` is needed by both.
        let split = |want_docs: bool, with_body: bool| -> Vec<Item> {
            t.items
                .iter()
                .map(|item| {
                    let mut item = item.clone();
                    item.meta.retain(|m| {
                        let trait_s = match m {
                            Meta::Doc { .. } => true,
                            Meta::Attr { text, .. } => {
                                matches!(attr_name(text), "doc" | "deprecated" | "must_use")
                            }
                        };
                        is_cfg(m) || trait_s == want_docs
                    });
                    if let ItemKind::Fn(f) = &mut item.kind
                        && !with_body
                    {
                        f.body = None;
                        // A declaration takes no patterns: a name stays,
                        // without `mut`, and any other pattern is `_`.
                        for param in &mut f.params {
                            match param {
                                Param::Receiver { own: true, mutable, .. } => *mutable = false,
                                Param::Typed { pat, .. } => match &mut pat.kind {
                                    PatKind::Binding { by_ref: false, mutable, sub: None, .. } => *mutable = false,
                                    PatKind::Wild => {}
                                    kind => *kind = PatKind::Wild,
                                },
                                _ => {}
                            }
                        }
                    }
                    item
                })
                .collect()
        };
        self.item_body(&split(true, false));
        self.blank_line();
        self.impl_attrs(cfgs);
        // An `unsafe trait` needs an `unsafe impl`.
        self.w(&t.qualifiers);
        self.w("impl");
        let params = impl_params(&t.generics.params);
        self.generic_params(&params);
        self.w(" ");
        self.w(&t.name);
        self.params_as_args(&params);
        self.w(" for ");
        self.ty(target);
        self.where_clause(&t.generics.where_preds);
        self.item_body(&split(false, true));
    }

    /// An operator function, as the impl of the trait it stands for:
    /// `fn +(own self, other: T) -> R` is `impl Add<T> for Type`.
    /// `outer` holds the generics of the type or impl block around it.
    fn operator_impl(&mut self, item: &Item, outer: &Generics, self_ty: &dyn Fn(&mut Self)) {
        let ItemKind::Fn(f) = &item.kind else { return };
        let name = &f.name;
        let fail = |s: &mut Self, message: String, help: &str| {
            s.errors.push(Diag::new(message, item.span).with_help(help));
        };
        let Some((Param::Receiver { own, mutable, ty: None }, rest)) = f.params.split_first() else {
            return fail(
                self,
                format!("`fn {name}` needs a receiver"),
                "an operator function starts with `self`, `mut self` or `own self`",
            );
        };
        let Some(op) = operator(name, rest.len()) else {
            return fail(
                self,
                format!("`fn {name}` cannot take {} parameter(s) after the receiver", rest.len()),
                "a binary operator takes one, and unary `-` and `not` take none",
            );
        };
        if !item.vis.is_empty() {
            return fail(
                self,
                format!("`fn {name}` cannot be `{}`", item.vis),
                "an operator is as public as the types it works on; remove the visibility",
            );
        }
        if !f.qualifiers.is_empty() {
            return fail(self, format!("`fn {name}` cannot be `{}`", f.qualifiers.trim()), "remove the qualifier");
        }
        let other = match rest.first() {
            Some(Param::Typed { ty, .. }) => Some(ty),
            _ => None,
        };
        // The trait's argument, the `Output` type if it has one, the receiver
        // as the trait's method takes it, and whether the trait is
        // implemented for a reference to the type.
        let mut trait_path = op.trait_path;
        let mut method = op.method;
        let (argument, output, receiver, by_ref) = match (op.kind, own, mutable) {
            (OperatorKind::Binary | OperatorKind::Unary, true, _) | (OperatorKind::Binary | OperatorKind::Unary, false, false) => {
                let Some(ret) = &f.ret else {
                    return fail(self, format!("`fn {name}` needs a return type"), "the result of the operator is its `Output`");
                };
                (other, Some(ret), Param::Receiver { own: true, mutable: *own && *mutable, ty: None }, !own)
            }
            (OperatorKind::Binary | OperatorKind::Unary, false, true) => {
                return fail(
                    self,
                    format!("`fn {name}` takes `own self` or `self`, not `mut self`"),
                    "`own self` implements the operator for the type, `self` for a reference to it",
                );
            }
            (OperatorKind::Assign, false, true) => {
                if f.ret.is_some() {
                    return fail(self, format!("`fn {name}` returns nothing"), "an assignment operator changes `self` in place");
                }
                (other, None, Param::Receiver { own: false, mutable: true, ty: None }, false)
            }
            (OperatorKind::Assign, ..) => {
                return fail(self, format!("`fn {name}` takes `mut self`"), "an assignment operator changes `self` in place");
            }
            (OperatorKind::Index, false, _) => {
                let inner = match f.ret.as_ref().map(|t| &t.kind) {
                    Some(TypeKind::Ref { mutable: m, inner, .. }) if m == mutable => inner,
                    _ => {
                        let want = if *mutable { "`&mut T` from `mut self`" } else { "`&T` from `self`" };
                        return fail(self, "`fn []` returns a reference to the element".into(), &format!("return {want}"));
                    }
                };
                if *mutable {
                    // `IndexMut` reuses the `Output` of the type's `Index`.
                    trait_path = "core::ops::IndexMut";
                    method = "index_mut";
                }
                let output = if *mutable { None } else { Some(&**inner) };
                (other, output, Param::Receiver { own: false, mutable: *mutable, ty: None }, false)
            }
            (OperatorKind::Index, true, _) => {
                return fail(self, "`fn []` takes `self` or `mut self`".into(), "indexing borrows the collection");
            }
            (OperatorKind::Equal, false, false) => {
                let Some(TypeKind::Ref { mutable: false, inner, .. }) = other.map(|t| &t.kind) else {
                    return fail(self, "`fn ==` compares with a reference".into(), "write the parameter as `other: &Type`");
                };
                if f.ret.is_none() {
                    return fail(self, "`fn ==` returns `bool`".into(), "add `-> bool`");
                }
                (Some(&**inner), None, Param::Receiver { own: false, mutable: false, ty: None }, false)
            }
            (OperatorKind::Equal, ..) => {
                return fail(self, "`fn ==` takes `self`".into(), "a comparison only reads its operands");
            }
        };

        // The function's own generics move to the impl, where Rust wants them.
        let params = impl_params(outer.params.iter().chain(&f.generics.params));
        let preds: Vec<WherePred> = outer.where_preds.iter().chain(&f.generics.where_preds).cloned().collect();

        self.scopes.push();
        for p in &f.generics.params {
            if let GenericParam::Const { name, .. } = p {
                self.scopes.declare(name);
            }
        }
        self.impl_attrs(&cfgs(&item.meta));
        self.w("impl");
        self.generic_params(&params);
        self.w(" ");
        self.w(trait_path);
        if let Some(argument) = argument {
            self.w("<");
            self.ty(argument);
            self.w(">");
        }
        self.w(" for ");
        if by_ref {
            self.w("&");
        }
        self_ty(self);
        self.where_clause(&preds);
        self.w(" {");
        self.indent += 1;
        self.nl();
        if let Some(output) = output {
            self.w("type Output = ");
            self.ty(output);
            self.w(";");
            self.nl();
        }
        let mut function = f.clone();
        function.name = method.to_string();
        function.generics = Generics::default();
        function.params[0] = receiver;
        // A `cfg` is the whole impl's, written above it.
        let meta = item.meta.iter().filter(|m| !is_cfg(m)).cloned().collect();
        let function = Item { meta, vis: String::new(), kind: ItemKind::Fn(function), span: item.span };
        self.comments_before(item.span.start);
        self.self_is_reference = by_ref;
        self.operator_method = true;
        // The function's lifetimes went to the impl, and are in scope in it.
        let outer_lifetimes = self.lifetimes.len();
        self.lifetimes.extend(lifetime_params(&f.generics.params));
        self.item(&function);
        self.lifetimes.truncate(outer_lifetimes);
        self.self_is_reference = false;
        self.trailing_comment(item.span.end);
        self.indent -= 1;
        self.nl();
        self.w("}");
        self.scopes.pop();
    }

    /// A name for a variable the translation needs, which the source does
    /// not use anywhere.
    fn fresh(&self, base: &str) -> String {
        let mut name = base.to_string();
        let mut n = 1;
        while self.words.contains(&name) {
            n += 1;
            name = format!("{base}{n}");
        }
        name
    }

    /// Run `f` inside a loop the author wrote, where `break` is theirs.
    fn own_loop(&mut self, label: &Option<String>, f: impl FnOnce(&mut Self)) {
        let hidden = std::mem::take(&mut self.in_hidden_loop);
        self.inner_targets.push((label.clone(), true));
        f(self);
        self.inner_targets.pop();
        self.in_hidden_loop = hidden;
    }

    /// Something that runs on its own later, a closure or an async block:
    /// `?`, `.await`, `return` and `break` in it are its own.
    fn own_body<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        let lazy = std::mem::take(&mut self.in_lazy);
        let hidden = std::mem::take(&mut self.in_hidden_loop);
        let targets = std::mem::take(&mut self.inner_targets);
        let r = f(self);
        self.in_lazy = lazy;
        self.in_hidden_loop = hidden;
        self.inner_targets = targets;
        r
    }

    fn check_lazy(&mut self, what: &str, span: Span) {
        if self.in_lazy {
            self.errors.push(
                Diag::new(format!("{what} cannot be used in a lazy comprehension"), span).with_help(
                    "a lazy comprehension runs later, as an iterator; build the list now with `vec(... for ...)`, where this works",
                ),
            );
        }
    }

    fn check_hidden_loop(&mut self, what: &str, label: &Option<String>, span: Span) {
        let inner = match label {
            None => self.inner_targets.iter().any(|(_, is_loop)| *is_loop),
            Some(l) => self.inner_targets.iter().any(|(target, _)| target.as_ref() == Some(l)),
        };
        if !inner && (self.in_lazy || (self.in_hidden_loop && label.is_none())) {
            self.errors.push(
                Diag::new(format!("`{what}` cannot be used in a comprehension"), span)
                    .with_help("a comprehension has no loop to leave; filter with `if`, or write a `for` loop"),
            );
        }
    }

    /// `(element for pat in iter if cond)`: an iterator.
    fn lazy_comprehension(&mut self, element: &Expr, clauses: &[Clause], moves: bool, span: Span) {
        let Some(Clause::For { pat, iter }) = clauses.first() else { return };
        let mut conds: Vec<&Expr> = Vec::new();
        for clause in &clauses[1..] {
            match clause {
                Clause::If(cond) => conds.push(cond),
                Clause::For { .. } => {
                    self.errors.push(
                        Diag::new("a lazy comprehension has one `for`", span)
                            .with_help("nest the loops in `vec(... for ... for ...)`, which builds the list directly"),
                    );
                    return;
                }
            }
        }
        // Spelled as `for` itself calls it. `x.into_iter()` is what a linter
        // objects to when `x` is a reference or already an iterator, and
        // which of those it is cannot be read off the text.
        self.w("IntoIterator::into_iter(");
        self.no_cond(|s| s.expr(iter, Ctx::Value));
        self.w(")");
        self.w(if conds.is_empty() { ".map(" } else { ".filter_map(" });
        if moves {
            self.w("move ");
        }
        self.scopes.push();
        self.w("|");
        self.pat(pat);
        self.scopes.declare_pattern(pat);
        self.w("| ");
        let lazy = std::mem::replace(&mut self.in_lazy, true);
        let hidden = std::mem::replace(&mut self.in_hidden_loop, true);
        let targets = std::mem::take(&mut self.inner_targets);
        if conds.is_empty() {
            self.no_cond(|s| s.expr(element, Ctx::Value));
        } else {
            self.w("if ");
            self.conditions(&conds);
            self.w(" { Some(");
            self.no_cond(|s| s.expr(element, Ctx::Value));
            self.w(") } else { None }");
        }
        self.in_lazy = lazy;
        self.in_hidden_loop = hidden;
        self.inner_targets = targets;
        self.scopes.pop();
        self.w(")");
    }

    /// Several `if` clauses in a row are one condition.
    fn conditions(&mut self, conds: &[&Expr]) {
        for (i, cond) in conds.iter().enumerate() {
            if i > 0 {
                self.w(" && ");
            }
            let wrap = conds.len() > 1 && !let_chain(cond);
            if wrap {
                self.w("(");
                self.no_cond(|s| s.expr(cond, Ctx::Value));
                self.w(")");
            } else {
                self.let_cond(cond);
            }
        }
    }

    /// `vec(element for pat in iter if cond ...)`: a loop that fills a `Vec`,
    /// so `?`, `.await` and `return` in it belong to the enclosing function.
    fn eager_comprehension(&mut self, element: &Expr, clauses: &[Clause]) {
        // At the start of a statement or of a match arm, Rust would take the
        // block for all of it, and what follows for another statement:
        // `({ ... }) - 1`.
        let wrap = self.block_start.take() == Some(self.out.len());
        if wrap {
            self.w("(");
        }
        let out = self.fresh("out");
        // In a lazy comprehension it is part of the closure, where `?` and
        // `return` stay refused (spec 7). The first iterable runs where the
        // comprehension stands, and what follows it in a loop that is not
        // the author's.
        let mut outside = None;
        self.w("{");
        self.indent += 1;
        self.nl();
        // One loop and no filter: the length is known up front, as it would
        // be to `collect`.
        let sized = match clauses {
            [Clause::For { iter, .. }] => {
                let name = self.fresh("iter");
                self.w(&format!("let {name} = IntoIterator::into_iter("));
                self.no_cond(|s| s.expr(iter, Ctx::Value));
                outside = Some(self.enter_hidden_loop());
                self.w(");");
                self.nl();
                self.w(&format!("let mut {out} = Vec::with_capacity({name}.size_hint().0);"));
                Some(name)
            }
            _ => {
                self.w(&format!("let mut {out} = Vec::new();"));
                None
            }
        };
        self.nl();
        self.scopes.push();
        let mut i = 0;
        let mut depth = 0;
        while i < clauses.len() {
            match &clauses[i] {
                Clause::For { pat, iter } => {
                    self.w("for ");
                    self.pat(pat);
                    self.w(" in ");
                    match &sized {
                        Some(name) => self.w(name),
                        None => self.cond(iter),
                    }
                    if outside.is_none() {
                        outside = Some(self.enter_hidden_loop());
                    }
                    self.scopes.declare_pattern(pat);
                    i += 1;
                }
                Clause::If(_) => {
                    let mut conds = Vec::new();
                    while let Some(Clause::If(cond)) = clauses.get(i) {
                        conds.push(cond);
                        i += 1;
                    }
                    self.w("if ");
                    self.conditions(&conds);
                }
            }
            self.w(" {");
            self.indent += 1;
            self.nl();
            depth += 1;
        }
        self.w(&format!("{out}.push("));
        self.no_cond(|s| s.expr(element, Ctx::Value));
        self.w(");");
        for _ in 0..depth {
            self.indent -= 1;
            self.nl();
            self.w("}");
        }
        self.scopes.pop();
        self.nl();
        self.w(&out);
        self.indent -= 1;
        self.nl();
        self.w("}");
        if wrap {
            self.w(")");
        }
        if let Some((hidden, targets)) = outside {
            self.in_hidden_loop = hidden;
            self.inner_targets = targets;
        }
    }

    /// From here on the code runs in the loop of `vec(... for ...)`, which
    /// `break` and `continue` without a label would leave: it is not the
    /// author's. The loops around it are reached by their labels only.
    /// Returns what to restore after it.
    fn enter_hidden_loop(&mut self) -> (bool, Vec<(Option<String>, bool)>) {
        (std::mem::replace(&mut self.in_hidden_loop, true), std::mem::take(&mut self.inner_targets))
    }

    /// Say that `e` is written next where Rust reads a statement or a match
    /// arm: at the start of a block, or after `=>`. `vec(... for ...)` or a
    /// macro called with braces that is all of it is left as it is.
    fn at_block_start(&mut self, e: &Expr) {
        let braced = matches!(e.kind, ExprKind::MacroCall { body: MacroBody::Raw(_), .. });
        self.block_start = (!self.eager(e) && !braced).then_some(self.out.len());
    }

    /// Whether an expression is `vec(... for ...)`, whose Rust is a block.
    fn eager(&self, e: &Expr) -> bool {
        let ExprKind::Call { callee, args, .. } = &e.kind else { return false };
        matches!(&callee.kind, ExprKind::Ident(name) if name == "vec" && self.scopes.is_builtin_macro(name))
            && matches!(args.as_slice(), [Expr { kind: ExprKind::Comprehension { bare: true, .. }, .. }])
    }

    /// `Self` inside an operator on `self` would be a reference type.
    fn check_self(&mut self, name: &str, span: Span) {
        if self.self_is_reference && name == "Self" {
            self.errors.push(
                Diag::new("`Self` cannot be used in an operator function that takes `self`", span).with_help(
                    "the operator is implemented for a reference to the type; write the type's name, or take `own self`",
                ),
            );
        }
    }

    fn item_body(&mut self, items: &[Item]) {
        if items.is_empty() {
            self.w(" {}");
            return;
        }
        self.w(" {");
        self.indent += 1;
        for (i, item) in items.iter().enumerate() {
            if i > 0 && self.gap_before(items[i - 1].span.end, item.span.start, true) {
                self.blank_line();
            } else {
                self.nl();
            }
            self.comments_before(item.span.start);
            self.assoc = true;
            self.item(item);
            self.trailing_comment(item.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn fn_decl(&mut self, vis: &str, f: &FnDecl) {
        self.w(vis);
        self.w(&f.qualifiers);
        self.w("fn ");
        self.w(&f.name);
        self.generic_params(&f.generics.params);
        self.w("(");
        self.scopes.push();
        for (i, p) in f.params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.param(p);
        }
        self.w(")");
        if let Some(ret) = &f.ret {
            self.w(" -> ");
            self.ty(ret);
        }
        self.where_clause(&f.generics.where_preds);
        match &f.body {
            Some(body) => {
                self.w(" ");
                let ctx = if f.ret.is_some() { Ctx::Value } else { Ctx::Unit };
                let labels = std::mem::take(&mut self.labels);
                self.no_cond(|s| s.block(body, ctx));
                self.labels = labels;
            }
            None => self.w(";"),
        }
        self.scopes.pop();
    }

    fn param(&mut self, p: &Param) {
        match p {
            Param::Receiver { own, mutable, ty: Some(ty) } => {
                let _ = own;
                if *mutable {
                    self.w("mut ");
                }
                self.w("self: ");
                self.ty(ty);
            }
            Param::Receiver { own, mutable, ty: None } => self.w(match (own, mutable) {
                (false, false) => "&self",
                (false, true) => "&mut self",
                (true, false) => "self",
                (true, true) => "mut self",
            }),
            Param::RefReceiver { lifetime, mutable } => {
                let name = if lifetime == "_" { "'_".to_string() } else { format!("'{lifetime}") };
                self.w(&format!("&{name} {}self", if *mutable { "mut " } else { "" }));
            }
            Param::Variadic => self.w("..."),
            Param::Typed { meta, pat, ty } => {
                for m in meta {
                    self.meta(m);
                    self.w(" ");
                }
                self.pat(pat);
                self.w(": ");
                self.ty(ty);
                self.scopes.declare_pattern(pat);
            }
        }
    }

    fn fields_named(&mut self, fields: &[Field], inline: bool) {
        if inline {
            self.w(" { ");
            for (i, f) in fields.iter().enumerate() {
                if i > 0 {
                    self.w(", ");
                }
                for m in &f.meta {
                    self.meta_in_line(m);
                    self.w(" ");
                }
                self.field(f);
            }
            self.w(" }");
            return;
        }
        self.w(" {");
        self.indent += 1;
        for f in fields {
            self.comments_before(f.span.start);
            self.metas(&f.meta);
            self.nl();
            self.field(f);
            self.w(",");
            self.trailing_comment(f.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    fn field(&mut self, f: &Field) {
        if !f.vis.is_empty() {
            self.w(&f.vis);
            self.w(" ");
        }
        if let Some(name) = &f.name {
            self.w(name);
            self.w(": ");
        }
        self.ty(&f.ty);
    }

    fn fields_tuple(&mut self, fields: &[Field]) {
        self.w("(");
        for (i, f) in fields.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            for m in &f.meta {
                self.meta_in_line(m);
                self.w(" ");
            }
            self.field(f);
        }
        self.w(")");
    }

    fn struct_decl(&mut self, vis: &str, s: &StructDecl, cfgs: &[Meta]) {
        self.w(vis);
        self.w(if s.union { "union " } else { "struct " });
        self.w(&s.name);
        self.generic_params(&s.generics.params);
        match &s.fields {
            Fields::Unit => {
                self.where_clause(&s.generics.where_preds);
                self.w(";");
            }
            Fields::Tuple(fields) => {
                self.fields_tuple(fields);
                self.where_clause(&s.generics.where_preds);
                self.w(";");
            }
            Fields::Named(fields) => {
                self.where_clause(&s.generics.where_preds);
                self.fields_named(fields, false);
            }
        }
        self.members(&s.name, &s.generics, &s.members, cfgs);
    }

    fn enum_decl(&mut self, vis: &str, e: &EnumDecl, cfgs: &[Meta]) {
        self.w(vis);
        self.w("enum ");
        self.w(&e.name);
        self.generic_params(&e.generics.params);
        self.where_clause(&e.generics.where_preds);
        self.w(" {");
        self.indent += 1;
        for v in &e.variants {
            self.comments_before(v.span.start);
            self.metas(&v.meta);
            self.nl();
            self.w(&v.name);
            match &v.fields {
                Fields::Unit => {}
                Fields::Tuple(fields) => self.fields_tuple(fields),
                Fields::Named(fields) => self.fields_named(fields, true),
            }
            if let Some(d) = &v.discriminant {
                self.w(" = ");
                self.expr(d, Ctx::Value);
            }
            self.w(",");
            self.trailing_comment(v.span.end);
        }
        self.indent -= 1;
        self.nl();
        self.w("}");
        self.members(&e.name, &e.generics, &e.members, cfgs);
    }

    /// Methods and nested trait impls of a type become separate `impl` blocks.
    /// `cfgs` are the type's `cfg` attributes, which they all need.
    fn members(&mut self, name: &str, generics: &Generics, members: &[Member], cfgs: &[Meta]) {
        let (operators, inherent): (Vec<&Item>, Vec<&Item>) = members
            .iter()
            .filter_map(|m| match m {
                Member::Item(i) => Some(i),
                Member::TraitImpl(_) => None,
            })
            .partition(|i| is_operator_fn(i));
        for item in operators {
            self.blank_line();
            self.impl_attrs(cfgs);
            self.operator_impl(item, generics, &|s| {
                s.w(name);
                s.params_as_args(&generics.params);
            });
        }
        if !inherent.is_empty() {
            self.blank_line();
            self.impl_attrs(cfgs);
            self.w("impl");
            self.generic_params(&impl_params(&generics.params));
            self.w(" ");
            self.w(name);
            self.params_as_args(&generics.params);
            self.where_clause(&generics.where_preds);
            self.w(" {");
            self.indent += 1;
            for (i, item) in inherent.iter().enumerate() {
                if i > 0 && self.gap_before(inherent[i - 1].span.end, item.span.start, true) {
                    self.blank_line();
                } else {
                    self.nl();
                }
                self.comments_before(item.span.start);
                self.item(item);
                self.trailing_comment(item.span.end);
            }
            self.indent -= 1;
            self.nl();
            self.w("}");
        }
        for m in members {
            let Member::TraitImpl(imp) = m else { continue };
            self.blank_line();
            let start = self.out.len();
            self.metas(&imp.docs);
            self.impl_attrs(cfgs);
            let params = impl_params(generics.params.iter().chain(&imp.generics.params));
            let mut preds = generics.where_preds.clone();
            preds.extend(imp.generics.where_preds.iter().cloned());
            // A const parameter of the impl is a value inside it: `M.max(1)`.
            self.scopes.push();
            for p in &imp.generics.params {
                if let GenericParam::Const { name, .. } = p {
                    self.scopes.declare(name);
                }
            }
            // Its lifetimes are in scope in it, also in the code in braces of
            // a format string.
            let outer_lifetimes = self.lifetimes.len();
            self.lifetimes.extend(lifetime_params(&imp.generics.params));
            self.w(&imp.qualifiers);
            self.w("impl");
            self.generic_params(&params);
            self.w(" ");
            if let Some(t) = &imp.trait_ {
                self.ty(t);
            }
            self.w(" for ");
            self.w(name);
            self.params_as_args(&generics.params);
            self.where_clause(&preds);
            self.item_body(&imp.items);
            self.lifetimes.truncate(outer_lifetimes);
            self.scopes.pop();
            self.seg(start, imp.span);
        }
    }

    // ---- generics and types --------------------------------------------

    fn generic_params(&mut self, params: &[GenericParam]) {
        if params.is_empty() {
            return;
        }
        self.w("<");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match p {
                GenericParam::Lifetime { name, bounds } => {
                    self.w("'");
                    self.w(name);
                    if !bounds.is_empty() {
                        self.w(": ");
                        let text = bounds.iter().map(|b| format!("'{b}")).collect::<Vec<_>>().join(" + ");
                        self.w(&text);
                    }
                }
                GenericParam::Type { name, bounds, default } => {
                    self.w(name);
                    if !bounds.is_empty() {
                        self.w(": ");
                        self.bounds(bounds);
                    }
                    if let Some(d) = default {
                        self.w(" = ");
                        self.ty(d);
                    }
                }
                GenericParam::Const { name, ty, default } => {
                    self.w("const ");
                    self.w(name);
                    self.w(": ");
                    self.ty(ty);
                    if let Some(d) = default {
                        self.w(" = ");
                        // A name stays bare, as Rust writes it there:
                        // `const N: usize = LIMIT`.
                        if matches!(d.kind, ExprKind::Ident(_)) {
                            self.expr(d, Ctx::Value);
                        } else {
                            self.const_arg(d);
                        }
                    }
                }
            }
        }
        self.w(">");
    }

    /// The parameters of a declaration, repeated as arguments: `<'a, T, N>`.
    fn params_as_args(&mut self, params: &[GenericParam]) {
        if params.is_empty() {
            return;
        }
        let names: Vec<String> = params
            .iter()
            .map(|p| match p {
                GenericParam::Lifetime { name, .. } => format!("'{name}"),
                GenericParam::Type { name, .. } | GenericParam::Const { name, .. } => name.clone(),
            })
            .collect();
        self.w("<");
        self.w(&names.join(", "));
        self.w(">");
    }

    fn hrtb(&mut self, names: &[String]) {
        if !names.is_empty() {
            self.w("for<");
            let text = names.iter().map(|n| format!("'{n}")).collect::<Vec<_>>().join(", ");
            self.w(&text);
            self.w("> ");
        }
    }

    fn bounds(&mut self, bounds: &[Bound]) {
        for (i, b) in bounds.iter().enumerate() {
            if i > 0 {
                self.w(" + ");
            }
            match b {
                Bound::Use(names) => {
                    let list: Vec<String> =
                        names.iter().map(|(n, lifetime)| if *lifetime || n == "_" { format!("'{n}") } else { n.clone() }).collect();
                    self.w("use<");
                    self.w(&list.join(", "));
                    self.w(">");
                }
                Bound::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                Bound::Trait { maybe, hrtb, path } => {
                    if *maybe {
                        self.w("?");
                    }
                    self.hrtb(hrtb);
                    self.ty(path);
                }
            }
        }
    }

    fn where_clause(&mut self, preds: &[WherePred]) {
        if preds.is_empty() {
            return;
        }
        self.w(" where ");
        for (i, p) in preds.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.hrtb(&p.hrtb);
            match &p.subject {
                WhereSubject::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                WhereSubject::Type(t) => self.ty(t),
            }
            self.w(": ");
            self.bounds(&p.bounds);
        }
    }

    fn const_arg(&mut self, e: &Expr) {
        // Rust takes a literal without braces, or a negative one, and
        // nothing else: `Grid<-1>`, but `Grid<{ -N }>`.
        let bare = match &e.kind {
            ExprKind::Lit(_) | ExprKind::Str { .. } => true,
            ExprKind::Unary { op: "-", expr } => matches!(expr.kind, ExprKind::Lit(_)),
            _ => false,
        };
        if bare {
            self.expr(e, Ctx::Value);
        } else {
            self.w("{ ");
            self.at_block_start(e);
            self.expr(e, Ctx::Value);
            self.w(" }");
        }
    }

    fn generic_args(&mut self, args: &[GenericArg]) {
        self.w("<");
        for (i, a) in args.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            match a {
                GenericArg::Lifetime(n) => {
                    self.w("'");
                    self.w(n);
                }
                GenericArg::Type(t) => self.ty(t),
                GenericArg::Const(e) => self.const_arg(e),
                GenericArg::Binding(n, args, t) => {
                    self.w(n);
                    if !args.is_empty() {
                        self.generic_args(args);
                    }
                    self.w(" = ");
                    self.ty(t);
                }
                GenericArg::Constraint(n, bounds) => {
                    self.w(n);
                    self.w(": ");
                    self.bounds(bounds);
                }
            }
        }
        self.w(">");
    }

    fn type_list(&mut self, types: &[Type]) {
        for (i, t) in types.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.ty(t);
        }
    }

    fn path_seg(&mut self, seg: &PathSeg) {
        self.w(&seg.name);
        if !seg.args.is_empty() {
            self.generic_args(&seg.args);
        }
        if let Some((params, ret)) = &seg.fn_sugar {
            self.w("(");
            self.type_list(params);
            self.w(")");
            if let Some(r) = ret {
                self.w(" -> ");
                self.ty(r);
            }
        }
    }

    fn path(&mut self, p: &Path) {
        for (i, seg) in p.segments.iter().enumerate() {
            if i > 0 {
                self.w("::");
            }
            if seg.name == "super" && p.segments[..i].iter().all(|s| s.name == "super") {
                self.w(self.super_word(i));
                continue;
            }
            self.path_seg(seg);
        }
    }

    /// A `super` that `before` others come before, at the start of a path,
    /// as Rust needs it: in a test, which sits in `rim_tests`, the one that
    /// goes past the test's module goes up once more.
    fn super_word(&self, before: usize) -> &'static str {
        if self.test_mods == Some(before) { "super::super" } else { "super" }
    }

    /// A name of a path written as an expression: `super` as Rust needs it.
    fn path_name<'a>(&self, base: Option<&Expr>, name: &'a str) -> &'a str {
        let before = match base {
            None => Some(0),
            Some(base) => only_supers(base),
        };
        match before {
            Some(before) if name == "super" => self.super_word(before),
            _ => name,
        }
    }

    /// The path of a pattern: `Kind::A`.
    fn pat_path(&mut self, segments: &[String], span: Span) {
        if let Some(first) = segments.first() {
            self.check_self(first, span);
        }
        for (i, s) in segments.iter().enumerate() {
            if i > 0 {
                self.w("::");
            }
            if s == "super" && segments[..i].iter().all(|s| s == "super") {
                self.w(self.super_word(i));
            } else {
                self.w(s);
            }
        }
    }

    /// The type after `&` or `*const`: `&dyn A + B` and `*const dyn A + B`
    /// need parentheses in Rust.
    fn referent(&mut self, inner: &Type) {
        let multi = matches!(&inner.kind, TypeKind::Dyn(b) | TypeKind::ImplTrait(b) if b.len() > 1);
        if multi {
            self.w("(");
        }
        self.ty(inner);
        if multi {
            self.w(")");
        }
    }

    fn ty(&mut self, t: &Type) {
        let start = self.out.len();
        match &t.kind {
            TypeKind::Path(p) => {
                if let Some(first) = p.segments.first() {
                    self.check_self(&first.name, t.span);
                }
                self.path(p)
            }
            TypeKind::Macro { path, body } => {
                self.path(path);
                // Rust writes these with brackets: `Token![,]`.
                match body.strip_prefix('{').and_then(|b| b.strip_suffix('}')) {
                    Some(inner) if !inner.contains('\n') => {
                        self.w("![");
                        self.w(inner.trim());
                        self.w("]");
                    }
                    _ => {
                        self.w("! ");
                        self.raw_text(body);
                    }
                }
            }
            TypeKind::Ref { lifetime, mutable, inner } => {
                self.w("&");
                if let Some(l) = lifetime {
                    self.w("'");
                    self.w(l);
                    self.w(" ");
                }
                if *mutable {
                    self.w("mut ");
                }
                self.referent(inner);
            }
            TypeKind::Ptr { mutable, inner } => {
                self.w(if *mutable { "*mut " } else { "*const " });
                self.referent(inner);
            }
            TypeKind::Slice(inner) => {
                self.w("[");
                self.ty(inner);
                self.w("]");
            }
            TypeKind::Array(inner, len) => {
                self.w("[");
                self.ty(inner);
                self.w("; ");
                self.expr(len, Ctx::Value);
                self.w("]");
            }
            TypeKind::Tuple(items) => {
                self.w("(");
                self.type_list(items);
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            // `&(T?)` needs its parentheses in Rustim but `&Option<T>` does not.
            TypeKind::Paren(inner) if matches!(inner.kind, TypeKind::Option(_) | TypeKind::Result(..)) => {
                self.ty(inner);
            }
            TypeKind::Paren(inner) => {
                self.w("(");
                self.ty(inner);
                self.w(")");
            }
            TypeKind::FnPtr { qualifiers, params, variadic, ret } => {
                self.w(qualifiers);
                self.w("fn(");
                for (i, (meta, name, ty)) in params.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    for m in meta {
                        self.meta_in_line(m);
                        self.w(" ");
                    }
                    if let Some(name) = name {
                        self.w(name);
                        self.w(": ");
                    }
                    self.ty(ty);
                }
                if *variadic {
                    self.w(if params.is_empty() { "..." } else { ", ..." });
                }
                self.w(")");
                if let Some(r) = ret {
                    self.w(" -> ");
                    self.ty(r);
                }
            }
            TypeKind::Dyn(bounds) => {
                self.w("dyn ");
                self.bounds(bounds);
            }
            TypeKind::ImplTrait(bounds) => {
                self.w("impl ");
                self.bounds(bounds);
            }
            // Parentheses written to group a type for `?` or `!` have done
            // their work: `(fn() -> u8)?` is `Option<fn() -> u8>`.
            TypeKind::Option(inner) => {
                self.w("Option<");
                self.ty(unparen(inner));
                self.w(">");
            }
            TypeKind::Result(ok, err) => {
                self.w("Result<");
                self.ty(unparen(ok));
                self.w(", ");
                self.ty(unparen(err));
                self.w(">");
            }
            TypeKind::Never => self.w("!"),
            TypeKind::Infer => self.w("_"),
            TypeKind::Qualified { ty, trait_, rest } => {
                self.w("<");
                self.ty(ty);
                self.w(" as ");
                self.path(trait_);
                self.w(">");
                for seg in rest {
                    self.w("::");
                    self.path_seg(seg);
                }
            }
        }
        self.seg(start, t.span);
    }

    // ---- patterns ------------------------------------------------------

    fn pat_list(&mut self, pats: &[Pat]) {
        for (i, p) in pats.iter().enumerate() {
            if i > 0 {
                self.w(", ");
            }
            self.pat(p);
        }
    }

    fn pat(&mut self, p: &Pat) {
        let start = self.out.len();
        match &p.kind {
            PatKind::Wild => self.w("_"),
            PatKind::Rest => self.w(".."),
            PatKind::Binding { by_ref, mutable, name, sub } => {
                if *by_ref {
                    self.w("ref ");
                }
                if *mutable {
                    self.w("mut ");
                }
                self.w(name);
                if let Some(s) = sub {
                    self.w(" @ ");
                    self.pat(s);
                }
            }
            PatKind::Lit(text) => self.w(text),
            PatKind::Range { lo, hi, inclusive } => {
                if let Some(lo) = lo {
                    self.pat(lo);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(hi) = hi {
                    self.pat(hi);
                }
            }
            PatKind::Path(segments) => self.pat_path(segments, p.span),
            PatKind::TupleStruct { path, pats } => {
                self.pat_path(path, p.span);
                self.w("(");
                self.pat_list(pats);
                self.w(")");
            }
            PatKind::Struct { path, fields, rest } => {
                self.pat_path(path, p.span);
                self.w(" { ");
                for (i, (meta, name, sub)) in fields.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    for m in meta {
                        self.meta_in_line(m);
                        self.w(" ");
                    }
                    // `S { mut x }` binds the field under its own name.
                    if let Some(Pat { kind: PatKind::Binding { by_ref, mutable, name: bound, sub: None }, .. }) = sub
                        && bound == name
                    {
                        self.w(if *by_ref { "ref " } else { "" });
                        self.w(if *mutable { "mut " } else { "" });
                        self.w(name);
                        continue;
                    }
                    self.w(name);
                    if let Some(s) = sub {
                        self.w(": ");
                        self.pat(s);
                    }
                }
                if *rest {
                    if !fields.is_empty() {
                        self.w(", ");
                    }
                    self.w("..");
                }
                self.w(" }");
            }
            PatKind::Tuple(pats) => {
                self.w("(");
                self.pat_list(pats);
                if pats.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            PatKind::Slice(pats) => {
                self.w("[");
                self.pat_list(pats);
                self.w("]");
            }
            PatKind::Ref { mutable, pat } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.pat(pat);
            }
            PatKind::Or(alts) => {
                for (i, a) in alts.iter().enumerate() {
                    if i > 0 {
                        self.w(" | ");
                    }
                    self.pat(a);
                }
            }
            PatKind::Paren(inner) => {
                self.w("(");
                self.pat(inner);
                self.w(")");
            }
        }
        self.seg(start, p.span);
    }

    // ---- statements and blocks -----------------------------------------

    fn block(&mut self, b: &Block, ctx: Ctx) {
        self.block_then(b, ctx, None);
    }

    /// A block, with `last` written after its statements if given.
    fn block_then(&mut self, b: &Block, ctx: Ctx, last: Option<&str>) {
        if b.stmts.is_empty() {
            self.w("{}");
            return;
        }
        self.w("{");
        self.indent += 1;
        self.scopes.push();
        self.scopes.declare_block_items(&b.stmts);
        let saved = std::mem::take(&mut self.cond_depth);
        // A last line `()` closes the block: what is before it are all
        // statements, and the block has no value. Nothing is written for
        // it, so a block that never gets there is still one that never ends.
        let is_unit = |s: &Stmt| {
            s.attrs.is_empty() && matches!(&s.kind, StmtKind::Expr(e) if matches!(&e.kind, ExprKind::Tuple(items) if items.is_empty()))
        };
        let closed = ctx == Ctx::Value && b.stmts.len() > 1 && is_unit(&b.stmts[b.stmts.len() - 1]);
        let stmts = if closed { &b.stmts[..b.stmts.len() - 1] } else { &b.stmts[..] };
        let n = stmts.len();
        // Under `@cfg`, a statement before the last can turn out to be the
        // last: `@cfg(unix)` on one block and `@cfg(windows)` on the next.
        let has_cfg = |s: &Stmt| s.attrs.iter().any(|m| matches!(m, Meta::Attr { inner: false, text } if text.starts_with("cfg(")));
        let mut first_last = n - 1;
        while first_last > 0 && has_cfg(&stmts[first_last]) && has_cfg(&stmts[first_last - 1]) {
            first_last -= 1;
        }
        for (i, s) in stmts.iter().enumerate() {
            // Keep the blank lines that separate groups of statements.
            if i > 0 && self.gap_before(stmts[i - 1].span.end, s.span.start, false) {
                self.blank_line();
            }
            self.comments_before(s.span.start);
            self.fresh_line();
            let last = i == n - 1;
            let is_value = ctx == Ctx::Value
                && ((last && !closed) || (!last && i >= first_last && matches!(&s.kind, StmtKind::Expr(e) if block_like(e))));
            let written = self.out.len();
            let col = self.col(s.span.start);
            let outer = std::mem::replace(&mut self.stmt_col, col);
            self.stmt(s, is_value);
            self.stmt_col = outer;
            if closed && last {
                match &s.kind {
                    // What ends in a block needs its `;` here, or Rust would
                    // read it as the value: `{ unsafe { free() }; }`.
                    StmtKind::Expr(e) if block_like(e) => self.w(";"),
                    // So does a `rust` block that ends in an expression, before
                    // any comment after it. After an item or a `;`, Rust would
                    // warn of one `;` too many.
                    StmtKind::Item(item) if matches!(item.kind, ItemKind::RawRust(_)) => {
                        if let Some(end) = crate::rust_text::open_expression_end(&self.out[written..]) {
                            self.insert(written + end, ";");
                        }
                    }
                    _ => {}
                }
            }
            self.trailing_comment(s.span.end);
        }
        // The block's indentation: where its first line starts, before any
        // comment there (`/* first */ let x = 1`). A block of one expression
        // on the line of its head is to the right of the statement it is
        // in, also where a string over several lines brings the expression
        // further left: `if c then "a\n" else b`.
        let mut block_col = self.col(b.span.start);
        if b.stmts.len() == 1 && b.span == b.stmts[0].span {
            block_col = block_col.max(self.stmt_col + 1);
        }
        self.comments_at_block_end(b.stmts[b.stmts.len() - 1].span.end, block_col);
        // After the last statement of a program, if it never ends, `Ok(())`
        // could never be reached, and rustc would say so of code the author
        // did not write.
        if let Some(last) = last
            && !(self.script_main && self.never_ends(&b.stmts[b.stmts.len() - 1]))
        {
            self.fresh_line();
            self.w(last);
        }
        self.cond_depth = saved;
        self.scopes.pop();
        self.indent -= 1;
        self.nl();
        self.w("}");
    }

    /// Whether a statement, with no attribute on it, is known never to end
    /// (spec 12).
    fn never_ends(&self, stmt: &Stmt) -> bool {
        match &stmt.kind {
            StmtKind::Expr(e) if stmt.attrs.is_empty() => self.expr_never_ends(e),
            _ => false,
        }
    }

    /// Whether an expression is known never to end: a `return`; a call of
    /// the builtin `panic`, `todo`, `unimplemented` or `unreachable`, of the
    /// standard library's `process.exit` or `process.abort`, or of a
    /// function of the file that returns `!`; or a `loop` with no `break`
    /// in it. Parentheses and generic arguments change nothing. A function
    /// or a local that takes a builtin's name, where the statement is, is
    /// not the builtin; a local named `process` is not the module. Asked
    /// once the expression is written.
    fn expr_never_ends(&self, e: &Expr) -> bool {
        fn path(e: &Expr) -> Vec<&str> {
            match &e.kind {
                ExprKind::Ident(name) => vec![name.as_str()],
                ExprKind::Field { base, name } | ExprKind::PathSeg { base, name } => {
                    let mut p = path(base);
                    p.push(name.as_str());
                    p
                }
                _ => Vec::new(),
            }
        }
        let panics = |name: &str| {
            matches!(name, "panic" | "todo" | "unimplemented" | "unreachable") && self.scopes.is_builtin_macro(name)
        };
        let local = |name: &str| self.scopes.is_local(name);
        match &e.kind {
            // A pipe is the call it stands for.
            ExprKind::Paren(inner) | ExprKind::Pipe(inner) => self.expr_never_ends(inner),
            ExprKind::Call { callee, .. } => {
                let callee = match &callee.kind {
                    ExprKind::Generic { base, .. } => base,
                    _ => callee,
                };
                match path(callee).as_slice() {
                    ["std", "process", "exit" | "abort"] => !local("std"),
                    ["::std", "process", "exit" | "abort"] => true,
                    ["process", "exit" | "abort"] => self.std_process && !local("process"),
                    [name] if panics(name) => true,
                    [name] => !local(name) && self.never_fns.iter().any(|f| f == name),
                    _ => false,
                }
            }
            ExprKind::MacroCall { path: callee, .. } => matches!(path(callee).as_slice(), [name] if panics(name)),
            ExprKind::Return(_) => true,
            // A `break` anywhere in it may leave it. The loop has been
            // written, and with it the code in the braces of its format
            // strings.
            ExprKind::Loop { .. } => !self.breaking_loops.contains(&e.span),
            _ => false,
        }
    }

    fn stmt(&mut self, s: &Stmt, tail_value: bool) {
        for m in &s.attrs {
            self.meta(m);
            self.nl();
        }
        let start = self.out.len();
        match &s.kind {
            StmtKind::Let { pat, ty, init, else_ } => {
                self.w("let ");
                self.pat(pat);
                if let Some(t) = ty {
                    self.w(": ");
                    self.ty(t);
                }
                if let Some(e) = init {
                    self.w(" = ");
                    let at = self.out.len();
                    let written = self.segments.len();
                    self.expr(e, Ctx::Value);
                    // Rust refuses a `}` just before the `else` of `let ...
                    // else`, and a `&&` or `||` in its value.
                    let lazy = matches!(&e.kind, ExprKind::Binary { op: "&&" | "||", .. });
                    if else_.is_some() && (lazy || self.out.trim_end().ends_with('}')) {
                        self.out.insert(at, '(');
                        for s in &mut self.segments[written..] {
                            s.start += 1;
                            s.end += 1;
                        }
                        self.w(")");
                    }
                }
                if let Some(b) = else_ {
                    self.w(" else ");
                    self.block(b, Ctx::Unit);
                }
                self.w(";");
                // Declared after the initializer, so `let x = x.len()` sees the old `x`.
                self.scopes.declare_pattern(pat);
            }
            StmtKind::Expr(e) => {
                self.at_block_start(e);
                if tail_value {
                    self.expr(e, Ctx::Value);
                } else {
                    self.expr(e, Ctx::Unit);
                    if !block_like(e) {
                        self.w(";");
                    }
                }
            }
            StmtKind::Item(item) => {
                let outer = self.scopes.hide_locals();
                let main = std::mem::take(&mut self.script_main);
                self.item(item);
                self.script_main = main;
                self.scopes.restore_locals(outer);
            }
        }
        self.seg(start, s.span);
    }

    // ---- expressions ---------------------------------------------------

    fn expr(&mut self, e: &Expr, ctx: Ctx) {
        let start = self.out.len();
        let let_ok = std::mem::take(&mut self.let_ok);
        match &e.kind {
            ExprKind::Let { .. } if !let_ok => self.errors.push(
                Diag::new("`let` cannot be used as a value", e.span).with_help(
                    "a `let` is a statement, or the condition of `if` or `while` (`if let Some(x) = y`)",
                ),
            ),
            ExprKind::Binary { op, .. } if *op == "&&" => self.let_chain = let_ok,
            _ => {}
        }
        self.expr_inner(e, ctx);
        self.seg(start, e.span);
    }

    /// Emit an expression that is about to be followed by `.`, `?`, `(` or `[`.
    fn operand(&mut self, e: &Expr) {
        let wrap = block_like(e) || matches!(e.kind, ExprKind::Closure { .. } | ExprKind::Block { .. });
        if wrap {
            self.w("(");
        }
        self.expr(e, Ctx::Value);
        if wrap {
            self.w(")");
        }
    }

    /// A macro's name is always a path, whatever is in scope.
    fn macro_path(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Field { base, name } | ExprKind::PathSeg { base, name } => {
                self.macro_path(base);
                self.w("::");
                self.w(self.path_name(Some(base), name));
            }
            ExprKind::Ident(n) => {
                self.check_self(n, e.span);
                self.w(self.path_name(None, n))
            }
            _ => self.expr(e, Ctx::Value),
        }
    }

    /// Write a loop's label, which is in scope from here to the end of the
    /// loop, its head included: the loop pops it.
    fn label(&mut self, label: &Option<String>) {
        if let Some(l) = label {
            self.w("'");
            self.w(l);
            self.w(": ");
            self.labels.push(l.clone());
        }
    }

    fn expr_inner(&mut self, e: &Expr, ctx: Ctx) {
        match &e.kind {
            ExprKind::Lit(text) => self.w(text),
            ExprKind::Str { kind, raw } => match kind {
                StrKind::Format => {
                    self.w("format!(");
                    self.format_args(raw, None, e.span);
                    self.w(")");
                }
                _ => self.w(raw),
            },
            ExprKind::Ident(name) => {
                self.check_self(name, e.span);
                self.w(self.path_name(None, name))
            }
            ExprKind::Field { base, name } => {
                // `(T as Trait).name` is Rust's `<T as Trait>::name`.
                if let ExprKind::Paren(inner) = &base.kind
                    && let ExprKind::Cast { expr: subject, ty } = &inner.kind
                        && self.scopes.kind(subject) == Kind::Type {
                            self.w("<");
                            self.expr(subject, Ctx::Value);
                            self.w(" as ");
                            self.ty(ty);
                            self.w(">::");
                            self.w(name);
                            return;
                        }
                let kind = self.scopes.kind(base);
                self.operand(base);
                self.w(if kind == Kind::Value { "." } else { "::" });
                self.w(self.path_name(Some(base), name));
            }
            ExprKind::PathSeg { base, name } => {
                // `(T as Trait)::name` is Rust's `<T as Trait>::name`,
                // whatever `T` looks like.
                if let ExprKind::Paren(inner) = &base.kind
                    && let ExprKind::Cast { expr: subject, ty } = &inner.kind
                {
                    self.w("<");
                    self.expr(subject, Ctx::Value);
                    self.w(" as ");
                    self.ty(ty);
                    self.w(">::");
                    self.w(name);
                    return;
                }
                // `([u8])::len(x)` is Rust's `<[u8]>::len(x)`: a path that
                // starts at a type which is not a name.
                if let ExprKind::Paren(inner) = &base.kind {
                    self.w("<");
                    self.expr(inner, Ctx::Value);
                    self.w(">::");
                    self.w(name);
                    return;
                }
                self.expr(base, Ctx::Value);
                self.w("::");
                self.w(self.path_name(Some(base), name));
            }
            ExprKind::Generic { base, args } => {
                self.expr(base, Ctx::Value);
                self.w("::");
                self.generic_args(args);
            }
            ExprKind::Index { base, index } => {
                self.operand(base);
                self.w("[");
                self.no_cond(|s| s.expr(index, Ctx::Value));
                self.w("]");
            }
            ExprKind::Call { callee, args, semi } => {
                if let ExprKind::Ident(name) = &callee.kind
                    && self.scopes.is_builtin_macro(name) {
                        self.no_cond(|s| s.builtin(name, args, *semi));
                        return;
                    }
                if *semi {
                    self.errors.push(Diag::new("`;` between arguments is only valid in `vec(value; count)`", e.span));
                }
                self.operand(callee);
                self.w("(");
                self.no_cond(|s| s.list(args));
                self.w(")");
            }
            ExprKind::MacroCall { path, body } => {
                // At the start of a statement Rust takes a macro called with
                // braces for all of it, and what follows for another
                // statement: `(m! { a }) - 1`.
                let wrap = matches!(body, MacroBody::Raw(_)) && self.block_start.take() == Some(self.out.len());
                if wrap {
                    self.w("(");
                }
                self.macro_path(path);
                self.w("!");
                match body {
                    MacroBody::Raw(text) => {
                        self.w(" ");
                        self.raw_text(text);
                        if wrap {
                            self.w(")");
                        }
                    }
                    MacroBody::Args { open, args, seps } => {
                        let close = if *open == '(' { ")" } else { "]" };
                        self.out.push(*open);
                        self.no_cond(|s| {
                            for (i, a) in args.iter().enumerate() {
                                s.expr(a, Ctx::Value);
                                if let Some(sep) = seps.get(i) {
                                    s.out.push(*sep);
                                    if i + 1 < args.len() {
                                        s.w(" ");
                                    }
                                }
                            }
                        });
                        self.w(close);
                    }
                }
            }
            ExprKind::Matches { expr, pat, guard } => {
                self.w("matches!(");
                self.no_cond(|s| {
                    s.expr(expr, Ctx::Value);
                    s.w(", ");
                    s.scopes.push();
                    s.pat(pat);
                    s.scopes.declare_pattern(pat);
                    if let Some(g) = guard {
                        s.w(" if ");
                        s.expr(g, Ctx::Value);
                    }
                    s.scopes.pop();
                });
                self.w(")");
            }
            ExprKind::StructLit { path, fields, base, rest } => {
                let wrap = self.cond_depth > 0;
                if wrap {
                    self.w("(");
                }
                self.expr(path, Ctx::Value);
                if fields.is_empty() && base.is_none() && !rest {
                    self.w(" {}");
                } else {
                    self.w(" { ");
                    self.no_cond(|s| {
                        for (i, FieldInit { meta, name, value }) in fields.iter().enumerate() {
                            if i > 0 {
                                s.w(", ");
                            }
                            for m in meta {
                                s.meta_in_line(m);
                                s.w(" ");
                            }
                            s.w(name);
                            if let Some(v) = value {
                                s.w(": ");
                                s.expr(v, Ctx::Value);
                            }
                        }
                        if base.is_some() || *rest {
                            if !fields.is_empty() {
                                s.w(", ");
                            }
                            s.w("..");
                            if let Some(b) = base {
                                s.expr(b, Ctx::Value);
                            }
                        }
                    });
                    self.w(" }");
                }
                if wrap {
                    self.w(")");
                }
            }
            ExprKind::Unary { op, expr } => {
                self.w(op);
                self.expr(expr, Ctx::Value);
            }
            ExprKind::Not(inner) => {
                let simple = matches!(
                    inner.kind,
                    ExprKind::Lit(_)
                        | ExprKind::Ident(_)
                        | ExprKind::Field { .. }
                        | ExprKind::PathSeg { .. }
                        | ExprKind::Generic { .. }
                        | ExprKind::Call { .. }
                        | ExprKind::Index { .. }
                        | ExprKind::Paren(_)
                        | ExprKind::MacroCall { .. }
                        | ExprKind::Matches { .. }
                        | ExprKind::Try(_)
                        | ExprKind::Await(_)
                );
                self.w("!");
                if simple {
                    self.expr(inner, Ctx::Value);
                } else {
                    self.w("(");
                    self.no_cond(|s| s.expr(inner, Ctx::Value));
                    self.w(")");
                }
            }
            ExprKind::Ref { mutable, expr } => {
                self.w(if *mutable { "&mut " } else { "&" });
                self.expr(expr, Ctx::Value);
            }
            ExprKind::Binary { op, op_span, lhs, rhs } => {
                let chain = std::mem::take(&mut self.let_chain);
                // `x as T < y` and `a + x as T << 2` would start a generic
                // argument list in Rust, and a leading block would end the
                // statement early.
                let wrap = block_like(lhs)
                    || (ends_with_cast(lhs) && op.starts_with('<'))
                    // Rust does not chain comparisons; on one line they group
                    // from the left: `a == b == c` is `(a == b) == c`.
                    || (is_comparison(op) && matches!(&lhs.kind, ExprKind::Binary { op, .. } if is_comparison(op)));
                if wrap {
                    self.w("(");
                }
                self.let_ok = chain;
                self.expr(lhs, Ctx::Value);
                if wrap {
                    self.w(")");
                }
                self.w(" ");
                let at = self.out.len();
                self.w(op);
                self.seg(at, *op_span);
                self.w(" ");
                self.let_ok = chain;
                self.expr(rhs, Ctx::Value);
            }
            ExprKind::Assign { op, lhs, rhs } => {
                self.expr(lhs, Ctx::Value);
                self.w(" ");
                self.w(op);
                self.w(" ");
                self.expr(rhs, Ctx::Value);
            }
            ExprKind::Range { lo, hi, inclusive } => {
                if let Some(lo) = lo {
                    self.expr(lo, Ctx::Value);
                }
                self.w(if *inclusive { "..=" } else { ".." });
                if let Some(hi) = hi {
                    // In a head Rust ends a range before a block, and takes
                    // the block for the body: `for i in 0..({ ... }).len() {`.
                    if self.cond_depth > 0 {
                        self.block_start = Some(self.out.len());
                    }
                    self.expr(hi, Ctx::Value);
                }
            }
            ExprKind::Cast { expr, ty } => {
                self.expr(expr, Ctx::Value);
                self.w(" as ");
                self.ty(ty);
            }
            ExprKind::Try(inner) => {
                self.check_lazy("`?`", e.span);
                self.operand(inner);
                self.w("?");
            }
            ExprKind::DotClosure(body) => {
                let name = self.fresh("it");
                self.w(&format!("|{name}| "));
                self.it_names.push(name);
                // A closure is a function of its own.
                let lazy = std::mem::take(&mut self.in_lazy);
                let hidden = std::mem::take(&mut self.in_hidden_loop);
                let main = std::mem::take(&mut self.script_main);
                self.no_cond(|s| s.expr(body, Ctx::Value));
                self.in_lazy = lazy;
                self.in_hidden_loop = hidden;
                self.script_main = main;
                self.it_names.pop();
            }
            ExprKind::It => {
                let name = self.it_names.last().cloned().unwrap_or_else(|| "it".to_string());
                self.w(&name);
            }
            ExprKind::Comprehension { element, clauses, moves, .. } => {
                self.lazy_comprehension(element, clauses, *moves, e.span);
            }
            ExprKind::Pipe(call) => {
                // The parser has already made the call. A formatting macro
                // cannot take the value: its first argument is the format.
                let mut target = &**call;
                while let ExprKind::Try(inner) | ExprKind::Await(inner) = &target.kind {
                    target = inner;
                }
                if let ExprKind::Call { callee, .. } = &target.kind
                    && let ExprKind::Ident(name) = &callee.kind
                    && name != "dbg"
                    && self.scopes.is_builtin_macro(name)
                {
                    self.errors.push(
                        Diag::new(format!("`{name}` is a macro and cannot be the target of `|>`"), callee.span)
                            .with_help(format!("call it directly: `{name}(...)`")),
                    );
                }
                self.expr(call, ctx);
            }
            ExprKind::Await(inner) => {
                self.check_lazy("`.await`", e.span);
                self.operand(inner);
                self.w(".await");
            }
            ExprKind::Tuple(items) => {
                self.w("(");
                self.no_cond(|s| s.list(items));
                if items.len() == 1 {
                    self.w(",");
                }
                self.w(")");
            }
            ExprKind::Array(items) => {
                self.w("[");
                self.no_cond(|s| s.list(items));
                self.w("]");
            }
            ExprKind::ArrayRepeat(value, len) => {
                self.w("[");
                self.no_cond(|s| {
                    s.expr(value, Ctx::Value);
                    s.w("; ");
                    s.expr(len, Ctx::Value);
                });
                self.w("]");
            }
            ExprKind::Meta { meta, expr } => {
                for m in meta {
                    self.meta_in_line(m);
                    self.w(" ");
                }
                // The attribute is the whole element's. Rust takes none
                // before a binary operation, a cast, a range or an
                // assignment, and gives `#[a] x + y` to `x` alone.
                let operation = matches!(
                    expr.kind,
                    ExprKind::Binary { .. } | ExprKind::Cast { .. } | ExprKind::Range { .. } | ExprKind::Assign { .. }
                );
                if operation {
                    self.w("(");
                    self.no_cond(|s| s.expr(expr, Ctx::Value));
                    self.w(")");
                } else {
                    self.expr(expr, ctx);
                }
            }
            ExprKind::Paren(inner) => {
                self.w("(");
                self.no_cond(|s| s.expr(inner, Ctx::Value));
                self.w(")");
            }
            ExprKind::Let { pat, expr } => {
                self.w("let ");
                self.pat(pat);
                self.w(" = ");
                // Rust ends the value of a `let` in a condition before `..`.
                if matches!(expr.kind, ExprKind::Range { .. }) {
                    self.w("(");
                    self.no_cond(|s| s.expr(expr, Ctx::Value));
                    self.w(")");
                } else {
                    self.expr(expr, Ctx::Value);
                }
                self.scopes.declare_pattern(pat);
            }
            ExprKind::If { cond, then, else_ } => {
                // The scope holds bindings made by `if let`.
                self.scopes.push();
                self.w("if ");
                self.let_cond(cond);
                self.w(" ");
                self.block(then, if else_.is_some() { ctx } else { Ctx::Unit });
                self.scopes.pop();
                if let Some(e) = else_ {
                    self.w(" else ");
                    self.expr(e, ctx);
                }
            }
            ExprKind::Match { scrutinee, arms } => {
                self.w("match ");
                self.cond(scrutinee);
                self.w(" {");
                self.indent += 1;
                let saved = std::mem::take(&mut self.cond_depth);
                for arm in arms {
                    self.comments_before(arm.pat.span.start);
                    self.metas(&arm.meta);
                    self.nl();
                    self.scopes.push();
                    self.pat(&arm.pat);
                    self.scopes.declare_pattern(&arm.pat);
                    if let Some(g) = &arm.guard {
                        self.w(" if ");
                        self.expr(g, Ctx::Value);
                    }
                    self.w(" => ");
                    match &arm.body.kind {
                        ExprKind::Block { prefix: "", block } => self.block(block, ctx),
                        _ if ctx == Ctx::Unit && !block_like(&arm.body) => {
                            self.w("{ ");
                            self.at_block_start(&arm.body);
                            self.expr(&arm.body, Ctx::Unit);
                            self.w("; }");
                        }
                        _ => {
                            self.at_block_start(&arm.body);
                            self.expr(&arm.body, ctx);
                            self.w(",");
                        }
                    }
                    self.trailing_comment(arm.body.span.end);
                    self.scopes.pop();
                }
                self.cond_depth = saved;
                self.indent -= 1;
                self.nl();
                self.w("}");
            }
            ExprKind::While { label, cond, body } => {
                self.label(label);
                self.scopes.push();
                self.w("while ");
                self.let_cond(cond);
                self.w(" ");
                self.own_loop(label, |s| s.block(body, Ctx::Unit));
                self.scopes.pop();
                self.labels.truncate(self.labels.len() - usize::from(label.is_some()));
            }
            ExprKind::Loop { label, body } => {
                self.label(label);
                self.w("loop ");
                let breaks = self.breaks;
                self.own_loop(label, |s| s.block(body, Ctx::Unit));
                if self.breaks > breaks {
                    self.breaking_loops.push(e.span);
                }
                self.labels.truncate(self.labels.len() - usize::from(label.is_some()));
            }
            ExprKind::For { label, pat, iter, body } => {
                self.label(label);
                self.w("for ");
                self.pat(pat);
                self.w(" in ");
                self.cond(iter);
                self.w(" ");
                self.scopes.push();
                self.scopes.declare_pattern(pat);
                self.own_loop(label, |s| s.block(body, Ctx::Unit));
                self.scopes.pop();
                self.labels.truncate(self.labels.len() - usize::from(label.is_some()));
            }
            ExprKind::Block { prefix, block } => {
                self.w(prefix);
                let is_async = prefix.starts_with("async");
                let inner = if is_async { Ctx::Value } else { ctx };
                // `return` in an async block leaves the block.
                let main = self.script_main && !is_async;
                let outer = std::mem::replace(&mut self.script_main, main);
                if is_async {
                    self.own_body(|s| s.block(block, inner));
                } else {
                    self.block(block, inner);
                }
                self.script_main = outer;
            }
            ExprKind::LabeledBlock { label, block } => {
                self.w("'");
                self.w(label);
                self.w(": ");
                self.inner_targets.push((Some(label.clone()), false));
                self.labels.push(label.clone());
                self.block(block, ctx);
                self.labels.pop();
                self.inner_targets.pop();
            }
            ExprKind::Closure { prefix, params, ret, body } => {
                self.w(prefix);
                self.w("|");
                self.scopes.push();
                for (i, (pat, ty)) in params.iter().enumerate() {
                    if i > 0 {
                        self.w(", ");
                    }
                    self.pat(pat);
                    if let Some(t) = ty {
                        self.w(": ");
                        self.ty(t);
                    }
                    self.scopes.declare_pattern(pat);
                }
                self.w("| ");
                // With a return type Rust requires the body to be a block.
                let needs_block = ret.is_some() && !matches!(body.kind, ExprKind::Block { prefix: "", .. });
                if let Some(t) = ret {
                    self.w("-> ");
                    self.ty(t);
                    self.w(" ");
                }
                if needs_block {
                    self.w("{ ");
                }
                // A closure is a function of its own.
                let lazy = std::mem::take(&mut self.in_lazy);
                let hidden = std::mem::take(&mut self.in_hidden_loop);
                let main = std::mem::take(&mut self.script_main);
                // A body that is no block is part of a condition the closure
                // stands in: `if || (Point { x: 1 }) == p`.
                if needs_block {
                    self.at_block_start(body);
                    self.no_cond(|s| s.expr(body, Ctx::Value));
                } else {
                    self.expr(body, Ctx::Value);
                }
                self.in_lazy = lazy;
                self.in_hidden_loop = hidden;
                self.script_main = main;
                if needs_block {
                    self.w(" }");
                }
                self.scopes.pop();
            }
            ExprKind::Return(value) => {
                self.check_lazy("`return`", e.span);
                let wrap = self.jump_opens(true);
                self.w(if self.script_main && value.is_none() { "return Ok(())" } else { "return" });
                if let Some(v) = value {
                    self.w(" ");
                    self.no_cond(|s| s.expr(v, Ctx::Value));
                }
                if wrap {
                    self.w(")");
                }
            }
            ExprKind::Break { label, value } => {
                self.breaks += 1;
                self.check_hidden_loop("break", label, e.span);
                let wrap = self.jump_opens(value.is_some());
                self.w("break");
                if let Some(l) = label {
                    self.w(" '");
                    self.w(l);
                }
                if let Some(v) = value {
                    self.w(" ");
                    self.no_cond(|s| s.expr(v, Ctx::Value));
                }
                if wrap {
                    self.w(")");
                }
            }
            ExprKind::Continue { label } => {
                self.check_hidden_loop("continue", label, e.span);
                self.w("continue");
                if let Some(l) = label {
                    self.w(" '");
                    self.w(l);
                }
            }
        }
    }

    // ---- builtin macros and format strings -----------------------------

    fn builtin(&mut self, name: &str, args: &[Expr], semi: bool) {
        if name == "vec"
            && let [Expr { kind: ExprKind::Comprehension { element, clauses, bare: true, .. }, .. }] = args
        {
            self.eager_comprehension(element, clauses);
            return;
        }
        self.w(name);
        self.w("!");
        if name == "vec" {
            self.w("[");
            for (i, a) in args.iter().enumerate() {
                if i > 0 {
                    self.w(if semi { "; " } else { ", " });
                }
                self.expr(a, Ctx::Value);
            }
            self.w("]");
            return;
        }
        self.w("(");
        match format_arg_index(name) {
            Some(i) if i < args.len() && matches!(&args[i].kind, ExprKind::Str { kind: StrKind::Plain, .. }) => {
                for a in &args[..i] {
                    self.expr(a, Ctx::Value);
                    self.w(", ");
                }
                let ExprKind::Str { raw, .. } = &args[i].kind else { unreachable!() };
                self.format_args(raw, Some(&args[i + 1..]), args[i].span);
            }
            // A raw string is a format string too, as in Rust.
            Some(i) if i < args.len() && !matches!(&args[i].kind, ExprKind::Str { kind: StrKind::Other, raw } if raw.starts_with('r')) => {
                self.not_a_format_string(name, &args[i]);
                self.list(args);
            }
            _ => self.list(args),
        }
        self.w(")");
    }

    /// A formatting builtin takes a string literal for its format string,
    /// as in Rust (spec 9). An `f"..."` string there would fill its braces
    /// a second time, and Rust takes no other value in its place.
    fn not_a_format_string(&mut self, name: &str, arg: &Expr) {
        let (what, help) = match &arg.kind {
            ExprKind::Str { kind: StrKind::Format, .. } => {
                (", not an `f\"...\"` string", "a format string fills its braces already: drop the `f`")
            }
            _ => ("", "put the value after a string that says where it goes: `\"{}\", value`"),
        };
        let msg = format!("`{name}` takes a string literal for its format string{what}");
        self.errors.push(Diag::new(msg, arg.span).with_help(help));
    }

    /// Emit a format string and its arguments. Any `{expr}` that is more than a
    /// plain name is lifted out into an argument, because Rust's own format
    /// strings only capture identifiers.
    ///
    /// A lifted argument takes the place of its `{}` among the explicit ones,
    /// which reads best. Where the string names explicit arguments by their
    /// place (`{0}`, `{:.*}`, `{:1$}`), that would move them, so the lifted
    /// ones then go after the explicit positional arguments, each named by
    /// its index.
    ///
    /// `rest` is `None` for an `f"..."` string, which takes no explicit
    /// arguments: a number in its braces is code, not an argument's place.
    fn format_args(&mut self, raw: &str, rest: Option<&[Expr]>, span: Span) {
        let places = rest.is_some();
        let rest = rest.unwrap_or_default();
        enum Piece {
            Text(String),
            /// `{}` or `{:spec}`: the next explicit argument. Holds what
            /// goes between the braces.
            Next(String),
            /// A name or an index, kept: `{name:?}`, `{0}`.
            Kept(String),
            /// Code, lifted out: the code and the spec.
            Lifted(String, Option<String>),
        }
        let inner = &raw[1..raw.len() - 1];
        let b = inner.as_bytes();
        let mut pieces: Vec<Piece> = Vec::new();
        let mut text = String::new();
        let mut by_place = false;
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                // An escape, whole: the braces of `\u{1F600}` are no placeholder.
                b'\\' => {
                    let n = crate::lexer::unicode_escape_len(b, i)
                        .unwrap_or_else(|| 1 + inner[i + 1..].chars().next().map_or(0, char::len_utf8));
                    text.push_str(&inner[i..i + n]);
                    i += n;
                }
                b'{' if b.get(i + 1) == Some(&b'{') => {
                    text.push_str("{{");
                    i += 2;
                }
                b'}' if b.get(i + 1) == Some(&b'}') => {
                    text.push_str("}}");
                    i += 2;
                }
                b'{' => {
                    // The code, whose literals are read as the lexer read them.
                    let Some(end) = crate::lexer::code_end(inner, i + 1) else {
                        text.push_str(&inner[i..]);
                        break;
                    };
                    let close = end - 1;
                    pieces.push(Piece::Text(std::mem::take(&mut text)));
                    let content = &inner[i + 1..close];
                    let (expr_part, spec) = split_spec(content);
                    let trimmed = expr_part.trim();
                    let spec_text = spec.map(|s| format!(":{s}")).unwrap_or_default();
                    by_place |= spec.is_some_and(takes_argument_by_place);
                    if trimmed.is_empty() {
                        pieces.push(Piece::Next(spec_text));
                    } else if is_plain_capture(trimmed) && (places || !trimmed.starts_with(|c: char| c.is_ascii_digit())) {
                        by_place |= trimmed.chars().all(|c| c.is_ascii_digit());
                        pieces.push(Piece::Kept(format!("{trimmed}{spec_text}")));
                    } else if let Some(name) = raw_capture(trimmed) {
                        // `{r#not}` is a plain name too, which Rust writes
                        // without the `r#`, as it reserves no `not`.
                        pieces.push(Piece::Kept(format!("{name}{spec_text}")));
                    } else {
                        pieces.push(Piece::Lifted(trimmed.to_string(), spec.map(str::to_string)));
                    }
                    i = end;
                }
                _ => {
                    let c = inner[i..].chars().next().unwrap_or_default();
                    text.push(c);
                    i += c.len_utf8();
                }
            }
        }
        pieces.push(Piece::Text(text));
        let lifted = pieces.iter().filter(|p| matches!(p, Piece::Lifted(..))).count();
        if lifted > 0 && by_place {
            // Positional arguments come before named ones (`width = 8`).
            let named = |e: &Expr| matches!(&e.kind, ExprKind::Assign { op: "=", lhs, .. } if matches!(lhs.kind, ExprKind::Ident(_)));
            let positional = rest.iter().position(named).unwrap_or(rest.len());
            let mut lit = String::from("\"");
            let mut index = positional;
            for piece in &pieces {
                match piece {
                    Piece::Text(t) => lit.push_str(t),
                    Piece::Next(inside) | Piece::Kept(inside) => lit.push_str(&format!("{{{inside}}}")),
                    Piece::Lifted(_, spec) => {
                        lit.push_str(&format!("{{{index}{}}}", spec.as_ref().map(|s| format!(":{s}")).unwrap_or_default()));
                        index += 1;
                    }
                }
            }
            lit.push('"');
            self.w(&lit);
            for a in &rest[..positional] {
                self.w(", ");
                self.expr(a, Ctx::Value);
            }
            for piece in &pieces {
                if let Piece::Lifted(code, _) = piece {
                    self.w(", ");
                    self.lifted_argument(code, span);
                }
            }
            for a in &rest[positional..] {
                self.w(", ");
                self.expr(a, Ctx::Value);
            }
            return;
        }
        let mut lit = String::from("\"");
        for piece in &pieces {
            match piece {
                Piece::Text(t) => lit.push_str(t),
                Piece::Next(inside) | Piece::Kept(inside) => lit.push_str(&format!("{{{inside}}}")),
                Piece::Lifted(_, spec) => {
                    lit.push_str(&format!("{{{}}}", spec.as_ref().map(|s| format!(":{s}")).unwrap_or_default()))
                }
            }
        }
        lit.push('"');
        self.w(&lit);
        let mut next_explicit = 0;
        for piece in &pieces {
            match piece {
                Piece::Next(_) => {
                    if let Some(a) = rest.get(next_explicit) {
                        self.w(", ");
                        self.expr(a, Ctx::Value);
                    }
                    next_explicit += 1;
                }
                Piece::Lifted(code, _) => {
                    self.w(", ");
                    self.lifted_argument(code, span);
                }
                _ => {}
            }
        }
        for a in rest.iter().skip(next_explicit) {
            self.w(", ");
            self.expr(a, Ctx::Value);
        }
    }

    /// The code of a `{...}` of a format string, as an argument.
    fn lifted_argument(&mut self, code: &str, span: Span) {
        let src = unescape_fragment(code);
        let in_shorthand = !self.it_names.is_empty();
        match parse_expr_fragment_in(&src, &self.declared, &self.lifetimes, &self.labels, in_shorthand) {
            Ok(e) => {
                // Spans inside the fragment are relative to it; point
                // everything at the string literal instead.
                let first = self.segments.len();
                self.expr(&e, Ctx::Value);
                for s in &mut self.segments[first..] {
                    s.span = span;
                }
                // Its comments are carried over too, after it (spec 2). One
                // that runs to the end of the line ends a line here too.
                let comments = crate::lexer::lex_with_comments(&src).map(|(_, c)| c).unwrap_or_default();
                for c in comments {
                    self.w(" ");
                    self.w(&plain_comment(&c.text));
                    if c.text.starts_with("//") {
                        self.nl();
                    }
                }
            }
            Err(d) => self.errors.push(Diag::new(format!("in `{{{src}}}` of this format string: {}", d.message), span)),
        }
    }
}

/// A format spec that takes an argument by its place: `.*` takes the next
/// two, `1$` the second.
fn takes_argument_by_place(spec: &str) -> bool {
    let b = spec.as_bytes();
    spec.contains(".*") || (1..b.len()).any(|i| b[i] == b'$' && b[i - 1].is_ascii_digit())
}

/// How many `super`s an expression is, if it is nothing else: `super.super`
/// is 2.
fn only_supers(e: &Expr) -> Option<usize> {
    match &e.kind {
        ExprKind::Ident(name) if name == "super" => Some(1),
        ExprKind::Field { base, name } | ExprKind::PathSeg { base, name } if name == "super" => {
            only_supers(base).map(|n| n + 1)
        }
        _ => None,
    }
}

/// A `use` tree in Rust. In a test, `test_mods` deep in its body, the
/// `super` that goes past the test's module goes up once more.
fn use_text(tree: &UseTree, test_mods: Option<usize>) -> String {
    let joined = |segments: &[String]| {
        let leaves = test_mods.filter(|&n| segments.len() > n && segments[..=n].iter().all(|s| s == "super"));
        match leaves {
            Some(n) => {
                let (up, rest) = segments.split_at(n);
                up.iter().chain(["super".to_string()].iter()).chain(rest).cloned().collect::<Vec<_>>().join("::")
            }
            None => segments.join("::"),
        }
    };
    match tree {
        UseTree::Path { segments, alias } => {
            let mut s = joined(segments);
            if let Some(a) = alias {
                s.push_str(" as ");
                s.push_str(a);
            }
            s
        }
        UseTree::Glob { segments } => {
            if segments.is_empty() { "*".to_string() } else { format!("{}::*", joined(segments)) }
        }
        UseTree::Group { segments, children } => {
            // What is inside a group is a path from it, unless it is all there is.
            let inner = children
                .iter()
                .map(|c| use_text(c, test_mods.filter(|_| segments.is_empty())))
                .collect::<Vec<_>>()
                .join(", ");
            if segments.is_empty() { format!("{{{inner}}}") } else { format!("{}::{{{inner}}}", joined(segments)) }
        }
    }
}
