<div align="center">

# Rustim

**Rust's runtime, with a syntax you can read at a glance.**

[![Release](https://img.shields.io/github/v/release/sandboxws/rustim?label=release)](https://github.com/sandboxws/rustim/releases)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange?logo=rust)](https://rustup.rs)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

[Install](#install) · [Quick start](#quick-start) · [Guide](docs/guide.md) · [Reference](docs/spec.md) · [Examples](examples)

</div>

Rustim is a new spelling for Rust, not a new language under it. It compiles
to plain Rust source and hands that to rustc, so the borrow checker, the
traits, zero-cost abstractions and every crate on crates.io are exactly what
they are in Rust. What goes is the noise: braces and semicolons, `::`,
`<'a>`, `Option<…>` and `Result<…>`, `|x|`, and the `impl` block apart from
its type.

```rust
use std.collections.BTreeMap

@derive(Debug)
struct Config[a]
  entries: BTreeMap[&a str, &a str]

  fn get(self, key: &str) -> &a str?
    self.entries.get(key).copied()

  fn port(self) -> u16 ! String
    let raw = self.get("port").ok_or("no port given")?
    raw.parse().map_err(e => f"port {raw}: {e}")

fn ports(all: &[Config]) -> Vec[u16] ! String
  all.iter().map(.port()).collect()
```

That is this Rust, which is what rustc compiles (`rim emit` prints it):

```rust
use std::collections::BTreeMap;

#[derive(Debug)]
struct Config<'a> {
    entries: BTreeMap<&'a str, &'a str>,
}

impl<'a> Config<'a> {
    fn get(&self, key: &str) -> Option<&'a str> {
        self.entries.get(key).copied()
    }

    fn port(&self) -> Result<u16, String> {
        let raw = self.get("port").ok_or("no port given")?;
        raw.parse().map_err(|e| format!("port {raw}: {e}"))
    }
}

fn ports(all: &[Config]) -> Result<Vec<u16>, String> {
    all.iter().map(|it| it.port()).collect()
}
```

## Why Rustim

- **Only the spelling changes.** rustc type-checks, borrow-checks and
  compiles every line. Nothing is inferred that rustc would not infer, and
  no clone, box or reference count is ever inserted for you.
- **Every crate works.** A Rustim project is a Cargo package. Add serde or
  tokio to `Cargo.toml` and use them, and keep `.rs` files next to `.rim`
  files in the same crate.
- **Errors point at your code.** rustc's errors, warnings and panics name
  the `.rim` line and quote it in Rustim.
- **The tools you expect.** `rim` runs, builds, tests, lints, formats,
  documents and publishes. `rim lsp` gives VS Code, Neovim and Helix
  hover, completion, go to definition and rename, through rust-analyzer,
  and Zed has the highlighting.
- **No lock-in.** `rim eject` writes the project out as formatted Rust,
  comments included. `rim import` goes the other way: 100 of the most
  downloaded crates import as the same programs, with 99.7% of their
  items in Rustim and the rest in `rust` blocks, and Rustim's own
  compiler, imported, passes its own test suite.
- **Fast and stable.** 100,000 lines compile in under a second, 100,000
  generated programs compile to the Rust that a model of the spec
  expects, and 300,000 damaged files in the fuzz test never crash the
  compiler. Edition 1 is stable: a program that builds today keeps
  building, with the same meaning.

## Install

`rim` builds your programs with cargo, so it needs a Rust toolchain, 1.88
or newer ([rustup.rs](https://rustup.rs)). Then any one of:

```
cargo install rustim-cli                 # the package that installs `rim`
brew install sandboxws/rustim/rustim
cargo install --path crates/rim          # from a checkout of this repository
```

Or take a binary for Linux, macOS or Windows from the
[releases page](https://github.com/sandboxws/rustim/releases).

## Quick start

```
rim new hello
cd hello
rim run
```

Or skip the project: put statements in a file and run it.

```rust
// hello.rim
let name = std.env.args().nth(1).unwrap_or("world".to_string())
println("hello, {name}")
```

```
rim run hello.rim -- Rustim
```

A Rustim project is an ordinary Cargo package, or a workspace of them,
whose sources end in `.rim`. Dependencies go in `Cargo.toml`, as in Rust,
and `-p <name>` and `--workspace` choose packages as in cargo.

## What changes

| Rust | Rustim |
|---|---|
| braces and `;` | indentation |
| `std::fs::read` | `std.fs.read` |
| `Vec<T>`, `parse::<i32>()` | `Vec[T]`, `parse[i32]()` |
| `<'a>`, `&'a str` | `[a]`, `&a str` |
| `Option<T>`, `Result<T, E>` | `T?`, `T ! E` |
| `&self`, `&mut self`, `self` | `self`, `mut self`, `own self` |
| `struct` + `impl` + `impl Trait for` | one `struct` body |
| `#[derive(Debug)]`, `#[tokio::main]` | `@derive(Debug)`, `@tokio.main` |
| `\|x\| x + 1` | `x => x + 1` |
| `&&`, `\|\|`, `!x` | `and`, `or`, `not x` |
| `println!("{}", a.len())` | `println("{a.len()}")` |
| `trait Shout { .. }` + `impl Shout for str { .. }` | `trait Shout for str` |
| `impl Add<Vec2> for Vec2 { type Output = ..; fn add .. }` | `fn +(own self, other: Vec2) -> Vec2` |
| `load(clean(raw), env)?` | `raw \|> clean \|> load(env)?` |
| `IntoIterator::into_iter(xs).map(\|x\| x * 2)` | `(x * 2 for x in xs)` |
| a `for` loop that pushes into a `Vec` | `vec(parse(w)? for w in words)` |
| `.map(\|u\| u.name.len())` | `.map(.name.len())` |
| `spawn(move \|\| { .. })` | `spawn move () =>` + block |
| `#[cfg(test)] mod tests { #[test] fn ... }` | `test "what it checks"` |

What does not change is the semantics. [docs/guide.md](docs/guide.md) is
the short way in for someone who knows Rust, and
[docs/spec.md](docs/spec.md) is the full reference.

## Errors point at your code

rustc's errors are mapped back to the `.rim` source, and the code they quote
is in Rustim:

```
error[E0382]: borrow of moved value: `name`
  --> src/main.rim:10:3
   |
10 |   println("{n} {name}")
   |   ^^^^^^^^^^^^^^^^^^^^^ value borrowed here after move
   |
 8 |   let name = String.from("rim")
   |       ---- move occurs because `name` has type `String`, which does not implement the `Copy` trait
   |
 9 |   let n = consume(name)
   |                   ---- value moved here
```

Rustim's own errors, the ones about syntax, come with a code:
`rim explain RIM0007` prints a page about that kind of mistake, with the
mistake and its correction.

## The `rim` command

| Command | What it does |
|---|---|
| `rim new <name> [--lib]` | create a project |
| `rim run`, `rim build`, `rim check` | as in cargo |
| `rim run <file.rim>` | run a single-file program |
| `rim test [name]`, `rim bench` | run `test` blocks (those whose name contains `name`; `file.rim:12`, the one written there), and benchmarks |
| `rim clippy`, `rim doc` | lint (Rustim's own lints, then Clippy's), and build the documentation |
| `rim cargo <command>` | any other cargo command: `rim cargo add serde` |
| `rim publish` | publish the package as plain Rust |
| `rim lsp` | the language server for editors |
| `rim fmt` | format `.rim` files, with a blank line where a block of several lines ends |
| `rim emit <file>` | print the Rust generated for one file |
| `rim explain <code>` | say more about an error: `rim explain RIM0007` |
| `rim eject <dir>` | write the project out as a plain Rust crate |
| `rim import <path>` | write a Rust file, package or workspace as Rustim |

## You are never stuck

- Any Rust can be written inline, in a `rust` block.
- `.rim` and `.rs` files can sit side by side in the same crate.
- `rim eject` turns the whole project into formatted Rust with no
  dependency on Rustim. Comments and blank lines come along.
- `rim import` goes the other way, for a file or a whole workspace. Every
  item it writes is translated back and compared with the original Rust,
  and what does not match stays as Rust in a `rust` block, so the imported
  project is the same program.

## Editor support

`rim lsp` is a language server: syntax errors and Rustim's own lints as you
type, rustc's errors on save, formatting, the outline, and (through
rust-analyzer, on the generated Rust) hover, go to definition, find
references, completion, rename, signature help, type hints and the "import
this name" fix.

- **VS Code:** `editors/vscode` is the extension, with syntax highlighting
  and the client for the server. From a checkout:

  ```
  cd editors/vscode && npm install
  ln -s "$(pwd)" ~/.vscode/extensions/rustim-1.0.0
  ```

- **Neovim, Helix and Zed:** `editors/tree-sitter-rustim` is a tree-sitter
  grammar, and `editors/zed` the Zed extension, which highlights but does
  not start the server yet. [editors/README.md](editors/README.md) has the
  setup for each, and for any other editor that speaks the Language Server
  Protocol.

## Examples

Each directory in [examples/](examples) is a runnable project
(`rim run --path examples/tour`):

| Example | Shows |
|---|---|
| `hello` | the smallest program |
| `inventory` | a struct with a lifetime, methods, a trait impl, errors, tests |
| `generics_traits` | generics, trait objects, associated types |
| `lifetimes` | lowercase lifetimes in functions, structs and bounds |
| `errors` | `T ! E`, `?`, custom error types |
| `json` | crates.io dependencies: serde derive and `serde_json` |
| `mixed` | `.rim` and `.rs` modules in one crate, and a `rust` block |
| `workspace` | a Cargo workspace: two Rustim packages and a plain Rust one |
| `dsl` | extension traits, operators, pipes, comprehensions and closure shorthands: a router, a query, a vector type |
| `dsa` | data structures and algorithms: a stack, a min-heap, a priority queue that threads share, union-find, two LRU caches, and DFS and BFS on trees, graphs and grids with 18 interview problems; a library with 106 tests |
| `tour` | most of the language in one file |
| `showcase` | sixteen short programs, one idea each, with the Rust each one becomes next to it: run one with `--bin hero` |

## How it works

`.rim` source goes through a hand-written lexer and parser, then an emitter
that writes Rust and records where each piece came from. `rim build` writes
the result as a shadow copy of the package or workspace under
`target/rim/`, runs cargo there, and translates rustc's diagnostics back:
locations to the `.rim` files, and the code quoted in each message to
Rustim spelling.

```
crates/rustim       the compiler as a library: lexer, parser, emitter, source map
                    errors/ holds the page of each error code
crates/rim          the command line tool and the language server (package rustim-cli)
crates/rustim-wasm  the compiler as a WebAssembly module, for the playground
website/            the playground, which compiles in the browser: website/build.sh, then serve it
editors/            the VS Code extension, the tree-sitter grammar, the Zed extension
docs/spec.md        the language reference, with the grammar and the error codes
docs/guide.md       Rustim for Rust developers
docs/releasing.md   how a release is made
CHANGELOG.md        the notes of each release
packaging/          the Homebrew formula
examples/           runnable projects
tests/golden/       .rim inputs with their expected .rs output
tests/generated/    generated programs that found bugs, with their expected .rs output
tests/corpus/       the crates the corpus test imports, and the locks of those it tests
```

Run the tests with `cargo test --workspace`, or `just test`. `just` lists
the other checks, and `just ci` runs the ones a release needs on Linux.
The end-to-end tests build every example, so the first run downloads the
dependencies of the `json` and `showcase` examples.

Two tests say more in an optimized build:

```
cargo test --release -p rustim --test speed -- --nocapture   # 100,000 lines in under a second
RIM_FUZZ=300000 cargo test --release -p rustim --test fuzz   # damaged files never crash anything
```

The fuzz test damages the files of the repository at random and gives them
to the lexer, the compiler, the formatter and the respeller: none may panic,
an error must point into the text, formatting twice must be formatting
once, and formatting must not change the program. A case that fails is
written to `target/fuzz/`.

Two more check, at scale, that a translation is the same program:

```
just generated   # 100,000 generated programs against a model of the spec
just corpus      # 100 of the most downloaded crates through rim import
```

The generated programs come from a small model of the language that
writes each one twice: as Rustim, and as the Rust the spec says it means.
The compiler's Rust must be the same program, and the formatter, the
source map and the tree-sitter grammar are checked on each; `cargo test`
runs 500 of them. A program that fails is shrunk and written to
`target/generated/`, and those that found bugs are kept in
`tests/generated/`, where every test run replays them. The corpus is the
100 most downloaded crates but for generated bindings such as
`windows-sys`. Every file that `rim import` writes must compile back to
the same program, formatted, with the same comments, and ten of the
crates pass their own tests as Rustim as they do as Rust, 2,647 tests in
all. `target/corpus/report.md` lists what stays Rust and why.

## Status

Version 1.0.0. Edition 1 of the language is stable: the spec is normative,
and later 1.x releases add only syntax that is an error today, so a program
that builds keeps building with the same meaning. The compiler covers the
whole spec, Cargo workspaces build as they do in Rust, and there is a
formatter, a language server and syntax highlighting. Section 13 of the
spec lists the known rough edges; anything without a Rustim spelling can go
in a `rust` block.

## Related work

Other projects have explored alternative syntax for Rust, among them
[Dust](https://github.com/cemreefe/dust),
[Windjammer](https://docs.rs/crate/windjammer),
[Galvan](https://docs.rs/crate/galvan),
[Crusty](https://github.com/major0/crusty) and
[husht](https://code.studioinfinity.org/glen/husht). Rustim differs from the
ones that change semantics by changing none, and its particular combination
(lowercase lifetimes, `.` paths, `[T]` generics, `T?` and `T ! E`) is its own.

## License

MIT: [LICENSE](LICENSE).
