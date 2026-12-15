//! Runs rust-analyzer on the shadow copy of a project, for the questions
//! that need Rust's type information.
//!
//! The language server asks rust-analyzer about a position in the generated
//! Rust and gets back positions in generated Rust. This module holds the
//! connection and translates the answers to the project's own files.

use std::collections::HashMap;
use std::fs;
use std::io::{self, BufReader};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};

use crate::lsp::{Client, Compiled, OpenFiles, offset, path_to_uri, range, read_frame, uri_to_path, write_message};
use crate::project::Layout;

/// Who waits for an answer, and whether they want to be told of an error.
type Pending = Arc<Mutex<HashMap<i64, (Sender<Value>, bool)>>>;

/// A file of the project, found from the file rust-analyzer named.
enum Origin {
    /// A hand-written Rust file, copied unchanged: positions are the same.
    Rust(String),
    /// A `.rim` file, with what it compiles to.
    Rim(String, Arc<Compiled>),
}

/// What rust-analyzer works on, to find the file of the project that a
/// file it names stands for.
pub enum Sources {
    /// A package or a workspace, in its shadow copy.
    Project(Layout),
    /// A single-file program, the `src/main.rs` of a package of its own.
    Script(PathBuf),
}

pub struct Analyzer {
    sources: Sources,
    shadow: PathBuf,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    pending: Pending,
    next_id: AtomicI64,
    /// The editor, to be told when rust-analyzer's inlay hints have changed;
    /// `None` if it cannot be told.
    editor: Option<Client>,
}

impl Analyzer {
    /// Start rust-analyzer on the shadow copy at `shadow`. If `editor` is
    /// given, it is asked to refresh its inlay hints whenever rust-analyzer
    /// says that its own have changed.
    pub fn start(command: &str, sources: Sources, shadow: PathBuf, editor: Option<Client>) -> io::Result<Arc<Analyzer>> {
        let mut child = Command::new(command)
            .current_dir(&shadow)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let analyzer = Arc::new(Analyzer {
            sources,
            shadow,
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            pending: Arc::default(),
            next_id: AtomicI64::new(1),
            editor,
        });

        let reader = analyzer.clone();
        thread::spawn(move || {
            let mut input = BufReader::new(stdout);
            while let Ok(Some(body)) = read_frame(&mut input) {
                if let Ok(message) = serde_json::from_slice(&body) {
                    reader.receive(&message);
                }
            }
            // Nothing more will come: let everyone who is waiting give up.
            reader.pending.lock().unwrap().clear();
        });

        let root = path_to_uri(&analyzer.shadow);
        // No answer is awaited here. rust-analyzer reads its input in order,
        // so what is sent next is handled once it is ready.
        let _ = analyzer.request(
            "initialize",
            json!({
                "processId": std::process::id(),
                "rootUri": root,
                "workspaceFolders": [{ "uri": root, "name": "rim" }],
                "capabilities": {
                    "textDocument": {
                        // Actions with their titles, which is all that is read.
                        "codeAction": {
                            "codeActionLiteralSupport": { "codeActionKind": { "valueSet": ["quickfix"] } },
                        },
                        "signatureHelp": {
                            "signatureInformation": { "documentationFormat": ["markdown", "plaintext"] },
                        },
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                        "completion": {
                            "completionItem": {
                                "snippetSupport": false,
                                "documentationFormat": ["markdown", "plaintext"],
                                // rust-analyzer offers a name that needs a `use` only to a
                                // client that takes that edit later. The server writes the
                                // `use` line itself, from the path that comes with the name.
                                "resolveSupport": { "properties": ["additionalTextEdits"] },
                            },
                        },
                        "definition": { "linkSupport": false },
                    },
                    // A hint asked for before the analysis is done can be
                    // wrong (T32): rust-analyzer says when it has better ones.
                    "workspace": { "inlayHint": { "refreshSupport": analyzer.editor.is_some() } },
                },
                // `rim` runs `cargo check` itself and reports what it finds
                // against the .rim files, so rust-analyzer need not.
                // A hint at a closing brace has no place in a file without braces.
                "initializationOptions": {
                    "checkOnSave": false,
                    "files": { "watcher": "server" },
                    "inlayHints": { "closingBraceHints": { "enable": false } },
                },
            }),
        );
        analyzer.notify("initialized", json!({}));
        Ok(analyzer)
    }

    fn send(&self, message: &Value) {
        let mut stdin = self.stdin.lock().unwrap();
        let _ = write_message(&mut *stdin, message);
    }

