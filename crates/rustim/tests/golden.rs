//! Golden tests: each `tests/golden/*.rim` file must compile to exactly the
//! Rust in the `.rs` file next to it. Run with `RIM_BLESS=1` to rewrite the
//! expected files after an intended change, then review the diff.

use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Compile a file and format the result. Panics if the output is not valid Rust.
fn compile(path: &Path) -> String {
    prettyplease::unparse(&compile_to_syntax(path))
}

/// Compile a file and parse the result. Panics if the output is not valid Rust.
fn compile_to_syntax(path: &Path) -> syn::File {
    let src = fs::read_to_string(path).unwrap();
    let out = rustim::compile(&src).unwrap_or_else(|d| {
        let (line, col) = rustim::line_col(&src, d.span.start);
        panic!("{}:{line}:{col}: {}", path.display(), d.message)
    });
    syn::parse_file(&out.rust)
        .unwrap_or_else(|e| panic!("{}: generated Rust does not parse: {e}\n{}", path.display(), out.rust))
}

fn rim_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().and_then(|n| n.to_str()) != Some("target") {
                rim_files(&path, out);
            }
        } else if path.extension().and_then(|e| e.to_str()) == Some("rim") {
            out.push(path);
        }
    }
}

#[test]
fn golden_files_match() {
    let bless = std::env::var_os("RIM_BLESS").is_some();
    let mut files = Vec::new();
    rim_files(&root().join("tests/golden"), &mut files);
    assert!(!files.is_empty(), "no golden files found");
    let mut mismatched = Vec::new();
    for path in files {
        let got = compile(&path);
        let expected_path = path.with_extension("rs");
        if bless {
            fs::write(&expected_path, &got).unwrap();
        } else if fs::read_to_string(&expected_path).unwrap_or_default() != got {
            mismatched.push(path.display().to_string());
        }
    }
    assert!(mismatched.is_empty(), "output changed for {mismatched:?}; rerun with RIM_BLESS=1 and review");
}

#[test]
fn examples_emit_valid_rust() {
    let mut files = Vec::new();
    rim_files(&root().join("examples"), &mut files);
    assert!(files.len() >= 7, "expected the example programs, found {}", files.len());
    // Parsing is the check here. The pretty-printer used for the golden
    // files does not know every construct (`safe fn` in an extern block).
    for path in files {
        compile_to_syntax(&path);
    }
}

#[test]
fn source_map_points_back_to_the_source() {
    let src = "fn main()\n  let total = price * quantity\n  println(\"{total}\")\n";
    let out = rustim::compile(src).unwrap();
    let lookup = |needle: &str| {
        let start = out.rust.find(needle).unwrap();
        let span = out.map.lookup(start, start + needle.len()).unwrap();
        &src[span.start..span.end]
    };
    assert_eq!(lookup("price * quantity"), "price * quantity");
    assert_eq!(lookup("quantity"), "quantity");
    assert_eq!(lookup("let total = price * quantity;"), "let total = price * quantity");
    assert_eq!(lookup("println!"), "println(\"{total}\")");
}

/// rustc points at the operator it cannot apply: the second `+` of
/// `a + 2 + "three"`, and an `and` written for `&&`, also over lines.
#[test]
fn an_operator_maps_to_where_it_is_written() {
    let src = "fn main()\n  let b = a + 2 + \"three\"\n  let c = a +\n    2 +\n    \"four\"\n  if x and y\n    ()\n";
    let out = rustim::compile(src).unwrap();
    let at = |rust_needle: &str, nth: usize| {
        let start = out.rust.match_indices(rust_needle).nth(nth).unwrap().0;
        let span = out.map.lookup(start, start + rust_needle.len()).unwrap();
        (&src[span.start..span.end], span.start)
    };
    // A range wider than the operator is still the expression around it.
    assert_eq!(at(" + ", 1), ("a + 2 + \"three\"", src.find("a + 2").unwrap()));
    assert_eq!(at("+", 1), ("+", src.find("+ \"three").unwrap()));
    assert_eq!(at("+", 3), ("+", src.find("+\n    \"four").unwrap()));
    assert_eq!(at("&&", 0), ("and", src.find("and").unwrap()));
}

