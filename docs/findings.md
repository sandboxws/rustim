# Findings of the bug hunt of 2026-12-04

A search for bugs and unfinished features in rim 1.0.0 (commit `b08d689`),
made by testing each part against [spec.md](spec.md), which says that where
`rim` and the spec disagree, `rim` is wrong. Every finding below was
reproduced. Those marked *(not re-checked)* were reproduced once, by the
part of the search that found them, and not a second time.

Each finding has an id, a status and, once fixed, the commit that fixed it
with a test that would have caught it. The order within a section is the
order of importance.

- [ ] open
- [x] fixed (by the commit named; `git log --grep` finds it)
- [~] not a bug after all, or left as it is on purpose (the reason is given)

## Progress

| Section | Findings | Fixed | Open |
|---|---|---|---|
| [S: wrong without a word, or loses files](#s-wrong-without-a-word-or-loses-files) | 25 | 25 | 0 |
| [C: valid Rustim, Rust that does not compile](#c-valid-rustim-rust-that-does-not-compile) | 53 | 53 | 0 |
| [R: valid Rustim, rejected](#r-valid-rustim-rejected) | 38 | 38 | 0 |
| [B: robustness](#b-robustness) | 8 | 8 | 0 |
| [T: the rim tool](#t-the-rim-tool) | 35 | 34 | 1 |
| [I: rim import](#i-rim-import) | 14 | 14 | 0 |
| [P: rustc's messages respelled](#p-rustcs-messages-respelled) | 10 | 10 | 0 |
| [F: rim fmt](#f-rim-fmt) | 8 | 8 | 0 |
| [E: editors, playground, docs](#e-editors-playground-docs) | 46 | 45 | 1 |
| **All** | **237** | **235** | **2** |

## S: wrong without a word, or loses files

### S1. `rim fmt` can turn a valid file into one that does not compile

- [x] fixed: *Wrap a long line only where the program stays the same*

A trailing closure whose one-line body is wider than 100 columns is wrapped
inside the body, and a trailing closure with a one-line body must end on its
line (`RIM0016`). The formatter's safety check compares tokens only, and this
rule depends on line breaks. The language server formats with the same code.

```
fn main()
  items.for_each() x => compute_something(x, first_argument_value) + another_function_call(x, second_arg_value)
```

After `rim fmt`, `rim emit` fails with `RIM0016` at the line `) + another_function_call(...)`.
Expected: the formatter leaves the line alone, or wraps it in a way that
still parses, and never writes a file that no longer compiles. Cause:
`check_closure_fits` in `parser/expr.rs`; the check in `fmt.rs` (`mismatch`,
`wrap_long_lines`) does not parse the result.

### S2. Attributes and doc comments on `test` blocks are dropped

- [x] fixed: *Give a test's attributes and doc comments to its function*

```
@should_panic(expected = "boom")
test "boom panics"
  boom()

@ignore
test "slow"
  assert(false)
```

Both become a bare `#[test] fn`; both run, and both fail. `@cfg(...)` on a
test is dropped too, so a test meant for another platform is compiled.
Spec 6, Attributes: attributes go on items, in the order written. Cause:
the `Test` branch of `emit.rs` (around line 516) never writes `item.meta`.

### S3. Explicit positional arguments in a format string are shifted by interpolated ones

- [x] fixed: *Keep the places of explicit format arguments when code is interpolated*

```
let x = 10
let a = 1
println("{a + 1} {} {0}", x)          // prints `2 10 2`, should print `2 10 10`
println("[{:.*}] [{w + 1.0}]", 2, v)  // the precision and the value are swapped
println("{w + 1.0} {:>1$}", s, 8)     // rustc: argument never used
```

The interpolated expressions are put in front of the explicit arguments, so
`{0}`, `.*` and `1$` name the wrong ones. Spec 9: explicit arguments can be
mixed with interpolation. Cause: `emit.rs`, around lines 2539-2664; naming
the lifted values (`{__0}`) or putting them after the explicit ones would
leave the explicit indices as written.

### S4. A builtin macro is not shadowed by every function the file defines

- [x] fixed, the first two cases: *Let a function declared in a block or an extern block shadow a builtin macro*
- [~] the third is left as it is: spec 9 says "defined in the file", and a
  program that imports `geometry.*` and calls its `vec` compiles today
  because of it. Reading the functions of a module only inside that module
  would change what such a program means.

```
fn main()
  fn dbg(x: i32) -> i32 = x * 100
  let y = dbg(2)          // becomes dbg!(2): prints 2, not 200
```

```
unsafe extern "C"
  fn write(fd: i32, buf: *const u8, n: usize) -> isize

fn main()
  let n = unsafe write(1, msg.as_ptr(), msg.len())   // becomes write!(...)
```

And the other way round: a `pub fn vec` inside `mod geometry` makes
`vec(1, 2, 3)` in `main` an ordinary call to a `vec` that is not in scope.
Spec 9: a function with one of these names that is defined in the file
takes priority; principle 2: names in lexical scope. Cause: `collect_names`
in `resolve.rs` skips `extern` blocks and functions inside bodies, and puts
the functions of every inline module in one set for the whole file.

### S5. A line that is only `rust` always opens a raw block

- [x] fixed: *Read `rust` as a name unless deeper lines follow, and keep comments on raw headers*

```
fn f() -> i32
  let rust = 5
  rust
```

becomes `fn f() -> i32 { let rust = 5; }`: the last line is taken as the
header of an empty `rust` block and disappears. `rust` is not reserved
(spec 3). Cause: `lexer.rs` around line 364 matches the text of the line
alone. A `rust` header is a line that is `rust` and is followed by a deeper
line; otherwise it is the name.

### S6. A `///` at the end of a line, and `/** */` or `/*! */`, are copied as they are

- [x] fixed: *Write a comment that reads like a doc comment as an ordinary one*

```
struct S
  a: u8 /// the a field
  b: u8
```

The comment becomes the doc comment of `b`. Elsewhere such a comment gives
rustc's E0585 (a doc comment not followed by an item), and `/** */` or
`/*! */` in the middle of a body give E0753 or E0585. A doc comment that
ends a line of code is an ordinary comment in what the generated Rust
means, so it should be written as `//` (or rejected with a clear error).

### S7. `rim import <dir> --out <dir>/copy` copies the package into itself

- [x] fixed: *Never let rim import write over a file or copy a package into itself*

`rim import ws --out ws/rimcopy` fails with `File name too long (os error
63)` and leaves a hundred or more nested `rimcopy/rimcopy/...` directories
inside the original. Spec 12: the original is not touched. Cause:
`copy_tree` in `import/mod.rs` (around line 353) walks the source while it
writes into it. It should refuse an `--out` inside the package, or skip it.

### S8. `rim import file.rs` overwrites an existing `.rim` without a word

- [x] fixed: *Never let rim import write over a file or copy a package into itself*

With a hand-written `keep.rim` next to `keep.rs`, `rim import keep.rs`
replaces `keep.rim` and exits 0. The package mode refuses a target that is
already there ("is already there", `import/mod.rs` around line 360); the
single-file mode should too (`import/mod.rs` around line 340).

### S9. `rim fmt <file>` formats a file whatever its extension

- [x] fixed: *Format only .rim files, also among files named one by one*

`rim fmt x.rs data.json` re-indents the Rust to two spaces and turns
`{"a": 1}` into `{ "a": 1 }`, and exits 0. A shell glob (`rim fmt src/*`)
rewrites hand-written Rust and data files. Spec 12: `rim fmt` formats
`.rim` files. Cause: `listed()` in `main.rs` (around line 655) filters by
extension in directories but not for named files.

### S10. `rim import` drops some comments without saying so

- [x] fixed: *Keep the comments among attributes, and after a body copied as it is, on import*

```
/// Doc line.
// Lost comment.
#[allow(unused_macros)]
macro_rules! m { () => {}; }
```

The comment is missing from the `.rim`. The same happens to a comment
between `///` lines and a multi-line attribute on a method, and to a
comment after `#[cfg(unix)]` on the line of a `macro_rules!`. Twelve files
of the crates tried lose comments this way (mio, tokio, nix, libc, winnow,
crossbeam-utils). Spec 12: comments and doc comments keep their places.

### S11. A deleted `build.rim` keeps running

- [x] fixed: *Remove the copy of a build script that is no longer there*

After `rim build` with a `build.rim`, deleting it and building again still
runs the old `target/rim/build.rs`. If that script did not compile, the
build keeps failing with an error in a file the user does not have, in
Rust spelling. Cause: the cleanup of stale files in `project.rs` (around
line 774) only looks in `src`, `tests`, `examples` and `benches`.

### S12. A doc comment on an `impl` nested in a type body is dropped

- [x] fixed: *Give a nested impl the doc comments written above it*

Attributes there are rejected with an error (spec 13), but a `///` above a
nested `impl` disappears without one. Cause: `parser/item.rs` around line
392 checks only `Meta::Attr`.

### S13. `a && b` is `a & &b`, an `and` that does not stop early

- [x] fixed: *Make Rust's && and || between operands an error that says and and or*

*(Noticed during the first round, written down after it.)*

```
fn first_big(v: Vec[u8]) -> bool = not v.is_empty() && big(v[0])
```

Rustim's `and` is Rust's `&&`, and `||` is an error, but `&&` is read as
`&` and a reference: `!(v.is_empty() & &big(v[0]))`. Rust has `bool &
&bool`, so this compiles, evaluates both sides, and panics on an empty
vector, without a word. Where the types do not fit (`i < v.len() && v[i] >
0`) rustc's errors are about `&` and references. A `&&` between two
operands, with no space inside it, should be an error that says `and`.

### S14. `rim eject` and `rim emit` change strings inside a macro called with braces

- [x] fixed: *Keep the generated Rust when rustfmt would change a string in it*

*(Found after the first round, checking a note about trailing spaces from I5.)*

```
let s: &str = id! {
  "a   
b  "
}
```

`rim run` builds the string as written, `"a   \nb  "`. `rim eject` writes
`"a\n    b  "`: the program it leaves behind prints something else. The
generated Rust goes through rustfmt (`prettify` in `project.rs`), and
rustfmt 1.8 trims the end of a line inside a string and indents the next
when the string is in a macro called with `{ }`, on one line or several.
`rim emit` shows the same changed text.

### S15. `rim test` with an option of cargo's and then `--` runs no tests, and passes

- [x] fixed: *Give the test runner what follows `--` after an option of cargo's*

*(Found in the fourth round: porting strsim 0.11.1 and heck 0.5.0 to Rustim, 2026-12-12.)*

`rim test --lib -- --nocapture` printed `0 passed; ... 88 filtered out`
and exited with 0. The arguments that take cargo's options took `--` and
what came after it as more of them, and `rim` put its own `--` after
those: the runner got two, and read what followed the second, among it the
`--quiet` that cargo adds, as names of tests to run. No test has such a
name. With `--` first (`rim test -- --nocapture`) it was right. `rim clippy`
read its arguments the same way. The tests of these arguments all named a
test, and libtest runs a test that any of the names matches, so the extra
ones went unseen.

### S16. A test is named after the escapes of its string

- [x] fixed: *Name a test after what its string says*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
test "caf\u{e9} au lait"     // fn caf_u_e9_au_lait, not fn café_au_lait
  assert(true)
test "line\nbreak"           // fn line_nbreak, not fn line_break
  assert(true)
```

Section 6: a test is named after what its string says, the name `rim test`
prints and filters on. The compiler made the name from the string as
written, so the letters of an escape went into it, and `rim test café`
found nothing. Cause: the parser kept the text between the quotes; now it
reads the escapes of a string that is not raw, and the outline of the
editor writes them back.

### S17. `super` in a test names the module the test is written in

- [x] fixed: *Let a path in a test mean what it means in the test's module*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
const LIMIT: i32 = 1
mod m1
  pub const LIMIT: i32 = 2
  test "up"
    assert(super.LIMIT == 1)   // super::LIMIT, which is m1's: the test fails
```

A test is written in its module, but its function sits in `rim_tests`
inside it, where Rust's `super` is that module. So `super.LIMIT` in a test
of `m1` was `m1`'s `LIMIT`, not its parent's, while `self::LIMIT` was
`m1`'s as written, through `use super::*`. The spec now says that a path
in a test means what it means in the test's module, and the compiler puts
one more `super` in a path that goes past it: in expressions, types,
patterns and `use`, and in a module written in the test, counted from
there.

### S18. A test in a module inside a function never runs

- [x] fixed: *Refuse a test inside a function, which Rust would not run*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn g()
  mod inner
    test "nested"      // a #[test] function in g: rustc says it is never used
      assert(false)    // and `rim test` passes, having run no test
```

Appendix A lets a block hold any item, a `test` among them. In a
function's body the compiler refused one, saying only that it expected the
end of the line; in a module written in a function it took it, and wrote a
`#[test]` function that the test harness cannot reach. The test never ran,
and the run passed. The spec now says that a test belongs to a module
outside any function, and the compiler refuses one inside a function,
saying why.

### S19. `vec((x for x in xs))` is read as the eager form

- [x] fixed: *Read vec((x for x in xs)) as a Vec of one iterator*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn sources(xs: Vec[i32]) -> usize = vec((x * 2 for x in xs)).len()   // 3, not 1
```

A.7 tells the two apart: the eager form's argument is a
`comprehension_body`, with no parentheses of its own, and a comprehension
in parentheses is an expression, the iterator. The parser made the same
node of both, so `vec` with a lazy comprehension in parentheses built the
`Vec` of its elements. Where the types allowed it, as with `.len()`, the
Rust compiled and gave another answer. The node now records whether the
comprehension has parentheses of its own, and only a bare one is the
eager form. Test: `tests/generated/S19.rim`.

### S20. `break` without a label in `vec(... for ...)` inside a loop leaves the comprehension's loop

- [x] fixed: *Refuse break and continue without a label in vec(... for ...) inside a loop*

*(Found in the fifth round, by hand, while the model was taught where a clause ends, 2026-12-13.)*

```
for xs in rows
  let ys = vec(if x > 1 then break else x for x in xs)    // leaves the hidden loop
```

Spec 7: `break` and `continue` without a label work in neither form of a
comprehension, since the loop is not the author's to leave. `rim` refused
them only outside loops. Inside one, it took the `break` for the loop
around the comprehension and wrote it as it was, in the loop of the eager
form, which it then left: the `Vec` came out short, and the author's loop
went on. They are now refused there too, except in the first iterable,
which runs where the comprehension stands (E25). A label still reaches a
loop of the author's. Test: `comprehensions_say_what_is_not_allowed` in
`golden.rs`.

### S21. A comment in the code of a format string is left out of the Rust

- [x] fixed: *Carry a comment in a format string's code over to the Rust*

*(Found in the fifth round, while the model was taught comments, 2026-12-14.)*

```
println("{x /* the value */} and {items.len() /* how many */:>4}")
```

Spec 2 says every comment is carried over to the Rust. The code in the
braces of a format string becomes an argument of the macro, and its
comments were lost on the way, without a word. They now follow the
argument: `println!("{} and {:>4}", x /* the value */, items.len() /* how
many */)`. Test: `tests/generated/S21.rim`, whose comments the replay
counts in the Rust.

### S22. `&raw mut const x` loses its `const` block

- [x] fixed: *Keep the const block after &raw mut*

*(Found in the fifth round, while the model was taught `&raw` and `const` blocks, 2026-12-14.)*

```
fn scratch() -> *mut [u8; SIZE]
  &raw mut const [0; SIZE]
```

`const` and an expression make a `const` block (spec 7), so this is `&raw
mut const { [0; SIZE] }`. After `&raw`, the parser took a `mut` if there was
one and then a `const` if there was one, so after `&raw mut` it took the
`const` of the block, which was lost without a word: `&raw mut [0; SIZE]`.
rustc refuses both programs, since Rust takes no raw pointer to a
temporary, but its message was about code the file does not hold. The
parser now takes that `const` only as the second word of `&raw const`
(`expr.rs` around line 425), and spec 7 names `&raw mut x` with the forms
that are Rust's. Test: `tests/generated/S22.rim`.

### S23. A comment at the end of a test's last line goes above the next item

- [x] fixed: *Keep the comment at the end of a test's last line in the test*

*(Found in the fifth round, while the comments of single-file programs were looked into, 2026-12-14.)*

```
test "works"
  assert(true)  // holds

fn helper() -> i32 = 1
```

The tests of a file are written after its other items, in a module of
their own, and the comments in a test wait for it. Of the comments after
its last statement, only those on lines of their own, deeper than the
`test` line, waited, so `// holds` went above `fn helper` in the Rust. One
at the end of the test's last line now waits too (`emit.rs` around line
871). Test: `a_comment_at_the_end_of_a_tests_last_line_stays_in_the_test`
in `crates/rustim/tests/golden.rs`.

### S24. The comments of a program's statements go above the next item

- [x] fixed: *Put the comments of a program's statements in main*

*(Found in the fifth round, while the model was taught comments at the start of a line, 2026-12-14.)*

```
let total = max(first,
  // the larger
  second)
// about report
fn report(n: i32) = println("{n}")
report(total)
```

The items of a single-file program come first in the Rust, then `main`
with the statements. Each item took the comments above it, and when
statements stood before it, theirs too, out of `main`: `// the larger`
went above `fn report`, with `// about report`. Only the comments of the
statements after the last item stayed in `main`. The generated programs
found it through `rim fmt`, which moved such a comment, written before the
`)` of its statement, to column 0. A comment indented deeper there had been
kept out of the item's way by a `test` before it, which took it and let it
go; at column 0 it went to the item. The program had changed, so `rim fmt`
refused to wrap a long line, and wrapped it on its next run. The comments
of the statements before an item now wait for `main` (`emit.rs` around
line 687): those above the statements, among them and in them, those at
the end of the last line, and those after it that are as deep as a block
it ends with. Spec 12, under single-file programs, now says so. Test:
`the_comments_of_a_programs_statements_go_into_main` in
`crates/rustim/tests/golden.rs`.

### S25. A comment before a closing bracket goes into the block before it

- [x] fixed: *Keep a comment before a closing bracket out of the block before it*

*(Found in the fifth round, while the model was taught pipes into a call with a trailing closure, 2026-12-14.)*

```
fn f(c: bool, xs: Vec[i32]) -> usize
  max(if c then 1 else xs.len()
                       /* last */ )
```

A comment after the last statement of a block stays in the block when it
is on a line of its own and as deep as the block. `/* last */` started its
line, as deep as `xs.len()`, so it went into the `else` block in the Rust,
though the `)` after it shows that it is in the middle of the call, and so
goes after the statement (spec 13). `rim fmt` moved it to the column of
the `)`, which took it out of the block: the program had changed, so the
formatter refused to wrap a long line, and wrapped it on its next run. A
comment with code after it on its line is no longer one on a line of its
own there (`emit.rs` around line 675; the lexer tells, in
`Comment.code_after`). Test:
`a_comment_before_a_closing_bracket_goes_after_its_statement` in
`crates/rustim/tests/golden.rs`.

## C: valid Rustim, Rust that does not compile

### C1. `@cfg` on a type or an extension trait is not given to the impls made from it

- [x] fixed: *Give the impls made from a type, an extension trait or an impl block its cfg*

```
@cfg(windows)
enum Handle
  Raw(u64)

  fn raw(self) -> u64
    match self
      Handle.Raw(n) -> *n
```

gives `#[cfg(windows)] enum Handle { .. }` and then an `impl Handle` without
the `cfg`, which fails on every other platform. The same for the nested
`impl Trait` blocks of the type, and for the `impl` half of an extension
trait. Spec 6: the body becomes the type, one inherent impl and one impl per
nested `impl`; the `cfg` belongs to all of them. Cause: `members()` and
`extension()` in `emit.rs`. Other attributes (`derive`, `repr`, docs) belong
on the type only.

### C2. Attributes of a top-level `impl Type` are not given to the operator impls split out of it

- [x] fixed: *Give the impls made from a type, an extension trait or an impl block its cfg*

```
@cfg(unix)
impl M
  fn +(own self, o: M) -> M = M(self.0 + o.0)

@cfg(not(unix))
impl M
  fn +(own self, o: M) -> M = M(0)
```

Both `impl core::ops::Add<M> for M` come out without a `cfg`: E0119.
Cause: `emit.rs` around lines 683-712.

### C3. Defaults of generic parameters are repeated on impls

- [x] fixed: *Leave the defaults of generic parameters off the impls made from a type*

`struct Bag[T = u8, const N: usize = 4]` with methods gives
`impl<T = u8, const N: usize = 4> Bag<T, N>`, which rustc rejects
(`invalid_type_param_default`). Operator impls and extension traits already
strip the defaults; the inherent impl and nested impls do not (`emit.rs`
around lines 1381 and 1407).

### C4. A test's name can become something that is not a Rust identifier

- [x] fixed: *Make every test name a Rust name that nothing else in its module has*

`test "match"`, `"self"`, `"type"`, `"loop"`, `"Move"` give `fn match`,
`fn self`, ...; `test "x²"` gives `fn x²` and `test "٣ items"` gives
`fn ٣_items`, which are not identifiers. A raw string name, `test r"raw
name"`, gives `fn r_raw_name`. Spec 6, Tests. Cause: `slug` in `emit.rs`
(around line 286) does not avoid keywords, uses `is_alphanumeric`, and
checks only ASCII digits at the start; `parser/item.rs` around line 163
trims the quotes of the raw text, prefix included.

### C5. The `_test` and `_` suffixes of test names are not checked again

- [x] fixed: *Make every test name a Rust name that nothing else in its module has*

In a module with `fn take` and `fn take_test`, `test "take"` becomes
`fn take_test`, which hides the module's `take_test` from the tests. The
`_` added to the second of two tests with one name is not checked against
the module's names either. Cause: `emit.rs` around line 565.

### C6. An extension trait copies `mut` and patterns into the trait's declarations

- [x] fixed: *Declare the functions of an extension trait without patterns*

```
trait Bump for u32
  fn bump(own mut self, mut by: u32) -> u32 = self + by
```

gives `fn bump(mut self, mut by: u32) -> u32;` in the trait, which rustc
rejects (patterns in functions without bodies). A `(a, b): (i32, i32)`
parameter gives E0642. The declaration should drop `mut` and write other
patterns as `_`. Cause: `emit.rs` around lines 774-789.

### C7. Attributes that must be on the trait half of an extension trait, or on an operator's impl

- [x] fixed: *Put cfg, deprecated and must_use where the trait and the impl both see them*

`@cfg` on one method of an extension trait goes to the method in the impl
only, so the trait still requires it (E0046); `@deprecated` there is
rustc's deny-by-default `useless_deprecated`, and `@must_use` does nothing.
`@cfg` on an operator function goes on `fn add` inside the impl, which then
misses its method (E0046). Spec 6 sends attributes other than docs to the
impl; `cfg` must go to both halves (and to the whole operator impl), and
`deprecated` and `must_use` to the trait.

### C8. `_` in the value of a `static` or `const` becomes `'_`

- [x] fixed: *Read the value of a const or static as a body, where `_` is a type*

`static TABLE: LazyLock[Vec[u8]] = LazyLock.new(() => (0..10).collect[Vec[_]]())`
gives `collect::<Vec<'_>>()`: E0107. The value is a body, where `_` is
inference (spec 5). Cause: `parser/ty.rs` around line 259 tests
`body_depth == 0`, and the value of a `static`/`const` is parsed at depth 0
(in scripts too, `parser/mod.rs` around line 457).

### C9. After a name the file declares as a lowercase type, `x[...]` is generics even for a local or a field

- [x] fixed: *Read brackets after a declared lowercase type, or holding a constant, as generics only when they hold types*

```
type buf = [u8; 4]
fn first(buf: &buf) -> u8 = buf[0]        // buf::<0>
```

and `c.buf[1]` gives `c.buf::<1>`. A local shadows the type (spec 3,
rule 1), and after a dot it is a field. Cause: `try_generic_args` in
`parser/expr.rs` (around line 500) calls `names_type` on the last segment.

### C10. A declared constant inside `[...]` makes it generics

- [x] fixed: *Read brackets after a declared lowercase type, or holding a constant, as generics only when they hold types*

With `const N: usize = 1`, `fs[N]()` gives `fs::<N>()`. Spec 3: a `const`,
a `static` or a const parameter is a value whatever its spelling, and spec
5: brackets after a lowercase name are generics only when they hold types.
Cause: `parser/expr.rs` around line 517 uses `names_type`, which does not
look at the declared values.

### C11. The const parameter of a nested `impl[const M: usize]` is not a value

- [x] fixed: *Make the const parameters of a nested impl values inside it*

```
struct Buf
  len: usize

  impl[const M: usize] From[[u8; M]]
    fn from(a: [u8; M]) -> Self = Buf { len: M.max(a.len()) }   // M::max
```

Spec 3: a const parameter is a value inside its item. Cause: `emit.rs`
around line 1402 does not declare the const parameters of a nested impl, as
lines 601 and 927 do for other items.

### C12. The locals of a function are still in scope inside an item nested in it

- [x] fixed: *Leave the locals around an item in a body out of its scope*

With `mod util` and `let util = 5` in `main`, a nested `fn inner() =
util.hello()` gives `util.hello()` (E0434); a nested item cannot see the
locals, so `util` is the module. Cause: `emit.rs` around line 1970 emits
`StmtKind::Item` with the outer locals on the scope stack.

### C13. A lowercase `const` or `static` is not a value inside a body or behind a module path

- [x] fixed: *Read a lowercase const as a value in its block and behind its module*

A `const base: u32` in a function body, then `base.pow(2)`, gives
`base::pow(2)`. `cfg.limit.pow(2)` where `mod cfg` declares `pub const
limit` gives `cfg::limit::pow(2)`, and so does `m::greeting.len()`. Spec 3:
what the file declares overrides the spelling. Cause: `collect_names` in
`resolve.rs` looks only at the top level, and `kind()` (around lines
196-217) does not look at the declared values for a member of a module.

### C14. A cast at the end of the left side of `<` or `<<` is not parenthesized

- [x] fixed: *Parenthesize a left side that ends with a cast, or is a comparison, before a comparison*

`x + y as u32 < z` comes out as written, and rustc reads `<` as the start
of generic arguments; `x * y as u32 << 2` too. Cause: `emit.rs` around line
2220 adds the parentheses only when the left operand itself is the cast.

### C15. Chained comparisons are written as they are

- [x] fixed: *Parenthesize a left side that ends with a cast, or is a comparison, before a comparison*

`a == b == c` comes out as `a == b == c`, which rustc rejects (comparison
operators cannot be chained). Appendix A.7: operators on one line group
from the left, so this is `(a == b) == c`.

### C16. Words that Rust reserves and Rustim does not are not escaped

- [x] fixed: *Write the names that Rust reserves as raw identifiers*

`fn f(gen: u8, try: u8) -> u8 = gen + try` comes out as written: rustc
says "found reserved keyword `gen`". The same for `yield`, `box`, `final`,
`abstract`, `become`, `macro`, `override`, `priv`, `typeof`, `unsized` and
`virtual`. Appendix A.2 makes them names, so they are written `r#gen`.

### C17. A bare `return` at the top level of a single-file program

- [x] fixed: *Return Ok(()) from a bare return at the top of a single-file program*

```
let args: Vec[String] = std.env.args().collect()
if args.len() < 5
  println("usage: prog a b c d")
  return
```

gives `return;` in a `main` that returns a `Result`: E0069. It should be
`return Ok(());`. Cause: `emit.rs` around lines 99-108.

### C18. Raw strings inside a macro's `{...}` body or an attribute's arguments are read as plain strings

- [x] fixed: *Read raw strings and nested comments in a macro body or an attribute as Rust does*

```
fn dir() -> &static str = id! { r"C:\temp\" }
fn quote() -> &static str = id! { r#"a "b"# }
```

The backslash before the closing quote escapes it, and the next line,
`fn quote ...`, ends up inside the macro body. `r#"a "b"#` and
`@doc(alias = r"a\")` fail with RIM0005. Appendix A.2: TOKENS are Rust
tokens. Cause: `capture_balanced` in `lexer.rs` (around line 554) calls
`string_end(p, false, 0)` for every `"`.

### C19. Things that are not Rustim are accepted and left to rustc

- [x] fixed: *Report what is not Rustim in Rustim's words, before rustc sees it*

`(let x = 1)` and `foo(let z = 2)` (a `let` is a condition only, A.7),
`x.::name`, `S { 0 }`, `0x1.5`, `1ewidth`, `@a:b` as an attribute path,
and `union Bits` with no body (written `union Bits;`). rustc rejects each
one, but in Rust spelling and at the generated line, where a Rustim error
would name the mistake. Low priority.

### C20. A number or `true` in braces stays in the string

- [x] fixed: *Move a number or true in braces out of the format string*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("{300i64} {1_000} {0b1010} {true:?}")
```

The string is written to Rust as it is, and rustc refuses each of the four
placeholders: the numbers are no format string's, and `{true}` is looked up
as a name, `r#true`. Spec 9: plain names stay inline, anything else is
moved out to a positional argument. A number with a suffix, a `_` or a
prefix is not a name, nor are `true` and `false`. Cause: `is_plain_capture`
in `emit.rs` (around line 246) takes any run of letters, digits and `_`. A
name that Rust reserves may stay: rustc reads `{final}` as `r#final`.

### C21. After a `::`, the member of a type is read as more of the path

- [x] fixed: *Read the member after a type name as a value after :: too*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
use std.cmp.Ordering

let a = Ordering::Less.reverse()    // Ordering::Less::reverse()
let b = Ordering.Less.reverse()     // Ordering::Less.reverse(), as it should be
```

Spec 3: a path runs until a value, and the member after a type name is one;
`::` means a path where it is written. Written with `::`, the variant does
not end the path. Cause: `Scopes::kind` in `resolve.rs` (around line 262)
reads a segment after `::` by its spelling alone, and `Less` is spelled
like a type.

### C22. A `let ... else` whose value Rust needs in parentheses does not get them

- [x] fixed: *Wrap the value of a let-else in parentheses where Rust needs them*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let Shape.Rect { w, h } = Shape.Rect { w: 1.0, h: 2.0 } else
  return 0.0
let true = a and b else
  return 0.0
```

rustc refuses a `}` just before the `else` of a `let ... else`, and a `&&`
or `||` in its value. Both lines are written to Rust as they are.

### C23. A number in the braces of an `f"..."` string is kept as an argument's place

- [x] fixed: *Read a number in the braces of an f-string as code*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let s = f"{0} and {1}"    // format!("{0} and {1}")
```

An `f"..."` string has no explicit arguments for `{0}` to name, and rustc
refuses it. Spec 9: any expression may go inside the braces of an `f"..."`
string, so there `{0}` is the code `0`.

### C24. A struct literal in a closure at the head of `if`, `while`, `match` or `for` is not wrapped

- [x] fixed: *Wrap struct literals in closures at the head of a block, and returns and breaks there*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
if () => Point { x: 1, y: 2 } == p then 1 else 0
```

becomes `if || Point { x: 1, y: 2 } == p {`, where rustc takes the literal's
`{` for the start of the `if`'s block. Spec 7: a struct literal in the
condition of `if`, `while` or `match` is wrapped in parentheses for you.
Outside a closure it is, and at the head of `for` too, which the spec does
not name.

The fix found more of the kind: the value of a `return` or `break` at such
a head was not wrapped either, nor the operand of a `not` written without
parentheses. And rustc reads the value of `return` and `break` without the
rule that keeps struct literals out of a head, so even `if return p { 1 }`
takes `p { 1 }` for one: there the whole `return` needs parentheses.

### C25. A character literal of more than three characters can hide a bracket in the braces of a format string

- [x] fixed: *Read whole character literals in the code in braces of a format string*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("{'\n'['\n']}")                     // written to Rust as it is
panic("{(if v then 'é'['a'] else 'b'):+}")    // RIM0006: unexpected text after expression
```

The code that finds where the code in braces ends (`format_args` in
`emit.rs`, around line 2955) steps over a character literal only when it is
three characters long, and the code that finds its spec (`split_spec`,
around line 251) only when it is three bytes long. The closing quote of
`'\n'`, or of `'é'` in bytes, then reads as the start of another literal,
and the `[` after it is skipped. It takes a quote two places after the
literal, so code met in practice (`{map['\n']}`, `{s.split('é').count()}`) is
read right.

### C26. A raw pointer to a `dyn` with several bounds loses its parentheses

- [x] fixed: *Wrap a dyn with several bounds after a raw pointer, as after &*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn f(a: *const dyn Debug + Send)      // emitted: *const dyn Debug + Send
let c: *mut dyn Sync + Send = p       // emitted: *mut dyn Sync + Send
```

A.5 lets a pointer type take a `dyn` type with all its bounds, as a
reference does. Rust takes a type without bounds after `*const` and `*mut`,
so the Rust must be `*const (dyn Debug + Send)`. The emitter wrapped such a
type after `&` (`emit.rs`, around line 1960) and not after `*`.

### C27. Code in the braces of a format string is read without the file around it

- [x] fixed: *Read code in braces with the file's declarations and the lifetimes in scope*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
const Table: [u8; 4] = [1, 2, 3, 4]
fn f[c](v: &c u64)
  println("{Table[0]}")                       // emitted: Table::<0>
  println("{Vec[Box[dyn Debug + c]].new()}")  // emitted: dyn Debug + c, a trait `c`
  println("{Vec[&c u64].new()}")              // RIM0001: expected `]`, found `u64`
```

The code in braces is parsed on its own, when the string is written out
(`parse_expr_fragment`, called from `emit.rs` around line 3076). That parse
knew neither the constants and statics the file declares, after which
brackets index (spec 5), nor the lifetimes that the generic parameters
around declare. Outside a string the same code is read right. The parser
now keeps what the file declares, and the emitter the lifetimes in scope,
for the code in braces.

### C28. `*const T:` and `&static T:` in a `where` clause declare a constant `T`

- [x] fixed: *Leave the types of pointers and references out of the declared constants*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn f() where *const i32: Send
  let n = "7".parse[i32]()        // emitted: "7".parse[i32]()
```

The parser collects the names that follow `const` and `static`, because
brackets after a constant index (spec 5), and it read `*const i32:` and
`&static i32:` as declarations of a constant `i32`. Each `parse[i32]()`,
`sum[i32]()` or `size_of[i32]()` in the file was then indexing, which is no
Rust.

### C29. The code in braces of a format string does not know a nested impl's lifetimes

- [x] fixed: *Put the lifetimes of a nested impl in scope in it*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
struct Wrap[a](&a str)

  impl[b] PartialEq[Wrap[b]]
    fn eq(self, other: &Wrap[b]) -> bool
      f"{Vec[&b str].new().len()}".is_empty()   // RIM0001: expected `]`, found `str`
```

C27 gave the code in braces the lifetimes of the items around it. An
`impl` in a type body is no item of its own, and its lifetimes were left
out: there `dyn Debug + b` named a trait `b`, and `&b str` was refused.
Outside a string the same code is read right. Cause: `members` in
`emit.rs` (around line 1720) put the impl's const parameters in scope, and
not its lifetimes.

### C30. A type alias with a `where` clause does not compile

- [x] fixed: *Write the where clause of a type alias where Rust takes it*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
type Pairs[K, V] where K: Ord = Vec[(K, V)]
// type Pairs<K, V> = Vec<(K, V)> where K: Ord;
// rustc: where clauses are not allowed after the type for type aliases
```

The compiler wrote the `where` clause of every `type` item after the type.
Rust takes it there only for an associated type in an impl, and before the
`=` for a type alias. Appendix A lets a `type` item have its `where` clause
in either place, and the spec did not say where it goes in the Rust. It
now says: where Rust takes it, whichever place it was written in. Cause:
the emitter wrote `type` items the same way inside and outside an impl.

### C31. A constant or static the file declares is not a value after `::`

- [x] fixed: *Read a constant the file declares as a value after :: too*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
mod m1
  pub const Lim6: [i32; 2] = [1, 2]
  pub fn g1() -> usize = self::Lim6.len()     // self::Lim6::len()

fn g2() -> i32 = m1::m2.Lim8.1                // m1::m2::Lim8::1
```

Spec 3: what the file declares overrides the spelling, and `::` still
means a path, so the chain reaches a value at the constant. C13 made a
declared constant a value after a module and a dot (`m1.Lim6.len()`), but
not after `::` (`m1::Lim6.len()`, `self::lim5.pow(2)`), nor after a dot
that follows `::` (`m1::m2.Lim8`). Cause: `kind()` in `resolve.rs` did not
look at the declared values for a `::` segment, `module_value` did not know
a module written before `::`, and `self::` was read as the receiver.

### C32. Brackets after a constant behind a module are generic arguments

- [x] fixed: *Read brackets after a constant the file declares as indexing behind a module too*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
mod m1
  pub const Lim6: [i32; 2] = [1, 2]

fn g2() -> i32 = m1.Lim6[0]                   // m1::Lim6::<0>
```

Spec 5: after a constant or static that the file declares, `[...]` is
indexing, whatever the name looks like. The parser knew this only for the
name alone, `Lim6[0]`, and read `m1.Lim6[0]` and `crate::Table[1]` by the
spelling, as generic arguments. Cause: `try_generic_args` in
`parser/expr.rs` looked at the declared values only when the base was a
single name.

### C33. An attribute before an argument is given to its first operand

- [x] fixed: *Put an argument in parentheses after its attribute where Rust would give it to the first operand*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let _ = g1(@cfg(unix) a + b, b)                // g1(#[cfg(unix)] a + b, b)
let _ = [@allow(unused) a as i64, 2]           // [#[allow(unused)] a as i64, 2]
```

Appendix A: `argument = { attribute } ( expression | ... )`, so the
attribute belongs to the whole argument, and so with an element of a list
or a tuple. Rust takes no attribute before a binary operation, a cast, a
range or an assignment, and reads `#[cfg(unix)] a + b` as an attribute of
`a`, which it refuses there. Cause: the emitter wrote the expression after
the attribute as it was. Now it puts those four in parentheses, and the
spec says whose the attribute is.

### C34. A test named like a function of the prelude hides it from the tests

- [x] fixed: *Give a test named like a function of the prelude its _test*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
test "drop"            // fn drop() in rim_tests
  let g = Guard
  drop(g)              // calls the test: "takes 0 arguments but 1 argument was supplied"
```

A test is a function of `rim_tests`, and a function of a module hides a
name of the prelude in it: `test "drop"` was `fn drop()`, and every test
of the module that called `drop` called it instead. Section 6 adds `_test`
to a name the module has, for this reason; now also to a function of the
prelude: `drop`, `size_of`, `size_of_val`, `align_of` and `align_of_val`.
The spec names them.

### C35. The inner attributes at the top of a module go into its tests

- [x] fixed: *Keep the inner attributes above a test at the top of its module*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
mod m1
  @!allow(unused)      // #![allow(unused)] in rim_tests, after its `use`:
  test "works"         // "expected square brackets"
    assert(true)
```

The parser hangs the inner attributes and doc comments at the top of a
module on its first item, and the emitter writes them before that item,
which is at the top. When the first item was a test, they went with it
into `rim_tests`, after its `use super::*`, where Rust takes no inner
attribute. Now the emitter writes a test's inner attributes where the
test is written, and only its outer ones on its function.

### C36. A program that ends with a call of a function named like `todo` loses its `Ok(())`

- [x] fixed: *Ask what is in scope whether a program's last line never ends*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
use m.stop as todo     // a function that returns
println("x")
todo(1)                // main ended here, with no Ok(()): "expected Result, found ()"
```

`main` of a single-file program ends with `Ok(())`, but not after a last
statement that never ends, where rustc would warn that it is never
reached: a call of `panic`, `todo`, `unimplemented` or `unreachable`
among others. The compiler took any call of those names for the builtin
unless the file defined a function of that name. Section 9 gives the name
to a function the file imports or declares in an `extern` block too, and
to a local, and then the call returns. Now the compiler asks what is in
scope at the end of `main`, as it does for the call itself.

### C37. A program's statement with an attribute on it reads `_` as `'_`

- [x] fixed: *Read a program's statement as one whatever stands before it*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
@allow(unused_variables)
let v: Vec[_] = vec(1, 2, 3)   // let v: Vec<'_>: "takes 0 lifetime arguments"
```

Section 4 makes `_` as a generic argument the lifetime `'_` in signatures
and `impl` headers, and inference in function bodies, and section 12 makes
the statements of a single-file program the body of `main`. The compiler
told an item from a statement by the first word of the line, and an
attribute or a doc comment there made it read the line as an item, outside
any function. Now it looks past them, as it does in a block.

### C38. A program that ends with `process.exit` of its own loses its `Ok(())`

- [x] fixed: *Know a program's last process.exit by whose process it is*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
use std.process
let process = Proc     // a local, whose method `exit` returns
process.exit(0)        // main ended here, with no Ok(()): "expected Result, found ()"
```

`main` of a single-file program ends with no `Ok(())` after a call of
`process.exit` or `process.abort`, which never return (E19). The compiler
took any call whose path ended in `process.exit` for the standard
library's: the `exit` method of a local named `process`, or a function of
the program's own module `process`, left `main` without its `Ok(())`. The
spec now says which calls: `std.process.exit` and `std.process.abort`, or
`process.exit` and `process.abort` where the file imports `std.process`
under its own name and no local is named `process`. It also says that
parentheses and generic arguments change nothing: `(panic("x"))`, and
`stop[i32](1)` of a function that returns `!`, had an `Ok(())` after them
that rustc warned of.

### C39. A program that ends with a pipe into `exit` keeps its `Ok(())`

- [x] fixed: *Know a program's last line never ends when it pipes into exit*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("done")
false |> code |> std.process.exit   // Ok(()) after it: "unreachable expression"
```

A pipe is the call it stands for, so a program whose last line pipes into
`std.process.exit`, or into a function of its own that returns `!`, never
reaches the end of `main` (E19). The compiler looked for the call through
parentheses but not through a pipe, and wrote an `Ok(())` after it that
rustc warned of. The spec now says that a pipe into one of these is a call
of it.

### C40. `vec(... for ...)` at the start of a statement or a match arm is a statement of its own in Rust

- [x] fixed: *Put vec(... for ...) in parentheses where Rust would take it for a statement*,
  and *... at the start of a closure's block too*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn doubled_equals(xs: Vec[i32], ys: Vec[i32]) -> bool = vec(x * 2 for x in xs) == ys
fn first_positive(xs: Vec[i32]) -> i32 = vec(x for x in xs if x > 0)[0]
```

The eager form is a block in Rust, and at the start of a statement or of a
match arm Rust takes a block for all of it. `{ ... } == ys` was a block,
then `== ys`, which does not parse; `{ ... }[0]` a block, then the array
`[0]`; `{ ... } - 1` a block, then `-1`; and `{ ... } || 1` a block, then
a closure. Only a method call after it, `{ ... }.len()`, came out right.
It now goes in parentheses there, unless it is all of the statement. The
block that a closure with a return type is given, `|| -> i32 { ... }`, is
such a place too, which the first fix missed. Test:
`tests/generated/C40.rim`.

### C41. A keyword in the braces of a format string stays in the string, as a name

- [x] fixed: *Move a keyword in a format string's braces out to an argument*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("nothing to report{return}")   // println!("nothing to report{return}")
f"{continue}"                          // format!("{continue}")
```

Spec 9 keeps plain names inline and moves anything else out to a
positional argument. The compiler took any word for a name but `_`,
`true` and `false`, so `return`, `break` and `continue` stayed in the
string, where Rust looks each up as a variable: `r#return`, which is not
there (E0425). No keyword is a name, and each now goes out to an
argument: `println!("nothing to report{}", return)`. Test:
`tests/generated/C41.rim`.

### C42. A `return` without a value at the end of a condition takes the block for its value

- [x] fixed: *Put a return without a value in parentheses at the end of a condition*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
if x >= 0 or return                       // if x >= 0 || return { ... }
vec(x for x in xs if x > 0 or return)
match return                              // match return { _ => 1 }
```

In the head of `if`, `while`, `for` or `match`, Rust reads a bare
`return` followed by `{` as returning that block, so the condition had no
block of its own and the Rust did not parse. The compiler already put a
`return` or `break` with a value in parentheses there, for the same
reason; a bare `return` now gets them too: `if x >= 0 || (return) {`. A
bare `break` or `continue` ends before a block, and stays as it is. The
heads of the loops of `vec(... for ...)` are conditions too. Test:
`tests/generated/C42.rim`.

### C43. `vec(... for ...)` at the start of a range's end in a head breaks the head

- [x] fixed: *Put vec(... for ...) in parentheses at the start of a range's end in a head*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
for i in 0..vec(x for x in xs if x > 0).len()     // for i in 0..{ ... }.len() {
```

In the head of `if`, `while`, `for` or `match`, Rust ends a range before
a block and takes the block for the body: `for _ in 0..{ 3 } { }` loops
over `0..` with `{ 3 }` for its body, and with `..=` the range has no end
(E0586). The eager form is a block in Rust, so where it began the end of
a range in a head, the head broke. It now goes in parentheses there, as
at the start of a statement (C40). Test: `tests/generated/C43.rim`.

### C44. `?` and `return` in `vec(... for ...)` inside a lazy comprehension are left to rustc

- [x] fixed: *Refuse ? and return in vec(... for ...) inside a lazy comprehension*

*(Found in the fifth round, by hand, while the model was taught where a clause ends, 2026-12-13.)*

```
let v = (vec(x.checked_add(y)? for x in xs) for y in ys)    // rustc: E0277
```

The eager form is a loop, where `?` and `return` belong to the enclosing
function. In a lazy comprehension, though, it runs in the lazy form's
closure, and spec 7 says it is part of it (E25). `rim` cleared what it
knew of the lazy form when it wrote the eager one, so `?` and `return`
there were taken and left to rustc, which refused them in the closure. It
now keeps that, and refuses them as in the lazy form itself. Test:
`comprehensions_say_what_is_not_allowed` in `golden.rs`.

### C45. A keyword after `.` or `::` is taken as a name, and written as it is

- [x] fixed: *Refuse a keyword after a dot or ::, which is a name only as r#name*

*(Found in the fifth round, by hand, while the model was taught the closure shorthand, 2026-12-13.)*

```
w.match + Shape::loop          // Rust: w.match + Shape::loop, which rustc refuses
use std.fn
users.iter().map(.do)          // |it| it.do
w.ref + Shape::extern          // keywords of Rust that the parser knows by their place
```

Spec 3 writes a name that is a keyword of both languages as `r#name`,
`do` "after a dot too", and leaves only Rustim's own words `then`, `and`,
`or` and `not` plain after a dot. The parser took any word after `.` and
`::`, in an expression, a pattern or a `use` path, and the Rust kept it,
which rustc refused at the generated line. Such a word is now refused
there, with `r#name` as the help, and so are `ref` and `extern`, which
the parser takes as keywords only where they begin a pattern or an item.
Words that Rust reserves and Rustim does not, such as `try`, were already
written `r#try`. Test: seven errors in `golden.rs`.

### C46. A formatting builtin whose format string is not a string literal is left to rustc

- [x] fixed: *Refuse a format string that is not a string literal*

*(Found in the fifth round, by hand, 2026-12-13.)*

```
println(f"{n} left")           // println!(format!("{n} left")): rustc wants a literal
assert(x > 0, message)         // assert!(x > 0, message)
```

Rust takes a string literal for the format string of `println!` and the
other formatting macros. `rim` passed on whatever stood there when it
was not a plain string, so `println(f"...")`, a variable or a byte
string gave Rust that rustc refused at the generated line. The spec did
not say what the format string may be. It now says that it is a string
literal, as in Rust, and that an `f"..."` string there is an error,
since the format string fills its braces already. `rim` reports RIM0017
for it, with the help to drop the `f`, or to put the value after a
string that says where it goes. A raw string is a format string still,
as in Rust. Test: two errors in `golden.rs`, and an example on the page
of RIM0017.

### C47. A program that ends with a loop whose only `break` is in a format string loses its `Ok(())`

- [x] fixed: *See a break in the braces of a format string in a program's last loop*

*(Found in the fifth round, by the generated programs, 2026-12-13.)*

```
let mut n = 0
loop
  n += 1
  println("{n}: {if n < 3 then "go" else break}")   // no Ok(()) after the loop
```

A program's `main` ends with `Ok(())` unless its last statement never
ends, and a `loop` with no `break` in it never ends (spec 12). `rim`
looked for the `break` in the loop as the parser read it, which leaves
the code in the braces of a format string as text, so a `break` there
went unseen: the loop was taken to run for ever, `Ok(())` was left out,
and rustc refused `main` with E0308, since a loop that can end has the
type `()`. The spec needed no change: the braces hold ordinary code.
`rim` now counts the `break`s it writes, those in the braces too, and
asks of the loop once it is written. Test: `tests/generated/scripts/C47.rim`.

### C48. `Self` in the body of an operator on a reference reaches rustc

- [x] fixed: *Refuse Self in the body of an operator on a reference, as in its signature*

*(Found in the fifth round, by hand, while the model was taught operator functions, 2026-12-13.)*

```
struct V
  x: i32

  fn +(self, o: &V) -> V = Self { x: self.x + o.x }   // E0071 from rustc
  fn not(self) -> V
    match *self
      Self { x } -> V { x: -x }                         // E0071 from rustc
```

An operator function that takes `self` is implemented for a reference to
the type, `impl Add<&V> for &V`, where `Self` is the reference, so the
spec says to write the type's name there. `rim` refused `Self` in the
signature (RIM0011), but let it through in the body, as a value or in a
pattern: `Self { ... }`, `Self.ZERO` and `Self.A` reached rustc, which
refused them. `rim` now refuses them in the body too. The spec and the
page of RIM0011 now say so, and that indexing and `==`, which are
implemented for the type itself, may use `Self`. Test: three errors in
`golden.rs`, and an example on the page of RIM0011.

### C49. A macro called with braces at the start of a statement is a statement of its own in Rust

- [x] fixed: *Put a macro called with braces in parentheses where Rust would take it for a statement*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn is_one() -> bool = json! { 1 } == 1

fn less(n: i32) -> i32
  count! { a b } - n
```

At the start of a statement Rust takes a macro called with braces for all
of it, unless `.` or `?` follows: `count! { a b } - n` was the statement
`count! { a b }` and then `-n`, another program that may still compile, and
`json! { 1 } == 1` did not parse. The macro now goes in parentheses there,
as `vec(... for ...)` does (C40), unless it is all of the statement, where
it may stand for statements and items. Test: `tests/generated/C49.rim`.

### C50. `macro_rules!` at the top of a single-file program goes into `main`

- [x] fixed: *Put macro_rules! at the top of a single-file program with its items*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
macro_rules! square
  ($x:expr) => { $x * $x };

fn nine() -> i32 = square!(3)

println("{nine()}")
```

The example of spec 9 did not compile as a single-file program:
`macro_rules!` was taken for one of the program's statements and went into
`main`, where `nine` could not see the macro. A `macro_definition` is an
item (A.4), and the items of a program come first in the Rust, in the
order written; it now does too. Test: `tests/generated/scripts/C50.rim`.

### C51. A `rust` block before a last `()` gave its block a value

- [x] fixed: *End a rust block's last expression before a last line ()*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-14.)*

```
let unit = match flag
  true ->
    rust
      unsafe { count() }
    ()
  false -> ()
```

A last line `()` makes everything before it a statement (spec 7), and
nothing is written for it. A `rust` block before it was written as it is,
so an expression at its end, `unsafe { count() }`, was the value of the
arm in Rust, which did not compile here: one arm was `i32` and the other
`()`. The expression now gets the `;` that makes it a statement, before any
comment after it. A block that ends in a `;` or an item gets none, since
Rust would warn of one `;` too many. Test: `tests/generated/C51.rim`.

### C52. `unsafe unsafe fn()` and `extern "C" unsafe fn()` are left to rustc

- [x] fixed: *Take unsafe and then extern once each in a function pointer type*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
fn call(f: extern "C" unsafe fn(i32) -> i32) -> i32
```

A function pointer type takes `unsafe` and then `extern`, once each, as in
Rust (A.5, E44). The compiler took the two in any order, any number of
times, and wrote them as they were, for rustc to refuse in its own words at
the generated line. It now refuses them and says what to write (`ty.rs`
around line 147), as it does for the forms of C19. Test:
`what_is_not_rustim_is_reported_by_rim` in `crates/rustim/tests/golden.rs`.

### C53. A braced const argument that starts with `-` loses its braces

- [x] fixed: *Keep the braces of a const argument that is more than a negative literal*

*(Found in the fifth round, by the corpus test: two items of `time` that `rim import` kept as Rust because they translated to invalid Rust, 2026-12-14.)*

```
pub type Minutes = ri8[{ -(Minute.per_t[i8](Hour) - 1) }, { Minute.per_t[i8](Hour) - 1 }]
```

A const argument in braces is any expression (A.5), and Rust takes one
without braces only when it is a literal or a negative literal. The
compiler wrote every unary expression without them: `Grid[{ -N }]` came
out as `Grid<-N>`, `{ -(2 - 1) }` as `-(2 - 1)` and `{ not ready }` as
`!ready`, which rustc does not parse, in a type and after `::[` alike.
Cause: `const_arg` in `emit.rs` (around line 2147). Now only `-` before a
literal goes without braces. The model gives `Grid` the arguments `{-N}`
and `{-(2 - 1)}` too. Test: `tests/generated/C53.rim`. The two items of
`time` are now written as Rustim.

## R: valid Rustim, rejected

### R1. `union` inside a function body or a single-file program

- [x] fixed: *Read a union inside a body or a single-file program*

`union Bits` with fields inside `fn main()`, or at the top of a script,
gives "expected the end of the line, found `Bits`". At the top of a file it
works. Cause: `at_item_keyword` in `parser/expr.rs` (around line 92) has no
`union`.

### R2. `safe static` and `unsafe static` in an `unsafe extern` block

- [x] fixed: *Read safe and unsafe statics in an unsafe extern block*

`safe static X: i32` gives RIM0008, `unsafe static` gives "expected `fn`,
found `static`". A.4 allows `[function_modifiers] "static"`. Cause:
`parser/item.rs` around lines 136 and 169-198.

### R3. `e@Err(_)` without spaces is read as an attribute

- [x] fixed: *Read `@` right after a name as a binding*

In a match arm, `e@Err(_) -> 1` gives "expected `->`, found an attribute".
Patterns are Rust's (spec 8). Cause: `lexer.rs` around line 826; `@` right
after a name is a binding, not an attribute.

### R4. A UTF-8 byte order mark at the start of a file

- [x] fixed: *Read past a byte order mark, and keep it when formatting*

A file that starts with U+FEFF gives RIM0001 "unexpected character". rustc
accepts it in a `.rs` file, and some editors on Windows write it.

### R5. A comment after a `rust` or `macro_rules!` header

- [x] fixed: *Read `rust` as a name unless deeper lines follow, and keep comments on raw headers*

`rust // c` and `macro_rules! one // c` give RIM0008; `m! // c` works. A.2:
comments may stand between any two tokens. Cause: `lexer.rs` around line
364 compares the whole line, and around line 1058 wants nothing after the
name.

### R6. `match` with an `if ... then ... else ...` head inside brackets

- [x] fixed: *Let a match inside brackets take its arms after an if-then head*

Inside brackets, `match if c then a else b` followed by deeper arms gives
RIM0002 "expected indented match arms"; outside brackets it works. Cause:
`then` clears `opener` in `lexer.rs` (around line 931).

### R7. Nested block comments in macro bodies and `rust` blocks

- [x] fixed in macro bodies: *Read raw strings and nested comments in a macro body or an attribute as Rust does*
- [x] fixed in `rust` blocks: *Keep a rust block going through the lines of a block comment*

`capture_balanced` does not nest `/* */`, so a `)` in an inner comment
closes the macro body (RIM0004); A.2 says these comments nest. In a `rust`
block, a block comment over several lines ends the block when one of its
lines starts left of the block.

### R8. `{ name }` with spaces in a format string

- [x] fixed: *Keep the places of explicit format arguments when code is interpolated*

`println("{ n + 1 }")` works, `println("{ name }")` gives rustc's "invalid
format string": a plain name is kept inline without trimming its spaces.
Cause: `emit.rs` around line 2611.

### R9. False errors inside a lazy comprehension

- [x] fixed: *Leave an async block, a loop or a labeled block in a lazy comprehension what is theirs*

`(async move fetch(u).await for u in urls)` gives RIM0014, "`.await`
cannot be used in a lazy comprehension", but the `.await` belongs to the
async block. A `loop` whose `break x * 2` is the element gives the `break`
error, and so would a labeled `do` block. Cause: `in_lazy` in `emit.rs`
(around lines 992-1009) is not reset for async blocks, loops and labeled
blocks.

### R10. `rim fmt` refuses a file with `!` (the never type) before `=` or `=>`

- [x] fixed: *Format the never type before `=` and `=>` without joining them*

`fn never() -> ! = panic("x")`, `let f = () -> ! => panic("x")` and
`let x: ! = ...` make `rim fmt` fail with RIM0020 ("formatting would change
the code here"), so the whole file is never formatted. `rim import` writes
this form, so a fresh import fails `rim fmt --check`. Cause: `!` after `->`
or `:` is taken as a prefix operator (`fmt.rs` around line 446) and joined
to `=` (`fmt.rs` around line 228), which reads as `!=`.

### R11. Constructs the grammar of Appendix A allows and the parser rejects

- [x] fixed: *Take the constructs of Appendix A that the parser turned away*

- a macro call in a struct body (`type_member` includes `macro_invocation`);
- a `rust` block in a struct body (`type_member` includes `item`);
- `macro_rules! m ( ... );` and `[ ... ];` (`token_tree`);
- `Container[Item[u8] = bool]` (`type_binding` with type arguments);
- `S { @cfg(unix) a, b }` in a pattern (attributes on field patterns);
- `fn(@cfg(unix) x: u8)` as a type (attributes on parameters);
- `@doc = "..."` with a string over several lines (`lexer.rs` around line
  1008 reads to the end of the line);
- `type Item[a]: Sized where Self: a = &a u8` (a `where` before `=`).

Either the parser takes them or the grammar loses them.

### R12. A range is refused at the head of `if`, `while` and `match`, and in a guard

- [x] fixed: *Read a range at the head of if, while and match, in a guard, and after let*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let a = match 1..=5      // RIM0002: expected indented match arms, found `..=`
  r -> r.count()
let b = if let r = 0..n then r.len() else 0
```

Appendix A: a condition is an expression, and a range is one
(`range_expression`). `let r = ..5` and `for x in ..5` are read. At the head
of `if` (`if ..1 then`), `while` and `match`, after the `=` of `if let`, and
in a match guard, a range is refused, with RIM0001 or RIM0002. Cause: the
parser reads these with `binary(0)` (`parser/expr.rs`), which is above
ranges. After `if let ... =`, rustc stops before `..` too: there the range
needs parentheses in Rust.

### R13. Quotes and literal braces are misread in a string inside the braces of a string

- [x] fixed: *Read the literals in the braces of a format string whole* (the
  tree-sitter grammar read them the same way)

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("{'"'..="a \" b"}")    // RIM0006: unterminated string literal
println("{f"{'"'}"}")           // RIM0005: unterminated string literal
println("{f"{"a \" b"}"}")      // RIM0006: unmatched `}`
let s = f"{f"{f"}}"}"}"          // RIM0004: unmatched `}`
```

Spec 9: the code inside the braces may contain string and character
literals of its own. One string deep, `'"'` and `"a \" b"` are read right,
unless both are in the same braces. In a string one level further in, a
quote in a character literal, an escaped quote or `}}` is misread. Cause:
the lexer, the emitter and the reading of Rust's `\"` spelling each read
the braces their own way, none of them read a format string in the braces
as one, and that last took the quote of `'"'` for the start of a string.

### R14. A closure with a return type is refused in a guard, even in parentheses

- [x] fixed: *Read a closure with a return type in brackets in a match guard*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
match n
  _ if (() -> bool => n > 1)() -> 1    // RIM0001: expected `)`, found `->`
  _ -> 0
```

The closure's `->` is taken for the arm's, though a parenthesis is still
open. Appendix A: a guard is a `condition`, and may hold any expression;
spec 13 rules out only a closure with a return type *directly* inside a
guard. Cause: the parser's guard flag held in every bracket of the guard.

### R15. A local named `union` is refused at the start of a line before `as`

- [x] fixed: *Read union as a name before a keyword* (the tree-sitter
  grammar read it the same way)

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn widen(union: i32) -> i64
  union as i64    // RIM0001: expected a name, found `as`
```

`union` starts a union only when a name follows it, and `as` is a keyword.
`union = 2`, `union[0]`, `union(1)` and `union.len()` are read.

### R16. `{}` after a path is refused in the head of `for`, `if` and `while`

- [x] fixed: *Read {} after a path as a struct literal in a head, but where it ends a match with no arms*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
struct Marker {}

for _ in Marker {}                 // RIM0002: expected an indented block, found `{`
  count += 1
if let _ = [1; Marker {}] and ok   // RIM0001: expected `]`, found `{`
  count += 1
```

Spec 7: braces after a path are a struct literal when they hold fields, and
`{}` is one of the forms; a struct literal in a head is wrapped in
parentheses for you. Only `match never {}` takes `{}` for something else:
the block of a match with no arms. Cause: the parser read `{}` as that
block in the head of every `if`, `while`, `for` and `match`, inside
brackets too. Now `{}` ends the head of a `match` only when no arms follow
it: `match Marker {}` with arms under it matches on a `Marker {}`.

### R17. An item after `@name = value` on its line is refused

- [x] fixed: *End the value of @name = value after one expression*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
@must_use = "why" fn f1() -> i32 = 1   // RIM0001: expected an item, found the end of the file

fn f2()
  @doc = "z" let b = 2                // #[doc = "z" let b = 2]
```

Appendix A: an attribute is `"@" attribute_path [ "(" TOKENS ")" | "="
expression ]`, and a line is `{ attribute [ NEWLINE ] } statement`, so
what the attribute belongs to may follow it on its line, as it does after
`@inline`. The compiler took the rest of the line as the value: it refused
the item, field, member or match arm after it, and took a statement into
the attribute, which Rust then refused. Cause: `attr_value_end` in
`lexer.rs` read to the end of the line or a comment. Now the value ends
after one expression: an operand with what touches it (`.name`, a call,
`!(...)`, an index, `?`), joined to the next only by a binary operator.

### R18. A test with an attribute is refused in a single-file program

- [x] fixed: *Read a test with an attribute in a single-file program*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("hi")

@should_panic
test "boom"            // expected the end of the line, found a string
  panic("x")
```

A single-file program reads a line at the top as an item when it starts
with an item's keyword, and as a statement of `main` when not. `test` was
not one of those keywords: a test was read as an item only when it began
its line, so one with an attribute or a doc comment above it was read as a
statement. Now `test` followed by a string begins an item, in a program
and in a block, where it is the error of S18.

### R19. A range with no end is refused before `|>`

- [x] fixed: *Let a range with no end stand before a pipe*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn f(x: i32) -> i32 = x.. |> first    // expected an expression, found `|>`
```

`|>` binds looser than every other operator, ranges included, so
`x.. |> first` is `first(x..)`. After `..` the compiler read an end
whenever the next token could start an expression, and took `|>` for one.
Now `|>` ends the range, also when it starts the next line.

### R20. A pipe is refused in a guard, and in a comprehension's clauses, and takes a `let` for its value

- [x] fixed: *Read a pipe in a guard, a let condition and a comprehension's clauses*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
Some(n) if &n |> even -> n            // expected `->`, found `|>`
if let Some(n) = o |> id then n       // `let` cannot be used as a value
(x for x in v |> twice if &x |> even) // expected `)`, found `|>`
```

A guard, a condition and the clauses of a comprehension each take an
expression, and a pipe is one. The compiler read a pipe after the
condition of `if`, `while` and `for` and after the scrutinee of `match`,
but not after a guard or a clause of a comprehension. After the value of
a `let` in a condition it read none either, so the pipe that `if` reads
took the whole `let` for its value: `id(let Some(n) = o)`. Each place now
reads a pipe. In a `let`, the pipe ends before `and` and `or`, as the
value does: `if let Some(n) = o |> id and n > 0`.

### R21. A range is refused in a comprehension's `if` clause, or ends the clauses

- [x] fixed: *Read a comprehension's if clause as a condition*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
vec(x for x in xs if lo..hi |> within(x))
(1 for _ in xs if ..=1)          // expected an expression, found `..=`
```

The `if` clause of a comprehension was read as an operation, which takes
no range, though A.7 gives it a `condition`, as `if` has. A range at its
start was refused. One after a value ended the clauses, and then took the
whole comprehension for its start. The clause is now read as `if` reads
its condition. Test: `tests/generated/R21.rim`.

### R22. A `let` chain is refused as one of several `if` clauses of a comprehension

- [x] fixed: *Let a let chain be one of several if clauses of a comprehension*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
vec(n for o in os if let Some(n) = o and n > 0 if n < limit)
(o for o in os if floor > 0 if let Some(n) = o and *n > floor)
```

`if` clauses in a row are one condition, joined with `&&`. Each clause
but a lone `let` went into parentheses, and a chain with a `let` in it
was refused there: "`let` cannot be used as a value". A chain with a
`let` now joins the condition as it is. Test: `tests/generated/R22.rim`.

### R23. `return`, `break` and a range with no end take a comprehension's next clause for their value

- [x] fixed: *End return, break and a range before a comprehension's next clause*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
vec(if x > 0 then x else return for x in xs)   // expected an indented block
vec(i.. for i in 0..n)
(x for x in if c then v else return if x > 1)
```

Spec 7 says that in a comprehension, `for` and `if` after a complete
expression are clauses. A `return` or `break` with no value, and a range
with no end, took the `for` after the element, or the `for` or `if` after
a clause, for the start of their value, and then found no block for it.
A range already ended before a clause after the first; none of them did
before the first `for`, where the parser did not yet know it was in a
comprehension. Each now ends where a clause begins, in `rim` and in the
tree-sitter grammar, where `return` and `break` without a value take the
way a range with no end already had. Test: `tests/generated/R23.rim`.

### R24. A loop label in the braces of a format string is not known there

- [x] fixed: *Read the code in a format string's braces with the loop labels in scope*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
outer: for row in rows
  ... f"{continue outer}"            // unexpected text after expression
checked: do
  println("negative{break checked "bad"}")
```

The code in the braces of a format string is parsed on its own, when the
string is written out, with what the file declares and the lifetimes in
scope. The loop labels were missing, and the parser tells `break outer`
from `break value` by the labels it knows. So `{continue outer}` was
refused, and in `{break checked}` the label became the value of the
`break`, which Rust did not take. The code is now read with the labels in
scope where the string is: those of the loops and labeled blocks around
it, in the same function. Test: `tests/generated/R24.rim`.

### R25. A range with `..=` stops before an `if` that is its end

- [x] fixed: *Make a range with ..= take its end*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
vec(x for x in 1..= if all then 10 else n)     // expected an expression, found `then`
let r = 1..=                                   // taken, and written as `1..=;`
match x
  1..= -> 1                                    // the same, in a pattern
```

A range with `..=` has its end, as in Rust (E26). The parser let it go
without one, as after `..`. In a comprehension, where an `if` after a
complete expression starts a clause, it then stopped before an `if` that
was the end, and refused the program. With no end at all, `1..=` was
taken, in an expression or a pattern, and gave Rust that has no such
range (E0586). The end is now read after `..=` whatever follows, and its
absence is an error; the tree-sitter grammar gives a range pattern with
`..=` its end too. Test: `tests/generated/R25.rim`, and two errors in
`golden.rs`.

### R26. A comprehension's clauses reach into the brackets inside them

- [x] fixed: *Keep a comprehension's clauses out of the brackets inside it*

*(Found in the fifth round, by hand, while the model was taught where a clause ends, 2026-12-13.)*

```
vec(x for x in xs if below(x, ..if strict then 10 else 20))   // expected `)`, found `if`
vec(row[0] for row in rows if row[..if all then row.len() else 1].iter().all(...))
```

Spec 7 makes `for` and `if` after a complete expression the next clause
in a comprehension's own brackets. The parser knew it was in a clause
from a flag that only the first item in parentheses and the first
argument of a call cleared. In a call's later arguments, a tuple's later
items, an index, an array, a struct literal and `matches(...)`, the flag
stayed set, so `..`, `return` and `break` stopped before an `if` that
was their operand, and the program was refused. Every bracket now clears
the flag for what it holds. Test: `tests/generated/R26.rim`.

### R27. In a closure shorthand, a `.` in a format string's braces is refused

- [x] fixed: *Read a dot in a format string's braces as the shorthand's parameter*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
users.iter().map(.name.clone() + &f" ({.age})")
// in `{.age}` of this format string: expected an expression, found `.`
```

Spec 7 makes every `.` in a shorthand that stands where a value is
expected its parameter, and the code in a format string's braces is such
a place. That code is parsed on its own when the string is written out
(R24), and the parser knew nothing of the shorthand around it, so the
dot was refused there. It is now read as the parameter, `it.age`, in a
shorthand, and still refused outside one. A positional argument after
the string is an argument of a call, so `format("{}", .age)` stays a
closure of its own. Test: `tests/generated/R27.rim`.

### R28. After `move`, a comprehension's element is read as a shorthand of its own

- [x] fixed: *Read a comprehension's element after move as no shorthand of its own*

*(Found in the fifth round, by hand, while the model was taught the closure shorthand, 2026-12-13.)*

```
orders.iter().map(.qty + sum_of(move .price * d for d in days.iter()))
// the element of a comprehension cannot be a `.name` shorthand
```

Spec 7 makes a call argument that starts with `.` a closure, and every
other dot in a shorthand that stands where a value is expected its
parameter. An argument that starts with `move` is a comprehension, and
its element does not start the argument; but the parser read the element
as an argument still, so a dot there began a shorthand of its own, which
the element of a comprehension cannot be, and the program was refused.
After `move` the element is now read as any value is: in a shorthand
around, `.price` is its parameter, and outside one the dot is refused.
Test: `tests/generated/R28.rim`.

### R29. A trailing closure in the parentheses of `matches` or of a macro call is refused in a head

- [x] fixed: *Read a trailing closure in the parentheses of matches or a macro in a head*

*(Found in the fifth round, by the generated programs, 2026-12-13.)*

```
if matches(apply(n) x => x * 2, 0..=10)        // refused, RIM0016
match twice!(apply(n) x => x + 1)               // refused, RIM0016
```

A trailing closure cannot stand in the head of `if`, `while`, `for` or
`match`, where its block could not be told from the body, but inside
parentheses there it is fine (spec 7). `rim` let it in the parentheses
of a call and in parenthesized expressions, but not in those of
`matches`, which it reads apart since its second argument is a pattern,
nor in those of a macro call: both were refused as if the closure stood
in the head itself. Brackets and braces are not parentheses, and there
the closure is still refused, as the spec says. Test:
`tests/generated/R29.rim`.

### R30. A macro called with a path among the members of a type is read as a field or a variant

- [x] fixed: *Read a macro called with a path among the members of a type*

*(Found in the fifth round, by the generated programs, 2026-12-13.)*

```
struct Counter
  n: u32

  fn get(self) -> u32 = self.n
  lazy_static.lazy_static! { static ref ZERO: u32 = 0; }   // refused
```

A type body takes macro calls among its members (A.4), and the path of a
macro is written with dots like any other (spec 9). `rim` took a line
for a member only when it started with a word and `!`, so a macro named
by a path was read as a field or a variant: "expected `:`", or "fields
must come before methods" after a method. Any path now starts a member.
Test: `tests/generated/R30.rim`.

### R31. A `}` in a comment ends the braces of a format string

- [x] fixed: *Read a comment in the braces of a format string whole*

*(Found in the fifth round, by the generated programs, 2026-12-13.)*

```
fn show(x: i32) -> String = f"{json! { [x /* } */] }}"     // refused
```

The code in the braces of a format string is ordinary code (spec 9), and
a comment may stand between any two of its tokens (A.1). `rim` read past
the literals in the code to find the `}` that closes it, but not past
comments, so a `}` in one closed the braces: "unclosed delimiter", or
"unterminated block comment" for `{x /* } */}`. A comment there is now
read whole, and a `:` in it starts no format spec. Test:
`tests/generated/R31.rim`.

### R32. A block comment after `rust` or a macro's `!` loses the block

- [x] fixed: *Read a block comment after rust and after a macro's !*

*(Found in the fifth round, while the model was taught comments, 2026-12-14.)*

```
fn four() -> i32
  rust /* in Rust */
    let two = 2;
  2 * 2
```

A comment may stand between any two tokens (A.1), and so before the end
of the line that opens a `rust` block, a macro body written as an indented
block, or `macro_rules!` with its rules below. A line comment there was
read, and a block comment was not: the lines below were taken for Rustim,
which gave "expected an item" or "unexpected indentation". Any comments
that close on the line may now follow, of either kind. Test:
`tests/generated/R32.rim`.

### R33. Inside brackets, an `if` whose condition holds `if ... then` loses its `else` block

- [x] fixed: *Open the else block of an if whose condition holds a one-line if*

*(Found in the fifth round, while the model was taught blocks inside brackets, 2026-12-14.)*

```
fn pick(c: bool, a: i32, b: i32) -> i32
  clamp(if if c then a > b else b > a
    a
  else
    let d = b - a
    d * 2
  , 100)
```

Spec 2: inside brackets, `else` opens its block when the next line is
deeper, and only the one-line `if c then a else b` opens none. The lexer
noted the `then` of the condition and still held it after the block of
the `if`, so the `else` below was taken for the one-line form's and
opened nothing: "`let` cannot be used as a value". An `if` that opens its
block is now done with its condition (`lexer.rs` around line 722).
Test: `tests/generated/R33.rim`.

### R34. A one-line closure body is refused when code follows a string over several lines

- [x] fixed: *Read a string over several lines as part of the line it starts on*

*(Found in the fifth round, while the model was taught strings over several lines, 2026-12-14.)*

```
fn lengths(names: Vec[String]) -> Vec[usize]
  let all = names.iter().map x => "Dear
  ".len() + x.len()
  all.collect()
```

The one-line body of a trailing closure is an expression that stays on
the line (spec 7). The parser compared the line each token starts on with
the arrow's, so the `.len()` after the string was on a second line: "a
trailing closure with a one-line body ends on that line". The lexer
already read a string over several lines as part of the line it starts
on, for indentation and for blocks inside brackets. The parser now does
the same (`expr.rs` around line 985), and spec 2 says so. Test:
`tests/generated/R34.rim`.

### R35. A line of only a block comment is laid out as code

- [x] fixed: *Read a line of only comments as no line of code*

*(Found in the fifth round, while the model was taught strings over several lines, 2026-12-14.)*

```
fn area(w: f64, h: f64) -> f64
  let a = w * h
      /* in square metres */
  a
```

"unexpected indentation", at the comment. To the lexer a line of only
`// ...` was no line of code, whatever its indentation, but a line of only
`/* ... */` was one: it could not be deeper than its block, and a line less
deep ended the blocks it left, so a block went on after `// note` and not
after `/* note */`. Tree-sitter read both as comments. A line that holds
only comments, a block comment over several lines included, is now no line
of code (`lexer.rs` around line 680), and spec 2 says so. Test:
`a_line_of_only_block_comments_is_ignored_too` in
`crates/rustim/src/lexer.rs`.

### R36. `match x |> f {}` is refused

- [x] fixed: *Read the {} that ends a match head as its block after a pipe too*

*(Found in the fifth round, while the model was taught `match` with no arms, 2026-12-14.)*

```
pub fn into_ok(r: Result[i32, Never]) -> i32
  match r
    Ok(n) -> n
    Err(e) -> match e |> absurd {}
```

"the right side of `|>` is a function name or a call of one". After a path,
`{}` is a struct literal, in the head of a `match` too, and `rim` took a
`{}` that ends the head, with no arms after it, for the `match`'s own block
only when the head could be read with the literal in it, as in `match never
{}`. Here the literal was `absurd {}`, which no pipe can call. The spec said
nothing of this `{}`. It now says that a `{}` that ends the head of a
`match`, with no arms after it, is the `match`'s block, and that the head
goes on as far as it can. A head that cannot be read with the literal is
now read again with each `{}` of its line as the block, until one ends the
head with no arms under it (`expr.rs` around line 1225). Test:
`tests/generated/R36.rim`.

### R37. A continuation line that starts with a block comment is refused

- [x] fixed: *Read what a line starts with after the comments at its start*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
fn count(xs: Vec[i32]) -> usize
  xs.iter()
    /* all */ .count()
```

A line that starts with `.`, `and`, `or`, `where` or `|>` continues the line
above (spec 2). The lexer looked at the first characters of the line,
comments included, so this line started with `/*`, and being deeper than
the statement, it was read as a block that nothing opened: RIM0002,
"unexpected indentation". Tree-sitter, whose scanner skips the comments
first, read it as one statement. The lexer now looks past the block
comments that start a line (`lexer.rs` around line 782), and spec 2 says
that what a line starts with is its first code, after any comments. The
generated programs now put a comment at the start of a continuation line
now and then. Test: `tests/generated/R37.rim`.

### R38. A `\u{...}` escape in a format string is read as a placeholder

- [x] fixed: *Read a unicode escape in a format string as one character*

*(Found in the fifth round, by the corpus of the most downloaded crates: unicode-width's tests and cc, 2026-12-14.)*

```
fn f(c: char) -> String = format("\u{17D2}{c}")
```

was refused: "in `{17D2}` of this format string: `D2` is not a suffix of
a number" (RIM0006), and so was `"\u{1f}..."`, so `rim import` kept such
items as Rust. In Rust an escape is one character before the string is
read as a format string. Cause: the emitter's reading of a format string
(`emit.rs` around line 3452) took a backslash and the one character after
it for the escape, and the braces of `\u{...}` for a placeholder. It now
takes the escape whole (`unicode_escape_len` in `lexer.rs`), and so does
the lexer where it finds the end of a format string (around line 342),
which read the braces as code, though without harm. Spec 9 now says that
an escape is one character, braces and all, and the model writes such
escapes in format strings. Test:
`a_unicode_escape_in_a_format_string_is_one_character` in
`crates/rustim/tests/golden.rs`, and `tests/generated/R38.rim`.

## B: robustness

### B1. The nesting limit (RIM0019) is not applied everywhere

- [x] fixed: *Count use groups, bounds in parentheses, `?` types, pipes and assignments toward the nesting limit*

`use a.{a.{...}}`, bounds in parentheses `T: ((...Clone...))`, `u8???...`,
`x |> g |> g ...` and `a = a = ...` are not counted: a thousand `?` are
accepted, and tens of thousands make plain `rim emit` overflow its stack
while it formats the Rust (exit 134; `--raw` works). Spec 13: past 100
levels or 800 links, RIM0019. Causes: `use_tree` (`parser/item.rs` around
line 213), `bound()` (`parser/ty.rs` around line 374), the `?` loop
(`parser/ty.rs` around line 22), `pipes()` (`parser/expr.rs` around line
179), and the right side of `=` (`parser/expr.rs` around line 169).

### B2. `rim emit` waits for rustfmt without a limit

- [x] fixed: *Give rustfmt ten seconds a file, then format in-process*

A 400-stage pipe makes 400 nested calls, and rustfmt takes minutes on it;
`rim emit` waits (`prettify` in `project.rs`, around line 587). With
`--raw`, or without rustfmt, it takes 0.01 s. `rim eject` formats the same
way.

### B3. Many strings inside one bracket are read in quadratic time

- [x] fixed: *Keep the open brackets while lexing, to find a format string's place at once*

An array of 20,000 strings takes 9.3 s to translate; the same array of
numbers takes 0.19 s. Cause: `in_format_position` in `lexer.rs` (around
line 667) scans back to the opening bracket for every string after `,` or
`(`.

### B4. A panic in the compiler stops the language server

- [x] fixed: *Keep the language server, rim fmt and the playground going past a panic*

No call of the compiler in `rim lsp` (or `rim fmt`, or the playground's
WebAssembly module) is guarded with `catch_unwind`. None is known to panic
today, but one that does takes the editor's server down while the user
types, and leaves the playground's module trapped.

### B5. Panic messages printed for caught panics, and a panic on a closed pipe

- [x] fixed: *Print nothing for a caught formatter panic or a closed pipe*

When rustfmt fails on a raw body and prettyplease panics, the panic is
caught (`project.rs` around line 593) but its message is still printed; the
output is right and the exit is 0. `rim emit file | (exit 0)` panics with
"failed printing to stdout: Broken pipe".

### B6. A character that is not ASCII in an attribute panics the compiler

- [x] fixed: *Emit an attribute with a character that is not ASCII instead of panicking*

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. The fuzz test at `RIM_FUZZ=300000`, seed 0x5EED, fails on five cases.)*

```
@de名rive(Debug, Clone, Copy)
pub struct Vec2
  pub x: f64
```

`rim emit` panics: "start byte index 3 is not a char boundary; it is
inside '名'". So does any attribute with such a character outside a
string: `@derive(😀ebug)`, `@serde(rename_allé = "camelCase")`. Cause:
`rim_paths_to_rs` in `emit.rs` (around line 344) walks the attribute's
bytes, and at each one slices the text to look for `path`. It came with
`c87c738`, after the last commit CI tested.

### B7. Nested generic arguments take time that doubles with each level

- [x] fixed: *Read nested generic arguments once*

*(Found in the fifth round, by the corpus of the most downloaded crates: typenum's constants, 2026-12-14.)*

```
pub type U9223372036854775808 = UInt[UInt[UInt[UInt[ ... 64 levels ... ], B0], B0], B0]
```

`rim import` of typenum's `src/gen/consts.rs` never ended: compiling each
level of `[...]` in a type took twice as long as the level inside it,
0.43 s at 20 levels, and typenum's powers of two nest 64 deep. So did
`xs[xs[xs[0]]]` and generic arguments in a value,
`size_of[Wrap[Wrap[u8]]]()`. Cause: `generic_binding` (`parser/ty.rs`
around line 257) read each argument that starts with a name and `[` to see
whether `=` follows (`Item[u8] = T`), and when it did not, the argument
was read again as a type, and so on at each level; `try_generic_args`
(`parser/expr.rs` around line 602) read `[...]` after a lowercase name as
generic arguments before reading it as an index. Both now look for the
bracket that closes it and what follows (`closing`, `parser/mod.rs`), and
read the arguments once. Test: `nested_generic_arguments_in_linear_time`
in `crates/rustim/tests/speed.rs`.

### B8. An attribute's `=` with no value after it is taken

- [x] fixed: *Refuse an attribute's `=` with no value after it*

*(Found in the fifth round, by the fuzz test once its seeds took in the programs of `tests/generated/`, 2026-12-14.)*

```
@allow==(unused_mut) let mut w = v.iter().copied().collect[Vec[_]]()
```

`rim fmt` wrote `@allow= = (unused_mut)`, and one more space after the
first `=` each time it ran again: the lexer read `@allow=` as an attribute
with an empty value, and took the spaces after the `=` into it. The
compiler took `@must_use =` at the end of a line too, and wrote
`#[must_use = ]`, which is no Rust. Cause: `attr_value_end` in `lexer.rs`
(around line 1446) went on as if an operand stood where none started. Now
a value missing after `=`, or after an operator, is an error: "the value
of an attribute is missing after `=`". Test: three rows of
`what_is_not_rustim_is_reported_by_rim` in `crates/rustim/tests/golden.rs`.

## T: the rim tool

### T1. `rim test` and `rim bench` print each diagnostic two or three times

- [x] fixed: *Show each of rustc's messages once in rim test and rim bench*

A warning in a library with tests is printed twice in Rustim spelling (once
for the library and once for its test build, where cargo prints it once
with "(1 duplicate)"), and a third time from the second cargo run, with the
line of Rust (`let unused = 5;`, `#[warn(unused_variables)]`). Errors are
not merged either. Cause: `main.rs` around lines 239-301.

### T2. Backtrace frames in `rim test` and `rim bench` are not mapped

- [x] fixed: *Map the frames of a test's backtrace, named from its package's directory*

With `RUST_BACKTRACE=1`, the `panicked at src/lib.rim:7:13` line is mapped
but the frames say `at ./src/lib.rs:14:21`. Spec 12 says backtraces are
rewritten. Cause: `leads_to_shadow` in `project.rs` (around line 94)
resolves `./` against rim's directory, and cargo runs test binaries from
`target/rim/<package>`.

### T3. Files beside the members of a workspace are missing from the shadow copy and from `rim eject`

- [x] fixed: *Carry over what is beside the members of a workspace*

With `members = ["crates/*"]` and `crates/data/words.txt`, a member's
`include_str!("../../data/words.txt")` fails: `couldn't read`. Neither
`target/rim/crates/` nor the ejected workspace has `data/` (or a
`crates/README.md`). Spec 12: everything else is linked. Cause:
`project.rs` around line 811 makes a directory that holds a package a real
directory and does not carry its other entries.

### T4. `rim eject` and `rim publish` write absolute paths for path dependencies

- [x] fixed: *Name a path dependency from where an eject or a package to publish is*

`hr = { path = "../hr" }` (a plain Rust package) becomes
`hr = { path = "/Users/.../hr" }` in the ejected manifest and in
`target/rim-publish/Cargo.toml`. The crate is then not movable, and a
published crate's `Cargo.toml.orig` would carry the author's home
directory. Cause: `project.rs` around line 1040.

### T5. An edition `rim` does not know is not handled as the spec says

- [x] fixed: *Stop at an unknown edition before reading a file, in every command*

With `edition = "2"`, `rim build` first reads every file by edition 1 and
reports its syntax errors, then the edition error. `rim fmt` does not look
at the edition at all and rewrites the files. Spec 12: stop with an error
and compile nothing. Cause: `check_edition` runs in `manifest()` after
`sources()` (`project.rs` around line 642); `Cmd::Fmt` never checks.

### T6. `rim run` ignores `default-run`

- [x] fixed: *Run the default-run program, as cargo run does*

With `default-run = "tool"` and a `src/bin/tool.rim`, `rim run` runs the
package's own binary; `cargo run` runs `tool`. Cause: `main.rs` around line
235 falls back to the package's name.

### T7. `rim cargo add <name> --path <dir>` fails when `<dir>` is a Rustim package

- [x] fixed: *Point cargo add at the Rust copy of a Rustim package*

`rim cargo add -p app geo --path crates/geo` fails: "no targets specified
in the manifest", because cargo is pointed at the real directory, which has
no `.rs` files, and not at its shadow copy. Writing the dependency by hand
works. Cause: `main.rs` around lines 488-494.

### T8. `--path` after an option of cargo is passed to cargo

- [x] fixed: *Keep rim's --path when it comes after an option of cargo's*

`rim test --lib --path x` looks for the project in the current directory;
`rim publish --dry-run --path x` the same. Cause: the arguments that take
cargo's options use `allow_hyphen_values` / `trailing_var_arg` (`main.rs`
around lines 99 and 145).

### T9. `rim test --doc` fails

- [x] fixed: *Build the library for rim test --doc, which cannot be built alone*

"Can't skip running doc tests with --no-run": the build step always adds
`--no-run` (`main.rs` around line 244).

### T10. Some names of single-file programs cannot be run

- [x] fixed: *Run a single-file program whose name cargo keeps for itself*

`rim run build.rim` (and `deps.rim`, `examples.rim`, `incremental.rim`)
fails with "the binary target name `build` is forbidden". The binary's
name in the cache should not be taken from the file as it is (`main.rs`
around line 601).

### T11. `rim new` makes packages that cargo rejects

- [x] fixed: *Refuse in rim new the names that cargo new refuses*

`rim new "a b"`, `rim new my.app` and `rim new 1abc` exit 0, and the
package does not build. `cargo new` refuses these names.

### T12. `rim cargo build --message-format=...` fails

- [x] fixed: *Give cargo's messages in the form a rim cargo command asks for*

"cannot specify two kinds of `message-format` arguments", because rim adds
its own (`cargo.rs` around line 24).

### T13. `rim build`, `run`, `check` and `clippy` take none of cargo's other options

- [x] fixed: *Take cargo's options in rim build, check, clippy and run*

`--features`, `--example`, `--all-targets`, `--target` are refused ("unexpected
argument"), where `rim test` takes cargo's options. Only `rim cargo build
--features x` gets there.

### T14. Deleting `Cargo.lock` does not resolve the dependencies again *(not re-checked)*

- [x] fixed: *Resolve the dependencies again when Cargo.lock is deleted*

The shadow copy's old lock is used and copied back. Cause: `generate` copies
the lock only when it exists (`project.rs` around line 656), then
`sync_lock` writes it back.

### T15. The relay misses rewrites across its 8 KB reads *(not re-checked)*

- [x] fixed: *Hold back a line cut inside the name of a generated file*

A program that writes 50,000 lines of `at src/main.rs:2:1` at once had 60
left unmapped. Cause: `relay.rs` around line 25 lets out a partial line
when it holds no `.rs` yet, such as a read that ends in `src/main.r`.

### T16. Backtrace frames are not mapped when the path to the project has a space *(not re-checked)*

- [x] fixed: *Map backtrace frames when the path to the project has a space*

Cause: `in_path` in `project.rs` (around line 90) excludes `' '`.

### T17. A single-file program whose last statement never returns gets a warning about generated code *(not re-checked)*

- [x] fixed: *Leave Ok(()) out of a single-file program whose last statement never ends*

After `std.process.exit(42)` or `panic(...)`, rustc warns "unreachable
expression" at the `Ok(())` that rim added, in Rust spelling.

### T18. The language server reports errors in single-file programs *(not re-checked)*

- [x] fixed: *Read a file in no package as a single-file program in the language server*

A file that `rim run` takes gets RIM0008, and no outline. The server always
compiles a file as part of a project (`lsp.rs` around lines 598 and 943).
A `.rim` file outside any package could be read as a single-file program.

### T19. `@path = "other/q.rim"` on a `mod` is not rewritten *(not re-checked)*

- [x] fixed: *Point @path on a module at the generated file*

rustc then says `couldn't read src/other/q.rim`; it should read the
generated `.rs`.

### T20. Errors about an operator point at the start of the whole expression *(not re-checked)*

- [x] fixed: *Point errors about an operator at the operator*

For E0277 "cannot add", rustc points at the operator; rim points at the
start of `a + 2 + "three"`, and for an expression over several lines at
the wrong line.

### T21. Positions in doc tests become line 1, column 1 *(not re-checked)*

- [x] fixed: *Leave a position outside the generated code as it is*

A position that cannot be mapped falls back to the start of the file
(`unwrap_or_default` in `project.rs`, around line 152). It should be left
as it is.

### T22. An empty `XDG_CACHE_HOME` puts the cache in the current directory *(not re-checked)*

- [x] fixed: *Take an empty or relative XDG_CACHE_HOME as unset*

The XDG rules say an empty value counts as unset (`main.rs` around line
568).

### T23. A program killed by a signal exits 1 without a word *(not re-checked)*

- [x] fixed: *Say when a program is stopped by a signal, and exit as a shell would*

`std.process.abort()` gives exit 1 and no message; the program itself
exits 134 (`relay.rs` around line 61).

### T24. A malformed JSON message stops `rim lsp` *(not re-checked)*

- [x] fixed: *Answer a message that is not JSON with a parse error and go on*

It exits 1; JSON-RPC answers -32700 (parse error) and goes on.

### T25. Messages that name a file in their words are not respelled *(not re-checked)*

- [x] fixed: *Name .rim files where rustc names a generated file in words*

E0601's label says "consider adding a `main` function to `src/main.rs`".

### T26. Paths on Windows *(suspected, from reading the code)*

- [x] fixed: *Make Windows paths plain, follow deletions in copies, and keep whole exit codes* (checked
  with a Windows type-check and unit tests of each path; not run on Windows)

- `fs::canonicalize` gives `\\?\C:\...`, and turning `\` into `/` gives
  `//?/C:/...` (`project.rs` around lines 242 and 1040, `lsp.rs` around
  line 166): path dependencies outside the project, URIs of unopened files,
  and the `rootUri` given to rust-analyzer.
- `link()` copies on Windows, and the cleanup removes only links, so files
  deleted from the project would stay in the shadow copy.
- `code as u8` truncates exit codes.

### T27. On Windows, positions written with `\` are not mapped to the `.rim` files

- [x] fixed: *Map the positions Windows writes, with `\` and with no column, to the .rim files*
  (a backtrace built with MSVC names a line and no column, so its frames
  were left as Rust too; they now name the line of the `.rim` file)

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. Four tests of `e2e.rs` fail.)*

rustc and the programs it builds name files with `\` on Windows, and `rim`
looks for them written with `/`. What is left in Rust's terms:

- a panic's location, from `rim run` and `rim test`: `panicked at
  src\main.rs:5:5` (`a_panic_is_reported_at_the_rim_line`,
  `a_failing_test_is_reported_at_the_rim_line`);
- the positions of `rim cargo build --message-format=short`:
  `src\lib.rs:2:9: warning: unused variable`
  (`rim_cargo_build_takes_a_message_format`);
- a closure in a message: `{closure@src\main.rs:37:13: 37:21}`
  (`rustc_messages_are_shown_in_rustim_spelling`). The `-->` lines of the
  same messages are mapped.

Cause: `relocate` in `project.rs` (around line 156) looks for each
generated file by the name `path_text` gives it, with `/`; all three go
through it (`relay.rs` line 75, `report.rs` line 152). T26 was fixed
without running on Windows.

### T28. The tests of the language server fail on Windows

- [x] fixed: *Send the URIs an editor sends from the tests of the language server*
  (the server was right: with `file:///C:/...` all five tests pass on
  Windows, and a unit test now reads the `file:///c%3A/...` VS Code sends)

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. Four of the five tests of `lsp.rs` fail.)*

`a_single_file_program_is_read_as_one` and
`errors_formatting_and_the_outline` wait 180 s for diagnostics that never
come; `hover_definition_references_and_completion` and
`rename_hints_signatures_imports_and_a_changed_manifest` end with
"rust-analyzer never answered". The URIs the tests send are not URIs:
`uri()` in `crates/rim/tests/lsp.rs` (line 42) writes `file://` and the
path as it is, `file://C:\Users\...\hello.rim`, or `file://\\?\C:\...`
for a canonicalized one. The server may be right: VS Code on the same
machine, in the extension's test, gets its diagnostics, formatting,
outline and rust-analyzer's hover.

### T29. A test of rust-analyzer's answers fails when the machine is busy *(seen once)*

- [x] fixed: *Ask rust-analyzer again in the tests of the language server, as an editor does*
  (not seen again: on Linux, both tests passed five times with every core
  busy and three times during release builds, in 7 to 12 s; every request
  that needs rust-analyzer is now asked again until it is answered)

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. On Linux, while another project compiled on the same machine.)*

`hover_definition_references_and_completion` waits until rust-analyzer
answers a hover, then asks at once for the definition of `shape.name()`,
and rust-analyzer answered `null` (`lsp.rs` line 298). Alone, it passed
twice in 4.1 s; the run that failed took 8.5 s. An answer that needs more
of the analysis than the hover did is not waited for.

### T30. A test of `rim cargo` failed once on Windows *(seen once)*

- [ ] open

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. On Windows, in a full run of `e2e.rs`.)*

`any_cargo_command_runs_on_the_project` failed where it checks that
`rim cargo remove plain` succeeds. It passed in the three other full runs
of `e2e.rs` that day, and alone four times; its message was not kept. Only
the full runs have several cargo processes on one package cache at once.

Not seen again in 20 full runs of `e2e.rs` on Windows on 2026-12-12: eight
with Rust 1.98, eight with 1.100, and four right after `rim` was built
again, when Windows Defender scans the new program. The test prints what
cargo said; if it fails again, keep the whole output.

### T31. The tests of rust-analyzer wait for one the toolchain does not have

- [x] fixed: *Skip the tests of rust-analyzer where the toolchain has none*

*(Found in the third round, while fixing T29, 2026-12-12. On Linux, under Rust 1.94, which has no rust-analyzer.)*

Both tests that need rust-analyzer are skipped where it is not installed,
checked by starting `rust-analyzer --version`. The `rust-analyzer` that
rustup puts on the path runs the one of the toolchain in use; it starts,
and fails where that toolchain has none. The tests then ran, the server's
rust-analyzer exited at once, and each test waited 240 s for an answer
before it failed with "rust-analyzer never answered". The check now asks
that `--version` succeed, as the showcase's test does for rustfmt.

### T32. An inlay hint named a slice where the type is a `Vec` *(seen once)*

- [x] fixed: *Tell the editor when rust-analyzer's inlay hints have changed*

*(Found in the third round: the first `just test` on macOS after these fixes, 2026-12-12, in step 2 of releasing.md.)*

`rename_hints_signatures_imports_and_a_changed_manifest` got the hint
`: [Shape]` for `let all = vec(...)`, where it expects `: Vec[Shape]`
(`lsp.rs` line 404). Twelve runs since all passed: of the test, and of
all of `lsp.rs`, with the rust-analyzer it ran with (Homebrew's, of
2026-10-18), with 1.100's, and without rustfmt. That rust-analyzer names
the type `Vec<Shape>`, in parts the server joins. A likely cause, not
confirmed: `vec!` expands to `<[_]>::into_vec(...)`, and rust-analyzer,
asked before it has resolved `into_vec`, gives the slice. Asking again
until there is an answer (T29) does not help with an answer that is early
rather than empty. An editor would show such a hint until it asked again:
the server does not tell rust-analyzer it takes
`workspace/inlayHint/refresh`, so rust-analyzer never says that its hints
have changed.

When the editor takes the refresh, the server now says to rust-analyzer
that it takes it too, and passes each one on: the editor asks again, and
an early hint is replaced. The test waits for the refresh that comes once
rust-analyzer has loaded the project, and after a hint that is not the
type, for the next one, as an editor does.

### T33. A `.rim` file that the code reads as text is not in the shadow copy

- [x] fixed: *Carry a .rim file that the code reads as text into the shadow copy*

*(Found in the fourth round: porting strsim 0.11.1 and heck 0.5.0 to Rustim, 2026-12-12. Building this workspace with the two ports in place of the crates.)*

`rim test --workspace` fails in this repository: rustim-wasm reads its
sample program with `include_str!("welcome.rim")`, and rustc "couldn't
read crates/rustim-wasm/src/welcome.rim". In the shadow copy a `.rim`
file in `src`, `tests`, `examples` or `benches` is only the `.rs` made
from it (spec 12), and `rim eject` left it out the same way, so the
ejected Rust did not build either.

### T34. `rim emit` and `rim eject` drop blank lines, and add others

- [x] fixed: *Keep the blank lines of the source in the generated Rust, and add none of its own*

*(Found in the fourth round: porting strsim 0.11.1 and heck 0.5.0 to Rustim, 2026-12-12. Comparing the Rust that `rim eject` writes for each import with the crate's own.)*

README.md and spec 12 say that `rim eject` keeps blank lines. Dropped: a
blank line between the `//!` lines and an inner attribute, one between an
own-line comment and the code after it, one before a comment at the end of
a block (heck's `// Otherwise...` before `} else if`), and the one after a
`macro_rules!` whose body is an indented block. Added: a blank line
between every two members of an `impl` or a trait, also where the source
has none (`type Item` and `type IntoIter`). Besides respellings, these
were the only differences between the imported crates' Rust and the
originals. The showcase's Rust changes with the fix (`examples/showcase/rust`).

### T35. Two `rim` commands at once on one project fail to write its shadow copy

- [x] fixed: *Let two rim commands write one shadow copy at the same time*

*(Found in the sixth round: editor support, 2026-12-14. A test ran the `rim test` of a code lens while the language server checked the project it had just opened.)*

`rim test` failed with "cannot carry over .../expected.txt: File exists",
and the same for `crates/app/data`. A `rim` that writes the shadow copy
links into it the files that are not Rust: it removes what is there, then
makes the link. Two at once both find nothing there, and the second link
fails. The language server checks a project when one of its files is
opened or saved, so a test run from the editor, or `rim build` in a
terminal, at that moment was enough. A link that is already there and
leads to the same file is now no failure, nor is something already
removed; on Windows, where the files are copied, a copy that fails is
tried again. Test: `two_rims_at_once_carry_the_same_files_over`, which
failed in the first of its 50 rounds before the fix.

## I: rim import

### I1. One doc comment with a trailing space inside a macro call leaves the whole file as Rust

- [x] fixed: *Keep the spaces at the end of a doc comment where they count*

The `rust` block that would keep the item trims line ends (`print.rs`
around line 424), so the item cannot come back the same, and the file is
left as Rust. nix's `src/sys/socket/sockopt.rs` is left whole for this.

### I2. A shebang line is dropped

- [x] fixed: *Leave a file with a #! line as Rust in rim import*

`#!/usr/bin/env rust-script` is gone from the `.rim`. Rustim cannot spell
one, so such a file should be left as Rust; `syn::File::shebang` is never
compared.

### I3. `&'_ T` is written as `&T`

- [x] fixed: *Keep &'_ T as it is in rim import*

On purpose (`print.rs` around line 1419), but not one of the differences
spec 12 allows, and spec 5 says `&'_ str` is Rustim. Attribute macros see
the change.

### I4. A file with CRLF line ends imports to a file that fails `rim fmt --check`

- [x] fixed: *Read CRLF line ends as rustc does in rim import*

The `.rim` has LF ends but keeps a CR inside a string over several lines.

### I5. Two spaces at the end of a doc comment line are dropped

- [x] fixed: *Keep the spaces at the end of a doc comment where they count*

In Markdown they are a line break, so the rendered documentation changes.

### I6. Printer gaps that the check catches

- [x] fixed: *Put a match guard written with a block in parentheses in rim import*
  (re-checked: the closure called where it is written, the binding inside
  `move ||` and an imported `write` now import, and so do crossbeam's
  `atomic_cell.rs` and paste's `tests/test_doc.rs`; async-trait's
  `transform_sig` stays Rust for `None::<Token![mut]>`, which Rustim cannot
  spell, and now says so. Left: `write` from a glob import, which the
  printer cannot tell from the macro, and `Box<Fn(u8) -> u8>`, which syn
  does not parse)

These are kept as Rust, correctly, but each is Rust that could be written
as Rustim: a closure called where it is written (`(|| -> R { .. })()`), a
2015 trait object without `dyn`, an imported function called `write`
(printed as the macro), a binding used inside `move ||` read as a module,
and printer output that does not parse (async-trait `src/expand.rs:164`,
crossbeam `atomic_cell.rs:69`, paste `tests/test_doc.rs:28`).

### I7. `rim import` says nothing of a target outside `src`

- [x] fixed: *Report a target that rim import leaves as Rust because of where it is*

*(Found in the second round, importing fnv 1.0.7.)*

fnv's manifest has `[lib] path = "lib.rs"`. `rim` reads `.rim` files only
in `src`, `tests`, `examples` and `benches` (spec 12), so `lib.rs` rightly
stays Rust, but the import does not say so: "0 file(s), 0 item(s) ... 0
file(s) left as Rust", with exit status 0, as if the package had nothing to
import.

### I8. `rim import` names the files it wrote with `\` on Windows

- [x] fixed: *Name the files `rim import` and `rim cargo add` wrote with `/` on Windows*
  (`rim cargo add` and `remove`, in a workspace, named the manifest they
  updated with `\` too: `Updated crates\app\Cargo.toml`)

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. Two tests of `e2e.rs` fail.)*

The report says `imported src\lib.rim` and `left as Rust lib.rs: ...`,
where the tests expect `/`, as `rim` writes the positions in messages.
Cause: `shown.display()` in `main.rs` (lines 425 and 432).

### I9. `rim import` writes `fn f() = expr` past the width of a line

- [x] fixed: *Indent a body of one expression that fits only on a line of its own in rim import*

*(Found in the fourth round: porting strsim 0.11.1 and heck 0.5.0 to Rustim, 2026-12-12.)*

A function whose body is one expression was imported as `fn f() -> T =
expr` whenever the expression fit on one line, however long the line got.
`rim fmt` then broke the call at its commas, one argument to a line, where
the expression would have fit on a line of its own under the signature:
seven of heck's eight `fmt` methods, and four of strsim's functions.

### I10. `matches!` is compared as two expressions when its pattern reads as one

- [x] fixed: *Read the pattern of matches! as a pattern in the test of the same program*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
matches!(n, 3.. if P {})      // read as `n` and the range `3..(if P {})`
matches!(n, ..=3 | 7)         // read as `n` and `..=(3 | 7)`
```

The test of the same program that `rim import` checks each item with
(`normalize.rs`) reads the arguments of `matches!` as expressions first,
and as a subject, a pattern and a guard only when that fails. A pattern
with a guard after it, or an `|` after a range, can be read both ways, and
the two Rusts of one program were then read differently:
`matches!(n, 3.. if (P {}))` and `matches!(n, 3.. if P {})`.

### I11. A constant as the default of a const parameter keeps its item in Rust

- [x] fixed: *Write a constant bare as the default of a const parameter*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```rust
pub struct Ring<const N: usize = LIMIT>;     // kept in a rust block
pub trait Table<const M: usize = LIMIT> {}   // the same
```

`rim import` checks each item it writes by compiling it back, and the
compiler wrote the default in braces: `const N: usize = { LIMIT }`. Rust
takes that too, and it means the same, but it is not the Rust the item came
from, so the item was kept as Rust. A.4: the default of a const parameter
is a literal, a negative literal or a name. Cause: the emitter wrote the
default as it writes a const generic argument, in braces unless it is a
literal.

### I12. The check of an import takes a last `(return)` and `return;` for different programs

- [x] fixed: *Let a last statement that never returns be in parentheses*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```rust
fn f() -> u8 { if a { (return 1) } else { 2 } }
fn f() -> u8 { if a { return 1; } else { 2 } }      // the same program
```

`rim import` checks each item it writes by compiling it back and comparing
the two with the "same program" relation of `normalize.rs`. That relation
lets the last statement of a block go with or without `;` where it never
returns, as `return` does, but not where it stood in parentheses, as a
`return` in the middle of a line has to in Rustim. The generated programs
of the fifth round compare with that relation, and showed it. A unit test
of `normalize.rs` now has the case.

### I13. A comment inside an attribute on one line is imported twice

- [x] fixed: *Write a comment inside an attribute once*

*(Found in the fifth round, by the corpus of the most downloaded crates: futures-core, futures-io, futures-sink and hyper, 2026-12-14.)*

```
#![warn(missing_docs, /* unsafe_op_in_unsafe_fn */)]
```

came out as

```
@!warn(missing_docs, /* unsafe_op_in_unsafe_fn */)
/* unsafe_op_in_unsafe_fn */
```

and so did `#[allow(clippy::rest_pattern_accessible_field/*reason: this is
an accessor*/)]` above two of hyper's methods. An attribute is written as
it is after its path, comments and all, and the comment was then written
again on its own line, among the comments still to be placed. The program
was the same, so the importer's check passed. Cause: `attr` in
`import/print.rs` (around line 583) passed over the comments it copied
only when the attribute ran over several lines; now it does on one line
too. Test: `a_comment_inside_an_attribute_is_written_once` in
`crates/rim/src/import/mod.rs`.

### I14. A format string that names a word Rustim reserves is kept in Rust

- [x] fixed: *Import a format string that names a word Rustim reserves*

*(Found in the sixth round: editor support, 2026-12-14. The importer's test over this workspace met `"{not}"` in a new unit test of the tool.)*

```rust
fn h(not: &str) -> String { format!("{not}") }
```

was kept in a `rust` block: "in `{not}` of this format string: expected
an expression, found the end of the line". The importer writes a name
that Rustim reserves (`then`, `and`, `or`, `not`) raw, `r#not`, everywhere
but in a format string, which it copied as written, and the code in the
braces of a format string is Rustim, where `not` is the operator. It now
writes `{r#not}` there. The compiler moved `{r#not}` out as an argument,
`format!("{}", r#not)`: the same program, but not the same text, and the
importer's check would have failed it. Spec 9 keeps a plain name inline,
and `r#not` is the name `not`, so it now stays inline, as `{not}`. A raw
name that Rust reserves, `{r#type}`, is still moved out, since Rust cannot
take it inline. Tests:
`a_name_that_rustim_reserves_is_written_raw_in_a_format_string` in
`crates/rim/src/import/mod.rs`, and `a_raw_name_in_a_format_string_stays_inline`
in `crates/rustim/tests/golden.rs`.

## P: rustc's messages respelled

### P1. A function pointer that returns a `Result` changes its meaning

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

`fn() -> Result<u8, E>` becomes `fn() -> u8 ! E`, which Rustim reads as
`Result<fn() -> u8, E>`. It should be `fn() -> (u8 ! E)`. Cause: `sugar` in
`respell.rs` (around line 473).

### P2. rustc's notation for a function item becomes a body

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

`fn(&str) -> Result<u8, E> {parse}` becomes `fn(&str) -> u8 ! E = parse`
(`respell.rs` around line 366).

### P3. `'_` loses its apostrophe

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

`&'_ str` becomes `&_ str`, which does not parse, and the words "explicit
`'_` lifetime bound" become "explicit `_` lifetime bound". Spec 5: `'_`
keeps its apostrophe. Cause: `respell.rs` around line 347.

### P4. A leading `::` becomes `.`

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

`::std::mem::swap` becomes `.std.mem.swap`; spec 3 keeps it:
`::std.mem.swap` (`respell.rs` around line 513).

### P5. `<[u8]>::len(x)` becomes `([u8]).len(x)`

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

That is a method call on an array. Spec 7 writes `([u8])::len(x)`.

### P6. Expressions respelled by half

- [x] fixed: *Respell six things in rustc's messages so they keep their meaning*

`|x| |y| x + y` becomes `x => |y| x + y`, and `!!x` becomes `!not x`.

### P7. `use crate::...` becomes `use crate....`

- [x] fixed: *Respell the rest of a path left out as one ellipsis*

*(Found while fixing T25.)*

E0583's note, "import it with `use crate::...` instead", is respelled
"`use crate....`", which reads as four dots. The `...` there stands for the
rest of the path.

### P8. `&mut <T as Trait>::Item` becomes `&mut [T as Trait].Item`

- [x] fixed: *Read a qualified path after mut or const as one in respelled types*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

A `<...>` right after a word is generic arguments, so the respeller wrote
the qualified path after `&mut`, `*const` and `*mut` in square brackets,
which is no Rustim: `&mut (T as Iterator).Item` is. It found the group as a
qualified path, but then took any word before it, even with a space
between, for the name the arguments belong to.

### P9. `&&Result<A, B>` becomes `&&A ! B`

- [x] fixed: *Keep the parentheses of a respelled Option or Result after two ampersands*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

`&` binds tighter than `?` and `!`, so a reference to an `Option` or a
`Result` keeps its parentheses: `&Result<A, B>` is `&(A ! B)`. Rust's
lexer reads two ampersands as one token, and the respeller looked for a
single `&` before the type, so `&&Result<A, B>` became `&&A ! B`, a
`Result` of `&&A`, and `&&Option<u8>` became `&&u8?`, an `Option` of
`&&u8`. The index operator of a generated type returned `&&Result[i32, i32]`.

### P10. `&'a &&T` becomes `&a andT`

- [x] fixed: *Read two ampersands after a lifetime as references in respelled types*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

The respeller writes `&&` as `and` after an operand, and it took a
lifetime for one: `&'a &&T` became `&a andT`, and `&'a &&mut T` became
`&a andmut T`, which is no Rustim. A lifetime or a label ends no operand,
so after one `&&` is two references, and `||` and `!` are not operators
either.

## F: rim fmt

### F1. Not idempotent on deeply nested calls

- [x] fixed: *Wrap long lines in rim fmt until nothing changes*

Twelve nested calls around a long one need a second `rim fmt`: the rounds
of wrapping stop at 12 (`fmt.rs` around line 766).

### F2. A wrapped `where` clause loses its alignment

- [x] fixed: *Keep the alignment of a where clause that rim fmt wraps*

Wrapped bounds continue left of the predicate they belong to, and a later
predicate moves from column 8 to column 2. Spec 12: the alignment of a
multi-line `where` is kept.

### F3. Some lines wider than 100 columns are never wrapped

- [x] fixed: *Wrap lines that hold a macro body or a chain in a block head*

A line with an inline `name! { ... }` is left alone (`wrap.rs` around line
371), as is a long `match` head with a method chain (`wrap.rs` around line
162 breaks chains only after `=`, `->`, `:`, `return` or `in`). Spec 12
leaves alone only lines with a comment at the end and lines whose long part
is a string. `tests/golden/macros.rim:92` is 105 columns.

### F4. `rim fmt` joins `..` to an `=` after it

- [x] fixed: *Keep a space between a range and the operator after it in rim fmt*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn g(n: i32) -> i32 = if let 3.. = n then 1 else 0
// RIM0020: formatter bug: formatting would change the code here
```

A range binds tightly to its operands, so the space after `..` goes
(`fmt.rs`, around line 208), and `3.. =` would become `3..=`, an inclusive
range. The check that formatting keeps the program catches it, and
`rim fmt` refuses the file.

### F5. `rim fmt` takes two runs when a block's first line starts with a comment

- [x] fixed: *Keep a comment in a block's last statement in the block*

*(Found in the fifth round, while the model was taught line breaks, 2026-12-14.)*

```
fn total(xs: Vec[i32]) -> i32
  /* the first */ let n = xs.len() as i32
  let all = xs.iter().map(x => x * 2).filter(x => x > 0).map(x => x + n).collect[Vec[i32]]().len() as i32
  add(n, add(all,
                    /* the last */ 1))
```

The first run indents the last line again and leaves the long line as it
is; the second run wraps it. `rim fmt` keeps a break only where the Rust
stays the same, and indenting the last line moved `/* the last */` in the
Rust. A comment inside the code goes at the end of its block, and
`emit.rs` (around line 2473) measured the block from its first statement,
after `/* the first */`, so a comment on a shallower line went after the
function. A block is now measured from where its first line starts, and a
comment in its last statement stays in the block wherever its line is.
Test: `a_comment_in_the_last_statement_of_a_block_stays_in_the_block` in
`crates/rustim/tests/fmt.rs`.

### F6. `rim fmt` moves a macro's block to the left after a string over several lines

- [x] fixed: *Measure a macro's block from the line its header starts on*

*(Found in the fifth round, while the model was taught strings over several lines, 2026-12-14.)*

```
fn reply(text: &str) -> serde_json.Value
  match text
    "hello
world" -> serde_json.json!
      { "greeting": true }
```

The block of a macro's body is one level under its header, and `rim fmt`
took the header to be the line before the block. Here that line is the end
of the string, `world" -> serde_json.json!`, which has no indentation of
its own, so the block went to column 2, out of the arm, and the result did
not lex. A string over several lines is part of the line it starts on
(spec 2), and so is the header that follows it: `fmt.rs` (around line 350)
now measures the block from that line. Test: `tests/generated/F6.rim`.

### F7. `rim fmt` moves a comment into a closure's body written as far left as its statement

- [x] fixed: *Keep a comment out of a closure's body that its line comes after*

*(Found in the fifth round, while the model was taught strings over several lines, 2026-12-14.)*

```
fn g(xs: Vec[i32]) -> i32
  xs.iter().map(x =>
  x + 1
).sum()
  /* the sum */
```

After `=>` at the end of a line inside brackets, the closure's body may be
written anywhere, here as far left as the statement it is in, and it ends
with the bracket. A comment that nothing in its block follows goes with the
last statement line above it that is no deeper than the comment, and that
line was `x + 1`, in the body. `rim fmt` put the comment in the body's
column: written `// the sum`, the comment looked like part of the closure;
written `/* the sum */`, the result did not lex, as a line of only a block
comment takes part in the layout (R35). The line above now counts only if
no line between it and the comment is less deep in the result (`fmt.rs`
around line 590). Test:
`a_comment_after_a_closure_body_as_far_left_as_its_statement_stays_out_of_the_body`
in `crates/rustim/tests/fmt.rs`.

### F8. `rim fmt` moves a comment out of a one-line `if` after a string over several lines

- [x] fixed: *Keep a comment out of a one-expression block left of its statement*

*(Found in the fifth round, while the model was taught strings over several lines, 2026-12-14.)*

```
fn label(long: bool, short: &str) -> &str
        if long then "a label with a newline
" else short
        // which label
```

The comment went into the `else` block in the Rust: a comment after a
block's last statement stays in the block if it is no less deep than the
block, and a block of one expression after its head is as deep as the
expression. Here `short` is on the last line of the string, at column 7,
left of its statement and of the comment. `rim fmt` moved the lines of the
statement to column 2 and the comment with them, which took the comment
out of the block. Once the program had changed, the formatter refused
every way to wrap a long line, and wrapped them on the next run instead.
Such a block is now never less deep than one column right of the statement
it is in (`emit.rs` around line 2480). Test:
`a_comment_after_a_one_line_if_stays_out_of_it_when_a_string_brings_it_left`
in `crates/rustim/tests/fmt.rs`.

## E: editors, playground, docs

### E1. The playground does not indent after some lines that open a block

- [x] fixed: *Indent after every line that opens a block in the playground*

Enter indents after `if` but not after `if let ...`, `while let ...`,
`let x = match ...`, `do`, or a match arm ending in `->`; and the list has
`elif`, which is not Rustim (`website/index.html`).

### E2. The spec says Rust does not reserve `do`

- [x] fixed: *Say in the spec that Rust reserves do too*

Spec 3: "Rustim reserves five words that Rust does not: `then`, `and`,
`or`, `not` and `do`". Rust reserves `do`.

### E3. The tree-sitter grammar does not read a block element in a comprehension

- [x] fixed: *Read a block element of a comprehension in tree-sitter*
  (`rim fmt` also refused one whose `if` clause had a line of its own: the
  formatter indented it under the `for`, where the lexer took it for a block)

*(Found while fixing R9.)*

```
pub fn looped(xs: Vec[u8]) -> Vec[u8] = (loop
  break x * 2
for x in xs).collect()
```

The compiler and the grammar of Appendix A take an element that opens an
indented block (`loop`, `async move`, `b: do`), followed by its clauses on
a line of its own; tree-sitter fails on the whole file. The external
scanner does not go back into the brackets after the block's lines.
`crates/rustim/tests/golden.rs` holds these cases instead of a golden file.

### E4. The playground's recovery from a panic is not tested

- [x] fixed: *Test that the playground starts again after a panic in the compiler*

*(Found while fixing B4.)*

B4 made `website/rustim.js` answer a trap in the compiler with an error,
and send the calls after it to a fresh instance of the module. That was
checked once by hand in Node and has no test, so nothing keeps it working.

### E5. The generated parser names version 0.1.0

- [x] fixed: *The generated parser names version 1.0.0, as tree-sitter.json does*

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. `just tree-sitter`, where the tree-sitter CLI runs.)*

`tree-sitter generate` writes the language's version into `src/parser.c`
from `tree-sitter.json`, which says 1.0.0; the committed `parser.c` said
0.1.0, so the check that `src/` is what `grammar.js` generates failed.

### E6. The VS Code extension's test does not find VS Code on Windows or Linux

- [x] fixed: *The VS Code test finds VS Code on Windows and Linux from the code command*

*(Found in the third round: the first run of the release checks on Linux and natively on Windows, 2026-12-11. The VS Code test, on Windows.)*

`test/run.js` looked for the program two directories above the one
`bin/code` is in, which is right on macOS only. CI set `VSCODE` on Linux
and never ran the test on Windows.

### E7. The spec leaves three things about format strings and conditions unsaid

- [x] fixed: *Say what a number in braces is, where an if-let value ends,
  and where struct literals are wrapped*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

- What a number in braces is: the place of an explicit argument
  (`"{0} {}", a`, as S3 settled), and in an `f"..."` string, which has
  none, code (C23).
- Where the value of `if let p = e and c` ends: before the `and`, as in
  Rust's `let` chains. The grammar's `let_condition = "let" pattern "="
  expression` takes `e and c`.
- That a struct literal is wrapped at the head of `for` too, and in a
  closure at any of these heads (C24). Spec 7 names `if`, `while` and
  `match`.

### E8. Appendix A and the tree-sitter grammar have no range pattern `..X`

- [x] fixed: *Add the range pattern ..X to Appendix A and the tree-sitter
  grammar*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
match n
  ..0 -> -1    // the compiler reads it; an editor marks it as an error
  _ -> 1
```

Rust has the pattern (rustc 1.88 compiles it), and the compiler reads it
and writes it as it is. Appendix A gives a range pattern with no start only
as `..=X`, and the tree-sitter grammar follows Appendix A.

### E9. Appendix A says `&T?` is a reference to an optional

- [x] fixed: *Say in Appendix A that ? applies to the & on its left*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

Section 4 says that `?` applies to everything on its left: `&Shape?` is
`Option<&Shape>`. A.5 said the opposite: "`T?` binds tighter than `&`, so
`&T?` is a reference to an optional". The compiler and the tree-sitter
grammar read it as section 4 does, and so does the respeller.

### E10. The spec does not say how `?` and `!` after the return type of a function type group

- [ ] open: a choice of the language to make

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn() -> u8?                  // compiler: fn() -> Option<u8>
fn() -> u8 ! E               // compiler: Result<fn() -> u8, E>
impl Fn(u8) -> u8?           // compiler: impl Fn(u8) -> Option<u8>
Box[dyn FnMut() -> u8 ! E]   // compiler: Box<dyn FnMut() -> Result<u8, E>>
                             // tree-sitter: a Result of `dyn FnMut() -> u8`
```

Section 4 says that `?` applies to everything on its left and that `!` binds
loosest. Read so, `fn() -> u8?` is an optional function pointer, and
`impl Fn(u8) -> u8 ! E` a `Result` of an `impl`. The compiler reads the
return type of a function pointer with its `?` and without its `!`
(`ty_opt` in `parser/ty.rs`), and the return type of `Fn(...)` with both
(`ty`); the tree-sitter grammar reads the return type of `Fn(...)` with its
`?`, since the fix of E11, and without its `!`. The respeller writes what the compiler reads (P1). The spec should
say which grouping is meant, and both parsers follow it. Until then the
generated programs put these in parentheses.

### E11. Tree-sitter reads `?` after `dyn` and `impl` as part of the last bound

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
fn p(a: &dyn Debug?, b: &dyn A + B?, c: Box[dyn A + B?], d: &impl A?)
```

Section 4 says that `?` applies to everything on its left, and the compiler
reads `a` as `Option<&dyn Debug>`, the everyday `Option<&dyn Error>`, and
`c` as `Box<Option<dyn A + B>>`. The tree-sitter grammar reads each `?` as
part of the last bound (`dyn Debug?`, `dyn A + B?`), because a bound is any
`_type_no_bounds` and `optional_type` is one of them. So does A.5's
grammar, which lets `bound` be any `type_no_bounds`. A.5 now has a
`bound_type`, which is a `type_no_bounds` with no `?` at its end, and a
bound is one: a `?` after the bounds is the whole type's. The grammar
follows it. A `?` after the return type of `Fn(...)` stays the return
type's, as the compiler has it (E10).

### E12. The spec does not say what a nested `impl` takes from the type, and with what

- [x] fixed: *Say what the impls made from a type body take from the type*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
struct Data[a, T = u8] where T: Clone
  /// From a reference.
  impl[b, U] From[&b U] where U: Copy
// impl<'a, 'b, T, U> From<&'b U> for Data<'a, T> where T: Clone, U: Copy
```

Section 6 said that each impl made from a type body has the type's generic
parameters repeated. It did not say that their defaults are left out, which
Rust takes on no impl, nor that the type's `where` clause is repeated too.
Nor did it say what a nested `impl` with parameters or a `where` clause of
its own becomes, or where the `cfg` given to each impl goes among the doc
comments of a nested `impl`. The order counts for the comparison of two
programs, though not for Rust. The spec now says what the compiler does:
the impl's lifetimes after the type's, its other parameters after the
type's, its predicates after the type's, and the `cfg` after the doc
comments.

### E13. The spec does not say whether a name the file declares is a binding in a pattern

- [x] fixed: *Say that a lowercase name in a pattern is a binding whatever the file declares*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
struct marker
fn f()
  let marker = 1
  marker.len()    // marker.len(), or marker::len()?
```

Section 8 said that a single lowercase name in a pattern is a new binding,
and section 3 that what the file declares overrides the spelling, without
saying which wins. The compiler reads the name as a binding, and the chain
after it as member access. Rust reads a pattern of that name as the unit
struct, as it reads one of a constant's name as the constant, but binds the
name when the type has braces: `let timeval = now()` beside `struct timeval
{ ... }` is a local. The spec now says what the compiler does, and that a
unit struct with a lowercase name is matched with braces.

### E14. The spec's rule for paths reads its own example `std.f64.consts.PI` wrongly

- [x] fixed: *Say that a primitive name after a module is a module*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let pi = std.f64.consts.PI.sqrt()   // std::f64::consts::PI.sqrt()
```

Section 3 says that a primitive name is a type, and that the member after a
type name ends the path. Read that way, its own example would be
`std::f64::consts.PI`, with `PI` a field of a module. The compiler reads a
primitive name after a module as a module, as `std::f64` is, and the
example means what it does. The spec now says so.

### E15. The spec's grammar has no place for `@unsafe(no_mangle)`

- [x] fixed: *Give @unsafe(...) a place in the spec's grammar*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
@unsafe(no_mangle)                  // #[unsafe(no_mangle)]
pub extern "C" fn f1() -> i32 = 1
```

Rust 2024 asks for `#[unsafe(no_mangle)]`, and the compiler and the
tree-sitter grammar both take `@unsafe(...)`. The spec did not: an
attribute's path is made of `IDENT`s, and `unsafe` is a keyword. The
grammar now has the form, and section 6 says that an unsafe attribute is
written as in Rust.

### E16. The spec's grammar puts attributes in the wrong places in expressions

- [x] fixed: *Put attributes where Rust takes them in the spec's grammar of expressions*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let formats = [Format.Png, @cfg(feature = "jpeg") Format.Jpeg]   // in section 6; no attribute in A.8
let pair = (@cfg(unix) a, b)                                     // Rust, the compiler and tree-sitter take it
Point { x: 1, @cfg(unix) ..p }                                   // RIM0001: expected a name, found `..`
```

Section 6 puts an attribute before an element of a list, and shows one,
but Appendix A's `array_expression` had no place for it; nor had
`tuple_expression`, though Rust takes one there and the compiler and the
tree-sitter grammar read it. And `field_initializer_list` allowed one
before `..base`, where Rust takes none and the compiler refuses it. The
grammar now has the attributes of list and tuple elements and none before
`..base`, and section 6 names tuples. The tree-sitter grammar still reads
an attribute before `..base`, which costs nothing in an editor.

### E17. The spec does not say what a test's module is called, where it goes, or how a test is named

- [x] fixed: *Say what the test module is called and how a test's string becomes its name*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
test "2 plus 2"              // #[cfg(test)] mod rim_tests { ... fn test_2_plus_2() ... }, at the end
  assert(2 + 2 == 4)
```

Section 6 said the tests go into a `#[cfg(test)]` child module named after
nothing, at no place, and that a test is a function named after its
string, without saying how a string with punctuation, digits, a keyword or
letters outside ASCII becomes a name. The compiler's choices are sound: the
module is `rim_tests`, at the end of its module, with `use super::*` under
`#[allow(unused_imports)]`; letters are lowercased, digits kept, each run of
other characters is one `_`, none at either end, and `test_` comes first
where the name would be empty, start with a digit or be a word Rust
reserves; a test's attributes go on its function. The spec now says all of
it, and that the name comes from what the string says. It also says what
the compiler does when the name with `_test` is taken too: a `_` is added
for as long as the name is the module's or an earlier test's.

### E18. Any string can name a test, a format string too

- [x] fixed: *Name a test with a plain string only*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
test b"x y"            // fn b_x_y
  assert(true)
test f"{n} items"      // fn n_items
  assert(true)
```

Appendix A names a test with a `STRING`, which is also `f"..."`, `b"..."`
and `c"..."`, and section 6 names the test after what its string says. A
format string says what its values make of it when the program runs, so
nothing names the test; a byte or a C string is not text. The compiler
named the test after the letters as written, prefix and all. The spec now
says that a test is named by a string with no `f`, `b` or `c` before it,
raw or not, and the compiler refuses the others. The tree-sitter grammar
still takes any string there, which costs nothing in an editor.

### E19. The spec does not say how a single-file program's `main` ends

- [x] fixed: *Say where main goes and how it ends*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
println("a")
return                 // return Ok(()); and then Ok(()), which rustc calls unreachable
```

Section 12 said that the statements of a single-file program become the
body of `main`, which returns a `Result`, and nothing of where `main` goes
among the items, of the `Ok(())` at its end, of when there is none, or of
what a bare `return` is. The compiler puts the items first, in order, then
the module of the tests, then `main`; ends `main` with `Ok(())` unless its
last statement never ends; and makes a bare `return` at the top level
`return Ok(())`. The spec now says all of it, and section 6 says that the
tests come after the other items rather than at the end. A last `return`
did not count as never ending, so `main` had an `Ok(())` after it that
rustc warned of; now it counts.

### E20. The spec does not say whether a program's `main` is one of its module's names

- [x] fixed: *Count a program's main among the names its tests could hide*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
test "main"            // fn main in rim_tests: main() in it called the test
  main().unwrap()

println("{}", answer())
```

Section 6 adds `_test` to the name of a test that is also the name of
something its module defines, declares or imports, because the test's
function would hide that from the test. The module of a single-file
program has a `main` that the compiler writes, and the spec did not say
whether it counts. The compiler kept `fn main`, and a test that called the
program's `main` called itself. Now it counts: `test "main"` in a program
is `fn main_test`.

### E21. Appendix A lets an attribute go before the `..` of a struct pattern

- [x] fixed: *Say that no attribute goes before the .. of a pattern*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let Config { name, @cfg(unix) .. } = c   // rustc: "expected identifier, found `..`"
```

A.6 let attributes stand before the `..` of a struct pattern as before its
fields, as the grammar of the Rust Reference does, but rustc refuses them
there. The compiler refused them too, saying only that it expected a
name. The spec now says that an attribute goes before a field of a struct
pattern and not before its `..`, as it says of the `..base` of a struct
literal (E16), and the compiler says why it refuses one. Tree-sitter still
takes one there: A5 compares its grammar with the compiler's.

### E22. Appendix A has no numbered fields in struct patterns, and the compiler lets `{ 0 }` through

- [x] fixed: *Give struct patterns numbered fields, with a pattern after each*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let Pair { 0: first, .. } = p   // Rust takes it; A.6 had IDENT only
let Pair { 0, .. } = p          // rustc: "tuple variant `Pair` written as struct variant"
```

A struct literal of A.7 takes a field by its number, `Pair { 0: 1, 1: 2 }`,
but a struct pattern of A.6 took names only, while Rust takes
`Pair { 0: first, .. }` and the compiler did too. The compiler also took
`Pair { 0, .. }` and `Pair { mut 0, .. }`, which bind no name, and wrote
them as they were, which rustc refuses. A.6 now gives a numbered field
with a pattern after it, and the compiler refuses one without, saying how
to write it. Tree-sitter took no number there; it does since *Parse every
generated program with tree-sitter*.

### E23. A pipe followed by an operator, or into `matches`, gets a message about something else

- [x] fixed: *Say why an operator cannot follow the target of a pipe*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
if x |> len > 0           // expected an indented block, found `>`
x |> matches(Some(_))     // expected `,`, found `)`
```

`|>` binds looser than every other operator, so `x |> len > 0` would pipe
into `len > 0`, which is not a function. The spec makes that an error and
says to put the pipeline in parentheses. The compiler refused it at the
operator, with a message about the line or the block that followed. It
refused a pipe into `matches(...)` with one about the macro's arguments,
and took `x |> matches` for a call of a local named `matches`, though
`matches` is always the macro. Each now gets the error of a pipe into what
is not a function, RIM0013, saying why, and the page of the error shows
the operator. The methods of such a local stay its own:
`x |> matches.max`.

### E24. The spec does not say how a comprehension's clauses nest, nor which names the translation takes

- [x] fixed: *Say how a comprehension's clauses nest and how its names are chosen*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
vec(a * b for a in xs if a > 0 for b in ys if b != a if b > 1)
users.iter().map(.tags.len())      // |it| ..., or |it2| ... when?
```

The spec gave the Rust of a comprehension with one `for` and one `if`. It
did not say that `if` clauses in a row are one condition joined with
`&&`, a let chain when one is an `if let`, or that each `for` of the
eager form is a loop inside the one before. It did not give the Rust of
the eager form with one `for` and no `if`, which reserves the Vec's
capacity. Nor did it say which names the translation takes for its own
variables: the shorthand's parameter was "a name that the file does not
use", and `out` and `iter` were not mentioned. It now says all of it.
Each name is the first of `it`, `it2`, ... that is no word of the file,
in comments and strings too, and one inside another takes the same name.

### E25. The spec does not say where a comprehension's first iterable runs, nor what `move` does in the eager form

- [x] fixed: *Say where a comprehension's first iterable runs, and what move does in the eager form*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
(x * 2 for x in load()?)             // is the `?` in the lazy form?
vec(move x for x in xs)              // and what does `move` do here?
```

The spec forbade `?`, `.await` and `return` "in the lazy form", which
reads as if the iterable were part of it. `rim` takes them in the first
iterable, which is evaluated at once, where the comprehension stands, as
in Python: the Rust is `IntoIterator::into_iter(load()?).map(...)`. The
spec now says so, and that a `break` there leaves a loop around the
comprehension, while each later `for` and `if` runs inside it. It also
says that `break` and `continue` cannot leave the lazy form even with a
label, which `rim` refuses as it should, that an eager form inside a lazy
one is part of it, and that `move` changes nothing in the eager form. The
page of RIM0014 said that `break` and `continue` work in neither form; it
now says that a label names a loop of yours in `vec(...)`.

### E26. Appendix A lets a range with `..=` have no end

- [x] fixed: *Give a range with ..= its end in Appendix A*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
let r = 1..=            // Rust: inclusive range with no end (E0586)
match x
  1..= -> 1
vec(1 for _ in ..=if a then 1 else 2)   // is the `if` the end, or a clause?
```

A.6 and A.7 wrote the end of a range as optional after `..` and `..=`
alike. Rust has no range `1..=`, in an expression or a pattern, so it had
no meaning; and in a comprehension, where `if` after a complete
expression starts a clause, the grammar made `..=` complete, so the `if`
after it was a clause. Both rules now give `..=` its end, as the
tree-sitter grammar already did for expressions.

### E27. The spec makes the value of `matches` a closure in a shorthand

- [x] fixed: *Say that the value of matches is no argument for the closure shorthand*

*(Found in the fifth round, by hand, while the model was taught the closure shorthand, 2026-12-13.)*

```
tasks.iter().filter(.done and matches(.kind, Kind.Task))
// rim: |it| it.done && matches!(it.kind, Kind::Task)
// spec: matches!(|it| it.kind, Kind::Task), which matches nothing
```

Spec 7 makes a call argument that starts with `.` a closure, and A.8
makes the builtin macros `call_expression`s, `matches` among them. So the
value that `matches` tests was a closure, which no pattern but `_` or a
name can match, and only written in parentheses was it the parameter.
`rim` reads it as the parameter, which is what such a line means. The
spec now says so, in section 7 and in A.7: the value of `matches` is no
argument in this sense, and outside a shorthand a dot there is an error,
as `rim` reports.

### E28. The spec ends a trailing closure with its statement, and leaves out `_`

- [x] fixed: *Say where a trailing closure's body ends, and that its parameter may be _*

*(Found in the fifth round, by hand, while the model was taught trailing closures, 2026-12-13.)*

```
let nested = twice(1, x => twice(x) y => y + 1)   // golden.rim: ends in an argument
let n = if ready then run() x => x else 0          // ends in a branch
items.iter().for_each _ => tick()                   // `_` for the parameter
```

Spec 7 said that a trailing closure ends its statement, and listed
`x => ...`, `(a, b) => ...` and `() => ...` as the closures that may
trail. `rim`, the tree-sitter grammar and the golden files go further:
the body of a trailing closure goes as far as any closure's, so the
closure may end an argument, the brackets or the branch of a one-line
`if` it stands in, and `_ => ...` trails as `x => ...` does, since the
grammar gives a closure one parameter as `IDENT` or `_`. The spec now
says both.

### E29. The spec does not say where the impls of operator functions go

- [x] fixed: *Say where the impls of operator functions go, and their traits' paths*

*(Found in the fifth round, by hand, while the model was taught operator functions, 2026-12-13.)*

```
struct V                        // struct V { .. }
  x: i32                        // impl core::ops::Add<V> for V { .. }
                                // impl V { fn get(&self) .. }
  fn get(self) -> i32 = self.x
  fn +(own self, o: V) -> V = V { x: self.x + o.x }
```

Spec 6 gave a type body's Rust as the type, its inherent `impl` and the
impls of its nested `impl` blocks, and said that an operator function
becomes an impl, but not where. `rim` writes them right after the type,
in the order written, before the inherent `impl`; in a top-level
`impl Type` block it writes them after the impl of the block's other
members. It also writes each trait with its full path, and `==` is
`core::cmp::PartialEq`, where the spec spoke only of `core::ops`. Rust
gives the order no meaning, but the Rust of a program is the spec's to
say. The spec now says all three.

### E30. The spec leaves out the generics and attributes of an operator's impl

- [x] fixed: *Say how an operator's impl takes the generics and attributes around it*

*(Found in the fifth round, by hand, while the model was taught operator functions, 2026-12-13.)*

```
@cfg(unix)
struct W[a, T]                // #[cfg(unix)] #[cfg(feature = "x")]
  r: &a T                     // impl<'a, 'b, T, U> core::ops::Add<&'b U> for W<'a, T>

  @cfg(feature = "x")
  fn +[b, U](own self, o: &b U) -> W[a, T] = self
```

Spec 6 said that the generic parameters of an operator function move to
its impl, and that a `@cfg` on it is its impl's, but not how they join
those of the type or the block: Rust wants lifetimes first, and a
program's Rust is the spec's to say. `rim` puts the function's
parameters after the type's as it does for a nested `impl`, lifetimes
first, the function's `cfg` after the type's or the block's attributes,
and a top-level block's doc comments on the first of its impls only. The
spec now says so.

### E31. The spec sends the `@doc` attributes of an extension trait's function to the impl

- [x] fixed: *Say that the @doc attributes of an extension trait's function are the trait's*

*(Found in the fifth round, by hand, while the model was taught extension traits, 2026-12-13.)*

```
trait Shout for str               // trait Shout { #[doc(alias = "yell")] fn shout(&self) -> String; }
  @doc(alias = "yell")            // impl Shout for str { fn shout(&self) -> String { .. } }
  fn shout(self) -> String = self.to_uppercase()
```

Spec 6 sent doc comments, `@deprecated` and `@must_use` to the trait,
and every other attribute to the function in the impl. `rim` sends
`@doc(...)` to the trait too, with the doc comments it belongs with:
`@doc(hidden)` on the impl's function would not hide the method from the
trait's page. Rust takes both. The spec now names `@doc` attributes with
the doc comments.

### E32. The spec leaves out how an extension trait declares its functions' parameters

- [x] fixed: *Say how an extension trait declares the parameters of its functions*

*(Found in the fifth round: generated programs checked against a model of the spec, 2026-12-13.)*

```
trait Count for u8                  // trait Count { fn count(self, _: (u8, u8)); }
  fn count(own mut self, (a, b): (u8, u8))
    self += a + b
```

Rust refuses a pattern in a function without a body, a `mut` before a
name or `self` included: "patterns aren't allowed in functions without
bodies". `rim` declares each function in the trait with its parameters'
names, without `mut`, and `_` for any other pattern, and keeps the
patterns in the impl, where the body is. Spec 6 said nothing of it, and
the model wrote `fn count(mut self, ...)` in the trait. The spec now says
so.

### E33. The spec says that a line of a string left of a `rust` block is kept as it is

- [x] fixed: *Say what the lines of a string in a rust block keep*

*(Found in the fifth round, while the model was taught raw Rust, 2026-12-13.)*

```
rust
  const K: &str = "p
    q
 r";
```

Spec 10 kept the text of strings in a `rust` block relative to the
block's left edge, and then said that a line of a string that starts to
the left of the block is kept as it is, which reads as keeping its own
spaces: ` r` here. `rim` takes the spaces left of the edge from each line
of a string, and all of a line's spaces when it has fewer, so that the
string here is `"p\n  q\nr"` wherever the block stands. The spec now says
so, and where the edge is: where the least indented line outside a string
starts.

### E34. The spec leaves out `rust` blocks among the members of a type or a trait

- [x] fixed: *Say that a rust block may stand among the members of a type or a trait*

*(Found in the fifth round, while the model was taught raw Rust, 2026-12-13.)*

```
struct Handle
  fd: i32

  rust
    fn raw_fd(&self) -> i32 { self.fd }
```

Spec 10 said that a `rust` block works at the top level, among the
members of an `impl` and in function bodies. Appendix A lets one stand
among the members of a type too, where a `type_member` may be an `item`,
and in a trait, whose body is a `block`; `rim` takes it in both, and
writes the block of a type in the type's `impl`, with its other members.
The spec now says so.

### E35. The spec does not say when a line of only `rust` is the name

- [x] fixed: *Say when a line of only rust opens a block*

*(Found in the fifth round, while the model was taught line breaks, 2026-12-14.)*

```
fn size(rust: &str) -> usize
  rust
    .len()
```

Section 2 says that a line starting with `.` continues the one above, and
section 10 that a `rust` header opens a block of the lines under it, so
both rules claim these lines. `rim` reads a block of Rust here, as it has
since S5: a line that holds only `rust`, maybe with comments after it,
opens a block when a deeper line follows it, and is the name otherwise.
The spec now says so.

### E36. The spec does not say that a statement starting with `const` declares a constant

- [x] fixed: *Generate async and const blocks, .await, &raw and match with no arms*

*(Found in the fifth round, while the model was taught `const` blocks, 2026-12-14.)*

```
fn check[T]()
  const assert(size_of[T]() > 0)     // rim: "expected `:`"
  (const assert(size_of[T]() > 0))   // a `const` block
```

Spec 7 makes `const expr` a `const` block, and spec 6 makes `const NAME: T =
value` a constant, which may stand among the statements of a function, as
in Rust. `rim` reads a statement that starts with `const` as a constant,
unless `const` ends its line and opens a block, so a `const` block that
asserts at compile time, an idiom of Rust, needs parentheses as a
statement. The spec now says so.

### E37. The spec makes the last line of an `async` block a statement where the block is one

- [x] fixed: *Generate async and const blocks, .await, &raw and match with no arms*

*(Found in the fifth round, while the model was taught `async` blocks, 2026-12-14.)*

```
fn start()
  async
    let x = load()
    x + 1
```

Spec 7 made the last expression of a block its value in the body of a
function with a return type, in a closure body and in part of a larger
expression, and a statement everywhere else. By that rule the last line of
an `async` block that stands as a statement was a statement too: `async {
let x = load(); x + 1; }`. `rim` makes it the block's value wherever the
block stands, as it does for a closure's body: the block is a future, and
that line gives its value. The spec now says so.

### E38. Appendix A has no `ref` or `mut` before the `@` of a pattern

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
match value
  ref mut n @ 1..=9 -> bump(n)
  _ -> ()
```

Rust binds `ref n @ p`, `ref mut n @ p` and `mut n @ p`, and so does the
compiler, which writes them as they are. A.6 gave `captured_pattern = IDENT
"@" pattern`, a bare name only, and tree-sitter, which follows the
appendix, failed on the others. Both now take a `binding_pattern` before
the `@`.

### E39. Appendix A has no `Self` as a pattern

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
struct Marker

  fn is_marker(self) -> bool
    match self
      Self -> true
```

`Self` matches the value of a unit struct, in Rust and in the compiler.
A.6 gave `Self` only as the start of a `pattern_path`, as in `Self.Circle`,
and tree-sitter failed on it alone. A.6 now lists `"Self"` among the
patterns, and so does the grammar.

### E40. Appendix A makes the pattern of `matches` take a guard

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
let digit = matches(c, d @ '0'..='9')
```

A.7 gave `guarded_pattern = pattern "if" condition` and said that a
`guarded_pattern` is an argument of `matches`, so without a guard the
second argument of `matches` was an expression, and tree-sitter failed on
`d @ '0'..='9'`, which is none. The compiler reads that argument as a
pattern, with a guard or without. A.7 now makes the guard optional and says
that the second argument of `matches` is a `guarded_pattern`, and no other
argument is one. Tree-sitter reads `matches(` as the macro, always.

### E41. Appendix A has no attributes in a macro's `[...]` list

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
let v = smallvec![@cfg(unix) 1, 2]
```

An argument of a call takes attributes (A.7), and so does an element of a
macro's `(...)` list, which holds a call's arguments. The compiler takes
them in a `[...]` list too and writes them as they are. A.8's `macro_list`
took bare expressions, and tree-sitter failed. Both now take attributes
there.

### E42. The spec does not say that an attribute's path holds no space

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
let pi = round(@rustfmt.skip ::std.f64.consts.PI)
```

`rim` reads the path of an attribute up to the first space, and its
arguments only from a `(` right after the path, so this is `@rustfmt.skip`
before the value `::std.f64.consts.PI`. Spec 6 said only that the path
uses dots, and tree-sitter read `rustfmt.skip ::std` as one path and
failed. The spec now says so. A.4 gives the `::` that may start the path
and joins its names with `.` only, as the compiler does, and tree-sitter
reads a path with no space in it.

### E43. Appendix A has no `*const impl Trait`

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
fn show(p: *const impl Debug)
```

A reference takes an `impl` type, `&impl Debug`, and so does a pointer, in
Rust and in the compiler. A.5's `pointer_type` took `dyn` types only, and
tree-sitter failed. Both now take `impl` types after `*const` and `*mut`.

### E44. Appendix A gives a function pointer every modifier of a function

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

```
fn call(f: unsafe extern "C" fn(i32) -> i32) -> i32   // a function pointer
let one = (const const 1)                              // a const block's const block
```

A.5 began a function pointer type with `function_modifiers`, which hold
`async`, `const` and `safe` too (A.4), any number of them in any order.
Rust's function pointers take `unsafe` and then `extern`, nothing else, and
the compiler refuses `const fn()` and `async fn()`. Tree-sitter followed
A.5 and took the first `const` of `(const const 1)` for the start of a
type. A.5 now gives `[ "unsafe" ] [ extern_modifier ] "fn"`, and so does
the grammar. The compiler took `unsafe unsafe fn()` too, until C52.

### E45. Tree-sitter fails on, or misreads, fifteen forms of the generated programs

- [x] fixed: *Parse every generated program with tree-sitter*

*(Found in the fifth round, while tree-sitter was given the generated programs, 2026-12-14.)*

The tree-sitter grammar is a second parser of the language, the one the
editors use. Given the generated programs, it failed on these forms, or
read them otherwise than the compiler and Appendix A do:

| Form | What tree-sitter read |
|---|---|
| a string in a `rust` block that runs on to a line less indented than the block | the end of the block at that line |
| `..[1, 2]` and `0..(n)` | `(..)[1, 2]` and `(0..)(n)` |
| `size_of[!]()`, `take[for[a] fn(&a u8)](g)` | an error |
| `(Some(ref x), y @ 1..) => x`, and other closure parameters that are patterns | an error |
| `Self x => x + 1`, `items.map(.then x => x)` | an error: no trailing closure after `Self` or a `.name` |
| `if let r = 0..n and n > 2` | `n and n > 2` as the end of the range |
| `if let Some(n) = text \|> parse and n > 0` | `parse and n > 0` as the right side of the pipe |
| `fn f(x: &_ ! E)` | `_` as a lifetime, and an error |
| `safe step => step + 1`, with a local `safe` | the `safe` of `safe fn`, and an error |
| `table[*const 1]` | the start of a pointer type, and an error |
| `size_of[&src mut dyn Tr]()` | `&raw mut`, with `src` for `raw`, and an error |
| `size_of[&raw mut dyn Tr]()`, with a lifetime `raw` | an error |
| `(&Some _ => 1)` | an error |
| `break outer &mut x` | an error |
| a line of only `rust /` and a deeper line, with a local `rust` | a `rust` block |

Each now reads as the compiler reads it, and `test/corpus` holds each.
Where a type and a value may both stand, inside brackets, the grammar reads
a value when one can be read: `size_of[*const u8]()` holds `*` and a
`const` block, as `size_of[&u8]()` holds a reference, while `*mut u8`,
`*const dyn Tr` and `&static str` can only be types. `raw` is a name unless
`const` or `mut` follows it, and `safe` unless `fn` or `static` does.
`editors/tree-sitter-rustim/bindings/rust/generated.rs` parses the programs
that the compiler is checked with, and from 10,000 of them on, checks that
together they use every rule of Appendix A that makes a node; `just
generated` runs it after the compiler's test.

### E46. The spec does not say that a pipe may end with a trailing closure

- [x] fixed: *Generate pipes into a call with a trailing closure*

*(Found in the fifth round, by hand, while tree-sitter was given the generated programs, 2026-12-14.)*

```
let doubled = jobs |> retry(3) n => n * 2      // retry(jobs, 3, |n| n * 2)
```

The right side of `|>` is a function name or a call of one (spec 7), and a
call may take a trailing closure, so the compiler reads this as `retry(jobs,
3, |n| n * 2)`. The spec said nothing of the two together, and neither the
generated programs nor the corpus of tree-sitter held one, so a change to
the grammar could drop the form without a test noticing. One did: the fix
of E45 narrowed the right side of a pipe, and the grammar failed on the
form until an example written by hand showed it. E45's commit puts it in
the corpus, in "The right side of a pipe is a path or a call of one"
(`editors/tree-sitter-rustim/test/corpus/expressions.txt`). Spec 7 now
says so, and the model writes the form: a closure after the call's
parentheses, or after a plain name, with no `?` after it, which would be
the body's. Test: the generated programs.
