//! What can be run from a `.rim` file: each of its tests, its `fn main`,
//! and the file itself when it is a single-file program. The language
//! server shows each as a code lens over the line it is written on, and
//! gives the list to an editor that asks for it (`rim/runnables`), so that
//! no editor has to know how tests are named. `rim test FILE.rim:LINE`
//! runs a test by where it is written, for an editor that cannot ask.

use std::path::{Path, PathBuf};

use rustim::ast::{File, ItemKind};

/// Something to run: `rim` with `args`, in the directory `cwd`.
pub struct Runnable {
    /// A test, or a program.
    pub test: bool,
    /// Where it is written: the start of the line of its `test` or `fn`
    /// keyword, or of a single-file program's first statement.
    pub at: usize,
    /// What it is, for a person: `test "area"`, `rim run --bin tool`.
    pub label: String,
    pub cwd: PathBuf,
    pub args: Vec<String>,
    /// A test's name, as `cargo test` gives it: `shapes::rim_tests::area`.
    pub test_path: Option<String>,
}

/// The target of a package that a file is compiled into, as cargo finds
/// targets by where their files are.
enum Target {
    /// `src/lib.rim`, `src/main.rim`, and the modules of `src`.
    LibOrBin,
    Bin(String),
    Test(String),
    Example(String),
    Bench(String),
}

/// Where a file is in its package.
struct Place {
    package: PathBuf,
    target: Target,
    /// Its module in its target: empty for the root, `["shapes", "circle"]`.
    module: Vec<String>,
}

/// The runnables of a file in `src`, its text.
pub fn of(path: &Path, src: &str, file: &File, script: bool) -> Vec<Runnable> {
    let line_start = |at: usize| src[..at.min(src.len())].rfind('\n').map_or(0, |i| i + 1);
    let main = file.items.iter().find(|item| matches!(&item.kind, ItemKind::Fn(f) if f.name == "main"));
    if script {
        // `rim run` runs the file as it is: its statements, or its `main`.
        let Some(start) = file.script.first().map(|s| s.span.start).or(main.map(|m| keyword_line(src, m.span.start))) else {
            return Vec::new();
        };
        let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str())) else { return Vec::new() };
        return vec![Runnable {
            test: false,
            at: line_start(start),
            label: format!("rim run {name}"),
            cwd: dir.to_path_buf(),
            args: vec!["run".into(), name.into()],
            test_path: None,
        }];
    }
    let Some(place) = place(path) else { return Vec::new() };
    let mut out = Vec::new();
    if let Some(main) = main
        && place.module.is_empty()
    {
        let args: Option<Vec<String>> = match &place.target {
            // `src/lib.rim` is no program, though it may have a `main`.
            Target::LibOrBin if path.file_stem().is_some_and(|s| s == "main") => Some(vec!["run".into()]),
            Target::Bin(name) => Some(vec!["run".into(), "--bin".into(), name.clone()]),
            Target::Example(name) => Some(vec!["run".into(), "--example".into(), name.clone()]),
            _ => None,
        };
        if let Some(args) = args {
            out.push(Runnable {
                test: false,
                at: keyword_line(src, main.span.start),
                label: format!("rim {}", args.join(" ")),
                cwd: place.package.clone(),
                args,
                test_path: None,
            });
        }
    }
    let target_args = target_args(&place.target);
    for test in rustim::emit::test_functions(file) {
        let path = place.module.iter().chain(&test.path).cloned().collect::<Vec<_>>().join("::");
        let mut args = vec!["test".to_string()];
        args.extend(target_args.iter().cloned());
        args.extend([path.clone(), "--".into(), "--exact".into()]);
        out.push(Runnable {
            test: true,
            at: keyword_line(src, test.span.start),
            label: format!("test {}", quoted(&test.name)),
            cwd: place.package.clone(),
            args,
            test_path: Some(path),
        });
    }
    out.sort_by_key(|r| r.at);
    out
}

/// The options of `cargo test` that choose a target.
fn target_args(target: &Target) -> Vec<String> {
    match target {
        Target::LibOrBin => Vec::new(),
        Target::Bin(name) => vec!["--bin".into(), name.clone()],
        Target::Test(name) => vec!["--test".into(), name.clone()],
        Target::Example(name) => vec!["--example".into(), name.clone()],
        Target::Bench(name) => vec!["--bench".into(), name.clone()],
    }
}

