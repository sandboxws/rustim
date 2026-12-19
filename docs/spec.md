# Rustim language reference (edition 1)

Rustim is a different way to write Rust. A `.rim` file is translated to a `.rs`
file, and rustc does everything after that: type checking, borrow checking,
optimisation and code generation. This document describes the syntax and the
exact rules the translator follows.

This is edition 1 of the language, the first. An edition is a promise: a
program written in it keeps its meaning, and a `rim` that comes later reads
it as this document says ([Editions](#editions)).

This document is normative, and edition 1 is stable from rim 1.0.0 on.
Where `rim` and this document disagree, `rim` is wrong. A later 1.x release
may add syntax, but only syntax that is an error today, and may fix `rim`
where it departs from this document; it changes the meaning of no program.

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
- [13. Limits](#13-limits)
- [Appendix A: Grammar](#appendix-a-grammar)
- [Appendix B: Error codes](#appendix-b-error-codes)

## 1. Principles

1. **Same semantics, no hidden cost.** Each Rustim construct becomes the Rust
   a careful person would write by hand. The translator never inserts a clone, a box, a reference count or
   a borrow, and never infers anything rustc would not infer.
2. **Decided by the text alone.** The translator has no type checker. Every
   rule below depends only on spelling and on which names are in lexical scope.
3. **Always an escape hatch.** Any Rust can be written in a `rust` block, or in
   a `.rs` file in the same crate.
4. **No lock-in, either way.** `rim eject` writes the project out as an
   ordinary Rust crate, and `rim import` turns Rust into Rustim.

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
- A string may run over several lines. It belongs to the line it starts on:
  the lines it runs over are its text, so their spaces are no indentation,
  and the code after it on its last line is still on that first line.
- `// comment` and `/* comment */` are comments. `/// doc` and `//! inner doc`
  are doc comments. All of them are carried over to the generated Rust.
- A line that holds only comments, other than doc comments, is no line of
  code: it may be indented any way.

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
at the end of the first line. What a line starts with is its first code,
after any comments: `/* all */ .count()` starts with `.`.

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
functions. After a module, a primitive name is a module, as `f64` is in
`std.f64.consts.PI`.

What the file itself declares overrides the spelling: a `struct`, `enum`,
`union`, `trait` or `type` is a type, and a `const` or `static` is a value,
whatever its name looks like. So `struct c_point` gives `c_point.origin()`,
`c_point { x: 0 }` and `make[c_point]()`, and `const limit: u32` gives
`limit.pow(2)`. A const parameter is a value inside its item:
`fn f[const N: usize]() -> usize = N.max(1)`.

A local binding shadows a module of the same name, as in Rust:

```
let fmt = "text"
fmt.len()          // method call, not the `fmt` module
```

A path may start with `::`, which names a crate as it does in Rust:
`::std.mem.swap(a, b)`, `use ::serde.Serialize`. The dots after it follow
the rule above.

**Override.** `::` is still accepted and always means a path, so
`Self.Item::default()` and `some_module::CONSTANT.len()` can be written
explicitly when the rule would guess differently. That is needed for a name
imported from another file whose spelling misleads, such as a lowercase type:
`c_int::MAX.count_ones()`.

Enum variants are not imported automatically. Write `Shape.Circle`, or add
`use Shape.*`.

Rustim reserves four words that Rust does not: `then`, `and`, `or` and
`not`. Something with one of those names is written as a raw identifier,
which Rust reads as the same name: `fn pick(r#then: u8)`. After a dot the
plain name is enough: `a.cmp(b).then(c)`. Rustim also uses `do`, which Rust
reserves without using: a name `do` is `r#do` in both, after a dot too.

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
| `fn(width: u32, height: u32) -> bool` | same: the names only document |
| `for[a] fn(&a str) -> &a str` | `for<'a> fn(&'a str) -> &'a str` |
| `unsafe extern "C" fn(format: *const u8, ...)` | same |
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
- `'_` is the one lifetime that keeps its apostrophe. It is the anonymous
  lifetime wherever it is written, also where `_` would mean inference:
  `let guard: MutexGuard['_, u8]` in a body, `&'_ str`, `dyn Iterator + '_`.
- Loop labels follow the same idea: `outer: loop`, `break outer`.

### Index or generic arguments

`x[...]` in an expression is read as follows:

- after a type name it is generic arguments: `Vec[u8].new()`,
  `HashMap[String, u32].with_capacity(8)`;
- after a constant or static that the file declares it is indexing, whatever
  the name looks like: `const Table: [u8; 4]` gives `Table[0]`;
- after a lowercase name it is generic arguments only when the brackets hold
  types and a call follows: `text.parse[i32]()`, `std.mem.size_of[u64]()`;
- everything else is indexing: `items[0]`, `grid[r][c]`, `map[Key.A]`,
  `TABLE[0](n)`.

**Override.** `name::[...]` always means generic arguments, which is needed
for const arguments such as `make::[4]()`. Parentheses always mean indexing:
`(Table)[0]`, for a constant that comes from another file.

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
| `fn f(&a self)`, `fn f(&a mut self)` | `fn f(&'a self)`, `fn f(&'a mut self)` |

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

This becomes the type definition, one inherent `impl` block for its
functions and constants and one `impl Trait for Type` block per nested
`impl`, each with the type's generic parameters repeated for you, without
their defaults, and with the type's `where` clause. A nested `impl` may have
parameters and a `where` clause of its own, which come after the type's: its
lifetimes after the type's lifetimes, its other parameters last, so
`impl[U: Into[T]] From[U]` in `struct Data[T]` is
`impl<T, U: Into<T>> From<U> for Data<T>`. Doc comments above a nested
`impl` are its own; it takes no other attributes. A `cfg` attribute on the
type is given to each of these impls, after their doc comments; its other
attributes (`derive`, `repr`, docs) are the type's.

Top-level `impl Type` and `impl Trait for Type` blocks work as in Rust and are
needed for blanket impls, for impls with extra bounds, and for impls that
carry attributes.

`struct Marker` has no fields and is built with `Marker`. Rust's other
field-less struct, the one with braces, keeps them: `struct Empty {}` is
built with `Empty {}`. An `enum` without variants has no body: `enum Never`.

The fields of a variant may take a line each, which gives doc comments and
attributes a place. Fields written this way are separated by commas:

```
enum Command
  Run {
    /// The file to run.
    @arg(long)
    file: PathBuf,
    release: bool
  }
  Stop
```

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

### Operator functions

In a type body or an `impl Type` block, a function named by an operator
defines that operator for the type.

```
struct Vec2
  x: f64
  y: f64

  fn +(own self, other: Vec2) -> Vec2 = Vec2 { x: self.x + other.x, y: self.y + other.y }
  fn -(own self) -> Vec2 = Vec2 { x: -self.x, y: -self.y }

  fn +=(mut self, other: Vec2)
    self.x += other.x
    self.y += other.y

  fn [](self, i: usize) -> &f64 = if i == 0 then &self.x else &self.y
  fn ==(self, other: &Vec2) -> bool = self.x == other.x and self.y == other.y
```

Each one is the impl of a trait of `core::ops`, or of `core::cmp::PartialEq`
for `==`, written with that path, with the trait, its `Output` type and the
method name read off the signature:

| Rustim | Rust |
|---|---|
| `fn +(own self, other: T) -> R` | `impl Add<T> for Type { type Output = R; fn add(self, other: T) -> R }` |
| `fn +(self, other: &T) -> R` | `impl Add<&T> for &Type` |
| `fn -(own self) -> R` | `impl Neg for Type` |
| `fn not(own self) -> R` | `impl Not for Type` |
| `fn +=(mut self, other: T)` | `impl AddAssign<T> for Type` |
| `fn [](self, i: I) -> &R` | `impl Index<I> for Type { type Output = R; ... }` |
| `fn [](mut self, i: I) -> &mut R` | `impl IndexMut<I> for Type` |
| `fn ==(self, other: &T) -> bool` | `impl PartialEq<T> for Type` |

- The operators are `+ - * / %`, `& | ^ << >>`, each of those followed by
  `=`, unary `-`, `not`, `[]` and `==`. `-` with no parameter after the
  receiver is negation.
- The receiver chooses the implementing type, as it does everywhere:
  `own self` implements the operator for the type, and `self` for a
  reference to it (`&a + &b`). Assignment operators take `mut self`.
  Indexing takes `self`, or `mut self` for `x[i] = v`, which also needs the
  `self` form. `==` takes `self`.
- Generic parameters and a `where` clause written on the function move to
  the impl: `fn *[S: Into[f64]](own self, k: S) -> Vec2` is
  `impl<S: Into<f64>> Mul<S> for Vec2`. They come after the type's, as
  those of a nested `impl` do: the function's lifetimes after the type's
  lifetimes, its other parameters last, and its `where` clause after the
  type's.
- An operator function has no `pub`: it is as public as the types it works
  on.
- In a type body, the impls of the operator functions come right after the
  type, in the order written, and then its inherent `impl` and the impls
  of its nested `impl` blocks.
- In a top-level `impl Type` block, each operator function becomes an impl
  of its own, which has the attributes of the block; the block's doc
  comments go on the first of its impls. These impls come after the
  block's other members, which stay in an `impl Type` of their own if
  there are any.
- A `@cfg` on an operator function is its impl's, after the type's or the
  block's attributes; its other attributes and its doc comments stay on
  it.
- In an operator that takes `self` and is implemented for a reference,
  write the type's name instead of `Self`, in the signature and in the
  body: there `Self` would mean the reference. Indexing and `==` are
  implemented for the type itself, where `Self` is the type.
- `==` also gives `!=`. Ordering (`<`, `<=`, ...) is not one function:
  derive or implement `PartialOrd`.
- An operator whose left side is another type (`2.0 * v`) is an ordinary
  `impl Mul[Vec2] for f64`.

### Extension traits

`trait Name for Type` declares a trait and implements it for a type in one
item. It is how methods are added to a type from another crate.

```
pub trait Shout for str
  fn shout(self) -> String = f"{self.to_uppercase()}!"

trait Minutes for u64
  fn minutes(own self) -> Duration = Duration.from_secs(self * 60)

"hi".shout()        // "HI!"
5.minutes()         // five minutes
```

This is the trait and the impl you would write in Rust:

```rust
pub trait Shout { fn shout(&self) -> String; }
impl Shout for str { fn shout(&self) -> String { format!("{}!", self.to_uppercase()) } }
```

- Every member is a function with a body. For associated types or
  constants, or to implement the trait for several types, write a plain
  `trait` and its impls.
- Generic parameters and a `where` clause on the header apply to both
  halves: `trait Tally[T: Hash + Eq] for Vec[T]` is `trait Tally<T: Hash + Eq>`
  and `impl<T: Hash + Eq> Tally<T> for Vec<T>`.
- Supertraits come before `for`: `trait Longest[a]: Sized for &a [&a str]`.
- Doc comments and `@doc` attributes, `@deprecated` and `@must_use` on a
  function go to the trait; other attributes (`@inline`) go to the function
  in the impl, and a `@cfg` goes to both. A `cfg` on the header goes to
  both halves; its other attributes are the trait's.
- The trait declares each function without the patterns of its
  parameters, which Rust allows only in a function with a body: a name
  is declared without its `mut`, so `own mut self` is `self` there, and
  any other pattern is `_`.
- The trait has its name like any other. Another file brings the methods
  into scope with `use crate.text.Shout`.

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

A `type` item may have its `where` clause before the `=` or after the
type. The Rust has it where Rust takes it, whichever was written: before
the `=` for a type alias, and after the type for an associated type in an
impl.

### Attributes

`@name(...)` is an outer attribute and `@!name(...)` an inner one. The path
uses dots and holds no space, and the `(` of the arguments follows it
directly: `@rustfmt.skip ::std.f64.consts.PI` is the attribute
`@rustfmt.skip` before a value. The arguments are passed through untouched.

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
statements, and are emitted in the order written. Derives are ordinary
attributes: `@derive(Debug, Clone)`. As in Rust, put `@derive` above the
helper attributes of the traits it derives. An attribute that Rust calls
unsafe is written as in Rust: `@unsafe(no_mangle)`.

Inside an expression, an attribute goes before a field of a struct literal,
an element of a list or a tuple, or an argument of a call, which are the
places where Rust takes one (not before the `..base` of a struct literal):

```
let tv = libc.timeval { tv_sec: 0, @cfg(unix) tv_usec: 0 }
let formats = [Format.Png, @cfg(feature = "jpeg") Format.Jpeg]
```

The attribute belongs to the whole element: `f(@cfg(unix) a + b)` is
`f(#[cfg(unix)] (a + b))`. In a pattern, an attribute goes before a field
of a struct pattern, not before its `..`, which Rust refuses:
`let Config { @cfg(unix) fd, .. } = config`.

The arguments of an attribute may run over several lines, with comments
between them:

```
@!warn(
  missing_docs,
  // Too noisy in generated code.
  unreachable_pub,
)
```

### Tests

```
test "taking too much fails"
  let mut shop = Inventory.new("t")
  assert(shop.take("pear", 2).is_err())
```

All `test` blocks of a module are collected, in order, into a child module
`rim_tests` after its other items, under `#[cfg(test)]`, which imports
everything from its parent: `use super::*`, under
`#[allow(unused_imports)]`. `rim test` runs them. A test belongs to a
module outside any function: one in a function's body, or in a module
written in one, is an error, because Rust would not run it. The attributes and doc comments above a `test` go on its
function, before `#[test]`: `@should_panic`, `@ignore`. A path in a test
means what it means in the module the test is written in: in a test of
`m1`, `super.LIMIT` is the `LIMIT` of the parent of `m1`, which Rust
writes `super::super::LIMIT`.

A test is named by a string with no `f`, `b` or `c` before it, raw or
not. Each test is a function named after what its string says: `test "taking
too much fails"` is `fn taking_too_much_fails`, which is the name `rim
test` prints and filters on. Its letters are lowercased and its digits 0
to 9 kept; each run of other characters is one `_`, and none is left at
either end. A name that would be empty, start with a digit or be a word
Rust reserves starts with `test_`: `test "2 + 2"` is `fn test_2_2`. When
that name is also the name of something the module defines, declares or
imports by name, or of a function of Rust's prelude (`drop`, `size_of`,
`size_of_val`, `align_of`, `align_of_val`), `_test` is added, because a
function of the test module with that name would hide it from the test:
`test "take"` in a module with a function `take` is `fn take_test`, and
the test can call `take`. The `main` of a single-file program (section
12) is one of the names of the file's module: `test "main"` there is
`fn main_test`, and the test can call `main`. Then a `_` is added for as
long as the name is the module's or an earlier test's: a name that two
tests share gets a `_` on the second, and another on the third.

## 7. Statements and expressions

Unchanged from Rust: `let`, `let mut`, `let ... else`, `if let`, `while let`,
`for ... in`, `loop`, `while`, `match`, `return`, `break`, `continue`, `?`,
`.await`, `&x`, `&mut x`, `&raw const x`, `&raw mut x`, `*x`, `as`, ranges,
arithmetic, comparison and bit operators, struct literals
`S { a, b: 1, ..base }`, tuples and arrays.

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
| `(Vec[u8] as Default)::default()` | `<Vec<u8> as Default>::default()` |
| `([u8])::len(bytes)` | `<[u8]>::len(bytes)` |
| `match never {}` | same: a `match` with no arms |
| `matches(x, Pattern if guard)` | `matches!(x, Pattern if guard)` |

`not` binds looser than comparison and tighter than `and`: `not a < b` is
`!(a < b)`.

A statement that starts with `const` declares a constant unless `const` ends
its line: `(const size_of[T]())` is a `const` block as a statement.

Rust's `&&` and `||` between two operands are errors that say `and` and
`or`. `a & &b`, with a space, is `&` and a reference, and `&&x` is a
reference to a reference, as in Rust.

A path can start at a type in parentheses. `(T as Trait)` names `T` seen as
the trait, and `(T)` alone is for a type that is not a name, such as a slice.
After the parentheses `::` is always a path, and `.` is too when `T` is a
single type name. What is in the parentheses is read as an expression, so it
is limited to types that read the same both ways: names with their generic
arguments, slices, arrays, tuples and references without a lifetime.

Braces after a path are a struct literal when they hold fields: `{}`,
`{ name: ...`, `{ name, ...`, `{ name }` or `{ ..base }`. The spelling of
the path does not matter, so a type from C is built like any other:
`libc.timeval { tv_sec: 0, tv_usec: 0 }`.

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

### Trailing closures

A closure written after a call, on the same line, is the call's last
argument. The parentheses then close before the block opens, not after it.

```
app.get("/users/:id") req =>
  let id = req.param("id")?.parse[u64]()?
  db.find(id)

let handle = thread.spawn move () =>
  let report = build()
  send(report)

items.iter().for_each x => println("{x}")
let sum = fold(0, 1) (a, b) => a + b
```

These are `app.get("/users/:id", req => ...)`, `thread.spawn(move () => ...)`,
`items.iter().for_each(x => ...)` and `fold(0, 1, (a, b) => ...)`.

- After a call's closing `)`, the closure is `x => ...`, `_ => ...`,
  `(a, b) => ...`, `() => ...`, or any of these after `move`.
- After a function's name with no parentheses, the closure starts with a
  parameter name, `_` or `move`: `for_each x => ...`,
  `spawn move () => ...`. A `(` straight after a name always opens the
  arguments, so a closure with a parameter list needs the call's own
  parentheses first: `run() () => 5`.
- The closure starts on the line the call ends on.
- The body goes as far as any closure's would, so a trailing closure ends
  its statement, or the argument, the brackets or the branch it is in:
  `twice(1, x => twice(x) y => y + 1)`. The body is an indented block, or
  an expression that stays on the line. To go on after the call (a method
  chain, `?`, an operator), pass the closure in parentheses as usual.
- It cannot be used in the head of `if`, `while`, `for` or `match`, where
  its block could not be told from the body. Inside parentheses there it is
  fine.
- A call takes one trailing closure.

### Closure shorthand

A call argument that starts with `.` is a closure of one parameter, and the
dot is that parameter.

```
users.sort_by_key(.name.len())                 // |it| it.name.len()
let names = users.iter().map(.name.clone())
let adults = users.iter().filter(.age >= 18 and .active)
let firsts = pairs.iter().map(.0)
```

- The shorthand is the whole argument, and the argument starts with the
  dot. `filter(not .done)` is an error; write `u => not u.done`.
- Every later `.` in the argument that stands where a value is expected is
  the same parameter: `.age >= 18 and .active`.
- An argument of a call inside it that itself starts with `.` is a closure
  of its own: in `.tags.iter().filter(.len() > 1).count()` the inner dot is
  a tag.
- The value that `matches` tests is no argument in this sense, since a
  closure matches no pattern: in `.done and matches(.kind, Kind.Task)` both
  dots are the parameter, and outside a shorthand `matches(.kind, ...)` is
  an error.
- The parameter is named with the first of `it`, `it2`, `it3`, ... that is
  no word of the file, so it cannot capture a variable of yours. A word is
  a run of letters, digits and `_` anywhere in the file, in comments and
  strings too. A shorthand inside another takes the same name, which hides
  the outer one where only the inner one is meant.
- It is an ordinary closure in every other way. For more than one
  parameter, a pattern, or a block, write `x => ...`.

### Pipes

`value |> f(args)` calls `f` with the value as its first argument. Method
chains already read left to right; a pipe does the same for functions and
constructors.

```
let config = raw |> clean |> Config.load(env)?     // Config::load(clean(raw), env)?
let total = 0..n |> sum                            // sum(0..n)
let reply = user |> Some |> Json                   // Json(Some(user))

let report = orders
  |> group_by_customer
  |> summarize(Period.Month)
```

- The right side of `|>` is a function name or a call of one: `f`,
  `module.f(x)`, `Type.new`, `Some`, a method of a local value
  (`list.push`). It may be followed by `?` or `.await`, which apply to the
  call. Anything else is an error: to go on with the result, put the
  pipeline in parentheses, `(text |> parse).len()`.
- The value becomes the first argument, and nothing else is guessed:
  `x |> f(5)` is always `f(x, 5)`.
- The call may end with a trailing closure, its last argument:
  `jobs |> retry(3) n => n * 2` is `retry(jobs, 3, |n| n * 2)`. The body
  goes as far as any trailing closure's (Trailing closures), so the pipe
  ends with it, and a `?` after it is the body's.
- `|>` binds looser than every other operator, ranges included, and tighter
  than assignment. `a + 1 |> f` is `f(a + 1)`.
- A line that starts with `|>` continues the line above. So does a line
  that follows one ending in `|>`.
- The builtin macros cannot be targets, because their first argument is a
  format string. `dbg` is the exception: `value |> dbg`.

### Comprehensions

A comprehension builds a sequence from another one. It has two forms.

```
// Lazy: an iterator. In parentheses, or as the only argument of a call.
let total = (o.price * o.qty for o in &orders).sum[f64]()
let lens = HashSet.from_iter(w.len() for w in words)
let evens = (x for x in 1.. if x % 2 == 0)

// Eager: `vec(...)` builds the Vec there and then.
let names = vec(u.name.clone() for u in &users if u.age >= 18)
let numbers = vec(w.parse[i32]()? for w in words)
let pairs = vec((a, b) for a in 0..3 for b in "xy".chars() if a > 0)
```

| Rustim | Rust |
|---|---|
| `(e for p in it)` | `IntoIterator::into_iter(it).map(\|p\| e)` |
| `(e for p in it if c)` | `IntoIterator::into_iter(it).filter_map(\|p\| if c { Some(e) } else { None })` |
| `vec(e for p in it)` | `{ let iter = IntoIterator::into_iter(it); let mut out = Vec::with_capacity(iter.size_hint().0); for p in iter { out.push(e); } out }` |
| `vec(e for p in it if c)` | `{ let mut out = Vec::new(); for p in it { if c { out.push(e); } } out }` |

- **The lazy form** has one `for` and any number of `if` clauses. It is an
  iterator: nothing runs until it is consumed, and it can be chained,
  summed, or collected into any collection.
- **The eager form** is a loop, not a closure. So `?`, `.await` and `return`
  inside it belong to the enclosing function, which a chain of iterator
  adapters cannot offer. It may have several `for` clauses, nested left to
  right as in Python, each with its own `if` clauses.
- The iterable is consumed, exactly as by a `for` loop: iterate over `&xs`
  to keep `xs`. It is also turned into an iterator the way `for` does it,
  with `IntoIterator::into_iter(it)`. That is `it.into_iter()`, spelled so
  that a linter has nothing to say when `it` is a reference or already an
  iterator.
- A lazy comprehension borrows the variables it mentions. To return one
  from a function, or to hand it to a thread, start it with `move`:
  `(move x * k for x in xs)`. In the eager form, which has no closure,
  `move` changes nothing.
- `if let` is a filter that also binds: `vec(n for o in options if let Some(n) = o)`.
- A comprehension may be spread over several lines inside its brackets.
  There, `for` and `if` after a complete expression are clauses and open no
  block, and so is a `for` that starts the line after an element ending in
  an indented block: `(loop`, its lines, then `for x in xs)`.
- Without parentheses a comprehension is the only argument of its call. To
  pass others, give it its own: `zip((x for x in xs), ys)`.
- Not allowed, with an error that says why: `?`, `.await` and `return` in
  the lazy form (use `vec(...)`), and `break` and `continue` out of it,
  with a label or without; a second `for` in the lazy form; `break` and
  `continue` without a label in either form, since the loop is not yours
  to leave. An eager form inside a lazy one is part of the lazy one.
- The first iterable is evaluated at once, where the comprehension stands,
  as in Python, so none of that applies to it: `(x * 2 for x in load()?)`
  is allowed, and a `break` there leaves a loop around the comprehension.
  Each later `for` and `if` runs inside the comprehension.
- With a single `for` and no `if`, the eager form reserves the Vec's
  capacity from the iterator's size hint, as `collect` would. Otherwise
  each `for` is a loop inside the one before it, and the `if` clauses after
  a `for` are an `if` in its loop, around all that follows.
- `if` clauses in a row are one condition, joined with `&&`: `if a if b` is
  `if a && b`, and a let chain when one of them is an `if let`.
- `out` and `iter` are named as the parameter of the closure shorthand is:
  the first of `out`, `out2`, ... and of `iter`, `iter2`, ... that is no
  word of the file. A comprehension inside another takes the same names,
  which its block hides.

There is no `[...]` or `{...}` form: `[` already means generics, indexing
and array literals. Other collections are built from the lazy form, as in
`HashMap.from_iter((k, v) for ...)`.

`vec` here is the builtin. A file that defines its own function called `vec`
gets the lazy form as that function's argument, as with any other call.

### Values and statements

Rust uses `;` to tell a block's value from a statement. Rustim has no `;`, so
the translator decides from where the block sits:

- The last expression of a block is its value when the block is the body of a
  function with a return type, a closure body, an `async` block, or part of a
  larger expression (the right side of `let`, an argument, an operand).
- Everywhere else the last expression is a statement: functions with no
  return type, loop bodies, `if` without `else`, and `if` or `match` used as a
  statement.

So this compiles even though `pop` returns a value:

```
fn trim(v: &mut Vec[u8])
  v.pop()
```

To discard a value in a position that expects one, write `_ = expr`.

A last line `()` closes a block: everything before it is a statement, and
the block has no value. That is how Rust's `{ ...; last; }` is written where
a value would otherwise be read. Nothing is written for the `()` itself, so
a block that ends by leaving, as with a macro that returns, is still a block
that never ends:

```
let port: u16 = match text.parse()
  Ok(n) -> n
  Err(e) ->
    bail!("bad port: {e}")
    ()
```

Statements under `@cfg` are a special case, because only one of them may be
left when the program is built. Where the last statements of a block are
blocks under `@cfg`, each of them is the block's value, as the last one is:

```
fn word_bits() -> u32
  @cfg(target_pointer_width = "64")
  do
    64

  @cfg(not(target_pointer_width = "64"))
  do
    32
```

A struct literal at the head of `if`, `while`, `match` or `for` is wrapped in
parentheses for you, wherever it stands there: in the body of a closure,
after `not`, or in the value of a `return` or `break` too.

After a path, `{}` is a struct literal in a head too, except where it ends
the head of a `match` and no arms follow: there it is the `match`'s own
block, with no arms. `match never {}` matches on `never`, and `match Marker
{}` with arms under it on a `Marker {}`. The head goes on as far as it can,
so `match never {} + 1` reads `never {} + 1` as the head: write
`(match never {}) + 1`.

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

A single lowercase name is a new binding, even where the file declares a
type, a constant or a static by that name: a unit struct `marker` is
matched as `marker {}`. A Capitalized or dotted name is a constant, variant
or struct.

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

A function with one of these names that is defined in the file (in an
`extern` block too), imported by name, or bound as a local variable takes
priority (`matches` is the one exception and is always the macro). A
function declared, or imported, inside a block takes priority in that
block, which is where Rust sees it. Glob imports do not take priority.

### Format strings

In the formatting macros above and in `f"..."` strings, any expression may go
inside the braces:

```
println("{user.name} has {items.len() + 1:>5} items")
let label = f"{name}-{n * 2}"          // format!("{name}-{}", n * 2)
```

Plain names stay inline (`{name}`, `{name:?}`), anything else is moved out to
a positional argument. Explicit arguments (`"{} {}", a, b`) still work and
can be mixed with interpolation, and digits alone in braces are the place of
one, as in Rust: `"{1} {0}", a, b`. An `f"..."` string has no explicit
arguments, and there digits are code: `f"{0}"` is `format!("{}", 0)`. `{{`
and `}}` are literal braces, and an escape is one character, braces and
all: `"\u{1F600} {n}"` holds one placeholder.

The code inside the braces is ordinary code on one line, and may contain
string and character literals of its own: `"{lookup("key")} items"`. This
holds for `f"..."` strings and for the format string of a formatting builtin,
in the braces of another format string too: `f"{f"{x:?}"}"`. (The Rust
spelling with escaped quotes, `{lookup(\"key\")}`, is also accepted.)

The format string of a formatting builtin is a string literal, as in Rust.
An `f"..."` string there is an error, since the format string fills its
braces already, and so is any other value, which goes after the string:
`println("{}", label)`.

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

A macro that stands for a type takes its tokens in braces, since they are
not an expression: `Punctuated[Expr, Token! { , }]`.

A macro call can also stand where an item is expected, among the members of
an `impl` or a `trait` included:

```
impl Wrapper
  forward! { fn len(&self) -> usize; }

  fn first(self) -> u8 = self.inner[0]
```

## 10. Raw Rust

A `rust` block passes its contents to the output unchanged. It works at the
top level, among the members of a type, an `impl` or a `trait`, and inside
function bodies. Among a type's members it goes to the type's `impl`, as
they do.

```
rust
  impl !Send for Handle {}

  fn old_style<'a>(s: &'a str) -> &'a str { s }
```

A line that holds only `rust`, maybe with comments after it, opens a block
of the lines indented deeper than it. With no deeper line after it, it is
the name `rust`. A deeper line opens the block even where it would continue
the name (section 2): `rust` with `.len()` on a deeper line below it is a
block of Rust.

Text inside string literals in a `rust` block is kept exactly, relative to the
block's left edge, where its least indented line outside a string starts.
Each line of a string that runs over several lines loses the spaces left of
that edge and keeps the rest: a line that starts to the left of the block
loses the spaces it has, and one that holds only spaces, or nothing, is kept
too. The same goes for a macro body written as an indented block.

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
| `rim run [--release] [--bin <name> \| --example <name>] [--features <list>] [-- args]` | build and run; also `--all-features`, `--no-default-features`, `--profile`, `--target` |
| `rim run <file.rim> [-- args]` | run a single-file program |
| `rim build [--release] [cargo options]` | build; cargo's options such as `--features x`, `--example demo` or `--all-targets` are taken as `cargo build` takes them |
| `rim check [cargo options]` | report errors without producing a binary |
| `rim test [testname] [-- args]` | run `test` blocks and any other Rust tests, as `cargo test` does: a test name runs only the tests whose name contains it, cargo's options such as `--release` or `--lib` go before `--`, and the test runner's after it. In place of a name, `file.rim` runs the tests written in a file, and `file.rim:LINE` the one written over that line, in the file's package |
| `rim bench [-- args]` | run the benchmarks |
| `rim clippy [cargo options] [-- args]` | lint, with Rustim's own lints and then Clippy: `rim clippy --all-targets -- -D warnings` |
| `rim doc [--open] [--no-deps]` | build the documentation |
| `rim cargo <command> [args]` | run any other cargo command on the project |
| `rim publish [args]` | publish the package as plain Rust |
| `rim fmt [--check] [files or directories]` | format `.rim` files |
| `rim emit <file> [--raw] [--script]` | print the Rust generated for one file |
| `rim explain <code>` | say more about an error: `rim explain RIM0007` |
| `rim lsp` | run the language server for editors |
| `rim eject <dir>` | write the project out as formatted, standalone Rust |
| `rim import <file.rs>` | write a Rust file as Rustim, next to it |
| `rim import <dir> --out <new dir>` | write a Rust package or workspace as a Rustim one |

Every command that works on a project takes `--path <dir>` to work on one
in another directory.

`rim build` writes a shadow copy of the project to `target/rim/` and runs
cargo there. In the copy every `.rim` file in `src`, `tests`, `examples` and
`benches` is translated, as is `build.rim`. Rust files in those directories
are copied, and everything else in the package (data files, a README) is
linked, so `include_str!("../data/words.txt")` and build scripts find what
they expect. A `.rim` file that the code reads as text, by a literal path
in `include_str!` or `include_bytes!`, is copied as well as translated. A package inside `tests` or `examples` (a fixture that the tests
build) is linked as it is. `Cargo.lock` is kept in the project directory.

### Editions

A package says which edition of Rustim it is written in, in its manifest:

```toml
[package.metadata.rustim]
edition = "1"
```

`rim new` writes this. A package that does not say is of edition 1. If the
syntax ever changes in a way that would change what an existing program
means, the change comes with a new edition, and packages of the old one are
read as before. A `rim` that meets an edition it does not know stops with an
error and compiles nothing. The key is Rustim's alone: `rim eject` and
`rim publish` leave it out of the Rust they write.

### Other cargo commands

`rim cargo` runs any cargo command on that copy: `rim cargo tree`,
`rim cargo update`, `rim cargo add serde --features derive`. Three kinds
get more than that:

- A command that compiles (`build`, `check`, `clippy`, `doc`, `rustc`,
  `rustdoc`) reports what rustc says the way `rim build` does.
- `add` and `remove` change the copy's manifest. The dependencies and
  features they changed are then written to the project's own `Cargo.toml`,
  with a `--path` as it is from there.
- `package` and `publish` work on formatted Rust, as `rim publish` does.

`rim publish` writes the package out as `rim eject` would, to
`target/rim-publish/`, and runs `cargo publish` there with the arguments it
was given (`--dry-run`, `--registry`). What is published is plain Rust:
using the crate takes no Rustim, and its `.rim` files are not in it.

### Single-file programs

`rim run hello.rim` runs one file with no `Cargo.toml` around it. In such a
file the statements at the top level are the program:

```
use std.env

fn double(n: i32) -> i32 = n * 2

let who = env.args().nth(1).unwrap_or("world".to_string())
println("hello, {who}")
let n = "21".parse[i32]()?
println("{double(n)}")
```

- Items (`use`, `fn`, `struct`, ...) may stand anywhere among the
  statements. They come first in the Rust, in the order written, then the
  module of the tests (section 6), then `fn main`. The statements, in
  order, become the body of `main`, and the comments above them, among
  them and in them go with them. A comment after a statement and above an
  item is the item's, unless it is indented as deep as a block that the
  statement ends with.
- `?` works at the top level: `main` returns
  `Result<(), Box<dyn std::error::Error>>`, so an error ends the program
  with a message and a failing exit code. `Ok(())` ends the body, unless
  the last statement, with no attribute on it, never ends:
  - a `return`;
  - a call of the builtin `panic`, `todo`, `unimplemented` or
    `unreachable` (section 9);
  - a call of `std.process.exit` or `std.process.abort`, or of
    `process.exit` or `process.abort` where the file imports `std.process`
    under its own name and no local is named `process`;
  - a call of a function defined at the top of the file that returns `!`,
    with generic arguments or without;
  - a `loop` with no `break` in it.

  Parentheses around the statement change nothing, and a pipe into one of
  these functions is a call of it: `code |> std.process.exit`.
- A bare `return` among the statements, outside closures, `async` blocks
  and items, is `return Ok(())`. One with a value returns it:
  `return Err("no input".into())`.
- A file that has top-level statements cannot also define `fn main`. A file
  with only items and a `fn main` runs unchanged.
- Only the standard library is available. A program that needs other crates
  is a project.
- The build is kept in a cache directory (`$RIM_CACHE_DIR`, else
  `$XDG_CACHE_HOME/rim`, else `~/.cache/rim`), so a second run starts fast.

Top-level statements are accepted only this way. In a project, a file holds
items.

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
still formatted, but comments other than doc comments are lost. A file whose
strings rustfmt would change (it does inside a macro called with braces) is
written as it was generated.

### Importing Rust

`rim import` goes the other way: it reads Rust and writes Rustim.

```
rim import src/shapes.rs                 # writes src/shapes.rim, keeps the .rs
rim import ../geometry --out geometry    # a copy of the package, in Rustim
```

For a package or a workspace, `--out` names a directory that does not exist
yet, outside the package. For a single file, a `.rim` file that is already
there is not written over. The whole project is copied there and the Rust sources of every package
(`src`, `tests`, `examples`, `benches`, `build.rs`) are replaced by `.rim`
files. A target that the manifest puts elsewhere, such as `lib.rs` at the
root of the package, stays Rust, and the report says so. The original is
not touched. Comments and doc comments keep their
places, and the result is formatted as `rim fmt` would.

**The import is checked, item by item.** Before anything is written, each
function, type, impl and method is translated back to Rust and compared with
the Rust it came from. Items inside a module written in the same file are
checked one by one too, at any depth. The comparison is on tokens and allows only what
cannot change a program: redundant parentheses, trailing commas outside
macro calls, braces around a single expression, the `;` after a statement
whose value is not used, spaces at the end of a line of a doc comment outside
macro calls (but not two or more, a line break in Markdown), and one
spelling of the same thing for another
(`S { a }` for `S { a: a }`, `Vec::<u8>` for `Vec<u8>` in a type, a string
that continues with `\` on one line or on two). What does
not come back the same, or has no Rustim spelling, stays as Rust in a `rust`
block, in its place:

```
impl Tally
  pub fn total(self) -> usize = self.counts.values().sum()

  rust
    pub fn swap(&mut self, other: &mut Tally) {
        #![allow(clippy::swap_with_temporary)]
        ::std::mem::swap(self, other);
    }
```

The `;` after the last expression of a block is compared exactly wherever
the block's value is used, since it decides between that value and `()`.
The tokens inside a macro call are compared exactly too, a last comma
included, unless the macro is one of the standard ones that take
expressions.

So an imported file is the same program as the original, whatever the
importer does not know about. `rim import` reports each piece it kept as
Rust, with its line in the original and the reason:

```
imported src/lib.rim
  line 61: kept as Rust: an inner attribute inside an item
3 file(s), 22 item(s): 21 written as Rustim, 1 kept in `rust` blocks, 0 file(s) left as Rust
```

A file that cannot be imported at all (it does not parse, or an attribute at
its top has no Rustim spelling) is left as a `.rs` file, which builds as
before.

The importer writes the code that was there, in Rustim spelling. It uses
the sugar that is a pure respelling (`T?`, `T ! E`, receivers, `and`/`or`/
`not`, `f"..."`, one-line functions) and does not restructure: loops stay
loops, and no pipes, comprehensions or trailing closures are introduced.

### Formatting

`rim fmt` rewrites files in place; `rim fmt --check` changes nothing and fails
if a file is not formatted, naming the first line it would change. The
formatter:

- indents with two spaces per level;
- normalizes spacing inside a line (`a+b` becomes `a + b`, `f( x )` becomes
  `f(x)`);
- removes trailing whitespace and collapses runs of blank lines;
- puts in and takes out blank lines by the rules below;
- keeps your line breaks, and the alignment of a multi-line `where` clause;
- breaks a line that is wider than 100 columns:
  - a method chain before each call's dot, a pipeline before each `|>`, and
    a condition before each `or` or `and`;
  - arithmetic and comparisons after the operator, which may end a line;
  - otherwise a bracketed list, one element per line, with a comprehension's
    `for` and `if` clauses on lines of their own;
- indents a line that continues the head of a block (a long `if` condition)
  two levels, so that it stands clear of the block's body.

A line with a comment at its end, and a line whose only long part is a
string, are left as they are.

Rust closes a block with a `}` on a line of its own, and Rustim does not, so
a blank line shows where a block of several lines ends. The rules follow
those of the languages Rustim draws on: Rust's style guide and rustfmt,
PEP 8, RuboCop, ktlint and the Elixir style guide.

1. A blank line goes around an item of several lines, and around one with
   docs or annotations. Items of one line (`use`, `const`, `fn f() = x`)
   may stay together. A blank line goes after the last `use`, and between
   a type's fields and what follows them. Fields and variants stay as they
   are written.
2. A blank line goes after a statement or match arm of several lines that
   another one follows in its block.
3. No blank line goes between docs or annotations and what they are on.
4. No blank line goes at the start of a block, or before `else`.

A comment directly above a line goes with it: a blank line that the line
needs goes above the comment. Any other blank line you write stays, one at
most. Here the loop ends at the blank line:

```
fn total(xs: &[i32]) -> i32
  let mut sum = 0
  for x in xs
    sum += x

  sum
```

Without it, `rim fmt --check` says `would reformat src/lib.rim:5: a blank
line goes after a statement of several lines`.

The formatter never touches the inside of string literals, `rust` blocks,
raw macro bodies or attribute arguments. Before writing a file it checks that the
result has exactly the same tokens and comments as the original, and that
a line it wrapped leaves the file translating to the same Rust, so
formatting cannot change what a program means.

### Lints

`rim clippy` runs Rustim's own lints before Clippy's, and `rim lsp` reports
them as you type. There is one:

- `dense_body`: a function or test whose body runs more than 20 lines with
  no blank line in it. PEP 8 asks for blank lines "to indicate logical
  sections", and a body that long has more than one. It has no automatic
  fix: where the steps of a body begin is the author's to say.

A lint warns unless its package says otherwise, in its manifest:

```toml
[package.metadata.rustim.lints]
dense_body = "allow"
```

The levels are `"allow"`, `"warn"` and `"deny"`, which makes `rim clippy`
fail.

### Editor support

`rim lsp` is a language server for any editor that speaks the Language Server
Protocol. It reports syntax errors and Rustim's own lints as you type and
rustc's errors and warnings when a file is opened or saved, formats, and
gives the outline of a file.

Hover, go to definition, find references and completion need type
information, which Rustim leaves to Rust. For those the server runs
rust-analyzer on the generated Rust and translates positions both ways: a
name in a `.rim` file is looked up as the same name in the output, and an
answer that points into generated Rust is turned back into a place in the
`.rim` file it came from. Answers that point outside the project (the
standard library, a dependency) open the Rust source. Completion works on a
line that is still being typed. Without rust-analyzer installed everything
else still works.

The same translation gives:

- **Rename.** rust-analyzer renames in the generated Rust, and each name it
  would change is changed where it was written, in every `.rim` and `.rs`
  file of the project.
- **Signature help**: the signature of the function whose arguments the
  cursor is in, in Rustim spelling.
- **Hints** for the types that were not written (`let all: Vec[Shape]`) and
  for the names of parameters at a call. A hint is shown only at a place
  that was written in the `.rim` file: generated code gets none.
- **Import this name**: for a name that is not in scope, a fix that adds
  the `use` line after the other imports of the module.

When a `Cargo.toml` of the project changes, rust-analyzer is started again
on a fresh copy of the project, so a new dependency is known without
restarting the editor. The editor has to say that the file changed
(`workspace/didChangeWatchedFiles`); the server asks it to.

`editors/vscode` is a VS Code extension with syntax highlighting, comment
toggling, indentation rules and the client for the language server. The
TextMate grammar works in other editors that read that format.

`editors/tree-sitter-rustim` is a tree-sitter grammar, for Neovim, Helix and
Zed: highlighting, folding, and Rust highlighting inside a `rust` block. It
is a second parser of the language, and a test keeps it in step with the
first: every `.rim` file of the repository must parse with it. Like Rustim's
own parser it reads `Vec[u8].new()` and `items[0]` as one shape, and the
highlighting goes by the spelling of a name. `editors/README.md` has the
setup for each editor.

### Errors

Syntax errors are reported by `rim` itself, each with a code:

```
error[RIM0007]: this line continues the one above, which is inside a deeper block
  --> src/main.rim:5:3
   |
 5 |   .to_string()
   |   ^^^^^^^^^^^^
   = help: to continue the whole expression, wrap it in parentheses or name it with `let` first
   = note: `rim explain RIM0007` says more about this kind of error
```

A code is for a kind of mistake, and `rim explain` prints a page about it,
with the mistake and its correction. [Appendix B](#appendix-b-error-codes)
lists the codes. For a code of rustc's, `rim explain E0382` shows rustc's
own explanation, which is written in Rust.

Everything else comes from rustc,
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

Clippy's lints are reported the same way by `rim clippy`. A lint should be
about something the author wrote, so generated code is written with that in
mind: a comprehension calls `into_iter` in a spelling that Clippy does not
question.

A program that panics names a line of Rust. `rim run`, `rim test` and
`rim bench` rewrite it as the line of the `.rim` file, in the message and in
a backtrace:

```
thread 'main' panicked at src/main.rim:7:3:
index out of bounds: the len is 3 but the index is 7
```

This too is a rewriting of text, of what the program writes to standard
error (and, for tests, of what the test runner prints). A position in a
generated file is recognised by the file's name, written with `/` or, as on
Windows, with `\`, followed by `:line:column`. A backtrace built with MSVC
names a line and no column; such a `:line` becomes the line of the `.rim`
file that the first code on that line of Rust comes from.

## 13. Limits

Not built yet:

- Rewording all of rustc's advice where Rust and Rustim differ in more than
  spelling. The common notes about semicolons are reworded; others may still
  be in rustc's words. Documentation shown in a hover, with its examples, is
  the author's and stays as written.
- Code actions in the language server other than "import this name".
  rust-analyzer's edits are edits to the generated Rust, and only renames
  and that one fix are translated back.

Constructs with no Rustim spelling. Use a `rust` block or a `.rs` file:

- an inner attribute inside an item other than a module
  (`fn f() { #![allow(unused)] }`); write it above the item instead
- nightly-only syntax such as negative impls (`impl !Send`) and `auto trait`
- attributes or `pub` on an `impl` nested in a type body (write a top-level
  `impl Trait for Type` instead)

Limits that are meant:

- Nesting. An expression, a type or a pattern may be nested 100 levels
  deep, and one chain of operators or calls may have 800 links. Past that
  the program is rejected with `RIM0019`, where a deeper one would overflow
  the stack of the compiler. Code written by hand does not come near it.
- Format strings in braces. A format string may stand in the braces of
  another 16 deep. A deeper one is read as an ordinary string, which ends
  at its first quote.

Known rough edges:

- Call arguments are still separated by commas, so an argument that follows
  a block-valued one starts its line with `,`. A closure that is the last
  argument can be written after the call instead (trailing closures).
- In a match guard, `(cond) -> body` always ends the guard. A closure with a
  return type cannot be written directly inside a guard.
- A comment in the middle of an expression moves to the end of its
  statement in the generated Rust.
- The formatter wraps lines wider than 100 columns, and otherwise keeps
  line breaks as written: it never joins lines. It adds no tokens, so a line
  that could only be shortened by naming a part of it with `let` is left
  long, as is a line with a comment at its end.
- `None` is always read as a value, and `matches` always as the macro.
- Names from other files are classified by spelling. An imported type with a
  lowercase name needs `::` where the spelling misleads.
- Rust's `<...>` generics, `::<...>` turbofish and `'a` lifetimes are not
  accepted in `.rim` code outside raw blocks and raw macro bodies.

## Appendix A: Grammar

This is the grammar that the parser in `crates/rustim/src/parser` reads,
written out. The sections above say what each construct means and give
the rules that a grammar cannot: what a name stands for (section 3), when
`[...]` is an index and when it holds generic arguments (section 5), and
when a line continues the one before it (section 2).

### A.1 Notation

| Written | Means |
|---|---|
| `name = ... ;` | a rule |
| `"fn"` | the text as it is written |
| `NAME` | a token made by the lexer (A.2) |
| `a \| b` | `a` or `b` |
| `[ a ]` | `a` or nothing |
| `{ a }` | `a` any number of times, also none |
| `{ a // "," }` | any number of `a` with `,` between them; a last `,` may follow |
| `( a )` | grouping |

### A.2 Tokens

| Token | What it is |
|---|---|
| `NEWLINE` | the end of a statement: the end of a line that is not continued (section 2) |
| `INDENT` | the start of a line indented more than the line that opens the block |
| `DEDENT` | the end of a block: the start of a line indented less than the block |
| `IDENT` | a name: a letter or `_`, then letters, digits and `_`. `r#name` is the name `name` even where it is a keyword |
| `INTEGER` | `42`, `1_000`, `0xff`, `0o17`, `0b1010`, with an optional suffix such as `u8` or `usize` |
| `FLOAT` | `1.5`, `1e9`, `2.5e-3`, with an optional `f32` or `f64` |
| `CHAR` | `'a'`, `'\n'`, `'\u{1F600}'`, `b'a'` |
| `STRING` | `"text"`, `f"text"`, `b"text"`, `c"text"`, and the raw forms `r"text"` and `r#"text"#`. It may run over several lines |
| `TOKENS` | any tokens, with their brackets balanced, passed on to Rust as they are written |
| `RAW` | the lines indented under a `rust` header or a macro call, passed on to Rust as they are written |

Inside brackets there are no `NEWLINE`, `INDENT` or `DEDENT` tokens, except
around a block that an expression opens there. `// ...` and `/* ... */` are
comments and may stand between any two tokens; `/* */` comments nest.
`/// ...` and `//! ...` are doc comments, which are attributes: `///` belongs
to what follows it and `//!` to what it is in.

Wherever a path is written with `.`, it may be written with `::`, which
says that the name after it is part of a path and not a field:

```ebnf
dot = "." | "::" ;
```

### A.3 Files and blocks

```ebnf
source_file = { line } ;
line        = { attribute [ NEWLINE ] } statement NEWLINE ;
block       = INDENT line { line } DEDENT ;
statement   = item | let_declaration | expression ;

attribute      = ( "@" | "@!" ) ( attribute_path [ "(" TOKENS ")" | "=" expression ] | "unsafe" "(" TOKENS ")" ) ;
attribute_path = [ "::" ] IDENT { "." IDENT } ;
```

At the top of a file a statement is an item, except in a single-file
program (section 12). In a block, a statement is not a `test_item`
(section 6). `@!` is an attribute of what it is in.

### A.4 Items

```ebnf
item = function_item | struct_item | enum_item | union_item | trait_item | impl_item
     | mod_item | use_declaration | const_item | static_item | type_item
     | foreign_mod_item | extern_crate_declaration | test_item | raw_block
     | macro_definition ;

visibility_modifier = "pub" [ "(" ( "crate" | "super" | "self" | "in" path ) ")" ] ;
path                = ( IDENT | "self" | "super" | "crate" ) { dot IDENT } ;
function_modifiers  = function_modifier { function_modifier } ;
function_modifier   = "async" | "const" | "unsafe" | "safe" | extern_modifier ;
extern_modifier     = "extern" [ STRING ] ;

function_item = [ visibility_modifier ] [ function_modifiers ] "fn" ( IDENT | operator_name )
                [ type_parameters ] parameters [ "->" type ] [ where_clause ]
                [ "=" expression | block ] ;
operator_name = "+" | "-" | "*" | "/" | "%" | "&" | "|" | "^" | "<<" | ">>"
              | "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|=" | "^=" | "<<=" | ">>="
              | "==" | "not" | "[" "]" ;

parameters         = "(" { { attribute } any_parameter // "," } ")" ;
any_parameter      = self_parameter | parameter | variadic_parameter ;
self_parameter     = "&" lifetime_name [ "mut" ] "self"
                   | [ "own" ] [ "mut" ] "self" [ ":" type ] ;
parameter          = pattern ":" type ;
variadic_parameter = "..." ;

type_parameters = "[" { { attribute } ( type_parameter | const_parameter ) // "," } "]" ;
type_parameter  = IDENT [ ":" bounds ] [ "=" type ] ;
const_parameter = "const" IDENT ":" type [ "=" ( literal | negative_literal | IDENT ) ] ;

where_clause    = "where" where_predicate { "," where_predicate } ;
where_predicate = type ":" bounds ;
bounds          = bound { "+" bound } ;
bound           = bound_type | maybe_bound | use_bound ;
maybe_bound     = "?" type_no_bounds ;
use_bound       = "use" "[" { type_argument // "," } "]" ;

struct_item = [ visibility_modifier ] "struct" IDENT [ type_parameters ] [ tuple_fields ]
              [ where_clause ] [ "{" "}" | type_body ] ;
union_item  = [ visibility_modifier ] "union" IDENT [ type_parameters ] [ where_clause ] [ type_body ] ;
enum_item   = [ visibility_modifier ] "enum" IDENT [ type_parameters ] [ where_clause ] [ type_body ] ;

tuple_fields      = "(" { { attribute } [ visibility_modifier ] type // "," } ")" ;
type_body         = INDENT type_line { type_line } DEDENT ;
type_line         = { attribute [ NEWLINE ] } type_member NEWLINE ;
type_member       = field_declaration | enum_variant | item | macro_invocation ;
field_declaration = [ visibility_modifier ] IDENT ":" type ;
enum_variant      = IDENT [ tuple_fields | variant_fields ] [ "=" expression ] ;
variant_fields    = "{" { { attribute } field_declaration // "," } "}" ;

trait_item = [ visibility_modifier ] [ function_modifiers ] "trait" IDENT [ type_parameters ]
             [ ":" bounds ] [ "for" type ] [ where_clause ] [ block ] ;
impl_item  = [ function_modifiers ] "impl" [ type_parameters ] type [ "for" type ]
             [ where_clause ] [ block ] ;
mod_item   = [ visibility_modifier ] "mod" IDENT [ block ] ;

use_declaration = [ visibility_modifier ] "use" use_tree ;
use_tree        = use_path | use_list | use_wildcard ;
use_path        = [ "::" ] ( IDENT | "self" | "super" | "crate" ) { dot ( IDENT | "self" | "super" ) }
                  [ dot ( use_list | use_wildcard ) | "as" ( IDENT | "_" ) ] ;
use_list        = "{" { use_tree // "," } "}" ;
use_wildcard    = "*" ;

const_item  = [ visibility_modifier ] "const" ( IDENT | "_" ) ":" type [ "=" expression ] ;
static_item = [ visibility_modifier ] [ function_modifiers ] "static" [ "mut" ] IDENT ":" type
              [ "=" expression ] ;
type_item   = [ visibility_modifier ] "type" IDENT [ type_parameters ] [ ":" bounds ]
              [ where_clause ] [ "=" type ] [ where_clause ] ;

foreign_mod_item         = [ "unsafe" ] extern_modifier block ;
extern_crate_declaration = [ visibility_modifier ] "extern" "crate" ( IDENT | "self" )
                           [ "as" ( IDENT | "_" ) ] ;
test_item                = "test" STRING block ;
```

The `STRING` of a `test_item` has no `f`, `b` or `c` before it.

In a type body the fields or variants come first, then the functions (with
any macro calls and `rust` blocks, which go into the type's `impl` as
they are), then the nested `impl` items. A type parameter whose name is in lowercase is a
lifetime. An item without a body is a declaration: a function of a trait
or of an `extern` block, a module in a file of its own, a unit struct.

### A.5 Types

```ebnf
type        = type_no_bounds | result_type | dyn_type | impl_type ;
result_type = type "!" type ;
dyn_type    = "dyn" bounds ;
impl_type   = "impl" bounds ;

type_no_bounds = bound_type | optional_type ;
bound_type     = IDENT | self_type | scoped_type | generic_type | function_trait_type
               | reference_type | pointer_type | array_type | tuple_type
               | function_type | higher_ranked_type | qualified_type | macro_type
               | never_type | inferred_type | lifetime ;

self_type     = "Self" ;
never_type    = "!" ;
inferred_type = "_" ;
lifetime      = "static" | "'_" ;
lifetime_name = IDENT ;

scoped_type    = [ bound_type | "crate" | "super" | "self" ] dot IDENT ;
generic_type   = bound_type type_arguments ;
type_arguments = "[" type_argument { "," type_argument } [ "," ] "]" ;
type_argument  = type | type_binding | literal | negative_literal | const_argument ;
const_argument = "{" expression "}" ;
type_binding   = IDENT [ type_arguments ] ( "=" ( type | literal ) | ":" bounds ) ;

function_trait_type = bound_type "(" { type // "," } ")" [ "->" type_no_bounds ] ;
optional_type       = ( type_no_bounds | dyn_type | impl_type ) "?" ;
reference_type      = "&" [ lifetime | lifetime_name ] [ "mut" ] ( type_no_bounds | dyn_type | impl_type ) ;
pointer_type        = "*" ( "const" | "mut" ) ( type_no_bounds | dyn_type | impl_type ) ;
array_type          = "[" type [ ";" expression ] "]" ;
tuple_type          = "(" { type // "," } ")" ;
function_type       = [ "unsafe" ] [ extern_modifier ] "fn"
                      "(" { { attribute } ( parameter | variadic_parameter | type ) // "," } ")"
                      [ "->" type_no_bounds ] ;
higher_ranked_type  = "for" type_parameters type_no_bounds ;
qualified_type      = "(" type "as" type ")" dot IDENT ;
macro_type          = bound_type "!" "{" TOKENS "}" ;
```

`?` applies to everything on its left, `&` included, so `&T?` is an
optional reference, and `T ! E` binds loosest (section 4). The `(` of a function trait (`Fn(A) -> B`) and the
`[` of generic arguments touch the name before them.

### A.6 Patterns

```ebnf
pattern = IDENT | "Self" | "_" | rest_pattern | literal | negative_literal | pattern_path
        | tuple_pattern | tuple_struct_pattern | struct_pattern | slice_pattern
        | reference_pattern | binding_pattern | captured_pattern | range_pattern
        | or_pattern ;

pattern_path = ( IDENT | "Self" | "self" | "crate" | "super" ) dot IDENT { dot IDENT }
             | "::" IDENT { dot IDENT } ;
rest_pattern     = ".." ;
negative_literal = "-" ( INTEGER | FLOAT ) ;

tuple_pattern        = "(" { pattern // "," } ")" ;
tuple_struct_pattern = ( IDENT | pattern_path | "Self" ) "(" { pattern // "," } ")" ;
struct_pattern       = ( IDENT | pattern_path | "Self" )
                       "{" { ( { attribute } field_pattern | rest_pattern ) // "," } "}" ;
field_pattern        = [ "ref" ] [ "mut" ] IDENT [ ":" pattern ] | INTEGER ":" pattern ;
slice_pattern        = "[" { pattern // "," } "]" ;
reference_pattern    = "&" [ "mut" ] pattern ;
binding_pattern      = ( "ref" [ "mut" ] | "mut" ) IDENT ;
captured_pattern     = ( IDENT | binding_pattern ) "@" pattern ;
range_pattern        = range_bound ( ".." [ range_bound ] | "..=" range_bound ) | ( ".." | "..=" ) range_bound ;
range_bound          = literal | negative_literal | IDENT | pattern_path ;
or_pattern           = pattern "|" pattern ;
```

### A.7 Statements and expressions

```ebnf
let_declaration = "let" pattern [ ":" type ] [ "=" expression ] [ "else" block ] ;

expression = closure_expression | return_expression | break_expression | continue_expression
           | assignment_expression | compound_assignment_expression | pipeline ;

closure_expression = [ "async" ] [ "move" ] closure_parameters [ "->" type ] "=>"
                     ( expression | block ) ;
closure_parameters = IDENT | "_" | "(" { closure_parameter // "," } ")" ;
closure_parameter  = pattern [ ":" type ] ;

return_expression   = "return" [ expression ] ;
break_expression    = "break" [ IDENT ] [ expression ] ;
continue_expression = "continue" [ IDENT ] ;

assignment_expression          = pipeline "=" expression ;
compound_assignment_expression = pipeline ( "+=" | "-=" | "*=" | "/=" | "%=" | "&=" | "|="
                                          | "^=" | "<<=" | ">>=" ) expression ;

pipeline         = range { "|>" range } ;
range            = range_expression | operation ;
range_expression = [ operation ] ( ".." [ operation ] | "..=" operation ) ;

operation         = binary_expression | cast_expression | prefix ;
binary_expression = operation binary_operator operation | "not" operation ;
binary_operator   = "or" | "and" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "|" | "^" | "&"
                  | "<<" | ">>" | "+" | "-" | "*" | "/" | "%" ;
cast_expression   = operation "as" type_no_bounds ;

prefix                   = unary_expression | reference_expression | raw_reference_expression
                         | postfix ;
unary_expression         = ( "-" | "*" ) prefix ;
reference_expression     = "&" [ "mut" ] prefix ;
raw_reference_expression = "&" "raw" ( "const" | "mut" ) prefix ;

postfix = primary | try_expression | field_expression | await_expression | scoped_identifier
        | call_expression | index_expression | generic_function | macro_invocation
        | struct_expression | trailing_closure_call ;

try_expression        = postfix "?" ;
field_expression      = postfix "." ( IDENT | INTEGER ) ;
await_expression      = postfix "." "await" ;
scoped_identifier     = [ postfix ] "::" IDENT ;
call_expression       = postfix arguments ;
arguments             = "(" [ argument { "," argument } [ "," ] | expression ";" expression ] ")" ;
argument              = { attribute } ( expression | comprehension_body | guarded_pattern ) ;
guarded_pattern       = pattern [ "if" condition ] ;
index_expression      = postfix "[" index_element { "," index_element } [ "," ] "]" ;
generic_function      = postfix "::" "[" index_element { "," index_element } [ "," ] "]" ;
index_element         = expression | type ;
trailing_closure_call = postfix closure_expression ;

struct_expression      = postfix field_initializer_list ;
field_initializer_list = "{" { ( { attribute } field_initializer | base_field_initializer ) // "," } "}" ;
field_initializer      = ( IDENT | INTEGER ) [ ":" expression ] ;
base_field_initializer = ".." expression ;

primary = literal | IDENT | "self" | "Self" | "super" | "crate" | "_"
        | implicit_field_expression | parenthesized_expression | tuple_expression
        | unit_expression | array_expression | comprehension | if_expression
        | match_expression | while_expression | for_expression | loop_expression
        | labeled_block | unsafe_expression | async_block | do_block | const_block ;

literal         = STRING | CHAR | INTEGER | FLOAT | boolean_literal ;
boolean_literal = "true" | "false" ;

implicit_field_expression = "." ( IDENT | INTEGER ) ;
parenthesized_expression  = "(" expression ")" ;
tuple_expression          = "(" { attribute } expression "," { { attribute } expression // "," } ")" ;
unit_expression           = "(" ")" ;
array_expression          = "[" [ { attribute } expression { "," { attribute } expression } [ "," ]
                          | expression ";" expression ] "]" ;

comprehension      = "(" comprehension_body ")" ;
comprehension_body = [ "move" ] expression for_clause { for_clause } ;
for_clause         = "for" pattern "in" expression { if_clause } ;
if_clause          = "if" condition ;

if_expression = "if" condition ( block [ "else" ( block | if_expression ) ]
                               | "then" expression [ "else" expression ] ) ;
condition     = expression | let_condition | let_chain ;
let_condition = "let" pattern "=" expression ;
let_chain     = ( expression | let_condition ) "and" ( expression | let_condition )
                { "and" ( expression | let_condition ) } ;

match_expression  = "match" expression ( match_block | empty_match_block ) ;
match_block       = INDENT match_line { match_line } DEDENT ;
match_line        = { attribute [ NEWLINE ] } match_arm NEWLINE ;
match_arm         = pattern [ "if" condition ] "->" ( expression | block ) ;
empty_match_block = "{" "}" ;

label            = IDENT ":" ;
while_expression = [ label ] "while" condition block ;
for_expression   = [ label ] "for" pattern "in" expression block ;
loop_expression  = [ label ] "loop" block ;
labeled_block    = label "do" block ;

unsafe_expression = "unsafe" ( expression | block ) ;
async_block       = "async" [ "move" ] block ;
do_block          = "do" block ;
const_block       = "const" ( expression | block ) ;
```

Binary operators, loosest first. Those on one line bind equally and group
from the left; `not` takes everything that binds tighter than `and`, so
`not a == b` is `not (a == b)`.

| Operators | |
|---|---|
| `=` and the compound assignments | group from the right |
| `=>` | the body of a closure reaches as far as it can |
| `\|>` | |
| `..` `..=` | do not chain |
| `or` | |
| `and` | |
| `not` | prefix |
| `==` `!=` `<` `<=` `>` `>=` | |
| `\|` | |
| `^` | |
| `&` | |
| `<<` `>>` | |
| `+` `-` | |
| `*` `/` `%` | |
| `as` | |
| `-` `*` `&` `&mut` | prefix |
| `?` `.name` `.await` `(...)` `[...]` `name!` | postfix |

Four rules that the grammar above does not say:

- The value of a `let_condition` ends before `and` and `or`, which join the
  parts of a `let_chain`: `if let Some(x) = a and b` tests `b` too. A value
  that holds either needs parentheses. It may be a range of such values,
  `if let r = 0..n and n > 2`, or a pipe of one,
  `if let Some(n) = text |> parse and n > 0`.
- The right side of `|>` is a path or a call of one, and may end in `?` or
  `.await` (section 7, Pipes).
- An `implicit_field_expression` stands at the start of a call argument,
  and makes the argument a closure (section 7, Closure shorthand). The
  value that `matches` tests is no such argument.
- The second argument of `matches` is a `guarded_pattern`, and no other
  argument is one: it is read as a pattern even where an expression could
  be read, as in `matches(x, v @ 1..=9)`.

Whether `a[b]` is an `index_expression` on a value or a path with generic
arguments is decided by what `a` is (section 5).

### A.8 Macros and raw Rust

```ebnf
macro_invocation = postfix "!" [ arguments | macro_list | "{" TOKENS "}" | RAW ] ;
macro_list       = "[" [ { attribute } expression { "," { attribute } expression } [ "," ]
                       | expression ";" expression ] "]" ;
macro_definition = "macro_rules" "!" IDENT ( RAW | token_tree ) ;
token_tree       = "(" TOKENS ")" | "[" TOKENS "]" | "{" TOKENS "}" ;
raw_block        = "rust" RAW ;
```

The built-in macros of section 9 are called without the `!`, and are then
`call_expression`s.

### A.9 Where each rule is tested

Each rule that makes a node of the syntax tree, with the first place in
`tests/golden` where it is read. The table is written by the tests of
`editors/tree-sitter-rustim`, which parse the golden files with the
tree-sitter grammar, itself held to this one: a rule without a test, or a
rule of one grammar that the other does not have, fails them.

<!-- rules:start -->
| Rule | First read in |
|---|---|
| `source_file` | [expressions.rim:1](../tests/golden/expressions.rim#L1) |
| `block` | [expressions.rim:3](../tests/golden/expressions.rim#L3) |
| `attribute` | [interop.rim:4](../tests/golden/interop.rim#L4) |
| `attribute_path` | [interop.rim:4](../tests/golden/interop.rim#L4) |
| `visibility_modifier` | [interop.rim:9](../tests/golden/interop.rim#L9) |
| `function_modifiers` | [interop.rim:47](../tests/golden/interop.rim#L47) |
| `extern_modifier` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `function_item` | [expressions.rim:3](../tests/golden/expressions.rim#L3) |
| `operator_name` | [items.rim:132](../tests/golden/items.rim#L132) |
| `parameters` | [expressions.rim:3](../tests/golden/expressions.rim#L3) |
| `self_parameter` | [interop.rim:24](../tests/golden/interop.rim#L24) |
| `parameter` | [expressions.rim:25](../tests/golden/expressions.rim#L25) |
| `variadic_parameter` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `type_parameters` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `type_parameter` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `const_parameter` | [items.rim:122](../tests/golden/items.rim#L122) |
| `where_clause` | [items.rim:42](../tests/golden/items.rim#L42) |
| `where_predicate` | [items.rim:42](../tests/golden/items.rim#L42) |
| `bounds` | [interop.rim:29](../tests/golden/interop.rim#L29) |
| `maybe_bound` | [types.rim:58](../tests/golden/types.rim#L58) |
| `use_bound` | [interop.rim:33](../tests/golden/interop.rim#L33) |
| `struct_item` | [interop.rim:9](../tests/golden/interop.rim#L9) |
| `union_item` | [more.rim:12](../tests/golden/more.rim#L12) |
| `enum_item` | [interop.rim:11](../tests/golden/interop.rim#L11) |
| `tuple_fields` | [items.rim:27](../tests/golden/items.rim#L27) |
| `type_body` | [interop.rim:18](../tests/golden/interop.rim#L18) |
| `field_declaration` | [interop.rim:19](../tests/golden/interop.rim#L19) |
| `enum_variant` | [items.rim:36](../tests/golden/items.rim#L36) |
| `variant_fields` | [items.rim:37](../tests/golden/items.rim#L37) |
| `trait_item` | [interop.rim:26](../tests/golden/interop.rim#L26) |
| `impl_item` | [interop.rim:21](../tests/golden/interop.rim#L21) |
| `mod_item` | [items.rim:79](../tests/golden/items.rim#L79) |
| `use_declaration` | [items.rim:4](../tests/golden/items.rim#L4) |
| `use_path` | [items.rim:4](../tests/golden/items.rim#L4) |
| `use_list` | [items.rim:4](../tests/golden/items.rim#L4) |
| `use_wildcard` | [items.rim:6](../tests/golden/items.rim#L6) |
| `const_item` | [interop.rim:13](../tests/golden/interop.rim#L13) |
| `static_item` | [interop.rim:62](../tests/golden/interop.rim#L62) |
| `type_item` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `foreign_mod_item` | [more.rim:18](../tests/golden/more.rim#L18) |
| `extern_crate_declaration` | [more.rim:3](../tests/golden/more.rim#L3) |
| `test_item` | [items.rim:85](../tests/golden/items.rim#L85) |
| `result_type` | [expressions.rim:185](../tests/golden/expressions.rim#L185) |
| `dyn_type` | [interop.rim:29](../tests/golden/interop.rim#L29) |
| `impl_type` | [interop.rim:33](../tests/golden/interop.rim#L33) |
| `self_type` | [items.rim:46](../tests/golden/items.rim#L46) |
| `never_type` | [types.rim:29](../tests/golden/types.rim#L29) |
| `inferred_type` | [interop.rim:33](../tests/golden/interop.rim#L33) |
| `lifetime` | [interop.rim:21](../tests/golden/interop.rim#L21) |
| `lifetime_name` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `scoped_type` | [expressions.rim:246](../tests/golden/expressions.rim#L246) |
| `generic_type` | [expressions.rim:46](../tests/golden/expressions.rim#L46) |
| `type_arguments` | [expressions.rim:46](../tests/golden/expressions.rim#L46) |
| `const_argument` | [types.rim:42](../tests/golden/types.rim#L42) |
| `type_binding` | [interop.rim:29](../tests/golden/interop.rim#L29) |
| `function_trait_type` | [types.rim:19](../tests/golden/types.rim#L19) |
| `optional_type` | [expressions.rim:46](../tests/golden/expressions.rim#L46) |
| `reference_type` | [expressions.rim:65](../tests/golden/expressions.rim#L65) |
| `pointer_type` | [expressions.rim:158](../tests/golden/expressions.rim#L158) |
| `array_type` | [expressions.rim:65](../tests/golden/expressions.rim#L65) |
| `tuple_type` | [expressions.rim:134](../tests/golden/expressions.rim#L134) |
| `function_type` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `higher_ranked_type` | [interop.rim:15](../tests/golden/interop.rim#L15) |
| `qualified_type` | [types.rim:49](../tests/golden/types.rim#L49) |
| `macro_type` | [macros.rim:100](../tests/golden/macros.rim#L100) |
| `pattern_path` | [expressions.rim:250](../tests/golden/expressions.rim#L250) |
| `rest_pattern` | [expressions.rim:121](../tests/golden/expressions.rim#L121) |
| `negative_literal` | [expressions.rim:139](../tests/golden/expressions.rim#L139) |
| `tuple_pattern` | [expressions.rim:136](../tests/golden/expressions.rim#L136) |
| `tuple_struct_pattern` | [expressions.rim:68](../tests/golden/expressions.rim#L68) |
| `struct_pattern` | [expressions.rim:119](../tests/golden/expressions.rim#L119) |
| `field_pattern` | [expressions.rim:119](../tests/golden/expressions.rim#L119) |
| `slice_pattern` | [expressions.rim:144](../tests/golden/expressions.rim#L144) |
| `reference_pattern` | [expressions.rim:155](../tests/golden/expressions.rim#L155) |
| `binding_pattern` | [expressions.rim:29](../tests/golden/expressions.rim#L29) |
| `captured_pattern` | [expressions.rim:136](../tests/golden/expressions.rim#L136) |
| `range_pattern` | [expressions.rim:136](../tests/golden/expressions.rim#L136) |
| `or_pattern` | [expressions.rim:69](../tests/golden/expressions.rim#L69) |
| `let_declaration` | [expressions.rim:4](../tests/golden/expressions.rim#L4) |
| `closure_expression` | [expressions.rim:48](../tests/golden/expressions.rim#L48) |
| `return_expression` | [expressions.rim:93](../tests/golden/expressions.rim#L93) |
| `break_expression` | [expressions.rim:72](../tests/golden/expressions.rim#L72) |
| `continue_expression` | [expressions.rim:80](../tests/golden/expressions.rim#L80) |
| `assignment_expression` | [items.rim:181](../tests/golden/items.rim#L181) |
| `compound_assignment_expression` | [expressions.rim:30](../tests/golden/expressions.rim#L30) |
| `range_expression` | [expressions.rim:40](../tests/golden/expressions.rim#L40) |
| `binary_expression` | [expressions.rim:26](../tests/golden/expressions.rim#L26) |
| `cast_expression` | [expressions.rim:43](../tests/golden/expressions.rim#L43) |
| `unary_expression` | [expressions.rim:28](../tests/golden/expressions.rim#L28) |
| `reference_expression` | [expressions.rim:28](../tests/golden/expressions.rim#L28) |
| `raw_reference_expression` | [more.rim:21](../tests/golden/more.rim#L21) |
| `try_expression` | [expressions.rim:47](../tests/golden/expressions.rim#L47) |
| `field_expression` | [expressions.rim:47](../tests/golden/expressions.rim#L47) |
| `await_expression` | [expressions.rim:195](../tests/golden/expressions.rim#L195) |
| `scoped_identifier` | [expressions.rim:56](../tests/golden/expressions.rim#L56) |
| `call_expression` | [expressions.rim:47](../tests/golden/expressions.rim#L47) |
| `arguments` | [expressions.rim:47](../tests/golden/expressions.rim#L47) |
| `guarded_pattern` | [items.rim:40](../tests/golden/items.rim#L40) |
| `index_expression` | [expressions.rim:49](../tests/golden/expressions.rim#L49) |
| `generic_function` | [expressions.rim:62](../tests/golden/expressions.rim#L62) |
| `trailing_closure_call` | [expressions.rim:230](../tests/golden/expressions.rim#L230) |
| `struct_expression` | [expressions.rim:117](../tests/golden/expressions.rim#L117) |
| `field_initializer_list` | [expressions.rim:117](../tests/golden/expressions.rim#L117) |
| `field_initializer` | [expressions.rim:117](../tests/golden/expressions.rim#L117) |
| `base_field_initializer` | [expressions.rim:118](../tests/golden/expressions.rim#L118) |
| `boolean_literal` | [expressions.rim:17](../tests/golden/expressions.rim#L17) |
| `implicit_field_expression` | [expressions.rim:221](../tests/golden/expressions.rim#L221) |
| `parenthesized_expression` | [expressions.rim:26](../tests/golden/expressions.rim#L26) |
| `tuple_expression` | [expressions.rim:4](../tests/golden/expressions.rim#L4) |
| `unit_expression` | [expressions.rim:22](../tests/golden/expressions.rim#L22) |
| `array_expression` | [expressions.rim:20](../tests/golden/expressions.rim#L20) |
| `comprehension` | [expressions.rim:201](../tests/golden/expressions.rim#L201) |
| `comprehension_body` | [expressions.rim:200](../tests/golden/expressions.rim#L200) |
| `for_clause` | [expressions.rim:200](../tests/golden/expressions.rim#L200) |
| `if_clause` | [expressions.rim:200](../tests/golden/expressions.rim#L200) |
| `if_expression` | [expressions.rim:66](../tests/golden/expressions.rim#L66) |
| `let_condition` | [expressions.rim:92](../tests/golden/expressions.rim#L92) |
| `let_chain` | [expressions.rim:256](../tests/golden/expressions.rim#L256) |
| `match_expression` | [expressions.rim:67](../tests/golden/expressions.rim#L67) |
| `match_block` | [expressions.rim:67](../tests/golden/expressions.rim#L67) |
| `match_arm` | [expressions.rim:68](../tests/golden/expressions.rim#L68) |
| `empty_match_block` | [interop.rim:49](../tests/golden/interop.rim#L49) |
| `while_expression` | [expressions.rim:75](../tests/golden/expressions.rim#L75) |
| `for_expression` | [expressions.rim:78](../tests/golden/expressions.rim#L78) |
| `loop_expression` | [expressions.rim:71](../tests/golden/expressions.rim#L71) |
| `labeled_block` | [more.rim:50](../tests/golden/more.rim#L50) |
| `unsafe_expression` | [expressions.rim:159](../tests/golden/expressions.rim#L159) |
| `async_block` | [expressions.rim:164](../tests/golden/expressions.rim#L164) |
| `do_block` | [expressions.rim:168](../tests/golden/expressions.rim#L168) |
| `const_block` | [interop.rim:44](../tests/golden/interop.rim#L44) |
| `macro_invocation` | [expressions.rim:251](../tests/golden/expressions.rim#L251) |
| `macro_list` | [interop.rim:62](../tests/golden/interop.rim#L62) |
| `macro_definition` | [macros.rim:93](../tests/golden/macros.rim#L93) |
| `token_tree` | [interop.rim:4](../tests/golden/interop.rim#L4) |
| `raw_block` | [interop.rim:65](../tests/golden/interop.rim#L65) |
<!-- rules:end -->

## Appendix B: Error codes

The errors that Rustim finds itself, before rustc runs. Each code has a
page, which `rim explain` prints; the examples on the pages are run by the
tests, so a page cannot say what the compiler does not do.

<!-- codes:start -->
| Code | The mistake |
|---|---|
| [RIM0001](../crates/rustim/errors/RIM0001.md) | something else was expected here |
| [RIM0002](../crates/rustim/errors/RIM0002.md) | indentation that fits no block |
| [RIM0003](../crates/rustim/errors/RIM0003.md) | a tab in the indentation |
| [RIM0004](../crates/rustim/errors/RIM0004.md) | a bracket without its partner |
| [RIM0005](../crates/rustim/errors/RIM0005.md) | a string, character or comment without its end |
| [RIM0006](../crates/rustim/errors/RIM0006.md) | code in a format string that is not an expression |
| [RIM0007](../crates/rustim/errors/RIM0007.md) | a line that continues across the end of a block |
| [RIM0008](../crates/rustim/errors/RIM0008.md) | a statement outside a function |
| [RIM0009](../crates/rustim/errors/RIM0009.md) | a type body in the wrong order or shape |
| [RIM0010](../crates/rustim/errors/RIM0010.md) | derives in the header of a type |
| [RIM0011](../crates/rustim/errors/RIM0011.md) | an operator function that cannot be one |
| [RIM0012](../crates/rustim/errors/RIM0012.md) | an extension trait with more than functions with bodies |
| [RIM0013](../crates/rustim/errors/RIM0013.md) | a pipe into something that is not a function |
| [RIM0014](../crates/rustim/errors/RIM0014.md) | a comprehension that cannot be written that way |
| [RIM0015](../crates/rustim/errors/RIM0015.md) | a `.name` closure away from the start of an argument |
| [RIM0016](../crates/rustim/errors/RIM0016.md) | a trailing closure where one cannot be |
| [RIM0017](../crates/rustim/errors/RIM0017.md) | macro arguments in the wrong form |
| [RIM0018](../crates/rustim/errors/RIM0018.md) | a lifetime named like a primitive type |
| [RIM0019](../crates/rustim/errors/RIM0019.md) | nesting past the limit |
| [RIM0020](../crates/rustim/errors/RIM0020.md) | a fault in the formatter |
<!-- codes:end -->