#[test]
fn comments_are_carried_into_the_generated_rust() {
    let src = "\
// Header.
use std.fmt  // why

struct Point
  // horizontal
  x: i32
  y: i32  // vertical

fn main()
  let a = 1  // one

  // about b
  let b = compute(a,  // inside a call
    2)
  if a > b
    println(\"bigger\")
    // end of if body
  match a
    // about one
    1 -> println(\"one\")  // arm
    _ -> println(\"other\")
  // end of main

// before test
test \"works\"
  assert(true)
  // end of test

// about helper
fn helper() -> i32 = 1
";
    let rust = rustim::compile(src).unwrap().rust;
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    let squeezed: String = rust.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    for expected in [
        "// Header.\nuse std::fmt; // why",
        "struct Point {\n// horizontal\nx: i32,\ny: i32, // vertical\n}",
        "let a = 1; // one\n\n// about b\nlet b = compute(a, 2);\n// inside a call",
        "println!(\"bigger\");\n// end of if body\n}",
        "match a {\n// about one\n1 => { println!(\"one\"); } // arm",
        "// end of main\n}\n\n// about helper\nfn helper() -> i32 {",
        "// before test\n#[test]\nfn works() {\nassert!(true);\n// end of test\n}",
    ] {
        assert!(squeezed.contains(expected), "missing {expected:?} in:\n{rust}");
    }
    // Every comment appears exactly once.
    assert_eq!(rust.matches("//").count(), src.matches("//").count(), "{rust}");
}

/// The tests are written after the other items, and the comment at the end
/// of a test's last line stays there.
#[test]
fn a_comment_at_the_end_of_a_tests_last_line_stays_in_the_test() {
    let src = "test \"works\"\n  assert(true)  // holds\n\nfn helper() -> i32 = 1\n";
    let rust = rustim::compile(src).unwrap().rust;
    let squeezed: String = rust.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    assert!(squeezed.contains("fn works() {\nassert!(true); // holds\n}"), "{rust}");
}

/// In a single-file program the items come first in the Rust, and the
/// statements go into `main` with their comments: those in them, among
/// them and above them, and those that close a block a statement ends
/// with. A comment above an item, after a statement, is the item's.
#[test]
fn the_comments_of_a_programs_statements_go_into_main() {
    let src = "\
fn first() = ()
// about a
let a = 1  // one
// about b
let b = max(a,
  // inside
  2)
if a > b
  println(\"bigger\")
  // end of if body
// about helper
fn helper() -> i32 = 1
let c = max(1, 2
/* closing */ )
fn last() = ()
";
    let rust = rustim::compile_script(src).unwrap().rust;
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    let squeezed: String = rust.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    for expected in [
        "// about helper\nfn helper() -> i32 {",
        "{\n// about a\nlet a = 1; // one\n// about b\nlet b = max(a, 2);\n// inside\n",
        "if a > b {\nprintln!(\"bigger\");\n// end of if body\n}",
        "let c = max(1, 2);\n/* closing */\nOk(())\n}",
    ] {
        assert!(squeezed.contains(expected), "missing {expected:?} in:\n{rust}");
    }
}

/// The braces of an escape in a format string hold the number of a
/// character, and are no placeholder.
#[test]
fn a_unicode_escape_in_a_format_string_is_one_character() {
    let src = "fn f(c: char) -> String = format(\"\\u{17D2}{c}\")\n\nfn g(c: char) = println(\"\\u{1f}{c} and \\u{a}\")\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains(r#"format!("\u{17D2}{c}")"#), "{rust}");
    assert!(rust.contains(r#"println!("\u{1f}{c} and \u{a}")"#), "{rust}");
}

/// A name that Rustim reserves and Rust does not is written raw in a
/// format string too, and stays inline as Rust spells it; a raw name that
/// Rust reserves is moved out, as Rust cannot take it inline.
#[test]
fn a_raw_name_in_a_format_string_stays_inline() {
    let src = "fn f(r#not: bool, r#type: u8) -> String = format(\"{r#not} {r#not:?} {r#type}\")\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains(r#"format!("{not} {not:?} {}", r#type)"#), "{rust}");
}

/// A comment that starts a line before a closing bracket is in the middle
/// of the expression, whatever its column: it goes after the statement,
/// and not into a block that ends before it.
#[test]
fn a_comment_before_a_closing_bracket_goes_after_its_statement() {
    let src = "fn f(c: bool, xs: Vec[i32]) -> usize\n  max(if c then 1 else xs.len()\n                       /* last */ )\n";
    let rust = rustim::compile(src).unwrap().rust;
    let squeezed: String = rust.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    assert!(squeezed.contains("xs.len()\n})\n/* last */\n}"), "{rust}");
}

/// The blank lines of the source come along, and no others: around
/// comments, among the comments, `//!` lines and attributes at the top of a
/// file, after a macro whose body is an indented block, and between the
/// members of an impl.
#[test]
fn blank_lines_are_carried_into_the_generated_rust() {
    let src = "\
// A header.

//! Inner doc.

@!forbid(unsafe_code)

macro_rules! sq
  ($x:expr) => { $x * $x };

fn after_macro() -> i32 = sq!(2)

fn commented() -> i32
  // A comment, then a blank line.

  let a = 1
  if a > 0
    let b = 2

    // A comment after a blank line, at the end of a block.
  a

struct S

impl Iterator for S
  type Item = char
  fn next(mut self) -> char? = None

impl S
  fn one(self) -> i32 = 1
  fn two(self) -> i32 = 2

  fn three(self) -> i32 = 3
";
    let rust = rustim::compile(src).unwrap().rust;
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    let squeezed: String = rust.lines().map(str::trim).collect::<Vec<_>>().join("\n");
    for expected in [
        "// A header.\n\n//! Inner doc.\n\n#![forbid(unsafe_code)]\n\nmacro_rules! sq {",
        "}\n\nfn after_macro() -> i32 {",
        "// A comment, then a blank line.\n\nlet a = 1;",
        "let b = 2;\n\n// A comment after a blank line, at the end of a block.\n}\na\n}",
        "type Item = char;\nfn next(&mut self)",
        "fn one(&self) -> i32 {\n1\n}\nfn two(&self) -> i32 {\n2\n}\n\nfn three(&self) -> i32 {",
    ] {
        assert!(squeezed.contains(expected), "missing {expected:?} in:\n{rust}");
    }
}

/// Rustim's doc comments are `///` and `//!` at the start of a line. A
/// comment that reads like one elsewhere is an ordinary comment, and stays
/// one in Rust, where it would be documentation or an error.
#[test]
fn a_comment_that_reads_like_a_doc_comment_stays_a_comment() {
    let src = "\
/** A block comment. */
struct S
  a: u8 /// the a field
  b: u8 //! odd
  //// a banner
  c: u8

fn f() -> u8
  /*! not inner docs */
  let x = 1 /**/
  /*** stars */
  x
";
    let rust = rustim::compile(src).unwrap().rust;
    let file = syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    let docs = |attrs: &[syn::Attribute]| attrs.iter().filter(|a| a.path().is_ident("doc")).count();
    let syn::Item::Struct(s) = &file.items[0] else { panic!("{rust}") };
    assert_eq!(docs(&s.attrs) + s.fields.iter().map(|f| docs(&f.attrs)).sum::<usize>(), 0, "{rust}");
    for kept in ["/* A block comment. */", "a: u8, // the a field", "b: u8, // odd", "//// a banner", "/* not inner docs */", "/**/", "/*** stars */"] {
        assert!(rust.contains(kept), "missing {kept:?} in:\n{rust}");
    }
}

/// `main` of a single-file program returns a result, so a bare `return`
/// among its statements returns `Ok(())`. In a closure, an async block or
/// an item it leaves that instead.
#[test]
fn a_bare_return_at_the_top_of_a_program_returns_ok() {
    let src = "\
let args: Vec[String] = std.env.args().collect()
let check = (n: usize) =>
  if n > 3
    return
  println(\"small\")
check(args.len())
let later = async
  return
fn helper()
  return
if args.len() < 5
  return
";
    let rust = rustim::compile_script(src).unwrap().rust;
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    assert_eq!(rust.matches("return").count(), 4, "{rust}");
    assert_eq!(rust.matches("return Ok(())").count(), 1, "{rust}");
    assert!(rust.contains("if args.len() < 5 {\n        return Ok(());"), "{rust}");
}

/// Things that are not Rustim are errors in Rustim, and not Rust that
/// rustc rejects in its own words, at the generated line.
#[test]
fn what_is_not_rustim_is_reported_by_rim() {
    for (src, message, line) in [
        ("fn f() -> i32 = (let x = 1)\n", "`let` cannot be used as a value", 1),
        ("fn f()\n  foo(let z = 2)\n", "`let` cannot be used as a value", 2),
        ("fn f(o: Option[u8]) -> bool = o.is_some() and (let Some(_) = o)\n", "`let` cannot be used as a value", 1),
        ("fn f(x: u8) -> u8 = x.::name\n", "expected a name after `.`, found `::name`", 1),
        ("struct S(u8)\nfn f() -> S = S { 0 }\n", "the field `0` needs a value", 2),
        ("fn f() -> f64 = 0x1.5\n", "only a decimal number can have a fraction", 1),
        ("fn f(width: u8) -> u8 = 1ewidth\n", "`ewidth` is not a suffix of a number", 1),
        ("@a:b\nfn f() = ()\n", "the names of an attribute's path are joined with `.`", 1),
        ("@must_use =\nfn f() -> u8 = 1\n", "the value of an attribute is missing after `=`", 1),
        ("fn f()\n  @allow==(unused_mut) let mut w = 1\n", "the value of an attribute is missing after `=`", 2),
        ("@doc = \"a\" +\nfn f() = ()\n", "the value of an attribute is missing after this operator", 1),
        ("union Bits\n", "a union needs named fields", 1),
        ("fn f(g: unsafe unsafe fn())\n  ()\n", "takes `unsafe` and then `extern`, once each", 1),
        ("fn f(g: extern \"C\" unsafe fn())\n  ()\n", "takes `unsafe` and then `extern`, once each", 1),
        ("fn f()\n  mod m\n    test \"inner\"\n      assert(true)\n", "a test cannot be inside a function", 3),
        ("fn f()\n  test \"inner\"\n    assert(true)\n", "a test cannot be inside a function", 2),
        ("test b\"bytes\"\n  assert(true)\n", "a test is named by a plain string", 1),
        ("\n@ignore\ntest f\"{1 + 1} is 2\"\n  assert(true)\n", "a test is named by a plain string", 3),
        ("test cr#\"c\"#\n  assert(true)\n", "a test is named by a plain string", 1),
        (
            "struct S\n  a: i32\n\nfn f(s: S)\n  let S { a, @cfg(unix) .. } = s\n",
            "an attribute cannot go before the `..` of a pattern",
            5,
        ),
        ("struct P(i32, i32)\n\nfn f(p: P)\n  let P { 0, .. } = p\n", "a numbered field needs a pattern after it", 4),
        ("struct P(i32, i32)\n\nfn f(p: P)\n  let P { mut 1, .. } = p\n", "a numbered field needs a pattern after it", 4),
    ] {
        let (msg, at, _) = error(src);
        assert!(msg.contains(message), "{src}: {msg}");
        assert_eq!(at, line, "{src}");
    }
    // What is Rustim next to them.
    let ok = "\
fn f(o: Option[u8], t: ((u8, u8), u8)) -> u8
  if let Some(x) = o and x > 1 and let true = x > 2
    return x
  while let Some(_) = o
    break
  let n = 1e10_f64 + 2.5f32 as f64 + 0xff_u32 as f64
  t.0.1 + n as u8
";
    rustim::compile(ok).unwrap_or_else(|d| panic!("{}", d.message));
}

/// The statics of an `unsafe extern` block may say `safe` or `unsafe`.
/// (prettyplease does not print them, so this is not a golden file.)
#[test]
fn statics_in_an_extern_block_keep_their_safety() {
    let src = "\
unsafe extern \"C\"
  safe static errno_like: i32
  unsafe static environ: *const *const u8
  safe fn abs(x: i32) -> i32
";
    let rust = rustim::compile(src).unwrap().rust;
    for line in ["safe static errno_like: i32;", "unsafe static environ: *const *const u8;", "safe fn abs(x: i32) -> i32;"] {
        assert!(rust.contains(line), "missing {line:?} in:\n{rust}");
    }
}

/// Right after a name, `@` binds it to a pattern, and starts no attribute.
#[test]
fn an_at_sign_after_a_name_is_a_binding() {
    let src = "pub fn f(r: Result[u8, u8]) -> u8\n  match r\n    e@Err(_) -> e.unwrap_or(1)\n    n @ Ok(_) -> n.unwrap()\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains("e @ Err(_) =>"), "{rust}");
    assert_eq!(rustim::fmt::format(src).unwrap(), src.replace("e@Err", "e @ Err"));
}

/// A line of a `rust` block that starts inside a block comment is part of
/// the block wherever it starts, as a line inside a string is.
#[test]
fn a_comment_in_a_rust_block_does_not_end_it() {
    let src = "rust\n  /* A comment over several lines,\nwhose lines start anywhere. */\n  pub fn kept() -> u8 {\n      1\n  }\n\npub fn after() -> u8 = kept()\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains("/* A comment over several lines,\nwhose lines start anywhere. */\npub fn kept() -> u8 {"), "{rust}");
    let formatted = rustim::fmt::format(src).unwrap();
    assert_eq!(rustim::compile(&formatted).unwrap().rust, rust, "{formatted}");
}

/// In a lazy comprehension, which is a closure, what belongs to an async
/// block, a loop or a labeled block written in it is theirs. The clauses
/// start on the line after the block, and a clause may sit deeper than
/// the `for`: it opens no block.
#[test]
fn a_lazy_comprehension_leaves_its_inner_blocks_their_own() {
    let src = "\
async fn fetch_one(u: u8) -> u8 = u

pub fn futures(urls: Vec[u8]) -> usize = (async move
  fetch_one(u).await
for u in urls).count()

pub fn looped(xs: Vec[u8]) -> Vec[u8] = (loop
  break x * 2
for x in xs).collect()

pub fn labelled(xs: Vec[u8]) -> Vec[u8] = (b: do
  if x > 1
    break b 1
  2
for x in xs).collect()

pub fn kept(xs: Vec[u8]) -> Vec[u8] = (match x
  0 -> 1
  _ -> 2
for x in xs
  if x > 0).collect()
";
    let rust = rustim::compile(src).unwrap_or_else(|d| panic!("{}", d.message)).rust;
    syn::parse_file(&rust).unwrap_or_else(|e| panic!("does not parse: {e}\n{rust}"));
    // A loop outside the comprehension is still out of reach.
    let (msg, _, _) = error("pub fn f(xs: Vec[u8])\n  outer: for _ in 0..1\n    let v: Vec[u8] = (if x > 1 then (break outer) else x for x in xs.clone()).collect()\n");
    assert!(msg.contains("`break` cannot be used in a comprehension"), "{msg}");
}

/// A comment after the value of `@name = value` is a comment, and not part
/// of the attribute (where it would hide the `]`).
#[test]
fn a_comment_after_an_attribute_value_is_a_comment() {
    let src = "@doc = \"one\"  // said twice\n@doc = \"two\" /* and here */\npub fn f() = ()\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains("#[doc = \"one\"]\n#[doc = \"two\"]"), "{rust}");
    assert!(rust.contains("// said twice"), "{rust}");
}

/// A single-file program's `main` ends in `Ok(())`, except after a last
/// statement that never ends, where rustc would call it unreachable.
#[test]
fn a_script_that_never_ends_has_no_ok_at_the_end() {
    for (src, ok) in [
        ("println(\"bye\")\nstd.process.exit(42)\n", false),
        ("use std.process\nprocess.abort()\n", false),
        ("panic(\"stop\")\n", false),
        ("fn fail() -> !\n  panic(\"x\")\n\nfail()\n", false),
        ("loop\n  std.process.exit(1)\n", false),
        ("loop\n  break\n", true),
        ("println(\"plain\")\n", true),
        // A function of the program's own called `panic` may return.
        ("fn panic(s: &str) = println(\"{s}\")\n\npanic(\"x\")\n", true),
        // The standard library's `process`, written in full or imported.
        ("println(\"a\")\n::std.process.abort()\n", false),
        ("use std.{io, process}\nprocess.exit(0)\n", false),
        ("use ::std.process\nprocess.abort()\n", false),
        ("use std.process.{self, exit}\nprocess.exit(0)\n", false),
        // Not a module of the program's own, nor a local, named `process`.
        ("mod process\n  pub fn exit(code: i32) = println(\"{code}\")\n\nprocess.exit(1)\n", true),
        ("use std.process\n\nlet process = 1\nprocess.exit(1)\n", true),
        // Parentheses and generic arguments change nothing.
        ("(panic(\"x\"))\n", false),
        ("fn stop[T](v: T) -> !\n  panic(\"stop\")\n\nstop[i32](1)\n", false),
        // A pipe is the call it stands for.
        ("println(\"a\")\n0 |> std.process.exit\n", false),
        ("fn stop[T](v: T) -> !\n  panic(\"stop\")\n\n1 |> stop::[i32]\n", false),
        ("struct P\n  fn exit(self, code: i32) = ()\n\nlet p = P\n1 |> p.exit\n", true),
    ] {
        let rust = rustim::compile_script(src).unwrap_or_else(|d| panic!("{src}: {}", d.message)).rust;
        assert_eq!(rust.contains("Ok(())"), ok, "{src}\n{rust}");
        syn::parse_file(&rust).unwrap_or_else(|e| panic!("{src}: {e}\n{rust}"));
    }
    // A `return` last ends `main` itself, with its value or with `Ok(())`.
    for (src, end) in [
        ("println(\"a\")\nreturn\n", "    return Ok(());\n}"),
        ("println(\"a\")\nreturn Err(\"no\".into())\n", "    return Err(\"no\".into());\n}"),
    ] {
        let rust = rustim::compile_script(src).unwrap_or_else(|d| panic!("{src}: {}", d.message)).rust;
        assert!(rust.trim_end().ends_with(end), "{src}\n{rust}");
    }
}

/// A test of a single-file program takes attributes and doc comments, as
/// one of a module does.
#[test]
fn a_test_of_a_script_takes_attributes() {
    let src = "println(\"hi\")\n\n/// Fails.\n@should_panic\ntest \"boom\"\n  panic(\"x\")\n";
    let rust = rustim::compile_script(src).unwrap_or_else(|d| panic!("{}", d.message)).rust;
    assert!(rust.contains("    /// Fails.\n    #[should_panic]\n    #[test]\n    fn boom() {"), "{rust}");
}

/// `@path` names the `.rim` file a module is in, and Rust reads the `.rs`
/// generated next to it.
#[test]
fn a_module_path_names_the_generated_file() {
    for (src, rust) in [
        ("@path = \"other/q.rim\"\nmod q\n", "#[path = \"other/q.rs\"]"),
        ("@cfg_attr(unix,path=\"other/q.rim\")\nmod q\n", "path=\"other/q.rs\""),
        ("@path = \"other/q.rs\"\nmod q\n", "#[path = \"other/q.rs\"]"),
        // Not a path: words in a string, another key.
        ("@doc = \"see path = \\\"x.rim\\\"\"\nfn f()\n  ()\n", "x.rim"),
        ("@cfg_attr(unix, mypath = \"x.rim\")\nfn f()\n  ()\n", "x.rim"),
        // Characters that are not ASCII, outside a string: before a path,
        // and in an attribute with none.
        ("@cfg_attr(unix, größe, path = \"q.rim\")\nmod q\n", "path = \"q.rs\""),
        ("@derive(Débug)\nstruct S\n  x: u8\n", "#[derive(Débug)]"),
    ] {
        let out = rustim::compile(src).unwrap_or_else(|d| panic!("{src}: {}", d.message)).rust;
        assert!(out.contains(rust), "{src}\n{out}");
    }
}

fn error(src: &str) -> (String, usize, usize) {
    match rustim::compile(src) {
        Ok(out) => panic!("expected an error, got:\n{}", out.rust),
        Err(d) => {
            let (line, col) = rustim::line_col(src, d.span.start);
            (d.message, line, col)
        }
    }
}

#[test]
fn syntax_errors_have_positions() {
    let (msg, line, col) = error("fn main()\n  let = 5\n");
    assert!(msg.contains("expected a pattern"), "{msg}");
    assert_eq!((line, col), (2, 7));

    let (msg, line, _) = error("fn main()\n  foo(1\n");
    assert!(msg.contains("unclosed"), "{msg}");
    assert_eq!(line, 3);

    let (msg, line, _) = error("fn main()\n\tfoo()\n");
    assert!(msg.contains("tabs"), "{msg}");
    assert_eq!(line, 2);

    let (msg, line, _) = error("let x = 5\n");
    assert!(msg.contains("expected an item"), "{msg}");
    assert_eq!(line, 1);

    let (msg, line, _) = error("fn f(x: u8) -> u8\n  x +\n");
    assert!(msg.contains("expected an expression"), "{msg}");
    assert_eq!(line, 3);

    let (msg, line, _) = error("fn f[str](x: &str str)\n");
    assert!(msg.contains("primitive"), "{msg}");
    assert_eq!(line, 1);

    let (msg, line, col) = error("struct Vec2 derive Debug\n  x: f32\n");
    assert!(msg.contains("derives are written as an attribute"), "{msg}");
    assert_eq!((line, col), (1, 13));

    let (msg, _, _) = error("fn f()\n  println(\"{1 +}\")\n");
    assert!(msg.contains("format string"), "{msg}");

    // A format string is a string literal, as in Rust (spec 9).
    let (msg, line, col) = error("fn f(x: u8)\n  println(f\"{x}\")\n");
    assert!(msg.contains("takes a string literal for its format string, not an `f"), "{msg}");
    assert_eq!((line, col), (2, 11));
    let (msg, line, col) = error("fn f(x: u8, s: String)\n  assert(x > 0, s)\n");
    assert!(msg.contains("`assert` takes a string literal for its format string"), "{msg}");
    assert_eq!((line, col), (2, 17));

    // A range with `..=` has its end, as in Rust.
    let (msg, line, _) = error("fn f(x: u8) -> u8\n  let r = 1..=\n  x\n");
    assert!(msg.contains("expected an expression"), "{msg}");
    assert_eq!(line, 3);
    let (msg, line, col) = error("fn f(x: u8) -> u8\n  match x\n    1..= -> 1\n    _ -> 0\n");
    assert!(msg.contains("expected the end of the range after `..=`"), "{msg}");
    assert_eq!((line, col), (3, 10));

    // A keyword of both languages is a name only as `r#name`, after `.`
    // and `::` too; Rustim's own words are plain there (spec 3).
    for (src, word, at) in [
        ("fn f(w: u8)\n  w.match\n", "match", (2, 5)),
        ("fn f(w: u8)\n  g(.do)\n", "do", (2, 6)),
        ("fn f()\n  Shape::loop\n", "loop", (2, 10)),
        ("use std.fn\n", "fn", (1, 9)),
        ("fn f(w: u8)\n  match w\n    Shape.match -> 1\n", "match", (3, 11)),
        ("fn f(w: u8)\n  w.ref + w.r#extern\n", "ref", (2, 5)),
        ("fn f(w: u8)\n  w.r#ref + Shape::extern\n", "extern", (2, 20)),
    ] {
        let (msg, line, col) = error(src);
        assert!(msg.contains(&format!("found the keyword `{word}`")), "{msg}");
        assert_eq!((line, col), at, "{src}");
    }
    assert!(rustim::compile("fn f(w: u8)\n  w.r#match + w.then(w.not()).or(w.and) + w.r#do\n").is_ok());

    // A nested `impl` has nowhere to carry an attribute.
    let (msg, line, _) = error("struct P\n  x: u8\n\n  @cfg(unix)\n  impl Display\n    fn fmt(self, f: &mut Formatter) -> fmt.Result = Ok(())\n");
    assert!(msg.contains("a nested `impl` cannot have attributes or `pub`"), "{msg}");
    assert_eq!(line, 4);
}

#[test]
fn trailing_closures_end_their_statement() {
    let wrap = |body: &str| format!("fn f(xs: Vec[u8], app: App)\n{body}\n");
    let rust = rustim::compile(&wrap("  app.get(\"/a\") req =>\n    let n = req.len()\n    n + 1\n  spawn move () => work()\n  let s = fold(1, 2) (a, b) => a + b\n  xs.iter().for_each x => use_it(x)")).unwrap().rust;
    assert!(rust.contains("app.get(\"/a\", |req| {"), "{rust}");
    assert!(rust.contains("spawn(move || work())"), "{rust}");
    assert!(rust.contains("fold(1, 2, |a, b| a + b)"), "{rust}");
    assert!(rust.contains("xs.iter().for_each(|x| use_it(x))"), "{rust}");

    for (body, want, line) in [
        ("  if xs.iter().any u =>\n    u > 1\n    g()", "cannot be used in the head", 2),
        ("  while poll() x => x\n    g()", "cannot be used in the head", 2),
        ("  let v = xs.iter().map x => x * 2\n    .collect[Vec[_]]()", "ends on that line", 3),
        ("  let v = xs.iter().map x =>\n    x * 2\n  .collect[Vec[_]]()", "continues the one above", 4),
        ("  users\n    |> filter u => u.active\n    |> map u => u.name", "ends on that line", 4),
        ("  let r = run () => 5", "expected the closure's parameters", 2),
        // A missing comma across lines is still a missing comma.
        ("  reg(\n    first\n    x => x + 1\n  )", "expected `,`", 4),
    ] {
        let (msg, line_no, _) = error(&wrap(body));
        assert!(msg.contains(want), "{body}: {msg}");
        assert_eq!(line_no, line, "{body}");
    }
    // Inside parentheses a head is an ordinary place.
    rustim::compile(&wrap("  if xs.iter().any(u => check(u) v => v)\n    g()")).unwrap();
}

#[test]
fn the_closure_shorthand_starts_an_argument() {
    let wrap = |line: &str| format!("fn f(xs: Vec[User], it: u8)\n  {line}\n");
    let rust = rustim::compile(&wrap("xs.iter().filter(.age >= it and .active).map(.tags.iter().any(.is_empty()))")).unwrap().rust;
    assert!(rust.contains("filter(|it2| it2.age >= it && it2.active)"), "{rust}");
    assert!(rust.contains("map(|it2| it2.tags.iter().any(|it2| it2.is_empty()))"), "{rust}");

    for (line, want) in [
        ("xs.iter().filter(not .done)", "expected an expression, found `.`"),
        ("let v = (.x)", "expected an expression, found `.`"),
        ("xs.iter().map(18 <= .age)", "expected an expression, found `.`"),
        ("g(.len() for w in xs)", "cannot be a `.name` shorthand"),
    ] {
        let (msg, line_no, _) = error(&wrap(line));
        assert!(msg.contains(want), "{line}: {msg}");
        assert_eq!(line_no, 2, "{line}");
    }
}

#[test]
fn comprehensions_say_what_is_not_allowed() {
    let wrap = |line: &str| format!("fn f(xs: Vec[u8], ys: Vec[u8])\n  {line}\n");
    for (line, want) in [
        ("let v = (x? for x in xs)", "`?` cannot be used in a lazy comprehension"),
        ("let v = (x.await for x in xs)", "`.await` cannot be used in a lazy comprehension"),
        ("let v = (if x > 1 then return else x for x in xs)", "`return` cannot be used in a lazy comprehension"),
        ("let v = (x for x in xs for y in ys)", "a lazy comprehension has one `for`"),
        // An eager form in a lazy one is part of its closure.
        ("let v = (vec(x.checked_add(y)? for x in xs) for y in ys)", "`?` cannot be used in a lazy comprehension"),
        ("let v = (vec(if x > y then return else x for x in xs) for y in ys)", "`return` cannot be used in a lazy comprehension"),
        ("let v = vec(if x > 2 then break else x for x in xs)", "`break` cannot be used in a comprehension"),
        ("let v = vec(if x > 2 then continue else x for x in xs)", "`continue` cannot be used in a comprehension"),
        ("let v = g(x for x in xs, 2)", "the only argument of its call"),
        ("let v = (move x)", "expected `for` after the element"),
    ] {
        let (msg, line_no, _) = error(&wrap(line));
        assert!(msg.contains(want), "{line}: {msg}");
        assert_eq!(line_no, 2, "{line}");
    }
    // In a loop of the author's too: the loop a `break` would leave is the
    // comprehension's. The first iterable runs before it, where the loop
    // is theirs.
    let in_loop = |line: &str| format!("fn f(rows: Vec[Vec[u8]], ok: bool)\n  for xs in rows\n    {line}\n");
    for (line, want) in [
        ("let v = vec(if x > 2 then break else x for x in xs)", "`break` cannot be used in a comprehension"),
        ("let v = vec(x for x in xs if x > 2 or continue)", "`continue` cannot be used in a comprehension"),
        ("let v = vec(x for x in xs for y in if ok then xs.clone() else break)", "`break` cannot be used in a comprehension"),
    ] {
        let (msg, line_no, _) = error(&in_loop(line));
        assert!(msg.contains(want), "{line}: {msg}");
        assert_eq!(line_no, 3, "{line}");
    }
    for line in [
        "let v = vec(x for x in if ok then xs else break)",
        "let v = vec(x for x in if ok then xs else continue if x > 2)",
        "let v = vec(if x > 2 then break outer else x for x in xs)",
    ] {
        let program = in_loop(line).replace("  for xs in rows", "  outer: for xs in rows");
        rustim::compile(&program).unwrap_or_else(|d| panic!("{line}: {}", d.message));
    }
    // What a loop allows, the eager form allows.
    for line in [
        "let v = vec(x.checked_add(1)? for x in xs)",
        "let v = vec(if x > 2 then return else x for x in xs)",
        "let v = vec(x for x in xs if ys.iter().any(y => y == x))",
        "let v = (xs.iter().map(y => y.checked_add(x)?) for x in ys)",
    ] {
        rustim::compile(&wrap(line)).unwrap_or_else(|d| panic!("{line}: {}", d.message));
    }
    // A name the translation needs is one the file does not use.
    let rust = rustim::compile(&wrap("let out = vec(x + iter for x in xs)")).unwrap().rust;
    assert!(rust.contains("let mut out2 = Vec::with_capacity(iter2.size_hint().0)"), "{rust}");
}

#[test]
fn pipes_take_a_function_or_a_call() {
    let rust = rustim::compile("fn f(raw: &str) -> u8 ! E\n  raw |> clean |> Config.load(3)?.await\n").unwrap().rust;
    assert!(rust.contains("Config::load(clean(raw), 3)?.await"), "{rust}");

    let (msg, line, col) = error("fn f(x: u8) -> usize\n  x |> g(2).len()\n");
    assert!(msg.contains("the right side of `|>`"), "{msg}");
    assert_eq!((line, col), (2, 8));

    let (msg, _, _) = error("fn f(x: u8)\n  x |> make().run(2)\n");
    assert!(msg.contains("the right side of `|>`"), "{msg}");

    let (msg, _, _) = error("fn f(x: u8)\n  x |> println\n");
    assert!(msg.contains("`println` is a macro"), "{msg}");

    // `matches` is always the macro, whose arguments are its own, also
    // where a local takes its name; the local's methods are its own.
    let (msg, _, _) = error("fn f(x: Option[u8]) -> bool\n  x |> matches(Some(_))\n");
    assert!(msg.contains("`matches` is a macro"), "{msg}");
    let (msg, _, _) = error("fn f(x: u8) -> u8\n  let matches = y => y\n  x |> matches\n");
    assert!(msg.contains("`matches` is a macro"), "{msg}");
    let rust = rustim::compile("fn f(x: u8) -> u8\n  let matches = 1u8\n  x |> matches.max\n").unwrap().rust;
    assert!(rust.contains("matches.max(x)"), "{rust}");

    // `|>` binds looser than every other operator, so one cannot follow the
    // target: `x |> g > 0` would pipe into `g > 0`.
    let (msg, line, col) = error("fn f(x: u8) -> bool\n  x |> g > 0\n");
    assert!(msg.contains("`>` cannot follow the right side of `|>`"), "{msg}");
    assert_eq!((line, col), (2, 10));
    let (msg, _, _) = error("fn f(x: u8) -> u8 = if x |> g(1) + 1 > 2 then 1 else 0\n");
    assert!(msg.contains("`+` cannot follow the right side of `|>`"), "{msg}");
    let (msg, _, _) = error("fn f(x: u8) -> u8 = x |> g as u8\n");
    assert!(msg.contains("`as` cannot follow the right side of `|>`"), "{msg}");

    // A user's own `format` is a function like any other.
    let rust = rustim::compile("fn format(x: u8) -> u8 = x\nfn f(x: u8) -> u8 = x |> format\n").unwrap().rust;
    assert!(rust.contains("format(x)"), "{rust}");

    // A `|>` line cannot continue a deeper block.
    let (msg, line, _) = error("fn f(x: u8) -> u8\n  match x\n    1 -> 2\n    _ -> 3\n  |> double\n");
    assert!(msg.contains("continues the one above"), "{msg}");
    assert_eq!(line, 5);
}

#[test]
fn operator_functions_are_checked() {
    let (msg, line, _) = error("fn +(a: u8, b: u8) -> u8 = a\n");
    assert!(msg.contains("belongs to a type"), "{msg}");
    assert_eq!(line, 1);

    let (msg, line, _) = error("struct A\n  pub fn +(own self, o: A) -> A = o\n");
    assert!(msg.contains("cannot be `pub`"), "{msg}");
    assert_eq!(line, 2);

    let (msg, _, _) = error("struct A\n  fn +(own self, o: A) = ()\n");
    assert!(msg.contains("needs a return type"), "{msg}");

    let (msg, _, _) = error("struct A\n  fn +(self, o: &A) -> Self = todo()\n");
    assert!(msg.contains("`Self` cannot be used"), "{msg}");
    // In the body too, as a value or in a pattern, where Rust would read
    // it as the reference.
    for (src, at) in [
        ("struct A\n  x: u8\n\n  fn +(self, o: &A) -> A = Self { x: o.x }\n", (4, 28)),
        ("struct A\n  x: u8\n\n  fn -(self) -> A = A { x: Self.ZERO.x }\n  const ZERO: A = A { x: 0 }\n", (4, 28)),
        ("enum K\n  A\n\n  fn not(self) -> K\n    match self\n      Self.A -> K.A\n", (6, 7)),
    ] {
        let (msg, line, col) = error(src);
        assert!(msg.contains("`Self` cannot be used"), "{msg}");
        assert_eq!((line, col), at, "{src}");
    }
    // Where the operator is implemented for the type, `Self` is the type.
    assert!(rustim::compile("enum K\n  A\n\n  fn not(own self) -> K\n    match self\n      Self.A -> Self.A\n").is_ok());
    assert!(rustim::compile("struct A\n  x: u8\n\n  fn [](self, i: usize) -> &u8 = &Self.X\n  const X: u8 = 0\n").is_ok());

    let (msg, _, _) = error("struct A\n  fn +=(own self, o: A)\n    todo()\n");
    assert!(msg.contains("takes `mut self`"), "{msg}");

    let (msg, _, _) = error("struct A\n  fn [](self, i: usize) -> u8 = 0\n");
    assert!(msg.contains("returns a reference"), "{msg}");

    let (msg, _, _) = error("struct A\n  fn ==(self, o: A) -> bool = true\n");
    assert!(msg.contains("compares with a reference"), "{msg}");

    let (msg, _, _) = error("struct A\n  fn <(self, o: &A) -> bool = true\n");
    assert!(msg.contains("comparison cannot be defined"), "{msg}");

    let (msg, _, _) = error("struct A\n  fn *(own self) -> A = self\n");
    assert!(msg.contains("cannot take 0 parameter"), "{msg}");

    let (msg, _, _) = error("trait T\n  fn +(own self, o: Self) -> Self\n");
    assert!(msg.contains("belongs to a type"), "{msg}");
}

#[test]
fn extension_traits_need_bodies() {
    let (msg, line, _) = error("trait Shout for str\n  fn shout(self) -> String\n");
    assert!(msg.contains("`shout` needs a body"), "{msg}");
    assert_eq!(line, 2);

    let (msg, line, _) = error("trait Sized2 for u8\n  type Item\n  fn f(self) = ()\n");
    assert!(msg.contains("holds only functions"), "{msg}");
    assert_eq!(line, 2);
}

/// A `.` line after an indented block used to be joined to the block's last
/// line, silently. It has to be an error.
#[test]
fn a_continuation_line_cannot_follow_a_deeper_block() {
    let (msg, line, col) = error("fn f(x: u8) -> String\n  match x\n    1 -> \"a\"\n    _ -> \"b\"\n  .to_string()\n");
    assert!(msg.contains("continues the one above"), "{msg}");
    assert_eq!((line, col), (5, 3));

    let (msg, line, _) = error("fn f()\n  let g = x =>\n      x * 2\n    .abs()\n");
    assert!(msg.contains("continues the one above"), "{msg}");
    assert_eq!(line, 4);

    let (msg, line, _) = error("fn f(a: bool, b: bool) -> bool\n  if a\n    b or\n  a\n");
    assert!(msg.contains("unfinished"), "{msg}");
    assert_eq!(line, 4);

    // Parentheses make the whole expression the receiver.
    let rust = rustim::compile("fn f(x: u8) -> String\n  (match x\n    1 -> \"a\"\n    _ -> \"b\"\n  ).to_string()\n").unwrap().rust;
    assert!(rust.contains("}).to_string()") || rust.contains("})\n.to_string()"), "{rust}");
}

#[test]
fn a_type_macro_takes_braces() {
    let err = rustim::compile("fn f(v: Vec[Token![,]])\n  g(v)\n").err().expect("an error");
    assert_eq!(err.message, "a macro that stands for a type takes its tokens in braces, as in `Token! { , }`");
}

/// Rust's `&&` and `||` are `and` and `or` in Rustim. `&&` between two
/// operands is not `&` and a reference, which Rust takes for `bool` and
/// evaluates both sides of: it is an error, as `||` is.
#[test]
fn rust_and_and_or_between_operands_are_errors() {
    let (msg, line, col) = error("fn first_big(v: Vec[u8]) -> bool = not v.is_empty() && big(v[0])\n");
    assert!(msg.contains("`&&` is not an operator of Rustim: write `and`"), "{msg}");
    assert_eq!((line, col), (1, 53));
    let (msg, _, _) = error("fn f(a: bool, b: bool) -> bool = a || b\n");
    assert!(msg.contains("`||` is not an operator of Rustim: write `or`"), "{msg}");
    let (msg, _, _) = error("fn f(a: bool, b: bool) -> bool = a &&b\n");
    assert!(msg.contains("write `and`"), "{msg}");
    // With a space, `&` and a reference; in front of a value, two references.
    let rust = rustim::compile("fn f(a: u8, b: u8) -> u8\n  let x = &&a\n  a & &b + **x\n").unwrap().rust;
    assert!(rust.contains("let x = &&a;"), "{rust}");
    assert!(rust.contains("a & &b + **x"), "{rust}");
}

/// The paths of the `#[test]` functions in generated Rust.
fn test_paths_in(items: &[syn::Item], path: &mut Vec<String>, out: &mut Vec<Vec<String>>) {
    for item in items {
        match item {
            syn::Item::Fn(f) if f.attrs.iter().any(|a| a.path().is_ident("test")) => {
                let mut full = path.clone();
                full.push(f.sig.ident.to_string());
                out.push(full);
            }
            syn::Item::Mod(m) => {
                if let Some((_, inner)) = &m.content {
                    path.push(m.ident.to_string());
                    test_paths_in(inner, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
}

/// What editors are told a test is called is what it is called in the
/// generated Rust.
#[test]
fn the_listed_tests_are_the_generated_ones() {
    let mut files = Vec::new();
    rim_files(&root().join("tests/golden"), &mut files);
    rim_files(&root().join("examples"), &mut files);
    let mut seen = 0;
    for path in files {
        let src = fs::read_to_string(&path).unwrap();
        let Ok(file) = rustim::parser::parse(&src) else { continue };
        let mut listed: Vec<Vec<String>> = rustim::emit::test_functions(&file).into_iter().map(|t| t.path).collect();
        let mut generated = Vec::new();
        test_paths_in(&compile_to_syntax(&path).items, &mut Vec::new(), &mut generated);
        listed.sort();
        generated.sort();
        assert_eq!(listed, generated, "{}", path.display());
        seen += listed.len();
    }
    assert!(seen >= 20, "expected the tests of the golden files and the examples, found {seen}");
}

#[test]
fn test_names_avoid_the_names_around_them() {
    let src = "\
use std.collections.HashMap

fn area() -> i32 = 1

test \"area\"
  assert_eq(area(), 1)

/// Twice.
@ignore
test \"area\"
  assert_eq(area(), 1)

test \"match\"
  assert(true)

test \"drop\"
  assert(true)

test \"2 \\t HashMap's\"
  assert(true)

mod inner
  test \"area\"
    assert(true)
";
    let file = rustim::parser::parse(src).unwrap();
    let tests = rustim::emit::test_functions(&file);
    let paths: Vec<String> = tests.iter().map(|t| t.path.join("::")).collect();
    assert_eq!(
        paths,
        [
            "rim_tests::area_test",
            "rim_tests::area_test_",
            "rim_tests::test_match",
            "rim_tests::drop_test",
            "rim_tests::test_2_hashmap_s",
            "inner::rim_tests::area",
        ]
    );
    assert_eq!(tests[4].name, "2 \t HashMap's", "the name is what the string says");
    assert!(src[tests[1].span.start..].starts_with("/// Twice."), "the span starts at the attributes");

    // A program's `main` is taken too.
    let program = rustim::parser::parse_script_with_comments("test \"main\"\n  assert(true)\n\nprintln(\"hi\")\n").unwrap().0;
    let paths: Vec<String> = rustim::emit::test_functions(&program).iter().map(|t| t.path.join("::")).collect();
    assert_eq!(paths, ["rim_tests::main_test"]);
}
