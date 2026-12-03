//! Rustim's compiler as a WebAssembly module, for the playground of the
//! website (`website/`).
//!
//! There are no bindings and no dependencies. Text goes in and out through
//! the module's memory as UTF-8: the page asks for room with `alloc`, writes
//! the text there, and calls a function with its place and length. Every
//! function leaves its answer, a JSON object, where `answer_ptr` and
//! `answer_len` say. `website/rustim.js` does all of this for the page.
//!
//! ```text
//! compile(text, script)  {"ok": true, "rust": "..."}  or  {"ok": false, "error": {...}}
//! format(text)           {"ok": true, "rim": "..."}   or  {"ok": false, "error": {...}}
//! explain(code)          {"ok": true, "code": "RIM0007", "title": "...", "page": "..."}
//! examples()             [{"name": "tour", "title": "...", "source": "..."}, ...]
//! ```
//!
//! An error is `{"code", "title", "message", "help", "start", "end"}`, where
//! `start` and `end` are `{"line", "column"}`, counted from 1, in characters.

use std::cell::RefCell;

thread_local!(static ANSWER: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) });

/// The programs the playground offers, from `examples/`.
const EXAMPLES: &[(&str, &str, &str)] = &[
    ("welcome", "Rustim at a glance", include_str!("welcome.rim")),
    ("tour", "A tour of the language", include_str!("../../../examples/tour/src/main.rim")),
    ("dsl", "Pipes, comprehensions and closures", include_str!("../../../examples/dsl/src/main.rim")),
    ("inventory", "A struct, a trait and tests", include_str!("../../../examples/inventory/src/main.rim")),
    ("generics", "Generics and traits", include_str!("../../../examples/generics_traits/src/main.rim")),
    ("lifetimes", "Lifetimes", include_str!("../../../examples/lifetimes/src/main.rim")),
    ("errors", "Errors with T ! E", include_str!("../../../examples/errors/src/main.rim")),
];

/// Room for `len` bytes, for the page to write text into.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut room = Vec::<u8>::with_capacity(len.max(1));
    let at = room.as_mut_ptr();
    std::mem::forget(room);
    at
}

/// Give back what `alloc` gave.
///
/// # Safety
///
/// `at` and `len` are what one call of `alloc` gave and took, and the room
/// is given back once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(at: *mut u8, len: usize) {
    // SAFETY: the caller gives back what `alloc` made, with its capacity.
    drop(unsafe { Vec::from_raw_parts(at, 0, len.max(1)) });
}

#[unsafe(no_mangle)]
pub extern "C" fn answer_ptr() -> *const u8 {
    ANSWER.with(|answer| answer.borrow().as_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn answer_len() -> usize {
    ANSWER.with(|answer| answer.borrow().len())
}

/// Translate Rustim to Rust. `script` reads the text as a single-file
/// program, whose top-level statements are the body of `main`.
///
/// # Safety
///
/// `at` and `len` are a piece of the module's memory that holds text.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn compile(at: *const u8, len: usize, script: u32) {
    // SAFETY: as the caller promises.
    let src = unsafe { text(at, len) };
    set(compile_json(&src, script != 0));
}

/// Format Rustim as `rim fmt` does.
///
/// # Safety
///
/// As for `compile`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn format(at: *const u8, len: usize) {
    // SAFETY: as the caller promises.
    let src = unsafe { text(at, len) };
    set(format_json(&src));
}

/// The page of an error code, as `rim explain` prints it.
///
/// # Safety
///
/// As for `compile`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn explain(at: *const u8, len: usize) {
    // SAFETY: as the caller promises.
    let code = unsafe { text(at, len) };
    set(explain_json(&code));
}

/// The example programs.
#[unsafe(no_mangle)]
pub extern "C" fn examples() {
    set(examples_json());
}

/// # Safety
///
/// `at` and `len` are a piece of memory that can be read.
unsafe fn text(at: *const u8, len: usize) -> String {
    if len == 0 {
        return String::new();
    }
    // SAFETY: as the caller promises.
    let bytes = unsafe { std::slice::from_raw_parts(at, len) };
    String::from_utf8_lossy(bytes).into_owned()
}

fn set(json: String) {
    ANSWER.with(|answer| *answer.borrow_mut() = json.into_bytes());
}

pub fn compile_json(src: &str, script: bool) -> String {
    let compiled = if script { rustim::compile_script(src) } else { rustim::compile(src) };
    match compiled {
        Ok(output) => format!("{{\"ok\":true,\"rust\":{}}}", string(&output.rust)),
        Err(diag) => error_json(src, &diag),
    }
}

pub fn format_json(src: &str) -> String {
    match rustim::fmt::format(src) {
        Ok(formatted) => format!("{{\"ok\":true,\"rim\":{}}}", string(&formatted)),
        Err(diag) => error_json(src, &diag),
    }
}

pub fn explain_json(code: &str) -> String {
    match rustim::codes::find(code) {
        Some(code) => format!(
            "{{\"ok\":true,\"code\":{},\"title\":{},\"page\":{}}}",
            string(code.id),
            string(code.title),
            string(code.page)
        ),
        None => format!("{{\"ok\":false,\"message\":{}}}", string(&format!("`{}` is not a code of Rustim's", code.trim()))),
    }
}

pub fn examples_json() -> String {
    let items: Vec<String> = EXAMPLES
        .iter()
        .map(|(name, title, source)| {
            format!("{{\"name\":{},\"title\":{},\"source\":{}}}", string(name), string(title), string(source))
        })
        .collect();
    format!("[{}]", items.join(","))
}

fn error_json(src: &str, diag: &rustim::Diag) -> String {
    let span = diag.span.within(src);
    let (line, column) = rustim::line_col(src, span.start);
    let (end_line, end_column) = rustim::line_col(src, span.end.max(span.start));
    let code = diag.code();
    let help = diag.help.as_deref().map_or("null".to_string(), string);
    format!(
        "{{\"ok\":false,\"error\":{{\"code\":{},\"title\":{},\"message\":{},\"help\":{help},\"start\":{{\"line\":{line},\"column\":{column}}},\"end\":{{\"line\":{end_line},\"column\":{end_column}}}}}}}",
        string(code.id),
        string(code.title),
        string(&diag.message),
    )
}

/// A JSON string.
fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_json() {
        assert_eq!(compile_json("fn main()\n  go()\n", false), "{\"ok\":true,\"rust\":\"fn main() {\\n    go();\\n}\\n\"}");
        let error = compile_json("fn main()\n\tgo()\n", false);
        assert!(error.starts_with("{\"ok\":false,\"error\":{\"code\":\"RIM0003\""), "{error}");
        assert!(error.contains("\"start\":{\"line\":2,\"column\":1}"), "{error}");
        assert!(compile_json("println(\"hi\")\n", true).contains("fn main()"));
        assert_eq!(format_json("fn f( )\n    go( 1,2 )\n"), "{\"ok\":true,\"rim\":\"fn f()\\n  go(1, 2)\\n\"}");
        assert!(explain_json("rim0007").contains("\"code\":\"RIM0007\""));
        assert!(explain_json("E0382").starts_with("{\"ok\":false"));
        assert_eq!(string("a\"b\\c\u{1}é"), "\"a\\\"b\\\\c\\u0001é\"");
    }

    #[test]
    fn every_example_compiles() {
        for (name, _, source) in EXAMPLES {
            let answer = compile_json(source, false);
            assert!(answer.starts_with("{\"ok\":true"), "{name}: {answer}");
            assert!(format_json(source).starts_with("{\"ok\":true"), "{name}");
        }
    }
}
