# Rustim for Rust developers

Rustim is Rust with another spelling. A `.rim` file becomes a `.rs` file,
line for line, and rustc does the rest: the types, the borrow checker, the
traits, the crates and the speed are Rust's. This guide is the short way in
for someone who knows Rust. The whole language is in [spec.md](spec.md).

## A first project

```
cargo install --path crates/rim
rim new hello
cd hello
rim run
```

A Rustim project is a Cargo package whose sources end in `.rim`.
`Cargo.toml` is the one you know, and dependencies are added to it as in
Rust. `rim build`, `rim run`, `rim test`, `rim check`, `rim clippy` and
`rim doc` do what their cargo namesakes do, and `rim cargo <anything>` runs
any other cargo command on the project.

## The same program, twice

```rim
use std.collections.HashMap

@derive(Debug, Default)
pub struct Inventory
  items: HashMap[String, u32]

  pub fn add(mut self, name: &str, count: u32)
    *self.items.entry(name.to_string()).or_insert(0) += count

  pub fn count(self, name: &str) -> u32?
    self.items.get(name).copied()

  pub fn total(self) -> u32 = self.items.values().sum()

fn parse(line: &str) -> (String, u32) ! std.num.ParseIntError
  let (name, count) = line.split_once(' ').unwrap_or((line, "1"))
  Ok((name.to_string(), count.parse()?))

test "counts what was added"
  let mut stock = Inventory.default()
  stock.add("bolt", 3)
  assert_eq(stock.count("bolt"), Some(3))
  assert_eq(stock.count("nut"), None)
```

`rim emit` shows the Rust: a `struct` with one field, an `impl` with three
methods taking `&mut self` and `&self`, a function returning
`Result<(String, u32), std::num::ParseIntError>`, and a `#[cfg(test)]`
module with one `#[test]` function. `rim test` runs it. Saved as
`src/lib.rim`, it can also be named by where it is written:
`rim test src/lib.rim:19` runs the test written over line 19, and
`rim test src/lib.rim` the tests written in the file.

## What is spelled differently

| Rust | Rustim |
|---|---|
| braces and `;` | indentation; a statement ends with its line |
| `std::fs::read` | `std.fs.read` |
| `Vec<T>`, `parse::<i32>()` | `Vec[T]`, `parse[i32]()` |
| `<'a>`, `&'a str`, `'static` | `[a]`, `&a str`, `static` |
| `Option<T>`, `Result<T, E>` | `T?`, `T ! E` |
| `&self`, `&mut self`, `self` | `self`, `mut self`, `own self` |
| `struct` + `impl` + `impl Trait for` | one `struct` body |
| `#[derive(Debug)]`, `#![allow(unused)]` | `@derive(Debug)`, `@!allow(unused)` |
| `\|x\| x + 1`, `move \|\| x` | `x => x + 1`, `move () => x` |
| `&&`, `\|\|`, `!x` | `and`, `or`, `not x` |
| `Pattern => value` in a `match` | `Pattern -> value` |
| `println!("{}", a.len())` | `println("{a.len()}")` |
| `format!("{name}-{n}")` | `f"{name}-{n}"` |
| `vec![1, 2, 3]`, `vec![0; 8]` | `vec(1, 2, 3)`, `vec(0; 8)` |
| `<T as Trait>::Item` | `(T as Trait).Item` |
| `#[cfg(test)] mod tests { #[test] fn ... }` | `test "what it checks"` |

Three of these deserve a second look.

**Receivers are turned round.** The common case is the short one: `self`
is `&self`. `mut self` is `&mut self`, and taking the value is said aloud:
`own self`.

**A lowercase name in `[...]` is a lifetime.** `struct Cursor[a, T]` is
`struct Cursor<'a, T>`, and `&a str` is `&'a str`. There is no quote
anywhere.

**A type body holds everything about the type.** Fields first, then
methods, then `impl Trait` blocks, all indented under the `struct` or
`enum`. A top-level `impl Trait for Type` works too, and is what you write
for a type from elsewhere.