/// A place that `rim test` takes where a test's name would go: `FILE.rim`
/// for the tests written in a file, `FILE.rim:LINE` for the test written
/// over a line of it, counted from 1. `None` for a name or an option.
pub fn location(arg: &str) -> Option<(PathBuf, Option<usize>)> {
    if arg.starts_with('-') {
        return None;
    }
    if let Some((file, line)) = arg.rsplit_once(':')
        && file.ends_with(".rim")
        && !line.is_empty()
        && line.bytes().all(|b| b.is_ascii_digit())
    {
        return Some((PathBuf::from(file), Some(line.parse().ok()?)));
    }
    arg.ends_with(".rim").then(|| (PathBuf::from(arg), None))
}

/// Where the tests of `file` run: the directory of its package, and the
/// options of `cargo test` that choose the target the file is part of.
pub fn test_target(file: &Path) -> Option<(PathBuf, Vec<String>)> {
    let place = place(file)?;
    Some((place.package, target_args(&place.target)))
}

/// The names `cargo test` knows the tests of `file` by: each test written
/// in it, or the one written over `line`, its attributes included.
pub fn test_names(file: &Path, src: &str, parsed: &File, line: Option<usize>) -> Vec<String> {
    let Some(place) = place(file) else { return Vec::new() };
    let lines = line.map(|n| line_span(src, n));
    rustim::emit::test_functions(parsed)
        .into_iter()
        .filter(|test| match lines {
            None => true,
            Some(None) => false,
            Some(Some((start, end))) => test.span.start <= end && start < test.span.end,
        })
        .map(|test| place.module.iter().chain(&test.path).cloned().collect::<Vec<_>>().join("::"))
        .collect()
}

/// Where line `n` of `src` is, counted from 1, without its line break.
fn line_span(src: &str, n: usize) -> Option<(usize, usize)> {
    let mut start = 0;
    for (i, line) in src.split_inclusive('\n').enumerate() {
        if i + 1 == n {
            return Some((start, start + line.trim_end_matches(['\n', '\r']).len()));
        }
        start += line.len();
    }
    None
}

/// The start of the line of an item's keyword: an item's span starts at
/// its attributes and doc comments, which are lines of their own.
fn keyword_line(src: &str, start: usize) -> usize {
    let mut at = src[..start.min(src.len())].rfind('\n').map_or(0, |i| i + 1);
    for line in src[at..].split_inclusive('\n') {
        let text = line.trim_start();
        if !(text.starts_with('@') || text.starts_with("//") || text.is_empty()) {
            break;
        }
        at += line.len();
    }
    at.min(src.len())
}

/// A test's name as a person would write it in a `test` line.
fn quoted(name: &str) -> String {
    format!("{name:?}")
}

/// Where `file` is in its package, as cargo finds the targets of a package
/// by the places of their files. `None` outside the places cargo looks in.
fn place(file: &Path) -> Option<Place> {
    let package = file.ancestors().skip(1).find(|dir| dir.join("Cargo.toml").is_file())?;
    let parts: Vec<String> = file
        .strip_prefix(package)
        .ok()?
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let stem = file.file_stem()?.to_str()?.to_string();
    let (top, inner) = parts.split_first()?;
    let (target, module) = match top.as_str() {
        "src" => match inner {
            [_] if stem == "main" || stem == "lib" => (Target::LibOrBin, Vec::new()),
            [bin, _] if bin == "bin" => (Target::Bin(stem), Vec::new()),
            [bin, name, rest @ ..] if bin == "bin" => (Target::Bin(name.clone()), module_path(rest, &stem)),
            _ => (Target::LibOrBin, module_path(inner, &stem)),
        },
        "tests" | "examples" | "benches" => {
            let (name, module) = match inner {
                [_] => (stem, Vec::new()),
                [name, rest @ ..] => (name.clone(), module_path(rest, &stem)),
                [] => return None,
            };
            let target = match top.as_str() {
                "tests" => Target::Test(name),
                "examples" => Target::Example(name),
                _ => Target::Bench(name),
            };
            (target, module)
        }
        _ => return None,
    };
    Some(Place { package: package.to_path_buf(), target, module })
}

