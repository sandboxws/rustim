//! Turns a Rustim project into an ordinary Cargo package.
//!
//! A Rustim project is a normal Cargo package whose sources are `.rim` files.
//! Building it means writing a "shadow" package (by default in `target/rim/`)
//! where every `.rim` file has become a `.rs` file, and running cargo there.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use rustim::SourceMap;
use toml_edit::{DocumentMut, Item, TableLike};

/// The directories of a package that hold source files.
const SOURCE_DIRS: &[&str] = &["src", "tests", "examples", "benches"];

pub struct Generated {
    /// Path of the generated file relative to the shadow package, e.g. `src/main.rs`.
    pub rs_rel: PathBuf,
    /// Path of the `.rim` file as shown to the user.
    pub display_path: String,
    pub source: String,
    pub map: SourceMap,
}

pub struct Project {
    pub root: PathBuf,
    pub shadow: PathBuf,
    pub files: Vec<Generated>,
}

impl Project {
    /// Find the generated file that rustc calls `file_name`.
    pub fn generated(&self, file_name: &str) -> Option<&Generated> {
        let path = Path::new(file_name);
        let rel = path.strip_prefix(&self.shadow).unwrap_or(path);
        self.files.iter().find(|g| g.rs_rel == rel)
    }
}

pub type Failure = String;

/// Walk up from `start` to the nearest directory holding a `Cargo.toml`.
pub fn find_root(start: &Path) -> Result<PathBuf, Failure> {
    let start = fs::canonicalize(start).map_err(|e| format!("cannot open {}: {e}", start.display()))?;
    let mut dir: &Path = &start;
    loop {
        if dir.join("Cargo.toml").is_file() {
            return Ok(dir.to_path_buf());
        }
        match dir.parent() {
            Some(p) => dir = p,
            None => {
                return Err(format!(
                    "no Cargo.toml found in {} or any parent directory (create a project with `rim new <name>`)",
                    start.display()
                ));
            }
        }
    }
}

