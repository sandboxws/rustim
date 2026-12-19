//! End-to-end tests: run the real `rim` binary on real projects.
//!
//! These call cargo and rustc, so they are slower than the unit tests. The
//! `json` and `showcase` examples download crates the first time they are
//! built.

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

fn rim_with_cache(cache: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_rim"))
        .args(args)
        .env("NO_COLOR", "1")
        .env("RIM_CACHE_DIR", cache)
        .output()
        .expect("rim runs")
}

#[test]
fn a_single_file_runs_without_a_project() {
    let dir = scratch("script");
    let cache = dir.join("cache");
    let file = dir.join("hello.rim");
    fs::write(
        &file,
        "use std.env\n\nfn double(n: i32) -> i32 = n * 2\n\nlet who = env.args().nth(1).unwrap_or(\"world\".to_string())\nprintln(\"hello, {who}\")\nlet n = \"21\".parse[i32]()?\nprintln(\"{double(n)}\")\n",
    )
    .unwrap();
    let out = rim_with_cache(&cache, &["run", path_str(&file), "--", "there"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hello, there\n42\n");
    assert_eq!(stderr(&out), "", "a clean run prints nothing of its own");

    // A type error is reported against the .rim file.
    fs::write(&file, "let n: i32 = \"x\"\nprintln(\"{n}\")\n").unwrap();
    let out = rim_with_cache(&cache, &["run", path_str(&file)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("mismatched types"), "{err}");
    assert!(err.contains("hello.rim:1:14"), "{err}");

    // Statements and `fn main` together are a mistake.
    fs::write(&file, "fn main()\n  println(\"a\")\n\nprintln(\"b\")\n").unwrap();
    let out = rim_with_cache(&cache, &["run", path_str(&file)]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("cannot also define `fn main`"), "{}", stderr(&out));

    // A file with only items and `fn main` runs as it is.
    fs::write(&file, "fn main()\n  println(\"plain\")\n").unwrap();
    let out = rim_with_cache(&cache, &["run", path_str(&file)]);
    assert_eq!(stdout(&out), "plain\n", "{}", stderr(&out));

    // A name that cargo keeps for a directory of its own is a file's name
    // like any other.
    for name in ["build", "deps"] {
        let file = dir.join(format!("{name}.rim"));
        fs::write(&file, format!("println(\"{name}\")\n")).unwrap();
        let out = rim_with_cache(&cache, &["run", path_str(&file)]);
        assert_eq!(stdout(&out), format!("{name}\n"), "{}", stderr(&out));
    }
    let _ = fs::remove_dir_all(&dir);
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
    assert!(checked >= 10, "expected at least 10 examples with expected.txt, found {checked}");
}

#[test]
fn test_blocks_run_as_rust_tests() {
    let dir = root().join("examples/inventory");
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("2 passed"), "{}", stdout(&out));
}

/// The tests of the `dsa` example, a library whose `trees` module has
/// seven modules of its own, run without a failure or a warning.
#[test]
fn the_tests_of_a_library_example_pass() {
    let dir = root().join("examples/dsa");
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("106 passed; 0 failed"), "{}", stdout(&out));
    assert!(!stderr(&out).contains("warning"), "{}", stderr(&out));

    // `--path` is rim's, also after an option of cargo's.
    let joined = format!("--path={}", path_str(&dir));
    for path in [vec!["--path", path_str(&dir)], vec![joined.as_str()]] {
        let mut args = vec!["test", "--lib"];
        args.extend(path);
        let out = Command::new(env!("CARGO_BIN_EXE_rim")).args(&args).current_dir(std::env::temp_dir()).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        assert!(stdout(&out).contains("106 passed; 0 failed"), "{args:?}: {}", stdout(&out));
    }
}

/// `rim test` takes what `cargo test` takes: a test name, cargo's options
/// before `--`, and the test runner's after it.
#[test]
fn rim_test_takes_the_arguments_of_cargo_test() {
    let dir = root().join("examples/dsa");
    let ran = |args: &[&str]| {
        let mut all = vec!["test", "--path", path_str(&dir)];
        all.extend(args);
        let out = rim(&all);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
        stdout(&out)
    };
    for args in [&["max_depth"][..], &["--", "max_depth"], &["--lib", "max_depth", "--", "--exact", "trees::practice_dfs::rim_tests::max_depth_counts_the_nodes_of_the_longest_path"]] {
        assert!(ran(args).contains("1 passed; 0 failed; 0 ignored; 0 measured; 105 filtered out"), "{args:?}");
    }
    // The runner's arguments after an option of cargo's filter nothing out.
    let out = ran(&["--lib", "--", "--nocapture"]);
    assert!(out.contains("106 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out"), "{out}");
    let out = ran(&["--lib", "--", "--list"]);
    assert_eq!(out.matches(": test\n").count(), 106, "{out}");
    assert!(!ran(&["--no-run"]).contains("passed"));
    let out = rim(&["test", "--path", path_str(&dir), "--no-such-option"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--no-such-option"), "{}", stderr(&out));
}

/// `rim test FILE.rim:LINE` runs the test written over that line, and
/// `rim test FILE.rim` the tests written in the file: in the file's
/// package, from wherever it is run. An editor that knows where a test is,
/// and not its name, runs it so.
#[test]
fn rim_test_runs_the_tests_written_at_a_place() {
    let ran = |cwd: &Path, place: String| {
        let out = Command::new(env!("CARGO_BIN_EXE_rim")).args(["test", &place]).env("NO_COLOR", "1").current_dir(cwd).output().unwrap();
        (out.status.success(), stdout(&out), stderr(&out))
    };
    let elsewhere = std::env::temp_dir();
    let dsu = root().join("examples/dsa/src/dsu.rim");
    let text = fs::read_to_string(&dsu).unwrap();
    let header = text.lines().position(|l| l == "test \"an empty DSU has no groups\"").unwrap() + 1;
    // The header, and a line of the body.
    for line in [header, header + 1] {
        let (ok, out, err) = ran(&elsewhere, format!("{}:{line}", path_str(&dsu)));
        assert!(ok, "{err}");
        assert!(out.contains("1 passed; 0 failed; 0 ignored; 0 measured; 105 filtered out"), "line {line}: {out}");
    }
    let (ok, out, err) = ran(&elsewhere, path_str(&dsu).to_string());
    assert!(ok, "{err}");
    assert!(out.contains("3 passed; 0 failed; 0 ignored; 0 measured; 103 filtered out"), "{out}");
    let (ok, out, err) = ran(&root().join("examples/dsa"), "src/dsu.rim:1".into());
    assert!(!ok, "{out}");
    assert!(err.contains("no test is written at src/dsu.rim:1"), "{err}");
    // As Zed's task runs it: in the file's directory, by the file's name.
    let (ok, out, err) = ran(&root().join("examples/dsa/src"), format!("dsu.rim:{header}"));
    assert!(ok, "{err}");
    assert!(out.contains("1 passed; 0 failed; 0 ignored; 0 measured; 105 filtered out"), "{out}");

    // From the root of a workspace, only the tests of the file's package.
    let workspace = root().join("examples/workspace");
    let (ok, out, err) = ran(&workspace, "crates/shapes/src/lib.rim".into());
    assert!(ok, "{err}");
    assert!(out.contains("2 passed") && !out.contains("1 passed"), "{out}");
}

/// The programs of the `showcase` example, each with its source: one per
/// `src/bin/<name>.rim`, or `src/bin/<name>/main.rim` for one with modules.
fn showcase_programs() -> Vec<(String, PathBuf)> {
    let bin = root().join("examples/showcase/src/bin");
    let mut programs: Vec<(String, PathBuf)> = fs::read_dir(&bin)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_string();
            if path.is_dir() {
                Some((name, path.join("main.rim")))
            } else {
                (path.extension()? == "rim").then_some((name, path))
            }
        })
        .collect();
    programs.sort();
    programs
}

/// Each program of the `showcase` example prints what its file in
/// `expected/` says, and builds without a warning; its `test` blocks pass.
/// The checks run one after another because they build the same package.
#[test]
fn the_showcase_programs_print_the_expected_output() {
    let dir = root().join("examples/showcase");
    let programs = showcase_programs();
    assert!(programs.len() >= 16, "found {programs:?}");
    for (name, _) in &programs {
        let out = rim(&["run", "--path", path_str(&dir), "--bin", name]);
        assert!(out.status.success(), "{name} failed:\n{}", stderr(&out));
        assert!(!stderr(&out).contains("warning"), "{name} built with warnings:\n{}", stderr(&out));
        let expected = dir.join("expected").join(format!("{name}.txt"));
        let expected = fs::read_to_string(&expected).unwrap_or_else(|_| panic!("{} is missing", expected.display()));
        assert_eq!(stdout(&out), expected, "output of {name}");
    }
    let outputs = fs::read_dir(dir.join("expected")).unwrap().count();
    assert_eq!(outputs, programs.len(), "a file in expected/ has no program");

    let out = rim(&["test", "--path", path_str(&dir), "--bin", "testing"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("5 passed; 0 failed"), "{}", stdout(&out));
}

/// `examples/showcase/rust` holds the Rust that `rim emit` writes for each
/// program, to be shown next to it. Without rustfmt the output has no
/// comments and cannot match, so there is nothing to compare.
#[test]
fn the_rust_next_to_the_showcase_is_what_rim_emit_writes() {
    let rustfmt = Command::new("rustfmt").arg("--version").output();
    if !rustfmt.is_ok_and(|out| out.status.success()) {
        eprintln!("rustfmt is not installed: the Rust of the showcase is not compared");
        return;
    }
    let rust = root().join("examples/showcase/rust");
    let programs = showcase_programs();
    for (name, source) in &programs {
        let out = rim(&["emit", path_str(source)]);
        assert!(out.status.success(), "{name}: {}", stderr(&out));
        let expected = fs::read_to_string(rust.join(format!("{name}.rs"))).unwrap_or_default();
        assert!(stdout(&out) == expected, "rust/{name}.rs is not what `rim emit` writes; see examples/showcase/README.md");
    }
    assert_eq!(fs::read_dir(&rust).unwrap().count(), programs.len(), "a file in rust/ has no program");
}

/// The programs in `examples/showcase/broken` do not build, and the errors
/// are the ones their screenshots show: at the `.rim` line, in Rustim.
#[test]
fn the_broken_showcase_programs_fail_as_shown() {
    let dir = scratch("broken");
    let cache = dir.join("cache");
    let broken = root().join("examples/showcase/broken");
    for (file, wanted) in [
        ("moved.rim", ["error[E0382]: borrow of moved value: `name`", "moved.rim:11:20"]),
        ("mismatch.rim", ["expected `u16?`, found `u16 ! ParseIntError`", "mismatch.rim:8:3"]),
    ] {
        let out = rim_with_cache(&cache, &["run", path_str(&broken.join(file))]);
        assert!(!out.status.success(), "{file} built");
        for text in wanted {
            assert!(stderr(&out).contains(text), "{file}: no `{text}` in\n{}", stderr(&out));
        }
    }
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_panic_is_reported_at_the_rim_line() {
    let dir = root().join("tests/fixtures/panics");
    let run = |backtrace: &str| {
        Command::new(env!("CARGO_BIN_EXE_rim"))
            .args(["run", "--path", path_str(&dir)])
            .env("NO_COLOR", "1")
            .env("RUST_BACKTRACE", backtrace)
            .output()
            .expect("rim runs")
    };
    let out = run("0");
    assert_eq!(out.status.code(), Some(101), "{}", stderr(&out));
    let err = stderr(&out);
    // What the program wrote before it panicked is passed on as it is.
    assert!(err.contains("picking: \n"), "{err}");
    assert!(err.contains("panicked at src/main.rim:7:3:\nindex out of bounds"), "{err}");
    assert!(!err.contains("main.rs"), "{err}");

    // A backtrace names the same lines, for the caller too. Built with
    // MSVC, it names a line and no column.
    let at = |line: u32, column: u32| {
        if cfg!(target_env = "msvc") { format!("  at src/main.rim:{line}\n") } else { format!("  at src/main.rim:{line}:{column}\n") }
    };
    let err = stderr(&run("1"));
    assert!(err.contains("panics::pick\n"), "{err}");
    assert!(err.contains(&at(7, 3)), "{err}");
    assert!(err.contains(&at(12, 17)), "{err}");
    assert!(!err.contains("main.rs"), "{err}");
}

#[test]
fn a_failing_test_is_reported_at_the_rim_line() {
    let dir = root().join("tests/fixtures/panics");
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert_eq!(out.status.code(), Some(101), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("panicked at src/main.rim:15:3:\nassertion `left == right` failed"), "{text}");
    assert!(text.contains("test result: FAILED. 0 passed; 1 failed"), "{text}");
    assert!(!text.contains("main.rs"), "{text}");
}

#[test]
fn clippy_speaks_rustim_and_leaves_generated_code_alone() {
    let dir = root().join("tests/fixtures/lints");
    let out = rim(&["clippy", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    assert!(err.contains("warning[clippy::redundant_static_lifetimes]"), "{err}");
    assert!(err.contains("--> src/main.rim:4:17"), "{err}");
    assert!(err.contains("`@warn(clippy::redundant_static_lifetimes)` on by default"), "{err}");
    // The `into_iter` of a comprehension is written so that no lint fires.
    assert_eq!(err.matches("warning[").count(), 1, "{err}");

    // Arguments after `--` are Clippy's.
    let out = rim(&["clippy", "--path", path_str(&dir), "--", "-D", "warnings"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("error[clippy::redundant_static_lifetimes]"), "{}", stderr(&out));
}

/// Rustim's own lints come before Clippy's, at the level the package sets.
#[test]
fn clippy_runs_rustims_own_lints_first() {
    let dir = scratch("own-lints");
    copy_dir(&root().join("tests/fixtures/lints"), &dir);
    let main = dir.join("src/main.rim");
    let dense: String = (0..21).map(|i| format!("  let _x{i} = {i}\n")).collect();
    fs::write(&main, format!("{}\n@allow(dead_code)\nfn dense()\n{dense}", fs::read_to_string(&main).unwrap())).unwrap();

    let out = rim(&["clippy", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let err = stderr(&out);
    let ours = err.find("warning[dense_body]: this function runs 21 lines without a blank line");
    assert!(err.contains("--> src/main.rim:16:1"), "{err}");
    assert!(err.contains("note: on by default; `dense_body = \"allow\"` in `[package.metadata.rustim.lints]` turns it off"), "{err}");
    let clippys = err.find("warning[clippy::redundant_static_lifetimes]");
    assert!(ours.is_some() && clippys.is_some() && ours < clippys, "{err}");

    let manifest = dir.join("Cargo.toml");
    let manifest_text = fs::read_to_string(&manifest).unwrap();
    let set = |line: &str| {
        fs::write(&manifest, format!("{manifest_text}\n[package.metadata.rustim.lints]\n{line}\n")).unwrap();
        rim(&["clippy", "--path", path_str(&dir)])
    };
    let out = set("dense_body = \"deny\"");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("error[dense_body]: this function runs 21 lines"), "{}", stderr(&out));
    assert!(stderr(&out).contains("`dense_body = \"deny\"` is set in `[package.metadata.rustim.lints]`"), "{}", stderr(&out));
    let out = set("dense_body = \"allow\"");
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("dense_body"), "{}", stderr(&out));
    let out = set("dense_body = \"loud\"");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("the level of `dense_body` is \"allow\", \"warn\" or \"deny\""), "{}", stderr(&out));
    let out = set("dense_bodies = \"allow\"");
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Rustim has no lint `dense_bodies`; it has `dense_body`"), "{}", stderr(&out));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn doc_and_bench_run_on_the_project() {
    let dir = scratch("doc");
    copy_dir(&root().join("examples/inventory"), &dir);
    let _ = fs::remove_dir_all(dir.join("target"));
    let out = rim(&["doc", "--no-deps", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(dir.join("target/rim/target/doc/inventory/index.html").is_file(), "{}", stderr(&out));

    // Tests are benchmarks that are not measured: cargo lists them as ignored.
    let out = rim(&["bench", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("2 ignored"), "{}", stdout(&out));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn any_cargo_command_runs_on_the_project() {
    let dir = scratch("cargo");
    let run = |at: &Path, args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_rim"))
            .args(args)
            .current_dir(at)
            .env("NO_COLOR", "1")
            .env("CARGO_NET_OFFLINE", "true")
            .output()
            .expect("rim runs")
    };
    assert!(run(&dir, &["new", "app"]).status.success());
    fs::create_dir_all(dir.join("plain/src")).unwrap();
    fs::write(dir.join("plain/Cargo.toml"), "[package]\nname = \"plain\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("plain/src/lib.rs"), "pub fn three() -> i64 {\n    3\n}\n").unwrap();
    let app = dir.join("app");

    // A command that only reads.
    let out = run(&app, &["cargo", "tree"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).starts_with("app v0.1.0"), "{}", stdout(&out));

    // `cargo add` writes to the manifest of the project, with the path as
    // it is from there.
    let out = run(&app, &["cargo", "add", "--path", "../plain"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "Updated Cargo.toml\n");
    let manifest = fs::read_to_string(app.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("[dependencies]\nplain = { version = \"0.1.0\", path = \"../plain\" }\n"), "{manifest}");
    fs::write(app.join("src/main.rim"), "fn main()\n  println(\"{}\", plain.three())\n").unwrap();
    let out = run(&app, &["run"]);
    assert_eq!(stdout(&out), "3\n", "{}", stderr(&out));

    // A command that compiles reports errors as `rim build` does.
    fs::write(app.join("src/main.rim"), "fn main()\n  let n: u8 = plain.three()\n").unwrap();
    let out = run(&app, &["cargo", "check"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("--> src/main.rim:2:15"), "{}", stderr(&out));

    let out = run(&app, &["cargo", "remove", "plain"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let manifest = fs::read_to_string(app.join("Cargo.toml")).unwrap();
    assert!(!manifest.contains("plain"), "{manifest}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn a_package_is_published_as_plain_rust() {
    let dir = scratch("publish");
    let made = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", "shared", "--lib"]).current_dir(&dir).output().unwrap();
    assert!(made.status.success(), "{}", stderr(&made));
    let lib = dir.join("shared");
    // `package` is `publish` without the sending, so it needs no network.
    let out = rim(&["cargo", "--path", path_str(&lib), "package", "--offline"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(lib.join("target/rim-publish/target/package/shared-0.1.0.crate").is_file(), "{}", stderr(&out));
    // What was packaged, and built to check it, is Rust alone.
    let packaged = lib.join("target/rim-publish/target/package/shared-0.1.0");
    let rust = fs::read_to_string(packaged.join("src/lib.rs")).unwrap();
    assert!(rust.starts_with("pub fn add(a: i64, b: i64) -> i64 {\n    a + b\n}\n"), "{rust}");
    assert!(!packaged.join("src/lib.rim").exists());
    let _ = fs::remove_dir_all(&dir);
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
fn rustc_messages_are_shown_in_rustim_spelling() {
    let dir = root().join("tests/fixtures/spelling");
    let out = rim(&["check", "--path", path_str(&dir)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    for expected in [
        // Types: `Option<u8>` and `Result<i32, ParseIntError>`.
        "expected `u8?`, found `i32 ! ParseIntError`",
        // The two lines of a note stay lined up.
        "   = note: expected enum `u8?`\n              found enum `i32 ! ParseIntError`",
        // Paths, patterns and match arms.
        "pattern `&Shape.Circle { .. }` not covered",
        "rustc suggests: `&Shape.Circle { .. } -> todo()`",
        // Lifetimes, and a bound written with them.
        "return data with lifetime `a` but it is returning data with lifetime `b`",
        "consider adding the following bound: `b: a`",
        // Receivers and one-line functions.
        "implement the missing item: `fn grow(mut self, _: f64) = todo()`",
        "rustc suggests: `self`",
        // Attributes, generics and macros.
        "`@warn(unused_variables)` (part of `@warn(unused)`) on by default",
        // A closure is named by where it is in the .rim file.
        "found closure `{closure@src/main.rim:28:11: 28:28}`",
    ] {
        assert!(err.contains(expected), "missing {expected:?} in:\n{err}");
    }
    for rust in ["Option<", "Result<", "::", "'a", "#[", "todo!", "&mut self", "main.rs"] {
        let line = err.lines().find(|l| l.contains(rust) && !l.contains("rustc --explain"));
        assert!(line.is_none(), "Rust spelling {rust:?} is left in: {}", line.unwrap_or(""));
    }
}

#[test]
fn borrow_errors_point_at_the_rim_source() {
    let dir = root().join("tests/fixtures/moved");
    let out = rim(&["build", "--path", path_str(&dir)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("error[E0382]: borrow of moved value: `name`"), "{err}");
    // The name inside the interpolated string, not just the statement.
    assert!(err.contains("--> src/main.rim:10:17"), "{err}");
    assert!(err.contains("^^^^ value borrowed here after move"), "{err}");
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
    assert!(err.contains("error[RIM0001]: expected a pattern"), "{err}");
    assert!(err.contains("--> src/main.rim:2:7"), "{err}");
    assert!(err.contains("`rim explain RIM0001` says more"), "{err}");
    assert!(!dir.join("target/rim/target").exists(), "cargo should not have run");
    let _ = fs::remove_dir_all(&dir);
}

/// Every code of Rustim's own has a page, and rustc explains its own.
#[test]
fn explain_prints_the_page_of_a_code() {
    let out = rim(&["explain", "rim0007"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let page = stdout(&out);
    assert!(page.starts_with("# RIM0007: a line that continues across the end of a block\n"), "{page}");
    assert!(page.contains("## Wrong") && page.contains("## Right"), "{page}");

    let out = rim(&["explain", "E0382"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("moved"), "{}", stdout(&out));

    let out = rim(&["explain", "nonsense"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("`nonsense` is not an error code: Rustim's are RIM0001 to RIM0020"), "{}", stderr(&out));
}

/// A program nested past the limit is an error like any other, in a build
/// of `rim` without optimization too, and not the end of the process.
#[test]
fn nesting_past_the_limit_is_an_error_and_not_a_crash() {
    let dir = scratch("deep");
    let file = dir.join("deep.rim");
    fs::write(&file, format!("fn f() -> i32\n  {}1{}\n", "(".repeat(20_000), ")".repeat(20_000))).unwrap();
    for args in [vec!["emit", path_str(&file)], vec!["fmt", "--check", path_str(&file)]] {
        let out = rim(&args);
        assert!(out.status.code().is_some(), "{args:?} was ended by a signal: {}", stderr(&out));
    }
    let out = rim(&["emit", path_str(&file)]);
    assert!(stderr(&out).contains("error[RIM0019]: this is nested too deeply"), "{}", stderr(&out));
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

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (path, dest) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            if entry.file_name() != "target" {
                copy_dir(&path, &dest);
            }
        } else {
            fs::copy(&path, &dest).unwrap();
        }
    }
}

#[test]
fn a_workspace_builds_from_its_root_and_from_a_member() {
    let dir = root().join("examples/workspace");
    let expected = fs::read_to_string(dir.join("expected.txt")).unwrap();

    // From a member: only that package and what it depends on.
    let out = rim(&["run", "--path", path_str(&dir.join("crates/app"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), expected);

    // Tests of every member, Rustim and plain Rust alike.
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains("2 passed"), "the tests of `shapes` ran:\n{text}");
    assert_eq!(text.matches("1 passed").count(), 2, "the tests of `app` and `legacy` ran:\n{text}");

    // One package, chosen by name.
    let out = rim(&["test", "--path", path_str(&dir), "-p", "shapes"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("2 passed") && !stdout(&out).contains("1 passed"), "{}", stdout(&out));

    // A library has nothing to run.
    let out = rim(&["run", "--path", path_str(&dir.join("crates/shapes"))]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("no program to run"), "{}", stderr(&out));
}

#[test]
fn errors_in_a_workspace_member_name_its_file() {
    let dir = scratch("ws-broken");
    copy_dir(&root().join("examples/workspace"), &dir);
    let lib = dir.join("crates/shapes/src/lib.rim");
    let mut source = fs::read_to_string(&lib).unwrap();
    let line = source.lines().count() + 5;
    source.push_str("\npub fn bad() -> usize\n  let s = String.new()\n  drop(s)\n  s.len()\n");
    fs::write(&lib, source).unwrap();

    let out = rim(&["build", "--path", path_str(&dir.join("crates/app"))]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("borrow of moved value"), "{err}");
    assert!(err.contains(&format!("--> crates/shapes/src/lib.rim:{line}:3")), "{err}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn eject_writes_a_whole_workspace() {
    let out_dir = scratch("eject-ws").join("out");
    let out = rim(&["eject", path_str(&out_dir), "--path", path_str(&root().join("examples/workspace/crates/app"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("workspace of 3 packages"), "{}", stdout(&out));
    assert!(out_dir.join("crates/shapes/src/lib.rs").is_file());
    assert!(out_dir.join("crates/legacy/src/lib.rs").is_file());
    assert!(out_dir.join("crates/app/data/heading.txt").is_file(), "other files are copied");
    assert!(!out_dir.join("crates/app/src/main.rim").exists());

    let run = Command::new("cargo").args(["run", "--quiet"]).current_dir(&out_dir).output().unwrap();
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), fs::read_to_string(root().join("examples/workspace/expected.txt")).unwrap());
    let _ = fs::remove_dir_all(out_dir.parent().unwrap());
}

#[test]
fn a_rustim_package_can_be_a_path_dependency() {
    let dir = root().join("tests/fixtures/path_dep/app");
    let out = rim(&["run", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "IT WORKS!\n");

    // An error in the dependency is reported against its own .rim file.
    let scratch_dir = scratch("path-dep");
    copy_dir(&root().join("tests/fixtures/path_dep"), &scratch_dir);
    fs::write(scratch_dir.join("util/src/lib.rim"), "pub fn shout(text: &str) -> String = text.len()\n").unwrap();
    let out = rim(&["build", "--path", path_str(&scratch_dir.join("app"))]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("mismatched types"), "{err}");
    assert!(err.contains("--> ../util/src/lib.rim:1:38"), "{err}");
    let _ = fs::remove_dir_all(&scratch_dir);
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

    // `--check` names the first line it would change, and the rule about
    // blank lines that changes it, if one does.
    let spaced = dir.join("spaced.rim");
    fs::write(&spaced, "fn main()\n  for x in [1]\n    println(\"{x}\")\n  println(\"done\")\n").unwrap();
    let check = rim(&["fmt", "--check", path_str(&spaced)]);
    assert!(!check.status.success());
    assert!(
        stdout(&check).contains("spaced.rim:4: a blank line goes after a statement of several lines"),
        "{}",
        stdout(&check)
    );
    fs::remove_file(&spaced).unwrap();

    // Only `.rim` files are formatted, also among files named one by one,
    // as a shell glob names them.
    let rust = "fn f() {\n        let x = 1;\n}\n";
    fs::write(dir.join("src/other.rs"), rust).unwrap();
    let named = rim(&["fmt", path_str(&dir.join("src/other.rs")), path_str(&dir.join("src/main.rim"))]);
    assert!(named.status.success(), "{}", stderr(&named));
    assert!(stderr(&named).contains("not a .rim file"), "{}", stderr(&named));
    assert_eq!(fs::read_to_string(dir.join("src/other.rs")).unwrap(), rust);
    fs::remove_file(dir.join("src/other.rs")).unwrap();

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

/// A package says which edition of the language it is written in, so that
/// a later `rim` can read it as it was meant. An edition this `rim` does
/// not know is an error before anything is compiled, and what is ejected
/// has no mention of Rustim left.
#[test]
fn a_build_script_runs_while_it_is_there() {
    let dir = scratch("build-script");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"built\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/main.rim"), "fn main()\n  println(\"{}\", option_env!(\"FROM\").unwrap_or(\"none\"))\n").unwrap();
    fs::write(dir.join("build.rim"), "fn main()\n  println(\"cargo:rustc-env=FROM=build.rim\")\n").unwrap();
    let run = rim(&["run", "--path", path_str(&dir)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "build.rim\n");

    // Once it is deleted, the copy made of it does not run either.
    fs::remove_file(dir.join("build.rim")).unwrap();
    let run = rim(&["run", "--path", path_str(&dir)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "none\n");
}

#[test]
fn a_package_names_its_edition_of_the_language() {
    let dir = scratch("edition");
    let made = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", "demo"]).current_dir(&dir).output().unwrap();
    assert!(made.status.success(), "{}", stderr(&made));
    let demo = dir.join("demo");
    let manifest = fs::read_to_string(demo.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("[package.metadata.rustim]\nedition = \"1\"\n"), "{manifest}");

    let out = rim(&["eject", "--path", path_str(&demo), path_str(&dir.join("plain"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    let plain = fs::read_to_string(dir.join("plain/Cargo.toml")).unwrap();
    assert!(!plain.contains("rustim") && !plain.contains("metadata"), "{plain}");
    assert!(plain.contains("[dependencies]"), "{plain}");

    fs::write(demo.join("Cargo.toml"), manifest.replace("edition = \"1\"", "edition = \"2\"")).unwrap();
    let out = rim(&["check", "--path", path_str(&demo)]);
    assert!(!out.status.success());
    let err = stderr(&out);
    assert!(err.contains("is written in edition 2 of Rustim"), "{err}");
    assert!(err.contains("this rim reads edition 1"), "{err}");

    // Nothing is read by the rules of edition 1 first: no syntax error is
    // reported, and `rim fmt` rewrites nothing.
    let main = demo.join("src/main.rim");
    fs::write(&main, "fn  main()\n  let x = (\n").unwrap();
    let out = rim(&["check", "--path", path_str(&demo)]);
    assert!(!stderr(&out).contains("main.rim"), "{}", stderr(&out));
    for args in [vec!["fmt", "--path", path_str(&demo)], vec!["fmt", path_str(&main)]] {
        let out = rim(&args);
        assert!(!out.status.success(), "{args:?}");
        assert!(stderr(&out).contains("is written in edition 2 of Rustim"), "{args:?}: {}", stderr(&out));
    }
    assert_eq!(fs::read_to_string(&main).unwrap(), "fn  main()\n  let x = (\n");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_turns_a_rust_package_into_a_rustim_one_that_still_passes_its_tests() {
    let dir = scratch("import").join("tally");
    let out = rim(&["import", path_str(&root().join("tests/fixtures/import")), "--out", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let report = stdout(&out);
    for line in [
        "imported src/lib.rim",
        "  line 61: kept as Rust: an inner attribute inside an item",
        "imported src/main.rim",
        "imported tests/counts.rim",
        "3 file(s), 22 item(s): 21 written as Rustim, 1 kept in `rust` blocks, 0 file(s) left as Rust",
    ] {
        assert!(report.contains(line), "missing {line:?} in:\n{report}");
    }

    // The Rust is gone from the copy, and still there in the original.
    for file in ["src/lib", "src/main", "tests/counts"] {
        assert!(dir.join(file).with_extension("rim").is_file(), "{file}.rim");
        assert!(!dir.join(file).with_extension("rs").exists(), "{file}.rs");
        assert!(root().join("tests/fixtures/import").join(file).with_extension("rs").is_file());
    }
    let lib = fs::read_to_string(dir.join("src/lib.rim")).unwrap();
    for text in [
        "  pub fn add(mut self, word: &str) -> usize ! TallyError\n",
        "  pub fn count(self, word: &str) -> usize? = self.counts.get(word).copied()\n",
        "  // Words shorter than this are skipped.\n",
        // The one method with no Rustim spelling, as it was written.
        "  rust\n    pub fn swap(&mut self, other: &mut Tally) {\n        #![allow(clippy::swap_with_temporary)]\n        ::std::mem::swap(self, other);\n    }\n",
    ] {
        assert!(lib.contains(text), "missing {text:?} in:\n{lib}");
    }

    let run = rim(&["run", "--path", path_str(&dir)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "the: 3\nand: 2\ntotal: 10\none fox\n");
    let test = rim(&["test", "--path", path_str(&dir)]);
    assert!(test.status.success(), "{}{}", stdout(&test), stderr(&test));
    assert!(stdout(&test).contains("test result: ok. 2 passed"), "{}", stdout(&test));

    // An import never writes over something.
    let again = rim(&["import", path_str(&root().join("tests/fixtures/import")), "--out", path_str(&dir)]);
    assert!(!again.status.success());
    assert!(stderr(&again).contains("already exists"), "{}", stderr(&again));
    let nowhere = rim(&["import", path_str(&root().join("tests/fixtures/import"))]);
    assert!(stderr(&nowhere).contains("needs `--out <dir>`"), "{}", stderr(&nowhere));

    // Nor copies a package into itself.
    let package = scratch("import-inside").join("tally");
    let _ = fs::create_dir_all(&package);
    for file in ["Cargo.toml", "src/lib.rs"] {
        fs::create_dir_all(package.join(file).parent().unwrap()).unwrap();
        fs::copy(root().join("tests/fixtures/import").join(file), package.join(file)).unwrap();
    }
    let inside = rim(&["import", path_str(&package), "--out", path_str(&package.join("rim"))]);
    assert!(!inside.status.success());
    assert!(stderr(&inside).contains("is inside the package"), "{}", stderr(&inside));
    assert!(!package.join("rim").exists());
}

/// A target outside `src`, `tests`, `examples` and `benches` stays Rust,
/// and the import says so.
#[test]
fn import_names_a_target_it_leaves_as_rust() {
    let dir = scratch("import-rooted");
    let package = dir.join("rooted");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(
        package.join("Cargo.toml"),
        "[package]\nname = \"rooted\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[lib]\npath = \"lib.rs\"\n",
    )
    .unwrap();
    fs::write(package.join("lib.rs"), "pub fn double(n: u8) -> u8 {\n    n * 2\n}\n").unwrap();
    fs::write(package.join("src/main.rs"), "fn main() {\n    println!(\"{}\", rooted::double(21));\n}\n").unwrap();
    let out_dir = dir.join("rooted_rim");
    let out = rim(&["import", path_str(&package), "--out", path_str(&out_dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let report = stdout(&out);
    assert!(report.contains("imported src/main.rim"), "{report}");
    assert!(report.contains("left as Rust lib.rs: outside `src`, `tests`, `examples` and `benches`"), "{report}");
    assert!(report.contains("2 file(s), 1 item(s): 1 written as Rustim, 0 kept in `rust` blocks, 1 file(s) left as Rust"), "{report}");
    assert!(out_dir.join("lib.rs").is_file());
    let run = rim(&["run", "--path", path_str(&out_dir)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "42\n");

    // With nothing else, nothing is imported: a failure.
    fs::remove_file(package.join("src/main.rs")).unwrap();
    let out = rim(&["import", path_str(&package), "--out", path_str(&dir.join("lib_only"))]);
    assert!(!out.status.success());
    assert!(stdout(&out).contains("1 file(s), 0 item(s)"), "{}", stdout(&out));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn import_writes_one_file_next_to_the_rust() {
    let dir = scratch("import-file");
    let rust = dir.join("shapes.rs");
    fs::write(&rust, "pub fn area(w: f64, h: f64) -> f64 {\n    w * h\n}\n").unwrap();
    let out = rim(&["import", path_str(&rust)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(fs::read_to_string(dir.join("shapes.rim")).unwrap(), "pub fn area(w: f64, h: f64) -> f64 = w * h\n");
    assert!(rust.is_file());

    // A `.rim` that is there, maybe written by hand, is not written over.
    fs::write(dir.join("shapes.rim"), "// mine\n").unwrap();
    let again = rim(&["import", path_str(&rust)]);
    assert!(!again.status.success());
    assert!(stderr(&again).contains("already exists"), "{}", stderr(&again));
    assert_eq!(fs::read_to_string(dir.join("shapes.rim")).unwrap(), "// mine\n");

    // Rust that does not parse is reported and nothing is written.
    let broken = dir.join("broken.rs");
    fs::write(&broken, "fn broken( {\n").unwrap();
    let out = rim(&["import", path_str(&broken)]);
    assert!(stdout(&out).contains("left as Rust"), "{}{}", stdout(&out), stderr(&out));
    assert!(!dir.join("broken.rim").exists());
}

/// A reader that stops early closes the pipe: the rest of the output is
/// dropped, without a panic.
#[test]
fn rim_emit_into_a_closed_pipe_says_nothing() {
    let dir = scratch("closed-pipe");
    let file = dir.join("many.rim");
    // More Rust than a pipe holds, so that a write meets the closed end.
    fs::write(&file, (0..5000).map(|i| format!("pub fn f{i}() -> u32 = {i}\n")).collect::<String>()).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rim"))
        .args(["emit", "--raw", path_str(&file)])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{:?}: {}", out.status, stderr(&out));
    assert_eq!(stderr(&out), "");
}

/// prettyplease panics on what it does not know, and `rim emit` then
/// prints the Rust as it is: the panic, caught, is not printed either.
#[test]
fn a_caught_panic_in_the_formatter_is_not_printed() {
    let dir = scratch("quiet-panic");
    let file = dir.join("statics.rim");
    fs::write(&file, "unsafe extern \"C\"\n  safe static ANSWER: i32\n").unwrap();
    // Without rustfmt, which knows `safe static`, prettyplease is used.
    let empty = dir.join("no-tools");
    fs::create_dir_all(&empty).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_rim")).args(["emit", path_str(&file)]).env("PATH", &empty).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).contains("safe static ANSWER: i32;"), "{}", stdout(&out));
    assert_eq!(stderr(&out), "");
}

/// A warning in a library with tests is built twice by cargo, once for the
/// library and once for its tests, and shown again by the run of the tests:
/// rim shows it once, in Rustim spelling.
#[test]
fn rim_test_shows_a_warning_once() {
    let dir = scratch("warning-once");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"warns\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/lib.rim"), "pub fn add(a: u8, b: u8) -> u8\n  let unused = 5\n  a + b\n\ntest \"adds\"\n  assert_eq(add(1, 2), 3)\n").unwrap();
    for command in ["test", "bench"] {
        let out = rim(&[command, "--path", path_str(&dir)]);
        let all = format!("{}{}", stdout(&out), stderr(&out));
        assert!(out.status.success(), "{command}: {all}");
        assert_eq!(all.matches("unused variable: `unused`").count(), 1, "{command}: {all}");
        assert!(all.contains("src/lib.rim:2:7"), "{command}: {all}");
        assert!(!all.contains("let unused = 5;"), "{command}: {all}");
    }
    let out = rim(&["test", "--path", path_str(&dir)]);
    assert!(stdout(&out).contains("test result: ok. 1 passed"), "{}", stdout(&out));
}

/// What is beside the members of a workspace, in the directory that holds
/// them, is reachable from the build and carried into an eject.
#[test]
fn files_beside_the_members_of_a_workspace_are_carried_over() {
    let dir = scratch("beside-members");
    copy_dir(&root().join("examples/workspace"), &dir);
    let _ = fs::remove_dir_all(dir.join("target"));
    fs::create_dir_all(dir.join("crates/data")).unwrap();
    fs::write(dir.join("crates/data/words.txt"), "apple pear\n").unwrap();
    fs::write(dir.join("crates/README.md"), "# The crates\n").unwrap();
    let lib = dir.join("crates/shapes/src/lib.rim");
    let mut text = fs::read_to_string(&lib).unwrap();
    text.push_str("\npub fn words() -> &static str = include_str!(\"../../data/words.txt\")\n");
    fs::write(&lib, text).unwrap();

    let out = rim(&["build", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));

    let ejected = dir.with_file_name(format!("{}-ejected", dir.file_name().unwrap().to_string_lossy()));
    let _ = fs::remove_dir_all(&ejected);
    let out = rim(&["eject", path_str(&ejected), "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(fs::read_to_string(ejected.join("crates/data/words.txt")).unwrap(), "apple pear\n");
    assert!(ejected.join("crates/README.md").is_file());
    let build = Command::new("cargo").args(["build", "--quiet"]).current_dir(&ejected).output().unwrap();
    assert!(build.status.success(), "{}", stderr(&build));
}

/// A `.rim` file in the sources that the program reads as text, as a
/// playground reads its samples, is there to read in the build and the
/// eject, beside the Rust made from it.
#[test]
fn a_rim_file_read_as_text_is_carried_over() {
    let dir = scratch("rim-read-as-text");
    fs::create_dir_all(dir.join("src/samples")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"reads_rim\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/samples/hello.rim"), "fn hello() = println(\"hi\")\n").unwrap();
    fs::write(
        dir.join("src/main.rim"),
        "fn main()\n  let text = include_str!(\"samples/hello.rim\")\n  print(\"{text}\")\n",
    )
    .unwrap();
    let out = rim(&["run", "--path", path_str(&dir)]);
    assert_eq!(stdout(&out), "fn hello() = println(\"hi\")\n", "{}", stderr(&out));

    let out_dir = dir.with_file_name(format!("{}-ejected", dir.file_name().unwrap().to_string_lossy()));
    let _ = fs::remove_dir_all(&out_dir);
    let out = rim(&["eject", path_str(&out_dir), "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let run = Command::new("cargo").args(["run", "--quiet"]).current_dir(&out_dir).output().unwrap();
    assert_eq!(stdout(&run), "fn hello() = println(\"hi\")\n", "{}", stderr(&run));
}

/// A path dependency on Rust that is not part of the project is named from
/// where the ejected package is, not by its full path.
#[test]
fn an_eject_names_a_path_dependency_from_where_it_is() {
    let dir = scratch("eject-path-dependency");
    fs::create_dir_all(dir.join("hr/src")).unwrap();
    fs::create_dir_all(dir.join("app/src")).unwrap();
    fs::write(dir.join("hr/Cargo.toml"), "[package]\nname = \"hr\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("hr/src/lib.rs"), "pub fn rule() -> &'static str { \"----\" }\n").unwrap();
    fs::write(dir.join("app/Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\nhr = { path = \"../hr\" }\n").unwrap();
    fs::write(dir.join("app/src/main.rim"), "fn main()\n  println(\"{}\", hr.rule())\n").unwrap();
    let out_dir = dir.join("out");
    let out = rim(&["eject", path_str(&out_dir), "--path", path_str(&dir.join("app"))]);
    assert!(out.status.success(), "{}", stderr(&out));
    let manifest = fs::read_to_string(out_dir.join("Cargo.toml")).unwrap();
    assert!(manifest.contains("hr = { path = \"../hr\" }"), "{manifest}");
    let run = Command::new("cargo").args(["run", "--quiet"]).current_dir(&out_dir).output().unwrap();
    assert_eq!(stdout(&run), "----\n", "{}", stderr(&run));
}

/// `rim run` runs the program that `cargo run` would: the package's
/// `default-run`, when it names one and `--bin` does not.
#[test]
fn rim_run_runs_the_default_run_program() {
    let dir = scratch("default-run");
    fs::create_dir_all(dir.join("src/bin")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"twice\"\nversion = \"0.1.0\"\nedition = \"2024\"\ndefault-run = \"tool\"\n").unwrap();
    fs::write(dir.join("src/main.rim"), "fn main()\n  println(\"main\")\n").unwrap();
    fs::write(dir.join("src/bin/tool.rim"), "fn main()\n  println(\"tool\")\n").unwrap();
    let out = rim(&["run", "--path", path_str(&dir)]);
    assert_eq!(stdout(&out), "tool\n", "{}", stderr(&out));
    let out = rim(&["run", "--path", path_str(&dir), "--bin", "twice"]);
    assert_eq!(stdout(&out), "main\n", "{}", stderr(&out));
}

/// `rim cargo add --path` to a Rustim package points cargo at its copy in
/// Rust, whether it is a member of the workspace or outside it, and writes
/// the path from the package that depends on it.
#[test]
fn rim_cargo_add_takes_a_path_to_a_rustim_package() {
    let dir = scratch("add-rustim-path");
    let ws = dir.join("ws");
    copy_dir(&root().join("examples/workspace"), &ws);
    let _ = fs::remove_dir_all(ws.join("target"));
    for (at, manifest) in [
        (ws.join("crates/geo"), "[package]\nname = \"geo\"\nversion.workspace = true\nedition.workspace = true\n"),
        (dir.join("ext"), "[package]\nname = \"ext\"\nversion = \"0.1.0\"\nedition = \"2024\"\n"),
    ] {
        fs::create_dir_all(at.join("src")).unwrap();
        fs::write(at.join("Cargo.toml"), manifest).unwrap();
        fs::write(at.join("src/lib.rim"), "pub fn one() -> u8 = 1\n").unwrap();
    }
    for (name, path) in [("geo", "crates/geo"), ("ext", "../ext")] {
        let out = Command::new(env!("CARGO_BIN_EXE_rim"))
            .args(["cargo", "add", "-p", "app", name, "--path", path])
            .current_dir(&ws)
            .output()
            .unwrap();
        assert!(out.status.success(), "{name}: {}", stderr(&out));
        // Named from where rim ran, with `/` on Windows too.
        assert_eq!(stdout(&out), "Updated crates/app/Cargo.toml\n", "{name}");
    }
    let manifest = fs::read_to_string(ws.join("crates/app/Cargo.toml")).unwrap();
    assert!(manifest.contains("geo = { version = \"0.1.0\", path = \"../geo\" }"), "{manifest}");
    assert!(manifest.contains("ext = { version = \"0.1.0\", path = \"../../../ext\" }"), "{manifest}");
    let out = rim(&["build", "--path", path_str(&ws)]);
    assert!(out.status.success(), "{}", stderr(&out));
}

/// `rim test --doc` runs the doc tests alone, as `cargo test --doc` does.
#[test]
fn rim_test_runs_the_doc_tests_alone() {
    let dir = scratch("doc-tests");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"documented\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(
        dir.join("src/lib.rim"),
        "/// Adds.\n///\n/// ```\n/// assert_eq!(documented::add(1, 2), 3);\n/// ```\npub fn add(a: u8, b: u8) -> u8 = a + b\n\ntest \"adds\"\n  assert_eq(add(1, 2), 3)\n",
    )
    .unwrap();
    let out = rim(&["test", "--doc", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let text = stdout(&out);
    assert_eq!(text.matches("test result: ok. 1 passed").count(), 1, "{text}");
    assert!(text.contains("doctests"), "{text}");
}

/// `rim new` refuses the names that cargo refuses, and makes nothing.
#[test]
fn rim_new_refuses_a_name_cargo_would_not_take() {
    let dir = scratch("new-names");
    for (name, why) in [
        ("a b", "it has ' '"),
        ("my.app", "it has '.'"),
        ("1abc", "it cannot start with a digit"),
        ("fn", "it is a Rust keyword"),
        ("test", "built-in test library"),
        ("build", "cargo keeps a directory"),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", name]).current_dir(&dir).output().unwrap();
        assert!(!out.status.success(), "{name}");
        assert!(stderr(&out).contains(why), "{name}: {}", stderr(&out));
        assert!(!dir.join(name).exists(), "{name}");
    }
    let out = Command::new(env!("CARGO_BIN_EXE_rim")).args(["new", "fine-name"]).current_dir(&dir).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
}

/// `rim cargo build --message-format=...` gives cargo's messages in the
/// form asked for, with positions in the `.rim` files where they can be told.
#[test]
fn rim_cargo_build_takes_a_message_format() {
    let dir = scratch("message-format");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"formats\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/lib.rim"), "pub fn add(a: u8, b: u8) -> u8\n  let unused = 5\n  a + b\n").unwrap();
    let out = rim(&["cargo", "--path", path_str(&dir), "build", "--message-format=short"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stderr(&out).contains("src/lib.rim:2:7: warning: unused variable"), "{}", stderr(&out));
    let out = rim(&["cargo", "--path", path_str(&dir), "check", "--message-format", "json"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stdout(&out).starts_with("{\"reason\":"), "{}", stdout(&out));
}

/// `rim build`, `check` and `clippy` take cargo's options, as `rim test`
/// does, and `rim run` the common ones: features, an example, a profile.
#[test]
fn the_build_commands_take_cargo_options() {
    let dir = scratch("cargo-options");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::create_dir_all(dir.join("examples")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"options\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[features]\nloud = []\n").unwrap();
    fs::write(
        dir.join("src/main.rim"),
        "@cfg(feature = \"loud\")\nfn word() -> &static str = \"LOUD\"\n\n@cfg(not(feature = \"loud\"))\nfn word() -> &static str = \"quiet\"\n\nfn main()\n  println(\"{}\", word())\n",
    )
    .unwrap();
    fs::write(dir.join("examples/demo.rim"), "fn main()\n  println(\"example\")\n").unwrap();
    let path = path_str(&dir);
    for (args, printed) in [
        (vec!["run", "--path", path], "quiet\n"),
        (vec!["run", "--path", path, "--features", "loud"], "LOUD\n"),
        (vec!["run", "--path", path, "--example", "demo"], "example\n"),
    ] {
        let out = rim(&args);
        assert_eq!(stdout(&out), printed, "{args:?}: {}", stderr(&out));
    }
    for args in [
        vec!["build", "--features", "loud", "--example", "demo", "--path", path],
        vec!["check", "--all-targets", "--path", path],
        vec!["clippy", "--all-targets", "--path", path],
    ] {
        let out = rim(&args);
        assert!(out.status.success(), "{args:?}: {}", stderr(&out));
    }
}

/// A deleted `Cargo.lock` is not brought back from the shadow copy: the
/// dependencies are resolved again, as cargo does.
#[test]
fn a_deleted_lock_is_resolved_again() {
    let dir = scratch("deleted-lock");
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("Cargo.toml"), "[package]\nname = \"locked\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("src/main.rim"), "fn main()\n  println(\"hi\")\n").unwrap();
    let out = rim(&["build", "--path", path_str(&dir)]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(dir.join("Cargo.lock").is_file());
    fs::remove_file(dir.join("Cargo.lock")).unwrap();
    // A command that resolves nothing leaves it deleted.
    let out = rim(&["cargo", "--path", path_str(&dir), "locate-project"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!dir.join("Cargo.lock").exists());
    assert!(!dir.join("target/rim/Cargo.lock").exists());
}

/// An empty or relative `XDG_CACHE_HOME` counts as unset, as the XDG rules
/// say, and so does an empty `RIM_CACHE_DIR`: neither puts the cache of
/// single-file programs in the current directory.
#[cfg(unix)]
#[test]
fn an_empty_cache_variable_counts_as_unset() {
    let dir = scratch("empty-cache-var");
    let real_home = PathBuf::from(std::env::var_os("HOME").unwrap());
    let cargo_home = std::env::var_os("CARGO_HOME").map_or(real_home.join(".cargo"), PathBuf::from);
    let rustup_home = std::env::var_os("RUSTUP_HOME").map_or(real_home.join(".rustup"), PathBuf::from);
    let (home, work, xdg) = (dir.join("home"), dir.join("work"), dir.join("xdg"));
    fs::create_dir_all(&work).unwrap();
    let file = dir.join("hi.rim");
    fs::write(&file, "println(\"hi\")\n").unwrap();
    let run = |cache: &str, xdg_value: &Path| {
        let out = Command::new(env!("CARGO_BIN_EXE_rim"))
            .args(["run", path_str(&file)])
            .current_dir(&work)
            .env("NO_COLOR", "1")
            .env("HOME", &home)
            .env("CARGO_HOME", &cargo_home)
            .env("RUSTUP_HOME", &rustup_home)
            .env("RIM_CACHE_DIR", cache)
            .env("XDG_CACHE_HOME", xdg_value)
            .output()
            .expect("rim runs");
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(stdout(&out), "hi\n");
    };
    run("", Path::new(""));
    run("", Path::new("relative"));
    assert_eq!(fs::read_dir(&work).unwrap().count(), 0, "nothing is written to the current directory");
    assert!(home.join(".cache/rim/scripts").is_dir());
    run("", &xdg);
    assert!(xdg.join("rim/scripts").is_dir());
}

/// A program stopped by a signal ends `rim run` as a shell would end: with
/// 128 and the signal's number, and a word on what happened.
#[cfg(unix)]
#[test]
fn a_program_stopped_by_a_signal_says_so() {
    let dir = scratch("signal");
    let file = dir.join("aborts.rim");
    fs::write(&file, "println(\"before\")\nstd.process.abort()\n").unwrap();
    let out = rim_with_cache(&dir.join("cache"), &["run", path_str(&file)]);
    assert_eq!(out.status.code(), Some(134), "{}", stderr(&out));
    assert_eq!(stdout(&out), "before\n");
    assert!(stderr(&out).contains("error: aborts was stopped by signal 6 (SIGABRT)"), "{}", stderr(&out));
}

/// rustfmt changes a string inside a macro called with braces. The program
/// that `rim eject` leaves behind prints what `rim run` prints.
#[test]
fn eject_keeps_a_string_inside_a_macro_called_with_braces() {
    let dir = scratch("eject-macro-string");
    let package = dir.join("strings");
    fs::create_dir_all(package.join("src")).unwrap();
    fs::write(package.join("Cargo.toml"), "[package]\nname = \"strings\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(
        package.join("src/main.rim"),
        "rust\n  macro_rules! id { ($e:expr) => { $e } }\n\nfn main()\n  let s: &str = id! { \"a   \nb  \" }\n  println(\"[{}]\", s.replace(\" \", \".\"))\n",
    )
    .unwrap();
    let run = rim(&["run", "--path", path_str(&package)]);
    assert!(run.status.success(), "{}", stderr(&run));
    assert_eq!(stdout(&run), "[a...\nb..]\n");

    let out_dir = dir.join("strings_rs");
    let out = rim(&["eject", path_str(&out_dir), "--path", path_str(&package)]);
    assert!(out.status.success(), "{}", stderr(&out));
    let rust = fs::read_to_string(out_dir.join("src/main.rs")).unwrap();
    assert!(rust.contains("\"a   \nb  \""), "{rust}");
    let ejected = Command::new("cargo").args(["run", "--quiet"]).current_dir(&out_dir).output().unwrap();
    assert!(ejected.status.success(), "{}", stderr(&ejected));
    assert_eq!(stdout(&ejected), stdout(&run));
    let _ = fs::remove_dir_all(&dir);
}
