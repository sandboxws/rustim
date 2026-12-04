//! Runs a program built from Rustim and passes on what it prints, with
//! positions in the generated Rust rewritten as positions in the `.rim`
//! files: the `src/main.rs:3:13` of a panic message or of a backtrace.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::project::Project;

/// The start of a line of cargo's JSON messages.
const MESSAGE: &[u8] = b"{\"reason\":\"";

/// Copy `from` to `to`. Whole lines are rewritten. The start of a line is
/// passed on as soon as it is read unless it may hold a position, so a
/// prompt or a row of progress dots is not held back. With `messages` set,
/// the lines of cargo's JSON messages are dropped.
fn copy(mut from: impl Read, mut to: impl Write, project: &Project, messages: bool) {
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    // Whether the start of `pending` is the rest of a line passed on in part.
    let mut mid_line = false;
    let names = project.file_names();
    loop {
        let n = match from.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&chunk[..n]);
        let whole = pending.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        // Lines are rewritten together: a line of a backtrace is read with
        // the one before it.
        let mut kept = Vec::with_capacity(whole);
        for line in pending[..whole].split_inclusive(|&b| b == b'\n') {
            if !(messages && !mid_line && line.starts_with(MESSAGE)) {
                kept.extend_from_slice(line);
            }
            mid_line = false;
        }
        write(&mut to, &kept, project);
        pending.drain(..whole);
        let message = messages && !mid_line && (pending.starts_with(MESSAGE) || MESSAGE.starts_with(&pending));
        if !pending.is_empty() && !message && !may_hold_position(&pending, &names) {
            write(&mut to, &pending, project);
            pending.clear();
            mid_line = true;
        }
        let _ = to.flush();
    }
    if !(messages && !mid_line && pending.starts_with(MESSAGE)) {
        write(&mut to, &pending, project);
    }
    let _ = to.flush();
}

/// Whether the part of a line read so far may hold a position in a
/// generated file, or the start of one, since a read can end anywhere: in
/// `src/main.r`, or in `src/ma`. A prompt or a row of progress dots does not.
fn may_hold_position(text: &[u8], names: &[String]) -> bool {
    if text.windows(3).any(|w| w == b".rs") {
        return true;
    }
    let start = text
        .iter()
        .rposition(|c| c.is_ascii_whitespace() || matches!(c, b'(' | b'[' | b'{' | b'\'' | b'"' | b'`' | b'@' | b'='))
        .map_or(0, |i| i + 1);
    let word = &text[start..];
    // The name may come after the directories it is in.
    (0..word.len())
        .filter(|&i| i == 0 || matches!(word[i - 1], b'/' | b'\\'))
        .any(|i| names.iter().any(|name| name.as_bytes().starts_with(&word[i..])))
}

fn write(to: &mut impl Write, bytes: &[u8], project: &Project) {
    let _ = match std::str::from_utf8(bytes) {
        Ok(text) if text.contains(".rs:") => to.write_all(project.relocate(text).as_bytes()),
        _ => to.write_all(bytes),
    };
}

/// Run `command` to its end. Its standard error is rewritten, and its
/// standard output too if `stdout` says so (a test runner reports panics
/// there). Returns its exit code.
pub fn run(command: &mut Command, project: &Project, stdout: bool) -> Result<i32, String> {
    run_with(command, project, stdout, false)
}

/// Run `cargo test` or `cargo bench` after a build that has shown rustc's
/// messages in Rustim spelling. Given `--message-format=json`, cargo puts
/// the messages it would show again, in Rust spelling, among the output of
/// the tests, from where they are dropped.
pub fn run_tests(command: &mut Command, project: &Project) -> Result<i32, String> {
    run_with(command, project, true, true)
}

