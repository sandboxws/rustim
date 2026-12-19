//! Turns a Rustim project into an ordinary Cargo project.
//!
//! A Rustim project is a normal Cargo package, or a workspace of packages,
//! whose sources are `.rim` files. Building it means writing a "shadow" copy
//! (by default in `target/rim/`) where every `.rim` file has become a `.rs`
//! file, and running cargo there. The shadow copy mirrors the layout of the
//! project, so paths between the packages of a workspace stay as written.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

use rustim::SourceMap;
use toml_edit::{DocumentMut, Item, TableLike};

/// The directories of a package that hold source files.
const SOURCE_DIRS: &[&str] = &["src", "tests", "examples", "benches"];

/// Where Rustim packages from outside the project are placed in the shadow copy.
const EXTERNAL_DIR: &str = "path-deps";

pub struct Generated {
    /// Path of the generated file relative to the shadow root, e.g. `src/main.rs`.
    pub rs_rel: PathBuf,
    /// The directory of its package, relative to the shadow root, and the
    /// package's name.
    pub package_dir: PathBuf,
    pub package: Option<String>,
    /// Path of the `.rim` file as shown to the user, relative to the project root.
    pub display_path: String,
    /// Where the `.rim` file is.
    pub rim_path: PathBuf,
    pub source: String,
    /// The Rust it was translated to, as rustc sees it.
    pub rust: String,
    pub map: SourceMap,
}

/// A directory with a `Cargo.toml`: a package, or the root of a workspace.
#[derive(Clone)]
pub struct Unit {
    /// Where it really is.
    pub dir: PathBuf,
    /// Where it goes, relative to the shadow root.
    pub shadow_rel: PathBuf,
    /// The package name. `None` for a workspace root that is not a package.
    pub name: Option<String>,
}

/// The packages that are built together.
#[derive(Clone)]
pub struct Layout {
    /// The workspace root, or the directory of a package that stands alone.
    pub root: PathBuf,
    /// The root comes first, then the workspace members, then Rustim packages
    /// outside the root that are used through a `path` dependency.
    pub units: Vec<Unit>,
    /// The unit the command was started in.
    pub start: usize,
}

pub struct Project {
    pub root: PathBuf,
    pub shadow: PathBuf,
    /// The directory in the shadow copy that cargo runs in.
    pub cwd: PathBuf,
    /// The name of the package the command was started in, if it was in one.
    pub package: Option<String>,
    pub files: Vec<Generated>,
    /// Whether a manifest sets `harness` for a target: its tests may then
    /// be run by something other than Rust's own test runner.
    pub own_harness: bool,
}

impl Project {
    /// Find the generated file that rustc calls `file_name`.
    pub fn generated(&self, file_name: &str) -> Option<&Generated> {
        let path = Path::new(file_name);
        // rustc names files relative to the directory cargo ran it in: the
        // shadow root for workspace members, and absolute otherwise.
        let rel = path.strip_prefix(&self.shadow).unwrap_or(path);
        self.files.iter().find(|g| g.rs_rel == rel)
    }
}

impl Project {
    /// The names the generated files go by in what a program prints: from
    /// the shadow root, and from their package's directory.
    pub fn file_names(&self) -> Vec<String> {
        let mut names: Vec<String> = Vec::new();
        for g in &self.files {
            names.push(path_text(&g.rs_rel));
            if let Ok(in_package) = g.rs_rel.strip_prefix(&g.package_dir) {
                names.push(path_text(in_package));
            }
        }
        names
    }

    /// rustc names a file in the words of some messages too: "consider
    /// adding a `main` function to `src/main.rs`", or "to create the
    /// module `gone`, create file \"src/gone.rs\"". A generated file is
    /// named as the `.rim` file it was generated from, and a file to write
    /// among them as the `.rim` file to write.
    pub fn rename_quoted(&self, text: &str) -> String {
        if !text.contains(".rs`") && !text.contains(".rs\"") {
            return text.to_string();
        }
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(open) = rest.find(['`', '"']) {
            let quote = &rest[open..open + 1];
            let Some(len) = rest[open + 1..].find(quote) else { break };
            let inner = &rest[open + 1..open + 1 + len];
            out.push_str(&rest[..=open]);
            match self.rim_name(inner) {
                Some(name) => out.push_str(&name),
                None => out.push_str(inner),
            }
            out.push_str(quote);
            rest = &rest[open + len + 2..];
        }
        out.push_str(rest);
        out
    }

    /// The name to show for a `.rs` file that rustc names in words.
    fn rim_name(&self, rust: &str) -> Option<String> {
        if !rust.ends_with(".rs") {
            return None;
        }
        let path = Path::new(rust);
        let in_package = |g: &Generated| g.rs_rel.strip_prefix(&g.package_dir).ok().map(Path::to_path_buf);
        if let Some(g) = self.files.iter().find(|g| g.rs_rel == path) {
            return Some(g.display_path.clone());
        }
        // From inside its package, when no other package has one of that name.
        let named: Vec<&Generated> = self.files.iter().filter(|g| in_package(g).as_deref() == Some(path)).collect();
        if let [g] = named[..] {
            return Some(g.display_path.clone());
        }
        // A file not yet written, next to generated files: `src/gone.rs`,
        // or `src/gone/mod.rs`.
        let parent = path.parent()?;
        let dir = if path.file_name()? == "mod.rs" { parent.parent()? } else { parent };
        let g = self.files.iter().find(|g| g.rs_rel.parent() == Some(dir))?;
        // Shown from where its package's files are shown from.
        let shown = in_package(g)?.with_extension("rim");
        let prefix = g.display_path.strip_suffix(path_text(&shown).as_str())?;
        Some(format!("{prefix}{}", path_text(&path.strip_prefix(&g.package_dir).ok()?.with_extension("rim"))))
    }

    /// rustc names some things by where they are, as in
    /// `{closure@src/main.rs:3:13: 3:16}`. Rewrite such positions in
    /// generated files as positions in the `.rim` files.
    pub fn relocate(&self, text: &str) -> String {
        // A file is named from the shadow root; and a test, which cargo runs
        // in the directory of its package, names the files of that package
        // from there in a backtrace: `at ./src/lib.rs:14:21`.
        let mut files: Vec<(String, &Generated, bool)> = Vec::new();
        for g in &self.files {
            files.push((path_text(&g.rs_rel), g, false));
            if let Ok(in_package) = g.rs_rel.strip_prefix(&g.package_dir) {
                files.push((path_text(in_package), g, true));
            }
        }
        files.sort_by_key(|(name, _, _)| std::cmp::Reverse(name.len()));
        let same_name = |name: &str| files.iter().filter(|(n, _, in_package)| *in_package && n == name).count();
        let mut out = text.to_string();
        let in_path = |c: char| c.is_alphanumeric() || matches!(c, '/' | '_' | '-' | '.' | '\\' | ':');
        // A backtrace names a file in full, or from the directory the
        // program runs in (`./target/rim/src/main.rs`).
        let shadow = canonical(&self.shadow).ok();
        let leads_to_shadow = |prefix: &str| {
            let dir = Path::new(prefix);
            let dir = if dir.is_absolute() { dir.to_path_buf() } else { std::env::current_dir().unwrap_or_default().join(dir) };
            shadow.is_some() && canonical(dir).ok() == shadow
        };
        // rustc, and the programs it builds, write a path with `\` on
        // Windows: each file is looked for as it is written there too.
        let spellings: Vec<(String, &str, &Generated, bool)> = files
            .iter()
            .flat_map(|(name, g, in_package)| {
                let windows = name.replace('/', "\\");
                let both = if windows == *name { vec![windows] } else { vec![name.clone(), windows] };
                both.into_iter().map(move |spelling| (spelling, name.as_str(), *g, *in_package))
            })
            .collect();
        for (spelling, name, g, in_package) in &spellings {
            let (name, g) = (*name, *g);
            let mut from = 0;
            while let Some(found) = out[from..].find(spelling.as_str()) {
                let mut at = from + found;
                let end = at + spelling.len();
                from = end;
                let before = &out[..at];
                let prefix = &before[before.trim_end_matches(in_path).len()..];
                if *in_package {
                    // Several packages may have a `src/lib.rs`: the frame's
                    // function, on the line before, names its crate.
                    if !matches!(prefix, "./" | ".\\") {
                        continue;
                    }
                    let frame = before[..before.trim_end().rfind('\n').unwrap_or(0)].rsplit('\n').next().unwrap_or("");
                    let crate_name = frame_crate(frame);
                    let ours = g.package.as_deref().map(|p| p.replace('-', "_"));
                    let named = crate_name.is_some() && crate_name == ours;
                    let others_named = files.iter().any(|(n, other, ip)| {
                        *ip && n == name && other.package.as_deref().map(|p| p.replace('-', "_")) == crate_name
                    });
                    if !named && (same_name(name) > 1 || others_named) {
                        continue;
                    }
                    at -= prefix.len();
                } else if !prefix.is_empty() {
                    // Part of a longer path, which may be another file.
                    if !prefix.ends_with(['/', '\\']) {
                        continue;
                    }
                    // The path may have spaces in it (`/home/me/my project/`):
                    // look back over each space on the line for where it starts.
                    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
                    let mut start = at - prefix.len();
                    let found = loop {
                        if leads_to_shadow(&out[start..at]) {
                            break Some(start);
                        }
                        let back = &out[line_start..start];
                        let spaced = back.trim_end_matches(' ');
                        let word = spaced.trim_end_matches(in_path).len();
                        if spaced.len() == back.len() || word == spaced.len() {
                            break None;
                        }
                        start = line_start + word;
                    };
                    let Some(start) = found else { continue };
                    at = start;
                }
                let (replacement, used) = if let Some((start, len)) = position_after(&out[end..]) {
                    // A position that is not in the code, such as one rustdoc
                    // counts inside a doc test, is left as it is.
                    let Some(position) = g.source_position(start, false) else { continue };
                    let mut replacement = format!("{}:{position}", g.display_path);
                    let mut used = len;
                    // An end position may follow: `: 3:16`.
                    if let Some(rest) = out[end + len..].strip_prefix(": ")
                        && let Some((stop, stop_len)) = position_after(&format!(":{rest}"))
                        && let Some(position) = g.source_position(stop, true)
                    {
                        replacement.push_str(&format!(": {position}"));
                        used += 1 + stop_len;
                    }
                    (replacement, used)
                } else if let Some((line, len)) = line_after(&out[end..]) {
                    // A backtrace built with MSVC names a line and no column.
                    let Some(line) = g.source_line(line) else { continue };
                    (format!("{}:{line}", g.display_path), len)
                } else {
                    continue;
                };
                out.replace_range(at..end + used, &replacement);
                from = at + replacement.len();
            }
        }
        out
    }
}

