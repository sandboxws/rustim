//! `rim import`: Rust source to Rustim.
//!
//! Each item is written as Rustim, translated back, and compared with the
//! Rust it came from. An item that does not come back the same, or that has
//! no Rustim spelling, is kept as Rust in a `rust` block. So an imported
//! file is the same program as the original, whatever the importer does not
//! know about.

mod comments;
mod expr;
mod normalize;
mod print;

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use syn::spanned::Spanned;

use print::Printer;

pub struct Imported {
    pub rim: String,
    /// Number of pieces: items, at the top and in modules, and members of
    /// impls.
    pub items: usize,
    /// Items kept as Rust: the line in the source, and why.
    pub raw: Vec<(usize, String)>,
}

/// A piece that can be kept as Rust on its own: a top-level item, an item
/// of a module, a member of an impl. The key is the index of each item on
/// the way down from the top of the file.
type Key = Vec<usize>;

/// A file written as Rustim.
struct Rendered {
    text: String,
    /// The first and last line of each piece in `text`, innermost first.
    ranges: Vec<(Key, usize, usize)>,
    /// Pieces that turned out to have no Rustim spelling, and why.
    failed: Vec<(Key, String)>,
    /// Why an attribute at the top of the file has no Rustim spelling.
    attr_failed: Option<String>,
}

/// Write the file as Rustim, keeping what is in `raw` as Rust.
fn render(
    src: &str,
    comments: &[comments::Comment],
    file: &syn::File,
    raw: &BTreeMap<Key, String>,
    raw_macros: &HashSet<(usize, usize)>,
) -> Rendered {
    let mut p = Printer::new(src, comments, file);
    p.raw_macros = raw_macros.clone();
    p.raw = raw.keys().cloned().collect();
    let mut attr_failed = None;
    for attr in &file.attrs {
        p.lead(attr.span());
        if let Err(why) = p.attr(attr) {
            attr_failed = Some(why);
        }
        p.trail(attr.span());
    }
    p.at = Some(Vec::new());
    for (i, item) in file.items.iter().enumerate() {
        p.piece(i, item.span(), |p| p.item(item));
    }
    p.at = None;
    p.comments_before(usize::MAX);
    let failed = std::mem::take(&mut p.failed);
    let mut spans = std::mem::take(&mut p.spans);
    // A line inside a member belongs to it before its impl.
    spans.sort_by_key(|(key, ..)| std::cmp::Reverse(key.len()));
    let mut text = p.out;
    text.push('\n');
    // The line of an offset, by looking it up: there are many pieces.
    let breaks: Vec<usize> = text.match_indices('\n').map(|(i, _)| i).collect();
    let line_of = |offset: usize| breaks.partition_point(|&b| b < offset.min(text.len())) + 1;
    let ranges = spans.into_iter().map(|(k, s, e)| (k, if s == 0 { 1 } else { line_of(s) + 1 }, line_of(e))).collect();
    Rendered { text, ranges, failed, attr_failed }
}

/// The pieces inside an item, when it is one whose pieces are kept apart.
enum Pieces<'a> {
    Items(&'a [syn::Item]),
    Members(&'a [syn::ImplItem]),
    None,
}

fn pieces(item: &syn::Item) -> Pieces<'_> {
    match item {
        syn::Item::Mod(m) => match &m.content {
            Some((_, items)) => Pieces::Items(items),
            None => Pieces::None,
        },
        syn::Item::Impl(i) => Pieces::Members(&i.items),
        _ => Pieces::None,
    }
}

/// How many pieces there are in these items, themselves included.
fn count(items: &[syn::Item]) -> usize {
    items
        .iter()
        .map(|item| {
            1 + match pieces(item) {
                Pieces::Items(items) => count(items),
                Pieces::Members(members) => members.len(),
                Pieces::None => 0,
            }
        })
        .sum()
}

/// The smallest pieces of an item that do not come back the same.
fn changed(original: &syn::Item, back: Option<&syn::Item>, key: &mut Key, out: &mut Vec<Key>) {
    let Some(back) = back else { return out.push(key.clone()) };
    if normalize::item(original) == normalize::item(back) {
        return;
    }
    let before = out.len();
    match (pieces(original), pieces(back)) {
        (Pieces::Items(a), Pieces::Items(b)) if a.len() == b.len() => {
            for (j, (a, b)) in a.iter().zip(b).enumerate() {
                key.push(j);
                changed(a, Some(b), key, out);
                key.pop();
            }
        }
        (Pieces::Members(a), Pieces::Members(b)) if a.len() == b.len() => {
            for (j, (a, b)) in a.iter().zip(b).enumerate() {
                if normalize::impl_member(a) != normalize::impl_member(b) {
                    key.push(j);
                    out.push(key.clone());
                    key.pop();
                }
            }
        }
        _ => {}
    }
    // The difference is in the item's own header.
    if out.len() == before {
        out.push(key.clone());
    }
}

