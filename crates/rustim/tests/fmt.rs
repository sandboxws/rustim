//! Tests for the formatter.

use std::fs;
use std::path::{Path, PathBuf};

use rustim::fmt::format;
use rustim::lexer::{Tok, lex_full};

/// Rust with its blank lines left out: the formatter adds blank lines to a
/// file, and the generated Rust carries them.
fn without_blank_lines(rust: &str) -> String {
    rust.lines().filter(|line| !line.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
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

fn project_files() -> Vec<PathBuf> {
    let mut files = Vec::new();
    rim_files(&root().join("examples"), &mut files);
    rim_files(&root().join("tests"), &mut files);
    assert!(files.len() >= 14, "found only {} .rim files", files.len());
    files
}

#[test]
fn messy_code_is_cleaned_up() {
    let messy = r#"

//   header
use  std.collections.{HashMap,HashSet as Set}


pub(crate) struct Point[a,T:a+?Sized]
    x:&a T
    y :i32   // vertical


    /// Doc.
    pub fn new( x:&a T,y:i32 )->Self
        Point{x,y}

fn main( )
        let mut v=vec( 1,2 , 3 )
        let total=v.iter( ).map( x=>x*2 ).sum[i32]( )+1
        let neg = -total+ *&v[0] - -1
        if total>3 and not v.is_empty( )
                // deep comment
                v.push( total )
                // end of if
        let s = &v[1..]
        let u:Vec[u8]!String=Ok( vec( 0u8;4 ) )
        let names = v
           .iter( )
               .map( n =>
                  let d = n*2
                  f"{d}!"
               )
           .collect[Vec[_]]( )
        match total
                1|2 -> println( "small" )
                n@3..=9 if n%2==0->println( "{n}" )
                _->
                        println( "big" )
        let none = None.or( Some( 1 ) )
        rust
            let raw   =  1;
              let deeper = raw;
tokio.select!
        v = rx.recv() => handle(v),


fn after()->!
    panic( "x" )
"#;
    let clean = r#"//   header
use std.collections.{HashMap, HashSet as Set}

pub(crate) struct Point[a, T: a + ?Sized]
  x: &a T
  y: i32  // vertical

  /// Doc.
  pub fn new(x: &a T, y: i32) -> Self
    Point { x, y }

fn main()
  let mut v = vec(1, 2, 3)
  let total = v.iter().map(x => x * 2).sum[i32]() + 1
  let neg = -total + *&v[0] - -1
  if total > 3 and not v.is_empty()
    // deep comment
    v.push(total)
    // end of if

  let s = &v[1..]
  let u: Vec[u8] ! String = Ok(vec(0u8; 4))
  let names = v
    .iter()
    .map(n =>
      let d = n * 2
      f"{d}!"
    )
    .collect[Vec[_]]()

  match total
    1 | 2 -> println("small")
    n @ 3..=9 if n % 2 == 0 -> println("{n}")
    _ ->
      println("big")

  let none = None.or(Some(1))

  rust
    let raw   =  1;
      let deeper = raw;

tokio.select!
  v = rx.recv() => handle(v),

fn after() -> !
  panic("x")
"#;
    assert_eq!(format(messy).unwrap(), clean);
    assert_eq!(format(clean).unwrap(), clean, "formatting is idempotent");
}

#[test]
fn strings_and_raw_text_are_left_alone() {
    let src = "fn main()\n    let a = \"keep   this\n       exactly  \n  as is\"\n    let j=json!{ {\"a\":1,  \"b\" : [1,2]} }\n    let r = r#\"x  \"  y\"#\n";
    let out = format(src).unwrap();
    assert!(out.contains("let a = \"keep   this\n       exactly  \n  as is\"\n"), "{out}");
    assert!(out.contains("let j = json! { {\"a\":1,  \"b\" : [1,2]} }\n"), "{out}");
    assert!(out.contains("let r = r#\"x  \"  y\"#\n"), "{out}");
}

#[test]
fn a_string_in_a_raw_block_keeps_its_text_when_the_block_moves() {
    // The block is too deep. Its string has a line deeper than the block,
    // a line of spaces only, and a line to the left of the block.
    let src = "fn message() -> &static str\n      rust\n          let text = \"first\n            second\n        \nthird\";\n      text\n";
    let want = "fn message() -> &static str\n  rust\n    let text = \"first\n      second\n    \n    third\";\n\n  text\n";
    let out = format(src).unwrap();
    assert_eq!(out, want);
    assert_eq!(format(&out).unwrap(), out);
    // The Rust that comes out is the same before and after, but for the
    // blank line that goes after the block.
    let rust = |text: &str| rustim::compile(text).unwrap().rust;
    assert_eq!(without_blank_lines(&rust(src)), without_blank_lines(&rust(&out)));
    assert!(rust(&out).contains("\"first\n  second\n\nthird\""), "{}", rust(&out));
}

#[test]
fn aligned_where_clauses_keep_their_alignment() {
    let src = "fn f[T, U](t: T, u: U) -> String\n    where T: Display,\n          U: Debug\n    todo()\n";
    assert_eq!(format(src).unwrap(), "fn f[T, U](t: T, u: U) -> String\n  where T: Display,\n        U: Debug\n  todo()\n");
}

#[test]
fn every_file_in_the_repository_is_formatted() {
    for path in project_files() {
        let src = fs::read_to_string(&path).unwrap();
        let out = format(&src).unwrap_or_else(|d| panic!("{}: {}", path.display(), d.message));
        assert!(out == src, "{} is not formatted; run `rim fmt`", path.display());
    }
}

/// Indent a formatted file with four spaces per level and squeeze the spaces
/// out of it. Formatting must bring back the original text exactly.
#[test]
fn formatting_undoes_reindentation() {
    let mut checked = 0;
    for path in project_files() {
        let src = fs::read_to_string(&path).unwrap();
        let lexed = lex_full(&src).unwrap();
        // Doubling the indentation would change text inside multi-line
        // strings and raw blocks, so those files are skipped here.
        // The same goes for an attribute whose arguments run over lines.
        let multi_line = lexed.toks.iter().any(|t| match &t.tok {
            Tok::Str { raw, .. } => raw.contains('\n'),
            Tok::Attr { text, .. } => text.contains('\n'),
            _ => false,
        });
        // Continuation lines aligned to a column do not survive it either.
        let aligned = src.contains("\n        U: ");
        if multi_line || aligned || !lexed.raw_blocks.is_empty() {
            continue;
        }
        let mangled: String = src
            .lines()
            .map(|line| {
                let indent = line.len() - line.trim_start_matches(' ').len();
                format!("{}{}   \n", " ".repeat(indent * 2), &line[indent..])
            })
            .collect();
        let out = format(&mangled).unwrap_or_else(|d| panic!("{}: {}", path.display(), d.message));
        assert!(out == src, "{}: formatting the re-indented file gave different text", path.display());
        checked += 1;
    }
    assert!(checked >= 8, "only {checked} files were checked");
}

#[test]
fn blocks_inside_brackets_are_indented_from_their_line() {
    let messy = "fn f(n: u8, c: bool) -> u8?\n    let b = wrap(if c\n            n*2\n        else\n            n\n        ,5)\n    Some(match b\n            1->2\n            _->0\n    )\n";
    let clean = "fn f(n: u8, c: bool) -> u8?\n  let b = wrap(if c\n    n * 2\n  else\n    n\n  , 5)\n\n  Some(match b\n    1 -> 2\n    _ -> 0\n  )\n";
    assert_eq!(format(messy).unwrap(), clean);
    assert_eq!(format(clean).unwrap(), clean);
}

#[test]
fn long_lines_are_wrapped() {
    let long = r#"fn register(router: &mut Router, database: &Database, configuration: &Configuration, logger: &Logger) -> Handle ! Error
  let names = users.iter().filter(u => u.active and u.age >= 18).map(u => u.name.clone()).collect[Vec[_]]()
  let report = raw_input |> clean_whitespace |> parse_document(options)? |> validate_against(schema) |> render(theme)
  let adults = vec(format_name(user.first_name, user.last_name) for user in &registered_users if user.age >= 18)
  let point = Some(Rectangle { top_left: Point { x: 0.0, y: 0.0 }, bottom_right: Point { x: 100.0, y: 200.0 } })
  let area = first_rectangle.width * first_rectangle.height + second_rectangle.width * second_rectangle.height
  if first_condition_holds(alpha, beta) and second_condition_holds(gamma) and third_condition_holds(delta, epsilon)
    go()
  for user in registered_users.iter().filter(u => u.active).map(u => u.profile()).filter(p => p.visible).take(9)
    show(user)
  println("one long string is a single token, so there is nowhere to break it and the line stays: {names:?}")
  let x = short(a).unwrap_or_else(e => panic("a comment at the end keeps a line as it is: {e} {report}"))  // note
"#;
    let wrapped = r#"fn register(
  router: &mut Router,
  database: &Database,
  configuration: &Configuration,
  logger: &Logger
) -> Handle ! Error
  let names = users
    .iter()
    .filter(u => u.active and u.age >= 18)
    .map(u => u.name.clone())
    .collect[Vec[_]]()

  let report = raw_input
    |> clean_whitespace
    |> parse_document(options)?
    |> validate_against(schema)
    |> render(theme)

  let adults = vec(
    format_name(user.first_name, user.last_name)
    for user in &registered_users
    if user.age >= 18
  )

  let point = Some(Rectangle {
    top_left: Point { x: 0.0, y: 0.0 },
    bottom_right: Point { x: 100.0, y: 200.0 }
  })

  let area = first_rectangle.width * first_rectangle.height +
    second_rectangle.width * second_rectangle.height

  if first_condition_holds(alpha, beta)
      and second_condition_holds(gamma)
      and third_condition_holds(delta, epsilon)
    go()

  for user in registered_users
      .iter()
      .filter(u => u.active)
      .map(u => u.profile())
      .filter(p => p.visible)
      .take(9)
    show(user)

  println("one long string is a single token, so there is nowhere to break it and the line stays: {names:?}")
  let x = short(a).unwrap_or_else(e => panic("a comment at the end keeps a line as it is: {e} {report}"))  // note
"#;
    assert_eq!(format(long).unwrap(), wrapped);
    assert_eq!(format(wrapped).unwrap(), wrapped, "wrapping is stable");
    // The program is the same one, with the blank lines that go after the
    // statements now on several lines.
    let rust = |text: &str| without_blank_lines(&rustim::compile(text).unwrap().rust);
    assert_eq!(rust(long), rust(wrapped));
}

#[test]
fn lines_are_wrapped_again_when_one_break_is_not_enough() {
    let long = "fn f()\n  let v = outer_function(first_argument.method_one().method_two(), inner_function(alpha_value, beta_value, gamma_value, delta_value, epsilon_value, zeta_value, eta_value))\n";
    let wrapped = "fn f()\n  let v = outer_function(\n    first_argument.method_one().method_two(),\n    inner_function(\n      alpha_value,\n      beta_value,\n      gamma_value,\n      delta_value,\n      epsilon_value,\n      zeta_value,\n      eta_value\n    )\n  )\n";
    assert_eq!(format(long).unwrap(), wrapped);
    assert_eq!(format(wrapped).unwrap(), wrapped);
}

/// The tokens of a wrapped line are the same, but a trailing closure with a
/// one-line body must end on its line, so breaking that body would make a
/// file that does not compile. Such a line stays as it is.
#[test]
fn a_line_is_not_wrapped_where_a_break_would_change_the_program() {
    let src = "fn main()\n  items.for_each() x => compute_something(x, first_argument_value) + another_function_call(x, second_arg_value)\n  items.for_each() x => x.first_method_call(first_argument).second_method_call(second_argument).third_call()\n";
    let formatted = format(src).unwrap();
    assert_eq!(formatted, src);
    assert_eq!(rustim::compile(&formatted).unwrap().rust, rustim::compile(src).unwrap().rust);
}

#[test]
fn syntax_errors_are_reported_not_formatted() {
    assert!(format("fn main()\n\tlet x = 1\n").is_err());
    assert!(format("fn main()\n  foo(1\n").is_err());
}

/// Formatting what is formatted changes nothing. These three were found by
/// the fuzz test (`tests/fuzz.rs`).
fn stable(src: &str) -> String {
    let once = format(src).unwrap();
    assert_eq!(format(&once).unwrap(), once, "the second run changed:\n{once}");
    once
}

#[test]
fn a_comment_deeper_than_everything_around_it_goes_with_the_code_after_it() {
    let src = "fn pick(items: &[i64], at: usize) -> i64\n      // Deeper than the body.\n\n  items[at]\n";
    assert_eq!(stable(src), "fn pick(items: &[i64], at: usize) -> i64\n  // Deeper than the body.\n\n  items[at]\n");
    // A comment that closes the block above it still does, and the blank
    // line after the block goes after it.
    let src = "fn f()\n  if a\n    b()\n    // of the if\n  c()\n";
    assert_eq!(stable(src), "fn f()\n  if a\n    b()\n    // of the if\n\n  c()\n");
    // A line of only a block comment is no line of code either.
    let src = "fn pick(items: &[i64], at: usize) -> i64\n      /* Deeper than the body. */\n\n  items[at]\n";
    assert_eq!(stable(src), "fn pick(items: &[i64], at: usize) -> i64\n  /* Deeper than the body. */\n\n  items[at]\n");
}

#[test]
fn a_comment_after_a_macro_with_a_body_keeps_its_two_spaces() {
    let src = "fn f()\n  html!     // the page\n    <p>hi</p>\n";
    assert_eq!(stable(src), "fn f()\n  html!  // the page\n    <p>hi</p>\n");
    assert_eq!(stable("fn f()\n  html!//! odd\n    <p>hi</p>\n"), "fn f()\n  html!  //! odd\n    <p>hi</p>\n");
}

#[test]
fn a_stray_carriage_return_starts_the_indentation_again() {
    let src = "mod m\n  trait A\n\r    fn a(self)\n  fn u() = 1\n\n// last\n";
    assert_eq!(stable(src), "mod m\n  trait A\n    fn a(self)\n\n  fn u() = 1\n\n// last\n");
}

/// Found by the fuzz test: a line of raw text is measured as the lexer
/// takes it, with a carriage return as part of its text.
#[test]
fn a_carriage_return_in_raw_text_is_text() {
    let src = "rust\n \r macro_rules! twice {\n      ($e:expr) => { $e };\n  }\n";
    let once = stable(src);
    assert_eq!(once, "rust\n  \r macro_rules! twice {\n       ($e:expr) => { $e };\n   }\n");
}

/// A file written on Windows keeps its line endings, also inside a string
/// that spans lines, and an error points into the file as it is.
#[test]
fn a_file_with_windows_line_endings_keeps_them() {
    let src = "fn main()\r\n    let s = \"a\r\nb\"\r\n    go( 1 )\r\n";
    let once = format(src).unwrap();
    assert_eq!(once, "fn main()\r\n  let s = \"a\r\nb\"\r\n\r\n  go(1)\r\n");
    assert_eq!(format(&once).unwrap(), once);

    let bad = "fn main()\r\n  go(1\r\n  stop(\r\n";
    let diag = format(bad).unwrap_err();
    let (line, _) = rustim::line_col(bad, diag.span.start);
    assert!(diag.span.end <= bad.len() && bad.is_char_boundary(diag.span.start), "{diag:?}");
    assert_eq!(rustim::line_col(&bad.replace("\r\n", "\n"), format(&bad.replace("\r\n", "\n")).unwrap_err().span.start).0, line);
}

/// A byte order mark, which some editors on Windows write, is not text:
/// the file compiles, and formatting keeps the mark.
#[test]
fn a_byte_order_mark_is_kept_and_not_read() {
    let src = "\u{feff}fn main()\n    let x=1\n    println(\"{x}\")\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.starts_with("fn main()"), "{rust}");
    assert_eq!(rustim::fmt::format(src).unwrap(), "\u{feff}fn main()\n  let x = 1\n  println(\"{x}\")\n");
}

/// `!` with nothing after it is the never type, which is not joined to the
/// `=` or `=>` after it (that would read `!=`).
#[test]
fn the_never_type_keeps_its_space_before_an_equals_sign() {
    let src = "fn never() -> ! = panic(\"x\")\n\nfn main()\n  let f = () -> ! => panic(\"x\")\n  let g: fn() -> ! = never\n  let x: ! = never()\n  let ok = !true\n";
    assert_eq!(rustim::fmt::format(src).unwrap(), src);
}

/// A line nested more deeply than a dozen calls takes as many rounds of
/// wrapping as it needs, so that formatting it again changes nothing.
#[test]
fn deeply_nested_calls_are_wrapped_in_one_go() {
    let mut expr = format!("compute({})", (0..8).map(|i| format!("argument_number_{i}")).collect::<Vec<_>>().join(", "));
    for d in 0..14 {
        expr = format!("wrap{d}({expr}, extra_value_{d})");
    }
    let src = format!("fn main()\n  let total = {expr}\n");
    let once = rustim::fmt::format(&src).unwrap();
    assert!(once.lines().all(|l| l.len() <= 100), "{once}");
    assert_eq!(rustim::fmt::format(&once).unwrap(), once);
}

/// A wrapped `where` clause keeps its alignment: the bounds of a long
/// predicate continue to the right of it, and the next predicate stays
/// where it was, lined up with the one before.
#[test]
fn a_wrapped_where_clause_keeps_its_alignment() {
    let long = "std.fmt.Debug + std.fmt.Display + Clone + Send + Sync + std.hash.Hash + Eq + Ord + Default + Copy + PartialOrd";
    let src = format!("impl[T, U, V] Tr[T] for S[(T, U, V)]\n  where T: Clone,\n        U: {long},\n        V: Copy\n  fn f(self) -> u8 = 1\n");
    let out = format(&src).unwrap();
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[2], "        U: std.fmt.Debug +", "{out}");
    assert!(lines[3..lines.len() - 2].iter().all(|l| l.starts_with("          ") && !l.starts_with("           ")), "{out}");
    assert_eq!(lines[lines.len() - 2], "        V: Copy", "{out}");
    assert_eq!(format(&out).unwrap(), out);
    // An alignment of the author's own is kept as it is.
    let own = "fn g[T, U](a: T, b: U)\n  where T: Clone,\n    U: Copy\n  ()\n";
    assert_eq!(format(own).unwrap(), own);
}