/// The crate of the function a line of a backtrace names:
/// `   3: app::rim_tests::adds` is in `app`, and so is
/// `<app::Shape as core::fmt::Debug>::fmt`.
fn frame_crate(line: &str) -> Option<String> {
    let (number, function) = line.trim_start().split_once(": ")?;
    if number.is_empty() || !number.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let function = function.trim_start_matches('<');
    let name = &function[..function.find("::")?];
    name.chars().all(|c| c.is_alphanumeric() || c == '_').then(|| name.to_string())
}

/// The program that `cargo run` runs in `package`, or in the package the
/// command was started in, when none is named: its `default-run`.
pub fn default_run(project: &Project, package: Option<&str>) -> Option<String> {
    let dir = match package {
        Some(p) if project.package.as_deref() != Some(p) => {
            project.shadow.join(&project.files.iter().find(|g| g.package.as_deref() == Some(p))?.package_dir)
        }
        _ => project.cwd.clone(),
    };
    let doc: DocumentMut = fs::read_to_string(dir.join("Cargo.toml")).ok()?.parse().ok()?;
    doc.get("package")?.get("default-run")?.as_str().map(str::to_string)
}

/// Parse `:line:column` at the start of `text`. Returns the position and
/// how much text it took.
fn position_after(text: &str) -> Option<((usize, usize), usize)> {
    let rest = text.strip_prefix(':')?;
    let line_len = rest.chars().take_while(char::is_ascii_digit).count();
    let after = rest[line_len..].strip_prefix(':')?;
    let column_len = after.chars().take_while(char::is_ascii_digit).count();
    let position = (rest[..line_len].parse().ok()?, after[..column_len].parse().ok()?);
    Some((position, 2 + line_len + column_len))
}

/// The line at the start of `text`, `:14`, as a position with no column
/// is written, and the length of that.
fn line_after(text: &str) -> Option<(usize, usize)> {
    let rest = text.strip_prefix(':')?;
    let len = rest.chars().take_while(char::is_ascii_digit).count();
    Some((rest[..len].parse().ok()?, 1 + len))
}

impl Generated {
    /// Translate a line and column of the generated Rust to `line:column`
    /// in the `.rim` file. `end` says the position closes a range, which
    /// maps to the end of what it belongs to.
    ///
    /// None for a position that is not in the code: past the end of its
    /// line, in a comment, or in nothing that was emitted from the source.
    /// rustdoc gives such positions for a doc test, counted inside its code.
    fn source_position(&self, (line, column): (usize, usize), end: bool) -> Option<String> {
        let text = self.rust.split_inclusive('\n').nth(line.checked_sub(1)?)?;
        let line_start: usize = self.rust.split_inclusive('\n').take(line - 1).map(str::len).sum();
        let code = text.trim_end_matches(['\n', '\r']);
        let column = column.checked_sub(1)?;
        if column > code.chars().count() || code.trim_start().starts_with("//") {
            return None;
        }
        let at = line_start + code.chars().take(column).map(char::len_utf8).sum::<usize>();
        // At the start of a name, or with `end` at its end, the name is
        // what is meant, not the node around it: the function, for its name.
        let word = rustim::sourcemap::word_at(&self.rust, at).filter(|&(s, e)| if end { e == at } else { s == at });
        let span = match word {
            Some((s, e)) => self.map.locate(&self.source, &self.rust, s, e),
            None => self.map.locate(&self.source, &self.rust, at, at),
        }?;
        let (line, column) = rustim::line_col(&self.source, if end { span.end } else { span.start });
        Some(format!("{line}:{column}"))
    }

    /// Translate a line of the generated Rust, given with no column, to the
    /// line in the `.rim` file that its first code comes from. None for a
    /// line with no code.
    fn source_line(&self, line: usize) -> Option<String> {
        let text = self.rust.split_inclusive('\n').nth(line.checked_sub(1)?)?;
        let indent = text.chars().take_while(|c| matches!(c, ' ' | '\t')).count();
        let position = self.source_position((line, indent + 1), false)?;
        Some(position.split_once(':')?.0.to_string())
    }
}

pub type Failure = String;

/// Called for each `.rim` file that does not parse, with the file's path,
/// the path to show, its text and the error.
pub type OnSyntaxError<'a> = &'a mut dyn FnMut(&Path, &str, &str, &rustim::Diag);

impl Layout {
    /// The unit that the file at `path` belongs to: the deepest one above it.
    fn unit_of(&self, path: &Path) -> Option<&Unit> {
        self.units.iter().filter(|u| path.starts_with(&u.dir)).max_by_key(|u| u.dir.components().count())
    }

    /// Where the Rust generated for a `.rim` file is written in the shadow copy.
    pub fn shadow_path(&self, shadow: &Path, rim: &Path) -> Option<PathBuf> {
        let unit = self.unit_of(rim)?;
        Some(shadow.join(&unit.shadow_rel).join(rim.strip_prefix(&unit.dir).ok()?).with_extension("rs"))
    }

    /// The project file that a file in the shadow copy stands for: the
    /// `.rim` file it was generated from, or the file it is a copy of.
    pub fn source_path(&self, shadow: &Path, file: &Path) -> Option<PathBuf> {
        let rel = file.strip_prefix(shadow).ok()?;
        let unit = self
            .units
            .iter()
            .filter(|u| rel.starts_with(&u.shadow_rel))
            .max_by_key(|u| u.shadow_rel.components().count())?;
        let real = unit.dir.join(rel.strip_prefix(&unit.shadow_rel).ok()?);
        let rim = real.with_extension("rim");
        if rim.is_file() { Some(rim) } else { real.is_file().then_some(real) }
    }
}

