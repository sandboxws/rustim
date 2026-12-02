//! Tests for `rim lsp`: a scripted editor talks to the real server.
//!
//! The second test needs `rust-analyzer` and is skipped when it is not
//! installed. It waits for rust-analyzer to load the standard library, which
//! takes a few seconds.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (path, dest) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            if entry.file_name() != "target" {
                copy_dir(&path, &dest);
            }
        } else {
            fs::copy(&path, &dest).unwrap();
        }
    }
}

/// A copy of the workspace example that a test may change.
fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rim-lsp-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    copy_dir(&root().join("examples/workspace"), &dir);
    dir.canonicalize().unwrap()
}

fn uri(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// The LSP position of the `nth` occurrence of `needle`, plus `delta` characters.
fn at(text: &str, needle: &str, nth: usize, delta: usize) -> Value {
    let found = text.match_indices(needle).nth(nth).unwrap_or_else(|| panic!("`{needle}` #{nth} not in the text")).0 + delta;
    let line_start = text[..found].rfind('\n').map(|i| i + 1).unwrap_or(0);
    json!({ "line": text[..found].matches('\n').count(), "character": found - line_start })
}

struct Editor {
    child: Child,
    stdin: ChildStdin,
    incoming: Receiver<Value>,
    /// Messages read while waiting for something else.
    seen: Vec<Value>,
    next_id: i64,
}

impl Editor {
    fn start(args: &[&str]) -> Editor {
        let mut child = Command::new(env!("CARGO_BIN_EXE_rim"))
            .arg("lsp")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("rim lsp starts");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (tx, incoming) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    if stdout.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length:") {
                        length = value.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                if stdout.read_exact(&mut body).is_err() || tx.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        let mut editor = Editor { child, stdin, incoming, seen: Vec::new(), next_id: 0 };
        let result = editor.request("initialize", json!({ "processId": null, "capabilities": {} }));
        assert_eq!(result["serverInfo"]["name"], "rim");
        editor.notify("initialized", json!({}));
        editor
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Send a request and wait for its result.
    fn request(&mut self, method: &str, params: Value) -> Value {
        self.next_id += 1;
        let id = self.next_id;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        loop {
            let message = self.incoming.recv_timeout(Duration::from_secs(60)).unwrap_or_else(|_| panic!("no answer to {method}"));
            if message["id"] == id && message.get("method").is_none() {
                assert!(message.get("error").is_none(), "{method} failed: {message}");
                return message["result"].clone();
            }
            self.seen.push(message);
        }
    }

    /// Wait for diagnostics on `uri` that satisfy `wanted`.
    fn diagnostics(&mut self, uri: &str, wanted: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(180);
        loop {
            let found = self.seen.iter().position(|m| {
                m["method"] == "textDocument/publishDiagnostics"
                    && m["params"]["uri"] == uri
                    && wanted(m["params"]["diagnostics"].as_array().unwrap())
            });
            if let Some(i) = found {
                return self.seen.remove(i)["params"]["diagnostics"].as_array().unwrap().clone();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self.incoming.recv_timeout(left).unwrap_or_else(|_| panic!("the expected diagnostics for {uri} never came"));
            self.seen.push(message);
        }
    }

    fn open(&mut self, path: &Path) -> (String, String) {
        let (uri, text) = (uri(path), fs::read_to_string(path).unwrap());
        let document = json!({ "uri": uri, "languageId": "rustim", "version": 1, "text": text });
        self.notify("textDocument/didOpen", json!({ "textDocument": document }));
        (uri, text)
    }

    fn replace(&mut self, uri: &str, text: &str) {
        self.notify("textDocument/didChange", json!({ "textDocument": { "uri": uri, "version": 2 }, "contentChanges": [{ "text": text }] }));
    }

    fn stop(mut self) {
        assert_eq!(self.request("shutdown", Value::Null), Value::Null);
        self.notify("exit", Value::Null);
        assert!(self.child.wait().unwrap().success());
    }
}

#[test]
fn errors_formatting_and_the_outline() {
    let dir = workspace("basic");
    let mut editor = Editor::start(&["--no-rust-analyzer"]);
    let main = dir.join("crates/app/src/main.rim");
    let (main_uri, text) = editor.open(&main);

    // A project without mistakes has nothing to report.
    assert!(editor.diagnostics(&main_uri, |d| d.is_empty()).is_empty());

    // A syntax error shows up while typing, without saving.
    editor.replace(&main_uri, &text.replace("for shape in &all", "for shape in in &all"));
    let found = editor.diagnostics(&main_uri, |d| !d.is_empty());
    assert_eq!(found[0]["source"], "rim");
    assert_eq!(found[0]["message"], "expected an expression, found `in`");
    assert_eq!(found[0]["range"]["start"], at(&text, "for shape in ", 0, "for shape in ".len()));

    // An edit to part of the text (rather than a whole new text) fixes it.
    let extra = at(&text, "for shape in ", 0, "for shape in ".len());
    let mut end = extra.clone();
    end["character"] = json!(extra["character"].as_u64().unwrap() + 3);
    editor.notify(
        "textDocument/didChange",
        json!({ "textDocument": { "uri": main_uri, "version": 3 }, "contentChanges": [{ "range": { "start": extra, "end": end }, "text": "" }] }),
    );
    assert!(editor.diagnostics(&main_uri, |d| d.is_empty()).is_empty());

    // A type error shows up on save, at the right place in the .rim file,
    // and one in another member shows up on that member's file.
    let wrong = text.replace("println(\"largest: {biggest.name()}\")", "let n: u8 = biggest.name()\n    println(\"largest: {n}\")");
    editor.replace(&main_uri, &wrong);
    fs::write(&main, &wrong).unwrap();
    let lib = dir.join("crates/shapes/src/lib.rim");
    let lib_text = fs::read_to_string(&lib).unwrap();
    fs::write(&lib, format!("{lib_text}\nfn unused()\n  let x = 1\n")).unwrap();
    editor.notify("textDocument/didSave", json!({ "textDocument": { "uri": main_uri } }));
    let found = editor.diagnostics(&main_uri, |d| d.iter().any(|x| x["source"] == "rustc"));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["code"], "E0308");
    assert_eq!(found[0]["severity"], 1);
    assert!(found[0]["message"].as_str().unwrap().starts_with("mismatched types\nexpected `u8`, found `&str`"));
    assert_eq!(found[0]["range"]["start"], at(&wrong, "biggest.name()\n", 0, 0));
    assert_eq!(found[0]["relatedInformation"][0]["message"], "expected due to this");
    let found = editor.diagnostics(&uri(&lib), |d| !d.is_empty());
    let unused = found.iter().find(|d| d["message"].as_str().unwrap().contains("function `unused` is never used")).unwrap();
    assert_eq!(unused["severity"], 2);
    let lines = lib_text.lines().count() as u64;
    assert_eq!(unused["range"], json!({ "start": { "line": lines + 1, "character": 3 }, "end": { "line": lines + 1, "character": 9 } }));

    // Fixing and saving clears both files.
    fs::write(&main, &text).unwrap();
    fs::write(&lib, &lib_text).unwrap();
    editor.replace(&main_uri, &text);
    editor.notify("textDocument/didSave", json!({ "textDocument": { "uri": main_uri } }));
    assert!(editor.diagnostics(&main_uri, |d| d.is_empty()).is_empty());
    assert!(editor.diagnostics(&uri(&lib), |d| d.is_empty()).is_empty());

    // Formatting gives back the tidy text as one edit.
    editor.replace(&main_uri, &text.replace("let all = vec(", "let   all=vec("));
    let edits = editor.request("textDocument/formatting", json!({ "textDocument": { "uri": main_uri }, "options": { "tabSize": 2, "insertSpaces": true } }));
    assert_eq!(edits[0]["newText"], text);
    assert_eq!(edits[0]["range"]["start"], json!({ "line": 0, "character": 0 }));
    editor.replace(&main_uri, &text);
    let edits = editor.request("textDocument/formatting", json!({ "textDocument": { "uri": main_uri }, "options": {} }));
    assert_eq!(edits, json!([]), "formatted text needs no edits");

    // The outline of a file with types, methods and tests.
    let (lib_uri, lib_text) = editor.open(&lib);
    let outline = editor.request("textDocument/documentSymbol", json!({ "textDocument": { "uri": lib_uri } }));
    let names = |list: &Value| -> Vec<String> {
        list.as_array().unwrap().iter().map(|s| format!("{}:{}", s["name"].as_str().unwrap(), s["kind"])).collect()
    };
    assert_eq!(
        names(&outline),
        ["Shape:10", "largest:12", "test \"a square beats a small circle\":12", "test \"nothing is largest in an empty list\":12"]
    );
    assert_eq!(names(&outline[0]["children"]), ["Circle:22", "Rect:22", "area:6", "name:6"]);
    assert_eq!(outline[0]["selectionRange"]["start"], at(&lib_text, "Shape", 0, 0));
    assert_eq!(outline[0]["range"]["start"], at(&lib_text, "@derive", 0, 0));

    // Without rust-analyzer the server does not offer what needs it.
    let capabilities = editor.request("initialize", json!({ "capabilities": {} }))["capabilities"].clone();
    assert!(capabilities.get("hoverProvider").is_none());
    assert_eq!(capabilities["documentFormattingProvider"], true);

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn hover_definition_references_and_completion() {
    if Command::new("rust-analyzer").arg("--version").output().is_err() {
        eprintln!("skipped: rust-analyzer is not installed");
        return;
    }
    let dir = workspace("semantic");
    let mut editor = Editor::start(&[]);
    let main = dir.join("crates/app/src/main.rim");
    let (main_uri, text) = editor.open(&main);
    let document = json!({ "uri": main_uri });

    // rust-analyzer answers with nothing until it has loaded the project.
    let on_largest = at(&text, "largest(&all)", 0, 2);
    let deadline = Instant::now() + Duration::from_secs(240);
    let hover = loop {
        let hover = editor.request("textDocument/hover", json!({ "textDocument": document, "position": on_largest }));
        if !hover.is_null() {
            break hover;
        }
        assert!(Instant::now() < deadline, "rust-analyzer never answered");
        std::thread::sleep(Duration::from_secs(1));
    };
    let shown = hover["contents"]["value"].as_str().unwrap();
    // The signature is rust-analyzer's, respelled as it is written in the .rim file.
    assert!(shown.contains("```rustim\npub fn largest(shapes: &[Shape]) -> &Shape?\n```"), "{shown}");
    assert!(shown.contains("The shape with the largest area"), "the doc comment is shown: {shown}");

    // A function in another member, written in Rustim: its name in the .rim file.
    let lib_text = fs::read_to_string(dir.join("crates/shapes/src/lib.rim")).unwrap();
    let found = editor.request("textDocument/definition", json!({ "textDocument": document, "position": on_largest }));
    assert_eq!(found[0]["uri"], uri(&dir.join("crates/shapes/src/lib.rim")));
    assert_eq!(found[0]["range"]["start"], at(&lib_text, "pub fn largest", 0, 7));
    assert_eq!(found[0]["range"]["end"], at(&lib_text, "pub fn largest", 0, 14));

    // A method, reached through a local variable.
    let on_name = at(&text, "shape.name()", 0, 7);
    let found = editor.request("textDocument/definition", json!({ "textDocument": document, "position": on_name }));
    assert_eq!(found[0]["range"]["start"], at(&lib_text, "pub fn name", 0, 7));

    // A function in a member written in Rust: the .rs file in the project,
    // not its copy under target/.
    let on_round = at(&text, "round_to(shape", 0, 2);
    let found = editor.request("textDocument/definition", json!({ "textDocument": document, "position": on_round }));
    assert_eq!(found[0]["uri"], uri(&dir.join("crates/legacy/src/lib.rs")));
    assert_eq!(found[0]["range"]["start"], json!({ "line": 3, "character": 7 }));

    // Every use of a local variable, including one inside a loop header.
    let on_all = at(&text, "let all", 0, 5);
    let params = json!({ "textDocument": document, "position": on_all, "context": { "includeDeclaration": true } });
    let found = editor.request("textDocument/references", params);
    let mut starts: Vec<String> = found.as_array().unwrap().iter().map(|l| l["range"]["start"].to_string()).collect();
    starts.sort();
    let expected = [at(&text, "let all", 0, 4), at(&text, "in &all", 0, 4), at(&text, "largest(&all)", 0, 9)];
    let mut expected: Vec<String> = expected.iter().map(Value::to_string).collect();
    expected.sort();
    assert_eq!(starts, expected);
    assert!(found.as_array().unwrap().iter().all(|l| l["uri"] == main_uri));

    // Completion on a line that is still being typed and does not parse.
    let labels = |result: &Value| -> Vec<String> {
        result["items"].as_array().unwrap().iter().map(|i| i["label"].as_str().unwrap().to_string()).collect()
    };
    let typing = text.replace("    println(\"largest:", "    biggest.\n    println(\"largest:");
    editor.replace(&main_uri, &typing);
    let params = json!({
        "textDocument": document,
        "position": at(&typing, "biggest.\n", 0, 8),
        "context": { "triggerKind": 2, "triggerCharacter": "." },
    });
    let methods = labels(&editor.request("textDocument/completion", params));
    assert!(methods.contains(&"area".to_string()) && methods.contains(&"name".to_string()), "{methods:?}");

    // After a type, Rust's `::` is Rustim's `.`: variants and functions.
    let typing = text.replace("    println(\"largest:", "    let s = Shape.\n    println(\"largest:");
    editor.replace(&main_uri, &typing);
    let params = json!({ "textDocument": document, "position": at(&typing, "Shape.\n", 0, 6) });
    let result = editor.request("textDocument/completion", params);
    let members = labels(&result);
    assert!(members.contains(&"Circle".to_string()) && members.contains(&"area".to_string()), "{members:?}");
    let items = result["items"].as_array().unwrap();
    assert!(items.iter().all(|i| i.get("textEdit").is_none()), "edits in the Rust file are not passed on");

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}
