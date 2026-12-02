//! End-to-end tests: run the real `rim` binary on real projects.
//!
//! These call cargo and rustc, so they are slower than the unit tests. The
//! `json` example downloads crates the first time it is built.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn rim(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rim"))
        .args(args)
        .env("NO_COLOR", "1")
        .output()
        .expect("rim runs")
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A fresh directory outside this workspace, so cargo treats what we put
/// there as a standalone package.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rim-e2e-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn path_str(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn examples_run_and_print_the_expected_output() {
    let mut checked = 0;
    let mut dirs: Vec<PathBuf> = fs::read_dir(root().join("examples")).unwrap().flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let expected = dir.join("expected.txt");
        if !expected.is_file() {
            continue;
        }
        let out = rim(&["run", "--path", path_str(&dir)]);
        assert!(out.status.success(), "{} failed:\n{}", dir.display(), stderr(&out));
        assert_eq!(stdout(&out), fs::read_to_string(&expected).unwrap(), "output of {}", dir.display());
        assert!(!stderr(&out).contains("warning"), "{} built with warnings:\n{}", dir.display(), stderr(&out));
        checked += 1;
    }
    assert!(checked >= 8, "expected at least 8 examples with expected.txt, found {checked}");
}

#[test]
fn test_blocks_run_as_rust_tests() {
    let dir = root().join("examples/inventory");
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("2 passed"), "{}", stdout(&out));
}

#[test]
fn type_and_lifetime_errors_point_at_the_rim_source() {
    let dir = root().join("tests/fixtures/broken");
    let out = rim(&["build", "--path", path_str(&dir)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("error[E0106]: missing lifetime specifier"), "{err}");
    assert!(err.contains("--> src/main.rim:4:33"), "{err}");
    assert!(err.contains("error[E0308]: mismatched types"), "{err}");
    assert!(err.contains("--> src/main.rim:8:20"), "{err}");
    assert!(err.contains(" 8 |   let count: u32 = \"three\""), "{err}");
}

#[test]
fn borrow_errors_point_at_the_rim_source() {
    let dir = root().join("tests/fixtures/moved");
    let out = rim(&["build", "--path", path_str(&dir)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("error[E0382]: borrow of moved value: `name`"), "{err}");
    assert!(err.contains("--> src/main.rim:10:3"), "{err}");
    assert!(err.contains(" 9 |   let n = consume(name)"), "{err}");
    assert!(err.contains("---- value moved here"), "{err}");
}

#[test]
fn syntax_errors_are_reported_before_rustc_runs() {
    let dir = scratch("syntax");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"bad\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/main.rim"), "fn main()\n  let = 5\n").unwrap();
    let out = rim(&["check", "--path", path_str(&dir)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("expected a pattern"), "{err}");
    assert!(err.contains("--> src/main.rim:2:7"), "{err}");
    assert!(!dir.join("target/rim/target").exists(), "cargo should not have run");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn eject_produces_a_crate_that_builds_without_rustim() {
    let out_dir = scratch("eject").join("inventory_rs");
    let out = rim(&["eject", path_str(&out_dir), "--path", path_str(&root().join("examples/inventory"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(out_dir.join("src/main.rs").is_file());
    assert!(!out_dir.join("src/main.rim").exists());
    let rust = fs::read_to_string(out_dir.join("src/main.rs")).unwrap();
    assert!(rust.contains("struct Inventory<'a>"), "{rust}");
    assert!(rust.contains("// The showcase: a struct with a lifetime"), "comments are kept:\n{rust}");

    // Plain cargo, with no rim involved.
    let run = Command::new("cargo").args(["run", "--quiet"]).current_dir(&out_dir).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    let expected = fs::read_to_string(root().join("examples/inventory/expected.txt")).unwrap();
    assert_eq!(stdout(&run), expected);
    let _ = fs::remove_dir_all(out_dir.parent().unwrap());
}

#[test]
fn fmt_cleans_a_file_without_changing_what_it_does() {
    let dir = scratch("fmt");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"messy\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    let messy = "fn main( )\n        // why\n        let xs=vec( 1,2,3 )\n        println( \"{xs.len( )+1}\" )\n";
    fs::write(dir.join("src/main.rim"), messy).unwrap();

    let check = rim(&["fmt", "--check", "--path", path_str(&dir)]);
    assert!(!check.status.success(), "an unformatted file fails --check");
    assert_eq!(fs::read_to_string(dir.join("src/main.rim")).unwrap(), messy, "--check changes nothing");

    let out = rim(&["fmt", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let clean = "fn main()\n  // why\n  let xs = vec(1, 2, 3)\n  println(\"{xs.len( )+1}\")\n";
    assert_eq!(fs::read_to_string(dir.join("src/main.rim")).unwrap(), clean);
    assert!(rim(&["fmt", "--check", "--path", path_str(&dir)]).status.success());

    let run = rim(&["run", "--path", path_str(&dir)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "4\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn new_creates_a_project_that_runs() {
    let dir = scratch("new");
    let made = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", "demo"]).current_dir(&dir).output().unwrap();
    assert!(made.status.success(), "{}", stderr(&made));
    let out = rim(&["run", "--path", path_str(&dir.join("demo"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "Hello from Rustim!\n");

    let made = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", "demo_lib", "--lib"]).current_dir(&dir).output().unwrap();
    assert!(made.status.success(), "{}", stderr(&made));
    let out = rim(&["test", "--path", path_str(&dir.join("demo_lib"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("1 passed"), "{}", stdout(&out));
    let _ = fs::remove_dir_all(&dir);
}
