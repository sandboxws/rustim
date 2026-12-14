//! The most downloaded crates, through `rim import`.
//!
//! `just corpus` downloads the crates that `tests/corpus/crates.tsv` lists
//! into `target/corpus/crates/`, checks each against its sum, and runs this
//! test, which needs no network and is ignored otherwise. `rim` imports each
//! crate into a directory of its own, as a user would, and each file it
//! writes as Rustim must
//!
//! - compile to the same program as the Rust it came from, by the test of
//!   sameness that the importer itself uses (`normalize`);
//! - come out formatted: `rim fmt` would change nothing;
//! - keep every `//` and `/* */` comment of the Rust, word for word, though
//!   the lines of one may move left or right.
//!
//! No import may panic, fail to settle, or take more than
//! `RIM_CORPUS_MINUTES` (20 by default). What each crate comes to (the files
//! it has, those left as Rust, the items of the others and those kept as
//! Rust) is in `tests/corpus/baseline.tsv`: a change to it fails the test
//! until `RIM_BLESS=1` writes it down. `target/corpus/report.md` holds the
//! table and the reasons for keeping Rust, the most common first: the
//! importer's to-do list. A file that breaks a property is written to
//! `target/corpus/cases/<crate>/`.
//!
//! The crates that `tests/corpus/locks/` holds a lock for ship their own
//! tests: built from that lock, as Rust with `cargo test` and imported as
//! Rustim with `rim test`, each test binary must pass the same tests. This
//! needs their dependencies, which cargo downloads.
//!
//! `RIM_CORPUS=serde,syn` runs only those crates, and `RIM_CORPUS_THREADS`
//! sets how many are imported at once (half the cores by default).

#[allow(dead_code)]
#[path = "../src/import/normalize.rs"]
mod normalize;

#[allow(dead_code)]
#[path = "../src/import/comments.rs"]
mod comments;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use syn::spanned::Spanned;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn path_str(path: &Path) -> &str {
    path.to_str().expect("a path in UTF-8")
}

/// A crate of the list.
struct Crate {
    name: String,
    version: String,
}

/// The crates of `tests/corpus/crates.tsv`, or those that `RIM_CORPUS` names.
fn crates() -> Vec<Crate> {
    let list = fs::read_to_string(root().join("tests/corpus/crates.tsv")).expect("tests/corpus/crates.tsv");
    let all: Vec<Crate> = list
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .map(|l| {
            let mut cols = l.split('\t');
            let (Some(name), Some(version)) = (cols.next(), cols.next()) else { panic!("a line of crates.tsv: {l}") };
            Crate { name: name.to_string(), version: version.to_string() }
        })
        .collect();
    let Ok(only) = std::env::var("RIM_CORPUS") else { return all };
    let only: Vec<&str> = only.split(',').map(str::trim).filter(|n| !n.is_empty()).collect();
    for name in &only {
        assert!(all.iter().any(|c| c.name == *name), "{name} is not in tests/corpus/crates.tsv");
    }
    all.into_iter().filter(|c| only.contains(&c.name.as_str())).collect()
}

fn workers() -> usize {
    let half = std::thread::available_parallelism().map_or(4, |n| n.get()) / 2;
    std::env::var("RIM_CORPUS_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(half).max(1)
}

fn limit() -> Duration {
    let minutes = std::env::var("RIM_CORPUS_MINUTES").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
    Duration::from_secs(60 * minutes)
}

/// What a crate comes to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
struct Counts {
    /// The Rust files that the import looks at.
    files: usize,
    /// Those left as Rust.
    left: usize,
    /// The items of the files written as Rustim.
    items: usize,
    /// Those kept as Rust, in `rust` blocks.
    kept: usize,
}

impl std::fmt::Display for Counts {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{} files, {} left as Rust; {} items, {} kept as Rust", self.files, self.left, self.items, self.kept)
    }
}

/// What happened to a crate.
struct Outcome {
    name: String,
    version: String,
    counts: Counts,
    /// The files left as Rust, and why.
    left: Vec<(String, String)>,
    /// The items kept as Rust: the file, the line, and why.
    kept: Vec<(String, usize, String)>,
    /// The properties broken: where, and what.
    broken: Vec<(String, String)>,
    time: Duration,
}

