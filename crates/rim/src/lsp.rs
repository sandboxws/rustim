//! `rim lsp`: a language server for Rustim, speaking LSP on stdin and stdout.
//!
//! What it does itself:
//! - syntax errors as you type;
//! - rustc's errors and warnings when a file is opened or saved, by running
//!   `cargo check` on the shadow copy and translating the locations;
//! - formatting and the document outline.
//!
//! Hover, go to definition, references and completion need to understand
//! types, which Rustim leaves to Rust. For those the server runs
//! rust-analyzer on the shadow copy and translates positions both ways (see
//! `analyzer.rs`). Without rust-analyzer everything else still works.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use rustim::ast::{self, Fields, ItemKind, Member};
use rustim::{Diag, SourceMap, Span};
use serde_json::{Value, json};

use crate::analyzer::Analyzer;
use crate::{cargo, project, report};

/// Text put at the cursor so that a line still being typed can be compiled
/// and the cursor found again in the output.
const CURSOR: &str = "rim_cursor_marker";

// ---- the wire format ----

/// Read one message: `Content-Length` header, blank line, JSON body.
pub fn read_message(input: &mut impl BufRead) -> io::Result<Option<Value>> {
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
    serde_json::from_slice(&body).map(Some).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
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
        let mut out = self.0.lock().unwrap();
        let _ = write_message(&mut *out, &message);
    }

    fn notify(&self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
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
    let text = path.to_string_lossy().replace('\\', "/");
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
        self.diagnostics.lock().unwrap().uris.get(path).cloned().unwrap_or_else(|| path_to_uri(path))
    }

    /// Tell the editor what is currently known about a file. A syntax error
    /// hides rustc's messages, which were about an earlier version.
    fn publish(&self, path: &Path) {
        let (uri, list) = {
            let d = self.diagnostics.lock().unwrap();
            let uri = d.uris.get(path).cloned().unwrap_or_else(|| path_to_uri(path));
            let list = match d.syntax.get(path).filter(|s| !s.is_empty()) {
                Some(syntax) => syntax.clone(),
                None => d.checked.values().filter_map(|files| files.get(path)).flatten().cloned().collect(),
            };
            (uri, list)
        };
        self.client.notify("textDocument/publishDiagnostics", json!({ "uri": uri, "diagnostics": list }));
    }

    fn set_syntax(&self, path: &Path, error: Option<Value>) {
        self.diagnostics.lock().unwrap().syntax.insert(path.to_path_buf(), error.into_iter().collect());
        self.publish(path);
    }

    /// Replace the results of checking the project at `root`.
    fn set_checked(&self, root: &Path, found: HashMap<PathBuf, Vec<Value>>) {
        let mut touched: Vec<PathBuf> = found.keys().cloned().collect();
        let old = self.diagnostics.lock().unwrap().checked.insert(root.to_path_buf(), found);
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
    // Underline at least one character.
    let span = Span::new(diag.span.start, diag.span.end.max(diag.span.start + 1).min(source.len().max(diag.span.start)));
    json!({ "range": range(source, span), "severity": 1, "source": "rim", "message": message })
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
    layout: &project::Layout,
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
        let file = span["file_name"].as_str().unwrap_or("");
        let primary = span["is_primary"].as_bool().unwrap_or(false);
        let mut label = span["label"].as_str().unwrap_or("").to_string();
        if let Some(g) = project.generated(file) {
            label = report::respell(project, &label);
            let (start, end) = (span["byte_start"].as_u64().unwrap_or(0), span["byte_end"].as_u64().unwrap_or(0));
            if let Some(s) = g.map.locate(&g.source, &g.rust, start as usize, end as usize) {
                places.push(Place { path: g.rim_path.clone(), range: range(&g.source, s), primary, label });
            }
        } else if let Some(real) = layout.source_path(&project.shadow, &project.shadow.join(file)) {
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

/// Translate the project that `file` belongs to and run `cargo check` on it.
fn check(shared: &Shared, file: &Path) {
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
                rustc_diagnostics(shared, &layout, &project, msg, &mut found);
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
            let root = file.parent().and_then(|d| project::layout(d).ok()).map(|l| l.root);
            if let Some(root) = root
                && !roots.contains(&root)
            {
                roots.push(root);
                check(&shared, &file);
            }
        }
    }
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
            s["name"] = json!(format!("test \"{name}\""));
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
    shutdown: bool,
}

impl Server {
    fn compile(&mut self, uri: &str) {
        let Some(doc) = self.docs.get_mut(uri) else { return };
        match rustim::compile(&doc.text) {
            Ok(out) => {
                doc.sync(&out.rust);
                doc.compiled = Some(Arc::new(Compiled { src: doc.text.clone(), rust: out.rust, map: out.map }));
                self.shared.set_syntax(&doc.path, None);
            }
            Err(diag) => {
                doc.compiled = None;
                self.shared.set_syntax(&doc.path, Some(syntax_diagnostic(&doc.text, &diag)));
            }
        }
    }

