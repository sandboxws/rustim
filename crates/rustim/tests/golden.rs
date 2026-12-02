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
}