/// Walk up from `start` to the nearest directory holding a `Cargo.toml`.
pub fn find_root(start: &Path) -> Result<PathBuf, Failure> {
    let start = canonical(start).map_err(|e| format!("cannot open {}: {e}", start.display()))?;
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

/// Resolve `.` and `..` without touching the file system.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The path that leads from the directory `from` to `to`. Both are absolute.
fn relative(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<Component> = from.components().collect();
    let to: Vec<Component> = to.components().collect();
    let shared = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in shared..from.len() {
        out.push("..");
    }
    for part in &to[shared..] {
        out.push(part);
    }
    out
}

/// A path as Windows gives it from `canonicalize`, `\\?\C:\work\app`, in
/// the form that people and other programs take: `C:\work\app`. A UNC
/// path, `\\?\UNC\server\share`, is `\\server\share`. None for other text.
pub fn strip_verbatim(text: &str) -> Option<String> {
    let rest = text.strip_prefix(r"\\?\")?;
    if let Some(unc) = rest.strip_prefix(r"UNC\") {
        return Some(format!(r"\\{unc}"));
    }
    let b = rest.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| rest.to_string())
}

/// `fs::canonicalize`, without the `\\?\` it puts before a path on
/// Windows: as text with `/`, that is `//?/C:/...`, which is no path to
/// cargo in a manifest, nor in a URI to an editor or to rust-analyzer.
pub fn canonical(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let full = fs::canonicalize(path)?;
    Ok(full.to_str().and_then(strip_verbatim).map(PathBuf::from).unwrap_or(full))
}

/// A path as `rim` shows it, with `/` on every system, as positions in
/// messages are.
pub fn path_text(path: &Path) -> String {
    let text = path.display().to_string().replace('\\', "/");
    if text.is_empty() { ".".to_string() } else { text }
}

fn load(dir: &Path) -> Result<DocumentMut, Failure> {
    let path = dir.join("Cargo.toml");
    let text = fs::read_to_string(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    text.parse().map_err(|e| format!("invalid {}: {e}", path.display()))
}

/// The edition of the language that this `rim` reads. A package says which
/// one it is written in with
///
/// ```toml
/// [package.metadata.rustim]
/// edition = "1"
/// ```
///
/// so that a later edition can change the syntax without changing what
/// this package means. A package that does not say is of the first edition.
pub const EDITION: &str = "1";

/// The edition a manifest asks for, if it is not one that is known.
fn unknown_edition(doc: &DocumentMut) -> Option<String> {
    let edition = doc.get("package")?.get("metadata")?.get("rustim")?.get("edition")?;
    let asked = match edition.as_value()? {
        toml_edit::Value::String(text) => text.value().trim().to_string(),
        toml_edit::Value::Integer(number) => number.value().to_string(),
        other => other.to_string().trim().to_string(),
    };
    (asked != EDITION).then_some(asked)
}

/// Stop if `file` is in a package of an edition this rim does not read.
pub fn check_file_edition(file: &Path) -> Result<(), Failure> {
    let file = canonical(file).unwrap_or_else(|_| file.to_path_buf());
    for dir in file.ancestors().skip(1) {
        if dir.join("Cargo.toml").is_file() {
            let doc = load(dir)?;
            return if doc.contains_key("package") { check_edition(dir, &doc) } else { Ok(()) };
        }
    }
    Ok(())
}

fn check_edition(dir: &Path, doc: &DocumentMut) -> Result<(), Failure> {
    match unknown_edition(doc) {
        Some(asked) => Err(format!(
            "{} is written in edition {asked} of Rustim (`[package.metadata.rustim] edition`), and this rim reads edition {EDITION}: a newer rim is needed",
            dir.join("Cargo.toml").display()
        )),
        None => Ok(()),
    }
}

/// How much one of Rustim's own lints matters to a package.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    Allow,
    Warn,
    Deny,
}

/// The levels that the package `file` is in sets for Rustim's lints, by
/// name, in its manifest:
///
/// ```toml
/// [package.metadata.rustim.lints]
/// dense_body = "allow"
/// ```
///
/// A lint it does not name warns.
pub fn lint_levels(file: &Path) -> Result<HashMap<String, Level>, Failure> {
    let file = canonical(file).unwrap_or_else(|_| file.to_path_buf());
    let Some(dir) = file.ancestors().skip(1).find(|dir| dir.join("Cargo.toml").is_file()) else {
        return Ok(HashMap::new());
    };
    let doc = load(dir)?;
    let manifest = dir.join("Cargo.toml");
    let manifest = manifest.display();
    let Some(lints) = doc.get("package").and_then(|p| p.get("metadata")).and_then(|m| m.get("rustim")).and_then(|r| r.get("lints"))
    else {
        return Ok(HashMap::new());
    };
    let Some(lints) = lints.as_table_like() else {
        return Err(format!("{manifest}: `[package.metadata.rustim.lints]` is a table of lints and their levels"));
    };
    let mut levels = HashMap::new();
    for (name, value) in lints.iter() {
        if !rustim::lint::LINTS.contains(&name) {
            let known: Vec<String> = rustim::lint::LINTS.iter().map(|lint| format!("`{lint}`")).collect();
            return Err(format!("{manifest}: Rustim has no lint `{name}`; it has {}", known.join(", ")));
        }
        let level = match value.as_str() {
            Some("allow") => Level::Allow,
            Some("warn") => Level::Warn,
            Some("deny") => Level::Deny,
            _ => return Err(format!("{manifest}: the level of `{name}` is \"allow\", \"warn\" or \"deny\"")),
        };
        levels.insert(name.to_string(), level);
    }
    Ok(levels)
}

/// Whether a package of the shadow copy, at `dir` in it, is one used through
/// a `path` dependency from outside the project.
pub fn is_external(dir: &Path) -> bool {
    dir.starts_with(EXTERNAL_DIR)
}

/// Call `f` on every `path = "..."` of a dependency in a manifest.
fn visit_paths(doc: &mut DocumentMut, f: &mut dyn FnMut(&mut Item)) {
    fn dependencies(table: &mut dyn TableLike, f: &mut dyn FnMut(&mut Item)) {
        for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
            let Some(deps) = table.get_mut(section).and_then(|i| i.as_table_like_mut()) else { continue };
            for (_, dep) in deps.iter_mut() {
                if let Some(path) = dep.as_table_like_mut().and_then(|d| d.get_mut("path")) {
                    f(path);
                }
            }
        }
    }
    dependencies(doc.as_table_mut(), f);
    if let Some(workspace) = doc.get_mut("workspace").and_then(|i| i.as_table_like_mut()) {
        dependencies(workspace, f);
    }
    if let Some(targets) = doc.get_mut("target").and_then(|i| i.as_table_like_mut()) {
        for (_, target) in targets.iter_mut() {
            if let Some(t) = target.as_table_like_mut() {
                dependencies(t, f);
            }
        }
    }
    if let Some(patches) = doc.get_mut("patch").and_then(|i| i.as_table_like_mut()) {
        for (_, registry) in patches.iter_mut() {
            let Some(registry) = registry.as_table_like_mut() else { continue };
            for (_, dep) in registry.iter_mut() {
                if let Some(path) = dep.as_table_like_mut().and_then(|d| d.get_mut("path")) {
                    f(path);
                }
            }
        }
    }
}

/// The directories that the `path` dependencies of a manifest point at.
fn path_dependencies(dir: &Path, doc: &DocumentMut) -> Vec<PathBuf> {
    let mut found = Vec::new();
    visit_paths(&mut doc.clone(), &mut |item| {
        if let Some(p) = item.as_str() {
            found.push(normalize(&dir.join(p)));
        }
    });
    found
}

fn strings(item: Option<&Item>) -> Vec<String> {
    item.and_then(|i| i.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Whether `name` matches `pattern`, where `*` stands for any run of
/// characters and `?` for one.
fn wildcard(pattern: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) = (pattern.chars().collect(), name.chars().collect());
    let (mut i, mut j, mut star, mut mark) = (0, 0, None, 0);
    while j < n.len() {
        if i < p.len() && (p[i] == '?' || p[i] == n[j]) {
            i += 1;
            j += 1;
        } else if i < p.len() && p[i] == '*' {
            star = Some(i);
            mark = j;
            i += 1;
        } else if let Some(s) = star {
            i = s + 1;
            mark += 1;
            j = mark;
        } else {
            return false;
        }
    }
    p[i..].iter().all(|c| *c == '*')
}

/// The directories a `members` entry such as `crates/*` stands for.
fn expand(root: &Path, pattern: &str) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_path_buf()];
    for part in Path::new(pattern).components() {
        let Component::Normal(part) = part else {
            dirs = dirs.iter().map(|d| normalize(&d.join(part))).collect();
            continue;
        };
        let part = part.to_string_lossy();
        if !part.contains(['*', '?']) {
            dirs = dirs.iter().map(|d| d.join(&*part)).collect();
            continue;
        }
        let mut next = Vec::new();
        for dir in &dirs {
            let Ok(entries) = fs::read_dir(dir) else { continue };
            let mut matched: Vec<PathBuf> = entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| wildcard(&part, &n.to_string_lossy())))
                .collect();
            matched.sort();
            next.extend(matched);
        }
        dirs = next;
    }
    dirs.retain(|d| d.join("Cargo.toml").is_file());
    dirs
}

/// The members of the workspace rooted at `root`, not counting the root.
/// As in cargo, these are the `members` entries and every `path` dependency
/// that lives under the root, without what `exclude` names.
fn members(root: &Path, doc: &DocumentMut) -> Result<Vec<PathBuf>, Failure> {
    let workspace = doc.get("workspace");
    let excluded: Vec<PathBuf> = strings(workspace.and_then(|w| w.get("exclude")))
        .iter()
        .map(|e| normalize(&root.join(e)))
        .collect();
    let allowed = |dir: &Path| dir != root && dir.starts_with(root) && !excluded.iter().any(|e| dir.starts_with(e));

    let mut found: Vec<PathBuf> = Vec::new();
    for pattern in strings(workspace.and_then(|w| w.get("members"))) {
        let dirs = expand(root, &pattern);
        if dirs.is_empty() && !pattern.contains(['*', '?']) {
            return Err(format!("workspace member `{pattern}` has no Cargo.toml"));
        }
        for dir in dirs {
            if allowed(&dir) && !found.contains(&dir) {
                found.push(dir);
            }
        }
    }
    let mut pending = path_dependencies(root, doc);
    let mut next = 0;
    loop {
        for dir in std::mem::take(&mut pending) {
            if allowed(&dir) && dir.join("Cargo.toml").is_file() && !found.contains(&dir) {
                found.push(dir);
            }
        }
        let Some(dir) = found.get(next) else { break };
        pending = path_dependencies(dir, &load(dir)?);
        next += 1;
    }
    Ok(found)
}

/// The root of the workspace that the package in `dir` belongs to, or `dir`
/// itself if it stands alone.
fn workspace_root(dir: &Path, doc: &DocumentMut) -> Result<PathBuf, Failure> {
    if doc.get("workspace").is_some() {
        return Ok(dir.to_path_buf());
    }
    if let Some(p) = doc.get("package").and_then(|p| p.get("workspace")).and_then(|w| w.as_str()) {
        return Ok(normalize(&dir.join(p)));
    }
    let mut parent = dir.parent();
    while let Some(up) = parent {
        if up.join("Cargo.toml").is_file() {
            let up_doc = load(up)?;
            if up_doc.get("workspace").is_some() {
                // A workspace above that does not list this package is not
                // its workspace: the package is built on its own.
                let is_member = members(up, &up_doc)?.iter().any(|m| m == dir);
                return Ok(if is_member { up.to_path_buf() } else { dir.to_path_buf() });
            }
        }
        parent = up.parent();
    }
    Ok(dir.to_path_buf())
}

fn has_rim_sources(dir: &Path) -> bool {
    !rim_files_in(dir).is_empty()
}

fn package_name(doc: &DocumentMut) -> Option<String> {
    doc.get("package")?.get("name")?.as_str().map(str::to_string)
}

/// Work out which packages are built together with the one at `start`.
pub fn layout(start: &Path) -> Result<Layout, Failure> {
    let dir = find_root(start)?;
    let doc = load(&dir)?;
    let root = workspace_root(&dir, &doc)?;
    let root_doc = if root == dir { doc } else { load(&root)? };

    let mut units = vec![Unit { dir: root.clone(), shadow_rel: PathBuf::new(), name: package_name(&root_doc) }];
    for member in members(&root, &root_doc)? {
        let name = package_name(&load(&member)?);
        units.push(Unit { shadow_rel: member.strip_prefix(&root).unwrap().to_path_buf(), dir: member, name });
    }
    let Some(start) = units.iter().position(|u| u.dir == dir) else {
        return Err(format!("{} is not a member of the workspace at {}", dir.display(), root.display()));
    };

    // Rustim packages outside the root cannot be used where they are, since
    // cargo needs their Rust. They get a place of their own in the shadow copy.
    let mut next = 0;
    while next < units.len() {
        let unit_dir = units[next].dir.clone();
        next += 1;
        let doc = load(&unit_dir)?;
        // Before anything is read by the wrong rules.
        check_edition(&unit_dir, &doc)?;
        for dep in path_dependencies(&unit_dir, &doc) {
            if units.iter().any(|u| u.dir == dep) || !dep.join("Cargo.toml").is_file() || !has_rim_sources(&dep) {
                continue;
            }
            let slot = external_slot(&units, &dep);
            let name = package_name(&load(&dep)?);
            units.push(Unit { dir: dep, shadow_rel: slot, name });
        }
    }
    Ok(Layout { root, units, start })
}

