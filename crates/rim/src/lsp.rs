//! `rim lsp`: a language server for Rustim, speaking LSP on stdin and stdout.
//!
//! What it does itself:
//! - syntax errors as you type;
//! - rustc's errors and warnings when a file is opened or saved, by running
//!   `cargo check` on the shadow copy and translating the locations;
//! - formatting and the document outline.
//!
//! Hover, go to definition, references, completion, rename, signature help,
//! type hints and the "import this" fix need to understand types, which
//! Rustim leaves to Rust. For those the server runs rust-analyzer on the
//! shadow copy and translates positions both ways (see `analyzer.rs`).
//! Without rust-analyzer everything else still works.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use rustim::ast::{self, Fields, ItemKind, Member};
use rustim::{Diag, SourceMap, Span};
use serde_json::{Value, json};

use crate::analyzer::{Analyzer, Sources};
use crate::{cargo, project, report, runnables};

/// Text put at the cursor so that a line still being typed can be compiled
/// and the cursor found again in the output.
const CURSOR: &str = "rim_cursor_marker";

// ---- the wire format ----

/// Read one message: `Content-Length` header, blank line, JSON body. The
/// body is given as it is, to be parsed: a body that is not JSON can be
/// passed over, as the next message is where its header says.
pub fn read_frame(input: &mut impl BufRead) -> io::Result<Option<Vec<u8>>> {
    let mut length = None;
    loop {
        let mut line = String::new();
        if input.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse::<usize>().ok();
        }
    }
    let length = length.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "message without Content-Length"))?;
    let mut body = vec![0; length];
    input.read_exact(&mut body)?;
    Ok(Some(body))
}

pub fn write_message(out: &mut impl Write, message: &Value) -> io::Result<()> {
    let body = message.to_string();
    write!(out, "Content-Length: {}\r\n\r\n{body}", body.len())?;
    out.flush()
}

/// The editor's end of the connection. Cloned into the threads that answer.
#[derive(Clone)]
pub struct Client(Arc<Mutex<Box<dyn Write + Send>>>);

impl Client {
    fn send(&self, message: Value) {
        let mut out = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = write_message(&mut *out, &message);
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Ask the editor for something whose answer is not needed. A request
    /// with no parameters has no `params`.
    pub fn request(&self, method: &str, params: Value) {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let mut message = json!({ "jsonrpc": "2.0", "id": format!("rim:{method}:{n}"), "method": method });
        if !params.is_null() {
            message["params"] = params;
        }
        self.send(message);
    }

    pub fn reply(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    fn error(&self, id: &Value, code: i64, message: &str) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }));
    }

    pub fn log(&self, message: &str) {
        self.notify("window/logMessage", json!({ "type": 3, "message": message }));
    }
}

// ---- positions and URIs ----

/// An LSP position: zero-based line, and a column counted in UTF-16 units.
pub fn position(text: &str, offset: usize) -> Value {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let character: usize = text[line_start..offset].chars().map(char::len_utf16).sum();
    json!({ "line": before.matches('\n').count(), "character": character })
}

pub fn offset(text: &str, position: &Value) -> usize {
    let line = position["line"].as_u64().unwrap_or(0) as usize;
    let mut character = position["character"].as_u64().unwrap_or(0) as usize;
    let mut start = 0;
    for _ in 0..line {
        match text[start..].find('\n') {
            Some(i) => start += i + 1,
            None => return text.len(),
        }
    }
    let mut at = start;
    for c in text[start..].chars() {
        if c == '\n' || character < c.len_utf16() {
            break;
        }
        character -= c.len_utf16();
        at += c.len_utf8();
    }
    at
}

pub fn range(text: &str, span: Span) -> Value {
    json!({ "start": position(text, span.start), "end": position(text, span.end.max(span.start)) })
}

pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    // Skip a host name; `file:///path` has an empty one.
    let path = &rest[rest.find('/')?..];
    let mut bytes = Vec::with_capacity(path.len());
    let raw = path.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && let Some(hex) = path.get(i + 1..i + 3)
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            bytes.push(byte);
            i += 3;
        } else {
            bytes.push(raw[i]);
            i += 1;
        }
    }
    let mut decoded = String::from_utf8(bytes).ok()?;
    // `file:///C:/dir` on Windows.
    if decoded.as_bytes().get(2) == Some(&b':') && decoded.starts_with('/') {
        decoded.remove(0);
    }
    Some(PathBuf::from(decoded))
}

pub fn path_to_uri(path: &Path) -> String {
    let text = path.to_string_lossy();
    let text = project::strip_verbatim(&text).unwrap_or(text.into_owned()).replace('\\', "/");
    let mut uri = String::from("file://");
    if !text.starts_with('/') {
        uri.push('/');
    }
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

// ---- diagnostics ----

#[derive(Default)]
struct Diagnostics {
    /// For open documents, the URI the editor knows the file by.
    uris: HashMap<PathBuf, String>,
    /// Syntax errors in open documents, found as they are edited.
    syntax: HashMap<PathBuf, Vec<Value>>,
    /// What Rustim's own lints find in open documents, as they are edited.
    lints: HashMap<PathBuf, Vec<Value>>,
    /// What the last check of each project found, by file.
    checked: HashMap<PathBuf, HashMap<PathBuf, Vec<Value>>>,
}

/// State shared between the main loop and the checker thread.
struct Shared {
    client: Client,
    diagnostics: Mutex<Diagnostics>,
}

impl Shared {
    fn uri(&self, path: &Path) -> String {
        self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).uris.get(path).cloned().unwrap_or_else(|| path_to_uri(path))
    }

    /// Tell the editor what is currently known about a file. A syntax error
    /// hides the lints and rustc's messages, which were about an earlier
    /// version.
    fn publish(&self, path: &Path) {
        let (uri, list) = {
            let d = self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner);
            let uri = d.uris.get(path).cloned().unwrap_or_else(|| path_to_uri(path));
            let list = match d.syntax.get(path).filter(|s| !s.is_empty()) {
                Some(syntax) => syntax.clone(),
                None => {
                    let checked = d.checked.values().filter_map(|files| files.get(path)).flatten();
                    d.lints.get(path).into_iter().flatten().chain(checked).cloned().collect()
                }
            };
            (uri, list)
        };
        self.client.notify("textDocument/publishDiagnostics", json!({ "uri": uri, "diagnostics": list }));
    }

    /// Keep what the lints found in a file, for its next `publish`.
    fn set_lints(&self, path: &Path, found: Vec<Value>) {
        self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).lints.insert(path.to_path_buf(), found);
    }

    fn set_syntax(&self, path: &Path, error: Option<Value>) {
        self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).syntax.insert(path.to_path_buf(), error.into_iter().collect());
        self.publish(path);
    }

    /// Replace the results of checking the project at `root`.
    fn set_checked(&self, root: &Path, found: HashMap<PathBuf, Vec<Value>>) {
        let mut touched: Vec<PathBuf> = found.keys().cloned().collect();
        let old = self.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).checked.insert(root.to_path_buf(), found);
        touched.extend(old.into_iter().flat_map(|files| files.into_keys()));
        touched.sort();
        touched.dedup();
        for path in touched {
            self.publish(&path);
        }
    }
}

fn syntax_diagnostic(source: &str, diag: &Diag) -> Value {
    let message = match &diag.help {
        Some(help) => format!("{}\nhelp: {help}", diag.message),
        None => diag.message.clone(),
    };
    // Underline at least one character, and a whole one.
    let span = Span::new(diag.span.start, diag.span.end.max(diag.span.start + 1)).within(source);
    json!({ "range": range(source, span), "severity": 1, "source": "rim", "code": diag.code().id, "message": message })
}