/// Import a crate with `rim`, and check what it wrote.
fn import(krate: &Crate, scratch: &Path) -> Outcome {
    let src = root().join("target/corpus/crates").join(format!("{}-{}", krate.name, krate.version));
    assert!(
        src.join("Cargo.toml").is_file(),
        "{} is not there: `just corpus` downloads the crates before it runs this test",
        src.display()
    );
    let out = scratch.join(&krate.name);
    let started = Instant::now();
    let mut rim = Command::new(env!("CARGO_BIN_EXE_rim"));
    rim.args(["import", path_str(&src), "--out", path_str(&out)]);
    let (status, stdout, stderr) = run(rim, &scratch.join(format!("{}.log", krate.name)));
    let time = started.elapsed();
    let mut outcome = Outcome {
        name: krate.name.clone(),
        version: krate.version.clone(),
        counts: Counts::default(),
        left: Vec::new(),
        kept: Vec::new(),
        broken: Vec::new(),
        time,
    };
    let mut summary = None;
    let mut file = String::new();
    for line in stdout.lines() {
        if let Some(path) = line.strip_prefix("imported ") {
            file = path.to_string();
        } else if let Some(rest) = line.strip_prefix("  line ") {
            let (n, why) = rest.split_once(": kept as Rust: ").expect("a line of `rim import`");
            outcome.kept.push((file.clone(), n.parse().expect("a line number"), why.to_string()));
        } else if let Some(rest) = line.strip_prefix("left as Rust ") {
            let (path, why) = rest.split_once(": ").expect("a line of `rim import`");
            outcome.left.push((path.to_string(), why.to_string()));
        } else if let Some((files, rest)) = line.split_once(" file(s), ") {
            let items = rest.split_once(" item(s)").map(|(n, _)| n);
            summary = files.parse().ok().zip(items.and_then(|n| n.parse().ok()));
        }
    }
    let Some(status) = status else {
        outcome.broken.push((String::new(), format!("the import took more than {} minutes", limit().as_secs() / 60)));
        return outcome;
    };
    if stderr.contains("panicked") || summary.is_none() {
        let code = status.code().map_or("a signal".to_string(), |c| c.to_string());
        outcome.broken.push((String::new(), format!("the import ended with {code}: {}", stderr.trim())));
        return outcome;
    }
    let (files, items) = summary.unwrap_or_default();
    outcome.counts = Counts { files, left: outcome.left.len(), items, kept: outcome.kept.len() };
    for (path, why) in &outcome.left {
        if why.contains("did not settle") {
            outcome.broken.push((path.clone(), why.clone()));
        }
    }
    let mut written = Vec::new();
    walk(&out, &mut written);
    written.sort();
    for rim_path in written {
        let rel = rim_path.strip_prefix(&out).expect("a file of the import").to_path_buf();
        let original = fs::read_to_string(src.join(&rel).with_extension("rs")).expect("the Rust that was imported");
        let rim = fs::read_to_string(&rim_path).expect("the Rustim that was written");
        let (why, emitted) = std::panic::catch_unwind(|| check(&original, &rim))
            .unwrap_or_else(|_| (vec!["the compiler or the formatter panicked on the Rustim".to_string()], None));
        if !why.is_empty() {
            let shown = rel.to_string_lossy().replace('\\', "/");
            keep_case(&krate.name, &rel, &original, &rim, emitted.as_deref(), &why);
            outcome.broken.extend(why.into_iter().map(|w| (shown.clone(), w)));
        }
    }
    outcome
}

/// Run a command for at most `limit()`, with its output in files next to
/// `log`: no pipe fills up while it runs. No status when it took too long.
fn run(mut command: Command, log: &Path) -> (Option<ExitStatus>, String, String) {
    let (out_file, err_file) = (log.with_extension("out"), log.with_extension("err"));
    let started = Instant::now();
    let mut child = command
        .env("NO_COLOR", "1")
        .stdout(fs::File::create(&out_file).expect("a file for the output"))
        .stderr(fs::File::create(&err_file).expect("a file for the errors"))
        .spawn()
        .expect("the command runs");
    let status = loop {
        if let Some(status) = child.try_wait().expect("the command is running") {
            break Some(status);
        }
        if started.elapsed() > limit() {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    (status, fs::read_to_string(&out_file).unwrap_or_default(), fs::read_to_string(&err_file).unwrap_or_default())
}

/// A copy of `from` at `to`, but for what a build left there.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a directory for the copy");
    for entry in fs::read_dir(from).expect("the crate's files").flatten() {
        let (path, dest) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            if entry.file_name() != "target" {
                copy_tree(&path, &dest);
            }
        } else {
            fs::copy(&path, &dest).expect("a copy of a file of the crate");
        }
    }
}

