//! Fuzzing without a fuzzer: the files of the repository, damaged at random,
//! go through the lexer, the parser, the emitter, the formatter and the
//! respeller, which must never panic, loop or overflow the stack, whatever
//! they are given.
//!
//! The run is the same every time. `RIM_FUZZ=200000` runs that many cases
//! (the default is small enough for every test run), `RIM_FUZZ_SEED` starts
//! somewhere else, and a failing case is written to `target/fuzz/` with the
//! property it broke.

use std::fs;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(dir: &Path, extension: &str, out: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            if path.file_name().is_some_and(|n| n != "target" && n != "node_modules") {
                files(&path, extension, out);
            }
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(fs::read_to_string(&path).unwrap());
        }
    }
}

/// xorshift64*: small, and the same on every machine.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { (self.next() % n as u64) as usize }
    }

    fn pick<'a, T: ?Sized>(&mut self, from: &'a [&'a T]) -> &'a T {
        from[self.below(from.len())]
    }
}

/// What damage is made of: the words and marks of the language, the things
/// that open and close, and a few characters that are wider than a byte.
const PIECES: &[&str] = &[
    "fn", "let", "if", "then", "else", "match", "for", "in", "while", "loop", "return", "break", "continue",
    "struct", "enum", "union", "trait", "impl", "mod", "use", "pub", "const", "static", "type", "extern",
    "unsafe", "async", "await", "move", "mut", "ref", "own", "as", "where", "dyn", "and", "or", "not", "do",
    "rust", "test", "safe", "self", "Self", "super", "crate", "raw", "macro_rules", "true", "false",
    "(", ")", "[", "]", "{", "}", ",", ";", ":", "::", ".", "..", "..=", "...", "->", "=>", "|>", "=", "==",
    "!=", "<", ">", "<=", ">=", "+", "-", "*", "/", "%", "&", "|", "^", "<<", ">>", "+=", "?", "!", "@", "@!",
    "#", "$", "~", "`", "\\", "_", "'", "\"", "'a", "'_", "b'", "f\"", "f\"{", "{}", "\"{", "}\"", "r#\"",
    "\"#", "b\"", "c\"", "//", "///", "//!", "/*", "*/", "0", "1", "42", "1.5", "0x1f", "1e9", "1_000u64",
    "0b", "0x", "1.", ".5", "x", "T", "Vec", "Some", "None", "println", "vec", "format", "write", "matches",
    "a.b", "T[u8]", "x!", "é", "名", "😀", "\u{feff}", "\u{a0}", "\t", "\r", "\r\n", "\n", "\n  ", "\n    ",
    "\n\n", " ", "  ",
];

fn boundary(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn damage(random: &mut Random, seeds: &[String]) -> String {
    // Now and then nothing but pieces.
    if random.below(12) == 0 {
        let mut text = String::new();
        for _ in 0..random.below(60) + 1 {
            text.push_str(random.pick(PIECES));
            if random.below(3) > 0 {
                text.push(' ');
            }
        }
        text.push('\n');
        return text;
    }
    let mut text = seeds[random.below(seeds.len())].clone();
    // A part of a file is enough, and quicker.
    if text.len() > 4000 {
        let lines: Vec<&str> = text.lines().collect();
        let from = random.below(lines.len());
        let to = (from + random.below(80) + 1).min(lines.len());
        text = lines[from..to].join("\n") + "\n";
    }
    for _ in 0..random.below(4) + 1 {
        let at = boundary(&text, random.below(text.len() + 1));
        match random.below(11) {
            // Take a piece out.
            0 => {
                let end = boundary(&text, at + random.below(12) + 1);
                text.replace_range(at..end.max(at), "");
            }
            // Put a piece in.
            1..=3 => text.insert_str(at, random.pick(PIECES)),
            // One piece for another character.
            4 => {
                let end = boundary(&text, at + 1).max(at);
                let end = if end == at { text[at..].chars().next().map_or(at, |c| at + c.len_utf8()) } else { end };
                text.replace_range(at..end, random.pick(PIECES));
            }
            // Lines: one twice, one gone, two swapped, one from another file.
            5..=8 => {
                let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
                if lines.is_empty() {
                    continue;
                }
                let i = random.below(lines.len());
                match random.below(4) {
                    0 => lines.insert(i, lines[i].clone()),
                    1 => drop(lines.remove(i)),
                    2 => {
                        let j = random.below(lines.len());
                        lines.swap(i, j);
                    }
                    _ => {
                        let other = &seeds[random.below(seeds.len())];
                        let from: Vec<&str> = other.lines().collect();
                        if !from.is_empty() {
                            lines.insert(i, from[random.below(from.len())].to_string());
                        }
                    }
                }
                text = lines.join("\n") + "\n";
            }
            // The indentation of a line.
            9 => {
                let start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                match random.below(3) {
                    0 => text.insert_str(start, &" ".repeat(random.below(5) + 1)),
                    1 => text.insert(start, '\t'),
                    _ => {
                        let spaces = text[start..].len() - text[start..].trim_start_matches(' ').len();
                        text.replace_range(start..start + random.below(spaces + 1), "");
                    }
                }
            }
            // The end of the file.
            _ => text.truncate(at),
        }
    }
    text
}

/// A failure of one property on one input.
struct Broken(&'static str, String);

fn quietly<T>(what: &'static str, f: impl FnOnce() -> T) -> Result<T, Broken> {
    panic::catch_unwind(AssertUnwindSafe(f)).map_err(|payload| {
        let message = payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| s.to_string()))
            .unwrap_or_default();
        Broken(what, message)
    })
}

