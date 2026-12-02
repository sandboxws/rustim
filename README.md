# Rustim

Rust's runtime, with a syntax you can read at a glance.

Rustim is a language that compiles to Rust source. Ownership, borrowing,
traits, zero-cost abstractions and every crate on crates.io are exactly as
they are in Rust, because rustc still does all of the checking and code
generation. Only the spelling changes.

```
use std.collections.HashMap

@derive(Debug)
struct Cache[a, V]
  name: &a str
  entries: HashMap[String, V]

  fn get(self, key: &str) -> &V?
    self.entries.get(key)

  fn insert(mut self, key: &str, value: V) -> V?
    self.entries.insert(key.to_string(), value)

fn parse_all(lines: &[&str]) -> Vec[i32] ! std.num.ParseIntError
  lines.iter().map(l => l.trim().parse[i32]()).collect()
```

That is this Rust, line for line (the output of `rim emit`):

```rust
use std::collections::HashMap;
#[derive(Debug)]
struct Cache<'a, V> {
    name: &'a str,
    entries: HashMap<String, V>,
}
impl<'a, V> Cache<'a, V> {
    fn get(&self, key: &str) -> Option<&V> {
        self.entries.get(key)
    }
    fn insert(&mut self, key: &str, value: V) -> Option<V> {
        self.entries.insert(key.to_string(), value)
    }
}
fn parse_all(lines: &[&str]) -> Result<Vec<i32>, std::num::ParseIntError> {
    lines.iter().map(|l| l.trim().parse::<i32>()).collect()
}
```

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
| `#[cfg(test)] mod tests { #[test] fn ... }` | `test "what it checks"` |

What does not change: the semantics. Nothing is inferred that rustc would not
infer, and no clone, box or reference count is ever inserted for you.

The full reference is in [docs/spec.md](docs/spec.md).

## Install

Requires a Rust toolchain (1.85 or newer, for edition 2024).

```
cargo install --path crates/rim
```

## Quick start

```
rim new hello
cd hello
rim run
```

A Rustim project is an ordinary Cargo package, or a workspace of them, whose
sources end in `.rim`. Add dependencies to `Cargo.toml` as you would in Rust.
In a workspace, `-p <name>` and `--workspace` choose packages as in cargo.

| Command | What it does |
|---|---|
| `rim new <name> [--lib]` | create a project |
| `rim run`, `rim build`, `rim check` | as in cargo |
| `rim test` | run `test` blocks |
| `rim lsp` | the language server for editors |
| `rim fmt` | format `.rim` files |
| `rim emit <file>` | print the Rust generated for one file |
| `rim eject <dir>` | write the project out as a plain Rust crate |

## Errors point at your code

rustc's errors are mapped back to the `.rim` source:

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

## You are never stuck

- Any Rust can be written inline in a `rust` block.
- `.rim` and `.rs` files can sit side by side in the same crate.
- `rim eject` turns the whole project into formatted Rust with no dependency
  on Rustim. Comments and blank lines come along.

## Editor support

`rim lsp` is a language server: syntax errors as you type, rustc's errors on
save, formatting, the outline, and (through rust-analyzer, on the generated
Rust) hover, go to definition, find references and completion.

`editors/vscode` is the VS Code extension, with syntax highlighting and the
client for the server:

```
cd editors/vscode && npm install
ln -s "$(pwd)" ~/.vscode/extensions/rustim-0.1.0
```

[editors/README.md](editors/README.md) has the setup for Neovim and Helix.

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
| `tour` | most of the language in one file |

## How it works

`.rim` source goes through a hand-written lexer and parser, then an emitter
that writes Rust and records where each piece came from. `rim build` writes
the result as a shadow copy of the package or workspace under `target/rim/`, runs cargo there,
and translates rustc's diagnostics back: locations to the `.rim` files, and
the code quoted in each message to Rustim spelling.

```
crates/rustim   the compiler as a library: lexer, parser, emitter, source map
crates/rim      the command line tool and the language server
editors/        the VS Code extension, and setup for other editors
docs/spec.md    language reference
examples/       runnable projects
tests/golden/   .rim inputs with their expected .rs output
```

Run the tests with `cargo test --workspace`. The end-to-end tests build every
example, so the first run downloads the `json` example's dependencies.

## Status

Version 0.1. The compiler covers the language described in the spec, Cargo
workspaces build as they do in Rust, and there is a formatter, a language
server and syntax highlighting. Section 13 of the spec lists the known rough
edges; anything without a Rustim spelling can go in a `rust` block.

## Related work

Other projects have explored alternative syntax for Rust, among them
[Dust](https://github.com/cemreefe/dust),
[Windjammer](https://docs.rs/crate/windjammer),
[Galvan](https://docs.rs/crate/galvan),
[Crusty](https://github.com/major0/crusty) and
[husht](https://code.studioinfinity.org/glen/husht). Rustim differs from the
ones that change semantics by changing none, and its particular combination
(lowercase lifetimes, `.` paths, `[T]` generics, `T?` and `T ! E`) is its own.
