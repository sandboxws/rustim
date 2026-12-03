//! The pages of the error codes (`errors/RIM0001.md` and on) are tested:
//! every example under "Wrong" must give the code of its page, every
//! example under "Right" must compile, and the Rust it compiles to must
//! parse.

use rustim::codes::CODES;

struct Example {
    wrong: bool,
    script: bool,
    text: String,
}

/// The fenced examples of a page, each with the section it is in.
fn examples(page: &str) -> Vec<Example> {
    let mut out = Vec::new();
    let mut section = "";
    let mut open: Option<(bool, String)> = None;
    for line in page.lines() {
        match &mut open {
            Some((script, text)) => {
                if line == "```" {
                    out.push(Example { wrong: section == "## Wrong", script: *script, text: std::mem::take(text) });
                    open = None;
                } else {
                    text.push_str(line);
                    text.push('\n');
                }
            }
            None if line.starts_with("```") => {
                let kind = line.trim_start_matches('`');
                assert!(kind == "rim" || kind == "rim script", "an example is marked `{kind}`");
                assert!(section == "## Wrong" || section == "## Right", "an example outside `Wrong` and `Right`");
                open = Some((kind == "rim script", String::new()));
            }
            None if line.starts_with("## ") => section = line,
            None => {}
        }
    }
    assert!(open.is_none(), "an example is not closed");
    out
}

fn compile(example: &Example) -> Result<rustim::Output, rustim::Diag> {
    if example.script { rustim::compile_script(&example.text) } else { rustim::compile(&example.text) }
}

#[test]
fn every_page_is_what_its_code_says() {
    for code in CODES {
        let first = code.page.lines().next().unwrap_or("");
        assert_eq!(first, format!("# {}: {}", code.id, code.title), "the first line of the page of {}", code.id);
        assert!(code.page.ends_with('\n') && !code.page.ends_with("\n\n"), "{}: the page ends with one new line", code.id);
        let long = code.page.lines().find(|l| l.chars().count() > 100 && !l.contains("(((("));
        assert!(long.is_none(), "{}: a line is too long: {long:?}", code.id);
    }
}

#[test]
fn the_examples_on_the_pages_are_true() {
    // One of the examples is nested to the limit, which without
    // optimization needs more stack than a test's thread has.
    rustim::depth::with_room(examples_are_true);
}

fn examples_are_true() {
    for code in CODES {
        let examples = examples(code.page);
        let (wrong, right): (Vec<&Example>, Vec<&Example>) = examples.iter().partition(|e| e.wrong);
        // The formatter's own fault has no program that shows it.
        if code.id == "RIM0020" {
            assert!(examples.is_empty());
            continue;
        }
        assert!(!wrong.is_empty() && !right.is_empty(), "{} needs an example of each kind", code.id);
        for example in wrong {
            match compile(example) {
                Ok(_) => panic!("{}: this is shown as wrong, and compiles:\n{}", code.id, example.text),
                Err(diag) => assert_eq!(
                    diag.code().id,
                    code.id,
                    "{}: this gives `{}` ({}):\n{}",
                    code.id,
                    diag.message,
                    diag.code().id,
                    example.text
                ),
            }
        }
        for example in right {
            let output = compile(example).unwrap_or_else(|diag| {
                panic!("{}: this is shown as right, and gives `{}`:\n{}", code.id, diag.message, example.text)
            });
            syn::parse_file(&output.rust)
                .unwrap_or_else(|e| panic!("{}: the Rust of an example does not parse: {e}\n{}", code.id, output.rust));
            // What is shown as right is also formatted as `rim fmt` would.
            if !example.script {
                assert_eq!(rustim::fmt::format(&example.text).unwrap(), example.text, "{}: an example is not formatted", code.id);
            }
        }
    }
}

/// Every error has a code, whatever it is: the general one if no other.
#[test]
fn any_error_has_a_code() {
    for src in ["fn main(\n", "fn f()\n  let = 1\n", "x", "fn f()\n\tx\n", "\"", "fn f()\n  a |> 1\n"] {
        let diag = rustim::compile(src).err().unwrap();
        assert!(rustim::codes::find(diag.code().id).is_some(), "{src:?}");
    }
    assert_eq!(rustim::compile("fn f()\n  let = 1\n").err().unwrap().code().id, "RIM0001");
    assert_eq!(rustim::compile("fn f()\n  my!(a b)\n").err().unwrap().code().id, "RIM0017");
}

/// Appendix B of the spec lists every code, with the title of its page.
#[test]
fn the_spec_lists_every_code() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/spec.md");
    let spec = std::fs::read_to_string(&path).unwrap();
    let mut table = String::from("| Code | The mistake |\n|---|---|\n");
    for code in CODES {
        table.push_str(&format!("| [{0}](../crates/rustim/errors/{0}.md) | {1} |\n", code.id, code.title));
    }
    let (start, end) = ("<!-- codes:start -->\n", "<!-- codes:end -->");
    let from = spec.find(start).expect("the table's start") + start.len();
    let to = spec.find(end).expect("the table's end");
    if std::env::var_os("RIM_BLESS").is_some() {
        std::fs::write(&path, format!("{}{table}{}", &spec[..from], &spec[to..])).unwrap();
    } else {
        assert!(spec[from..to] == table, "Appendix B of docs/spec.md is out of date; rerun with RIM_BLESS=1");
    }
}