/// Where a Rustim package outside the root goes in the shadow copy.
fn external_slot(units: &[Unit], dir: &Path) -> PathBuf {
    let base = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "package".into());
    let mut slot = Path::new(EXTERNAL_DIR).join(&base);
    let mut n = 2;
    while units.iter().any(|u| u.shadow_rel == slot) {
        slot = Path::new(EXTERNAL_DIR).join(format!("{base}-{n}"));
        n += 1;
    }
    slot
}

impl Layout {
    /// Where the Rustim package at `dir` is in the shadow copy, relative to
    /// its root. A Rustim package that is not built with the project yet,
    /// which is about to be a dependency, is added as one outside the root.
    /// `None` for a directory that is not a Rustim package.
    pub fn place_of(&mut self, dir: &Path) -> Option<PathBuf> {
        if let Some(unit) = self.units.iter().find(|u| u.dir == dir) {
            return Some(unit.shadow_rel.clone());
        }
        if !dir.join("Cargo.toml").is_file() || !has_rim_sources(dir) {
            return None;
        }
        let name = package_name(&load(dir).ok()?)?;
        let slot = external_slot(&self.units, dir);
        self.units.push(Unit { dir: dir.to_path_buf(), shadow_rel: slot.clone(), name: Some(name) });
        Some(slot)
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
            // A directory with its own manifest is another package.
            if !path.join("Cargo.toml").is_file() {
                walk(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

/// The directories under `dir` that are packages of their own.
fn nested_packages(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    entries.sort();
    for path in entries {
        if path.join("Cargo.toml").is_file() {
            out.push(path);
        } else {
            nested_packages(&path, out);
        }
    }
}

/// Every `.rim` file of the package in `dir`.
fn rim_files_in(dir: &Path) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for sources in SOURCE_DIRS {
        walk(&dir.join(sources), &mut all);
    }
    all.push(dir.join("build.rim"));
    all.retain(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("rim"));
    all
}

/// The hand-written Rust sources of every package in the workspace: what
/// `rim import` converts. Data that only looks like source (a `tests`
/// directory at a workspace root that is no package, a fixture package
/// inside `tests`) is left alone.
pub fn rust_files(layout: &Layout) -> Vec<PathBuf> {
    let mut all = Vec::new();
    for unit in layout.units.iter().filter(|u| u.name.is_some() && !u.shadow_rel.starts_with(EXTERNAL_DIR)) {
        for sources in SOURCE_DIRS {
            walk(&unit.dir.join(sources), &mut all);
        }
        all.push(unit.dir.join("build.rs"));
    }
    all.retain(|p| p.is_file() && p.extension().and_then(|e| e.to_str()) == Some("rs"));
    all
}

/// The Rust files that the manifests name as a target or a build script
/// but that are outside the directories `rim` translates, such as `lib.rs`
/// at the root of a package (`[lib] path = "lib.rs"`): they stay Rust.
pub fn rust_targets_elsewhere(layout: &Layout) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for unit in layout.units.iter().filter(|u| u.name.is_some() && !u.shadow_rel.starts_with(EXTERNAL_DIR)) {
        let Ok(doc) = load(&unit.dir) else { continue };
        let mut paths: Vec<&str> = Vec::new();
        paths.extend(doc.get("package").and_then(|p| p.get("build")).and_then(|b| b.as_str()));
        paths.extend(doc.get("lib").and_then(|l| l.get("path")).and_then(|p| p.as_str()));
        for section in ["bin", "example", "test", "bench"] {
            if let Some(targets) = doc.get(section).and_then(|t| t.as_array_of_tables()) {
                paths.extend(targets.iter().filter_map(|t| t.get("path").and_then(|p| p.as_str())));
            }
        }
        for written in paths {
            let path = normalize(&unit.dir.join(written));
            let translated = path == unit.dir.join("build.rs") || SOURCE_DIRS.iter().any(|d| path.starts_with(unit.dir.join(d)));
            if !translated && path.extension().is_some_and(|e| e == "rs") && path.is_file() && !found.contains(&path) {
                found.push(path);
            }
        }
    }
    found
}

/// The `.rim` files a command started in `layout.start` applies to: those of
/// that package, or of every member when started at the workspace root.
pub fn rim_files(layout: &Layout) -> Vec<PathBuf> {
    let externals = Path::new(EXTERNAL_DIR);
    layout
        .units
        .iter()
        .enumerate()
        .filter(|(i, u)| if layout.start == 0 { !u.shadow_rel.starts_with(externals) } else { *i == layout.start })
        .flat_map(|(_, u)| rim_files_in(&u.dir))
        .collect()
}

/// Format generated Rust for people to read.
///
/// rustfmt is preferred because it keeps comments. Without it the code is
/// formatted in-process, which drops them. If neither can parse the input
/// (a Rustim bug that rustc will then report) the text is returned as is.
pub fn prettify(rust: &str) -> String {
    match rustfmt(rust) {
        Some(formatted) if literals(&formatted) == literals(rust) => return formatted,
        // rustfmt changes a string that runs over lines inside a macro
        // called with braces, `m! { "a  \nb" }`: it trims the end of a line
        // and indents the next. Then the Rust stays as it was written,
        // comments and all, rather than mean something else.
        Some(_) => return rust.to_string(),
        None => {}
    }
    // The in-process formatter panics on the few constructs it does not know.
    match syn::parse_file(rust) {
        Ok(file) => crate::report::quietly(|| prettyplease::unparse(&file)).unwrap_or_else(|| rust.to_string()),
        Err(_) => rust.to_string(),
    }
}

/// The literals of some Rust as they are written, in order, also those
/// inside macro calls and doc comments; `None` if it does not lex.
fn literals(rust: &str) -> Option<Vec<String>> {
    fn walk(tokens: proc_macro2::TokenStream, into: &mut Vec<String>) {
        for token in tokens {
            match token {
                proc_macro2::TokenTree::Literal(literal) => into.push(literal.to_string()),
                proc_macro2::TokenTree::Group(group) => walk(group.stream(), into),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    walk(rust.parse().ok()?, &mut found);
    Some(found)
}

/// The paths that some Rust reads with `include_str!` or `include_bytes!`,
/// where the path is one literal.
fn included_paths(rust: &str) -> Vec<String> {
    fn walk(tokens: proc_macro2::TokenStream, into: &mut Vec<String>) {
        use proc_macro2::TokenTree;
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        for (i, token) in tokens.iter().enumerate() {
            match token {
                TokenTree::Ident(name) if name == "include_str" || name == "include_bytes" => {
                    let (Some(TokenTree::Punct(bang)), Some(TokenTree::Group(args))) = (tokens.get(i + 1), tokens.get(i + 2)) else { continue };
                    let args: Vec<TokenTree> = args.stream().into_iter().collect();
                    if bang.as_char() == '!'
                        && let [TokenTree::Literal(path)] = &args[..]
                        && let Ok(path) = syn::parse_str::<syn::LitStr>(&path.to_string())
                    {
                        into.push(path.value());
                    }
                }
                TokenTree::Group(group) => walk(group.stream(), into),
                _ => {}
            }
        }
    }
    let mut found = Vec::new();
    if let Ok(tokens) = rust.parse() {
        walk(tokens, &mut found);
    }
    found
}

/// How long rustfmt may take on one file. Rust as deep as a long pipe can
/// take it minutes; past this the in-process formatter does the work.
const RUSTFMT_LIMIT: std::time::Duration = std::time::Duration::from_secs(10);

fn rustfmt(rust: &str) -> Option<String> {
    let mut command = std::process::Command::new("rustfmt");
    command.args(["--edition", "2024", "--emit", "stdout"]);
    formatted_by(command, rust, RUSTFMT_LIMIT)
}

/// What `command` prints for `rust` on its input, if it is done within
/// `limit`; otherwise it is stopped.
fn formatted_by(mut command: std::process::Command, rust: &str, limit: std::time::Duration) -> Option<String> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    // Write and read from threads so a full pipe cannot block either side.
    let mut stdin = child.stdin.take()?;
    let mut stdout = child.stdout.take()?;
    let input = rust.to_string();
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let reader = std::thread::spawn(move || {
        let mut out = Vec::new();
        stdout.read_to_end(&mut out).map(|_| out)
    });
    let deadline = std::time::Instant::now() + limit;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(5)),
            _ => {
                // Its pipes close with it, which ends both threads.
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    writer.join().ok()?.ok()?;
    let out = reader.join().ok()?.ok()?;
    let formatted = String::from_utf8(out).ok().filter(|s| !s.trim().is_empty())?;
    // rustfmt can report an internal error (some comment layouts trigger
    // one) and still print usable output, so judge the output itself.
    if status.success() || syn::parse_file(&formatted).is_ok() {
        Some(formatted)
    } else {
        None
    }
}

/// Generate the shadow copy of the project into `shadow`.
///
/// With `eject` set the output is meant to be kept: the Rust is formatted,
/// other files are copied instead of linked, and a package that stands alone
/// is not marked as its own workspace.
pub fn generate(
    layout: &Layout,
    shadow: &Path,
    eject: bool,
    on_syntax_error: OnSyntaxError,
) -> Result<Project, Vec<Failure>> {
    let mut failures = Vec::new();
    let mut files = Vec::new();
    let mut own_harness = false;
    for index in 0..layout.units.len() {
        let unit = &layout.units[index];
        let unit_shadow = shadow.join(&unit.shadow_rel);
        if unit.name.is_some() {
            sources(layout, unit, shadow, eject, &mut files, &mut failures, on_syntax_error);
        }
        other_files(layout, unit, shadow, eject, &mut failures);
        match manifest(layout, index, shadow, eject) {
            Ok(text) => {
                own_harness |= text.contains("harness");
                if let Err(e) = write_if_changed(&unit_shadow.join("Cargo.toml"), text.as_bytes()) {
                    failures.push(e);
                }
            }
            Err(e) => failures.push(e),
        }
    }

    // Without a lock the dependencies are resolved again, as cargo does:
    // the copy's old one would be used, and written back.
    match fs::read(layout.root.join("Cargo.lock")) {
        Ok(bytes) => {
            let _ = write_if_changed(&shadow.join("Cargo.lock"), &bytes);
        }
        Err(_) => {
            let _ = fs::remove_file(shadow.join("Cargo.lock"));
        }
    }

    if failures.is_empty() {
        let start = &layout.units[layout.start];
        Ok(Project {
            root: layout.root.clone(),
            shadow: shadow.to_path_buf(),
            cwd: shadow.join(&start.shadow_rel),
            package: start.name.clone(),
            files,
            own_harness,
        })
    } else {
        Err(failures)
    }
}

/// Write the sources of one package: `.rim` files compiled, the rest copied.
fn sources(
    layout: &Layout,
    unit: &Unit,
    shadow: &Path,
    eject: bool,
    files: &mut Vec<Generated>,
    failures: &mut Vec<Failure>,
    on_syntax_error: OnSyntaxError,
) {
    let unit_shadow = shadow.join(&unit.shadow_rel);
    let mut expected: HashSet<PathBuf> = HashSet::new();
    let mut found = Vec::new();
    for dir in SOURCE_DIRS {
        walk(&unit.dir.join(dir), &mut found);
    }
    for extra in ["build.rim", "build.rs"] {
        let p = unit.dir.join(extra);
        if p.is_file() {
            found.push(p);
        }
    }

    // A package inside the sources (a fixture that the tests build) is not
    // part of this one. It is made reachable as it is.
    let mut nested = Vec::new();
    for dir in SOURCE_DIRS {
        nested_packages(&unit.dir.join(dir), &mut nested);
    }
    for path in nested {
        if layout.units.iter().any(|u| u.dir.starts_with(&path)) {
            continue;
        }
        let dest = unit_shadow.join(path.strip_prefix(&unit.dir).unwrap());
        let result = match dest.parent() {
            Some(parent) => fs::create_dir_all(parent),
            None => Ok(()),
        }
        .and_then(|()| if eject { copy_all(&path, &dest) } else { link(&path, &dest) });
        if let Err(e) = result {
            failures.push(format!("cannot carry over {}: {e}", path.display()));
        }
    }

    // The Rust of the package, by where it is, to find the files it reads.
    let mut rust_files: Vec<(PathBuf, String)> = Vec::new();
    for path in &found {
        let rel = path.strip_prefix(&unit.dir).unwrap().to_path_buf();
        let display = path_text(&relative(&layout.root, path));
        if path.extension().and_then(|e| e.to_str()) != Some("rim") {
            // Hand-written Rust and other assets are carried over unchanged.
            match fs::read(path) {
                Ok(bytes) => {
                    if let Err(e) = write_if_changed(&unit_shadow.join(&rel), &bytes) {
                        failures.push(e);
                    }
                    if path.extension().and_then(|e| e.to_str()) == Some("rs")
                        && let Ok(text) = String::from_utf8(bytes)
                    {
                        rust_files.push((rel.clone(), text));
                    }
                    expected.insert(rel);
                }
                Err(e) => failures.push(format!("cannot read {display}: {e}")),
            }
            continue;
        }
        let rs_rel = rel.with_extension("rs");
        if unit.dir.join(&rs_rel).exists() {
            failures.push(format!("both {display} and its .rs twin exist; keep one"));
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
                if let Err(e) = write_if_changed(&unit_shadow.join(&rs_rel), text.as_bytes()) {
                    failures.push(e);
                }
                let rust = text;
                rust_files.push((rs_rel.clone(), rust.clone()));
                expected.insert(rs_rel.clone());
                files.push(Generated {
                    rs_rel: unit.shadow_rel.join(rs_rel),
                    package_dir: unit.shadow_rel.clone(),
                    package: unit.name.clone(),
                    display_path: display,
                    rim_path: path.clone(),
                    source,
                    rust,
                    map: output.map,
                });
            }
            Err(diag) => {
                on_syntax_error(path, &display, &source, &diag);
                failures.push(format!("{display} has a syntax error"));
            }
        }
    }

    // A `.rim` file that the Rust reads as data, `include_str!("x.rim")`, is
    // carried over as it is, next to the Rust made from it.
    for (rel, rust) in &rust_files {
        for included in included_paths(rust) {
            let target = normalize(&rel.parent().unwrap_or(Path::new("")).join(&included));
            let source = unit.dir.join(&target);
            if Path::new(&included).is_absolute() || expected.contains(&target) || !found.contains(&source) {
                continue;
            }
            if source.extension().and_then(|e| e.to_str()) != Some("rim") {
                continue;
            }
            match fs::read(&source) {
                Ok(bytes) => {
                    if let Err(e) = write_if_changed(&unit_shadow.join(&target), &bytes) {
                        failures.push(e);
                    }
                    expected.insert(target);
                }
                Err(e) => failures.push(format!("cannot read {}: {e}", path_text(&relative(&layout.root, &source)))),
            }
        }
    }

    // Remove files left over from sources that no longer exist.
    for dir in SOURCE_DIRS {
        let mut existing = Vec::new();
        walk(&unit_shadow.join(dir), &mut existing);
        for path in existing {
            let rel = path.strip_prefix(&unit_shadow).unwrap().to_path_buf();
            if !expected.contains(&rel) {
                let _ = fs::remove_file(&path);
            }
        }
    }
    // A build script left over would still run: cargo finds it by name.
    if !expected.contains(Path::new("build.rs")) {
        let _ = fs::remove_file(unit_shadow.join("build.rs"));
    }
}

/// Whether a top-level entry of a package is handled elsewhere, or is not
/// part of the project.
fn is_special(name: &str, package: bool) -> bool {
    matches!(name, "Cargo.toml" | "Cargo.lock" | "target" | ".git" | "build.rim" | "build.rs" | EXTERNAL_DIR)
        // A workspace root that is no package has no sources of its own:
        // its `tests` or `examples` directory is data like any other.
        || (package && SOURCE_DIRS.contains(&name))
}

/// Make everything else in a package's directory (data files, a README, a
/// toolchain file) reachable from the shadow copy, so that `include_str!`
/// and build scripts find what they expect. A build links to the originals;
/// an eject copies them.
fn other_files(layout: &Layout, unit: &Unit, shadow: &Path, eject: bool, failures: &mut Vec<Failure>) {
    let dest = shadow.join(&unit.shadow_rel);
    carry_entries(layout, &unit.dir, &dest, unit.name.is_some(), shadow, eject, failures);
}

/// Carry over what is in `dir`, a package's directory (`package`) or one
/// that holds packages, into `dest`.
fn carry_entries(layout: &Layout, dir: &Path, dest: &Path, package: bool, shadow: &Path, eject: bool, failures: &mut Vec<Failure>) {
    let mut expected: HashSet<std::ffi::OsString> = HashSet::new();
    // What is in `dest` that is not carried over here, and stays.
    let mut kept: HashSet<std::ffi::OsString> = HashSet::new();
    let entries: Vec<PathBuf> = fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    for path in entries {
        let Some(name) = path.file_name() else { continue };
        if is_special(&name.to_string_lossy(), package) || shadow.starts_with(&path) {
            kept.insert(name.to_os_string());
            continue;
        }
        // Another package is carried over on its own.
        if layout.units.iter().any(|u| u.dir == path) {
            kept.insert(name.to_os_string());
            continue;
        }
        // A directory that holds packages is a real directory in the shadow
        // copy, and what else it holds (`crates/data`, `crates/README.md`)
        // is carried over too.
        if layout.units.iter().any(|u| u.dir.starts_with(&path)) {
            kept.insert(name.to_os_string());
            let inner = dest.join(name);
            if let Err(e) = fs::create_dir_all(&inner) {
                failures.push(format!("cannot create {}: {e}", inner.display()));
                continue;
            }
            carry_entries(layout, &path, &inner, false, shadow, eject, failures);
            continue;
        }
        let to = dest.join(name);
        let result = if eject { copy_all(&path, &to) } else { link(&path, &to) };
        if let Err(e) = result {
            failures.push(format!("cannot carry over {}: {e}", path.display()));
        }
        expected.insert(name.to_os_string());
    }
    if eject {
        return;
    }
    forget_gone(dest, &expected, &kept, cfg!(unix));
}

/// Where there are no links, the names of what was copied into a directory
/// of the shadow copy, one to a line.
const CARRIED: &str = ".rim-carried";

/// Remove from `dest` what was carried over to it and is gone from the
/// project. A link is known by being one. A copy, where there are no
/// links, is known from the list of what was copied, so that nothing else
/// is removed: cargo's `target` is there too, and the generated packages.
fn forget_gone(dest: &Path, expected: &HashSet<std::ffi::OsString>, kept: &HashSet<std::ffi::OsString>, links: bool) {
    if links {
        let Ok(existing) = fs::read_dir(dest) else { return };
        for entry in existing.flatten() {
            let is_link = entry.file_type().map(|t| t.is_symlink()).unwrap_or(false);
            if is_link && !expected.contains(&entry.file_name()) {
                let _ = fs::remove_file(entry.path());
            }
        }
        return;
    }
    let record = dest.join(CARRIED);
    for name in fs::read_to_string(&record).unwrap_or_default().lines() {
        let plain = !name.is_empty() && name != "." && name != ".." && !name.contains(['/', '\\']);
        let name = std::ffi::OsStr::new(name);
        if plain && !expected.contains(name) && !kept.contains(name) {
            let gone = dest.join(name);
            let _ = if gone.is_dir() { fs::remove_dir_all(&gone) } else { fs::remove_file(&gone) };
        }
    }
    let mut names: Vec<String> = expected.iter().map(|n| n.to_string_lossy().into_owned()).collect();
    names.sort();
    let _ = write_if_changed(&record, names.join("\n").as_bytes());
}

fn copy_all(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        return fs::copy(from, to).map(|_| ());
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        copy_all(&entry.path(), &to.join(name))?;
    }
    Ok(())
}

// Another `rim` may write the same shadow copy at the same time: an
// editor's check, and a command in a terminal or one the editor runs. What
// one of them does first is no failure of the other.

#[cfg(unix)]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    let made = || fs::read_link(to).is_ok_and(|target| target == from);
    if made() {
        return Ok(());
    }
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Ok(meta) = fs::symlink_metadata(to) {
        let removed = if meta.is_dir() { fs::remove_dir_all(to) } else { fs::remove_file(to) };
        if let Err(e) = removed
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err(e);
        }
    }
    match std::os::unix::fs::symlink(from, to) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && made() => Ok(()),
        result => result,
    }
}