/// What Rustim's own lints find in a document, at the levels its package
/// sets for them.
fn lint_diagnostics(source: &str, path: &Path) -> Vec<Value> {
    let found = rustim::lint::check(source);
    if found.is_empty() {
        return Vec::new();
    }
    // A manifest that does not say what it should leaves the lints as they
    // are by default; `rim clippy` says what is wrong with it.
    let levels = project::lint_levels(path).unwrap_or_default();
    found
        .into_iter()
        .filter_map(|warning| {
            let severity = match levels.get(warning.lint).copied().unwrap_or(project::Level::Warn) {
                project::Level::Allow => return None,
                project::Level::Warn => 2,
                project::Level::Deny => 1,
            };
            let message = format!("{}\nhelp: {}", warning.message, warning.help);
            let range = range(source, warning.span.within(source));
            Some(json!({ "range": range, "severity": severity, "source": "rim", "code": warning.lint, "message": message }))
        })
        .collect()
}

/// One place a rustc message points at, in a file of the project.
struct Place {
    path: PathBuf,
    range: Value,
    primary: bool,
    label: String,
}

/// Translate one rustc message into diagnostics on the project's own files.
fn rustc_diagnostics(
    shared: &Shared,
    layout: Option<&project::Layout>,
    project: &project::Project,
    msg: &Value,
    found: &mut HashMap<PathBuf, Vec<Value>>,
) {
    let severity = match msg["level"].as_str().unwrap_or("") {
        "error" | "error: internal compiler error" => 1,
        "warning" => 2,
        "note" => 3,
        "help" => 4,
        _ => return,
    };
    let mut places = Vec::new();
    for span in msg["spans"].as_array().into_iter().flatten() {
        let primary = span["is_primary"].as_bool().unwrap_or(false);
        let mut label = span["label"].as_str().unwrap_or("").to_string();
        let span = report::call_site(project, span);
        let file = span["file_name"].as_str().unwrap_or("");
        if let Some(g) = project.generated(file) {
            label = report::respell(project, &label);
            let (start, end) = (span["byte_start"].as_u64().unwrap_or(0), span["byte_end"].as_u64().unwrap_or(0));
            if let Some(s) = g.map.locate(&g.source, &g.rust, start as usize, end as usize) {
                places.push(Place { path: g.rim_path.clone(), range: range(&g.source, s), primary, label });
            }
        } else if let Some(real) = layout.and_then(|l| l.source_path(&project.shadow, &project.shadow.join(file))) {
            // A hand-written Rust file: rustc's own position is right.
            let at = |line: &str, column: &str| {
                json!({
                    "line": span[line].as_u64().unwrap_or(1).saturating_sub(1),
                    "character": span[column].as_u64().unwrap_or(1).saturating_sub(1),
                })
            };
            let range = json!({ "start": at("line_start", "column_start"), "end": at("line_end", "column_end") });
            places.push(Place { path: real, range, primary, label });
        }
    }
    if !places.iter().any(|p| p.primary) {
        return;
    }

    // A message about a .rim file is shown in Rustim spelling. One about a
    // hand-written Rust file is left as rustc wrote it.
    let in_rim = places.iter().any(|p| p.primary && p.path.extension().is_some_and(|e| e == "rim"));
    let spell = |text: &str| if in_rim { report::respell(project, text) } else { text.to_string() };
    let mut message = spell(msg["message"].as_str().unwrap_or(""));
    for child in msg["children"].as_array().into_iter().flatten() {
        let level = child["level"].as_str().unwrap_or("note");
        let note = spell(child["message"].as_str().unwrap_or(""));
        message.push_str(&format!("\n{level}: {note}"));
        let fixes: Vec<String> = child["spans"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["suggested_replacement"].as_str())
            .map(|fix| if in_rim { rustim::respell::suggestion(fix) } else { fix.trim().to_string() })
            .filter(|fix| !fix.is_empty())
            .map(|fix| format!("`{fix}`"))
            // Often the note already spells the fix out.
            .filter(|fix| !note.contains(fix))
            .collect();
        if !fixes.is_empty() {
            message.push_str(&format!(" ({})", fixes.join(", ")));
        }
    }
    let related: Vec<Value> = places
        .iter()
        .filter(|p| !p.primary && !p.label.is_empty())
        .map(|p| json!({ "location": { "uri": shared.uri(&p.path), "range": p.range }, "message": p.label }))
        .collect();
    for place in places.iter().filter(|p| p.primary) {
        let text = if place.label.is_empty() { message.clone() } else { format!("{message}\n{}", place.label) };
        let mut diagnostic = json!({ "range": place.range, "severity": severity, "source": "rustc", "message": text });
        if let Some(code) = msg["code"]["code"].as_str() {
            diagnostic["code"] = json!(code);
        }
        if !related.is_empty() {
            diagnostic["relatedInformation"] = json!(related);
        }
        // A library and its tests are compiled separately and say the same things.
        let list = found.entry(place.path.clone()).or_default();
        if !list.contains(&diagnostic) {
            list.push(diagnostic);
        }
    }
}

/// Whether `path` is in no package: a single-file program, as `rim run`
/// takes it.
fn is_script(path: &Path) -> bool {
    !path.ancestors().skip(1).any(|dir| dir.join("Cargo.toml").is_file())
}

/// Check a single-file program, in the package that `rim run` builds it in.
/// Its results are kept under its own path, as a project's are under its root.
fn check_script(shared: &Shared, file: &Path) {
    let Ok(source) = fs::read_to_string(file) else { return };
    let mut found: HashMap<PathBuf, Vec<Value>> = HashMap::new();
    match rustim::compile_script(&source) {
        Err(diag) => found.entry(file.to_path_buf()).or_default().push(syntax_diagnostic(&source, &diag)),
        Ok(output) => match project::script_project(file, source, output) {
            Ok(project) => {
                let args = ["check", "--all-targets"].map(String::from);
                let result =
                    cargo::run(&project.shadow, &args, &mut |msg| rustc_diagnostics(shared, None, &project, msg, &mut found));
                if let Err(e) = result {
                    shared.client.log(&format!("rim: {e}"));
                }
            }
            Err(e) => shared.client.log(&format!("rim: {e}")),
        },
    }
    shared.set_checked(file, found);
}

/// Translate the project that `file` belongs to and run `cargo check` on it.
fn check(shared: &Shared, file: &Path) {
    if is_script(file) {
        return check_script(shared, file);
    }
    let Some(dir) = file.parent() else { return };
    let Ok(layout) = project::layout(dir) else { return };
    let shadow = layout.root.join("target").join("rim");
    let mut found: HashMap<PathBuf, Vec<Value>> = HashMap::new();
    let generated = project::generate(&layout, &shadow, false, &mut |path, _, source, diag| {
        found.entry(path.to_path_buf()).or_default().push(syntax_diagnostic(source, diag));
    });
    match generated {
        Ok(project) => {
            let args = ["check", "--workspace", "--all-targets"].map(String::from);
            let result = cargo::run(&project.shadow, &args, &mut |msg| {
                rustc_diagnostics(shared, Some(&layout), &project, msg, &mut found);
            });
            if let Err(e) = result {
                shared.client.log(&format!("rim: {e}"));
            }
            project::sync_lock(&project);
        }
        Err(failures) => {
            for failure in failures.iter().filter(|f| !f.ends_with("has a syntax error")) {
                shared.client.log(&format!("rim: {failure}"));
            }
        }
    }
    shared.set_checked(&layout.root, found);
}

/// Run checks one at a time. Requests that pile up while one runs are
/// answered by a single check per project.
fn check_loop(shared: Arc<Shared>, requests: Receiver<PathBuf>) {
    while let Ok(first) = requests.recv() {
        let mut files = vec![first];
        files.extend(requests.try_iter());
        let mut roots: Vec<PathBuf> = Vec::new();
        for file in files {
            let root = if is_script(&file) {
                Some(file.clone())
            } else {
                file.parent().and_then(|d| project::layout(d).ok()).map(|l| l.root)
            };
            if let Some(root) = root
                && !roots.contains(&root)
            {
                roots.push(root);
                if let Err(why) = report::guarded(|| check(&shared, &file)) {
                    shared.client.log(&why);
                }
            }
        }
    }
}

