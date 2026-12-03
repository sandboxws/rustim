# showcase

Short programs, one idea each, sized for a screenshot. Each is a complete
program in `src/bin/`, and `rust/` holds the Rust that `rim emit` writes for
it, to put next to it.

```
rim run --path examples/showcase --bin hero       # run one
rim emit examples/showcase/src/bin/hero.rim       # the Rust it becomes
rim test --path examples/showcase --bin testing   # its tests
```

## The programs

The first shows the language at a glance, the next fourteen take one thing
each, and the last puts them together. The comment at the top of each file
says what it shows. Lines are counted without the blank ones, and the Rust
is as rustfmt lays it out, with the same comments.

| Program | What it shows | Rustim | Rust |
|---|---|---|---|
| `hero` | lifetimes, generics, `T?`, `T ! E`, receivers and a trait impl in the type's body | 33 | 46 |
| `lifetimes` | `[a]` and `&a str`; the Rust has `'a` 16 times | 31 | 48 |
| `errors` | `T?`, `T ! E` and `?`, and an error type with its `Display` and `From` in its body | 28 | 49 |
| `types` | one body per type, and `self`, `mut self` and `own self`: a shipped order is gone | 34 | 54 |
| `generics` | `[T]`, bounds, a `where` clause, trait objects, and `collect[Result[Vec[_], _]]()` | 34 | 56 |
| `extensions` | methods for `str`, slices and `Duration`, each trait declared and implemented in one item | 30 | 56 |
| `operators` | `fn +`, `-`, `*`, `/`, `+=` and `[]` on a money type | 31 | 87 |
| `pipes` | `x \|> f(y)`, with `?` in the middle of a pipeline | 27 | 46 |
| `comprehensions` | lazy and eager comprehensions, nested `for`, `if let`, and `?` inside | 24 | 51 |
| `dot_closures` | `.admin and .age >= 18`, and a dot inside a dot | 25 | 57 |
| `trailing_closures` | event handlers, a retry loop and a thread, each a closure after its call | 35 | 53 |
| `concurrency` | scoped threads that borrow, and workers on a channel | 25 | 47 |
| `crates` | serde's derive and attributes, serde_json and tokio, from `Cargo.toml` | 28 | 47 |
| `testing` | `test "what it checks"` blocks | 30 | 64 |
| `interop` | a `rust` block, and a `.rs` module that calls back into Rustim | 16 | 19 |
| `calculator` | a tokenizer, a parser that knows precedence, and an evaluator | 78 | 128 |

Every line is 80 columns or less, and every file but `calculator` is 44
lines or less, so a file fits one picture. The highlighting of
[editors/vscode](../../editors/vscode) or the tree-sitter grammar makes
them read as they should.

## From the terminal

**Errors point at your code.** The two programs in `broken/` do not
compile, on purpose. rustc's error names the `.rim` line and quotes it
in Rustim:

```
rim run examples/showcase/broken/moved.rim      # E0382, use after move
rim run examples/showcase/broken/mismatch.rim   # expected `u16?`, found `u16 ! ParseIntError`
```

**Tests by name.** `rim test` prints a dot per test. For a line per test,
ask the test runner:

```
rim test --path examples/showcase --bin testing -- --format pretty
```

**Back to Rust, and from it.** `rim eject` writes the package as a Rust
crate that builds with cargo alone, and `rim import` writes Rust as
Rustim:

```
rim eject /tmp/showcase-rs --path examples/showcase
cargo run --manifest-path /tmp/showcase-rs/Cargo.toml --bin calculator

cp examples/showcase/src/bin/interop/crc.rs /tmp/
rim import /tmp/crc.rs && cat /tmp/crc.rim
```

## Changing a program

The end-to-end tests run each program and compare what it prints with
`expected/`, compare `rim emit` with `rust/`, and check the errors of the
programs in `broken/`. After changing a program, write both again and
read the diff:

```
examples/showcase/refresh.sh
```

It needs rustfmt, which `rim emit` uses to keep the comments.