/// Mark a piece to be kept as Rust. If it already was, what holds it is
/// kept instead: a `rust` block could not fix the difference where it was.
fn keep(raw: &mut BTreeMap<Key, String>, mut key: Key, why: String) -> Result<(), String> {
    while raw.contains_key(&key) {
        if key.len() <= 1 {
            return Err(format!("an item kept as Rust did not come back the same ({why})"));
        }
        key.pop();
    }
    raw.insert(key, why);
    Ok(())
}

/// The line in the source where a piece starts.
fn line_of_piece(file: &syn::File, key: &Key) -> usize {
    let mut item = &file.items[key[0]];
    for (depth, &j) in key.iter().enumerate().skip(1) {
        match pieces(item) {
            Pieces::Items(items) => item = &items[j],
            Pieces::Members(members) if depth + 1 == key.len() => return members[j].span().start().line,
            _ => break,
        }
    }
    item.span().start().line
}

/// The form in which a piece is compared.
fn form_of(file: &syn::File, key: &Key) -> Option<String> {
    let mut item = file.items.get(key[0])?;
    for (depth, &j) in key.iter().enumerate().skip(1) {
        match pieces(item) {
            Pieces::Items(items) => item = items.get(j)?,
            Pieces::Members(members) if depth + 1 == key.len() => return members.get(j).map(normalize::impl_member),
            _ => return None,
        }
    }
    Some(normalize::item(item))
}