fn span_is_in(src: &str, diag: &rustim::Diag, what: &'static str) -> Result<(), Broken> {
    let (start, end) = (diag.span.start, diag.span.end);
    if start > end || end > src.len() || !src.is_char_boundary(start) || !src.is_char_boundary(end) {
        return Err(Broken(what, format!("the error `{}` is at {start}..{end} of {} bytes", diag.message, src.len())));
    }
    // What a driver does with it.
    let _ = rustim::line_col(src, start);
    Ok(())
}

/// The tokens of the Rust: two outputs with the same tokens are the same
/// program. Comments are not tokens, and a comment may come out in another
/// block when the formatter moves it to the code that follows it. Rust that
/// has no tokens (the compiler does not check everything rustc does) is
/// compared as text, without its white space and its comments.
fn squeezed(before: &str, after: &str) -> (String, String) {
    // rustc reads each `\r\n` of a file as `\n`, inside strings too, and
    // the formatter relies on that for files with Windows line endings.
    let (before, after) = (&before.replace("\r\n", "\n"), &after.replace("\r\n", "\n"));
    let tokens = |rust: &str| {
        rust.parse::<proc_macro2::TokenStream>().ok().map(|tokens| {
            let mut out = String::new();
            spell(tokens, &mut out);
            out
        })
    };
    // Raw Rust that the damage left with a bracket open, or a carriage
    // return in a doc comment, is not tokens. Then the text of both is
    // compared, without the lines that are comments.
    let text = |rust: &str| -> String {
        rust.lines()
            .filter(|line| {
                let line = line.trim_start();
                !line.starts_with("//") || line.starts_with("///") || line.starts_with("//!")
            })
            .flat_map(str::split_whitespace)
            .collect()
    };
    match (tokens(before), tokens(after)) {
        (Some(before), Some(after)) => (before, after),
        _ => (text(before), text(after)),
    }
}

/// The formatter takes the white space off the end of a doc comment, which
/// is the one thing it changes in a token: so here the text of a doc
/// comment is without it too.
fn spell(tokens: proc_macro2::TokenStream, out: &mut String) {
    use proc_macro2::TokenTree;
    let mut before = [String::new(), String::new()];
    for tree in tokens {
        let text = match tree {
            TokenTree::Group(group) => {
                out.push_str(&format!("{:?}(", group.delimiter()));
                spell(group.stream(), out);
                out.push_str(") ");
                before = [String::new(), String::new()];
                continue;
            }
            TokenTree::Literal(literal) if before[0] == "doc" && before[1] == "=" => {
                // By its value: the token spells a wide space as `\u{a0}`.
                let text = literal.to_string();
                match syn::parse_str::<syn::LitStr>(&text) {
                    Ok(string) => format!("{:?}", string.value().trim_end()),
                    Err(_) => text,
                }
            }
            other => other.to_string(),
        };
        out.push_str(&text);
        out.push(' ');
        before = [std::mem::take(&mut before[1]), text];
    }
}

