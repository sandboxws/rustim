//! Tests for `rim lsp`: a scripted editor talks to the real server.
//!
//! The tests of hover, rename and the like need `rust-analyzer` and are
//! skipped when it is not installed. They wait for rust-analyzer to load the
//! standard library, which takes a few seconds.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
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

/// The URI an editor names a file by: `file:///home/me/app/x.rim`, and on
/// Windows `file:///C:/me/app/x.rim`, with no `\\?\` and no `\`.
fn uri(path: &Path) -> String {
    let text = path.display().to_string();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).replace('\\', "/");
    let mut uri = String::from(if text.starts_with('/') { "file://" } else { "file:///" });
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~' | b':') {
            uri.push(byte as char);
        } else {
            uri.push_str(&format!("%{byte:02X}"));
        }
    }
    uri
}

/// Whether rust-analyzer runs here. rustup's `rust-analyzer`, for a
/// toolchain without it, starts and then fails.
fn has_rust_analyzer() -> bool {
    Command::new("rust-analyzer").arg("--version").output().is_ok_and(|out| out.status.success())
}

/// The LSP position of the `nth` occurrence of `needle`, plus `delta` characters.
/// The completion of `name` that comes with a `use` line.
fn imported(result: &Value, name: &str) -> Value {
    let items = result["items"].as_array().cloned().unwrap_or_default();
    let found = items.into_iter().find(|i| i["insertText"] == name && i["additionalTextEdits"].is_array());
    found.unwrap_or_else(|| panic!("no completion of {name} with a `use` line in {result}"))
}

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
    /// Where the server builds single-file programs.
    cache: PathBuf,
}

impl Editor {
    fn start(args: &[&str]) -> Editor {
        Editor::start_with(args, json!({}))
    }