/// The `.rim` files under `dir`.
fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "rim") {
            out.push(path);
        }
    }
}

/// What is wrong with the Rustim that a Rust file was imported as, and the
/// Rust that it compiles to.
fn check(original: &str, rim: &str) -> (Vec<String>, Option<String>) {
    let original = original.replace("\r\n", "\n");
    let mut why = Vec::new();
    let Ok(before) = syn::parse_file(&original) else {
        return (vec!["the Rust that was imported does not parse".to_string()], None);
    };
    let out = match rustim::compile(rim) {
        Ok(out) => out,
        Err(diag) => {
            let line = rim[..diag.span.start.min(rim.len())].matches('\n').count() + 1;
            return (vec![format!("line {line} of the Rustim does not compile: {}", diag.message)], None);
        }
    };
    match syn::parse_file(&out.rust) {
        Err(e) => why.push(format!("the Rust it compiles to does not parse: {e}")),
        Ok(after) => {
            if normalize::attrs(&before.attrs) != normalize::attrs(&after.attrs) {
                why.push("the attributes of the file are not the same".to_string());
            }
            if before.items.len() != after.items.len() {
                why.push(format!("{} items became {}", before.items.len(), after.items.len()));
            } else if let Some((item, back)) =
                before.items.iter().zip(&after.items).find(|(a, b)| normalize::item(a) != normalize::item(b))
            {
                let line = item.span().start().line;
                why.push(format!(
                    "the item at line {line} is not the same program:{}",
                    parting(&normalize::item(item), &normalize::item(back))
                ));
            }
        }
    }
    match rustim::fmt::format(rim) {
        Err(diag) => why.push(format!("`rim fmt` fails: {}", diag.message)),
        Ok(text) if text != rim => {
            let line = text.lines().zip(rim.lines()).take_while(|(a, b)| a == b).count() + 1;
            why.push(format!("it is not formatted: `rim fmt` changes line {line}"));
        }
        Ok(_) => {}
    }
    let (lost, added) = differences(&comment_texts(&original), &comment_texts(&out.rust));
    if !lost.is_empty() || !added.is_empty() {
        let show = |v: &[String]| v.iter().take(3).map(|t| format!("{t:?}")).collect::<Vec<_>>().join(", ");
        why.push(format!("comments lost: {} [{}]; comments added: {} [{}]", lost.len(), show(&lost), added.len(), show(&added)));
    }
    (why, Some(out.rust))
}

/// Where two forms part, with a little of what comes before.
fn parting(want: &str, got: &str) -> String {
    let same = want
        .char_indices()
        .zip(got.chars())
        .find(|((_, a), b)| a != b)
        .map_or(want.len().min(got.len()), |((i, _), _)| i);
    let from = want[..same].char_indices().rev().nth(80).map_or(0, |(i, _)| i);
    let clip = |s: &str| s.get(from..).unwrap_or("").chars().take(240).collect::<String>();
    format!("\n    rust:   {}\n    rustim: {}", clip(want), clip(got))
}

/// The text of each `//` and `/* */` comment, with the lines of one trimmed:
/// a comment may move left or right with the code around it.
fn comment_texts(src: &str) -> Vec<String> {
    let mut texts: Vec<String> =
        comments::scan(src).into_iter().map(|c| c.text.lines().map(str::trim).collect::<Vec<_>>().join("\n")).collect();
    texts.sort();
    texts
}

/// What only `a` has, and what only `b` has, of two sorted lists.
fn differences(a: &[String], b: &[String]) -> (Vec<String>, Vec<String>) {
    let mut count: BTreeMap<&str, isize> = BTreeMap::new();
    for t in a {
        *count.entry(t).or_default() += 1;
    }
    for t in b {
        *count.entry(t).or_default() -= 1;
    }
    let mut only_a = Vec::new();
    let mut only_b = Vec::new();
    for (text, n) in count {
        for _ in 0..n.max(0) {
            only_a.push(text.to_string());
        }
        for _ in 0..(-n).max(0) {
            only_b.push(text.to_string());
        }
    }
    (only_a, only_b)
}

