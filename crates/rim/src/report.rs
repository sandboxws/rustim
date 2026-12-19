//! Diagnostics: Rustim's own syntax errors, and rustc's errors translated
//! back to `.rim` positions through the source map.

use std::io::IsTerminal;

use rustim::{Span, line_col};
use serde_json::Value;

use crate::project::{Level, Project};

/// Run part of the compiler so that a panic in it, which is a bug, is an
/// error with the panic's message instead of the end of the process: the
/// language server keeps serving, and `rim fmt` goes on to the next file.
pub fn guarded<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|panic| {
        let why = panic
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "no message".to_string());
        format!("Rustim stopped on an internal error, which is a bug: {why}")
    })
}

thread_local!(static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

/// Print a panic's message as Rust does, but not for one that [`quietly`]
/// catches.
pub fn hook_panics() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if !QUIET.with(|quiet| quiet.get()) {
            default(info)
        }
    }));
}

/// Run work that panics on some input, as a library may, and that has
/// another way to go: the panic is `None`, and nothing is printed.
pub fn quietly<T>(work: impl FnOnce() -> T) -> Option<T> {
    let was = QUIET.with(|quiet| quiet.replace(true));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
    QUIET.with(|quiet| quiet.set(was));
    result.ok()
}

struct Style {
    color: bool,
}

impl Style {
    fn new() -> Self {
        Style { color: std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none() }
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.color { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_string() }
    }

    fn level(&self, level: &str) -> String {
        let code = match level {
            _ if level.starts_with("error") => "1;31",
            "warning" => "1;33",
            _ => "1;36",
        };
        self.paint(code, level)
    }

    fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }

    fn gutter(&self, text: &str) -> String {
        self.paint("1;34", text)
    }
}

/// A span to underline, already translated to `.rim` coordinates.
struct Mark<'a> {
    path: &'a str,
    src: &'a str,
    span: Span,
    primary: bool,
    label: String,
}

/// Print source excerpts for a set of marks. Marks on the same line share one
/// excerpt; the line holding the primary mark comes first.
fn excerpts(style: &Style, marks: &[Mark]) {
    let located: Vec<(usize, usize, &Mark)> = marks
        .iter()
        .map(|m| {
            let (line, col) = line_col(m.src, m.span.start);
            (line, col, m)
        })
        .collect();
    let mut lines: Vec<(&str, usize)> = Vec::new();
    for (line, _, m) in &located {
        if !lines.contains(&(m.path, *line)) {
            lines.push((m.path, *line));
        }
    }
    let primary_line = located.iter().find(|(_, _, m)| m.primary).map(|(l, _, m)| (m.path, *l));
    lines.sort_by_key(|key| (Some(*key) != primary_line, key.1));

    let width = lines.iter().map(|(_, l)| l.to_string().len()).max().unwrap_or(1).max(2);
    let pad = " ".repeat(width);
    let bar = style.gutter("|");
    let mut last_path = None;
    for (path, line) in lines {
        let mut here: Vec<&(usize, usize, &Mark)> =
            located.iter().filter(|(l, _, m)| *l == line && m.path == path).collect();
        here.sort_by_key(|(_, col, m)| (!m.primary, *col));
        let (_, first_col, first) = here[0];
        if last_path != Some(path) {
            let arrow = if last_path.is_none() { "-->" } else { ":::" };
            eprintln!("{pad}{} {path}:{line}:{first_col}", style.gutter(arrow));
            last_path = Some(path);
        }
        eprintln!("{pad} {bar}");
        let text = first.src.lines().nth(line - 1).unwrap_or("");
        eprintln!("{} {bar} {text}", style.gutter(&format!("{line:>width$}")));
        let line_len = text.chars().count();
        for (_, col, m) in here {
            let src = m.src;
            let span_len = src[m.span.start.min(src.len())..m.span.end.min(src.len())].chars().count();
            let carets = span_len.min(line_len.saturating_sub(col - 1)).max(1);
            let mark = if m.primary { "^" } else { "-" }.repeat(carets);
            let mark = if m.primary { style.paint("1;31", &mark) } else { style.gutter(&mark) };
            let row = format!("{pad} {bar} {}{mark} {}", " ".repeat(col - 1), m.label);
            eprintln!("{}", row.trim_end());
        }
    }
}

/// Report an error found by Rustim itself.
pub fn syntax_error(path: &str, src: &str, diag: &rustim::Diag) {
    let style = Style::new();
    let code = diag.code().id;
    eprintln!("{}: {}", style.level(&format!("error[{code}]")), style.bold(&diag.message));
    excerpts(&style, &[Mark { path, src, span: diag.span, primary: true, label: String::new() }]);
    if let Some(help) = &diag.help {
        eprintln!("   {} help: {help}", style.gutter("="));
    }
    eprintln!("   {} note: `rim explain {code}` says more about this kind of error", style.gutter("="));
    eprintln!();
}