#[cfg(not(unix))]
fn link(from: &Path, to: &Path) -> std::io::Result<()> {
    // The other may hold a file that this one copies too, until it is done.
    let mut tries = 0;
    loop {
        match mirror(from, to) {
            Err(_) if tries < 5 => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            result => return result,
        }
    }
}

/// Make `to` a copy of `from`, copying only what changed and removing what
/// is gone from `from`: where there are no links, what a link would show.
#[cfg_attr(unix, allow(dead_code))]
fn mirror(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_dir() {
        if to.is_dir() {
            fs::remove_dir_all(to)?;
        }
        let (old, new) = (fs::metadata(to), fs::metadata(from)?);
        if old.is_ok_and(|old| old.len() == new.len() && old.modified().ok() == new.modified().ok()) {
            return Ok(());
        }
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(from, to)?;
        // So that the next time it is seen to be the same.
        if let Ok(time) = new.modified() {
            fs::File::options().write(true).open(to)?.set_modified(time)?;
        }
        return Ok(());
    }
    if to.exists() && !to.is_dir() {
        fs::remove_file(to)?;
    }
    fs::create_dir_all(to)?;
    let mut names = HashSet::new();
    for entry in fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        if name == "target" || name == ".git" {
            continue;
        }
        mirror(&entry.path(), &to.join(&name))?;
        names.insert(name);
    }
    for entry in fs::read_dir(to)?.flatten() {
        let name = entry.file_name();
        if !names.contains(&name) && name != "target" && name != ".git" {
            let path = entry.path();
            if path.is_dir() { fs::remove_dir_all(&path)? } else { fs::remove_file(&path)? }
        }
    }
    Ok(())
}