/// A line wider than 100 columns is wrapped also when it holds the body of a
/// macro, which stays whole, and when it is the head of a `match` that is a
/// method chain.
#[test]
fn lines_with_a_macro_body_or_a_chain_in_a_head_are_wrapped() {
    let src = "fn type_macros(list: Punctuated[Expr, Token! { , }], arrow: Token! { => }?) -> Vec[my.ty! { u8 }] = vec()\n";
    let out = format(src).unwrap();
    assert_eq!(out, "fn type_macros(\n  list: Punctuated[Expr, Token! { , }],\n  arrow: Token! { => }?\n) -> Vec[my.ty! { u8 }] = vec()\n");
    let src = "fn f(items: Vec[u8]) -> u8\n  match items.iter().filter(x => **x > 10).map(x => *x as u32 * 1000).filter(x => *x < 100000).count()\n    0 -> 0\n    _ -> 1\n";
    let out = format(src).unwrap();
    assert_eq!(
        out,
        "fn f(items: Vec[u8]) -> u8\n  match items\n      .iter()\n      .filter(x => **x > 10)\n      .map(x => *x as u32 * 1000)\n      .filter(x => *x < 100000)\n      .count()\n    0 -> 0\n    _ -> 1\n"
    );
    assert_eq!(format(&out).unwrap(), out);
}

