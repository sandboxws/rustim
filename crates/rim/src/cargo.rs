//! Runs cargo on the shadow package and collects what it reports.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;

pub struct BuildResult {
    pub success: bool,
    /// Executables produced, with the name of the target each came from.
    pub executables: Vec<(String, PathBuf)>,
}

/// Run `cargo <args>` in the directory `shadow`, asking for its messages as
/// JSON and handing each rustc diagnostic to `on_message` as it arrives.
pub fn run(shadow: &Path, args: &[String], on_message: &mut dyn FnMut(&Value)) -> Result<BuildResult, String> {
    // Right after the command's name: what follows may end in `-- ...`,
    // which is not for cargo.
    let (name, rest) = args.split_first().ok_or("no cargo command was given")?;
    let mut child = Command::new("cargo")
        .arg(name)
        .arg("--message-format=json")
        .args(rest)
        .current_dir(shadow)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run cargo: {e} (is Rust installed?)"))?;

    let mut result = BuildResult { success: false, executables: Vec::new() };
    let stdout = child.stdout.take().expect("stdout is piped");
    for line in BufReader::new(stdout).lines() {
        let Ok(line) = line else { break };
        let Ok(json) = serde_json::from_str::<Value>(&line) else {
            // Not on stdout, which the language server uses for its protocol.
            eprintln!("{line}");
            continue;
        };
        match json["reason"].as_str() {
            Some("compiler-message") => on_message(&json["message"]),
            Some("compiler-artifact") => {
                if let Some(exe) = json["executable"].as_str() {
                    let name = json["target"]["name"].as_str().unwrap_or("").to_string();
                    result.executables.push((name, PathBuf::from(exe)));
                }
            }
            Some("build-finished") => result.success = json["success"].as_bool().unwrap_or(false),
            _ => {}
        }
    }
    let status = child.wait().map_err(|e| format!("cargo did not finish: {e}"))?;
    result.success &= status.success();
    Ok(result)
}

/// Run a cargo command with its output going straight to the terminal.
pub fn passthrough(shadow: &Path, args: &[String]) -> Result<i32, String> {
    let status = Command::new("cargo")
        .args(args)
        .current_dir(shadow)
        .status()
        .map_err(|e| format!("cannot run cargo: {e}"))?;
    Ok(crate::relay::exit_code(status, "cargo"))
}
