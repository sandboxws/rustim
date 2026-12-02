# Rustim language reference (v0.1)

Rustim is a different way to write Rust. A `.rim` file is translated to a `.rs`
file, and rustc does everything after that: type checking, borrow checking,
optimisation and code generation. This document describes the syntax and the
exact rules the translator follows.

- [1. Principles](#1-principles)
- [2. Layout](#2-layout)
- [3. Names and paths](#3-names-and-paths)
- [4. Types](#4-types)
- [5. Generics and lifetimes](#5-generics-and-lifetimes)
- [6. Items](#6-items)
- [7. Statements and expressions](#7-statements-and-expressions)
- [8. Patterns](#8-patterns)
- [9. Macros and format strings](#9-macros-and-format-strings)
- [10. Raw Rust](#10-raw-rust)
- [11. Rust to Rustim, side by side](#11-rust-to-rustim-side-by-side)
- [12. Projects and the `rim` tool](#12-projects-and-the-rim-tool)
- [13. Limits of v0.1](#13-limits-of-v01)

## 1. Principles

1. **Same semantics, no hidden cost.** Each Rustim construct becomes one Rust
   construct. The translator never inserts a clone, a box, a reference count or
   a borrow, and never infers anything rustc would not infer.
2. **Decided by the text alone.** The translator has no type checker. Every
   rule below depends only on spelling and on which names are in lexical scope.
3. **Always an escape hatch.** Any Rust can be written in a `rust` block, or in
   a `.rs` file in the same crate.
4. **No lock-in.** `rim eject` writes the project out as an ordinary Rust crate.

## 2. Layout

Blocks are defined by indentation. There are no braces around blocks and no
semicolons.

```
fn classify(n: i32) -> &static str
  if n < 0
    "negative"
  else
    "positive"
```

- Indent with spaces. Tabs are an error. Any width works as long as the lines
  of one block line up.
- A statement ends at the end of its line. `;` is not a statement separator.
- `// comment` and `/* comment */` are comments. `/// doc` and `//! inner doc`
  are doc comments. All of them are carried over to the generated Rust.

### Line continuation

A statement continues on the next line when:

- a bracket `(`, `[` or `{` is still open;
- the line ends with a binary operator, `,`, `=`, a compound assignment, `.`,
  or one of `and`, `or`, `not`, `as`;
- the next line starts with `.`, `and`, `or` or `where`.

```
let names = users
  .iter()
  .filter(u => u.active)
  .collect[Vec[_]]()

let ready = total > 3
  and names.len() > 1
```

A line that starts with `*`, `-` or `&` never continues the previous line,
because those are also prefix operators. To split at such an operator, put it
at the end of the first line.

### Blocks inside brackets

Inside brackets, line breaks are ignored, with two exceptions that open an
indented block.

A line ending in `=>` opens a closure body:

```
let labels = items.iter().map(item =>
  let name = item.name.trim()
  f"{name}!"
).collect[Vec[_]]()
```

A block keyword (`match`, `if`, `else`, `for`, `while`, `loop`, `unsafe`,
`async`, `do`) opens its block when the next line is indented deeper than the
line the keyword is on:

```
let parsed = Ok(match text.parse[i32]()
  Ok(n) -> n * 2
  Err(_) -> 0
)

let size = clamp(if wide
  let w = width()
  w * 2
else
  1
, 100)
```

The block ends at the first line that is not indented as deep, or at the
closing bracket. The one-line `if c then a else b` never opens a block, so it
can be wrapped freely. In a struct literal, a field whose value ended with an
indented block needs no comma before the next field.

## 3. Names and paths

Rustim writes both paths and member access with `.`:

```
use std.collections.HashMap
let m = HashMap.new()
let n = m.len()
let pi = std.f64.consts.PI.sqrt()
```

The translator decides which dots become `::` by reading the chain from the
left:

1. If the first name is a local binding (a `let`, a parameter, a pattern
   binding, a closure parameter) or `self`, every dot is member access.
2. Otherwise the chain is a path. Dots become `::` until the chain reaches a
   value. A chain reaches a value at:
   - the member that follows a type name (`String.new`, `Level.High`,
     `u32.MAX`): that member is the last path segment;
   - an `UPPER_SNAKE` name (`consts.PI`);
   - a call (`shapes.unit()`).
3. After that point every dot is member access.

Names are classified by spelling: `Capitalized` and primitive names (`u8`,
`str`, ...) are types, a single capital letter is a type, `UPPER_SNAKE` names
of two or more characters are constants, other lowercase names are modules or
functions.

A local binding shadows a module of the same name, as in Rust:

```
let fmt = "text"
fmt.len()          // method call, not the `fmt` module
```

**Override.** `::` is still accepted and always means a path, so
`Self.Item::default()` and `some_module::CONSTANT.len()` can be written
explicitly when the rule would guess differently. To call a method on a
single-letter const generic, wrap it: `(N).max(3)`.

Enum variants are not imported automatically. Write `Shape.Circle`, or add
`use Shape.*`.

## 4. Types

| Rustim | Rust |
|---|---|
| `Vec[T]`, `HashMap[K, V]` | `Vec<T>`, `HashMap<K, V>` |
| `T?` | `Option<T>` |
| `T ! E` | `Result<T, E>` |
| `&T`, `&mut T` | same |
| `&a T`, `&a mut T`, `&static T` | `&'a T`, `&'a mut T`, `&'static T` |
| `*const T`, `*mut T` | same |
| `[T]`, `[T; N]`, `(A, B)`, `()` | same |
| `fn(A) -> B`, `unsafe extern "C" fn(A)` | same |
| `dyn Trait`, `impl Trait`, `Fn(A) -> B` | same |
| `Iterator[Item = u8]`, `Iterator[Item: Clone]` | `Iterator<Item = u8>`, `Iterator<Item: Clone>` |
| `impl Sized + use[a, T]` | `impl Sized + use<'a, T>` |
| `(T as Trait).Item` | `<T as Trait>::Item` |
| `!`, `_` | same |

`Option[T]` and `Result[T, E]` remain valid. `T ! E` uses whichever `Result`
is in scope, so in a module that imports `std.io.Result` write the long form.

Precedence of the two suffixes:

- `?` applies to everything on its left: `&Shape?` is `Option<&Shape>`.
- `!` binds loosest: `&str? ! E` is `Result<Option<&str>, E>`.
- Use parentheses for the other grouping: `&(Shape?)` is `&Option<Shape>`.

`&mut dyn A + B` is written out as `&mut (dyn A + B)`.

## 5. Generics and lifetimes

Generic parameters and arguments use square brackets.

```
fn largest[T: PartialOrd + Copy](items: &[T]) -> T
struct Grid[T, const N: usize]
impl[T: Debug] Display for Wrapper[T]
```

### Lifetimes

A lifetime is a lowercase name in a parameter list. There is no apostrophe.

```
fn longest[a](x: &a str, y: &a str) -> &a str
struct Parser[a, T: a]
  input: &a str
  extra: T
```

- In a parameter list, a lowercase name is a lifetime, a Capitalized name is a
  type and `const N: T` is a const parameter. Lifetimes must come first, as in
  Rust.
- Elsewhere, a name is a lifetime only if an enclosing parameter list declared
  it, or it is `static`. So `&a T` (two names) carries a lifetime and `&T`
  does not.
- Bounds: `T: a`, `b: a`, `T: static`.
- Higher-ranked bounds: `F: for[x] Fn(&x str) -> &x str`.
- `_` as a generic argument is the anonymous lifetime `'_` in signatures and
  `impl` headers, and type inference inside function bodies. `Formatter[_]`
  in a signature is `Formatter<'_>`; `let v: Vec[_]` in a body is `Vec<_>`.
- Loop labels follow the same idea: `outer: loop`, `break outer`.

### Index or generic arguments

`x[...]` in an expression is read as follows:

- after a type name it is generic arguments: `Vec[u8].new()`,
  `HashMap[String, u32].with_capacity(8)`;
- after a lowercase name it is generic arguments only when the brackets hold
  types and a call follows: `text.parse[i32]()`, `std.mem.size_of[u64]()`;
- everything else is indexing: `items[0]`, `grid[r][c]`, `map[Key.A]`,
  `TABLE[0](n)`.

**Override.** `name::[...]` always means generic arguments, which is needed
for const arguments such as `make::[4]()`.

## 6. Items

Visibility (`pub`, `pub(crate)`, `pub(in path)`) and the keywords `fn`,
`struct`, `enum`, `trait`, `impl`, `mod`, `use`, `const`, `static`, `type`,
`unsafe`, `async` and `extern` are unchanged.

### Functions

```
fn area(w: f64, h: f64) -> f64 = w * h

pub async fn load(path: &str) -> String ! io.Error
  let text = read(path).await?
  Ok(text)
```

A body is either an indented block or `= expression` on the same line. A
function with no return type returns `()`.

### Receivers

| Rustim | Rust |
|---|---|
| `fn f(self)` | `fn f(&self)` |
| `fn f(mut self)` | `fn f(&mut self)` |
| `fn f(own self)` | `fn f(self)` |
| `fn f(own mut self)` | `fn f(mut self)` |
| `fn f(self: Box[Self])` | same |

Borrowing is the short form because it is by far the most common receiver.

### Structs and enums

A `struct` or `enum` body holds its fields or variants first, then its
methods, then any trait implementations.

```
@derive(Debug, Clone)
pub struct Config
  pub name: String
  retries: u32

  pub const DEFAULT: u32 = 3

  pub fn new(name: &str) -> Self
    Config { name: name.to_string(), retries: Self.DEFAULT }

  impl Default
    fn default() -> Self = Config.new("default")

@derive(Debug, Clone, Copy)
struct Meters(f64)
struct Marker

@derive(Debug)
enum Shape
  Circle(f64)
  Rect { w: f64, h: f64 }
  Empty

  fn area(self) -> f64
    match self
      Shape.Circle(r) -> 3.14 * r * r
      Shape.Rect { w, h } -> w * h
      Shape.Empty -> 0.0
```

This becomes the type definition, one inherent `impl` block and one
`impl Trait for Type` block per nested `impl`, each with the type's generic
parameters repeated for you.

Top-level `impl Type` and `impl Trait for Type` blocks work as in Rust and are
needed for blanket impls, for impls with extra bounds, and for impls that
carry attributes.

### Traits

```
trait Container
  type Item
  const KIND: &static str

  fn items(self) -> Vec[Self.Item]

  fn first(self) -> Self.Item?
    self.items().into_iter().next()
```

A method with no body is a required method.

### Everything else

```
mod shapes
  pub fn unit() -> f64 = 1.0

mod network            // loads network.rim or network.rs

use std.io.{self, Read, Write as W}
use shapes.*

const LIMIT: usize = 10
static mut COUNT: u32 = 0
type Pairs[K, V] = Vec[(K, V)]

unsafe extern "C"
  fn abs(x: i32) -> i32          // unsafe to call
  safe fn labs(x: i64) -> i64    // declared safe to call
  fn printf(format: *const u8, ...) -> i32

extern crate alloc

@repr(C)
union Bits                       // fields and methods, like a struct
  int: u32
  float: f32
```

### Attributes

`@name(...)` is an outer attribute and `@!name(...)` an inner one. The path
uses dots; the arguments are passed through untouched.

```
@!allow(dead_code)

@tokio.main
async fn main()

@derive(Serialize)
@serde(rename_all = "camelCase")
struct User
  @serde(default)
  id: u64
```

Attributes go on items, fields, variants, parameters, match arms and
statements, and are emitted in the order written. Derives are ordinary attributes: `@derive(Debug, Clone)`. As in
Rust, put `@derive` above the helper attributes of the traits it derives.

### Tests

```
test "taking too much fails"
  let mut shop = Inventory.new("t")
  assert(shop.take("pear", 2).is_err())
```

All `test` blocks of a module are collected into a `#[cfg(test)]` child
module that imports everything from its parent. `rim test` runs them.

## 7. Statements and expressions

Unchanged from Rust: `let`, `let mut`, `let ... else`, `if let`, `while let`,
`for ... in`, `loop`, `while`, `match`, `return`, `break`, `continue`, `?`,
`.await`, `&x`, `&mut x`, `&raw const x`, `*x`, `as`, ranges, arithmetic, comparison and bit
operators, struct literals `S { a, b: 1, ..base }`, tuples and arrays.

Changed:

| Rustim | Rust |
|---|---|
| `a and b`, `a or b`, `not a` | `a && b`, `a \|\| b`, `!a` |
| `if c then a else b` | `if c { a } else { b }` |
| `x => x + 1`, `(a, b) => a + b`, `(x: i32) => x` | `\|x\| x + 1`, `\|a, b\| a + b`, `\|x: i32\| x` |
| `() => 5`, `move () => x`, `async x => x` | `\|\| 5`, `move \|\| x`, `async \|x\| x` |
| `(x: u8) -> u8 => x + 1` | `\|x: u8\| -> u8 { x + 1 }` |
| `Pattern -> expr` in `match` | `Pattern => expr` |
| `unsafe expr` or `unsafe` + block | `unsafe { ... }` |
| `async` + block, `async move` + block | `async { ... }`, `async move { ... }` |
| `do` + block | a bare `{ ... }` scope |
| `const expr` or `const` + block | `const { ... }` |
| `name: do` ... `break name value` | `'name: { ... break 'name value }` |
| `outer: loop` ... `break outer value` | `'outer: loop` ... `break 'outer value` |
| `(T as Trait).method()` | `<T as Trait>::method()` |
| `matches(x, Pattern if guard)` | `matches!(x, Pattern if guard)` |

`not` binds looser than comparison and tighter than `and`: `not a < b` is
`!(a < b)`.

`match` arms take a single expression after `->`, or an indented block:

```
match op
  '+' -> Ok(a + b)
  '/' if b == 0.0 -> Err("division by zero".to_string())
  other ->
    log(other)
    Err(f"unknown operator {other}")
```

`do` opens a plain scope, which is how a lock guard or a borrow is dropped
early:

```
do
  let mut guard = counter.lock().unwrap()
  *guard += 1
```

### Values and statements

Rust uses `;` to tell a block's value from a statement. Rustim has no `;`, so
the translator decides from where the block sits:

- The last expression of a block is its value when the block is the body of a
  function with a return type, a closure body, or part of a larger expression
  (the right side of `let`, an argument, an operand).
- Everywhere else the last expression is a statement: functions with no
  return type, loop bodies, `if` without `else`, and `if` or `match` used as a
  statement.

So this compiles even though `pop` returns a value:

```
fn trim(v: &mut Vec[u8])
  v.pop()
```

To discard a value in a position that expects one, write `_ = expr`.

A struct literal in the condition of `if`, `while` or `match` is wrapped in
parentheses for you.

## 8. Patterns

Patterns are Rust's, with `.` in paths:

```
match value
  Some((n @ 1..=9, name)) if not name.is_empty() -> ...
  Some((0, _)) | None -> ...
  Shape.Rect { w, h: 0.0 } -> ...
  Point { mut x, ref y } -> ...
  [first, .., last] -> ...
  [head, rest @ ..] -> ...
  &Some(ref n) -> ...
  'a'..='z' -> ...
```

A single lowercase name is a new binding. A Capitalized or dotted name is a
constant, variant or struct.

## 9. Macros and format strings

### Built-in macros

The standard macros below are called like functions, with no `!`:

`print`, `println`, `eprint`, `eprintln`, `format`, `panic`, `assert`,
`assert_eq`, `assert_ne`, `debug_assert`, `debug_assert_eq`,
`debug_assert_ne`, `todo`, `unimplemented`, `unreachable`, `vec`, `write`,
`writeln`, `dbg`, `matches`.

```
let xs = vec(1, 2, 3)
let zeros = vec(0u8; 16)
assert_eq(xs.len(), 3, "wrong length for {name}")
```

A function with one of these names that is defined in the file, imported by
name, or bound as a local variable takes priority (`matches` is the one
exception and is always the macro). Glob imports do not take priority.

### Format strings

In the formatting macros above and in `f"..."` strings, any expression may go
inside the braces:

```
println("{user.name} has {items.len() + 1:>5} items")
let label = f"{name}-{n * 2}"          // format!("{name}-{}", n * 2)
```

Plain names stay inline (`{name}`, `{name:?}`), anything else is moved out to
a positional argument. Explicit arguments (`"{} {}", a, b`) still work and
can be mixed with interpolation. `{{` and `}}` are literal braces. A string
literal inside an interpolation needs escaped quotes: `{lookup(\"key\")}`.

Ordinary strings are never touched, so `"\d{3}"` and `"{not a format}"` are
safe everywhere else.

### Other macros

Every other macro keeps its `!`. The path uses dots.

```
log.info!("x = {}", x)                  // expression arguments
let v = smallvec.smallvec![1, 2, x]

let j = serde_json.json! { {"x": x} }   // raw tokens, passed through as written

tokio.select!                           // raw tokens as an indented block
  v = rx.recv() => handle(v),
  else => break,
```

With `(...)` or `[...]` the arguments are Rustim expressions. With `{...}` or
an indented block the body is raw Rust tokens, because a macro may define any
grammar it likes.

`macro_rules!` takes the macro's name and then its rules as a raw body:

```
macro_rules! square
  ($x:expr) => { $x * $x };

fn nine() -> i32 = square!(3)
```

## 10. Raw Rust

A `rust` block passes its contents to the output unchanged. It works at the
top level and inside function bodies.

```
rust
  impl !Send for Handle {}

  fn old_style<'a>(s: &'a str) -> &'a str { s }
```

Text inside string literals in a `rust` block is kept exactly, relative to the
block's left edge.

A crate may also mix `.rim` and `.rs` files freely. `mod legacy` finds
`legacy.rs` exactly as it would find `legacy.rim`.

## 11. Rust to Rustim, side by side

| Rust | Rustim |
|---|---|
| `{ ... }` blocks, `;` | indentation, line ends |
| `std::fs::read(p)` | `std.fs.read(p)` |
| `Vec<T>`, `x.parse::<i32>()` | `Vec[T]`, `x.parse[i32]()` |
| `<'a, T>`, `&'a str`, `&'static str`, `T: 'a` | `[a, T]`, `&a str`, `&static str`, `T: a` |
| `for<'a> Fn(&'a str)` | `for[a] Fn(&a str)` |
| `Option<T>`, `Result<T, E>` | `T?`, `T ! E` |
| `&self`, `&mut self`, `self`, `mut self` | `self`, `mut self`, `own self`, `own mut self` |
| `struct S {..}` + `impl S {..}` + `impl Tr for S {..}` | one `struct S` body |
| `#[derive(A, B)]`, `#[tokio::main]`, `#![allow(x)]` | `@derive(A, B)`, `@tokio.main`, `@!allow(x)` |
| `\|a, b\| a + b`, `move \|\| x` | `(a, b) => a + b`, `move () => x` |
| `match` arm `P => e` | `P -> e` |
| `&&`, `\|\|`, `!x` | `and`, `or`, `not x` |
| `if c { a } else { b }` | `if c then a else b` |
| `fn f() -> T { expr }` | `fn f() -> T = expr` |
| `println!("{}", a + b)` | `println("{a + b}")` |
| `vec![1, 2]`, `vec![0; n]` | `vec(1, 2)`, `vec(0; n)` |
| `format!("{x}")` | `f"{x}"` |
| `tokio::select! { .. }` | `tokio.select!` with a raw body |
| `#[cfg(test)] mod tests { #[test] fn .. }` | `test "description"` |
| `'outer: loop`, `break 'outer` | `outer: loop`, `break outer` |
| `<T as Trait>::Item` | `(T as Trait).Item` |
| `{ let g = lock(); .. }` | `do` + block |

## 12. Projects and the `rim` tool

A Rustim project is an ordinary Cargo package whose sources end in `.rim`:
a normal `Cargo.toml`, and `src/main.rim` or `src/lib.rim`. Dependencies are
declared in `Cargo.toml` exactly as in Rust, and every crate works.

| Command | What it does |
|---|---|
| `rim new <name> [--lib]` | create a project |
| `rim run [--release] [--bin <name>] [-- args]` | build and run |
| `rim build [--release]` | build |
| `rim check` | report errors without producing a binary |
| `rim test [-- args]` | run `test` blocks and any other Rust tests |
| `rim fmt [--check] [files]` | format `.rim` files |
| `rim emit <file> [--raw]` | print the Rust generated for one file |
| `rim lsp` | run the language server for editors |
| `rim eject <dir>` | write the project out as formatted, standalone Rust |

`run`, `build`, `check`, `test`, `fmt` and `eject` take `--path <dir>` to work
on a project in another directory.

`rim build` writes a shadow copy of the project to `target/rim/` and runs
cargo there. In the copy every `.rim` file in `src`, `tests`, `examples` and
`benches` is translated, as is `build.rim`. Rust files in those directories
are copied, and everything else in the package (data files, a README) is
linked, so `include_str!("../data/words.txt")` and build scripts find what
they expect. `Cargo.lock` is kept in the project directory.

### Workspaces

A Cargo workspace works as it does in Rust. Members are listed in the root
`Cargo.toml`, may inherit settings with `workspace = true`, and depend on
each other with `path`. Rustim packages and plain Rust packages can be
members of the same workspace.

```
[workspace]
members = ["crates/*"]

[workspace.dependencies]
shapes = { path = "crates/shapes" }
```

The whole workspace is translated into one shadow copy under the root's
`target/rim/`, with the same directory layout. As with cargo, a command acts
on the package it is run in, or on every member when run at the root:

| Command | What it does |
|---|---|
| `rim build -p <name>`, `rim test -p <name>` | act on one member |
| `rim build --workspace`, `rim test --workspace` | act on every member |
| `rim run -p <name>`, `rim run --bin <name>` | choose the program to run |
| `rim fmt` | format the package it is run in, or every member at the root |
| `rim eject <dir>` | write out the whole workspace |

Errors name files relative to the workspace root
(`crates/shapes/src/lib.rim:12:3`).

A `path` dependency on a Rustim package outside the project also works. That
package is translated into `target/rim/path-deps/`.

`rim eject` formats its output with rustfmt when it is installed, which keeps
comments and blank lines where you put them. Without rustfmt the output is
still formatted, but comments other than doc comments are lost.

### Formatting

`rim fmt` rewrites files in place; `rim fmt --check` changes nothing and fails
if a file is not formatted. The formatter:

- indents with two spaces per level;
- normalizes spacing inside a line (`a+b` becomes `a + b`, `f( x )` becomes
  `f(x)`);
- removes trailing whitespace and collapses runs of blank lines;
- keeps your line breaks, and the alignment of a multi-line `where` clause.

It never touches the inside of string literals, `rust` blocks, raw macro
bodies or attribute arguments. Before writing a file it checks that the
result has exactly the same tokens and comments as the original, so
formatting cannot change what a program means.

### Editor support

`rim lsp` is a language server for any editor that speaks the Language Server
Protocol. It reports syntax errors as you type and rustc's errors and
warnings when a file is opened or saved, formats, and gives the outline of a
file.

Hover, go to definition, find references and completion need type
information, which Rustim leaves to Rust. For those the server runs
rust-analyzer on the generated Rust and translates positions both ways: a
name in a `.rim` file is looked up as the same name in the output, and an
answer that points into generated Rust is turned back into a place in the
`.rim` file it came from. Answers that point outside the project (the
standard library, a dependency) open the Rust source. Completion works on a
line that is still being typed. Without rust-analyzer installed everything
else still works.

`editors/vscode` is a VS Code extension with syntax highlighting, comment
toggling, indentation rules and the client for the language server.
`editors/README.md` has the setup for Neovim and Helix. The TextMate grammar
works in other editors that read that format.

### Errors

Syntax errors are reported by `rim` itself. Everything else comes from rustc,
with each location mapped back to the `.rim` file and the code in each
message respelled as Rustim:

```
error[E0308]: mismatched types
  --> src/main.rim:23:16
   |
23 |   let n: u8? = text.parse[i32]()
   |                ^^^^^^^^^^^^^^^^^ expected `u8?`, found `i32 ! ParseIntError`
   |          --- expected due to this
   = note: expected enum `u8?`
              found enum `i32 ! ParseIntError`
```

rustc wrote `Option<u8>` and `Result<i32, ParseIntError>` there. The words
of a message are rustc's and are not changed. What is respelled is the code
it quotes: types, paths, lifetimes, generics, receivers, attributes, macro
calls, closures and match arms. So are the edits it suggests, and a closure
that rustc names by its position (`{closure@src/main.rim:28:11: 28:28}`) is
named by its position in the `.rim` file.

This is a rewriting of text, not a second compiler, so an unusual snippet
can come through in Rust spelling. Messages about a hand-written `.rs` file
are left exactly as rustc wrote them. The language server does the same for
its diagnostics, for the signature shown in a hover, and for the details of
a completion.

## 13. Limits of v0.1

Not built yet:

- Rewording rustc's advice where Rust and Rustim differ in more than
  spelling. A note that talks about a semicolon, say, is rustc's wording.
  Documentation shown in a hover, with its examples, is the author's and
  stays as written.
- Rename and code actions in the language server. rust-analyzer's edits are
  edits to the generated Rust, and are not translated back.

Constructs with no Rustim spelling. Use a `rust` block or a `.rs` file:

- nightly-only syntax such as negative impls (`impl !Send`) and `auto trait`
- attributes on an expression inside a larger expression (`f(@attr x)`)
- attributes or `pub` on an `impl` nested in a type body (write a top-level
  `impl Trait for Type` instead)

Known rough edges:

- Call arguments are still separated by commas, so an argument that follows
  a block-valued one starts its line with `,`.
- In a match guard, `(cond) -> body` always ends the guard. A closure with a
  return type cannot be written directly inside a guard.
- A comment in the middle of an expression moves to the end of its
  statement in the generated Rust.
- The formatter keeps line breaks as written; it does not wrap long lines.
- `None` is always read as a value, and `matches` always as the macro.
- Classification is by spelling. A type with a lowercase name or a function
  with a Capitalized name needs `::` or a `rust` block.
- Single capital letters are read as types, so a const generic `N` needs
  `(N).method()` to call a method on it.
- Rust's `<...>` generics, `::<...>` turbofish and `'a` lifetimes are not
  accepted in `.rim` code outside raw blocks and raw macro bodies.
