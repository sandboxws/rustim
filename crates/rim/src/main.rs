//! `rim`: the command line tool for Rustim projects.

mod analyzer;
mod cargo;
mod import;
mod lsp;
mod project;
mod relay;
mod report;
mod runnables;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use clap::{Parser, Subcommand};

use project::Project;

/// `print!` for what goes to stdout. A reader that stops early (`rim emit
/// x | head`) closes the pipe, which is no fault of rim's: the rest of the
/// output is dropped, and the work goes on.
macro_rules! out {
    ($($arg:tt)*) => { write_out(format_args!($($arg)*)) };
}

/// `println!` for what goes to stdout; see [`out!`].
macro_rules! outln {
    ($($arg:tt)*) => { write_out(format_args!("{}\n", format_args!($($arg)*))) };
}

fn write_out(args: std::fmt::Arguments) {
    use std::io::Write;
    let mut stdout = std::io::stdout().lock();
    match stdout.write_fmt(args).and_then(|()| stdout.flush()) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => {}
        Err(e) => {
            eprintln!("error: cannot write the output: {e}");
            std::process::exit(1);
        }
    }
}

#[derive(Parser)]
#[command(name = "rim", version, about = "Rustim: an indentation-based syntax for Rust")]
struct Cli {
    #[command(subcommand)]
    command: Cmd,
}

/// Which part of the project a command applies to.
#[derive(clap::Args)]
struct Scope {
    /// Project directory
    #[arg(long, default_value = ".")]
    path: PathBuf,
    /// Act on this package of the workspace
    #[arg(short, long)]
    package: Option<String>,
    /// Act on every package of the workspace
    #[arg(long)]
    workspace: bool,
}

