//! Rustim's own lints: what `rim clippy` and `rim lsp` warn about before
//! Clippy does.

use std::fs;
use std::path::{Path, PathBuf};

use rustim::lint::{DENSE_BODY, DENSE_BODY_LINES, Warning, check};

/// `n` lines of statements, at the depth of a body.
fn statements(n: usize) -> String {
    (0..n).map(|i| format!("  let x{i} = {i}\n")).collect()
}

fn pointed_at<'a>(src: &'a str, warning: &Warning) -> &'a str {
    &src[warning.span.start..warning.span.end]
}

#[test]
fn a_long_body_with_no_blank_line_is_found() {
    let src = format!("fn main()\n{}", statements(DENSE_BODY_LINES + 1));
    let found = check(&src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].lint, DENSE_BODY);
    assert_eq!(found[0].message, format!("this function runs {} lines without a blank line", DENSE_BODY_LINES + 1));
    assert_eq!(pointed_at(&src, &found[0]), "fn main");
    // As long as the limit is long enough.
    assert_eq!(check(&format!("fn main()\n{}", statements(DENSE_BODY_LINES))), vec![]);
}

#[test]
fn one_blank_line_anywhere_in_the_body_is_enough() {
    let src = format!("fn main()\n{}\n{}", statements(3), statements(DENSE_BODY_LINES));
    assert_eq!(check(&src), vec![]);
    // Also one in a block of the body: the block ends there.
    let src = format!("fn main()\n  if go\n{}\n    stop()\n{}", statements(2).replace("  let", "    let"), statements(DENSE_BODY_LINES));
    assert_eq!(check(&src), vec![]);
}

#[test]
fn comments_and_the_lines_of_a_statement_count() {
    let mut src = String::from("pub fn f() -> Vec[i32]\n  // what it makes\n  vec(\n");
    for i in 0..DENSE_BODY_LINES {
        src.push_str(&format!("    {i},\n"));
    }
    src.push_str("  )\n");
    let found = check(&src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].message, format!("this function runs {} lines without a blank line", DENSE_BODY_LINES + 3));
    assert_eq!(pointed_at(&src, &found[0]), "fn f");
}

#[test]
fn tests_and_functions_in_any_block_are_measured() {
    let long = statements(DENSE_BODY_LINES + 1);
    let src = format!("test \"it adds up\"\n{long}");
    let found = check(&src);
    assert_eq!(found[0].message, format!("this test runs {} lines without a blank line", DENSE_BODY_LINES + 1));
    assert_eq!(pointed_at(&src, &found[0]), "test \"it adds up\"");

    let deeper = long.replace("  let", "    let");
    let src = format!("impl Point\n  pub async fn load(self)\n{deeper}\nmod inner\n  fn f()\n{deeper}");
    let found = check(&src);
    assert_eq!(found.iter().map(|w| pointed_at(&src, w)).collect::<Vec<_>>(), ["fn load", "fn f"]);

    // A function in a body is measured on its own; the body around it has
    // a blank line after it.
    let src = format!("fn outer()\n  fn inner()\n{deeper}\n  inner()\n");
    let found = check(&src);
    assert_eq!(found.iter().map(|w| pointed_at(&src, w)).collect::<Vec<_>>(), ["fn inner"]);
}

#[test]
fn what_has_no_body_of_lines_is_not_measured() {
    // A function of one expression, a closure in it, and one with no body.
    let mut src = String::from("fn f() -> i32 = run(x =>\n");
    src.push_str(&statements(DENSE_BODY_LINES + 1).replace("  let", "    let"));
    src.push_str("  x\n)\n\ntrait T\n  fn g(self)\n");
    assert_eq!(check(&src), vec![]);
    // A closure in a body is part of it.
    let src = format!("fn main()\n  run(x =>\n{}  )\n", statements(DENSE_BODY_LINES).replace("  let", "    let"));
    assert_eq!(check(&src).len(), 1);
}

#[test]
fn a_rust_block_counts_its_lines() {
    let mut src = String::from("fn f()\n  let a = 1\n  rust\n");
    for i in 0..DENSE_BODY_LINES {
        src.push_str(&format!("    let r{i} = {i};\n"));
    }
    assert_eq!(check(&src)[0].message, format!("this function runs {} lines without a blank line", DENSE_BODY_LINES + 2));
}

#[test]
fn the_span_is_in_the_file_as_it_is() {
    let src = format!("\u{feff}// first\r\nfn main()\r\n{}", statements(DENSE_BODY_LINES + 1).replace('\n', "\r\n"));
    let found = check(&src);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(pointed_at(&src, &found[0]), "fn main");
    // A file that does not lex has nothing found.
    assert_eq!(check("fn main()\n\tlet x = 1\n"), vec![]);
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

/// The examples are written as the lints ask.
#[test]
fn the_examples_have_nothing_to_warn_about() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut files = Vec::new();
    rim_files(&root, &mut files);
    assert!(files.len() >= 14, "found only {} .rim files", files.len());
    let mut found = Vec::new();
    for path in files {
        let src = fs::read_to_string(&path).unwrap();
        for warning in check(&src) {
            let (line, _) = rustim::line_col(&src, warning.span.start);
            found.push(format!("{}:{line}: {}", path.display(), warning.message));
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
