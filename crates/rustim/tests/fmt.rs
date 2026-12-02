//! Tests for the formatter.

use std::fs;
use std::path::{Path, PathBuf};

use rustim::fmt::format;
use rustim::lexer::{Tok, lex_full};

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
        let multi_line = lexed.toks.iter().any(|t| matches!(&t.tok, Tok::Str { raw, .. } if raw.contains('\n')));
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
    let clean = "fn f(n: u8, c: bool) -> u8?\n  let b = wrap(if c\n    n * 2\n  else\n    n\n  , 5)\n  Some(match b\n    1 -> 2\n    _ -> 0\n  )\n";
    assert_eq!(format(messy).unwrap(), clean);
    assert_eq!(format(clean).unwrap(), clean);
}

#[test]
fn syntax_errors_are_reported_not_formatted() {
    assert!(format("fn main()\n\tlet x = 1\n").is_err());
    assert!(format("fn main()\n  foo(1\n").is_err());
}