pub fn import_source(src: &str) -> Result<Imported, String> {
    // rustc reads `\r\n` as `\n`, also inside a string that runs over
    // lines, whose value has no `\r`: the Rustim is written as rustc reads.
    let lf;
    let src = if src.contains("\r\n") {
        lf = src.replace("\r\n", "\n");
        lf.as_str()
    } else {
        src
    };
    let file = syn::parse_file(src).map_err(|e| {
        let at = e.span().start();
        format!("{}:{}: {e}", at.line, at.column + 1)
    })?;
    // `#!/usr/bin/env rust-script` has no Rustim spelling: `#!` is not a
    // comment in Rustim, and the line would be lost.
    if file.shebang.is_some() {
        return Err("a `#!` line at the top of the file has no Rustim spelling".to_string());
    }
    let comments = comments::scan(src);
    let original_attrs = normalize::attrs(&file.attrs);
    let mut raw: BTreeMap<Key, String> = BTreeMap::new();
    let mut raw_macros: HashSet<(usize, usize)> = HashSet::new();
    let total = count(&file.items);
    let debug = std::env::var("RIM_IMPORT_DEBUG").ok();

    // Each round keeps at least one more piece as Rust, so this ends.
    for _ in 0..2 * total + 4 {
        let Rendered { text: rim, ranges, failed, attr_failed } = render(src, &comments, &file, &raw, &raw_macros);
        if let Some(why) = attr_failed {
            return Err(format!("an attribute at the top of the file has no Rustim spelling: {why}"));
        }
        if !failed.is_empty() {
            raw.extend(failed);
            continue;
        }
        if debug.as_deref() == Some("2") {
            eprintln!("---- attempt\n{rim}----");
        }
        // The piece that a line of the Rustim belongs to.
        let piece_at = |line: usize| ranges.iter().find(|&&(_, first, last)| first <= line && line <= last).map(|r| r.0.clone());
        let (rust, map) = match rustim::compile(&rim) {
            Ok(out) => (out.rust, out.map),
            Err(diag) => {
                let line = rim[..diag.span.start.min(rim.len())].matches('\n').count() + 1;
                if debug.is_some() {
                    let text = rim.lines().nth(line - 1).unwrap_or("").trim();
                    eprintln!("syntax: {} | {}", diag.message, text.chars().take(160).collect::<String>());
                }
                let Some(key) = piece_at(line) else {
                    return Err(format!("the imported file does not parse: {}", diag.message));
                };
                keep(&mut raw, key, diag.message)?;
                continue;
            }
        };
        let back = match syn::parse_file(&rust) {
            Ok(back) => back,
            Err(e) => {
                // The translator wrote Rust that does not parse. Find the
                // piece it came from and keep that as Rust.
                let at = e.span().start();
                let offset = rust.split_inclusive('\n').take(at.line.saturating_sub(1)).map(str::len).sum::<usize>()
                    + rust
                        .lines()
                        .nth(at.line.saturating_sub(1))
                        .map_or(0, |l| l.char_indices().nth(at.column).map_or(l.len(), |(i, _)| i));
                if debug.is_some() {
                    let text = rust.lines().nth(at.line.saturating_sub(1)).unwrap_or("").trim();
                    eprintln!("invalid: {e} | {}", text.chars().take(200).collect::<String>());
                }
                let source = map
                    .to_source(&rim, &rust, offset)
                    .or_else(|| map.segments.iter().rev().find(|s| s.start <= offset).map(|s| s.span));
                let line = source.map(|span| rim[..span.start.min(rim.len())].matches('\n').count() + 1);
                let Some(key) = line.and_then(piece_at) else {
                    return Err(format!("the imported file translates to invalid Rust: {e}"));
                };
                keep(&mut raw, key, format!("it translates to invalid Rust ({e})"))?;
                continue;
            }
        };
        if normalize::attrs(&back.attrs) != original_attrs {
            return Err("the attributes at the top of the file do not come back the same".to_string());
        }
        let mut different = Vec::new();
        for (i, item) in file.items.iter().enumerate() {
            changed(item, back.items.get(i), &mut vec![i], &mut different);
        }
        if !different.is_empty() {
            // A macro sees tokens, and its arguments were written as
            // expressions. Pass them through as tokens and look again.
            let before = raw_macros.len();
            for key in &different {
                let mut calls = expr::MacroCalls(Vec::new());
                syn::visit::Visit::visit_item(&mut calls, &file.items[key[0]]);
                raw_macros.extend(calls.0);
            }
            let escalated = raw_macros.len() > before;
            if escalated && debug.as_deref() != Some("2") {
                continue;
            }
            if debug.is_some() {
                for key in &different {
                    let want = form_of(&file, key).unwrap_or_default();
                    let got = form_of(&back, key).unwrap_or_default();
                    let same = want.bytes().zip(got.bytes()).take_while(|(a, b)| a == b).count();
                    let from = want[..same].char_indices().rev().nth(60).map_or(0, |(i, _)| i);
                    let clip = |s: &str| s.get(from..).unwrap_or("").chars().take(200).collect::<String>();
                    eprintln!("item {key:?} differs:\n  rust:   {}\n  rustim: {}", clip(&want), clip(&got));
                }
            }
            if escalated {
                continue;
            }
            for key in different {
                keep(&mut raw, key, "it does not translate back to the same Rust".to_string())?;
            }
            continue;
        }
        if back.items.len() != file.items.len() {
            return Err("the imported file has a different number of items".to_string());
        }
        // What was checked is the text before formatting. The formatter
        // changes no token; make sure of it, and keep the plain text if not.
        let tokens = |rust: &str| syn::parse_file(rust).ok().map(|f| quote::ToTokens::to_token_stream(&f).to_string());
        let formatted = rustim::fmt::format(&rim).ok().filter(|text| {
            rustim::compile(text).ok().and_then(|out| tokens(&out.rust)).is_some_and(|t| Some(t) == tokens(&rust))
        });
        let rim = formatted.unwrap_or(rim);
        let mut raw: Vec<(usize, String)> = raw.iter().map(|(key, why)| (line_of_piece(&file, key), why.clone())).collect();
        raw.sort();
        return Ok(Imported { rim, items: total, raw });
    }
    Err("the import did not settle".to_string())
}

/// What happened to one file.
pub struct FileReport {
    pub path: PathBuf,
    pub outcome: Result<Imported, String>,
}

fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let (path, dest) = (entry.path(), to.join(entry.file_name()));
        let name = entry.file_name();
        if path.is_dir() {
            if name != "target" && name != ".git" {
                copy_tree(&path, &dest)?;
            }
        } else {
            fs::copy(&path, &dest)?;
        }
    }
    Ok(())
}

/// `path` made absolute, with its links resolved as far as it exists.
fn resolved(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    while !existing.exists() {
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) => {
                missing.push(name);
                existing = parent;
            }
            _ => break,
        }
    }
    let mut out = crate::project::canonical(existing).unwrap_or_else(|_| existing.to_path_buf());
    out.extend(missing.iter().rev());
    out
}