/// Write a file that breaks a property to `target/corpus/cases/<crate>/`:
/// the Rust, the Rustim, the Rust that compiles to, and what is wrong.
fn keep_case(krate: &str, rel: &Path, original: &str, rim: &str, emitted: Option<&str>, why: &[String]) {
    let base = root().join("target/corpus/cases").join(krate).join(rel);
    fs::create_dir_all(base.parent().expect("a file in a directory")).expect("the cases directory");
    fs::write(base.with_extension("rs"), original).expect("the case's Rust");
    fs::write(&base, rim).expect("the case's Rustim");
    if let Some(emitted) = emitted {
        fs::write(base.with_extension("emitted.rs"), emitted).expect("the Rust of the case's Rustim");
    }
    fs::write(base.with_extension("why.txt"), why.join("\n\n") + "\n").expect("what is wrong with the case");
}

const BASELINE_HEAD: &str = "\
# What each crate of crates.tsv comes to through `rim import`: its version,
# the Rust files the import looks at, those left as Rust, the items of the
# files written as Rustim, and those kept as Rust. `RIM_BLESS=1 just corpus`
# writes it; see crates/rim/tests/corpus.rs.
";

fn baseline() -> BTreeMap<String, (String, Counts)> {
    let text = fs::read_to_string(root().join("tests/corpus/baseline.tsv")).unwrap_or_default();
    let mut rows = BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()) {
        let cols: Vec<&str> = line.split('\t').collect();
        let n = |i: usize| cols.get(i).and_then(|c| c.parse().ok()).unwrap_or_else(|| panic!("a line of baseline.tsv: {line}"));
        let counts = Counts { files: n(2), left: n(3), items: n(4), kept: n(5) };
        rows.insert(cols[0].to_string(), (cols[1].to_string(), counts));
    }
    rows
}

fn write_baseline(rows: &BTreeMap<String, (String, Counts)>) {
    let list = fs::read_to_string(root().join("tests/corpus/crates.tsv")).expect("tests/corpus/crates.tsv");
    let mut text = BASELINE_HEAD.to_string();
    for name in list.lines().filter(|l| !l.starts_with('#') && !l.trim().is_empty()).filter_map(|l| l.split('\t').next()) {
        if let Some((version, c)) = rows.get(name) {
            writeln!(text, "{name}\t{version}\t{}\t{}\t{}\t{}", c.files, c.left, c.items, c.kept).unwrap();
        }
    }
    fs::write(root().join("tests/corpus/baseline.tsv"), text).expect("tests/corpus/baseline.tsv");
}

/// `target/corpus/report.md`: the table, and why Rust stays.
fn report(outcomes: &[Outcome], took: Duration) -> String {
    let total = outcomes.iter().fold(Counts::default(), |t, o| Counts {
        files: t.files + o.counts.files,
        left: t.left + o.counts.left,
        items: t.items + o.counts.items,
        kept: t.kept + o.counts.kept,
    });
    let broken: usize = outcomes.iter().map(|o| o.broken.len()).sum();
    let mut md = String::from("# `rim import` over the most downloaded crates\n\n");
    writeln!(
        md,
        "{} crates, {} Rust files: {} written as Rustim and {} left as Rust. Their {} items: {} written as Rustim and {} kept as Rust. {broken} broken properties. {:.0} seconds.\n",
        outcomes.len(),
        total.files,
        total.files - total.left,
        total.left,
        total.items,
        total.items - total.kept,
        total.kept,
        took.as_secs_f64()
    )
    .unwrap();
    md.push_str("| Crate | Version | Files | Left as Rust | Items | Kept as Rust | Seconds |\n|---|---|---:|---:|---:|---:|---:|\n");
    for o in outcomes {
        let c = o.counts;
        writeln!(md, "| {} | {} | {} | {} | {} | {} | {:.1} |", o.name, o.version, c.files, c.left, c.items, c.kept, o.time.as_secs_f64()).unwrap();
    }
    // Each reason, how often it is given, and the first place it is.
    let tally = |reasons: Vec<(&str, String)>| {
        let mut count: BTreeMap<&str, (usize, String)> = BTreeMap::new();
        for (r, at) in reasons {
            count.entry(r).or_insert((0, at)).0 += 1;
        }
        let mut rows: Vec<(usize, &str, String)> = count.into_iter().map(|(r, (n, at))| (n, r, at)).collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
        rows.iter().map(|(n, r, at)| format!("| {n} | {} | {at} |\n", r.replace('|', "\\|"))).collect::<String>()
    };
    md.push_str("\n## Why items are kept as Rust\n\n| Items | Why | First |\n|---:|---|---|\n");
    md.push_str(&tally(
        outcomes.iter().flat_map(|o| o.kept.iter().map(|(file, line, why)| (why.as_str(), format!("{} {file}:{line}", o.name)))).collect(),
    ));
    md.push_str("\n## Why files are left as Rust\n\n| Files | Why | First |\n|---:|---|---|\n");
    md.push_str(&tally(outcomes.iter().flat_map(|o| o.left.iter().map(|(file, why)| (why.as_str(), format!("{} {file}", o.name)))).collect()));
    if broken > 0 {
        md.push_str("\n## Broken properties\n\n");
        for o in outcomes {
            for (file, why) in &o.broken {
                writeln!(md, "- {} {file}: {}", o.name, why.replace('\n', "\n  ")).unwrap();
            }
        }
    }
    md
}

