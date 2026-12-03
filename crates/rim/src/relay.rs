//! Runs a program built from Rustim and passes on what it prints, with
//! positions in the generated Rust rewritten as positions in the `.rim`
//! files: the `src/main.rs:3:13` of a panic message or of a backtrace.

use std::io::{Read, Write};
use std::process::{Command, Stdio};

use crate::project::Project;

/// Copy `from` to `to`. Whole lines are rewritten. The start of a line is
/// passed on as soon as it is read unless it may hold a position, so a
/// prompt or a row of progress dots is not held back.
fn copy(mut from: impl Read, mut to: impl Write, project: &Project) {
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = match from.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&chunk[..n]);
        let whole = pending.iter().rposition(|&b| b == b'\n').map_or(0, |i| i + 1);
        write(&mut to, &pending[..whole], project);
        pending.drain(..whole);
        if !pending.windows(3).any(|w| w == b".rs") {
            write(&mut to, &pending, project);
            pending.clear();
        }
        let _ = to.flush();
    }
    write(&mut to, &pending, project);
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
    let name = command.get_program().to_string_lossy().into_owned();
    command.stderr(Stdio::piped());
    if stdout {
        command.stdout(Stdio::piped());
    }
    let mut child = command.spawn().map_err(|e| format!("cannot run {name}: {e}"))?;
    let err = child.stderr.take().expect("stderr is piped");
    let out = child.stdout.take();
    std::thread::scope(|scope| {
        scope.spawn(|| copy(err, std::io::stderr(), project));
        if let Some(out) = out {
            scope.spawn(|| copy(out, std::io::stdout(), project));
        }
    });
    let status = child.wait().map_err(|e| format!("{name} did not finish: {e}"))?;
    Ok(status.code().unwrap_or(1))
}