/// The canonical path of a file, or, for one that is gone, the canonical
/// path of its directory with its name.
fn canonical_or_gone(path: &Path) -> PathBuf {
    project::canonical(path)
        .ok()
        .or_else(|| Some(project::canonical(path.parent()?).ok()?.join(path.file_name()?)))
        .unwrap_or_else(|| path.to_path_buf())
}

/// Whether `path` is in the `target` directory of a package: cargo's
/// output, and the shadow copy.
fn in_target(path: &Path) -> bool {
    path.ancestors()
        .skip(1)
        .any(|dir| dir.file_name().is_some_and(|n| n == "target") && dir.parent().is_some_and(|p| p.join("Cargo.toml").is_file()))
}

// ---- the outline ----

mod kind {
    pub const MODULE: u8 = 2;
    pub const METHOD: u8 = 6;
    pub const FIELD: u8 = 8;
    pub const ENUM: u8 = 10;
    pub const INTERFACE: u8 = 11;
    pub const FUNCTION: u8 = 12;
    pub const VARIABLE: u8 = 13;
    pub const CONSTANT: u8 = 14;
    pub const OBJECT: u8 = 19;
    pub const ENUM_MEMBER: u8 = 22;
    pub const STRUCT: u8 = 23;
    pub const TYPE_PARAMETER: u8 = 26;
}

fn symbol(src: &str, name: &str, kind: u8, span: Span, children: Vec<Value>) -> Value {
    let text = src.get(span.start..span.end).unwrap_or("");
    // Select the name where it is written, if it is.
    let bytes = text.as_bytes();
    let is_word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let found = text.match_indices(name).map(|(i, _)| i).find(|&i| {
        (i == 0 || !is_word(bytes[i - 1])) && bytes.get(i + name.len()).is_none_or(|b| !is_word(*b))
    });
    let selection = match found {
        Some(i) if !name.is_empty() => Span::new(span.start + i, span.start + i + name.len()),
        _ => Span::new(span.start, span.start),
    };
    json!({
        "name": if name.is_empty() { "_" } else { name },
        "kind": kind,
        "range": range(src, span),
        "selectionRange": range(src, selection),
        "children": children,
    })
}

/// The first line of an item, used to name things that have no name of
/// their own (`impl Display for Point`).
fn header(src: &str, span: Span) -> String {
    let text = src.get(span.start..span.end).unwrap_or("");
    text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('@') && !l.starts_with("//")).unwrap_or("").to_string()
}

fn field_symbols(src: &str, fields: &Fields) -> Vec<Value> {
    match fields {
        Fields::Named(list) => list
            .iter()
            .filter_map(|f| f.name.as_ref().map(|name| symbol(src, name, kind::FIELD, f.span, Vec::new())))
            .collect(),
        _ => Vec::new(),
    }
}

fn member_symbols(src: &str, members: &[Member]) -> Vec<Value> {
    members
        .iter()
        .filter_map(|m| match m {
            Member::Item(item) => item_symbol(src, item, true),
            Member::TraitImpl(imp) => {
                let children = item_symbols(src, &imp.items, true);
                let mut s = symbol(src, "", kind::OBJECT, imp.span, children);
                s["name"] = json!(header(src, imp.span));
                Some(s)
            }
        })
        .collect()
}

fn item_symbols(src: &str, items: &[ast::Item], in_type: bool) -> Vec<Value> {
    items.iter().filter_map(|item| item_symbol(src, item, in_type)).collect()
}

fn item_symbol(src: &str, item: &ast::Item, in_type: bool) -> Option<Value> {
    let span = item.span;
    Some(match &item.kind {
        ItemKind::Fn(f) => symbol(src, &f.name, if in_type { kind::METHOD } else { kind::FUNCTION }, span, Vec::new()),
        ItemKind::Struct(s) => {
            let mut children = field_symbols(src, &s.fields);
            children.extend(member_symbols(src, &s.members));
            symbol(src, &s.name, kind::STRUCT, span, children)
        }
        ItemKind::Enum(e) => {
            let mut children: Vec<Value> =
                e.variants.iter().map(|v| symbol(src, &v.name, kind::ENUM_MEMBER, v.span, Vec::new())).collect();
            children.extend(member_symbols(src, &e.members));
            symbol(src, &e.name, kind::ENUM, span, children)
        }
        ItemKind::Trait(t) => symbol(src, &t.name, kind::INTERFACE, span, item_symbols(src, &t.items, true)),
        ItemKind::Impl(imp) => {
            let mut s = symbol(src, "", kind::OBJECT, span, item_symbols(src, &imp.items, true));
            s["name"] = json!(header(src, span));
            s
        }
        ItemKind::Mod { name, items } => {
            let children = items.as_deref().map(|items| item_symbols(src, items, false)).unwrap_or_default();
            symbol(src, name, kind::MODULE, span, children)
        }
        ItemKind::Extern { items, .. } => {
            let mut s = symbol(src, "", kind::MODULE, span, item_symbols(src, items, false));
            s["name"] = json!(header(src, span));
            s
        }
        ItemKind::TypeAlias { name, .. } => symbol(src, name, kind::TYPE_PARAMETER, span, Vec::new()),
        ItemKind::Const { name, .. } => symbol(src, name, kind::CONSTANT, span, Vec::new()),
        ItemKind::Static { name, .. } => symbol(src, name, kind::VARIABLE, span, Vec::new()),
        ItemKind::Test { name, .. } => {
            let mut s = symbol(src, "", kind::FUNCTION, span, Vec::new());
            // Escapes written back: `test "a\nb"`.
            s["name"] = json!(format!("test {name:?}"));
            s
        }
        ItemKind::Use(_) | ItemKind::ExternCrate { .. } | ItemKind::RawRust(_) | ItemKind::Macro(_) => return None,
    })
}

// ---- documents ----

/// A version of a document that compiled, with what it compiled to.
pub struct Compiled {
    pub src: String,
    pub rust: String,
    pub map: SourceMap,
}

struct Doc {
    uri: String,
    path: PathBuf,
    text: String,
    /// What the current text compiles to, if it parses.
    compiled: Option<Arc<Compiled>>,
    analyzer: Option<Arc<Analyzer>>,
    /// The file rust-analyzer knows this document as.
    shadow_file: Option<PathBuf>,
    /// The version of that file last sent to rust-analyzer. Zero: not opened there.
    sent: i64,
    /// rust-analyzer was last given something other than what the text
    /// compiles to: the text as it was made to compile for a completion.
    stale: bool,
    /// A file in no package, which `rim run` runs as a single-file program:
    /// its statements are the body of `main`.
    script: bool,
}

impl Doc {
    /// Give rust-analyzer new contents for this document's Rust file.
    fn sync(&mut self, rust: &str) {
        let (Some(analyzer), Some(file)) = (&self.analyzer, &self.shadow_file) else { return };
        let uri = path_to_uri(file);
        self.sent += 1;
        if self.sent == 1 {
            let document = json!({ "uri": uri, "languageId": "rust", "version": 1, "text": rust });
            analyzer.notify("textDocument/didOpen", json!({ "textDocument": document }));
        } else {
            analyzer.notify(
                "textDocument/didChange",
                json!({ "textDocument": { "uri": uri, "version": self.sent }, "contentChanges": [{ "text": rust }] }),
            );
        }
    }

    /// Before a question about the text as it is: give rust-analyzer what
    /// that text compiles to, if it was last given something else.
    fn refresh(&mut self) {
        if std::mem::take(&mut self.stale)
            && let Some(compiled) = self.compiled.clone()
        {
            self.sync(&compiled.rust);
        }
    }

    /// The text with a marker name at `at`, which makes `user.` into
    /// `user.marker`, so that it compiles there.
    fn marked(&self, at: usize) -> String {
        format!("{}{CURSOR}{}", &self.text[..at], &self.text[at..])
    }