/// The module of a file below a target's directory: `a/b.rim` is `a::b`,
/// `a/mod.rim` is `a`, and `main.rim` there is the target's root.
fn module_path(parts: &[String], stem: &str) -> Vec<String> {
    let dirs = &parts[..parts.len().saturating_sub(1)];
    let mut out = dirs.to_vec();
    match stem {
        "mod" => {}
        "main" | "lib" if dirs.is_empty() => {}
        _ => out.push(stem.to_string()),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn runnables(dir: &Path, rel: &str, src: &str) -> Vec<Runnable> {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let file = rustim::parser::parse(src).unwrap();
        of(&path, src, &file, false)
    }

    #[test]
    fn tests_and_programs_by_where_their_file_is() {
        let dir = std::env::temp_dir().join(format!("rim-runnables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        let src = "fn main()\n  println(\"hi\")\n\n@ignore\ntest \"says hi\"\n  main()\n";

        let found = runnables(&dir, "src/main.rim", src);
        let args: Vec<String> = found.iter().map(|r| r.args.join(" ")).collect();
        assert_eq!(args, ["run", "test rim_tests::says_hi -- --exact"]);
        assert_eq!(found[1].at, src.find("test \"").unwrap(), "the line of the keyword, below its attributes");
        assert_eq!(found[1].label, "test \"says hi\"");
        assert_eq!(found[1].cwd, dir);

        let found = runnables(&dir, "src/shapes/circle.rim", src);
        let args: Vec<String> = found.iter().map(|r| r.args.join(" ")).collect();
        assert_eq!(args, ["test shapes::circle::rim_tests::says_hi -- --exact"], "a module's `main` is no program");

        let found = runnables(&dir, "src/bin/tool/main.rim", src);
        let args: Vec<String> = found.iter().map(|r| r.args.join(" ")).collect();
        assert_eq!(args, ["run --bin tool", "test --bin tool rim_tests::says_hi -- --exact"]);

        let found = runnables(&dir, "tests/api/helpers/mod.rim", src);
        let args: Vec<String> = found.iter().map(|r| r.args.join(" ")).collect();
        assert_eq!(args, ["test --test api helpers::rim_tests::says_hi -- --exact"]);

        assert!(runnables(&dir, "build.rim", src).is_empty(), "a build script runs no test");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_place_names_the_tests_written_there() {
        assert_eq!(location("src/shapes.rim:12"), Some((PathBuf::from("src/shapes.rim"), Some(12))));
        assert_eq!(location("src/shapes.rim"), Some((PathBuf::from("src/shapes.rim"), None)));
        assert_eq!(location(r"C:\p\src\shapes.rim:3"), Some((PathBuf::from(r"C:\p\src\shapes.rim"), Some(3))));
        assert_eq!(location(r"C:\p\src\shapes.rim"), Some((PathBuf::from(r"C:\p\src\shapes.rim"), None)));
        for arg in ["area", "shapes::rim_tests::area", "--lib", "src/shapes.rs:12", "src/shapes.rim:", "src/shapes.rim:x"] {
            assert_eq!(location(arg), None, "{arg}");
        }

        let dir = std::env::temp_dir().join(format!("rim-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"app\"\n").unwrap();
        let src = [
            "fn area() -> u8 = 1",  // 1
            "",                     // 2
            "@ignore",              // 3
            "test \"area\"",        // 4
            "  assert(area() == 1)", // 5
            "",                     // 6
            "mod inner",            // 7
            "  test \"area\"",      // 8
            "    assert(true)",     // 9
        ]
        .join("\n")
            + "\n";
        let file = rustim::parser::parse(&src).unwrap();
        let shapes = dir.join("src/shapes.rim");
        let names = |line| test_names(&shapes, &src, &file, line);
        assert_eq!(names(None), ["shapes::rim_tests::area_test", "shapes::inner::rim_tests::area"]);
        for line in [3, 4, 5] {
            assert_eq!(names(Some(line)), ["shapes::rim_tests::area_test"], "line {line}");
        }
        for line in [8, 9] {
            assert_eq!(names(Some(line)), ["shapes::inner::rim_tests::area"], "line {line}");
        }
        for line in [0, 1, 2, 6, 7, 10] {
            assert!(names(Some(line)).is_empty(), "line {line}");
        }

        assert_eq!(test_target(&shapes), Some((dir.clone(), vec![])));
        assert_eq!(test_target(&dir.join("tests/api.rim")), Some((dir.clone(), vec!["--test".into(), "api".into()])));
        assert_eq!(test_target(&dir.join("build.rim")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