fn check(src: &str) -> Result<(), Broken> {
    let lexed = quietly("the lexer panicked", || rustim::lexer::lex(src))?;
    if let Err(diag) = &lexed {
        span_is_in(src, diag, "the lexer's error is outside the text")?;
    }
    let compiled = quietly("the compiler panicked", || rustim::compile(src))?;
    match &compiled {
        Err(diag) => span_is_in(src, diag, "the compiler's error is outside the text")?,
        Ok(output) => {
            // Every position of the output can be asked about.
            quietly("the source map panicked", || {
                for at in (0..=output.rust.len()).step_by(7) {
                    let _ = output.map.to_source(src, &output.rust, at);
                }
                for at in (0..=src.len()).step_by(5) {
                    let _ = output.map.to_generated(src, &output.rust, at);
                }
            })?;
        }
    }
    if let Err(diag) = quietly("the compiler panicked on a script", || rustim::compile_script(src))? {
        span_is_in(src, &diag, "the script compiler's error is outside the text")?;
    }
    let formatted = quietly("the formatter panicked", || rustim::fmt::format(src))?;
    match formatted {
        Err(diag) => span_is_in(src, &diag, "the formatter's error is outside the text")?,
        Ok(formatted) => {
            let again = quietly("the formatter panicked on its own output", || rustim::fmt::format(&formatted))?;
            match again {
                Ok(again) if again == formatted => {}
                Ok(again) => return Err(Broken("formatting twice is not formatting once", format!("once:\n{formatted}\ntwice:\n{again}"))),
                Err(diag) => return Err(Broken("the formatter does not accept its own output", diag.message)),
            }
            if let Ok(before) = &compiled {
                let after = quietly("the compiler panicked on formatted text", || rustim::compile(&formatted))?;
                match after {
                    Ok(after) => {
                        let (a, b) = squeezed(&before.rust, &after.rust);
                        if a == b {
                            return Ok(());
                        }
                        // Where the two part, as they are compared.
                        let same = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
                        let from = same.saturating_sub(40);
                        let part = |text: &str| text.chars().skip(from).take(100).collect::<String>();
                        return Err(Broken(
                            "formatting changed the program",
                            format!(
                                "they part here:\n  {:?}\n  {:?}\nformatted:\n{formatted}\nRust before:\n{}\nRust after:\n{}",
                                part(&a),
                                part(&b),
                                before.rust,
                                after.rust
                            ),
                        ));
                    }
                    Err(diag) => {
                        return Err(Broken("formatting broke a program that compiled", format!("{}\nformatted:\n{formatted}", diag.message)));
                    }
                }
            }
        }
    }
    Ok(())
}

fn check_respelling(text: &str) -> Result<(), Broken> {
    quietly("the respeller panicked", || {
        let _ = rustim::respell::code(text);
        let _ = rustim::respell::suggestion(text);
        let _ = rustim::respell::message(text);
        let _ = rustim::respell::markdown(text);
    })
}

fn report(case: u64, broken: &Broken, input: &str) -> String {
    let dir = root().join("target/fuzz");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join(format!("case-{case}.txt"));
    let _ = fs::write(&path, input);
    format!("case {case}: {}\n{}\ninput ({}):\n{input}", broken.0, broken.1, path.display())
}

fn run(cases: u64, seed: u64) {
    let mut rim = Vec::new();
    // The programs of tests/generated are bugs that generated programs
    // found: what is near them may break too.
    for dir in ["tests/golden", "examples", "tests/fixtures", "tests/generated"] {
        files(&root().join(dir), "rim", &mut rim);
    }
    let mut rust = Vec::new();
    files(&root().join("tests/golden"), "rs", &mut rust);
    assert!(rim.len() > 15 && !rust.is_empty(), "the seed files were not found");

    // A panic is caught and reported with its input: its own message on
    // the terminal would come without one.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let mut random = Random(seed | 1);
    let mut failures = Vec::new();
    let mut slowest = (Duration::ZERO, String::new());
    for case in 0..cases {
        let respelling = case % 5 == 4;
        let input = damage(&mut random, if respelling { &rust } else { &rim });
        let started = Instant::now();
        let result = if respelling { check_respelling(&input) } else { check(&input) };
        let took = started.elapsed();
        if took > slowest.0 {
            slowest = (took, input.clone());
        }
        if let Err(broken) = result {
            failures.push(report(case, &broken, &input));
            if failures.len() >= 5 {
                break;
            }
        }
    }
    panic::set_hook(hook);
    assert!(failures.is_empty(), "{} of {cases} cases failed (seed {seed}):\n\n{}", failures.len(), failures.join("\n\n"));
    assert!(slowest.0 < Duration::from_secs(10), "one case took {:?}:\n{}", slowest.0, slowest.1);
}

use rustim::depth::with_room;