/// A comprehension whose element ends with a block has its clauses on the
/// lines after it, where formatting leaves the code as it was.
#[test]
fn the_clauses_after_a_block_element_are_formatted() {
    let src = "pub fn kept(xs: Vec[u8]) -> Vec[u8] = (match x\n  0 -> 1\n  _ -> 2\nfor x in xs\nif x > 0).collect()\n";
    let out = format(src).unwrap();
    assert_eq!(out, "pub fn kept(xs: Vec[u8]) -> Vec[u8] = (match x\n  0 -> 1\n  _ -> 2\nfor x in xs\n  if x > 0).collect()\n");
    assert_eq!(format(&out).unwrap(), out);
    assert_eq!(rustim::compile(&out).unwrap().rust, rustim::compile(src).unwrap().rust);
}

/// A comment left in the last statement of a block goes with the block
/// wherever its line is, so indenting that line again does not move the
/// comment in the Rust, and the long line above is wrapped in the first
/// run. The first line of the block starts with a comment, which once made
/// the block seem as deep as the code after it.
#[test]
fn a_comment_in_the_last_statement_of_a_block_stays_in_the_block() {
    let src = "fn total(xs: Vec[i32]) -> i32\n  /* the first */ let n = xs.len() as i32\n  let all = xs.iter().map(x => x * 2).filter(x => x > 0).map(x => x + n).collect[Vec[i32]]().len() as i32\n  add(n, add(all,\n                    /* the last */ 1))\n";
    let once = stable(src);
    let rust = rustim::compile(&once).unwrap().rust;
    assert_eq!(without_blank_lines(&rust), without_blank_lines(&rustim::compile(src).unwrap().rust));
    assert!(rust.find("/* the last */").unwrap() < rust.rfind('}').unwrap(), "{rust}");
    // Inside brackets a line may start left of its block.
    let src = "fn f() -> i32\n  add(1,\n/* the last */ 2)\n\nfn g() -> i32 = 1\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.find("/* the last */").unwrap() < rust.find("fn g").unwrap(), "{rust}");
    assert_eq!(rustim::compile(&stable(src)).unwrap().rust, rust);
}

