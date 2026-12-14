//! Translating 100,000 lines takes under a second.
//!
//! The measure is taken in an optimized build only, where it means
//! something: `cargo test --release -p rustim --test speed`. Without
//! optimization the test still runs, to keep it compiling, and checks
//! nothing but that the work is done.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const LINES: usize = 100_000;

fn rim_files(dir: &Path, out: &mut Vec<String>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target") {
                rim_files(&path, out);
            }
        } else if path.extension().is_some_and(|e| e == "rim") {
            out.push(fs::read_to_string(&path).unwrap());
        }
    }
}

/// The files of the repository that compile, over and over, until there
/// are `LINES` lines of them.
fn work() -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    rim_files(&root.join("tests/golden"), &mut files);
    rim_files(&root.join("examples"), &mut files);
    files.retain(|src| rustim::compile(src).is_ok());
    assert!(files.len() > 15, "found only {} files that compile", files.len());
    let mut out = Vec::new();
    let mut lines = 0;
    // Without optimization the measure means nothing: a tenth of the
    // work is enough to see that it is done.
    let wanted = if cfg!(debug_assertions) { LINES / 10 } else { LINES };
    for src in files.iter().cycle() {
        if lines >= wanted {
            break;
        }
        lines += src.lines().count();
        out.push(src.clone());
    }
    out
}

/// The best of a few runs: the machine has other things to do.
fn best(work: &[String], run: impl Fn(&str) -> usize) -> (Duration, usize) {
    let mut best = Duration::MAX;
    let mut bytes = 0;
    for _ in 0..if cfg!(debug_assertions) { 1 } else { 5 } {
        let started = Instant::now();
        bytes = work.iter().map(|src| run(src)).sum();
        best = best.min(started.elapsed());
    }
    (best, bytes)
}

#[test]
fn a_hundred_thousand_lines_in_under_a_second() {
    let work = work();
    let lines: usize = work.iter().map(|src| src.lines().count()).sum();
    let (compiling, rust) = best(&work, |src| rustim::compile(src).unwrap().rust.len());
    let (formatting, _) = best(&work, |src| rustim::fmt::format(src).unwrap().len());
    println!("{lines} lines: compiled in {compiling:?} ({rust} bytes of Rust), formatted in {formatting:?}");
    assert!(rust > 0);
    if cfg!(debug_assertions) {
        return;
    }
    assert!(compiling < Duration::from_secs(1), "compiling {lines} lines took {compiling:?}");
    assert!(formatting < Duration::from_secs(1), "formatting {lines} lines took {formatting:?}");
}

/// A long list of strings in one bracket takes time in proportion to its
/// length: whether a string is a format string is not found by looking
/// back over the list for each one.
#[test]
fn many_strings_in_one_bracket_in_linear_time() {
    let items = if cfg!(debug_assertions) { 2_000 } else { 20_000 };
    let list = (0..items).map(|i| format!("\"s{i}\"")).collect::<Vec<_>>().join(", ");
    let src = format!("pub const A: [&str; {items}] = [{list}]\npub fn f() = println(\"{{}}\", {list})\n");
    let (took, rust) = best(&[src], |src| rustim::compile(src).unwrap().rust.len());
    println!("{items} strings in {took:?}");
    assert!(rust > 0);
    if cfg!(debug_assertions) {
        return;
    }
    assert!(took < Duration::from_millis(500), "{items} strings took {took:?}");
}

/// Nested generic arguments take time in proportion to their length: no
/// bracket is read twice to tell an index from generic arguments, or a
/// type from a binding (`Item[u8] = T`), at each level. typenum's
/// constants nest 64 deep.
#[test]
fn nested_generic_arguments_in_linear_time() {
    let depth = if cfg!(debug_assertions) { 16 } else { 24 };
    let nest = |inner: &str, wrap: &dyn Fn(&str) -> String| (0..depth).fold(inner.to_string(), |t, _| wrap(&t));
    let ty = nest("UTerm", &|t| format!("UInt[{t}, B1]"));
    let value = nest("u8", &|t| format!("Wrap[{t}]"));
    let index = nest("0", &|t| format!("xs[{t}]"));
    let src = format!(
        "pub struct UTerm\npub struct B1\npub struct UInt[U, B](U, B)\npub struct Wrap[T](T)\npub type X = {ty}\n\nfn f(xs: Vec[usize]) -> usize\n  let v: Option[{value}] = None\n  size_of[{value}]() + {index}\n"
    );
    let (took, rust) = best(&[src], |src| rustim::compile(src).unwrap().rust.len());
    println!("{depth} levels in {took:?}");
    assert!(rust > 0);
    if cfg!(debug_assertions) {
        return;
    }
    assert!(took < Duration::from_millis(50), "{depth} levels took {took:?}");
}