    /// Put a marker at `at` so that the text compiles there, and give
    /// rust-analyzer the result without the marker. Returns that Rust and
    /// where in it the marker was.
    fn sync_at_cursor(&mut self, at: usize) -> Option<(String, usize)> {
        let marked = self.marked(at);
        let out = if self.script { rustim::compile_script(&marked) } else { rustim::compile(&marked) }.ok()?;
        let target = out.rust.find(CURSOR)?;
        let rust = out.rust.replace(CURSOR, "");
        self.sync(&rust);
        self.stale = true;
        Some((rust, target))
    }
}

/// The open documents as rust-analyzer's answers refer to them: by the path
/// of the generated file.
pub type OpenFiles = HashMap<PathBuf, (String, Arc<Compiled>)>;

struct Server {
    shared: Arc<Shared>,
    docs: HashMap<String, Doc>,
    checks: Sender<PathBuf>,
    /// One rust-analyzer per project root. `None`: it could not be started.
    analyzers: HashMap<PathBuf, Option<Arc<Analyzer>>>,
    /// The rust-analyzer command, or `None` to do without it.
    analyzer_command: Option<String>,
    /// The editor can be asked to say when a manifest changes.
    watches_files: bool,
    /// The editor can be told that its inlay hints have changed.
    refreshes_hints: bool,
    /// The roots of the projects whose files have been opened: those whose
    /// files, changed on disk, are checked again.
    roots: HashSet<PathBuf>,
    shutdown: bool,
}

/// What a question about a place in a document needs: the document's URI,
/// what it compiles to, and the rust-analyzer that knows its Rust file.
type Asked = (String, Arc<Compiled>, Arc<Analyzer>, PathBuf);

impl Server {
    fn compile(&mut self, uri: &str) {
        let Some(doc) = self.docs.get_mut(uri) else { return };
        match if doc.script { rustim::compile_script(&doc.text) } else { rustim::compile(&doc.text) } {
            Ok(out) => {
                doc.sync(&out.rust);
                doc.stale = false;
                doc.compiled = Some(Arc::new(Compiled { src: doc.text.clone(), rust: out.rust, map: out.map }));
                self.shared.set_lints(&doc.path, lint_diagnostics(&doc.text, &doc.path));
                self.shared.set_syntax(&doc.path, None);
            }
            Err(diag) => {
                doc.compiled = None;
                self.shared.set_syntax(&doc.path, Some(syntax_diagnostic(&doc.text, &diag)));
            }
        }
    }

    /// The rust-analyzer for the project that `path` is in, or for the
    /// package of a single-file program, started if needed.
    fn analyzer(&mut self, path: &Path, script: bool) -> Option<(Arc<Analyzer>, PathBuf)> {
        let command = self.analyzer_command.clone()?;
        let (key, shadow, shadow_file, sources) = if script {
            // rust-analyzer needs the package to exist before it starts,
            // with a `main.rs`. It is given the program's Rust once the text
            // compiles, and the check writes it.
            let (dir, _) = project::script_package(path).ok()?;
            let main = dir.join("src").join("main.rs");
            if !main.is_file() {
                let _ = fs::create_dir_all(dir.join("src"));
                let _ = fs::write(&main, "fn main() {}\n");
            }
            // rust-analyzer names its files by the path it is started at.
            let dir = project::canonical(&dir).unwrap_or(dir);
            let main = dir.join("src").join("main.rs");
            (dir.clone(), dir, main, Sources::Script(path.to_path_buf()))
        } else {
            let layout = project::layout(path.parent()?).ok()?;
            let shadow = layout.root.join("target").join("rim");
            let shadow_file = layout.shadow_path(&shadow, path)?;
            if !self.analyzers.contains_key(&layout.root) {
                // rust-analyzer needs the shadow copy to exist before it starts.
                // Files with syntax errors are simply missing from it for now.
                let _ = project::generate(&layout, &shadow, false, &mut |_, _, _, _| {});
            }
            (layout.root.clone(), shadow, shadow_file, Sources::Project(layout))
        };
        if !self.analyzers.contains_key(&key) {
            let editor = self.refreshes_hints.then(|| self.shared.client.clone());
            let started = match Analyzer::start(&command, sources, shadow, editor) {
                Ok(analyzer) => Some(analyzer),
                Err(e) => {
                    self.shared.client.log(&format!(
                        "rim: cannot start `{command}` ({e}). Hover, go to definition and completion are off; \
                         errors, formatting and the outline still work."
                    ));
                    None
                }
            };
            self.analyzers.insert(key.clone(), started);
        }
        self.analyzers[&key].clone().map(|a| (a, shadow_file))
    }