#[test]
fn a_comment_after_a_one_line_if_stays_out_of_it_when_a_string_brings_it_left() {
    // `short` is on the last line of the string, left of the statement it
    // is in, and so of the comment, which comes after that statement.
    let src = "fn label(long: bool, short: &str) -> &str\n        if long then \"a label with a newline\n\" else short\n        // which label\n";
    let rust = rustim::compile(src).unwrap().rust;
    assert!(rust.contains("        short\n    }\n    // which label\n}"), "{rust}");
    assert_eq!(rustim::compile(&stable(src)).unwrap().rust, rust);
}

#[test]
fn a_comment_after_a_closure_body_as_far_left_as_its_statement_stays_out_of_the_body() {
    // The body of a closure may be as far left as the statement it is in,
    // and its block ends with the bracket that closes the call.
    let src = "fn g(xs: Vec[i32]) -> i32\n  xs.iter().map(x =>\n  x + 1\n).sum()\n  /* the sum */\n\nfn h() = 1\n";
    let formatted = "fn g(xs: Vec[i32]) -> i32\n  xs.iter().map(x =>\n    x + 1\n  ).sum()\n  /* the sum */\n\nfn h() = 1\n";
    assert_eq!(stable(src), formatted);
    assert_eq!(stable(&src.replace("/* the sum */", "// the sum")), formatted.replace("/* the sum */", "// the sum"));
}

