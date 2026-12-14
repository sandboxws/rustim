//! The programs that the model of the spec makes, in
//! `crates/rim/tests/generated`, read by this grammar: none of them may hold
//! an error, and when there are enough of them, together they use every
//! rule of Appendix A that makes a node.
//!
//! The run is the same every time, and the programs are those that the
//! compiler is checked with, from the same `RIM_GENERATED` and
//! `RIM_GENERATED_SEED`, on as many threads (`RIM_GENERATED_THREADS`, half
//! the cores by default). A program that does not parse is made as small as
//! it goes and written to `target/generated/tree-sitter-<n>/`.

#[allow(dead_code)]
#[path = "../../../../crates/rim/tests/generated/model/mod.rs"]
mod model;

use std::collections::BTreeSet;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

/// Rules of the appendix that the model does not make, and why.
const NOT_GENERATED: &[(&str, &str)] = &[];

/// From this many programs on, every rule of the appendix must be used.
const COVERAGE_FROM: u64 = 10_000;

/// How many failures to shrink and show before the run stops.
const ENOUGH: usize = 5;

/// The seed of case `n` of a run, as `crates/rim/tests/generated` has it.
fn case_seed(seed: u64, n: u64) -> u64 {
    (seed << 32) ^ n
}

fn parser() -> tree_sitter::Parser {
    let mut parser = tree_sitter::Parser::new();
    parser.set_language(&crate::LANGUAGE.into()).expect("the grammar loads");
    parser
}

/// Where the parser gave up first, if it did.
fn first_error(node: tree_sitter::Node) -> Option<tree_sitter::Node> {
    if node.is_error() || node.is_missing() {
        return Some(node);
    }
    if !node.has_error() {
        return None;
    }
    let mut cursor = node.walk();
    node.children(&mut cursor).find_map(first_error)
}

/// What is wrong with the tree of `text`, if anything.
fn error(parser: &mut tree_sitter::Parser, text: &str) -> Option<String> {
    let tree = parser.parse(text, None)?;
    let node = first_error(tree.root_node())?;
    let at = node.start_position();
    let line = text.lines().nth(at.row).unwrap_or("");
    let what = if node.is_missing() { format!("a missing `{}`", node.kind()) } else { "an error".to_string() };
    let within = node.parent().map_or("the file", |p| p.kind());
    Some(format!("{what} in {within}, at line {}, column {}: {line}", at.row + 1, at.column + 1))
}

/// The kinds of the named nodes of a tree.
fn kinds(tree: &tree_sitter::Tree, into: &mut BTreeSet<String>) {
    let mut cursor = tree.walk();
    loop {
        let node = cursor.node();
        if node.is_named() && !into.contains(node.kind()) {
            into.insert(node.kind().to_string());
        }
        if cursor.goto_first_child() || cursor.goto_next_sibling() {
            continue;
        }
        loop {
            if !cursor.goto_parent() {
                return;
            }
            if cursor.goto_next_sibling() {
                break;
            }
        }
    }
}

/// Whether the model would show this program: one that it calls invalid, or
/// cannot write, is a bug of the model, which the compiler's test reports.
fn shown(case: &model::Case) -> bool {
    model::shrink::valid(&case.file) && !case.rim.misprinted
}

/// Shrink a program that does not parse, write it out, and say what it is.
fn report(n: u64, seed: u64, case: &model::Case) -> String {
    let mut parser = parser();
    let small = model::shrink::shrink(
        &case.file,
        &mut |file| {
            let case = model::Case::new(file.clone());
            shown(&case) && error(&mut parser, &case.rim.text).is_some()
        },
        4000,
    );
    let small = model::Case::new(small);
    let why = error(&mut parser, &small.rim.text).unwrap_or_default();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = root.join("target/generated").join(format!("tree-sitter-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("case.rim"), &small.rim.text);
    let _ = std::fs::write(dir.join("why.txt"), format!("tree-sitter: {why}\n"));
    format!("case {n} (seed {seed}): {why}\n\n{}\n(in target/generated/tree-sitter-{n})", small.rim.text)
}

#[test]
fn generated_programs_parse_and_use_every_rule() {
    let cases: u64 = std::env::var("RIM_GENERATED").ok().and_then(|n| n.parse().ok()).unwrap_or(500);
    let seed: u64 = std::env::var("RIM_GENERATED_SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(0);
    let started = Instant::now();
    let next = AtomicU64::new(0);
    let failed = AtomicUsize::new(0);
    let lines = AtomicU64::new(0);
    let found = Mutex::new(Vec::new());
    let seen = Mutex::new(BTreeSet::new());
    let workers = model::workers();
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let work = || {
                let mut parser = parser();
                let mut mine = BTreeSet::new();
                loop {
                    let n = next.fetch_add(1, Ordering::Relaxed);
                    if n >= cases || failed.load(Ordering::Relaxed) >= ENOUGH {
                        break;
                    }
                    let case = model::case(case_seed(seed, n));
                    if !shown(&case) {
                        continue;
                    }
                    lines.fetch_add(case.rim.text.lines().count() as u64, Ordering::Relaxed);
                    let tree = parser.parse(&case.rim.text, None).expect("a tree");
                    if tree.root_node().has_error() {
                        if failed.fetch_add(1, Ordering::Relaxed) < ENOUGH {
                            let report = report(n, seed, &case);
                            found.lock().unwrap().push((n, report));
                        }
                        continue;
                    }
                    kinds(&tree, &mut mine);
                }
                seen.lock().unwrap().extend(mine);
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).expect("a thread");
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|(n, _)| *n);
    let failures: Vec<String> = found.into_iter().map(|(_, r)| r).collect();
    let ran = next.load(Ordering::Relaxed).min(cases);
    eprintln!(
        "{ran} generated programs, {} lines of Rustim, parsed in {:.1?} (seed {seed})",
        lines.load(Ordering::Relaxed),
        started.elapsed()
    );
    assert!(failures.is_empty(), "{} do not parse:\n\n{}", failures.len(), failures.join("\n\n"));

    // Every rule of the appendix that makes a node, apart from those the
    // model does not make, is in some program.
    let seen = seen.into_inner().unwrap();
    let spec = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec.md")).unwrap();
    let rules = crate::spec::rules(&spec);
    for (rule, _) in NOT_GENERATED {
        assert!(rules.iter().any(|r| r.name == *rule), "`{rule}` is listed as not generated, and is no rule of the appendix");
        assert!(!seen.contains(*rule), "`{rule}` is listed as not generated, and the model makes it: take it off the list");
    }
    if cases < COVERAGE_FROM {
        return;
    }
    let unused: Vec<&str> = rules
        .iter()
        .map(|r| r.name.as_str())
        .filter(|name| !crate::spec::GROUPINGS.contains(name))
        .filter(|name| !seen.contains(*name) && !NOT_GENERATED.iter().any(|(rule, _)| rule == name))
        .collect();
    assert!(unused.is_empty(), "rules of the appendix that no generated program uses: {unused:?}");
}