#[test]
#[ignore = "needs the crates that `just corpus` downloads"]
fn the_most_downloaded_crates_import_as_the_same_programs() {
    let list = crates();
    let scratch = std::env::temp_dir().join(format!("rim-corpus-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("a scratch directory");
    let _ = fs::remove_dir_all(root().join("target/corpus/cases"));
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let outcomes = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..workers().min(list.len()) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(krate) = list.get(i) else { break };
                    let outcome = import(krate, &scratch);
                    eprintln!(
                        "{} {}: {}{} ({:.1}s)",
                        outcome.name,
                        outcome.version,
                        outcome.counts,
                        if outcome.broken.is_empty() { String::new() } else { format!(", {} broken", outcome.broken.len()) },
                        outcome.time.as_secs_f64()
                    );
                    outcomes.lock().unwrap().push((i, outcome));
                }
            });
        }
    });
    let took = started.elapsed();
    let mut outcomes = outcomes.into_inner().unwrap();
    outcomes.sort_by_key(|(i, _)| *i);
    let outcomes: Vec<Outcome> = outcomes.into_iter().map(|(_, o)| o).collect();
    let _ = fs::remove_dir_all(&scratch);

    let md = report(&outcomes, took);
    fs::create_dir_all(root().join("target/corpus")).expect("target/corpus");
    fs::write(root().join("target/corpus/report.md"), &md).expect("target/corpus/report.md");
    eprintln!("{}", md.lines().nth(2).unwrap_or(""));

    let mut rows = baseline();
    let mut changes = Vec::new();
    for o in &outcomes {
        let was = rows.get(&o.name);
        let change = match was {
            None => Some(format!("{} {}: not in the baseline; it comes to {}", o.name, o.version, o.counts)),
            Some((version, _)) if *version != o.version => {
                Some(format!("{}: {version} in the baseline, {} in crates.tsv", o.name, o.version))
            }
            Some((_, c)) if *c != o.counts => {
                let worse = o.counts.left > c.left || o.counts.kept > c.kept;
                let word = if worse { "worse" } else { "changed" };
                Some(format!("{} {}: {word}, from {c} to {}", o.name, o.version, o.counts))
            }
            Some(_) => None,
        };
        changes.extend(change);
        rows.insert(o.name.clone(), (o.version.clone(), o.counts));
    }
    let bless = std::env::var("RIM_BLESS").is_ok_and(|v| v == "1");
    if bless && !changes.is_empty() {
        write_baseline(&rows);
        eprintln!("tests/corpus/baseline.tsv now holds:\n  {}", changes.join("\n  "));
    }
    let broken: Vec<String> =
        outcomes.iter().flat_map(|o| o.broken.iter().map(move |(file, why)| format!("{} {file}: {why}", o.name))).collect();
    let mut problems = Vec::new();
    if !broken.is_empty() {
        problems.push(format!(
            "{} broken properties (target/corpus/cases/ holds the files):\n  {}",
            broken.len(),
            broken.join("\n  ")
        ));
    }
    if !bless && !changes.is_empty() {
        problems.push(format!(
            "not what tests/corpus/baseline.tsv says, so `RIM_BLESS=1` writes it down if it is right:\n  {}",
            changes.join("\n  ")
        ));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}

