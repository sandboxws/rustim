//! Runs a program built from Rustim and passes on what it prints, with
//! positions in the generated Rust rewritten as positions in the `.rim`
//! files: the `src/main.rs:3:13` of a panic message or of a backtrace.

use std::io::{Read, Write};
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
        if !pending.is_empty() && !message && !pending.windows(3).any(|w| w == b".rs") {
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
    Ok(status.code().unwrap_or(1))
}