// ---- blank lines --------------------------------------------------------

/// Format, and check that formatting the result changes nothing.
fn formatted(src: &str) -> String {
    let out = format(src).unwrap();
    assert_eq!(format(&out).unwrap(), out, "formatting twice changed:\n{out}");
    out
}

/// Where Rust closes a block of several lines with a `}`, Rustim has a
/// blank line: after a statement of several lines that another follows.
#[test]
fn a_statement_of_several_lines_is_followed_by_a_blank_line() {
    let src = "fn f(n: i32) -> i32\n  let mut total = 0\n  for i in 0..n\n    total += i\n  if total > 10\n    return 10\n  let names = items\n    .iter()\n    .count()\n  total\n";
    let want = "fn f(n: i32) -> i32\n  let mut total = 0\n  for i in 0..n\n    total += i\n\n  if total > 10\n    return 10\n\n  let names = items\n    .iter()\n    .count()\n\n  total\n";
    assert_eq!(formatted(src), want);
}

/// Lines of one line each stay together, and the last statement of a block
/// is followed by the line after the block, not by a blank line of its own.
#[test]
fn statements_of_one_line_stay_together() {
    let src = "fn f() -> i32\n  let a = 1\n  let b = 2\n  if a > b\n    go(a)\n    go(b)\n  a + b\n";
    let out = formatted(src);
    assert!(out.contains("  let a = 1\n  let b = 2\n  if a > b\n    go(a)\n    go(b)\n\n  a + b\n"), "{out}");
}