    /// Start the server for an editor with these capabilities.
    fn start_with(args: &[&str], capabilities: Value) -> Editor {
        // Single-file programs are built in the cache: one for each server,
        // removed when it stops.
        static SERVERS: AtomicUsize = AtomicUsize::new(0);
        let n = SERVERS.fetch_add(1, Ordering::Relaxed);
        let cache = std::env::temp_dir().join(format!("rim-lsp-{}-cache-{n}", std::process::id()));
        let mut child = Command::new(env!("CARGO_BIN_EXE_rim"))
            .arg("lsp")
            .args(args)
            .env("RIM_CACHE_DIR", &cache)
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
        let mut editor = Editor { child, stdin, incoming, seen: Vec::new(), next_id: 0, cache };
        let result = editor.request("initialize", json!({ "processId": null, "capabilities": capabilities }));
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

    /// Ask rust-analyzer, through the server, until it answers with
    /// something, as an editor asks again. It answers with nothing until it
    /// has loaded the project, and the server gives up on it after 20 s,
    /// which a busy machine may take for an answer that needs more of the
    /// analysis than the last one did.
    fn answered(&mut self, method: &str, params: Value) -> Value {
        let something = |v: &Value| {
            !v.is_null() && v.as_array().is_none_or(|a| !a.is_empty()) && v["items"].as_array().is_none_or(|a| !a.is_empty())
        };
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            let answer = self.request(method, params.clone());
            if something(&answer) {
                return answer;
            }
            assert!(Instant::now() < deadline, "rust-analyzer never answered {method}: {answer}");
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    /// Wait for a message from the server that satisfies `wanted`, and take
    /// it out of the messages seen.
    fn wait_for(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            if let Some(i) = self.seen.iter().position(&wanted) {
                return self.seen.remove(i);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            let message = self.incoming.recv_timeout(left).unwrap_or_else(|_| panic!("{what} never came"));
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

    /// Forget the diagnostics on `uri` seen so far, so that the next wait
    /// finds what was published after them.
    fn forget(&mut self, uri: &str) {
        self.seen.retain(|m| !(m["method"] == "textDocument/publishDiagnostics" && m["params"]["uri"] == uri));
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
        let _ = fs::remove_dir_all(&self.cache);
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
    assert_eq!(found[0]["code"], "RIM0001");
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

    // Rustim's own lint warns while typing about a long body with no blank
    // line, at the level the package sets.
    let dense: String = (0..21).map(|i| format!("  let x{i} = {i}\n")).collect();
    let long = format!("{text}\nfn dense()\n{dense}");
    editor.forget(&main_uri);
    editor.replace(&main_uri, &long);
    let found = editor.diagnostics(&main_uri, |d| !d.is_empty());
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0]["source"], "rim");
    assert_eq!(found[0]["code"], "dense_body");
    assert_eq!(found[0]["severity"], 2);
    assert!(found[0]["message"].as_str().unwrap().starts_with("this function runs 21 lines without a blank line\nhelp: "));
    assert_eq!(found[0]["range"]["start"], at(&long, "fn dense", 0, 0));
    assert_eq!(found[0]["range"]["end"], at(&long, "fn dense", 0, "fn dense".len()));
    let manifest = dir.join("crates/app/Cargo.toml");
    let manifest_text = fs::read_to_string(&manifest).unwrap();
    for (level, severity) in [("deny", Some(1)), ("allow", None)] {
        editor.forget(&main_uri);
        fs::write(&manifest, format!("{manifest_text}\n[package.metadata.rustim.lints]\ndense_body = \"{level}\"\n")).unwrap();
        editor.replace(&main_uri, &format!("{long}\n"));
        let found = editor.diagnostics(&main_uri, |_| true);
        assert_eq!(found.first().map(|d| d["severity"].as_u64().unwrap()), severity, "{level}: {found:?}");
    }
    fs::write(&manifest, &manifest_text).unwrap();
    editor.replace(&main_uri, &text);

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
    if !has_rust_analyzer() {
        eprintln!("skipped: rust-analyzer is not installed");
        return;
    }
    let dir = workspace("semantic");
    let mut editor = Editor::start(&[]);
    let main = dir.join("crates/app/src/main.rim");
    let (main_uri, text) = editor.open(&main);
    let document = json!({ "uri": main_uri });

    let on_largest = at(&text, "largest(&all)", 0, 2);
    let hover = editor.answered("textDocument/hover", json!({ "textDocument": document, "position": on_largest }));
    let shown = hover["contents"]["value"].as_str().unwrap();
    // The signature is rust-analyzer's, respelled as it is written in the .rim file.
    assert!(shown.contains("```rustim\npub fn largest(shapes: &[Shape]) -> &Shape?\n```"), "{shown}");
    assert!(shown.contains("The shape with the largest area"), "the doc comment is shown: {shown}");

    // A function in another member, written in Rustim: its name in the .rim file.
    let lib_text = fs::read_to_string(dir.join("crates/shapes/src/lib.rim")).unwrap();
    let found = editor.answered("textDocument/definition", json!({ "textDocument": document, "position": on_largest }));
    assert_eq!(found[0]["uri"], uri(&dir.join("crates/shapes/src/lib.rim")));
    assert_eq!(found[0]["range"]["start"], at(&lib_text, "pub fn largest", 0, 7));
    assert_eq!(found[0]["range"]["end"], at(&lib_text, "pub fn largest", 0, 14));

    // A method, reached through a local variable.
    let on_name = at(&text, "shape.name()", 0, 7);
    let found = editor.answered("textDocument/definition", json!({ "textDocument": document, "position": on_name }));
    assert_eq!(found[0]["range"]["start"], at(&lib_text, "pub fn name", 0, 7));

    // A function in a member written in Rust: the .rs file in the project,
    // not its copy under target/.
    let on_round = at(&text, "round_to(shape", 0, 2);
    let found = editor.answered("textDocument/definition", json!({ "textDocument": document, "position": on_round }));
    assert_eq!(found[0]["uri"], uri(&dir.join("crates/legacy/src/lib.rs")));
    assert_eq!(found[0]["range"]["start"], json!({ "line": 3, "character": 7 }));

    // Every use of a local variable, including one inside a loop header.
    let on_all = at(&text, "let all", 0, 5);
    let params = json!({ "textDocument": document, "position": on_all, "context": { "includeDeclaration": true } });
    let found = editor.answered("textDocument/references", params);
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
    let methods = labels(&editor.answered("textDocument/completion", params));
    assert!(methods.contains(&"area".to_string()) && methods.contains(&"name".to_string()), "{methods:?}");

    // After a type, Rust's `::` is Rustim's `.`: variants and functions.
    let typing = text.replace("    println(\"largest:", "    let s = Shape.\n    println(\"largest:");
    editor.replace(&main_uri, &typing);
    let params = json!({ "textDocument": document, "position": at(&typing, "Shape.\n", 0, 6) });
    let result = editor.answered("textDocument/completion", params);
    let members = labels(&result);
    assert!(members.contains(&"Circle".to_string()) && members.contains(&"area".to_string()), "{members:?}");
    let items = result["items"].as_array().unwrap();
    assert!(items.iter().all(|i| i.get("textEdit").is_none()), "edits in the Rust file are not passed on");

    // A name that is not imported yet comes with its `use` line, in Rustim,
    // after the last `use` of the file.
    let typing = text.replace("    println(\"largest:", "    let counts = HashM\n    println(\"largest:");
    editor.replace(&main_uri, &typing);
    let params = json!({ "textDocument": document, "position": at(&typing, "HashM\n", 0, 5) });
    let result = editor.answered("textDocument/completion", params);
    let item = imported(&result, "HashMap");
    assert_eq!(item["label"], "HashMap(use std.collections.HashMap)", "{item}");
    let after_uses = json!({ "line": 2, "character": 0 });
    let edit = json!([{ "range": { "start": after_uses, "end": after_uses }, "newText": "use std.collections.HashMap\n" }]);
    assert_eq!(item["additionalTextEdits"], edit, "{item}");

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn rename_hints_signatures_imports_and_a_changed_manifest() {
    if !has_rust_analyzer() {
        eprintln!("skipped: rust-analyzer is not installed");
        return;
    }
    let dir = workspace("editing");
    let capabilities = json!({ "workspace": {
        "didChangeWatchedFiles": { "dynamicRegistration": true },
        "inlayHint": { "refreshSupport": true },
    } });
    let mut editor = Editor::start_with(&[], capabilities);
    let main = dir.join("crates/app/src/main.rim");
    let (main_uri, text) = editor.open(&main);
    let document = json!({ "uri": main_uri });
    let lib_uri = uri(&dir.join("crates/shapes/src/lib.rim"));
    let lib_text = fs::read_to_string(dir.join("crates/shapes/src/lib.rim")).unwrap();

    let on_largest = at(&text, "largest(&all)", 0, 2);
    editor.answered("textDocument/hover", json!({ "textDocument": document, "position": on_largest }));

    // The server asked to be told when a manifest changes.
    assert!(editor.seen.iter().any(|m| m["method"] == "client/registerCapability"
        && m["params"]["registrations"][0]["method"] == "workspace/didChangeWatchedFiles"));

    // Once it has loaded the project, rust-analyzer says that its inlay
    // hints have changed, and the server passes that on.
    let refresh = |m: &Value| m["method"] == "workspace/inlayHint/refresh" && m["id"].is_string();
    editor.wait_for("a refresh of the inlay hints", refresh);

    // Types that were not written, in Rustim spelling and at the name they
    // belong to; and the name of a parameter, before its argument. A hint
    // asked for before the analysis is done can be wrong (T32): the editor
    // asks again at the next refresh.
    let whole = json!({ "start": { "line": 0, "character": 0 }, "end": at(&text, "assert(HEADING", 0, 0) });
    let on_all = at(&text, "let all", 0, 7);
    let hints = loop {
        let hints = editor.answered("textDocument/inlayHint", json!({ "textDocument": document, "range": whole }));
        if hints.as_array().unwrap().iter().any(|h| h["position"] == on_all && h["label"] == ": Vec[Shape]") {
            break hints;
        }
        editor.wait_for(&format!("a refresh after the hints {hints}"), refresh);
    };
    let hints = hints.as_array().unwrap();
    let hint_at = |position: Value| hints.iter().find(|h| h["position"] == position).map(|h| h["label"].as_str().unwrap().to_string());
    assert_eq!(hint_at(on_all).as_deref(), Some(": Vec[Shape]"), "{hints:?}");
    assert_eq!(hint_at(at(&text, "for shape in", 0, 9)).as_deref(), Some(": &Shape"), "{hints:?}");
    assert_eq!(hint_at(at(&text, "largest(&all)", 0, 8)).as_deref(), Some("shapes:"), "{hints:?}");

    // The signature of the function whose arguments the cursor is in.
    let inside = at(&text, "largest(&all)", 0, 8);
    let help = editor.answered("textDocument/signatureHelp", json!({ "textDocument": document, "position": inside }));
    let signature = &help["signatures"][0];
    assert_eq!(signature["label"], "fn largest(shapes: &[Shape]) -> &Shape?", "{help}");
    assert_eq!(signature["parameters"][0]["label"], "shapes: &[Shape]", "{help}");

    // Renaming a function: where it is used, and where it is written, in
    // another package.
    let ready = editor.answered("textDocument/prepareRename", json!({ "textDocument": document, "position": on_largest }));
    assert_eq!(ready["placeholder"], "largest");
    assert_eq!(ready["range"]["start"], at(&text, "largest(&all)", 0, 0));
    let params = json!({ "textDocument": document, "position": on_largest, "newName": "biggest_of" });
    let renamed = editor.answered("textDocument/rename", params);
    let starts = |uri: &str| -> Vec<String> {
        let edits = renamed["changes"][uri].as_array().unwrap_or_else(|| panic!("no edits for {uri}: {renamed}"));
        assert!(edits.iter().all(|e| e["newText"] == "biggest_of"), "{renamed}");
        let mut starts: Vec<String> = edits.iter().map(|e| e["range"]["start"].to_string()).collect();
        starts.sort();
        starts
    };
    let sorted = |positions: Vec<Value>| -> Vec<String> {
        let mut out: Vec<String> = positions.iter().map(Value::to_string).collect();
        out.sort();
        out
    };
    assert_eq!(starts(&main_uri), sorted(vec![at(&text, "largest}", 0, 0), at(&text, "largest(&all)", 0, 0)]));
    let in_lib = vec![
        at(&lib_text, "pub fn largest", 0, 7),
        at(&lib_text, "assert_eq(largest", 0, 10),
        at(&lib_text, "assert(largest", 0, 7),
    ];
    assert_eq!(starts(&lib_uri), sorted(in_lib));
    // The edits end where the name ends: they replace it and nothing else.
    let first = &renamed["changes"][&main_uri][0]["range"];
    assert_eq!(first["end"]["character"].as_u64().unwrap() - first["start"]["character"].as_u64().unwrap(), 7);

    // A place that is not a name cannot be renamed.
    let on_text = at(&text, "\"largest:", 0, 0);
    let ready = editor.request("textDocument/prepareRename", json!({ "textDocument": document, "position": on_text }));
    assert!(ready.is_null(), "{ready}");

    // A name that is not imported: the fix is a `use` line after the others.
    let typing = text.replace("  print(\"{HEADING}\")\n", "  let seen: HashMap[String, u8] = HashMap.new()\n  print(\"{HEADING} {seen.len()}\")\n");
    editor.replace(&main_uri, &typing);
    let on_map = at(&typing, "HashMap.new", 0, 2);
    let params = json!({ "textDocument": document, "range": { "start": on_map, "end": on_map }, "context": { "diagnostics": [] } });
    let actions = editor.answered("textDocument/codeAction", params);
    let import = actions
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["title"] == "Import `std.collections.HashMap`")
        .unwrap_or_else(|| panic!("no import is offered: {actions}"));
    let edit = &import["edit"]["changes"][&main_uri][0];
    assert_eq!(edit["newText"], "use std.collections.HashMap\n");
    assert_eq!(edit["range"]["start"], json!({ "line": 2, "character": 0 }));
    assert_eq!(edit["range"]["end"], edit["range"]["start"]);

    // A dependency is added to the manifest. rust-analyzer is started again
    // and knows the new crate.
    fs::create_dir_all(dir.join("crates/extra/src")).unwrap();
    fs::write(dir.join("crates/extra/Cargo.toml"), "[package]\nname = \"extra\"\nversion = \"0.1.0\"\nedition = \"2024\"\n").unwrap();
    fs::write(dir.join("crates/extra/src/lib.rs"), "/// Seven.\npub fn seven() -> i64 {\n    7\n}\n").unwrap();
    let manifest = dir.join("crates/app/Cargo.toml");
    let mut wanted = fs::read_to_string(&manifest).unwrap();
    wanted.push_str("extra = { path = \"../extra\" }\n");
    fs::write(&manifest, wanted).unwrap();
    editor.notify("workspace/didChangeWatchedFiles", json!({ "changes": [{ "uri": uri(&manifest), "type": 2 }] }));
    let typing = text.replace("  print(\"{HEADING}\")\n", "  let n = extra.seven()\n  print(\"{HEADING} {n}\")\n");
    editor.replace(&main_uri, &typing);
    let hover = editor.answered("textDocument/hover", json!({ "textDocument": document, "position": at(&typing, "extra.seven()", 0, 8) }));
    let shown = hover["contents"]["value"].as_str().unwrap();
    assert!(shown.contains("pub fn seven() -> i64"), "{shown}");

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

/// A file changed outside the editor, by `git checkout` say, is checked
/// again once the editor reports the change, without a save.
#[test]
fn a_file_changed_outside_the_editor_is_checked_again() {
    let dir = workspace("outside");
    let watching = json!({ "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } } });
    let mut editor = Editor::start_with(&["--no-rust-analyzer"], watching);
    let (main_uri, _) = editor.open(&dir.join("crates/app/src/main.rim"));
    assert!(editor.diagnostics(&main_uri, |d| d.is_empty()).is_empty());

    // The server asks to be told of changes to Rustim and Rust files, as
    // well as to manifests.
    let registration = editor.wait_for("a request to watch files", |m| m["method"] == "client/registerCapability");
    let watchers = registration["params"]["registrations"][0]["registerOptions"]["watchers"].as_array().unwrap().clone();
    let globs: Vec<&str> = watchers.iter().map(|w| w["globPattern"].as_str().unwrap()).collect();
    assert_eq!(globs, ["**/Cargo.toml", "**/*.rim", "**/*.rs"]);

    // A mistake written into a file that is not open.
    let lib = dir.join("crates/shapes/src/lib.rim");
    let before = fs::read_to_string(&lib).unwrap();
    fs::write(&lib, format!("{before}\npub fn wrong() -> i32 = \"text\"\n")).unwrap();
    let changed = json!({ "changes": [{ "uri": uri(&lib), "type": 2 }] });
    editor.notify("workspace/didChangeWatchedFiles", changed.clone());
    let errors = |d: &[Value]| d.iter().any(|d| d["severity"] == 1);
    let found = editor.diagnostics(&uri(&lib), errors);
    assert_eq!(found[0]["source"], "rustc", "{found:?}");

    // Put back as it was, the file has no error again.
    fs::write(&lib, &before).unwrap();
    editor.notify("workspace/didChangeWatchedFiles", changed);
    editor.diagnostics(&uri(&lib), |d| !errors(d));

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

/// A lens over each test and over `fn main` carries the `rim` command that
/// runs it. A test's runs that test and no other, by the name the compiler
/// gave its function.
#[test]
fn code_lenses_run_a_test_or_the_program() {
    let dir = workspace("lenses");
    let mut editor = Editor::start(&["--no-rust-analyzer"]);
    let (lib_uri, lib_text) = editor.open(&dir.join("crates/shapes/src/lib.rim"));
    let lenses = editor.request("textDocument/codeLens", json!({ "textDocument": { "uri": lib_uri } }));
    let lenses = lenses.as_array().unwrap();
    assert_eq!(lenses.len(), 2, "{lenses:?}");
    assert_eq!(lenses[0]["range"]["start"], at(&lib_text, "test \"a square", 0, 0));
    assert_eq!(lenses[0]["command"]["title"], "▶ Run test");
    assert_eq!(lenses[0]["command"]["command"], "rustim.run");
    let runnable = &lenses[0]["command"]["arguments"][0];
    assert_eq!(runnable["label"], "test \"a square beats a small circle\"");
    assert_eq!(runnable["testPath"], "rim_tests::a_square_beats_a_small_circle");
    let cwd = PathBuf::from(runnable["cwd"].as_str().unwrap());
    assert!(cwd.ends_with("crates/shapes"), "{runnable}");

    let args: Vec<&str> = runnable["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
    let ran = Command::new(env!("CARGO_BIN_EXE_rim")).args(&args).current_dir(&cwd).output().unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    assert!(ran.status.success(), "{said}");
    // The library's other test is the one filtered out.
    assert!(said.contains("1 passed; 0 failed") && said.contains("1 filtered out"), "{said}");

    // An open document is found by its path too, however its URI is
    // spelled, and its text counts, not the file's.
    let more = format!("{lib_text}\ntest \"one more\"\n  assert(true)\n");
    editor.replace(&lib_uri, &more);
    let spelled = lib_uri.replace("/shapes/", "/%73hapes/");
    let found = editor.request("rim/runnables", json!({ "textDocument": { "uri": spelled } }));
    assert_eq!(found[2]["testPath"], "rim_tests::one_more", "{found}");

    // A program: a lens to run it, and one for its test. A file that is
    // not open is read from disk.
    let main = dir.join("crates/app/src/main.rim");
    let commands = |runnables: &Value| -> Vec<String> {
        let list = runnables.as_array().unwrap().iter();
        list.map(|r| r["args"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect::<Vec<_>>().join(" ")).collect()
    };
    let expected = ["run", "test rim_tests::the_heading_ends_with_a_line_break -- --exact"];
    let on_disk = editor.request("rim/runnables", json!({ "textDocument": { "uri": uri(&main) } }));
    assert_eq!(commands(&on_disk), expected);
    let (main_uri, main_text) = editor.open(&main);
    let runnables = editor.request("rim/runnables", json!({ "textDocument": { "uri": main_uri } }));
    assert_eq!(commands(&runnables), expected);
    assert_eq!(runnables[0]["range"]["start"], at(&main_text, "fn main", 0, 0));
    assert_eq!(runnables[0]["kind"], "run");

    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

/// A file in no package is a single-file program, as `rim run` takes it:
/// its statements are no error, and its functions are in the outline. It is
/// checked in the package `rim run` builds it in, so rustc's errors are found.
#[test]
fn a_single_file_program_is_read_as_one() {
    let dir = std::env::temp_dir().join(format!("rim-lsp-{}-script", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hello.rim");
    fs::write(&file, "fn double(n: i32) -> i32 = n * 2\n\nprintln(\"{}\", double(21))\n").unwrap();
    let mut editor = Editor::start(&["--no-rust-analyzer"]);
    let (file_uri, text) = editor.open(&file);
    assert!(editor.diagnostics(&file_uri, |d| d.is_empty()).is_empty());
    let outline = editor.request("textDocument/documentSymbol", json!({ "textDocument": { "uri": file_uri } }));
    assert_eq!(outline[0]["name"], "double", "{outline}");
    // Its lens runs it as `rim run` does, over its first statement.
    let lenses = editor.request("textDocument/codeLens", json!({ "textDocument": { "uri": file_uri } }));
    assert_eq!(lenses[0]["range"]["start"], at(&text, "println", 0, 0), "{lenses}");
    assert_eq!(lenses[0]["command"]["arguments"][0]["args"], json!(["run", "hello.rim"]), "{lenses}");
    // A mistake in it is still one.
    editor.replace(&file_uri, &text.replace("double(21))", "double(21)"));
    let found = editor.diagnostics(&file_uri, |d| !d.is_empty());
    assert_eq!(found[0]["source"], "rim", "{found:?}");

    // A mistake of types, saved, is rustc's, at the place it is in the file.
    let typed = "fn double(n: i32) -> i32 = n * 2\n\nlet half: String = double(21)\nprintln(\"{half}\")\n";
    fs::write(&file, typed).unwrap();
    editor.replace(&file_uri, typed);
    editor.notify("textDocument/didSave", json!({ "textDocument": { "uri": file_uri } }));
    let found = editor.diagnostics(&file_uri, |d| d.iter().any(|d| d["source"] == "rustc"));
    let error = found.iter().find(|d| d["source"] == "rustc" && d["severity"] == 1).unwrap_or_else(|| panic!("{found:?}"));
    assert_eq!(error["code"], "E0308", "{error}");
    assert_eq!(error["range"]["start"]["line"], 2, "{error}");
    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

/// rust-analyzer works on a single-file program too, in its package.
#[test]
fn a_single_file_program_has_hover_and_definitions() {
    if !has_rust_analyzer() {
        eprintln!("skipped: rust-analyzer is not installed");
        return;
    }
    let dir = std::env::temp_dir().join(format!("rim-lsp-{}-script-ra", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let file = dir.join("hello.rim");
    fs::write(&file, "fn double(n: i32) -> i32 = n * 2\n\nprintln(\"{}\", double(21))\n").unwrap();
    let mut editor = Editor::start(&[]);
    let (file_uri, text) = editor.open(&file);
    let document = json!({ "uri": file_uri });

    let on_call = at(&text, "double(21)", 0, 2);
    let hover = editor.answered("textDocument/hover", json!({ "textDocument": document, "position": on_call }));
    let shown = hover["contents"]["value"].as_str().unwrap_or_default();
    assert!(shown.contains("fn double(n: i32) -> i32"), "{hover}");

    let found = editor.answered("textDocument/definition", json!({ "textDocument": document, "position": on_call }));
    let target = if found.is_array() { found[0].clone() } else { found };
    assert_eq!(target["uri"], file_uri, "{target}");
    assert_eq!(target["range"]["start"], at(&text, "double(n", 0, 0), "{target}");

    // In a program of statements alone, a `use` line goes above the first,
    // below a comment that heads the file.
    let typing = "// Counting.\n\nlet counts = HashM\n";
    editor.replace(&file_uri, typing);
    let params = json!({ "textDocument": document, "position": at(typing, "HashM\n", 0, 5) });
    let item = imported(&editor.answered("textDocument/completion", params), "HashMap");
    let above = json!({ "line": 2, "character": 0 });
    let edit = json!([{ "range": { "start": above, "end": above }, "newText": "use std.collections.HashMap\n" }]);
    assert_eq!(item["additionalTextEdits"], edit, "{item}");
    editor.stop();
    let _ = fs::remove_dir_all(&dir);
}

/// A message that is not JSON is answered with a parse error, and the
/// server goes on to the next one.
#[test]
fn a_message_that_is_not_json_is_answered_and_passed_over() {
    let mut editor = Editor::start(&["--no-rust-analyzer"]);
    let body = "{\"jsonrpc\": \"2.0\", \"id\": 99, \"method\": ";
    write!(editor.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
    editor.stdin.flush().unwrap();
    let answer = loop {
        let message = editor.incoming.recv_timeout(Duration::from_secs(60)).expect("an answer to the broken message");
        if message.get("error").is_some() {
            break message;
        }
    };
    assert_eq!(answer["error"]["code"], -32700, "{answer}");
    assert_eq!(answer["id"], Value::Null);
    // The server is still there.
    editor.stop();
}
