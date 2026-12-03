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
| `trait Shout { .. }` + `impl Shout for str { .. }` | `trait Shout for str` |
| `impl Add<Vec2> for Vec2 { type Output = ..; fn add .. }` | `fn +(own self, other: Vec2) -> Vec2` |
| `load(clean(raw), env)?` | `raw \|> clean \|> load(env)?` |
| `IntoIterator::into_iter(xs).map(\|x\| x * 2)` | `(x * 2 for x in xs)` |
| a `for` loop that pushes into a `Vec` | `vec(parse(w)? for w in words)` |
| `.map(\|u\| u.name.len())` | `.map(.name.len())` |
| `spawn(move \|\| { .. })` | `spawn move () =>` + block |
| `#[cfg(test)] mod tests { #[test] fn ... }` | `test "what it checks"` |

What does not change: the semantics. Nothing is inferred that rustc would not
infer, and no clone, box or reference count is ever inserted for you.

[docs/guide.md](docs/guide.md) is the short way in for someone who knows Rust,
and the full reference is in [docs/spec.md](docs/spec.md).

## Install

`rim` builds with cargo, so it needs a Rust toolchain: 1.88 or newer
([rustup.rs](https://rustup.rs)). From this repository:

```
cargo install --path crates/rim
```

Rustim has not had a release yet. From the first one on, there will also
be `cargo install rustim-cli` (the package that installs `rim`), binaries
on the GitHub releases page, and a Homebrew formula;
[docs/releasing.md](docs/releasing.md) says how a release is made.

## Quick start

```
rim new hello
cd hello
rim run
```

Or with no project at all: put statements in a file and run it.

```
// hello.rim
let name = std.env.args().nth(1).unwrap_or("world".to_string())
println("hello, {name}")
```

```
rim run hello.rim -- Rustim
```

A Rustim project is an ordinary Cargo package, or a workspace of them, whose
sources end in `.rim`. Add dependencies to `Cargo.toml` as you would in Rust.
In a workspace, `-p <name>` and `--workspace` choose packages as in cargo.

| Command | What it does |
|---|---|
| `rim new <name> [--lib]` | create a project |
| `rim run`, `rim build`, `rim check` | as in cargo |
| `rim run <file.rim>` | run a single-file program |
| `rim test [name]`, `rim bench` | run `test` blocks (those whose name contains `name`), and benchmarks |
| `rim clippy`, `rim doc` | lint, and build the documentation |
| `rim cargo <command>` | any other cargo command: `rim cargo add serde` |
| `rim publish` | publish the package as plain Rust |
| `rim lsp` | the language server for editors |
| `rim fmt` | format `.rim` files |
| `rim emit <file>` | print the Rust generated for one file |
| `rim explain <code>` | say more about an error: `rim explain RIM0007` |
| `rim eject <dir>` | write the project out as a plain Rust crate |
| `rim import <path>` | write a Rust file, package or workspace as Rustim |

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

Rustim's own errors, the ones about syntax, come with a code, and
`rim explain RIM0007` prints a page about that kind of mistake, with the
mistake and its correction.

## You are never stuck

- Any Rust can be written inline in a `rust` block.
- `.rim` and `.rs` files can sit side by side in the same crate.
- `rim eject` turns the whole project into formatted Rust with no dependency
  on Rustim. Comments and blank lines come along.
- `rim import` goes the other way, for a file or a whole workspace. Every
  item it writes is translated back and compared with the original Rust, and
  what does not match stays as Rust in a `rust` block, so the imported
  project is the same program. Rustim's own compiler, imported this way,
  passes its own test suite.

## Editor support

`rim lsp` is a language server: syntax errors as you type, rustc's errors on
save, formatting, the outline, and (through rust-analyzer, on the generated
Rust) hover, go to definition, find references, completion, rename,
signature help, type hints and the "import this name" fix.

`editors/vscode` is the VS Code extension, with syntax highlighting and the
client for the server:

```
cd editors/vscode && npm install
ln -s "$(pwd)" ~/.vscode/extensions/rustim-1.0.0
```

`editors/tree-sitter-rustim` is a tree-sitter grammar for Neovim, Helix and
Zed. [editors/README.md](editors/README.md) has the setup for each.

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
| `trees` | DFS and BFS on trees, graphs and grids, with 18 interview problems: a library in seven modules, with 34 tests |
| `tour` | most of the language in one file |
| `showcase` | sixteen short programs, one idea each, with the Rust each one becomes next to it: run one with `--bin hero` |

## How it works

`.rim` source goes through a hand-written lexer and parser, then an emitter
that writes Rust and records where each piece came from. `rim build` writes
the result as a shadow copy of the package or workspace under `target/rim/`, runs cargo there,
and translates rustc's diagnostics back: locations to the `.rim` files, and
the code quoted in each message to Rustim spelling.

```
crates/rustim   the compiler as a library: lexer, parser, emitter, source map
                errors/ holds the page of each error code
crates/rim      the command line tool and the language server (package rustim-cli)
crates/rustim-wasm  the compiler as a WebAssembly module, for the playground
website/        the playground: website/build.sh, then serve the directory
editors/        the VS Code extension, the tree-sitter grammar, setup for other editors
docs/spec.md    language reference, with the grammar and the error codes
docs/guide.md   Rustim for Rust developers
docs/releasing.md  how a release is made
CHANGELOG.md    the notes of each release
packaging/      the Homebrew formula
examples/       runnable projects
tests/golden/   .rim inputs with their expected .rs output
```

Run the tests with `cargo test --workspace`. The end-to-end tests build every
example, so the first run downloads the dependencies of the `json` and
`showcase` examples.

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