/// Report what one of Rustim's own lints found, as rustc reports its lints.
/// `set`: the package's manifest sets the level, which is not the default.
pub fn lint(path: &str, src: &str, warning: &rustim::lint::Warning, level: Level, set: bool) {
    let style = Style::new();
    let (word, setting) = if level == Level::Deny { ("error", "deny") } else { ("warning", "warn") };
    eprintln!("{}{}: {}", style.level(word), style.bold(&format!("[{}]", warning.lint)), style.bold(&warning.message));
    excerpts(&style, &[Mark { path, src, span: warning.span, primary: true, label: String::new() }]);
    eprintln!("   {} help: {}", style.gutter("="), warning.help);
    let lint = warning.lint;
    let note = if set {
        format!("`{lint} = \"{setting}\"` is set in `[package.metadata.rustim.lints]`")
    } else {
        format!("on by default; `{lint} = \"allow\"` in `[package.metadata.rustim.lints]` turns it off")
    };
    eprintln!("   {} note: {note}", style.gutter("="));
    eprintln!();
}

/// A piece of rustc's text about a `.rim` file, as its author would write
/// it: code in Rustim spelling, and positions in the `.rim` file.
pub fn respell(project: &Project, text: &str) -> String {
    rustim::respell::message(&project.rename_quoted(&project.relocate(text)))
}

/// Where a span is in the project's own code. A span inside a macro from
/// another crate (`vec!`, `println!`) is followed back to the call that
/// expanded it.
pub fn call_site<'a>(project: &Project, mut span: &'a Value) -> &'a Value {
    while project.generated(span["file_name"].as_str().unwrap_or("")).is_none() {
        let outer = &span["expansion"]["span"];
        if !outer.is_object() {
            break;
        }
        span = outer;
    }
    span
}

/// Report one rustc diagnostic. Returns true if it was an error.
pub fn rustc_message(project: &Project, msg: &Value) -> bool {
    let style = Style::new();
    let level = msg["level"].as_str().unwrap_or("error");
    let is_error = level.starts_with("error");
    let text = msg["message"].as_str().unwrap_or("");
    let spans = msg["spans"].as_array().map(|s| s.as_slice()).unwrap_or(&[]);
    // Summary lines such as "aborting due to 2 previous errors" add nothing.
    if spans.is_empty()
        && (text.starts_with("aborting due to") || text.contains("warning emitted") || text.contains("warnings emitted"))
    {
        return is_error;
    }

    // Translate every span that falls inside a generated file.
    let mut marks: Vec<Mark> = Vec::new();
    let mut primary_unmapped = false;
    for span in spans {
        let primary = span["is_primary"].as_bool().unwrap_or(false);
        let label = respell(project, span["label"].as_str().unwrap_or(""));
        let span = call_site(project, span);
        let file = span["file_name"].as_str().unwrap_or("");
        let start = span["byte_start"].as_u64().unwrap_or(0) as usize;
        let end = span["byte_end"].as_u64().unwrap_or(0) as usize;
        match project.generated(file).and_then(|g| g.map.locate(&g.source, &g.rust, start, end).map(|s| (g, s))) {
            Some((g, s)) => marks.push(Mark { path: &g.display_path, src: &g.source, span: s, primary, label }),
            None => primary_unmapped |= primary,
        }
    }

    if marks.is_empty() || primary_unmapped {
        // Not in a `.rim` file (a hand-written `.rs` module, or no location at
        // all): show rustc's own rendering.
        if let Some(rendered) = msg["rendered"].as_str() {
            eprint!("{rendered}");
            if !rendered.ends_with("\n\n") {
                eprintln!();
            }
        }
        return is_error;
    }

    let code = msg["code"]["code"].as_str().map(|c| format!("[{c}]")).unwrap_or_default();
    eprintln!("{}{}: {}", style.level(level), style.bold(&code), style.bold(&respell(project, text)));
    excerpts(&style, &marks);
    for child in msg["children"].as_array().into_iter().flatten() {
        let c_level = child["level"].as_str().unwrap_or("note");
        // rustc lines up the lines of a note (`expected ...` over `found ...`).
        let c_text = respell(project, child["message"].as_str().unwrap_or(""));
        let c_text = c_text.replace('\n', &format!("\n{}", " ".repeat("   = : ".len() + c_level.len())));
        eprintln!("   {} {c_level}: {c_text}", style.gutter("="));
        // rustc's suggested edits, in Rustim spelling like the rest.
        let mut fixes: Vec<String> = Vec::new();
        for span in child["spans"].as_array().into_iter().flatten() {
            if let Some(fix) = span["suggested_replacement"].as_str() {
                let fix = format!("`{}`", rustim::respell::suggestion(fix));
                // Often the note already spells the fix out.
                if fix.len() > 2 && !fixes.contains(&fix) && !c_text.contains(&fix) {
                    fixes.push(fix);
                }
            }
        }
        if !fixes.is_empty() {
            eprintln!("     rustc suggests: {}", fixes.join(", "));
        }
    }
    eprintln!();
    is_error
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_guarded_work_is_an_error() {
        assert_eq!(guarded(|| 1), Ok(1));
        let why = guarded(|| -> u8 { panic!("lost at {}", 3) }).unwrap_err();
        assert!(why.ends_with("which is a bug: lost at 3"), "{why}");
        let why = guarded(|| -> u8 { panic!("plain") }).unwrap_err();
        assert!(why.ends_with(": plain"), "{why}");
        // The nesting held when the panic came is given back, on this
        // thread, which goes on to compile the next file.
        let _ = guarded(|| -> u8 {
            let _held = rustim::depth::hold(rustim::depth::LIMIT / 2);
            panic!("deep")
        });
        assert!(rustim::depth::hold(rustim::depth::LIMIT).is_some());
    }
}
