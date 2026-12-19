//! The files a release is made from agree with each other: docs/releasing.md.
//! The last test runs only when asked, before a release:
//! `cargo test -p rustim-cli --test release -- --include-ignored`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("{path}: {e}")).replace("\r\n", "\n")
}

/// The version of the workspace, from `[workspace.package]`.
fn version() -> String {
    let manifest = read("Cargo.toml");
    let section = &manifest[manifest.find("[workspace.package]").expect("a [workspace.package] section")..];
    let line = section.lines().find(|l| l.starts_with("version = ")).expect("a version");
    line.trim_start_matches("version = ").trim_matches('"').to_string()
}

/// The value of the first `key = "value"` line of a TOML file.
fn toml_value(text: &str, key: &str) -> String {
    let prefix = format!("{key} = \"");
    let line = text.lines().find(|l| l.starts_with(&prefix)).unwrap_or_else(|| panic!("no {key}"));
    line[prefix.len()..].trim_end_matches('"').to_string()
}

/// Every file that names the version of Rustim names the same one, so that
/// a release changes them all: step 1 of docs/releasing.md.
#[test]
fn every_file_names_the_version_of_the_workspace() {
    let v = version();
    let expected: &[(&str, String)] = &[
        ("crates/rim/Cargo.toml", format!("rustim = {{ path = \"../rustim\", version = \"{v}\" }}")),
        ("editors/vscode/package.json", format!("\"version\": \"{v}\",")),
        ("editors/vscode/package-lock.json", format!("\"name\": \"rustim\",\n  \"version\": \"{v}\",")),
        ("editors/vscode/package-lock.json", format!("\"\": {{\n      \"name\": \"rustim\",\n      \"version\": \"{v}\",")),
        ("editors/vscode/CHANGELOG.md", format!("\n## {v}\n")),
        ("editors/vscode/README.md", format!("rustim-{v}")),
        ("editors/tree-sitter-rustim/tree-sitter.json", format!("\"version\": \"{v}\",")),
        ("editors/zed/extension.toml", format!("\nversion = \"{v}\"\n")),
        ("editors/zed/Cargo.toml", format!("\nversion = \"{v}\"\n")),
        ("packaging/homebrew/rustim.rb", format!("/archive/refs/tags/v{v}.tar.gz\"")),
        ("README.md", format!("rustim-{v}")),
    ];
    let mut wrong = Vec::new();
    for (path, text) in expected {
        if !read(path).contains(text.as_str()) {
            wrong.push(format!("{path} lacks {text:?}"));
        }
    }
    // The notes of the release are the first section of the changelog,
    // after the notes of what is not released yet.
    let changelog = read("CHANGELOG.md");
    let first = changelog.lines().filter(|l| l.starts_with("## ")).find(|l| *l != "## Unreleased").unwrap_or("");
    if first != format!("## {v}") {
        wrong.push(format!("CHANGELOG.md starts with {first:?}, not \"## {v}\""));
    }
    assert!(wrong.is_empty(), "version {v} is not everywhere:\n{}", wrong.join("\n"));
}

/// Each package that is published on its own carries the license, as the
/// MIT license asks, and the Zed extension registry requires.
#[test]
fn every_published_package_carries_the_license() {
    let license = read("LICENSE");
    assert!(license.starts_with("MIT License\n"));
    for dir in ["crates/rustim", "crates/rim", "editors/vscode", "editors/zed"] {
        assert_eq!(read(&format!("{dir}/LICENSE")), license, "{dir}/LICENSE differs from LICENSE");
    }
    assert_eq!(toml_value(&read("Cargo.toml"), "license"), "MIT");
}

/// Zed builds the grammar from the commit `rev` names, so that commit must
/// have the grammar of this checkout. A commit cannot name itself, so a
/// change to the grammar needs a second commit that updates `rev`, and in
/// between this test fails: it runs only when asked.
#[test]
#[ignore = "before a release: cargo test -p rustim-cli --test release -- --include-ignored"]
fn the_zed_extension_builds_the_grammar_of_this_checkout() {
    let manifest = read("editors/zed/extension.toml");
    let section = &manifest[manifest.find("[grammars.rustim]").expect("a [grammars.rustim] section")..];
    let rev = toml_value(section, "rev");
    assert!(rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()), "rev must be a full commit hash: {rev}");
    let git = |args: &[&str]| Command::new("git").args(args).current_dir(root()).output().expect("git runs");
    let found = git(&["cat-file", "-e", &format!("{rev}^{{commit}}")]);
    assert!(found.status.success(), "commit {rev} is not in this repository (a shallow clone?)");
    let grammar = ["editors/tree-sitter-rustim/grammar.js", "editors/tree-sitter-rustim/src"];
    let diff = git(&[&["diff", "--stat", &rev, "--"][..], &grammar].concat());
    let changed = String::from_utf8_lossy(&diff.stdout);
    assert!(
        diff.status.success() && changed.trim().is_empty(),
        "the grammar changed since {rev}: commit it, push it, and set `rev` in editors/zed/extension.toml to that commit\n{changed}"
    );
}