    fn open(&mut self, params: &Value) {
        let document = &params["textDocument"];
        let (Some(uri), Some(text)) = (document["uri"].as_str(), document["text"].as_str()) else { return };
        let Some(path) = uri_to_path(uri) else { return };
        let path = project::canonical(&path).unwrap_or(path);
        self.shared.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).uris.insert(path.clone(), uri.to_string());
        if let Some(layout) = path.parent().and_then(|dir| project::layout(dir).ok()) {
            self.roots.insert(layout.root);
        }
        let script = is_script(&path);
        let (analyzer, shadow_file) = self.analyzer(&path, script).unzip();
        let doc = Doc {
            uri: uri.to_string(),
            path: path.clone(),
            text: text.to_string(),
            compiled: None,
            analyzer,
            shadow_file,
            sent: 0,
            stale: false,
            script,
        };
        self.docs.insert(uri.to_string(), doc);
        self.compile(uri);
        let _ = self.checks.send(path);
    }

    fn change(&mut self, params: &Value) {
        let Some(uri) = params["textDocument"]["uri"].as_str() else { return };
        let Some(doc) = self.docs.get_mut(uri) else { return };
        for change in params["contentChanges"].as_array().into_iter().flatten() {
            let Some(new) = change["text"].as_str() else { continue };
            if change["range"].is_object() {
                let (start, end) = (offset(&doc.text, &change["range"]["start"]), offset(&doc.text, &change["range"]["end"]));
                doc.text.replace_range(start..end.max(start), new);
            } else {
                doc.text = new.to_string();
            }
        }
        self.compile(uri);
    }

    fn close(&mut self, params: &Value) {
        let Some(uri) = params["textDocument"]["uri"].as_str() else { return };
        let Some(doc) = self.docs.remove(uri) else { return };
        if let (Some(analyzer), Some(file), true) = (&doc.analyzer, &doc.shadow_file, doc.sent > 0) {
            analyzer.notify("textDocument/didClose", json!({ "textDocument": { "uri": path_to_uri(file) } }));
        }
        // Without the buffer, what is on disk counts again.
        {
            let mut d = self.shared.diagnostics.lock().unwrap_or_else(PoisonError::into_inner);
            d.syntax.remove(&doc.path);
            d.lints.remove(&doc.path);
        }
        self.shared.publish(&doc.path);
        self.shared.diagnostics.lock().unwrap_or_else(PoisonError::into_inner).uris.remove(&doc.path);
    }

    fn open_files(&self) -> OpenFiles {
        self.docs
            .values()
            .filter_map(|d| Some((d.shadow_file.clone()?, (d.uri.clone(), d.compiled.clone()?))))
            .collect()
    }

    /// The document a question is about, if it compiles and rust-analyzer
    /// knows it.
    fn asked(&mut self, params: &Value) -> Option<Asked> {
        let doc = self.docs.get_mut(params["textDocument"]["uri"].as_str()?)?;
        doc.refresh();
        Some((doc.uri.clone(), doc.compiled.clone()?, doc.analyzer.clone()?, doc.shadow_file.clone()?))
    }

    /// The name at a position, if it is one that can be renamed: one that
    /// is in the generated Rust too.
    fn prepare_rename(&mut self, params: &Value) -> Value {
        let Some((_, compiled, _, _)) = self.asked(params) else { return Value::Null };
        let at = offset(&compiled.src, &params["position"]);
        match rustim::sourcemap::word_at(&compiled.src, at) {
            Some((start, end)) if compiled.map.to_generated(&compiled.src, &compiled.rust, at).is_some() => {
                json!({ "range": range(&compiled.src, Span::new(start, end)), "placeholder": &compiled.src[start..end] })
            }
            _ => Value::Null,
        }
    }

    /// Rename: rust-analyzer renames in the generated Rust, and each place
    /// it would change is changed in the file it was generated from.
    fn rename(&mut self, id: &Value, params: &Value) {
        let client = self.shared.client.clone();
        let nothing = "there is no name here that can be renamed";
        let Some((_, compiled, analyzer, file)) = self.asked(params) else { return client.error(id, -32803, nothing) };
        let at = offset(&compiled.src, &params["position"]);
        let Some(target) = compiled.map.to_generated(&compiled.src, &compiled.rust, at) else {
            return client.error(id, -32803, nothing);
        };
        let forwarded = json!({
            "textDocument": { "uri": path_to_uri(&file) },
            "position": position(&compiled.rust, target),
            "newName": params["newName"],
        });
        let answer = analyzer.request_or_refusal("textDocument/rename", forwarded);
        let (open, id) = (self.open_files(), id.clone());
        thread::spawn(move || {
            let result = answer.recv_timeout(Duration::from_secs(60)).unwrap_or(Value::Null);
            match result["refused"].as_str() {
                Some(why) => client.error(&id, -32803, &rustim::respell::message(why)),
                None if result.is_null() => client.reply(&id, Value::Null),
                None => client.reply(&id, analyzer.workspace_edit(&result, &open)),
            }
        });
    }

    /// The signature of the function being called at the cursor. The
    /// cursor is between arguments, not on a name, so it is found in the
    /// Rust the way completion finds it.
    fn signature_help(&mut self, id: &Value, params: &Value) {
        let client = self.shared.client.clone();
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get_mut(uri)) else {
            return client.reply(id, Value::Null);
        };
        let (Some(analyzer), Some(file)) = (doc.analyzer.clone(), doc.shadow_file.clone()) else {
            return client.reply(id, Value::Null);
        };
        let at = offset(&doc.text, &params["position"]);
        let Some((rust, target)) = doc.sync_at_cursor(at) else { return client.reply(id, Value::Null) };
        let forwarded = json!({ "textDocument": { "uri": path_to_uri(&file) }, "position": position(&rust, target) });
        let answer = analyzer.request("textDocument/signatureHelp", forwarded);
        let id = id.clone();
        thread::spawn(move || {
            let mut result = answer.recv_timeout(Duration::from_secs(20)).unwrap_or(Value::Null);
            for signature in result["signatures"].as_array_mut().into_iter().flatten() {
                respell_signature(signature);
            }
            client.reply(&id, result);
        });
    }

    /// Types that were not written, and the names of parameters at a call.
    /// rust-analyzer says where they belong in the Rust; each is shown at
    /// the same place in the `.rim` file, if that place was written there.
    fn inlay_hints(&mut self, id: &Value, params: &Value) {
        let client = self.shared.client.clone();
        let Some((_, compiled, analyzer, file)) = self.asked(params) else { return client.reply(id, Value::Null) };
        let whole = range(&compiled.rust, Span::new(0, compiled.rust.len()));
        let answer = analyzer.request("textDocument/inlayHint", json!({ "textDocument": { "uri": path_to_uri(&file) }, "range": whole }));
        let wanted = (offset(&compiled.src, &params["range"]["start"]), offset(&compiled.src, &params["range"]["end"]));
        let id = id.clone();
        thread::spawn(move || {
            let result = answer.recv_timeout(Duration::from_secs(20)).unwrap_or(Value::Null);
            let Some(hints) = result.as_array() else { return client.reply(&id, Value::Null) };
            let mut out: Vec<Value> = Vec::new();
            for hint in hints {
                let Some(hint) = inlay_hint(&compiled, hint) else { continue };
                let at = offset(&compiled.src, &hint["position"]);
                if at >= wanted.0 && at <= wanted.1 && !out.contains(&hint) {
                    out.push(hint);
                }
            }
            client.reply(&id, json!(out));
        });
    }

    /// Quick fixes. The one that is offered is rust-analyzer's "import
    /// this name": its edit is to the Rust file, so only what it would
    /// import is taken from it, and the `use` line is written here.
    fn code_actions(&mut self, id: &Value, params: &Value) {
        let client = self.shared.client.clone();
        let Some((uri, compiled, analyzer, file)) = self.asked(params) else { return client.reply(id, Value::Null) };
        let at = offset(&compiled.src, &params["range"]["start"]);
        let Some(target) = compiled.map.to_generated(&compiled.src, &compiled.rust, at) else {
            return client.reply(id, json!([]));
        };
        let Some((line, indent)) = import_place(&compiled.src, at) else { return client.reply(id, json!([])) };
        let here = position(&compiled.rust, target);
        let forwarded = json!({
            "textDocument": { "uri": path_to_uri(&file) },
            "range": { "start": here, "end": here },
            "context": { "diagnostics": [], "only": ["quickfix"] },
        });
        let answer = analyzer.request("textDocument/codeAction", forwarded);
        let id = id.clone();
        thread::spawn(move || {
            let result = answer.recv_timeout(Duration::from_secs(20)).unwrap_or(Value::Null);
            let mut actions: Vec<Value> = Vec::new();
            for action in result.as_array().into_iter().flatten() {
                let title = action["title"].as_str().unwrap_or("");
                let Some(path) = title.strip_prefix("Import `").and_then(|t| t.strip_suffix('`')) else { continue };
                let start = json!({ "line": line, "character": 0 });
                let edit = json!({ "range": { "start": start, "end": start }, "newText": use_line(&indent, path) });
                let mut changes = serde_json::Map::new();
                changes.insert(uri.clone(), json!([edit]));
                let title = format!("Import `{}`", path.replace("::", "."));
                actions.push(json!({ "title": title, "kind": "quickfix", "edit": { "changes": changes } }));
            }
            client.reply(&id, json!(actions));
        });
    }

    /// A manifest changed: dependencies may have, and with them what every
    /// name means. rust-analyzer is started again on a fresh shadow copy for
    /// each project that has the manifest in it.
    fn manifests_changed(&mut self, changed: &[PathBuf]) {
        let roots: Vec<PathBuf> =
            self.analyzers.keys().filter(|root| changed.iter().any(|c| c.starts_with(root))).cloned().collect();
        for root in roots {
            let old = self.analyzers.remove(&root).flatten();
            if let Some(old) = &old {
                old.stop();
            }
            let uris: Vec<String> = self
                .docs
                .values()
                .filter(|d| match (&d.analyzer, &old) {
                    (Some(mine), Some(old)) => Arc::ptr_eq(mine, old),
                    _ => d.path.starts_with(&root),
                })
                .map(|d| d.uri.clone())
                .collect();
            for uri in uris {
                let (path, script) = (self.docs[&uri].path.clone(), self.docs[&uri].script);
                let (analyzer, shadow_file) = self.analyzer(&path, script).unzip();
                if let Some(doc) = self.docs.get_mut(&uri) {
                    (doc.analyzer, doc.shadow_file, doc.sent) = (analyzer, shadow_file, 0);
                }
                self.compile(&uri);
                let _ = self.checks.send(path);
            }
        }
    }

    /// Files changed on disk: saved by the editor, or changed by something
    /// else, such as `git checkout` or `rim fmt` in a terminal. A changed
    /// manifest starts rust-analyzer again. A project with a changed file
    /// is checked again, which writes its shadow copy anew, and
    /// rust-analyzer reads the new Rust from there. Only the projects whose
    /// files were opened count: the editor watches all of its folders, which
    /// may hold Rust that is no business of Rustim's. A file open in the
    /// editor is left to it: its text is what counts, and it is checked when
    /// it is saved.
    fn files_changed(&mut self, params: &Value) {
        let changed: Vec<PathBuf> = params["changes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["uri"].as_str().and_then(uri_to_path))
            .map(|p| canonical_or_gone(&p))
            // The shadow copy, and cargo's other output, change with each check.
            .filter(|p| !in_target(p) && self.roots.iter().any(|root| p.starts_with(root)))
            .collect();
        let manifests: Vec<PathBuf> = changed.iter().filter(|p| p.file_name().is_some_and(|n| n == "Cargo.toml")).cloned().collect();
        self.manifests_changed(&manifests);
        for path in changed {
            if !self.docs.values().any(|d| d.path == path) {
                let _ = self.checks.send(path);
            }
        }
    }

    /// Hover, definition and the like: ask rust-analyzer about the same
    /// name in the generated Rust, and translate the answer back.
    fn ask_analyzer(&mut self, id: &Value, method: &str, params: &Value) {
        let client = self.shared.client.clone();
        let Some((_, compiled, analyzer, file)) = self.asked(params) else { return client.reply(id, Value::Null) };
        let at = offset(&compiled.src, &params["position"]);
        let Some(target) = compiled.map.to_generated(&compiled.src, &compiled.rust, at) else {
            return client.reply(id, Value::Null);
        };
        let mut forwarded = params.clone();
        forwarded["textDocument"]["uri"] = json!(path_to_uri(&file));
        forwarded["position"] = position(&compiled.rust, target);
        let answer = analyzer.request(method, forwarded);

        let (open, id, method) = (self.open_files(), id.clone(), method.to_string());
        thread::spawn(move || {
            let result = answer.recv_timeout(Duration::from_secs(20)).unwrap_or(Value::Null);
            let result = match method.as_str() {
                "textDocument/hover" if result.is_object() => json!({ "contents": hover_contents(&result["contents"]) }),
                "textDocument/hover" => Value::Null,
                _ => analyzer.locations(&result, &open),
            };
            client.reply(&id, result);
        });
    }

    /// Completion works on text that is still being typed, which often does
    /// not parse on its own. A marker name is put at the cursor, which makes
    /// `user.` into `user.marker`; that compiles, the marker is found in the
    /// output and removed again, and rust-analyzer completes at that spot.
    fn complete(&mut self, id: &Value, params: &Value) {
        let client = self.shared.client.clone();
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get_mut(uri)) else {
            return client.reply(id, Value::Null);
        };
        let (Some(analyzer), Some(file)) = (doc.analyzer.clone(), doc.shadow_file.clone()) else {
            return client.reply(id, Value::Null);
        };
        let at = offset(&doc.text, &params["position"]);
        // Where the `use` line of a name that needs one goes. The marker
        // adds no line, so a place in the marked text is one in the text.
        let place = import_place(&doc.marked(at), at);
        let Some((rust, target)) = doc.sync_at_cursor(at) else { return client.reply(id, Value::Null) };

        let mut forwarded = json!({ "textDocument": { "uri": path_to_uri(&file) }, "position": position(&rust, target) });
        if params["context"].is_object() {
            forwarded["context"] = params["context"].clone();
            // Rustim's `.` is also Rust's `::`, which rust-analyzer knows from the text.
            if forwarded["context"]["triggerKind"] == 2 {
                forwarded["context"] = json!({ "triggerKind": 1 });
            }
        }
        let answer = analyzer.request("textDocument/completion", forwarded);
        let id = id.clone();
        thread::spawn(move || {
            let result = answer.recv_timeout(Duration::from_secs(20)).unwrap_or(Value::Null);
            let (items, incomplete) = match &result {
                Value::Array(items) => (items.as_slice(), false),
                other => (
                    other["items"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                    other["isIncomplete"].as_bool().unwrap_or(false),
                ),
            };
            let items: Vec<Value> = items
                .iter()
                .map(|item| {
                    let mut out = completion_item(item);
                    // A name that is not in scope yet comes with the paths
                    // to import, which rust-analyzer would turn into an
                    // edit of the Rust file only when asked again.
                    let paths = item["data"]["imports"].as_array().into_iter().flatten();
                    let paths: Vec<&str> = paths.filter_map(|i| i["full_import_path"].as_str()).collect();
                    if let Some((line, indent)) = &place
                        && !paths.is_empty()
                    {
                        let start = json!({ "line": line, "character": 0 });
                        let lines: String = paths.iter().map(|path| use_line(indent, path)).collect();
                        out["additionalTextEdits"] = json!([{ "range": { "start": start, "end": start }, "newText": lines }]);
                    }
                    out
                })
                .collect();
            client.reply(&id, json!({ "isIncomplete": incomplete, "items": items }));
        });
    }

    fn format(&self, params: &Value) -> Value {
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get(uri)) else {
            return Value::Null;
        };
        // Not by the rules of the wrong edition; the check says why.
        if project::check_file_edition(&doc.path).is_err() {
            return Value::Null;
        }
        match rustim::fmt::format(&doc.text) {
            Ok(formatted) if formatted != doc.text => {
                let whole = Span::new(0, doc.text.len());
                json!([{ "range": range(&doc.text, whole), "newText": formatted }])
            }
            Ok(_) => json!([]),
            // The syntax error is already shown as a diagnostic.
            Err(_) => Value::Null,
        }
    }

    fn outline(&self, params: &Value) -> Value {
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get(uri)) else {
            return Value::Null;
        };
        let parsed = if doc.script {
            rustim::parser::parse_script_with_comments(&doc.text).map(|(file, _)| file)
        } else {
            rustim::parser::parse(&doc.text)
        };
        match parsed {
            Ok(file) => json!(item_symbols(&doc.text, &file.items, false)),
            Err(_) => Value::Null,
        }
    }

    /// An open document: by the URI it was opened with, or by its path,
    /// which an editor may spell another way in a request of its own.
    fn doc_for(&self, uri: &str) -> Option<&Doc> {
        self.docs.get(uri).or_else(|| {
            let path = uri_to_path(uri)?;
            let path = project::canonical(&path).unwrap_or(path);
            self.docs.values().find(|d| d.path == path)
        })
    }

    /// What can be run from a file: its tests, its `fn main`, or the file
    /// itself as a single-file program. Each is `rim` with `args` in `cwd`;
    /// a test also has the name `cargo test` gives it. A file that is not
    /// open is read from disk: an editor that finds a test by that name, in
    /// what a run printed, may ask about any file.
    fn runnables(&self, params: &Value) -> Vec<Value> {
        let Some(uri) = params["textDocument"]["uri"].as_str() else { return Vec::new() };
        let (path, text, script) = match self.doc_for(uri) {
            Some(doc) => (doc.path.clone(), doc.text.clone(), doc.script),
            None => {
                let Some(path) = uri_to_path(uri) else { return Vec::new() };
                let path = project::canonical(&path).unwrap_or(path);
                let Ok(text) = fs::read_to_string(&path) else { return Vec::new() };
                let script = is_script(&path);
                (path, text, script)
            }
        };
        let parsed = if script {
            rustim::parser::parse_script_with_comments(&text).map(|(file, _)| file)
        } else {
            rustim::parser::parse(&text)
        };
        let Ok(file) = parsed else { return Vec::new() };
        let found = runnables::of(&path, &text, &file, script);
        found
            .into_iter()
            .map(|r| {
                let at = position(&text, r.at);
                let mut out = json!({
                    "kind": if r.test { "test" } else { "run" },
                    "label": r.label,
                    "range": { "start": at, "end": at },
                    "cwd": r.cwd.to_string_lossy(),
                    "args": r.args,
                });
                if let Some(path) = r.test_path {
                    out["testPath"] = json!(path);
                }
                out
            })
            .collect()
    }

    /// A lens over each runnable, whose command the editor carries out:
    /// `rustim.run`, with the runnable.
    fn code_lenses(&self, params: &Value) -> Value {
        let lenses: Vec<Value> = self
            .runnables(params)
            .into_iter()
            .map(|r| {
                let title = if r["kind"] == "test" { "▶ Run test" } else { "▶ Run" };
                json!({ "range": r["range"], "command": { "title": title, "command": "rustim.run", "arguments": [r] } })
            })
            .collect();
        json!(lenses)
    }

    /// Handle one message from the editor. Returns false when it is time to stop.
    fn handle(&mut self, message: &Value) -> bool {
        let method = message["method"].as_str().unwrap_or("");
        let params = &message["params"];
        let Some(id) = message.get("id").filter(|id| !id.is_null()) else {
            match method {
                "textDocument/didOpen" => self.open(params),
                "textDocument/didChange" => self.change(params),
                "textDocument/didClose" => self.close(params),
                "textDocument/didSave" => {
                    let path = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get(uri)).map(|d| d.path.clone());
                    if let Some(path) = path {
                        let _ = self.checks.send(path);
                    }
                }
                "initialized" if self.watches_files => {
                    let watchers = json!([
                        { "globPattern": "**/Cargo.toml" },
                        { "globPattern": "**/*.rim" },
                        { "globPattern": "**/*.rs" },
                    ]);
                    let registration = json!({
                        "id": "rim-manifests",
                        "method": "workspace/didChangeWatchedFiles",
                        "registerOptions": { "watchers": watchers },
                    });
                    self.shared.client.request("client/registerCapability", json!({ "registrations": [registration] }));
                }
                "workspace/didChangeWatchedFiles" => self.files_changed(params),
                "exit" => return false,
                _ => {}
            }
            return true;
        };
        if method.is_empty() {
            // A reply to something we sent; nothing we send needs one.
            return true;
        }
        let client = self.shared.client.clone();
        match method {
            "initialize" => {
                let options = &params["initializationOptions"];
                if options["rustAnalyzer"] == json!(false) {
                    self.analyzer_command = None;
                } else if let Some(command) = options["rustAnalyzer"].as_str() {
                    self.analyzer_command = Some(command.to_string());
                }
                let semantic = self.analyzer_command.is_some();
                self.watches_files =
                    params["capabilities"]["workspace"]["didChangeWatchedFiles"]["dynamicRegistration"] == json!(true);
                self.refreshes_hints = params["capabilities"]["workspace"]["inlayHint"]["refreshSupport"] == json!(true);
                let mut capabilities = json!({
                    "positionEncoding": "utf-16",
                    "textDocumentSync": { "openClose": true, "change": 2, "save": true },
                    "documentFormattingProvider": true,
                    "documentSymbolProvider": true,
                    "codeLensProvider": { "resolveProvider": false },
                });
                if semantic {
                    capabilities["hoverProvider"] = json!(true);
                    capabilities["definitionProvider"] = json!(true);
                    capabilities["typeDefinitionProvider"] = json!(true);
                    capabilities["implementationProvider"] = json!(true);
                    capabilities["referencesProvider"] = json!(true);
                    capabilities["completionProvider"] = json!({ "triggerCharacters": ["."] });
                    capabilities["renameProvider"] = json!({ "prepareProvider": true });
                    capabilities["signatureHelpProvider"] = json!({ "triggerCharacters": ["(", ","] });
                    capabilities["inlayHintProvider"] = json!(true);
                    capabilities["codeActionProvider"] = json!({ "codeActionKinds": ["quickfix"] });
                }
                client.reply(
                    id,
                    json!({
                        "capabilities": capabilities,
                        "serverInfo": { "name": "rim", "version": env!("CARGO_PKG_VERSION") },
                    }),
                );
            }
            "shutdown" => {
                self.shutdown = true;
                client.reply(id, Value::Null);
            }
            "textDocument/formatting" => client.reply(id, self.format(params)),
            "textDocument/documentSymbol" => client.reply(id, self.outline(params)),
            "textDocument/codeLens" => client.reply(id, self.code_lenses(params)),
            "rim/runnables" => client.reply(id, json!(self.runnables(params))),
            "textDocument/hover"
            | "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/implementation"
            | "textDocument/references" => self.ask_analyzer(id, method, params),
            "textDocument/completion" => self.complete(id, params),
            "textDocument/prepareRename" => client.reply(id, self.prepare_rename(params)),
            "textDocument/rename" => self.rename(id, params),
            "textDocument/signatureHelp" => self.signature_help(id, params),
            "textDocument/inlayHint" => self.inlay_hints(id, params),
            "textDocument/codeAction" => self.code_actions(id, params),
            _ => client.error(id, -32601, &format!("rim does not handle {method}")),
        }
        true
    }
}