/// Copy the lock file cargo wrote in the shadow package back to the project.
pub fn sync_lock(project: &Project) {
    if let Ok(bytes) = fs::read(project.shadow.join("Cargo.lock")) {
        let _ = write_if_changed(&project.root.join("Cargo.lock"), &bytes);
    }
}

/// Where the build of a single-file program is kept between runs.
fn script_dir(file: &Path, name: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    // An empty variable counts as unset, and the XDG rules ignore a
    // relative path: either would put the cache in the current directory.
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let absolute = |name: &str| var(name).filter(|p| p.is_absolute());
    let base = var("RIM_CACHE_DIR")
        .or_else(|| absolute("XDG_CACHE_HOME").map(|d| d.join("rim")))
        .or_else(|| absolute("HOME").map(|d| d.join(".cache").join("rim")))
        .unwrap_or_else(|| std::env::temp_dir().join("rim"));
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    file.hash(&mut hasher);
    base.join("scripts").join(format!("{name}-{:016x}", hasher.finish()))
}

/// The package that a single-file program is built in: a `.rim` file with
/// no `Cargo.toml`, whose top-level statements are the program. It is a
/// directory of the cache, the same one for a file each time, so that
/// cargo's build is kept between runs. `rim run` builds the program there,
/// and the language server checks it there and runs rust-analyzer on it.
/// Its manifest is written; `src/main.rs` is left to the caller. Returns
/// the directory and the name of the package.
pub fn script_package(file: &Path) -> Result<(PathBuf, String), Failure> {
    let rim_path = canonical(file).map_err(|e| format!("cannot find {}: {e}", file.display()))?;
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("script");
    let mut name: String =
        stem.chars().map(|c| if c.is_ascii_alphanumeric() || c == '_' { c } else { '-' }).collect();
    // cargo keeps directories of these names next to the programs it builds,
    // and Windows makes no file of the others.
    let lower = name.to_ascii_lowercase();
    let cargo_dir = matches!(lower.as_str(), "build" | "deps" | "examples" | "incremental");
    let device = matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || (lower.len() == 4 && (lower.starts_with("com") || lower.starts_with("lpt")) && lower.ends_with(|c: char| c.is_ascii_digit()));
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) || cargo_dir || device {
        name.insert_str(0, "script-");
    }
    let dir = script_dir(&rim_path, &name);
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.0.0\"\nedition = \"2024\"\n\n[workspace]\n");
    write_if_changed(&dir.join("Cargo.toml"), manifest.as_bytes())?;
    Ok((dir, name))
}

/// A single-file program as a project: its Rust written to the
/// `src/main.rs` of its package (`script_package`).
pub fn script_project(file: &Path, source: String, output: rustim::Output) -> Result<Project, Failure> {
    let (dir, name) = script_package(file)?;
    write_if_changed(&dir.join("src").join("main.rs"), output.rust.as_bytes())?;
    let rim_path = canonical(file).map_err(|e| format!("cannot find {}: {e}", file.display()))?;
    Ok(Project {
        root: rim_path.parent().map(Path::to_path_buf).unwrap_or_default(),
        shadow: dir.clone(),
        cwd: dir,
        package: Some(name.clone()),
        files: vec![Generated {
            rs_rel: PathBuf::from("src/main.rs"),
            package_dir: PathBuf::new(),
            package: Some(name),
            display_path: file.display().to_string(),
            rim_path,
            source,
            rust: output.rust,
            map: output.map,
        }],
        own_harness: false,
    })
}

/// Mark the package written to `dir` as a workspace of its own, so that
/// cargo does not look for one in the directories above it.
pub fn stand_alone(dir: &Path) -> Result<(), Failure> {
    let mut doc = load(dir)?;
    if doc.get("workspace").is_none() {
        doc["workspace"] = toml_edit::table();
        let file = dir.join("Cargo.toml");
        fs::write(&file, doc.to_string()).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
    }
    Ok(())
}

/// The text of the manifest of every unit, as it is in the shadow copy.
pub fn manifests(layout: &Layout, shadow: &Path) -> Vec<String> {
    let read = |u: &Unit| fs::read_to_string(shadow.join(&u.shadow_rel).join("Cargo.toml")).unwrap_or_default();
    layout.units.iter().map(read).collect()
}

/// The tables of a manifest that `cargo add` and `cargo remove` write to.
fn dependency_tables(docs: &[&DocumentMut]) -> Vec<Vec<String>> {
    const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];
    let mut tables: Vec<Vec<String>> = KINDS.iter().map(|k| vec![k.to_string()]).collect();
    tables.push(vec!["features".into()]);
    tables.push(vec!["workspace".into(), "dependencies".into()]);
    for doc in docs {
        for (target, _) in doc.get("target").and_then(|t| t.as_table_like()).into_iter().flat_map(|t| t.iter()) {
            for kind in KINDS {
                let path = vec!["target".to_string(), target.to_string(), kind.to_string()];
                if !tables.contains(&path) {
                    tables.push(path);
                }
            }
        }
    }
    tables
}

fn table_at<'a>(doc: &'a DocumentMut, path: &[String]) -> Option<&'a dyn TableLike> {
    let mut item = doc.as_item();
    for key in path {
        item = item.get(key)?;
    }
    item.as_table_like()
}

/// A command changed manifests in the shadow copy, which were `before`.
/// Make the same changes to the manifests of the project: the dependencies
/// and features that were added, changed or removed. Returns the files
/// that were changed.
pub fn carry_back(layout: &Layout, shadow: &Path, before: &[String]) -> Result<Vec<PathBuf>, Failure> {
    let mut changed = Vec::new();
    let after = manifests(layout, shadow);
    for (index, unit) in layout.units.iter().enumerate() {
        if before[index] == after[index] {
            continue;
        }
        let parse = |text: &str| text.parse::<DocumentMut>().map_err(|e| format!("cannot read the manifest cargo wrote: {e}"));
        let (old, new) = (parse(&before[index])?, parse(&after[index])?);
        let unit_shadow = shadow.join(&unit.shadow_rel);
        let mut real = load(&unit.dir)?;
        let mut touched = false;
        for path in dependency_tables(&[&old, &new]) {
            let (was, now) = (table_at(&old, &path), table_at(&new, &path));
            let same = |key: &str, item: &Item| was.and_then(|t| t.get(key)).is_some_and(|b| b.to_string() == item.to_string());
            let set: Vec<(String, Item)> = now
                .into_iter()
                .flat_map(|t| t.iter())
                .filter(|(key, item)| !same(key, item))
                .map(|(key, item)| (key.to_string(), item.clone()))
                .collect();
            let gone: Vec<String> = was
                .into_iter()
                .flat_map(|t| t.iter())
                .filter(|(key, _)| !now.is_some_and(|t| t.contains_key(key)))
                .map(|(key, _)| key.to_string())
                .collect();
            if set.is_empty() && gone.is_empty() {
                continue;
            }
            touched = true;
            // The table in the project's manifest, made if it is not there.
            let mut item = real.as_item_mut();
            for (depth, key) in path.iter().enumerate() {
                if item.get(key).is_none() {
                    let mut table = toml_edit::Table::new();
                    table.set_implicit(depth + 1 < path.len());
                    item[key.as_str()] = Item::Table(table);
                }
                item = &mut item[key.as_str()];
            }
            let Some(table) = item.as_table_like_mut() else { continue };
            for (key, mut value) in set {
                // A path is written from the shadow copy: write it from here.
                if let Some(dep) = value.as_table_like_mut()
                    && let Some(written) = dep.get("path").and_then(|p| p.as_str())
                {
                    let full = normalize(&unit_shadow.join(written));
                    let target = layout.units.iter().find(|u| shadow.join(&u.shadow_rel) == full).map_or(full, |u| u.dir.clone());
                    dep.insert("path", toml_edit::value(path_text(&relative(&unit.dir, &target))));
                }
                table.insert(&key, value);
            }
            for key in gone {
                table.remove(&key);
            }
            // cargo keeps a sorted table sorted.
            let sorted = now.is_some_and(|t| t.iter().map(|(k, _)| k).is_sorted());
            if sorted && let Some(table) = item.as_table_mut() {
                table.sort_values();
            }
            if now.is_none_or(|t| t.is_empty()) && item.as_table_like().is_some_and(|t| t.is_empty()) && path.len() == 1 {
                real.remove(&path[0]);
            }
        }
        if touched {
            let file = unit.dir.join("Cargo.toml");
            fs::write(&file, real.to_string()).map_err(|e| format!("cannot write {}: {e}", file.display()))?;
            changed.push(file);
        }
    }
    Ok(changed)
}