/// An arm of several lines is set apart from the next; arms of one line
/// stay together.
#[test]
fn match_arms_of_several_lines_are_set_apart() {
    let src = "fn f(x: u8?) -> u8\n  match x\n    Some(0) -> 0\n    Some(n) ->\n      let m = n * 2\n      m + 1\n    None -> 1\n";
    let want = "fn f(x: u8?) -> u8\n  match x\n    Some(0) -> 0\n    Some(n) ->\n      let m = n * 2\n      m + 1\n\n    None -> 1\n";
    assert_eq!(formatted(src), want);
}

/// An item of several lines, or with docs or annotations, has a blank line
/// on each side. Items of one line may stay together. A blank line follows
/// the last `use`, and the fields of a type.
#[test]
fn items_of_several_lines_have_blank_lines_around_them() {
    let src = "use std.fmt\nuse std.io\nfn one() -> u8 = 1\nfn two() -> u8 = 2\nfn three() -> u8\n  3\n@derive(Debug)\nstruct P\n  x: u8\n  y: u8\n  fn sum(self) -> u8 = self.x + self.y\n  fn max(self) -> u8 = self.x.max(self.y)\nenum E\n  A\n  B\n  fn first() -> E = E.A\n";
    let want = "use std.fmt\nuse std.io\n\nfn one() -> u8 = 1\nfn two() -> u8 = 2\n\nfn three() -> u8\n  3\n\n@derive(Debug)\nstruct P\n  x: u8\n  y: u8\n\n  fn sum(self) -> u8 = self.x + self.y\n  fn max(self) -> u8 = self.x.max(self.y)\n\nenum E\n  A\n  B\n\n  fn first() -> E = E.A\n";
    assert_eq!(formatted(src), want);
}

