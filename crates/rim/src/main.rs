//! `rim`: the command line tool for Rustim projects.

mod cargo;
mod project;
mod report;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};

use project::Project;

#[derive(Parser)]
#[command(name = "rim", version, about = "Rustim: an indentation-based syntax for Rust")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create a new Rustim project
    New {
        name: String,
        /// Create a library instead of a program
        #[arg(long)]
        lib: bool,
    },
    /// Compile the project
    Build {
        #[arg(long)]
        release: bool,
        /// Project directory
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Compile and run the project
    Run {
        #[arg(long)]
        release: bool,
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// Arguments for the program, after `--`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Check the project for errors without building a binary
    Check {
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Run the project's tests
    Test {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// Arguments for the test runner, after `--`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Write the project out as a plain Rust crate with no dependency on Rustim
    Eject {
        /// Directory to write the Rust crate into
        out: PathBuf,
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Format .rim files: two-space indentation and consistent spacing
    Fmt {
        /// Files to format. Without any, every .rim file of the project.
        files: Vec<PathBuf>,
        /// Change nothing; exit with an error if a file is not formatted
        #[arg(long)]
        check: bool,
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Print the Rust generated for a single .rim file
    Emit {
        file: PathBuf,
        /// Print the compiler's output as is, without formatting it
        #[arg(long)]
        raw: bool,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match dispatch(cli.command) {
        Ok(code) => ExitCode::from(code),
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(cmd: Cmd) -> Result<u8, String> {
    match cmd {
        Cmd::New { name, lib } => new_project(&name, lib),
        Cmd::Build { release, path } => {
            let (_, ok) = build(&path, "build", release)?;
            Ok(if ok.is_some() { 0 } else { 1 })
        }
        Cmd::Check { path } => {
            let (_, ok) = build(&path, "check", false)?;
            Ok(if ok.is_some() { 0 } else { 1 })
        }
        Cmd::Run { release, path, args } => {
            let (project, result) = build(&path, "build", release)?;
            let Some(result) = result else { return Ok(1) };
            let exe = pick_executable(&project, &result)?;
            let status = Command::new(&exe)
                .args(&args)
                .status()
                .map_err(|e| format!("cannot run {}: {e}", exe.display()))?;
            Ok(status.code().unwrap_or(1) as u8)
        }
        Cmd::Test { path, args } => {
            let Some(project) = generate(&path)? else { return Ok(1) };
            let ok = run_cargo(&project, &["test", "--no-run"])?.is_some();
            project::sync_lock(&project);
            if !ok {
                return Ok(1);
            }
            let mut cargo_args = vec!["test".to_string(), "--quiet".to_string()];
            if !args.is_empty() {
                cargo_args.push("--".into());
                cargo_args.extend(args);
            }
            Ok(cargo::passthrough(&project.shadow, &cargo_args)? as u8)
        }
        Cmd::Eject { out, path } => {
            let root = project::find_root(&path)?;
            if out.exists() && fs::read_dir(&out).map(|mut d| d.next().is_some()).unwrap_or(true) {
                return Err(format!("{} already exists and is not empty", out.display()));
            }
            fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
            let out = fs::canonicalize(&out).map_err(|e| e.to_string())?;
            match project::generate(&root, &out, true) {
                Ok(project) => {
                    println!("Wrote {} Rust file(s) to {}", project.files.len(), out.display());
                    println!("It is an ordinary Cargo package: `cargo build` works there without Rustim.");
                    Ok(0)
                }
                Err(failures) => {
                    print_failures(&failures);
                    Ok(1)
                }
            }
        }
        Cmd::Fmt { files, check, path } => {
            let files = if files.is_empty() { project::rim_files(&project::find_root(&path)?) } else { files };
            let (mut changed, mut failed) = (0, 0);
            for file in &files {
                let name = file.display().to_string();
                let source = fs::read_to_string(file).map_err(|e| format!("cannot read {name}: {e}"))?;
                match rustim::fmt::format(&source) {
                    Ok(formatted) if formatted == source => {}
                    Ok(formatted) => {
                        changed += 1;
                        if check {
                            println!("would reformat {name}");
                        } else {
                            fs::write(file, formatted).map_err(|e| format!("cannot write {name}: {e}"))?;
                            println!("formatted {name}");
                        }
                    }
                    Err(diag) => {
                        failed += 1;
                        report::syntax_error(&name, &source, &diag);
                    }
                }
            }
            if changed == 0 && failed == 0 {
                println!("{} file(s) already formatted", files.len());
            }
            Ok(if failed > 0 || (check && changed > 0) { 1 } else { 0 })
        }
        Cmd::Emit { file, raw } => {
            let source = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            match rustim::compile(&source) {
                Ok(output) => {
                    print!("{}", if raw { output.rust } else { project::prettify(&output.rust) });
                    Ok(0)
                }
                Err(diag) => {
                    report::syntax_error(&file.display().to_string(), &source, &diag);
                    Ok(1)
                }
            }
        }
    }
}

fn print_failures(failures: &[String]) {
    for f in failures {
        eprintln!("error: {f}");
    }
}

/// Generate the shadow package. Returns `None` if a `.rim` file failed to compile.
fn generate(path: &Path) -> Result<Option<Project>, String> {
    let root = project::find_root(path)?;
    let shadow = root.join("target").join("rim");
    match project::generate(&root, &shadow, false) {
        Ok(project) => Ok(Some(project)),
        Err(failures) => {
            print_failures(&failures);
            Ok(None)
        }
    }
}

/// Run cargo on the shadow package, reporting rustc's diagnostics against the
/// `.rim` sources as they arrive. Returns `None` if the build failed.
fn run_cargo(project: &Project, args: &[&str]) -> Result<Option<cargo::BuildResult>, String> {
    let mut errors = 0;
    let result = cargo::run(&project.shadow, args, &mut |msg| {
        if report::rustc_message(project, msg) {
            errors += 1;
        }
    })?;
    Ok(if errors == 0 && result.success { Some(result) } else { None })
}

/// Generate, run cargo, and report. The build result is `None` on failure.
fn build(path: &Path, command: &str, release: bool) -> Result<(Project, Option<cargo::BuildResult>), String> {
    let Some(project) = generate(path)? else {
        return Err("could not compile the project".into());
    };
    let mut args = vec![command];
    if release {
        args.push("--release");
    }
    let result = run_cargo(&project, &args)?;
    project::sync_lock(&project);
    Ok((project, result))
}

fn pick_executable(project: &Project, result: &cargo::BuildResult) -> Result<PathBuf, String> {
    match result.executables.as_slice() {
        [] => Err("the project has no program to run (is it a library?)".into()),
        [(_, exe)] => Ok(exe.clone()),
        many => {
            // Prefer the binary named after the package directory.
            let dir = project.root.file_name().and_then(|n| n.to_str()).unwrap_or("");
            Ok(many.iter().find(|(name, _)| name == dir).unwrap_or(&many[0]).1.clone())
        }
    }
}

fn new_project(name: &str, lib: bool) -> Result<u8, String> {
    let dir = PathBuf::from(name);
    if dir.exists() {
        return Err(format!("{name} already exists"));
    }
    let package = dir.file_name().and_then(|n| n.to_str()).unwrap_or(name).replace('-', "_");
    let write = |rel: &str, text: String| -> Result<(), String> {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    write(
        "Cargo.toml",
        format!("[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[dependencies]\n"),
    )?;
    write(".gitignore", "target/\n".to_string())?;
    if lib {
        write(
            "src/lib.rim",
            "pub fn add(a: i64, b: i64) -> i64\n  a + b\n\ntest \"adds two numbers\"\n  assert_eq(add(2, 2), 4)\n".to_string(),
        )?;
        println!("Created library `{name}`. Try: cd {name} && rim test");
    } else {
        write("src/main.rim", "fn main()\n  println(\"Hello from Rustim!\")\n".to_string())?;
        println!("Created program `{name}`. Try: cd {name} && rim run");
    }
    Ok(0)
}