```rim
use std.fmt

enum Shape
  Circle(f64)
  Rect { w: f64, h: f64 }

  fn area(self) -> f64
    match self
      Shape.Circle(r) -> 3.14159 * r * r
      Shape.Rect { w, h } -> w * h

  impl fmt.Display
    fn fmt(self, f: &mut fmt.Formatter) -> fmt.Result
      write(f, "a shape of area {self.area():.1}")
```

## What is new

Six things have no spelling in Rust. Each is the Rust you would have
written by hand, and `rim emit` shows it.

```rim
use std.time.Duration

// An extension trait: declared and implemented in one item.
trait Minutes for u64
  fn minutes(own self) -> Duration = Duration.from_secs(self * 60)

// Operator functions: `impl Add for Vec2`, with its `Output`.
@derive(Clone, Copy)
struct Vec2
  x: f64
  y: f64

  fn +(own self, other: Vec2) -> Vec2 = Vec2 { x: self.x + other.x, y: self.y + other.y }

struct User
  name: String
  age: u32

fn examples(users: Vec[User], words: Vec[String]) -> usize ! std.num.ParseIntError
  // A pipe: `finish(clean(first), 2)`.
  let first = words[0].clone() |> clean |> finish(2)

  // Comprehensions: an iterator, and a `Vec` built by a loop, where `?` works.
  let total: u32 = (u.age for u in &users if u.age >= 18).sum()
  let numbers = vec(w.parse[usize]()? for w in &words)

  // A closure on one parameter, from the dot.
  let longest = users.iter().map(.name.len()).max().unwrap_or(0)

  // A closure after the call, with its body as a block.
  users.iter().for_each u =>
    println("{u.name} is {u.age}")

  Ok(first.len() + total as usize + numbers.len() + longest)
```

## Bringing Rust over

```
rim import src/parser.rs                    # writes src/parser.rim next to it
rim import ../geometry --out geometry-rim   # a copy of a package or workspace, in Rustim
```

Every item that `rim import` writes is translated back to Rust and compared
with the Rust it came from, token for token. An item that does not come
back the same, or that has no Rustim spelling, stays as Rust in a `rust`
block in its place, and the import says which and why. So the imported
project is the same program, and its own tests are the proof: run them.

You do not have to bring over everything. `.rim` and `.rs` files sit side
by side in one crate, as modules of each other, and any Rust can be written
inside a `.rim` file:

```rim
fn checksum(bytes: &[u8]) -> u32
  rust
    let mut sum = 0u32;
    for b in bytes {
        sum = sum.rotate_left(5) ^ u32::from(*b);
    }

  sum
```

## Going back

```
rim eject ../plain-rust     # the project as an ordinary, formatted Rust crate
rim publish                 # what goes to crates.io is that Rust
```

The ejected crate has no trace of Rustim: no dependency, no build step, the
comments in their places. Whoever uses a crate written in Rustim sees a
Rust crate.

## When something is wrong

rustc's errors point at the `.rim` file, and the code they quote is in
Rustim spelling: `expected `u8?`, found `i32 ! ParseIntError``. The words
are rustc's, and `rim explain E0308` is rustc's explanation.

Errors about the syntax come from Rustim, before rustc runs, with a code of
their own. `rim explain RIM0007` prints a page with the mistake and its
correction. The ones a Rust developer meets first:

| Code | What happened |
|---|---|
| `RIM0001` | braces, a `;` or a `,` from habit |
| `RIM0002` | a line indented to a depth that no block has |
| `RIM0007` | a line starting with `.` after an indented block |
| `RIM0009` | a field after a method in a type body |
| `RIM0010` | `derive` in the header of a type |

A panic names the line of the `.rim` file, in `rim run` and in `rim test`.

## In the editor

`rim lsp` is a language server: errors as you type, formatting, the
outline, and through rust-analyzer hover, go to definition, references,
completion, rename and type hints, all in Rustim spelling.
[editors/README.md](../editors/README.md) has the setup for VS Code, Neovim,
Helix and Zed. `rim fmt` formats, and never changes a token. It puts a blank
line where a block of several lines ends, where Rust has a `}`, and
`rim clippy` warns of a function that runs over 20 lines without one.