/// A field with `pub` before it is a field, and a documented field stays
/// where its author put it.
#[test]
fn fields_stay_as_they_are_written() {
    let src = "pub struct P\n  pub x: u8\n  /// The other one.\n  pub(crate) y: u8\n\n  z: u8\n";
    assert_eq!(formatted(src), src);
}

/// Docs and annotations sit on what they are on, as Clippy wants of Rust.
#[test]
fn docs_and_annotations_stay_on_their_item() {
    let src = "/// Docs.\n\n@inline\n\nfn f() -> u8 = 1\n\n/// A test.\n\ntest \"one\"\n  assert(true)\n";
    let want = "/// Docs.\n@inline\nfn f() -> u8 = 1\n\n/// A test.\ntest \"one\"\n  assert(true)\n";
    assert_eq!(formatted(src), want);
}

/// `//!` belongs to the file, so the blank line after it is the author's.
#[test]
fn inner_docs_keep_the_blank_line_after_them() {
    for src in ["//! The crate.\n\nuse std.fmt\n", "//! The crate.\nuse std.fmt\n", "@!allow(dead_code)\n\nfn f() = ()\n"] {
        assert_eq!(formatted(src), src);
    }
}

/// No blank line at the start of a block, nor before `else`.
#[test]
fn no_blank_line_starts_a_block_or_comes_before_else() {
    let src = "fn f(a: bool) -> u8\n\n  // First.\n\n  if a\n\n    1\n\n  else\n    2\n";
    let want = "fn f(a: bool) -> u8\n  // First.\n\n  if a\n    1\n  else\n    2\n";
    assert_eq!(formatted(src), want);
}

