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

use crate::lsp::{Compiled, OpenFiles, offset, path_to_uri, range, read_message, uri_to_path, write_message};
use crate::project::Layout;

type Pending = Arc<Mutex<HashMap<i64, Sender<Value>>>>;

pub struct Analyzer {
    layout: Layout,
    shadow: PathBuf,
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    pending: Pending,
    next_id: AtomicI64,
}

impl Analyzer {
    /// Start rust-analyzer on the shadow copy at `shadow`.
    pub fn start(command: &str, layout: Layout, shadow: PathBuf) -> io::Result<Arc<Analyzer>> {
        let mut child = Command::new(command)
            .current_dir(&shadow)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");
        let analyzer = Arc::new(Analyzer {
            layout,
            shadow,
            stdin: Mutex::new(stdin),
            child: Mutex::new(child),
            pending: Arc::default(),
            next_id: AtomicI64::new(1),
        });

        let reader = analyzer.clone();
        thread::spawn(move || {
            let mut input = BufReader::new(stdout);
            while let Ok(Some(message)) = read_message(&mut input) {
                reader.receive(&message);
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
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                        "completion": {
                            "completionItem": { "snippetSupport": false, "documentationFormat": ["markdown", "plaintext"] },
                        },
                        "definition": { "linkSupport": false },
                    },
                },
                // `rim` runs `cargo check` itself and reports what it finds
                // against the .rim files, so rust-analyzer need not.
                "initializationOptions": { "checkOnSave": false, "files": { "watcher": "server" } },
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
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        self.pending.lock().unwrap().insert(id, tx);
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
            }
            // Progress reports and its own diagnostics, which are not used.
            Some(_) => {}
            None => {
                let waiting = id.as_i64().and_then(|id| self.pending.lock().unwrap().remove(&id));
                if let Some(waiting) = waiting {
                    let _ = waiting.send(message["result"].clone());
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

    fn location(&self, location: &Value, open: &OpenFiles) -> Value {
        let unchanged = || location.clone();
        let Some(path) = location["uri"].as_str().and_then(uri_to_path) else { return unchanged() };
        // Somewhere outside the project (the standard library, a
        // dependency): the Rust source is the right place to show.
        let Some(source) = self.layout.source_path(&self.shadow, &path) else { return unchanged() };
        if source.extension().and_then(|e| e.to_str()) != Some("rim") {
            // A hand-written Rust file, copied unchanged: same position.
            return json!({ "uri": path_to_uri(&source), "range": location["range"] });
        }
        let (uri, compiled) = match open.get(&path) {
            Some((uri, compiled)) => (uri.clone(), compiled.clone()),
            None => {
                // Not open in the editor: what is on disk is what was translated.
                let Ok(src) = fs::read_to_string(&source) else { return unchanged() };
                let Ok(out) = rustim::compile(&src) else { return unchanged() };
                (path_to_uri(&source), Arc::new(Compiled { src, rust: out.rust, map: out.map }))
            }
        };
        let at = offset(&compiled.rust, &location["range"]["start"]);
        let span = compiled.map.to_source(&compiled.src, &compiled.rust, at).unwrap_or_default();
        json!({ "uri": uri, "range": range(&compiled.src, span) })
    }
}