/// rust-analyzer's Markdown (a hover, a doc comment) with its Rust code in
/// Rustim spelling. Plain text is left alone.
fn hover_contents(contents: &Value) -> Value {
    match contents {
        Value::String(text) => json!(rustim::respell::markdown(text)),
        Value::Array(parts) => Value::Array(parts.iter().map(hover_contents).collect()),
        Value::Object(_) if contents["kind"] == "markdown" => {
            json!({ "kind": "markdown", "value": rustim::respell::markdown(contents["value"].as_str().unwrap_or("")) })
        }
        // `{ language, value }`: a piece of code.
        Value::Object(_) if contents["language"] == "rust" => {
            json!({ "language": "rustim", "value": rustim::respell::code(contents["value"].as_str().unwrap_or("")) })
        }
        other => other.clone(),
    }
}

/// A signature from rust-analyzer, in Rustim spelling. A parameter is
/// marked in the signature by its text, so it is respelled the same way.
fn respell_signature(signature: &mut Value) {
    let label = signature["label"].as_str().unwrap_or("").to_string();
    let units: Vec<u16> = label.encode_utf16().collect();
    signature["label"] = json!(rustim::respell::code(&label));
    for parameter in signature["parameters"].as_array_mut().into_iter().flatten() {
        // Either the text, or where it is in the signature.
        let text = match &parameter["label"] {
            Value::String(text) => text.clone(),
            Value::Array(ends) => {
                let end = |i: usize| (ends[i].as_u64().unwrap_or(0) as usize).min(units.len());
                String::from_utf16_lossy(&units[end(0).min(end(1))..end(1)])
            }
            _ => continue,
        };
        parameter["label"] = json!(rustim::respell::code(&text));
    }
    if !signature["documentation"].is_null() {
        signature["documentation"] = hover_contents(&signature["documentation"]);
    }
}

