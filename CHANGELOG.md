# Changes

Each section is the notes of a release on GitHub. The editor extensions
keep their own lists: `editors/vscode/CHANGELOG.md`.

## Unreleased

### The `rim` tool

- `rim fmt` puts a blank line where a block of several lines ends, where
  Rust has a `}`, and around an item of several lines or one with docs or
  annotations. It takes out a blank line at the start of a block, before
  `else`, and between docs or annotations and what they are on. A file
  formatted by 1.0 can fail `rim fmt --check` until it is formatted again,
  which changes no program. `--check` names the first line it would
  change, and the rule.
- Rustim's own lints, which `rim clippy` runs before Clippy's and `rim lsp`
  reports as you type. The first, `dense_body`, warns of a function or test
  that runs over 20 lines without a blank line. A package sets a lint's
  level in `[package.metadata.rustim.lints]`: `dense_body = "allow"`.

## 1.0.0

The first release. Edition 1 of the language is stable: `docs/spec.md` is
normative, and later 1.x releases add only syntax that is an error today.

### The language

Rust with another spelling, and the same semantics: rustc checks and
compiles everything, and nothing is inserted that you did not write.

- Indentation instead of braces and `;`, `.` instead of `::`, `[T]` for
  generics, lowercase lifetimes (`[a]`, `&a str`), `T?` and `T ! E`.
- Receivers `self`, `mut self` and `own self`; methods and trait impls in
  the body of their type; `@derive(...)` and other attributes as
  annotations.
- Closures `x => ...`, `and` / `or` / `not`, string interpolation in
  `println("{a.len()}")` and `f"..."`, `if c then a else b`.
- Extension traits (`trait Shout for str`), operator methods
  (`fn +(own self, other: Vec2) -> Vec2`), pipes (`raw |> clean |> load`),
  comprehensions (`vec(parse(w)? for w in words)`), dot closures
  (`.map(.name.len())`) and trailing closures.
- `test "what it checks"` blocks, collected into a test module.
- `rust` blocks and `.rs` files next to `.rim` files, for anything else.

### The `rim` tool

- `rim new`, `run`, `build`, `check`, `test`, `bench`, `clippy`, `doc`, and
  `rim cargo` for any other cargo command, in packages and workspaces.
  `rim test` takes `cargo test`'s arguments.
- `rim run file.rim` runs a single-file program, without a project.
- rustc's errors, warnings and panics point at the `.rim` lines, with the
  code they quote in Rustim spelling. Rustim's own errors have codes, and
  `rim explain` a page for each.
- `rim fmt` formats, and keeps a file's line endings.
- `rim import` writes Rust as Rustim, for a file, a package or a
  workspace, and checks every item it writes by translating it back.
  `rim eject` writes a project out as plain Rust, and `rim publish`
  publishes that, so users of a crate need no Rustim.
- `rim lsp`, a language server: diagnostics, formatting, the outline, and
  through rust-analyzer hover, go to definition, references, completion,
  rename, signature help, inlay hints and the import fix.

### Editors and the web

- A VS Code extension, a tree-sitter grammar with queries for Neovim,
  Helix and Zed, and a Zed extension.
- A playground that compiles in the browser, from WebAssembly.

### Install

- `cargo install rustim-cli` (the package that installs `rim`), which
  needs Rust 1.88 or newer.
- Binaries for Linux (x86-64, ARM), macOS (ARM, Intel) and Windows, with
  `SHA256SUMS`, attached to this release.
- Homebrew: the formula `rustim.rb`, attached to this release.