#[test]
fn damaged_files_never_crash_anything() {
    let cases = std::env::var("RIM_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(1500);
    let seed = std::env::var("RIM_FUZZ_SEED").ok().and_then(|n| n.parse().ok()).unwrap_or(0x5EED);
    with_room(move || run(cases, seed));
}

/// The respeller reads Rust that rustc and rust-analyzer wrote, on threads
/// with an ordinary stack: it must not need more of it for deeper text.
#[test]
fn the_respeller_takes_any_depth_on_a_small_stack() {
    let thread = std::thread::Builder::new().stack_size(512 * 1024).spawn(|| {
        for (open, close) in [("(", ")"), ("Vec<", ">"), ("[", "]"), ("&", ""), ("|x| ", ""), ("{ ", " }"), ("a::<", ">")] {
            let text = format!("{}u8{}", open.repeat(50_000), close.repeat(50_000));
            let _ = rustim::respell::code(&text);
            let _ = rustim::respell::suggestion(&text);
            let _ = rustim::respell::message(&format!("expected `{text}`, found `{text}`"));
            let _ = rustim::respell::markdown(&format!("```rust\n{text}\n```\n"));
            // The deepest that is still respelled.
            let text = format!("{}u8{}", open.repeat(30), close.repeat(30));
            let _ = rustim::respell::code(&text);
        }
        assert_eq!(rustim::respell::code(&format!("{}u8{}", "Vec<".repeat(30), ">".repeat(30))), format!("{}u8{}", "Vec[".repeat(30), "]".repeat(30)));
    });
    thread.unwrap().join().unwrap();
}

#[test]
fn nesting_past_the_limit_is_an_error() {
    with_room(|| {
        let deep: [(&str, String); 13] = [
            ("parentheses", format!("fn f()\n  let x = {}1{}\n", "(".repeat(5000), ")".repeat(5000))),
            ("calls", format!("fn f()\n  let x = {}{}\n", "a.b(".repeat(5000), ")".repeat(5000))),
            ("negations", format!("fn f()\n  let x = {}1\n", "-".repeat(5000))),
            ("references", format!("type T = {}u8\n", "&".repeat(5000))),
            ("patterns", format!("fn f()\n  let {}x{} = y\n", "(".repeat(5000), ")".repeat(5000))),
            ("a sum", format!("fn f()\n  let x = {}1\n", "1 + ".repeat(5000))),
            ("a chain of calls", format!("fn f()\n  let x = a{}\n", ".b()".repeat(5000))),
            ("use groups", format!("use a.{}b{}\n", "{a.".repeat(5000), "}".repeat(5000))),
            ("bounds in parentheses", format!("fn f[T: {}Clone{}](t: T) = ()\n", "(".repeat(5000), ")".repeat(5000))),
            ("optional types", format!("type T = u8{}\n", "?".repeat(5000))),
            ("pipes", format!("fn f()\n  let x = 1{}\n", " |> g".repeat(5000))),
            ("assignments", format!("fn f()\n  {}1\n", "a = ".repeat(5000))),
            ("blocks", {
                let mut text = String::from("fn f()\n");
                for depth in 0..600 {
                    text.push_str(&" ".repeat(depth + 1));
                    text.push_str("if a\n");
                }
                text + &" ".repeat(601) + "b\n"
            }),
        ];
        for (what, src) in &deep {
            let diag = rustim::compile(src).err().unwrap_or_else(|| panic!("{what}: compiled"));
            assert_eq!(diag.message, "this is nested too deeply", "{what}");
            assert!(diag.help.as_deref().is_some_and(|h| h.contains("100 levels")), "{what}: {:?}", diag.help);
            // The formatter works on tokens and lines: depth is nothing to it.
            let _ = rustim::fmt::format(src);
        }
        // What is under the limit still compiles, and the count starts
        // again for the next file.
        let fine = format!("fn f() -> i32\n  {}1{}\n", "(".repeat(90), ")".repeat(90));
        assert!(rustim::compile(&fine).is_ok());
        let sum = format!("fn f() -> i32\n  {}1\n", "1 + ".repeat(700));
        assert!(rustim::compile(&sum).is_ok());
        let pipes = format!("fn g(x: i32) -> i32 = x\nfn f() -> i32 = 1{}\n", " |> g".repeat(700));
        assert!(rustim::compile(&pipes).is_ok());
        let options = format!("type T = u8{}\n", "?".repeat(700));
        assert!(rustim::compile(&options).is_ok());
    });
}