/// What a test run says of each test binary, in order: its `test result:`
/// line without the time it took. `Err` with the end of the output when no
/// binary ran.
fn test_results(command: Command, log: &Path) -> Result<Vec<String>, String> {
    let (status, stdout, stderr) = run(command, log);
    let results: Vec<String> = stdout
        .lines()
        .chain(stderr.lines())
        .filter_map(|l| l.strip_prefix("test result: "))
        .map(|l| l.split("; finished").next().unwrap_or(l).to_string())
        .collect();
    if results.is_empty() {
        let all = format!("{stdout}{stderr}");
        let tail: Vec<&str> = all.lines().rev().take(15).collect();
        let how = status.map_or("took too long".to_string(), |s| s.to_string());
        return Err(format!("no test ran ({how}):\n{}", tail.into_iter().rev().collect::<Vec<_>>().join("\n")));
    }
    Ok(results)
}

#[test]
#[ignore = "needs the crates that `just corpus` downloads, and their dependencies"]
fn the_crates_with_a_lock_pass_their_own_tests_as_rustim() {
    let locks = root().join("tests/corpus/locks");
    let scratch = std::env::temp_dir().join(format!("rim-corpus-tests-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    fs::create_dir_all(&scratch).expect("a scratch directory");
    let mut problems = Vec::new();
    for krate in crates() {
        let lock = locks.join(format!("{}.lock", krate.name));
        if !lock.is_file() {
            continue;
        }
        let src = root().join("target/corpus/crates").join(format!("{}-{}", krate.name, krate.version));
        assert!(src.join("Cargo.toml").is_file(), "{} is not there: `just corpus` downloads it", src.display());
        let (rust, rim) = (scratch.join(format!("{}-rs", krate.name)), scratch.join(format!("{}-rim", krate.name)));
        let started = Instant::now();
        copy_tree(&src, &rust);
        fs::copy(&lock, rust.join("Cargo.lock")).expect("the lock");
        let mut cargo = Command::new("cargo");
        cargo.args(["test", "--locked", "--no-fail-fast"]).current_dir(&rust);
        let as_rust = test_results(cargo, &scratch.join(format!("{}-rs-test.log", krate.name)));
        let mut import = Command::new(env!("CARGO_BIN_EXE_rim"));
        import.args(["import", path_str(&src), "--out", path_str(&rim)]);
        let (status, _, stderr) = run(import, &scratch.join(format!("{}-import.log", krate.name)));
        assert!(status.is_some_and(|s| s.success()), "{} did not import: {stderr}", krate.name);
        fs::copy(&lock, rim.join("Cargo.lock")).expect("the lock");
        let mut rim_test = Command::new(env!("CARGO_BIN_EXE_rim"));
        rim_test.args(["test", "--locked", "--no-fail-fast"]).current_dir(&rim);
        let as_rim = test_results(rim_test, &scratch.join(format!("{}-rim-test.log", krate.name)));
        let tests = |r: &Result<Vec<String>, String>| r.as_ref().map_or(0, |lines| {
            lines.iter().filter_map(|l| l.split(" passed").next()?.rsplit(' ').next()?.parse::<usize>().ok()).sum()
        });
        eprintln!(
            "{} {}: {} tests pass as Rust, {} as Rustim ({:.0}s)",
            krate.name,
            krate.version,
            tests(&as_rust),
            tests(&as_rim),
            started.elapsed().as_secs_f64()
        );
        match (as_rust, as_rim) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(a), Ok(b)) => problems.push(format!(
                "{}: the test binaries say, as Rust:\n    {}\n  and as Rustim:\n    {}",
                krate.name,
                a.join("\n    "),
                b.join("\n    ")
            )),
            (Err(why), _) => problems.push(format!("{}, as Rust: {why}", krate.name)),
            (_, Err(why)) => problems.push(format!("{}, as Rustim: {why}", krate.name)),
        }
    }
    let _ = fs::remove_dir_all(&scratch);
    assert!(problems.is_empty(), "{}", problems.join("\n\n"));
}