/// A hint from rust-analyzer, placed in the `.rim` file. `None` if its
/// place is not one that was written there.
fn inlay_hint(compiled: &Compiled, hint: &Value) -> Option<Value> {
    let (src, rust, map) = (&compiled.src, &compiled.rust, &compiled.map);
    let at = offset(rust, &hint["position"]);
    let kind = hint["kind"].as_u64()?;
    // A name that ends (a type hint) or starts (a parameter hint) here must
    // be the same name in the source: not one the translation made up.
    let named = |start: usize| {
        let span = map.to_source(src, rust, start)?;
        let (from, to) = rustim::sourcemap::word_at(rust, start)?;
        (src.get(span.start..span.end) == rust.get(from..to)).then_some(span)
    };
    let before = at > 0 && rustim::sourcemap::word_at(rust, at - 1).is_some_and(|(_, end)| end == at);
    let after = rustim::sourcemap::word_at(rust, at).is_some_and(|(start, _)| start == at);
    let place = match kind {
        1 if before => named(at - 1)?.end,
        1 => map.edge_to_source(at, true)?,
        2 if after => map.edge_to_source(at, false).or_else(|| named(at).map(|s| s.start))?,
        2 => map.edge_to_source(at, false)?,
        _ => return None,
    };
    let text = match &hint["label"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().filter_map(|p| p["value"].as_str()).collect(),
        _ => return None,
    };
    // `: Vec<u8>` and `-> bool` are a mark and a type; `name:` is a name.
    let label = match [": ", "-> "].iter().find_map(|mark| text.strip_prefix(mark).map(|rest| (mark, rest))) {
        Some((mark, rest)) => format!("{mark}{}", rustim::respell::code(rest)),
        None => text,
    };
    let mut out = json!({ "position": position(src, place), "label": label, "kind": kind });
    for key in ["paddingLeft", "paddingRight"] {
        if !hint[key].is_null() {
            out[key] = hint[key].clone();
        }
    }
    Some(out)
}