/// A comment directly above a line goes with it: the blank line goes above
/// the comment. A comment deeper than the line below closes the block above.
#[test]
fn a_comment_goes_with_the_line_below_it() {
    let src = "fn f(n: u8) -> u8\n  for i in 0..n\n    go(i)\n    // After each.\n  // The last step.\n  n\n";
    let want = "fn f(n: u8) -> u8\n  for i in 0..n\n    go(i)\n    // After each.\n\n  // The last step.\n  n\n";
    assert_eq!(formatted(src), want);
}

/// The body of a closure is a block of its own; two closures of one call
/// are not one block, and what closes the call is not a statement.
#[test]
fn closure_bodies_are_blocks_of_their_own() {
    let src = "fn f(xs: &[u8]) -> u8\n  let r = pick(a =>\n    if a\n      1\n    else\n      2\n  , b =>\n    let c = b\n    c\n  )\n  xs.iter().fold(0, (a, x) =>\n    let y = a + x\n    if y > 9\n      return 9\n    y\n  )\n";
    let want = "fn f(xs: &[u8]) -> u8\n  let r = pick(a =>\n    if a\n      1\n    else\n      2\n  , b =>\n    let c = b\n    c\n  )\n\n  xs.iter().fold(0, (a, x) =>\n    let y = a + x\n    if y > 9\n      return 9\n\n    y\n  )\n";
    assert_eq!(formatted(src), want);
}

/// Lines inside a string and a `rust` block are text: nothing goes in or
/// out there. The statement they are part of has several lines.
#[test]
fn strings_and_rust_blocks_keep_their_lines() {
    let src = "fn f() -> String\n  let text = \"a\n\nb\"\n  text\n\nrust\n  fn g() {\n\n  }\nfn h() = ()\n";
    let want = "fn f() -> String\n  let text = \"a\n\nb\"\n\n  text\n\nrust\n  fn g() {\n\n  }\n\nfn h() = ()\n";
    assert_eq!(formatted(src), want);
}

/// A macro called among items, as `macro_rules!` is, is an item. In a body
/// it is a statement, set apart only after it.
#[test]
fn a_macro_called_among_items_is_an_item() {
    let src = "fn f() = ()\nmacro_rules! m\n  () => {};\nfn g() = ()\n";
    assert_eq!(formatted(src), "fn f() = ()\n\nmacro_rules! m\n  () => {};\n\nfn g() = ()\n");
    let src = "impl S\n  fn f(self) = ()\n  forward!\n    len -> usize\n";
    assert_eq!(formatted(src), "impl S\n  fn f(self) = ()\n\n  forward!\n    len -> usize\n");
    let src = "fn main()\n  let x = 1\n  html!\n    <p>hi</p>\n  go(x)\n";
    assert_eq!(formatted(src), "fn main()\n  let x = 1\n  html!\n    <p>hi</p>\n\n  go(x)\n");
}

/// A single-file program's statements follow the same rules.
#[test]
fn a_programs_statements_follow_the_rules() {
    let src = "use std.env\nlet n = env.args().count()\nfor i in 0..n\n  println(\"{i}\")\nprintln(\"done\")\n";
    let want = "use std.env\n\nlet n = env.args().count()\nfor i in 0..n\n  println(\"{i}\")\n\nprintln(\"done\")\n";
    assert_eq!(formatted(src), want);
}

/// `rim fmt --check` names the first line it would change, and the rule
/// about blank lines that changes it.
#[test]
fn the_first_change_names_its_rule() {
    use rustim::fmt::first_change;
    let src = "fn f()\n  for i in 0..3\n    go(i)\n  done()\n";
    assert_eq!(first_change(src), Some((4, Some("a blank line goes after a statement of several lines"))));
    assert_eq!(first_change("/// Docs.\n\nfn f() = ()\n"), Some((2, Some("no blank line goes between docs or annotations and what they are on"))));
    assert_eq!(first_change("fn f()  = ()\n"), Some((1, None)));
    assert_eq!(first_change(&formatted(src)), None);
}