    pub fn notify(&self, method: &str, params: Value) {
        self.send(&json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Send a request. The result arrives on the returned channel, which
    /// closes without one if rust-analyzer goes away.
    pub fn request(&self, method: &str, params: Value) -> Receiver<Value> {
        self.ask(method, params, false)
    }

    /// Send a request whose refusal matters: the answer is then
    /// `{ "refused": <rust-analyzer's message> }`.
    pub fn request_or_refusal(&self, method: &str, params: Value) -> Receiver<Value> {
        self.ask(method, params, true)
    }

    fn ask(&self, method: &str, params: Value, refusals: bool) -> Receiver<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, (tx, refusals));
        self.send(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        rx
    }

    fn receive(&self, message: &Value) {
        let id = &message["id"];
        match message["method"].as_str() {
            // A request to us, as the client. It must be answered or
            // rust-analyzer waits; none of them need more than an empty answer.
            Some(method) if !id.is_null() => {
                let result = match method {
                    "workspace/configuration" => {
                        let count = message["params"]["items"].as_array().map(Vec::len).unwrap_or(0);
                        json!(vec![Value::Null; count])
                    }
                    _ => Value::Null,
                };
                self.send(&json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                // Its hints have changed, and so have the editor's, which
                // are made from them.
                if method == "workspace/inlayHint/refresh"
                    && let Some(editor) = &self.editor
                {
                    editor.request("workspace/inlayHint/refresh", Value::Null);
                }
            }
            // Progress reports and its own diagnostics, which are not used.
            Some(_) => {}
            None => {
                let waiting = id.as_i64().and_then(|id| self.pending.lock().unwrap().remove(&id));
                if let Some((waiting, refusals)) = waiting {
                    let _ = waiting.send(match message["error"]["message"].as_str() {
                        Some(why) if refusals => json!({ "refused": why }),
                        _ => message["result"].clone(),
                    });
                }
            }
        }
    }

    pub fn stop(&self) {
        let _ = self.request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        let mut child = self.child.lock().unwrap();
        let _ = child.kill();
        let _ = child.wait();
    }

    /// Translate the locations in an answer (one, a list, or none) from
    /// generated files to the files they were generated from.
    pub fn locations(&self, result: &Value, open: &OpenFiles) -> Value {
        match result {
            Value::Array(list) => Value::Array(list.iter().map(|l| self.location(l, open)).collect()),
            Value::Object(_) => self.location(result, open),
            _ => Value::Null,
        }
    }

    /// The file of the project that a file in the shadow copy stands for.
    /// `None`: it is somewhere else (the standard library, a dependency),
    /// or it cannot be read.
    fn origin(&self, uri: &Value, open: &OpenFiles) -> Option<Origin> {
        let path = uri.as_str().and_then(uri_to_path)?;
        let source = match &self.sources {
            Sources::Project(layout) => layout.source_path(&self.shadow, &path)?,
            Sources::Script(rim) => (path == self.shadow.join("src").join("main.rs")).then(|| rim.clone())?,
        };
        if source.extension().and_then(|e| e.to_str()) != Some("rim") {
            return Some(Origin::Rust(path_to_uri(&source)));
        }
        if let Some((uri, compiled)) = open.get(&path) {
            return Some(Origin::Rim(uri.clone(), compiled.clone()));
        }
        // Not open in the editor: what is on disk is what was translated.
        let src = fs::read_to_string(&source).ok()?;
        let out = match self.sources {
            Sources::Project(_) => rustim::compile(&src),
            Sources::Script(_) => rustim::compile_script(&src),
        }
        .ok()?;
        Some(Origin::Rim(path_to_uri(&source), Arc::new(Compiled { src, rust: out.rust, map: out.map })))
    }

    fn location(&self, location: &Value, open: &OpenFiles) -> Value {
        match self.origin(&location["uri"], open) {
            // Outside the project the Rust source is the right place to show.
            None => location.clone(),
            Some(Origin::Rust(uri)) => json!({ "uri": uri, "range": location["range"] }),
            Some(Origin::Rim(uri, compiled)) => {
                let at = offset(&compiled.rust, &location["range"]["start"]);
                let span = compiled.map.to_source(&compiled.src, &compiled.rust, at).unwrap_or_default();
                json!({ "uri": uri, "range": range(&compiled.src, span) })
            }
        }
    }

    /// The edits of a rename, as edits to the project's own files.
    ///
    /// An edit to a `.rim` file's Rust is kept if it replaces a name that
    /// is written in the `.rim` file. A name can be in the Rust more often
    /// than it was written (an extension trait is declared and implemented):
    /// such edits fall on the same place, and one is kept.
    pub fn workspace_edit(&self, result: &Value, open: &OpenFiles) -> Value {
        let mut changes = serde_json::Map::new();
        let mut add = |uri: Value, edits: &Value| {
            let edits = edits.as_array().map(Vec::as_slice).unwrap_or(&[]);
            let (uri, translated): (String, Vec<Value>) = match self.origin(&uri, open) {
                None => return,
                Some(Origin::Rust(uri)) => (uri, edits.to_vec()),
                Some(Origin::Rim(uri, compiled)) => {
                    let (src, rust) = (&compiled.src, &compiled.rust);
                    let mut out: Vec<Value> = Vec::new();
                    for edit in edits {
                        let (start, end) = (offset(rust, &edit["range"]["start"]), offset(rust, &edit["range"]["end"]));
                        if rustim::sourcemap::word_at(rust, start) != Some((start, end)) {
                            continue;
                        }
                        let Some(span) = compiled.map.to_source(src, rust, start) else { continue };
                        if src.get(span.start..span.end) != rust.get(start..end) {
                            continue;
                        }
                        let edit = json!({ "range": range(src, span), "newText": edit["newText"] });
                        if !out.contains(&edit) {
                            out.push(edit);
                        }
                    }
                    (uri, out)
                }
            };
            if let Some(list) = changes.entry(uri).or_insert_with(|| json!([])).as_array_mut() {
                list.extend(translated);
            }
        };
        for (uri, edits) in result["changes"].as_object().into_iter().flatten() {
            add(json!(uri), edits);
        }
        for change in result["documentChanges"].as_array().into_iter().flatten() {
            add(change["textDocument"]["uri"].clone(), &change["edits"]);
        }
        json!({ "changes": changes })
    }
}