/// The `use` line that imports a path rust-analyzer gave, in Rust.
fn use_line(indent: &str, path: &str) -> String {
    format!("{indent}use {}\n", path.replace("::", "."))
}

/// Where a new `use` line goes for code at `at`: the line (counted from
/// zero) and its indentation. It follows the last `use` of the module that
/// `at` is in, or comes before that module's first item, or the first
/// statement of a single-file program.
fn import_place(src: &str, at: usize) -> Option<(usize, String)> {
    // A single-file program's statements are no items.
    let file = rustim::parser::parse(src).or_else(|_| rustim::parser::parse_script_with_comments(src).map(|(f, _)| f)).ok()?;
    let mut items: &[ast::Item] = &file.items;
    let mut statement = file.script.first().map(|s| s.span.start);
    // Into the inline modules around the position.
    while let Some(inner) = items.iter().find_map(|item| match &item.kind {
        ItemKind::Mod { items: Some(inner), .. } if item.span.start <= at && at <= item.span.end && !inner.is_empty() => Some(inner),
        _ => None,
    }) {
        items = inner;
        statement = None;
    }
    let line_of = |offset: usize| src[..offset.min(src.len())].matches('\n').count();
    let lines: Vec<&str> = src.lines().collect();
    let first = items.first().map(|item| item.span.start).into_iter().chain(statement).min()?;
    let indent = |line: usize| {
        let text = lines.get(line).copied().unwrap_or("");
        text[..text.len() - text.trim_start().len()].to_string()
    };
    if let Some(last_use) = items.iter().rfind(|item| matches!(item.kind, ItemKind::Use(_))) {
        let line = line_of(last_use.span.end.saturating_sub(1).max(last_use.span.start));
        return Some((line + 1, indent(line_of(last_use.span.start))));
    }
    // Above the first item, and above the comments and attributes that are
    // its own. What starts the file itself (`//!`, `@!`) stays on top.
    let mut line = line_of(first);
    let own = indent(line);
    while line > 0 {
        let above = lines[line - 1];
        let text = above.trim_start();
        let mine = above.len() - text.len() == own.len()
            && (text.starts_with("//") || text.starts_with('@'))
            && !text.starts_with("//!")
            && !text.starts_with("@!");
        if !mine {
            break;
        }
        line -= 1;
    }
    Some((line, own))
}

/// A completion from rust-analyzer, as the editor should apply it to the
/// `.rim` file. Edits are ranges in the Rust file, so only the text is kept
/// and the editor replaces the word at the cursor.
fn completion_item(item: &Value) -> Value {
    let mut out = json!({ "label": item["label"] });
    // A name that needs a `use` says which: `HashMap(use std::collections::HashMap)`.
    if let Some(label) = item["label"].as_str()
        && let Some(at) = label.find("(use ")
    {
        out["label"] = json!(format!("{}{}", &label[..at], label[at..].replace("::", ".")));
    }
    for key in ["kind", "detail", "documentation", "sortText", "filterText", "deprecated", "tags", "labelDetails", "preselect"] {
        if !item[key].is_null() {
            out[key] = item[key].clone();
        }
    }
    // Signatures and types, in Rustim spelling.
    if let Some(detail) = item["detail"].as_str() {
        out["detail"] = json!(rustim::respell::code(detail));
    }
    for key in ["detail", "description"] {
        if let Some(text) = item["labelDetails"][key].as_str() {
            out["labelDetails"][key] = json!(rustim::respell::code(text));
        }
    }
    let snippet = item["insertTextFormat"] == 2;
    let text = item["textEdit"]["newText"].as_str().or(item["insertText"].as_str()).filter(|_| !snippet);
    let text = text.or(item["filterText"].as_str()).or(item["label"].as_str()).unwrap_or("");
    // Paths are written with dots in Rustim.
    out["insertText"] = json!(text.replace("::", "."));
    out
}

/// Run the server until the editor closes the connection.
pub fn run(analyzer_command: Option<String>) -> Result<i32, String> {
    let client = Client(Arc::new(Mutex::new(Box::new(io::stdout()))));
    let shared = Arc::new(Shared { client, diagnostics: Mutex::default() });
    let (checks, requests) = mpsc::channel();
    let checker = shared.clone();
    // It compiles the files, which takes the stack that `main` gives the
    // rest of the work.
    thread::Builder::new()
        .name("check".into())
        .stack_size(rustim::depth::STACK)
        .spawn(move || check_loop(checker, requests))
        .map_err(|e| format!("cannot start a thread: {e}"))?;

    let mut server = Server {
        shared,
        docs: HashMap::new(),
        checks,
        analyzers: HashMap::new(),
        analyzer_command,
        watches_files: false,
        refreshes_hints: false,
        roots: HashSet::new(),
        shutdown: false,
    };
    let mut input = BufReader::new(io::stdin().lock());
    loop {
        match read_frame(&mut input) {
            Ok(Some(body)) => {
                let message = match serde_json::from_slice::<Value>(&body) {
                    Ok(message) => message,
                    Err(e) => {
                        // JSON-RPC answers with a parse error, to no
                        // request in particular, and goes on.
                        let why = format!("a message from the editor is not JSON: {e}");
                        server.shared.client.error(&Value::Null, -32700, &why);
                        server.shared.client.log(&why);
                        continue;
                    }
                };
                match report::guarded(|| server.handle(&message)) {
                    Ok(true) => {}
                    Ok(false) => break,
                    Err(why) => {
                        // A request is answered all the same, so that the
                        // editor does not wait for it.
                        if let Some(id) = message.get("id").filter(|id| !id.is_null())
                            && message.get("method").is_some()
                        {
                            server.shared.client.error(id, -32603, &why);
                        }
                        server.shared.client.log(&why);
                    }
                }
            }
            Ok(None) => break,
            Err(e) => return Err(format!("cannot read from the editor: {e}")),
        }
    }
    for analyzer in server.analyzers.values().flatten() {
        analyzer.stop();
    }
    Ok(if server.shutdown { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A canonical path on Windows, `\\?\C:\...`, is a plain `file:///C:/...`.
    #[test]
    fn a_verbatim_path_is_a_plain_uri() {
        assert_eq!(path_to_uri(Path::new(r"\\?\C:\work\my app\src\main.rim")), "file:///C:/work/my%20app/src/main.rim");
        assert_eq!(path_to_uri(Path::new("/home/me/app/src/main.rim")), "file:///home/me/app/src/main.rim");
    }

    /// VS Code on Windows names a file `file:///c%3A/...`; the path starts
    /// at the drive, with no `/` before it.
    #[test]
    fn a_uri_from_an_editor_is_a_path() {
        assert_eq!(uri_to_path("file:///c%3A/work/my%20app/src/main.rim"), Some(PathBuf::from("c:/work/my app/src/main.rim")));
        assert_eq!(uri_to_path("file:///C:/work/app/src/main.rim"), Some(PathBuf::from("C:/work/app/src/main.rim")));
        assert_eq!(uri_to_path("file:///home/me/my%20app/src/main.rim"), Some(PathBuf::from("/home/me/my app/src/main.rim")));
        // Not a path: no `/` where the path starts.
        assert_eq!(uri_to_path(r"file://C:\work\app\src\main.rim"), None);
        assert_eq!(uri_to_path("untitled:Untitled-1"), None);
    }
}