fn rim_to_rs(item: &mut Item) {
    if let Some(p) = item.as_str()
        && let Some(stem) = p.strip_suffix(".rim")
    {
        *item = toml_edit::value(format!("{stem}.rs"));
    }
}

fn string_array(values: impl IntoIterator<Item = String>) -> Item {
    let mut array = toml_edit::Array::new();
    for v in values {
        array.push(v);
    }
    toml_edit::value(array)
}

/// The manifest of one unit, as it should read in the shadow copy.
fn manifest(layout: &Layout, index: usize, shadow: &Path, eject: bool) -> Result<String, Failure> {
    let unit = &layout.units[index];
    let unit_shadow = shadow.join(&unit.shadow_rel);
    let mut doc = load(&unit.dir)?;
    if eject {
        // What is ejected is plain Rust, with nothing of Rustim in it.
        if let Some(metadata) = doc.get_mut("package").and_then(|p| p.get_mut("metadata")).and_then(|m| m.as_table_like_mut()) {
            metadata.remove("rustim");
            if metadata.is_empty() {
                doc["package"].as_table_like_mut().unwrap().remove("metadata");
            }
        }
    }

    // A dependency on a package of the project points at its shadow copy.
    // Anything else is used where it is.
    visit_paths(&mut doc, &mut |item| {
        let Some(written) = item.as_str() else { return };
        let real = normalize(&unit.dir.join(written));
        let target = match layout.units.iter().find(|u| u.dir == real) {
            Some(u) => path_text(&relative(&unit_shadow, &shadow.join(&u.shadow_rel))),
            // Rust that is not built with the project stays where it is. A
            // build names it in full; what is kept, an eject or a package
            // to publish, names it from where it is put, which moves with
            // the project and names no one's home directory.
            None if eject => path_text(&relative(&unit_shadow, &real)),
            None => path_text(&real),
        };
        if target != written {
            *item = toml_edit::value(target);
        }
    });

    if let Some(package) = doc.get_mut("package").and_then(|i| i.as_table_like_mut())
        && let Some(build) = package.get_mut("build")
    {
        rim_to_rs(build);
    }
    if let Some(lib) = doc.get_mut("lib").and_then(|i| i.as_table_like_mut())
        && let Some(p) = lib.get_mut("path")
    {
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

    if index == 0 {
        let externals = Path::new(EXTERNAL_DIR);
        let member_dirs: Vec<&Unit> = layout.units[1..].iter().filter(|u| !u.shadow_rel.starts_with(externals)).collect();
        if let Some(workspace) = doc.get_mut("workspace").and_then(|i| i.as_table_like_mut()) {
            // The members are spelled out, so that a pattern cannot pick up
            // a directory left in the shadow copy by an earlier build.
            if workspace.contains_key("members") || !member_dirs.is_empty() {
                workspace.insert("members", string_array(member_dirs.iter().map(|u| path_text(&u.shadow_rel))));
            }
            workspace.remove("exclude");
            let defaults = strings(workspace.get("default-members"));
            if !defaults.is_empty() {
                let mut dirs: Vec<String> = Vec::new();
                for pattern in &defaults {
                    if normalize(&unit.dir.join(pattern)) == unit.dir {
                        dirs.push(".".into());
                    }
                    dirs.extend(expand(&unit.dir, pattern).iter().map(|d| path_text(&relative(&unit.dir, d))));
                }
                dirs.dedup();
                workspace.insert("default-members", string_array(dirs));
            }
        } else if !eject {
            // The shadow copy lives under `target/`, possibly inside someone
            // else's workspace. An empty `[workspace]` table makes it stand alone.
            doc["workspace"] = toml_edit::table();
        }
    }
    Ok(doc.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn generated(package_dir: &str, package: &str, src: &str) -> Generated {
        let out = rustim::compile(src).unwrap();
        let dir = PathBuf::from(package_dir);
        Generated {
            rs_rel: dir.join("src/lib.rs"),
            package_dir: dir.clone(),
            package: Some(package.to_string()),
            display_path: path_text(&dir.join("src/lib.rim")),
            rim_path: dir.join("src/lib.rim"),
            source: src.to_string(),
            rust: out.rust,
            map: out.map,
        }
    }

    fn project(files: Vec<Generated>) -> Project {
        let shadow = std::env::temp_dir().join("rim-no-such-shadow");
        Project { root: PathBuf::new(), cwd: shadow.clone(), shadow, package: None, files, own_harness: false }
    }

    /// Only a path written as one literal names a file.
    #[test]
    fn the_files_some_rust_includes_are_found() {
        let rust = r#"
            /// include_str!("doc.rim") is documentation.
            const A: &str = include_str!("a.rim");
            fn f() -> &'static [u8] { std::include_bytes!(r"b\c.rim") }
            mod m { const C: &str = include_str!(concat!("c", ".rim")); }
            const D: &str = include_str!("d\x2erim");
        "#;
        assert_eq!(included_paths(rust), ["a.rim", r"b\c.rim", "d.rim"]);
    }

    /// cargo runs a test in its package's directory, from where a backtrace
    /// names the package's files: `./src/lib.rs`. Where two packages have
    /// that file, the frame's crate says which.
    #[test]
    fn a_backtrace_of_a_test_names_files_from_its_package() {
        let src = "pub fn f() -> u8\n  panic(\"x\")\n";
        let rust = rustim::compile(src).unwrap().rust;
        let line = rust.lines().position(|l| l.contains("panic!")).unwrap() + 1;
        let column = rust.lines().nth(line - 1).unwrap().find("panic!").unwrap() + 1;
        let frame = |krate: &str| format!("   2: {krate}::f\n             at ./src/lib.rs:{line}:{column}\n");

        let two = project(vec![generated("crates/a", "a-lib", src), generated("crates/b", "b", src)]);
        let text = format!("{}{}{}", frame("a_lib"), frame("b"), frame("c"));
        let out = two.relocate(&text);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[1].trim(), "at crates/a/src/lib.rim:2:3", "{out}");
        assert_eq!(lines[3].trim(), "at crates/b/src/lib.rim:2:3", "{out}");
        // A crate that is neither: which `src/lib.rs` it is cannot be told.
        assert_eq!(lines[5].trim(), format!("at ./src/lib.rs:{line}:{column}"), "{out}");

        // One package, at the shadow root: there is only one such file.
        let one = project(vec![generated("", "t", src)]);
        assert_eq!(one.relocate(&frame("t")).lines().nth(1).unwrap().trim(), "at src/lib.rim:2:3");
        assert_eq!(one.relocate(&format!("panicked at src/lib.rs:{line}:{column}:")), "panicked at src/lib.rim:2:3:");
    }

    /// On Windows, rustc and the programs it builds write a path with `\`.
    /// A panic, a frame of a test's backtrace, cargo's short messages and
    /// a closure's name are mapped as they are with `/`, and shown with `/`
    /// as the other positions are.
    #[test]
    fn a_path_written_with_backslashes_is_mapped() {
        let src = "pub fn f() -> u8\n  panic(\"x\")\n";
        let rust = rustim::compile(src).unwrap().rust;
        let line = rust.lines().position(|l| l.contains("panic!")).unwrap() + 1;
        let column = rust.lines().nth(line - 1).unwrap().find("panic!").unwrap() + 1;
        let one = project(vec![generated("", "t", src)]);
        let cases = [
            (format!("panicked at src\\lib.rs:{line}:{column}:"), "panicked at src/lib.rim:2:3:".to_string()),
            (format!("   2: t::f\n             at .\\src\\lib.rs:{line}:{column}\n"), "   2: t::f\n             at src/lib.rim:2:3\n".to_string()),
            (format!("src\\lib.rs:{line}:{column}: warning: x"), "src/lib.rim:2:3: warning: x".to_string()),
            (format!("found closure `{{closure@src\\lib.rs:{line}:{column}}}`"), "found closure `{closure@src/lib.rim:2:3}`".to_string()),
            // A backtrace built with MSVC names a line and no column.
            (format!("   2: t::f\n             at .\\src\\lib.rs:{line}\n"), "   2: t::f\n             at src/lib.rim:2\n".to_string()),
        ];
        for (text, want) in cases {
            assert_eq!(one.relocate(&text), want);
        }
        // A line with no code, such as a comment, is left as it is.
        let commented = project(vec![generated("", "t", "pub fn f() -> u8\n  // Why.\n  panic(\"x\")\n")]);
        let comment = commented.files[0].rust.lines().position(|l| l.trim() == "// Why.").unwrap() + 1;
        let text = format!("   2: t::f\n             at .\\src\\lib.rs:{comment}\n");
        assert_eq!(commented.relocate(&text), text);
        // In a workspace, a package's file is named from the shadow root.
        let two = project(vec![generated("crates/a", "a", src), generated("crates/b", "b", src)]);
        assert_eq!(two.relocate(&format!("panicked at crates\\b\\src\\lib.rs:{line}:{column}:")), "panicked at crates/b/src/lib.rim:2:3:");
    }

    /// Windows gives a canonical path as `\\?\C:\...`, which as text with
    /// `/` is no path to cargo, an editor or rust-analyzer.
    #[test]
    fn a_verbatim_path_is_made_plain() {
        assert_eq!(strip_verbatim(r"\\?\C:\work\app").as_deref(), Some(r"C:\work\app"));
        assert_eq!(strip_verbatim(r"\\?\UNC\server\share\app").as_deref(), Some(r"\\server\share\app"));
        assert_eq!(strip_verbatim(r"\\?\Volume{1}\app"), None);
        assert_eq!(strip_verbatim("/home/me/app"), None);
    }

    /// Where there are no links, what is carried over is copied, and what
    /// is gone from the project is removed from the copy, inside a
    /// directory too. Nothing else in the shadow copy is touched.
    #[test]
    fn copies_follow_the_project_where_there_are_no_links() {
        let dir = std::env::temp_dir().join(format!("rim-mirror-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (project, dest) = (dir.join("project"), dir.join("shadow"));
        fs::create_dir_all(project.join("data")).unwrap();
        fs::create_dir_all(dest.join("target")).unwrap();
        fs::create_dir_all(dest.join("src")).unwrap();
        fs::write(project.join("README.md"), "read me").unwrap();
        fs::write(project.join("data/x.txt"), "x").unwrap();
        fs::write(project.join("data/y.txt"), "y").unwrap();
        let names = |list: &[&str]| list.iter().map(std::ffi::OsString::from).collect::<HashSet<_>>();
        let carry = |list: &[&str]| {
            for name in list {
                mirror(&project.join(name), &dest.join(name)).unwrap();
            }
            forget_gone(&dest, &names(list), &names(&["target", "src"]), false);
        };
        carry(&["README.md", "data"]);
        assert_eq!(fs::read_to_string(dest.join("data/y.txt")).unwrap(), "y");
        fs::write(project.join("data/x.txt"), "changed").unwrap();
        fs::remove_file(project.join("data/y.txt")).unwrap();
        fs::remove_file(project.join("README.md")).unwrap();
        carry(&["data"]);
        assert_eq!(fs::read_to_string(dest.join("data/x.txt")).unwrap(), "changed");
        assert!(!dest.join("data/y.txt").exists());
        assert!(!dest.join("README.md").exists());
        assert!(dest.join("target").is_dir() && dest.join("src").is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    /// An editor's check and a command in a terminal may write a project's
    /// shadow copy at the same time. Both carry the same files over, and
    /// neither fails for what the other did first.
    #[test]
    fn two_rims_at_once_carry_the_same_files_over() {
        let dir = std::env::temp_dir().join(format!("rim-together-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (project, shadow) = (dir.join("project"), dir.join("shadow"));
        fs::create_dir_all(project.join("data")).unwrap();
        fs::write(project.join("data/x.txt"), "x").unwrap();
        fs::write(project.join("notes.txt"), "n").unwrap();
        for round in 0..50 {
            let _ = fs::remove_dir_all(&shadow);
            let start = std::sync::Barrier::new(2);
            let failures: Vec<String> = std::thread::scope(|scope| {
                let carry = || {
                    start.wait();
                    let failed = ["data", "notes.txt"].into_iter().filter_map(|name| {
                        link(&project.join(name), &shadow.join(name)).err().map(|e| format!("{name}: {e}"))
                    });
                    failed.collect::<Vec<_>>()
                };
                let runs = [scope.spawn(carry), scope.spawn(carry)];
                runs.into_iter().flat_map(|run| run.join().unwrap()).collect()
            });
            assert!(failures.is_empty(), "round {round}: {failures:?}");
        }
        assert_eq!(fs::read_to_string(shadow.join("data/x.txt")).unwrap(), "x");
        let _ = fs::remove_dir_all(&dir);
    }

    /// A file named in a message's words is named as its `.rim` file, and
    /// so is a file to write among generated ones.
    #[test]
    fn files_named_in_words_are_rim_files() {
        let src = "pub fn f()\n  ()\n";
        let two = project(vec![generated("crates/app", "app", src), generated("crates/lib", "lib", src)]);
        let cases = [
            ("consider adding a `main` function to `crates/app/src/lib.rs`", "consider adding a `main` function to `crates/app/src/lib.rim`"),
            (
                "to create the module `gone`, create file \"crates/app/src/gone.rs\" or \"crates/app/src/gone/mod.rs\"",
                "to create the module `gone`, create file \"crates/app/src/gone.rim\" or \"crates/app/src/gone/mod.rim\"",
            ),
            // Two packages have a `src/lib.rs`: which one is not known.
            ("in `src/lib.rs`", "in `src/lib.rs`"),
            // Not next to a generated file, and not a file.
            ("create file \"build/gone.rs\"", "create file \"build/gone.rs\""),
            ("the `std::fs` module and `\"x.rs\"`", "the `std::fs` module and `\"x.rs\"`"),
        ];
        for (text, want) in cases {
            assert_eq!(two.rename_quoted(text), want);
        }
        let one = project(vec![generated("", "app", src)]);
        assert_eq!(one.rename_quoted("in `src/lib.rs`"), "in `src/lib.rim`");
    }

    /// A position in text is a start only: at a name it is the name, and
    /// one that is not in the code, as rustdoc gives in a doc test, is
    /// left as it is rather than put at the start of the file.
    #[test]
    fn a_position_outside_the_code_is_left_as_it_is() {
        let src = "/// Doubles.\n///\n/// ```\n/// let x: u8 = 1;\n/// assert_eq!(t::double(x), 2);\n/// ```\npub fn double(n: i32) -> i32 = n * 2\n";
        let mut g = generated("", "t", src);
        g.display_path = "src/lib.rim".into();
        let rust_line = |needle: &str| g.rust.lines().position(|l| l.contains(needle)).unwrap() + 1;
        let fence = g.rust.lines().position(|l| l.trim() == "/// ```").unwrap() + 1;
        let name = rust_line("pub fn double");
        let name_column = g.rust.lines().nth(name - 1).unwrap().find("double").unwrap() + 1;
        let assert = rust_line("assert_eq!");
        let project = project(vec![g]);
        let text = format!(" --> src/lib.rs:{fence}:24\n --> src/lib.rs:{assert}:5\n --> src/lib.rs:{name}:{name_column}\n");
        let want = format!(" --> src/lib.rs:{fence}:24\n --> src/lib.rs:{assert}:5\n --> src/lib.rim:7:8\n");
        assert_eq!(project.relocate(&text), want);
    }

    /// A program run by `rim run` names its file in full in a backtrace,
    /// and the path to the project may have a space in it.
    #[test]
    fn a_path_with_a_space_leads_to_the_shadow_copy() {
        let src = "pub fn f() -> u8\n  panic(\"x\")\n";
        let mut g = generated("", "t", src);
        let line = g.rust.lines().position(|l| l.contains("panic!")).unwrap() + 1;
        let column = g.rust.lines().nth(line - 1).unwrap().find("panic!").unwrap() + 1;
        let root = std::env::temp_dir().join(format!("rim relocate {}", std::process::id())).join("my project");
        let shadow = root.join("target/rim");
        fs::create_dir_all(shadow.join("src")).unwrap();
        g.display_path = "src/lib.rim".into();
        let mut project = project(vec![g]);
        project.shadow = shadow.clone();
        let text = format!("   2: t::f\n             at {}/src/lib.rs:{line}:{column}\n", shadow.display());
        assert_eq!(project.relocate(&text), "   2: t::f\n             at src/lib.rim:2:3\n");
        // Another file of the same name elsewhere is left alone.
        let other = format!("at /some where/else/src/lib.rs:{line}:{column}");
        assert_eq!(project.relocate(&other), other);
        let _ = fs::remove_dir_all(root.parent().unwrap());
    }

    #[cfg(unix)]
    #[test]
    fn a_formatter_that_takes_too_long_is_stopped() {
        use std::time::{Duration, Instant};
        let mut slow = std::process::Command::new("sh");
        slow.args(["-c", "cat >/dev/null; sleep 30"]);
        let start = Instant::now();
        assert_eq!(formatted_by(slow, "fn f() {}\n", Duration::from_millis(300)), None);
        assert!(start.elapsed() < Duration::from_secs(10), "{:?}", start.elapsed());

        let mut quick = std::process::Command::new("cat");
        quick.arg("-");
        assert_eq!(formatted_by(quick, "fn f() {}\n", Duration::from_secs(10)).as_deref(), Some("fn f() {}\n"));
    }

    /// rustfmt changes a string inside a macro called with braces. The
    /// Rust is then kept as it was, and formatted where nothing changes.
    #[test]
    fn formatting_keeps_every_string_as_it_is() {
        let rust = "fn main() {\n    let s: &str = id! { \"a   \nb  \" };\n    // kept\n}\n";
        let out = prettify(rust);
        assert!(out.contains("\"a   \nb  \""), "{out}");
        assert!(out.contains("// kept"), "{out}");
        assert_eq!(prettify("fn  f( ) {}\n"), "fn f() {}\n");
        // What is compared: every literal, inside macro calls and doc comments too.
        let written = literals("/// doc  \nfn f() { m! { \"a  \nb\" }; 1u8; }").unwrap();
        assert_eq!(written, ["\" doc  \"", "\"a  \nb\"", "1u8"]);
        assert_ne!(literals("fn f() { m! { \"a\n    b\" } }"), literals("fn f() { m! { \"a  \nb\" } }"));
    }
}