/// Import one file next to itself, or a whole package into `out`.
pub fn run(path: &Path, out: Option<&Path>) -> Result<Vec<FileReport>, String> {
    if path.is_file() {
        let src = fs::read_to_string(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let dest = out.map(Path::to_path_buf).unwrap_or_else(|| path.with_extension("rim"));
        // A `.rim` that is there may be hand-written: an import never
        // writes over something.
        if dest.exists() {
            return Err(format!("{} already exists; remove it first, or write elsewhere with `--out`", dest.display()));
        }
        let outcome = import_source(&src);
        if let Ok(imported) = &outcome {
            fs::write(&dest, &imported.rim).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
        }
        return Ok(vec![FileReport { path: dest, outcome }]);
    }
    if !path.join("Cargo.toml").is_file() {
        return Err(format!("{} is neither a Rust file nor a directory with a Cargo.toml", path.display()));
    }
    let Some(out) = out else {
        return Err("importing a package needs `--out <dir>` for the Rustim copy".to_string());
    };
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    // The package is copied into `out`, so `out` cannot be in it.
    if let Ok(package) = crate::project::canonical(path)
        && resolved(out).starts_with(&package)
    {
        return Err(format!(
            "{} is inside the package {}, which is copied into it; choose a directory outside it",
            out.display(),
            path.display()
        ));
    }
    copy_tree(path, out).map_err(|e| format!("cannot copy to {}: {e}", out.display()))?;
    let layout = crate::project::layout(out)?;
    let files = crate::project::rust_files(&layout);
    let mut reports = Vec::new();
    for file in files {
        let src = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let dest = file.with_extension("rim");
        let outcome = if dest.exists() {
            Err(format!("{} is already there", dest.file_name().unwrap_or_default().to_string_lossy()))
        } else {
            import_source(&src)
        };
        if let Ok(imported) = &outcome {
            fs::write(&dest, &imported.rim).map_err(|e| format!("cannot write {}: {e}", dest.display()))?;
            fs::remove_file(&file).map_err(|e| format!("cannot remove {}: {e}", file.display()))?;
        }
        reports.push(FileReport { path: if outcome.is_ok() { dest } else { file }, outcome });
    }
    for file in crate::project::rust_targets_elsewhere(&layout) {
        let why = "outside `src`, `tests`, `examples` and `benches`, the directories where `rim` reads `.rim` files";
        reports.push(FileReport { path: file, outcome: Err(why.to_string()) });
    }
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn import(rust: &str) -> Imported {
        import_source(rust).unwrap_or_else(|why| panic!("{why}\n{rust}"))
    }

    /// The Rustim for some Rust, with nothing kept as Rust.
    fn rim(rust: &str) -> String {
        let imported = import(rust);
        assert!(imported.raw.is_empty(), "kept as Rust: {:?}\n{}", imported.raw, imported.rim);
        imported.rim
    }

    /// A guard written with a block is put in parentheses, so that `->`
    /// can follow it. A pattern with generic arguments has no Rustim
    /// spelling, and says so.
    #[test]
    fn a_guard_with_a_block_and_a_pattern_with_generics() {
        let rim = rim("\
pub fn f(x: Option<u8>) -> bool {
    match x {
        Some(n)
            if {
                let m = n * 2;
                m > 4
            } =>
        {
            true
        }
        _ => false,
    }
}
");
        assert_eq!(rim, "pub fn f(x: u8?) -> bool\n  match x\n    Some(n) if (do\n      let m = n * 2\n      m > 4\n    ) -> true\n\n    _ -> false\n");
        let imported = import("pub fn g(x: Option<u8>) -> bool {\n    matches!(x, None::<u8>)\n}\n");
        assert_eq!(imported.raw, vec![(1, "a pattern with generic arguments".to_string())], "{}", imported.rim);
    }

    /// A body of one expression goes after `=` when the line fits in the
    /// formatter's width, and on a line of its own when it fits there
    /// instead. One too wide for either stays after `=`, where the
    /// formatter breaks it a line sooner.
    #[test]
    fn a_body_too_wide_for_one_line_is_indented() {
        let rim = rim("\
pub fn short(a: u32) -> u32 {
    a + 1
}

pub fn long(first_argument: &str, second_argument: &str) -> Result<f64, Error> {
    generic_function(first_argument.chars(), second_argument.chars())
}

pub fn longer(first_argument: &str) -> u32 {
    generic_function(first_argument.chars(), first_argument.chars(), first_argument.len(), first_argument.is_empty())
}
");
        assert_eq!(
            rim,
            "\
pub fn short(a: u32) -> u32 = a + 1

pub fn long(first_argument: &str, second_argument: &str) -> f64 ! Error
  generic_function(first_argument.chars(), second_argument.chars())

pub fn longer(first_argument: &str) -> u32 = generic_function(
  first_argument.chars(),
  first_argument.chars(),
  first_argument.len(),
  first_argument.is_empty()
)
"
        );
    }

    /// A file with CRLF line ends is read as rustc reads it: a string over
    /// two lines has no `\r` in it.
    #[test]
    fn crlf_line_ends_are_read_as_rustc_reads_them() {
        let rim = rim("pub fn text() -> &'static str {\r\n    \"first\r\nsecond\"\r\n}\r\n\r\n/// Doc.\r\npub fn g() -> u8 {\r\n    1\r\n}\r\n");
        assert_eq!(rim, "pub fn text() -> &static str\n  \"first\nsecond\"\n\n/// Doc.\npub fn g() -> u8 = 1\n");
    }

    /// `&'_ T` is Rustim as it is, and an attribute macro would see the
    /// difference from `&T`.
    #[test]
    fn an_anonymous_lifetime_on_a_reference_is_kept() {
        let rim = rim("pub fn first(x: &'_ str) -> &'_ mut u8 {\n    let y: &'_ str = x;\n    todo!()\n}\n");
        assert_eq!(rim, "pub fn first(x: &'_ str) -> &'_ mut u8\n  let y: &'_ str = x\n  todo()\n");
    }

    /// A script's `#!` line has no Rustim spelling: the file stays Rust.
    #[test]
    fn a_file_with_a_shebang_line_stays_rust() {
        let why = import_source("#!/usr/bin/env rust-script\nfn main() {\n    println!(\"hi\");\n}\n").err();
        assert_eq!(why.as_deref(), Some("a `#!` line at the top of the file has no Rustim spelling"));
        // An inner attribute is no `#!` line.
        rim("#![allow(dead_code)]\nfn main() {}\n");
    }

    /// A doc comment keeps the spaces at the end of a line where they say
    /// something: in a macro call, which sees them, and two or more, which
    /// are a line break in Markdown.
    #[test]
    fn doc_comments_keep_the_spaces_that_count() {
        let rust = "\
macro_rules! opt {
    ($(#[$m:meta])* $name:ident) => { $(#[$m])* pub struct $name; };
}

opt! {
    /// Has a trailing space.\x20
    Thing
}

/// First line,\x20\x20
/// then the next.\x20
pub fn f() -> u8 {
    1
}
";
        let rim = rim(rust);
        assert!(rim.contains("\n  #[doc = \" Has a trailing space. \"]\n"), "{rim}");
        assert!(rim.contains("\n@doc = \" First line,  \"\n/// then the next.\npub fn f"), "{rim}");
    }

    #[test]
    fn a_doc_comment_in_a_rust_block_keeps_its_spaces() {
        assert_eq!(print::rust_line("  /// text "), "  #[doc = \" text \"]");
        assert_eq!(print::rust_line("//! inner\t"), "#![doc = \" inner\\t\"]");
        assert_eq!(print::rust_line("/// no spaces"), "/// no spaces");
        assert_eq!(print::rust_line("/// ends in a CR\r"), "/// ends in a CR");
        // Not doc comments.
        assert_eq!(print::rust_line("//// four slashes  "), "//// four slashes");
        assert_eq!(print::rust_line("let a = 1;  "), "let a = 1;");
    }

    #[test]
    fn items_are_written_in_rustim_spelling() {
        let rust = "\
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct Point<T> {
    pub x: T,
    y: Option<Vec<u8>>,
}

impl<T: Copy> Point<T> {
    pub fn x(&self) -> T {
        self.x
    }

    fn set(&mut self, x: T) {
        self.x = x;
    }

    fn into_x(self) -> T {
        self.x
    }
}

fn parse(text: &str) -> Result<i32, std::num::ParseIntError> {
    let n = text.trim().parse::<i32>()?;
    Ok(n * 2)
}
";
        let want = "\
use std.collections.HashMap

@derive(Debug, Clone)
pub struct Point[T]
  pub x: T
  y: Vec[u8]?

impl[T: Copy] Point[T]
  pub fn x(self) -> T = self.x

  fn set(mut self, x: T)
    self.x = x

  fn into_x(own self) -> T = self.x

fn parse(text: &str) -> i32 ! std.num.ParseIntError
  let n = text.trim().parse[i32]()?
  Ok(n * 2)
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn expressions_are_written_in_rustim_spelling() {
        let rust = "\
fn classify(n: i64, names: &[String]) -> String {
    let big = n > 100 && !names.is_empty() || n < 0;
    let lens: Vec<usize> = names.iter().map(|s| s.len()).collect();
    match n {
        0 => String::new(),
        1..=9 if big => format!(\"{n}\"),
        _ => {
            let total: usize = lens.iter().sum();
            if total > 3 { \"long\".to_string() } else { \"short\".to_string() }
        }
    }
}
";
        let want = "\
fn classify(n: i64, names: &[String]) -> String
  let big = n > 100 and not names.is_empty() or n < 0
  let lens: Vec[usize] = names.iter().map(s => s.len()).collect()
  match n
    0 -> String.new()
    1..=9 if big -> f\"{n}\"
    _ ->
      let total: usize = lens.iter().sum()
      if total > 3 then \"long\".to_string() else \"short\".to_string()
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn comments_keep_their_places() {
        let rust = "\
// About the file.

/// Adds one.
fn inc(n: u8) -> u8 {
    // Wraps at 255.
    n.wrapping_add(1) // not `n + 1`
}
";
        let want = "\
// About the file.

/// Adds one.
fn inc(n: u8) -> u8
  // Wraps at 255.
  n.wrapping_add(1)  // not `n + 1`
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn names_that_rustim_reserves_are_written_raw() {
        let got = rim("fn pick(then: u8, not: bool) -> u8 {\n    if not { 0 } else { then }\n}\n");
        assert_eq!(got, "fn pick(r#then: u8, r#not: bool) -> u8\n  if r#not then 0 else r#then\n");
    }

    /// In a format string too, where `{not}` would be the operator.
    #[test]
    fn a_name_that_rustim_reserves_is_written_raw_in_a_format_string() {
        let got = rim("fn h(not: &str, and: u8) -> String {\n    format!(\"{not} {and:>3} {{not}}\")\n}\n\nfn k(not: bool) {\n    println!(\"{not:?} {}\", not);\n}\n");
        assert!(got.contains(r#"f"{r#not} {r#and:>3} {{not}}""#), "{got}");
        assert!(got.contains(r#"println("{r#not:?} {}", r#not)"#), "{got}");
    }

    #[test]
    fn a_function_named_like_a_builtin_macro_does_not_hide_the_macro() {
        let got = rim("fn format(n: u8) -> String {\n    format!(\"<{}>\", n)\n}\n");
        assert!(got.contains("format!("), "{got}");
    }

    /// `use std::panic::{self}` brings in `panic`, the module: the macro
    /// then needs its `!`.
    #[test]
    fn a_module_named_like_a_builtin_macro_hides_the_macro() {
        let got = rim("use std::panic::{self, AssertUnwindSafe};\nfn f() {\n    panic!(\"no\");\n}\nfn g() {\n    panic::resume_unwind(Box::new(1));\n}\n");
        assert!(got.contains("  panic!(\"no\")\n"), "{got}");
        assert!(got.contains("  panic.resume_unwind(Box.new(1))\n"), "{got}");
        assert!(!got.contains("rust\n"), "{got}");
    }

    #[test]
    fn macros_with_their_own_grammar_keep_their_tokens() {
        let got = rim("fn empty() -> Value {\n    json!({})\n}\n\nfn list(v: Punctuated<Expr, Token![,]>) {}\n");
        assert!(got.contains("json! { {} }"), "{got}");
        assert!(got.contains("Punctuated[Expr, Token! { , }]"), "{got}");
    }

    #[test]
    fn paths_that_start_at_a_crate_keep_their_start() {
        let rust = "\
use ::std::fmt;

#[::core::prelude::v1::derive(Debug)]
struct S(::core::option::Option<u8>);

fn swap(a: &mut S, b: &mut S) -> ::core::primitive::usize {
    ::std::mem::swap(a, b);
    match a.0 {
        ::core::option::Option::Some(n) => n as ::core::primitive::usize,
        ::core::option::Option::None => ::core::panic!(\"empty\"),
    }
}
";
        let want = "\
use ::std.fmt

@::core.prelude.v1.derive(Debug)
struct S(::core.option.Option[u8])

fn swap(a: &mut S, b: &mut S) -> ::core.primitive.usize
  ::std.mem.swap(a, b)
  match a.0
    ::core.option.Option.Some(n) -> n as ::core.primitive.usize
    ::core.option.Option.None -> ::core.panic!(\"empty\")
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn rust_spellings_with_no_room_in_the_grammar_get_one() {
        let rust = "\
#[derive(
    Debug,
    Clone,
)]
pub struct Empty {}

pub enum Never {}

type Callback = for<'a> unsafe extern \"C\" fn(name: &'a str, len: usize, ...) -> &'a str;

fn f(x: Never, s: &[u8], t: libc::timeval) -> usize {
    let e = Empty {};
    let tv = libc::timeval { tv_sec: 0, #[cfg(unix)] tv_usec: 0 };
    let n = <[u8]>::len(s) + <Vec<u8> as Default>::default().len();
    let g: Guard<'_, u8> = lock(1.);
    match x {}
}
";
        let want = "\
@derive(Debug, Clone)
pub struct Empty {}

pub enum Never

type Callback = for[a] unsafe extern \"C\" fn(name: &a str, len: usize, ...) -> &a str

fn f(x: Never, s: &[u8], t: libc.timeval) -> usize
  let e = Empty {}
  let tv = libc.timeval { tv_sec: 0, @cfg(unix) tv_usec: 0 }
  let n = ([u8])::len(s) + (Vec[u8] as Default)::default().len()
  let g: Guard['_, u8] = lock(1.0)
  match x {}
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn modules_keep_their_good_items() {
        let rust = "\
#[cfg(test)]
mod tests {
    //! Tests.
    use super::*;

    #[test]
    fn fine() {
        assert_eq!(1, 1);
    }

    #[test]
    fn stays() {
        #![allow(unused)]
        assert_eq!(2, 2);
    }
}
";
        let imported = import(rust);
        assert_eq!(imported.raw, vec![(11, "an inner attribute inside an item".to_string())]);
        // The module, the `use` and the two functions.
        assert_eq!(imported.items, 4);
        let want = "\
@cfg(test)
mod tests
  //! Tests.
  use super.*

  @test
  fn fine()
    assert_eq(1, 1)

  rust
    #[test]
    fn stays() {
        #![allow(unused)]
        assert_eq!(2, 2);
    }
";
        assert_eq!(imported.rim, want);
    }

    #[test]
    fn a_block_keeps_its_value_or_its_lack_of_one() {
        let rust = "\
fn bits() -> u32 {
    #[cfg(target_pointer_width = \"64\")]
    {
        64
    }
    #[cfg(not(target_pointer_width = \"64\"))]
    {
        32
    }
}

fn fill(set: &mut Set, xs: &[u8]) -> Result<(), Error> {
    xs.iter().for_each(|x| {
        set.insert(*x);
    });
    let done = {
        custom!(set);
    };
    report!(done);
}
";
        let want = "\
fn bits() -> u32
  @cfg(target_pointer_width = \"64\")
  do
    64

  @cfg(not(target_pointer_width = \"64\"))
  do
    32

fn fill(set: &mut Set, xs: &[u8]) -> () ! Error
  xs.iter().for_each(x =>
    _ = set.insert(*x)
  )

  let done = do
    custom!(set)
    ()

  report!(done)
  ()
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn a_macro_keeps_every_token() {
        let rust = "\
static FLAGS: [bool; 3] = flags![0, 1, 0,];

fn check(out: &Output) {
    assert_in!(out.text(), format!(\"{} lines\", out.len(),));
}
";
        let want = "\
static FLAGS: [bool; 3] = flags![0, 1, 0,]

fn check(out: &Output)
  assert_in!(out.text(), format!(\"{} lines\", out.len(),))
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn a_string_over_several_lines_is_kept_to_the_letter() {
        // The second function stays as Rust, and its string must not move
        // with the block: the line of spaces and the line at the left edge
        // are part of the text.
        let rust = "\
fn written() -> &'static str {
    \"one
  two\"
}

fn kept() -> &'static str {
    #![allow(unused)]
    \"one
        \n\
two\"
}
"
        .replace("        \\n\\\n", "        \n");
        let imported = import(&rust);
        assert_eq!(imported.raw.len(), 1);
        let want = "\
fn written() -> &static str
  \"one
  two\"

rust
  fn kept() -> &'static str {
      #![allow(unused)]
      \"one
          
  two\"
  }
";
        assert_eq!(imported.rim, want);
        // And the Rust that comes out has the string as it was.
        let rust_again = rustim::compile(&imported.rim).unwrap().rust;
        assert!(rust_again.contains("\"one\n        \ntwo\""), "{rust_again}");
    }

    #[test]
    fn attributes_keep_their_places_and_their_comments() {
        let rust = "\
#![warn(
    missing_docs,
    // Too noisy for now.
    unreachable_pub,
)]

fn formats() -> Vec<Format> {
    vec![
        Format::Png,
        #[cfg(feature = \"jpeg\")]
        Format::Jpeg,
    ]
}

fn time() -> libc::timeval {
    libc::timeval {
        tv_sec: 0,
        #[cfg(unix)]
        tv_usec: 0,
    }
}
";
        let want = "\
@!warn(
    missing_docs,
    // Too noisy for now.
    unreachable_pub,
)

fn formats() -> Vec[Format] = vec(Format.Png, @cfg(feature = \"jpeg\") Format.Jpeg)

fn time() -> libc.timeval = libc.timeval { tv_sec: 0, @cfg(unix) tv_usec: 0 }
";
        assert_eq!(rim(rust), want);
    }

    /// A comment inside an attribute on one line goes with the attribute,
    /// which is written as it is, and is not written again after it.
    #[test]
    fn a_comment_inside_an_attribute_is_written_once() {
        let rust = "\
#![warn(missing_docs, /* later */)]

#[allow(dead_code /* why */)]
fn g() {}

struct S;

impl S {
    #[allow(clippy::needless_pass_by_ref_mut/* an accessor */)]
    fn h(&self) {}
}
";
        let want = "\
@!warn(missing_docs, /* later */)

@allow(dead_code /* why */)
fn g() = ()

struct S

impl S
  @allow(clippy::needless_pass_by_ref_mut/* an accessor */)
  fn h(self) = ()
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn comments_among_attributes_keep_their_places() {
        let rust = "\
/// Doc line.
// Between a doc comment and an attribute.
#[allow(unused_macros)]
macro_rules! m {
    () => {};
}

#[cfg(unix)] // At the end of an attribute's line.
macro_rules! n {
    () => {};
}

#[inline]
// Between an attribute and its item.
fn f() {}

struct S;
impl S {
    /// Doc.
    // Before an attribute over several lines.
    #[cfg_attr(
        unix, // inside it
        doc = \"x\"
    )]
    pub fn f(&self) {}
}

thread_local! {
    static N: u8 = 0;
} // After a body.
";
        let want = "\
/// Doc line.
// Between a doc comment and an attribute.
@allow(unused_macros)
macro_rules! m
  () => {};

@cfg(unix)  // At the end of an attribute's line.
macro_rules! n
  () => {};

@inline
// Between an attribute and its item.
fn f() = ()

struct S

impl S
  /// Doc.
  // Before an attribute over several lines.
  @cfg_attr(
      unix, // inside it
      doc = \"x\"
  )
  pub fn f(self) = ()

thread_local!
  static N: u8 = 0;
// After a body.
";
        assert_eq!(rim(rust), want);
    }

    #[test]
    fn what_has_no_rustim_spelling_stays_as_rust() {
        let rust = "\
fn first() -> u8 {
    1
}

fn zero() -> u8 {
    #![allow(unused)]
    0
}

fn last() -> u8 {
    3
}
";
        let imported = import(rust);
        assert_eq!(imported.raw, vec![(5, "an inner attribute inside an item".to_string())]);
        let want = "\
fn first() -> u8 = 1

rust
  fn zero() -> u8 {
      #![allow(unused)]
      0
  }

fn last() -> u8 = 3
";
        assert_eq!(imported.rim, want);
    }

    #[test]
    fn one_method_can_stay_as_rust_inside_its_impl() {
        let rust = "\
impl Pair {
    fn a(&self) -> u8 {
        self.0
    }

    fn zero(&self) -> u8 {
        #![allow(unused)]
        0
    }

    fn b(&self) -> u8 {
        self.1
    }
}
";
        let imported = import(rust);
        assert_eq!(imported.raw.len(), 1);
        assert_eq!(imported.raw[0].0, 6);
        // The impl and its three methods.
        assert_eq!(imported.items, 4);
        let want = "\
impl Pair
  fn a(self) -> u8 = self.0

  rust
    fn zero(&self) -> u8 {
        #![allow(unused)]
        0
    }

  fn b(self) -> u8 = self.1
";
        assert_eq!(imported.rim, want);
    }

    #[test]
    fn the_result_is_the_same_program() {
        // Whatever the importer writes, it translates back to the Rust it
        // read: this is checked for every item before anything is written.
        let rust = "\
struct S;

impl S {
    fn get<'a>(&'a self, v: &'a [u8]) -> &'a u8 {
        let i = if v.len() > 2 { 2 } else { 0 };
        &v[i]
    }
}
";
        let got = rim(rust);
        let back = rustim::compile(&got).unwrap().rust;
        let (a, b) = (syn::parse_file(rust).unwrap(), syn::parse_file(&back).unwrap());
        assert_eq!(a.items.len(), b.items.len());
        for (a, b) in a.items.iter().zip(&b.items) {
            assert_eq!(normalize::item(a), normalize::item(b));
        }
        assert!(got.contains("fn get[a](&a self, v: &a [u8]) -> &a u8"), "{got}");
    }

    /// The compiler is its own first corpus: every item of its source has a
    /// Rustim spelling. (`e2e.rs` builds an imported package and runs it.)
    #[test]
    fn this_workspace_imports_without_a_line_left_as_rust() {
        fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    rust_files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let mut files = Vec::new();
        rust_files(&crates, &mut files);
        assert!(files.len() > 20, "{} files", files.len());
        let mut items = 0;
        for file in files {
            let imported = import_source(&fs::read_to_string(&file).unwrap())
                .unwrap_or_else(|why| panic!("{}: {why}", file.display()));
            assert!(imported.raw.is_empty(), "{}: kept as Rust: {:?}", file.display(), imported.raw);
            items += imported.items;
        }
        assert!(items > 800, "{items} items");
    }

    #[test]
    fn rust_that_does_not_parse_is_an_error() {
        let why = import_source("fn broken( {").err().unwrap();
        assert!(why.starts_with("1:"), "{why}");
    }
}
