//! What can be run from a `.rim` file: each of its tests, its `fn main`,
//! and the file itself when it is a single-file program. The language
//! server shows each as a code lens over the line it is written on, and
//! gives the list to an editor that asks for it (`rim/runnables`), so that
//! no editor has to know how tests are named.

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
    let target_args: Vec<String> = match &place.target {
        Target::LibOrBin => Vec::new(),
        Target::Bin(name) => vec!["--bin".into(), name.clone()],
        Target::Test(name) => vec!["--test".into(), name.clone()],
        Target::Example(name) => vec!["--example".into(), name.clone()],
        Target::Bench(name) => vec!["--bench".into(), name.clone()],
    };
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
}