    /// The rust-analyzer for the project that `path` is in, started if needed.
    fn analyzer(&mut self, path: &Path) -> Option<(Arc<Analyzer>, PathBuf)> {
        let command = self.analyzer_command.clone()?;
        let layout = project::layout(path.parent()?).ok()?;
        let shadow = layout.root.join("target").join("rim");
        let shadow_file = layout.shadow_path(&shadow, path)?;
        if !self.analyzers.contains_key(&layout.root) {
            // rust-analyzer needs the shadow copy to exist before it starts.
            // Files with syntax errors are simply missing from it for now.
            let _ = project::generate(&layout, &shadow, false, &mut |_, _, _, _| {});
            let root = layout.root.clone();
            let started = match Analyzer::start(&command, layout, shadow) {
                Ok(analyzer) => Some(analyzer),
                Err(e) => {
                    self.shared.client.log(&format!(
                        "rim: cannot start `{command}` ({e}). Hover, go to definition and completion are off; \
                         errors, formatting and the outline still work."
                    ));
                    None
                }
            };
            self.analyzers.insert(root.clone(), started);
            return self.analyzers[&root].clone().map(|a| (a, shadow_file));
        }
        self.analyzers[&layout.root].clone().map(|a| (a, shadow_file))
    }

    fn open(&mut self, params: &Value) {
        let document = &params["textDocument"];
        let (Some(uri), Some(text)) = (document["uri"].as_str(), document["text"].as_str()) else { return };
        let Some(path) = uri_to_path(uri) else { return };
        let path = fs::canonicalize(&path).unwrap_or(path);
        self.shared.diagnostics.lock().unwrap().uris.insert(path.clone(), uri.to_string());
        let (analyzer, shadow_file) = self.analyzer(&path).unzip();
        let doc = Doc { uri: uri.to_string(), path: path.clone(), text: text.to_string(), compiled: None, analyzer, shadow_file, sent: 0 };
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
        self.shared.diagnostics.lock().unwrap().syntax.remove(&doc.path);
        self.shared.publish(&doc.path);
        self.shared.diagnostics.lock().unwrap().uris.remove(&doc.path);
    }

    fn open_files(&self) -> OpenFiles {
        self.docs
            .values()
            .filter_map(|d| Some((d.shadow_file.clone()?, (d.uri.clone(), d.compiled.clone()?))))
            .collect()
    }

    /// Hover, definition and the like: ask rust-analyzer about the same
    /// name in the generated Rust, and translate the answer back.
    fn ask_analyzer(&mut self, id: &Value, method: &str, params: &Value) {
        let client = self.shared.client.clone();
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get(uri)) else {
            return client.reply(id, Value::Null);
        };
        let (Some(compiled), Some(analyzer), Some(file)) = (&doc.compiled, &doc.analyzer, &doc.shadow_file) else {
            return client.reply(id, Value::Null);
        };
        let at = offset(&doc.text, &params["position"]);
        let Some(target) = compiled.map.to_generated(&compiled.src, &compiled.rust, at) else {
            return client.reply(id, Value::Null);
        };
        let mut forwarded = params.clone();
        forwarded["textDocument"]["uri"] = json!(path_to_uri(file));
        forwarded["position"] = position(&compiled.rust, target);
        let answer = analyzer.request(method, forwarded);

        let (analyzer, open, id, method) = (analyzer.clone(), self.open_files(), id.clone(), method.to_string());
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
        let marked = format!("{}{CURSOR}{}", &doc.text[..at], &doc.text[at..]);
        let Ok(out) = rustim::compile(&marked) else { return client.reply(id, Value::Null) };
        let Some(target) = out.rust.find(CURSOR) else { return client.reply(id, Value::Null) };
        let rust = out.rust.replace(CURSOR, "");
        doc.sync(&rust);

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
            let items: Vec<Value> = items.iter().map(completion_item).collect();
            client.reply(&id, json!({ "isIncomplete": incomplete, "items": items }));
        });
    }

    fn format(&self, params: &Value) -> Value {
        let Some(doc) = params["textDocument"]["uri"].as_str().and_then(|uri| self.docs.get(uri)) else {
            return Value::Null;
        };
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
        match rustim::parser::parse(&doc.text) {
            Ok(file) => json!(item_symbols(&doc.text, &file.items, false)),
            Err(_) => Value::Null,
        }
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
                let mut capabilities = json!({
                    "positionEncoding": "utf-16",
                    "textDocumentSync": { "openClose": true, "change": 2, "save": true },
                    "documentFormattingProvider": true,
                    "documentSymbolProvider": true,
                });
                if semantic {
                    capabilities["hoverProvider"] = json!(true);
                    capabilities["definitionProvider"] = json!(true);
                    capabilities["typeDefinitionProvider"] = json!(true);
                    capabilities["implementationProvider"] = json!(true);
                    capabilities["referencesProvider"] = json!(true);
                    capabilities["completionProvider"] = json!({ "triggerCharacters": ["."] });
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
            "textDocument/hover"
            | "textDocument/definition"
            | "textDocument/typeDefinition"
            | "textDocument/implementation"
            | "textDocument/references" => self.ask_analyzer(id, method, params),
            "textDocument/completion" => self.complete(id, params),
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

/// A completion from rust-analyzer, as the editor should apply it to the
/// `.rim` file. Edits are ranges in the Rust file, so only the text is kept
/// and the editor replaces the word at the cursor.
fn completion_item(item: &Value) -> Value {
    let mut out = json!({ "label": item["label"] });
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
pub fn run(analyzer_command: Option<String>) -> Result<u8, String> {
    let client = Client(Arc::new(Mutex::new(Box::new(io::stdout()))));
    let shared = Arc::new(Shared { client, diagnostics: Mutex::default() });
    let (checks, requests) = mpsc::channel();
    let checker = shared.clone();
    thread::spawn(move || check_loop(checker, requests));

    let mut server =
        Server { shared, docs: HashMap::new(), checks, analyzers: HashMap::new(), analyzer_command, shutdown: false };
    let mut input = BufReader::new(io::stdin().lock());
    loop {
        match read_message(&mut input) {
            Ok(Some(message)) => {
                if !server.handle(&message) {
                    break;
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