fn write_if_changed(path: &Path, contents: &[u8]) -> Result<(), Failure> {
    if fs::read(path).map(|old| old == contents).unwrap_or(false) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// Every `.rim` file of the project at `root`.
pub fn rim_files(root: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for dir in SOURCE_DIRS {
        walk(&root.join(dir), &mut all);
    }
    all.push(root.join("build.rim"));
    all.retain(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("rim"));
    all
}

/// Format generated Rust for people to read.
///
/// rustfmt is preferred because it keeps comments. Without it the code is
/// formatted in-process, which drops them. If neither can parse the input
/// (a Rustim bug that rustc will then report) the text is returned as is.
pub fn prettify(rust: &str) -> String {
    if let Some(formatted) = rustfmt(rust) {
        return formatted;
    }
    // The in-process formatter panics on the few constructs it does not know.
    match syn::parse_file(rust) {
        Ok(file) => std::panic::catch_unwind(|| prettyplease::unparse(&file)).unwrap_or_else(|_| rust.to_string()),
        Err(_) => rust.to_string(),
    }
}

fn rustfmt(rust: &str) -> Option<String> {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new("rustfmt")
        .args(["--edition", "2024", "--emit", "stdout"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    // Write from a thread so a full pipe cannot block both sides.
    let mut stdin = child.stdin.take()?;
    let input = rust.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output().ok()?;
    writer.join().ok()?.ok()?;
    let formatted = String::from_utf8(out.stdout).ok().filter(|s| !s.trim().is_empty())?;
    // rustfmt can report an internal error (some comment layouts trigger
    // one) and still print usable output, so judge the output itself.
    if out.status.success() || syn::parse_file(&formatted).is_ok() {
        Some(formatted)
    } else {
        None
    }
}

/// Generate the shadow package for the project at `root` into `shadow`.
///
/// With `eject` set the output is meant to be kept: the Rust is formatted and
/// the manifest is not marked as its own workspace.
pub fn generate(root: &Path, shadow: &Path, eject: bool) -> Result<Project, Vec<Failure>> {
    let mut failures = Vec::new();
    let mut files = Vec::new();
    let mut expected: HashSet<PathBuf> = HashSet::new();

    let mut sources = Vec::new();
    for dir in SOURCE_DIRS {
        walk(&root.join(dir), &mut sources);
    }
    for extra in ["build.rim", "build.rs"] {
        let p = root.join(extra);
        if p.is_file() {
            sources.push(p);
        }
    }

    for path in &sources {
        let rel = path.strip_prefix(root).unwrap().to_path_buf();
        let display = rel.display().to_string();
        if path.extension().and_then(|e| e.to_str()) != Some("rim") {
            // Hand-written Rust and other assets are carried over unchanged.
            match fs::read(path) {
                Ok(bytes) => {
                    if let Err(e) = write_if_changed(&shadow.join(&rel), &bytes) {
                        failures.push(e);
                    }
                    expected.insert(rel);
                }
                Err(e) => failures.push(format!("cannot read {display}: {e}")),
            }
            continue;
        }
        let rs_rel = rel.with_extension("rs");
        if root.join(&rs_rel).exists() {
            failures.push(format!("both {display} and {} exist; keep one", rs_rel.display()));
            continue;
        }
        let source = match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("cannot read {display}: {e}"));
                continue;
            }
        };
        match rustim::compile(&source) {
            Ok(output) => {
                let text = if eject { prettify(&output.rust) } else { output.rust };
                if let Err(e) = write_if_changed(&shadow.join(&rs_rel), text.as_bytes()) {
                    failures.push(e);
                }
                expected.insert(rs_rel.clone());
                files.push(Generated { rs_rel, display_path: display, source, map: output.map });
            }
            Err(diag) => {
                crate::report::syntax_error(&display, &source, &diag);
                failures.push(format!("{display} has a syntax error"));
            }
        }
    }

    // Remove files left over from sources that no longer exist.
    for dir in SOURCE_DIRS {
        let mut existing = Vec::new();
        walk(&shadow.join(dir), &mut existing);
        for path in existing {
            let rel = path.strip_prefix(shadow).unwrap().to_path_buf();
            if !expected.contains(&rel) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    match manifest(root, eject) {
        Ok(text) => {
            if let Err(e) = write_if_changed(&shadow.join("Cargo.toml"), text.as_bytes()) {
                failures.push(e);
            }
        }
        Err(e) => failures.push(e),
    }

    let lock = root.join("Cargo.lock");
    if lock.is_file()
        && let Ok(bytes) = fs::read(&lock) {
            let _ = write_if_changed(&shadow.join("Cargo.lock"), &bytes);
        }

    if failures.is_empty() {
        Ok(Project { root: root.to_path_buf(), shadow: shadow.to_path_buf(), files })
    } else {
        Err(failures)
    }
}

/// Copy the lock file cargo wrote in the shadow package back to the project.
pub fn sync_lock(project: &Project) {
    if let Ok(bytes) = fs::read(project.shadow.join("Cargo.lock")) {
        let _ = write_if_changed(&project.root.join("Cargo.lock"), &bytes);
    }
}

fn absolutize(root: &Path, item: &mut Item) {
    if let Some(p) = item.as_str() {
        let path = Path::new(p);
        if path.is_relative() {
            *item = toml_edit::value(root.join(path).display().to_string());
        }
    }
}

fn rim_to_rs(item: &mut Item) {
    if let Some(p) = item.as_str()
        && let Some(stem) = p.strip_suffix(".rim") {
            *item = toml_edit::value(format!("{stem}.rs"));
        }
}

/// Path dependencies are relative to the project, which the shadow package is not.
fn fix_dependency_tables(root: &Path, table: &mut dyn TableLike) {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(deps) = table.get_mut(section).and_then(|i| i.as_table_like_mut()) else { continue };
        for (_, dep) in deps.iter_mut() {
            if let Some(dep) = dep.as_table_like_mut()
                && let Some(path) = dep.get_mut("path") {
                    absolutize(root, path);
                }
        }
    }
}

fn manifest(root: &Path, eject: bool) -> Result<String, Failure> {
    let path = root.join("Cargo.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("invalid Cargo.toml: {e}"))?;

    if doc.get("workspace").and_then(|w| w.get("members")).is_some() {
        return Err("Cargo workspaces are not supported yet: run rim inside a single package".into());
    }
    if text.contains("workspace = true") {
        return Err("settings inherited with `workspace = true` are not supported yet".into());
    }

    fix_dependency_tables(root, doc.as_table_mut());
    if let Some(targets) = doc.get_mut("target").and_then(|i| i.as_table_like_mut()) {
        for (_, target) in targets.iter_mut() {
            if let Some(t) = target.as_table_like_mut() {
                fix_dependency_tables(root, t);
            }
        }
    }
    if let Some(patches) = doc.get_mut("patch").and_then(|i| i.as_table_like_mut()) {
        for (_, registry) in patches.iter_mut() {
            let Some(registry) = registry.as_table_like_mut() else { continue };
            for (_, dep) in registry.iter_mut() {
                if let Some(path) = dep.as_table_like_mut().and_then(|d| d.get_mut("path")) {
                    absolutize(root, path);
                }
            }
        }
    }

    if let Some(package) = doc.get_mut("package").and_then(|i| i.as_table_like_mut())
        && let Some(build) = package.get_mut("build") {
            rim_to_rs(build);
        }
    if let Some(lib) = doc.get_mut("lib").and_then(|i| i.as_table_like_mut())
        && let Some(p) = lib.get_mut("path") {
            rim_to_rs(p);
        }
    for section in ["bin", "example", "test", "bench"] {
        if let Some(targets) = doc.get_mut(section).and_then(|i| i.as_array_of_tables_mut()) {
            for t in targets.iter_mut() {
                if let Some(p) = t.get_mut("path") {
                    rim_to_rs(p);
                }
            }
        }
    }

    // The shadow package lives under `target/`, possibly inside someone else's
    // workspace. An empty `[workspace]` table makes it stand alone.
    if !eject && doc.get("workspace").is_none() {
        doc["workspace"] = toml_edit::table();
    }
    Ok(doc.to_string())
}