fn run_with(command: &mut Command, project: &Project, stdout: bool, messages: bool) -> Result<i32, String> {
    let name = command.get_program().to_string_lossy().into_owned();
    command.stderr(Stdio::piped());
    if stdout {
        command.stdout(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("cannot run {name}: {e}"))?;
    let err = child.stderr.take().expect("stderr is piped");
    let out = child.stdout.take();
    std::thread::scope(|scope| {
        scope.spawn(|| copy(err, std::io::stderr(), project, false));
        if let Some(out) = out {
            scope.spawn(|| copy(out, std::io::stdout(), project, messages));
        }
    });
    let status = child.wait().map_err(|e| format!("{name} did not finish: {e}"))?;
    Ok(exit_code(status, &name))
}

/// The code to exit with after a program ended with `status`. A program
/// stopped by a signal has no code: a shell gives 128 and the signal's
/// number, and says what happened, which it cannot do for a program that
/// rim ran. Ctrl-C and a closed pipe are left unsaid, as a shell does.
pub fn exit_code(status: std::process::ExitStatus, program: &str) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            if signal != 2 && signal != 13 {
                let name = Path::new(program).file_name().map_or(program.into(), |n| n.to_string_lossy());
                let what = signal_name(signal).map(|s| format!(" ({s})")).unwrap_or_default();
                let core = if status.core_dumped() { ", and its core was dumped" } else { "" };
                let _ = writeln!(std::io::stderr(), "error: {name} was stopped by signal {signal}{what}{core}");
            }
            return 128 + signal;
        }
    }
    #[cfg(not(unix))]
    let _ = program;
    1
}

#[cfg(unix)]
fn signal_name(signal: i32) -> Option<&'static str> {
    Some(match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        #[cfg(target_os = "linux")]
        7 => "SIGBUS",
        #[cfg(not(target_os = "linux"))]
        10 => "SIGBUS",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    /// Gives its text in the pieces it is given.
    struct Pieces(Vec<&'static [u8]>);

    impl Read for Pieces {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }
            let piece = self.0.remove(0);
            buf[..piece.len()].copy_from_slice(piece);
            Ok(piece.len())
        }
    }

    fn project() -> Project {
        let src = "fn main()\n  panic(\"x\")\n";
        let out = rustim::compile(src).unwrap();
        Project {
            root: PathBuf::new(),
            shadow: std::env::temp_dir().join("rim-no-such-shadow"),
            cwd: PathBuf::new(),
            package: None,
            files: vec![crate::project::Generated {
                rs_rel: PathBuf::from("src/main.rs"),
                package_dir: PathBuf::new(),
                package: None,
                display_path: "src/main.rim".into(),
                rim_path: PathBuf::from("src/main.rim"),
                source: src.into(),
                rust: out.rust,
                map: out.map,
            }],
            own_harness: false,
        }
    }

    #[test]
    fn a_position_split_between_reads_is_rewritten() {
        let project = project();
        let line = project.files[0].rust.lines().position(|l| l.contains("panic!")).unwrap() + 1;
        let column = project.files[0].rust.lines().nth(line - 1).unwrap().find("panic!").unwrap() + 1;
        let tail: &'static [u8] = format!("s:{line}:{column}\n").leak().as_bytes();
        for head in [&b"at src/main.r"[..], b"at src/main.", b"at src/main"] {
            let rest: &'static [u8] = if head.ends_with(b".r") {
                tail
            } else if head.ends_with(b".") {
                format!("r{}", std::str::from_utf8(tail).unwrap()).leak().as_bytes()
            } else {
                format!(".r{}", std::str::from_utf8(tail).unwrap()).leak().as_bytes()
            };
            let mut out = Vec::new();
            copy(Pieces(vec![head, rest]), &mut out, &project, false);
            assert_eq!(String::from_utf8(out).unwrap(), "at src/main.rim:2:3\n", "{:?}", std::str::from_utf8(head));
        }
        // Progress dots and a prompt are passed on as they come.
        let names = project.file_names();
        assert!(!may_hold_position(b"....", &names));
        assert!(!may_hold_position(b"Your name: ", &names));
        assert!(may_hold_position(b"at /home/me/proj/target/rim/src/ma", &names));
    }
}