impl Scope {
    fn cargo_args(&self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(p) = &self.package {
            args.extend(["--package".to_string(), p.clone()]);
        }
        if self.workspace {
            args.push("--workspace".into());
        }
        args
    }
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
        #[command(flatten)]
        scope: Scope,
        /// Options of cargo, such as `--features x`, `--example demo`,
        /// `--all-targets` or `--target wasm32-unknown-unknown`
        #[arg(value_name = "CARGO_OPTIONS", allow_hyphen_values = true)]
        cargo: Vec<String>,
    },
    /// Compile and run the project, or a single .rim file
    Run {
        /// A single-file program to run, instead of a project
        file: Option<PathBuf>,
        #[arg(long)]
        release: bool,
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// Run the program of this package of the workspace
        #[arg(short, long)]
        package: Option<String>,
        /// Run the program with this name
        #[arg(long)]
        bin: Option<String>,
        /// Run this example
        #[arg(long, conflicts_with = "bin")]
        example: Option<String>,
        /// Features to turn on, as in cargo
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        /// Turn on every feature
        #[arg(long)]
        all_features: bool,
        /// Leave the default features off
        #[arg(long)]
        no_default_features: bool,
        /// Build with this profile
        #[arg(long, conflicts_with = "release")]
        profile: Option<String>,
        /// Build for this target triple
        #[arg(long)]
        target: Option<String>,
        /// Arguments for the program, after `--`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Check the project for errors without building a binary
    Check {
        #[command(flatten)]
        scope: Scope,
        /// Options of cargo, such as `--features x`, `--example demo`,
        /// `--all-targets` or `--target wasm32-unknown-unknown`
        #[arg(value_name = "CARGO_OPTIONS", allow_hyphen_values = true)]
        cargo: Vec<String>,
    },
    /// Run the project's tests, as `cargo test` does: `rim test [TESTNAME] [-- ARGS]`
    Test {
        #[command(flatten)]
        scope: Scope,
        /// Run only the tests whose name contains TESTNAME. In its place,
        /// FILE.rim runs the tests written in a file, and FILE.rim:LINE the
        /// one written over that line. Options of `cargo test`, such as
        /// `--release`, `--lib` or `--no-fail-fast`, can go here too
        #[arg(value_name = "TESTNAME", allow_hyphen_values = true)]
        cargo: Vec<String>,
        /// Arguments for the test runner, after `--`: `rim test -- --nocapture`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Lint the project with Clippy
    Clippy {
        #[command(flatten)]
        scope: Scope,
        /// Options of cargo, such as `--features x`, `--example demo`,
        /// `--all-targets` or `--target wasm32-unknown-unknown`
        #[arg(value_name = "CARGO_OPTIONS", allow_hyphen_values = true)]
        cargo: Vec<String>,
        /// Arguments for Clippy, after `--`: `rim clippy -- -D warnings`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Build the documentation of the project
    Doc {
        /// Open it in the browser when it is built
        #[arg(long)]
        open: bool,
        /// Leave out the documentation of dependencies
        #[arg(long)]
        no_deps: bool,
        #[command(flatten)]
        scope: Scope,
    },
    /// Run the project's benchmarks
    Bench {
        #[command(flatten)]
        scope: Scope,
        /// Arguments for the benchmarks, after `--`
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Run any cargo command on the project: `rim cargo tree`, `rim cargo add serde`
    Cargo {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// The cargo command and its arguments
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
        args: Vec<String>,
    },
    /// Publish the package as plain Rust, so that using it needs no Rustim
    Publish {
        #[arg(long, default_value = ".")]
        path: PathBuf,
        /// Arguments for `cargo publish`, such as `--dry-run`
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Write the project out as plain Rust with no dependency on Rustim
    Eject {
        /// Directory to write the Rust crate into
        out: PathBuf,
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Turn Rust into Rustim: one `.rs` file, or a whole package
    Import {
        /// A Rust file, or a directory with a Cargo.toml
        path: PathBuf,
        /// Where to write: a `.rim` file for a file (default: next to it),
        /// a new directory for a package
        #[arg(long, short)]
        out: Option<PathBuf>,
    },
    /// Format .rim files: two-space indentation and consistent spacing
    Fmt {
        /// Files to format, or directories, for every .rim file in them.
        /// Without any, every .rim file of the package, or of the whole
        /// workspace when run at its root.
        files: Vec<PathBuf>,
        /// Change nothing; exit with an error if a file is not formatted
        #[arg(long)]
        check: bool,
        #[arg(long, default_value = ".")]
        path: PathBuf,
    },
    /// Run the language server for editors, speaking LSP on stdin and stdout
    Lsp {
        /// The rust-analyzer to use for hover, go to definition and completion
        #[arg(long, env = "RIM_RUST_ANALYZER", default_value = "rust-analyzer")]
        rust_analyzer: String,
        /// Do without rust-analyzer: errors, formatting and the outline only
        #[arg(long)]
        no_rust_analyzer: bool,
    },
    /// Say more about an error by its code: `rim explain RIM0007`
    Explain {
        /// A code of Rustim (`RIM0007`) or of rustc (`E0382`)
        code: String,
    },
    /// Print the Rust generated for a single .rim file
    Emit {
        file: PathBuf,
        /// Print the compiler's output as is, without formatting it
        #[arg(long)]
        raw: bool,
        /// Read the file as a single-file program, as `rim run <file>` does
        #[arg(long)]
        script: bool,
    },
}

fn main() -> ExitCode {
    report::hook_panics();
    let cli = Cli::parse();
    // The parser limits how deeply a program may nest. The work is done
    // where there is room for that limit, also in a build without
    // optimization, where every call takes far more of the stack.
    match rustim::depth::with_room(move || dispatch(cli.command)) {
        Ok(code) => match u8::try_from(code) {
            Ok(code) => ExitCode::from(code),
            // A program on Windows can end with any 32-bit code, a crash
            // with 0xC0000005: it is passed on whole, not cut to a byte,
            // which could make a failure 0.
            Err(_) if cfg!(windows) => {
                let _ = std::io::Write::flush(&mut std::io::stdout());
                std::process::exit(code)
            }
            Err(_) => ExitCode::FAILURE,
        },
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch(cmd: Cmd) -> Result<i32, String> {
    match cmd {
        Cmd::New { name, lib } => new_project(&name, lib),
        Cmd::Build { release, mut scope, mut cargo } => {
            take_path(&mut cargo, &mut scope.path);
            let mut extra = scope.cargo_args();
            extra.extend(cargo);
            let (_, ok) = build(&scope.path, "build", release, &extra)?;
            Ok(if ok.is_some() { 0 } else { 1 })
        }
        Cmd::Check { mut scope, mut cargo } => {
            take_path(&mut cargo, &mut scope.path);
            let mut extra = scope.cargo_args();
            extra.extend(cargo);
            let (_, ok) = build(&scope.path, "check", false, &extra)?;
            Ok(if ok.is_some() { 0 } else { 1 })
        }
        Cmd::Run { file: Some(file), release, args, .. } => run_script(&file, release, &args),
        Cmd::Run {
            file: None,
            release,
            path,
            package,
            bin,
            example,
            features,
            all_features,
            no_default_features,
            profile,
            target,
            args,
        } => {
            let mut extra = Vec::new();
            let mut option = |name: &str, value: Option<String>| {
                if let Some(value) = value {
                    extra.extend([name.to_string(), value]);
                }
            };
            option("--package", package.clone());
            option("--example", example.clone());
            option("--features", (!features.is_empty()).then(|| features.join(",")));
            option("--profile", profile);
            option("--target", target);
            extra.extend(all_features.then(|| "--all-features".to_string()));
            extra.extend(no_default_features.then(|| "--no-default-features".to_string()));
            let (project, result) = build(&path, "build", release, &extra)?;
            let Some(result) = result else { return Ok(1) };
            let chosen = bin.or(example);
            let default = if chosen.is_none() { project::default_run(&project, package.as_deref()) } else { None };
            let named = chosen.as_deref().or(default.as_deref());
            let wanted = named.or(package.as_deref()).or(project.package.as_deref());
            let exe = pick_executable(&result, wanted, named.is_some())?;
            Ok(relay::run(Command::new(&exe).args(&args), &project, false)?)
        }
        Cmd::Test { mut scope, mut cargo, mut args } => {
            take_path(&mut cargo, &mut scope.path);
            take_runner_args(&mut cargo, &mut args);
            let places = take_test_places(&mut cargo, &mut scope.path)?;
            let Some(project) = generate(&scope.path)? else { return Ok(1) };
            if !places.is_empty() {
                name_tests_by_place(&places, &mut args)?;
            }
            // The build is a run of its own, so that rustc's messages are
            // shown in Rustim spelling. It takes cargo's options as given,
            // so that the tests that run next are the ones it built.
            let mut build_args = vec!["test".to_string(), "--no-run".to_string()];
            build_args.extend(scope.cargo_args());
            build_args.extend(cargo.iter().filter(|a| *a != "--no-run" && *a != "--doc").cloned());
            // Doc tests cannot be built without being run: the library
            // they test is built instead.
            if cargo.iter().any(|a| a == "--doc") && !build_args.iter().any(|a| a == "--lib") {
                build_args.push("--lib".into());
            }
            let ok = run_cargo(&project, &build_args)?.is_some();
            project::sync_lock(&project);
            if !ok || cargo.iter().any(|a| a == "--no-run") {
                return Ok(if ok { 0 } else { 1 });
            }
            let mut cargo_args = vec!["test".to_string(), "--message-format=json".to_string()];
            if !cargo.iter().any(|a| a == "-v" || a == "--verbose" || a.starts_with("-vv")) {
                cargo_args.push("--quiet".into());
            }
            cargo_args.extend(scope.cargo_args());
            cargo_args.extend(cargo);
            cargo_args.push("--".into());
            // The test runner writes to a pipe here, and would drop its colors.
            if std::io::IsTerminal::is_terminal(&std::io::stdout())
                && std::env::var_os("NO_COLOR").is_none()
                && !project.own_harness
                && !args.iter().any(|a| a.starts_with("--color"))
            {
                cargo_args.push("--color=always".into());
            }
            cargo_args.extend(args);
            Ok(relay::run_tests(Command::new("cargo").args(&cargo_args).current_dir(&project.cwd), &project)?)
        }
        Cmd::Clippy { mut scope, mut cargo, mut args } => {
            take_path(&mut cargo, &mut scope.path);
            take_runner_args(&mut cargo, &mut args);
            let mut cargo_args = vec!["clippy".to_string()];
            cargo_args.extend(scope.cargo_args());
            cargo_args.extend(cargo);
            if !args.is_empty() {
                cargo_args.push("--".into());
                cargo_args.extend(args);
            }
            let Some(project) = generate(&scope.path)? else {
                return Err("could not compile the project".into());
            };
            // Rustim's own lints first, then Clippy's.
            let denied = lint(&project, &scope)?;
            let ok = run_cargo(&project, &cargo_args)?.is_some();
            project::sync_lock(&project);
            Ok(if ok && !denied { 0 } else { 1 })
        }
        Cmd::Doc { open, no_deps, scope } => {
            let mut extra = scope.cargo_args();
            extra.extend(open.then(|| "--open".to_string()));
            extra.extend(no_deps.then(|| "--no-deps".to_string()));
            let (_, ok) = build(&scope.path, "doc", false, &extra)?;
            Ok(if ok.is_some() { 0 } else { 1 })
        }
        Cmd::Bench { scope, args } => {
            let Some(project) = generate(&scope.path)? else { return Ok(1) };
            let mut build_args = vec!["bench".to_string(), "--no-run".to_string()];
            build_args.extend(scope.cargo_args());
            let ok = run_cargo(&project, &build_args)?.is_some();
            project::sync_lock(&project);
            if !ok {
                return Ok(1);
            }
            let mut cargo_args = vec!["bench".to_string(), "--message-format=json".to_string(), "--quiet".to_string()];
            cargo_args.extend(scope.cargo_args());
            if !args.is_empty() {
                cargo_args.push("--".into());
                cargo_args.extend(args);
            }
            Ok(relay::run_tests(Command::new("cargo").args(&cargo_args).current_dir(&project.cwd), &project)?)
        }
        Cmd::Cargo { path, args } => any_cargo(&path, args),
        Cmd::Publish { mut path, mut args } => {
            take_path(&mut args, &mut path);
            publish(&path, "publish", &args)
        }
        Cmd::Import { path, out } => {
            let reports = import::run(&path, out.as_deref())?;
            let (mut items, mut kept, mut failed) = (0, 0, 0);
            // Files of a package are named from its root.
            let base = out.as_deref().filter(|o| o.is_dir()).and_then(|o| project::canonical(o).ok());
            for report in &reports {
                let full = project::canonical(&report.path).unwrap_or_else(|_| report.path.clone());
                let shown = base.as_deref().and_then(|b| full.strip_prefix(b).ok()).unwrap_or(&report.path);
                match &report.outcome {
                    Ok(imported) => {
                        items += imported.items;
                        kept += imported.raw.len();
                        outln!("imported {}", project::path_text(shown));
                        for (line, why) in &imported.raw {
                            outln!("  line {line}: kept as Rust: {why}");
                        }
                    }
                    Err(why) => {
                        failed += 1;
                        outln!("left as Rust {}: {why}", project::path_text(shown));
                    }
                }
            }
            outln!(
                "{} file(s), {items} item(s): {} written as Rustim, {kept} kept in `rust` blocks, {failed} file(s) left as Rust",
                reports.len(),
                items - kept
            );
            // Nothing imported at all is a failure.
            Ok(if failed > 0 && failed == reports.len() { 1 } else { 0 })
        }
        Cmd::Eject { out, path } => {
            let layout = project::layout(&path)?;
            if out.exists() && fs::read_dir(&out).map(|mut d| d.next().is_some()).unwrap_or(true) {
                return Err(format!("{} already exists and is not empty", out.display()));
            }
            fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
            let out = project::canonical(&out).map_err(|e| e.to_string())?;
            match project::generate(&layout, &out, true, &mut print_syntax_error) {
                Ok(project) => {
                    let packages = layout.units.iter().filter(|u| u.name.is_some()).count();
                    outln!("Wrote {} Rust file(s) to {}", project.files.len(), out.display());
                    if packages > 1 {
                        outln!("It is an ordinary Cargo workspace of {packages} packages: `cargo build` works there without Rustim.");
                    } else {
                        outln!("It is an ordinary Cargo package: `cargo build` works there without Rustim.");
                    }
                    Ok(0)
                }
                Err(failures) => {
                    print_failures(&failures);
                    Ok(1)
                }
            }
        }
        Cmd::Fmt { files, check, path } => {
            let files = if files.is_empty() { project::rim_files(&project::layout(&path)?) } else { listed(files) };
            // A file of an edition this rim does not read is not rewritten
            // by its rules, and then none is.
            for file in &files {
                project::check_file_edition(file)?;
            }
            let (mut changed, mut failed) = (0, 0);
            for file in &files {
                let name = file.display().to_string();
                let source = fs::read_to_string(file).map_err(|e| format!("cannot read {name}: {e}"))?;
                match report::guarded(|| rustim::fmt::format(&source)) {
                    Ok(Ok(formatted)) if formatted == source => {}
                    Ok(Ok(formatted)) => {
                        changed += 1;
                        if check {
                            // The first line it changes, and why, if a rule
                            // about blank lines says.
                            match rustim::fmt::first_change(&source) {
                                Some((line, Some(why))) => outln!("would reformat {name}:{line}: {why}"),
                                Some((line, None)) => outln!("would reformat {name}:{line}"),
                                None => outln!("would reformat {name}"),
                            }
                        } else {
                            fs::write(file, formatted).map_err(|e| format!("cannot write {name}: {e}"))?;
                            outln!("formatted {name}");
                        }
                    }
                    Ok(Err(diag)) => {
                        failed += 1;
                        report::syntax_error(&name, &source, &diag);
                    }
                    // The file is left as it was, and the others are formatted.
                    Err(why) => {
                        failed += 1;
                        eprintln!("error: {name}: {why}");
                    }
                }
            }
            if changed == 0 && failed == 0 {
                outln!("{} file(s) already formatted", files.len());
            }
            Ok(if failed > 0 || (check && changed > 0) { 1 } else { 0 })
        }
        Cmd::Lsp { rust_analyzer, no_rust_analyzer } => lsp::run((!no_rust_analyzer).then_some(rust_analyzer)),
        Cmd::Explain { code } => explain(&code),
        Cmd::Emit { file, raw, script } => {
            let source = fs::read_to_string(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
            let compiled = if script { rustim::compile_script(&source) } else { rustim::compile(&source) };
            match compiled {
                Ok(output) => {
                    out!("{}", if raw { output.rust } else { project::prettify(&output.rust) });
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

fn print_syntax_error(_: &Path, display: &str, source: &str, diag: &rustim::Diag) {
    report::syntax_error(display, source, diag);
}

fn print_failures(failures: &[String]) {
    for f in failures {
        eprintln!("error: {f}");
    }
}

/// Generate the shadow package. Returns `None` if a `.rim` file failed to compile.
fn generate(path: &Path) -> Result<Option<Project>, String> {
    let layout = project::layout(path)?;
    let shadow = layout.root.join("target").join("rim");
    match project::generate(&layout, &shadow, false, &mut print_syntax_error) {
        Ok(project) => Ok(Some(project)),
        Err(failures) => {
            print_failures(&failures);
            Ok(None)
        }
    }
}

/// Run cargo on the shadow package, reporting rustc's diagnostics against the
/// `.rim` sources as they arrive. Returns `None` if the build failed.
fn run_cargo(project: &Project, args: &[String]) -> Result<Option<cargo::BuildResult>, String> {
    let mut errors = 0;
    // A library and its tests are built apart, and say the same of the same
    // line: it is shown once.
    let mut shown = std::collections::HashSet::new();
    let result = cargo::run(&project.cwd, args, &mut |msg| {
        if shown.insert(msg.to_string()) && report::rustc_message(project, msg) {
            errors += 1;
        }
    })?;
    Ok(if errors == 0 && result.success { Some(result) } else { None })
}

/// Generate, run cargo, and report. The build result is `None` on failure.
fn build(
    path: &Path,
    command: &str,
    release: bool,
    extra: &[String],
) -> Result<(Project, Option<cargo::BuildResult>), String> {
    let Some(project) = generate(path)? else {
        return Err("could not compile the project".into());
    };
    let mut args = vec![command.to_string()];
    if release {
        args.push("--release".into());
    }
    args.extend(extra.iter().cloned());
    let result = run_cargo(&project, &args)?;
    project::sync_lock(&project);
    Ok((project, result))
}

/// Report what Rustim's own lints find in the files of the packages that
/// `rim clippy` checks: the one it was started in or `-p` names, or every
/// member. Whether a package denies a lint that was found.
fn lint(project: &Project, scope: &Scope) -> Result<bool, String> {
    let package = scope.package.as_ref().or(project.package.as_ref()).filter(|_| !scope.workspace);
    // The levels each package sets, read once, and also where nothing is
    // found: a mistake in them is reported all the same.
    let mut levels_of = HashMap::new();
    let mut denied = false;
    for file in &project.files {
        let checked = match package {
            Some(name) => file.package.as_ref() == Some(name),
            None => !project::is_external(&file.package_dir),
        };
        if !checked {
            continue;
        }
        let levels = match levels_of.entry(file.package_dir.clone()) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(new) => new.insert(project::lint_levels(&file.rim_path)?),
        };
        for warning in &rustim::lint::check(&file.source) {
            let set = levels.get(warning.lint).copied();
            let level = set.unwrap_or(project::Level::Warn);
            if level != project::Level::Allow {
                denied |= level == project::Level::Deny;
                report::lint(&file.display_path, &file.source, warning, level, set.is_some());
            }
        }
    }
    Ok(denied)
}

/// `rim cargo ...`: any cargo command, run on the generated project.
fn any_cargo(path: &Path, mut args: Vec<String>) -> Result<i32, String> {
    // What leaves the project is Rust made to be kept, not the build's copy.
    if matches!(args[0].as_str(), "publish" | "package") {
        return publish(path, &args[0], &args[1..]);
    }
    let mut layout = project::layout(path)?;
    let shadow = layout.root.join("target").join("rim");
    let here = std::env::current_dir().map_err(|e| e.to_string())?;
    if matches!(args[0].as_str(), "add" | "remove" | "rm") {
        // cargo runs in another directory than the one a path was written
        // for, and it reads a Rustim package from its copy in Rust.
        for i in 1..args.len() {
            let (given, flag) = if args[i - 1] == "--path" {
                (args[i].clone(), "")
            } else if let Some(p) = args[i].strip_prefix("--path=") {
                (p.to_string(), "--path=")
            } else {
                continue;
            };
            let full = here.join(&given);
            let full = project::canonical(&full).unwrap_or(full);
            let target = match layout.place_of(&full) {
                Some(place) => shadow.join(place),
                None => full,
            };
            args[i] = format!("{flag}{}", target.display());
        }
    }
    let project = match project::generate(&layout, &shadow, false, &mut print_syntax_error) {
        Ok(project) => project,
        Err(failures) => {
            print_failures(&failures);
            return Ok(1);
        }
    };
    let command = args[0].clone();
    let code = match command.as_str() {
        // These report what rustc says: show it as the other commands do,
        // unless the messages are asked for in a form of cargo's own.
        "build" | "b" | "check" | "c" | "clippy" | "doc" | "d" | "rustc" | "rustdoc"
            if !args.iter().any(|a| a == "--message-format" || a.starts_with("--message-format=")) =>
        {
            if run_cargo(&project, &args)?.is_some() { 0 } else { 1 }
        }
        // These change the manifest. They change the generated one, and
        // what they changed is then carried over to the one that was written.
        "add" | "remove" | "rm" => {
            let before = project::manifests(&layout, &shadow);
            let code = cargo::passthrough(&project.cwd, &args)?;
            for file in project::carry_back(&layout, &shadow, &before)? {
                outln!("Updated {}", project::path_text(file.strip_prefix(&here).unwrap_or(&file)));
            }
            code
        }
        // A test runner reports panics on its standard output.
        "test" | "t" | "bench" => relay::run(Command::new("cargo").args(&args).current_dir(&project.cwd), &project, true)?,
        _ => relay::run(Command::new("cargo").args(&args).current_dir(&project.cwd), &project, false)?,
    };
    project::sync_lock(&project);
    Ok(code)
}

/// `rim publish`: write the package out as Rust, and let cargo publish
/// that. `command` is `publish`, or `package` to stop short of sending it.
fn publish(path: &Path, command: &str, args: &[String]) -> Result<i32, String> {
    // Errors are best read where the code was written.
    let (_, ok) = build(path, "check", false, &[])?;
    if ok.is_none() {
        return Ok(1);
    }
    let layout = project::layout(path)?;
    let start = &layout.units[layout.start];
    if start.name.is_none() {
        return Err("this is a workspace: choose the package to publish with `--path <its directory>`".into());
    }
    let out = layout.root.join("target").join("rim-publish");
    if out.exists() {
        fs::remove_dir_all(&out).map_err(|e| format!("cannot clear {}: {e}", out.display()))?;
    }
    fs::create_dir_all(&out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let project = match project::generate(&layout, &out, true, &mut print_syntax_error) {
        Ok(project) => project,
        Err(failures) => {
            print_failures(&failures);
            return Ok(1);
        }
    };
    // It is written under `target/`, inside the project: cargo must not
    // take the project's manifest for the root of its workspace.
    project::stand_alone(&out)?;
    let mut cargo_args = vec![command.to_string()];
    cargo_args.extend(args.iter().cloned());
    cargo::passthrough(&project.cwd, &cargo_args)
}

/// Arguments that take cargo's options take everything after the first of
/// them, rim's `--path` too (`rim test --lib --path x`). The command has no
/// `--path` of its own for cargo, so it is rim's: take it back.
fn take_path(args: &mut Vec<String>, path: &mut PathBuf) {
    let mut i = 0;
    while i < args.len() && args[i] != "--" {
        if args[i] == "--path" && i + 1 < args.len() {
            *path = PathBuf::from(args.remove(i + 1));
            args.remove(i);
        } else if let Some(p) = args[i].strip_prefix("--path=") {
            *path = PathBuf::from(p);
            args.remove(i);
        } else {
            i += 1;
        }
    }
}

/// `rim test src/shapes.rim:12` runs the test written over that line, and
/// `rim test src/shapes.rim` the tests of the file: an editor that cannot
/// ask `rim lsp` for a test's name runs it by where it is. Take each such
/// place out of `cargo`, put the options of its target in, and run in its
/// package. Each place is the file, its line, and the place as written.
fn take_test_places(cargo: &mut Vec<String>, path: &mut PathBuf) -> Result<Vec<(PathBuf, Option<usize>, String)>, String> {
    let mut places = Vec::new();
    let mut package: Option<PathBuf> = None;
    let mut rest = Vec::new();
    let mut targets: Vec<Vec<String>> = Vec::new();
    for arg in std::mem::take(cargo) {
        let Some((file, line)) = runnables::location(&arg) else {
            rest.push(arg);
            continue;
        };
        let full = project::canonical(&file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let Some((dir, target)) = runnables::test_target(&full) else {
            return Err(format!("{} is in no package's src, tests, examples or benches, where tests are", file.display()));
        };
        if package.as_ref().is_some_and(|p| *p != dir) {
            return Err("the places are in different packages: name the tests of one package at a time".into());
        }
        package = Some(dir);
        if !target.is_empty() && !targets.contains(&target) {
            targets.push(target);
        }
        places.push((full, line, arg));
    }
    *cargo = rest;
    cargo.extend(targets.into_iter().flatten());
    if let Some(dir) = package {
        *path = dir;
    }
    Ok(places)
}

/// The tests that places name, for the test runner: `--exact` and their
/// names, which the compiler gives them, before the arguments given.
fn name_tests_by_place(places: &[(PathBuf, Option<usize>, String)], args: &mut Vec<String>) -> Result<(), String> {
    let mut names = Vec::new();
    for (file, line, given) in places {
        let src = fs::read_to_string(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
        let parsed = rustim::parser::parse(&src).map_err(|_| format!("{} has a syntax error", file.display()))?;
        let found = runnables::test_names(file, &src, &parsed, *line);
        if found.is_empty() {
            return Err(match line {
                Some(_) => format!("no test is written at {given}"),
                None => format!("no test is written in {given}"),
            });
        }
        names.extend(found);
    }
    if !args.iter().any(|a| a == "--exact") {
        names.insert(0, "--exact".into());
    }
    names.append(args);
    *args = names;
    Ok(())
}

/// They take `--` too, and what comes after it, which is for the program
/// that cargo runs (`rim test --lib -- --nocapture`): move that to `args`,
/// where it goes when `--` comes first.
fn take_runner_args(cargo: &mut Vec<String>, args: &mut Vec<String>) {
    if let Some(i) = cargo.iter().position(|a| a == "--") {
        let mut runner: Vec<String> = cargo.drain(i..).skip(1).collect();
        runner.append(args);
        *args = runner;
    }
}

/// Choose the program to run: the one called `wanted` if there is one, and
/// otherwise the only one. `strict` means `wanted` was asked for by name.
fn pick_executable(result: &cargo::BuildResult, wanted: Option<&str>, strict: bool) -> Result<PathBuf, String> {
    let named = wanted.and_then(|w| result.executables.iter().find(|(name, _)| name == w));
    match (named, result.executables.as_slice()) {
        (Some((_, exe)), _) => Ok(exe.clone()),
        (None, []) => Err("there is no program to run (is it a library?)".into()),
        (None, [(_, exe)]) if !strict => Ok(exe.clone()),
        (None, many) => {
            let mut names: Vec<&str> = many.iter().map(|(name, _)| name.as_str()).collect();
            names.sort();
            names.dedup();
            match wanted.filter(|_| strict) {
                Some(w) => Err(format!("there is no program called `{w}` (found: {})", names.join(", "))),
                None => Err(format!("there are several programs ({}): choose one with `--bin <name>`", names.join(", "))),
            }
        }
    }
}

/// Run a single-file program: a `.rim` file with no `Cargo.toml`, whose
/// top-level statements are the program.
fn run_script(file: &Path, release: bool, args: &[String]) -> Result<i32, String> {
    let display = file.display().to_string();
    if file.extension().is_none_or(|e| e != "rim") {
        return Err(format!("{display} is not a .rim file (to run a project, use `rim run --path <dir>`)"));
    }
    let source = fs::read_to_string(file).map_err(|e| format!("cannot read {display}: {e}"))?;
    let output = match rustim::compile_script(&source) {
        Ok(output) => output,
        Err(diag) => {
            report::syntax_error(&display, &source, &diag);
            return Ok(1);
        }
    };
    let project = project::script_project(file, source, output)?;
    let name = project.package.clone().unwrap_or_default();
    let mut cargo_args = vec!["build".to_string(), "--quiet".to_string()];
    if release {
        cargo_args.push("--release".into());
    }
    let Some(result) = run_cargo(&project, &cargo_args)? else { return Ok(1) };
    let exe = pick_executable(&result, Some(&name), false)?;
    relay::run(Command::new(&exe).args(args), &project, false)
}

/// The `.rim` files that were named, and for a directory every `.rim` file
/// in it, not counting what is built (`target`). Another file that was
/// named (`rim fmt src/*` names them all) is left as it is, with a note.
fn listed(named: Vec<PathBuf>) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = fs::read_dir(dir) else { return };
        let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target" && n != "node_modules" && n != ".git") {
                    walk(&path, out);
                }
            } else if path.extension().is_some_and(|e| e == "rim") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for path in named {
        if path.is_dir() {
            walk(&path, &mut out)
        } else if path.extension().is_some_and(|e| e == "rim") || !path.exists() {
            out.push(path)
        } else {
            eprintln!("note: {} is not a .rim file; it was left as it is", path.display());
        }
    }
    out
}

/// Print the page of an error code. rustc explains its own codes, in Rust.
fn explain(code: &str) -> Result<i32, String> {
    if let Some(known) = rustim::codes::find(code) {
        out!("{}", known.page);
        return Ok(0);
    }
    let code = code.trim();
    let of_rustc = code.len() == 5 && code.starts_with(['E', 'e']) && code[1..].chars().all(|c| c.is_ascii_digit());
    if of_rustc {
        let status = std::process::Command::new("rustc")
            .args(["--explain", &code.to_ascii_uppercase()])
            .status()
            .map_err(|e| format!("cannot run rustc: {e}"))?;
        return Ok(if status.success() { 0 } else { 1 });
    }
    let (first, last) = (rustim::codes::CODES[0].id, rustim::codes::CODES[rustim::codes::CODES.len() - 1].id);
    Err(format!("`{code}` is not an error code: Rustim's are {first} to {last}, and rustc's are like E0382"))
}

/// Why cargo would not take `name` as the name of a package, if it would not.
fn refused_package_name(name: &str) -> Option<String> {
    const KEYWORDS: &[&str] = &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false", "fn",
        "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
        "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while", "abstract", "become",
        "box", "do", "final", "gen", "macro", "override", "priv", "try", "typeof", "unsized", "virtual", "yield",
    ];
    let Some(first) = name.chars().next() else { return Some("the name is empty".into()) };
    if let Some(c) = name.chars().find(|c| !(c.is_alphanumeric() || *c == '-' || *c == '_')) {
        return Some(format!("it has {c:?}, and a name is made of letters, digits, `-` and `_`"));
    }
    if first.is_ascii_digit() {
        return Some("it cannot start with a digit".into());
    }
    if KEYWORDS.contains(&name) {
        return Some("it is a Rust keyword".into());
    }
    if name == "test" {
        return Some("it is the name of Rust's built-in test library".into());
    }
    if matches!(name, "build" | "deps" | "examples" | "incremental") {
        return Some("cargo keeps a directory of that name next to what it builds".into());
    }
    None
}

fn new_project(name: &str, lib: bool) -> Result<i32, String> {
    let dir = PathBuf::from(name);
    if dir.exists() {
        return Err(format!("{name} already exists"));
    }
    let package = dir.file_name().and_then(|n| n.to_str()).unwrap_or(name).replace('-', "_");
    if let Some(why) = refused_package_name(&package) {
        return Err(format!("cannot make a package called `{package}`: {why}"));
    }
    let write = |rel: &str, text: String| -> Result<(), String> {
        let path = dir.join(rel);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
    };
    write(
        "Cargo.toml",
        format!(
            "[package]\nname = \"{package}\"\nversion = \"0.1.0\"\nedition = \"2024\"\n\n[package.metadata.rustim]\nedition = \"{}\"\n\n[dependencies]\n",
            project::EDITION
        ),
    )?;
    write(".gitignore", "target/\n".to_string())?;
    if lib {
        write(
            "src/lib.rim",
            "pub fn add(a: i64, b: i64) -> i64\n  a + b\n\ntest \"adds two numbers\"\n  assert_eq(add(2, 2), 4)\n".to_string(),
        )?;
        outln!("Created library `{name}`. Try: cd {name} && rim test");
    } else {
        write("src/main.rim", "fn main()\n  println(\"Hello from Rustim!\")\n".to_string())?;
        outln!("Created program `{name}`. Try: cd {name} && rim run");
    }
    Ok(0)
}
