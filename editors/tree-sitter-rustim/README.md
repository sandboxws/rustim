# tree-sitter-rustim

A [tree-sitter](https://tree-sitter.github.io) grammar for Rustim, for the
editors that highlight with tree-sitter: Neovim, Helix and Zed.

```
grammar.js              the grammar
src/scanner.c           layout, strings, nested comments, raw text
src/parser.c            written by `tree-sitter generate`; do not edit
queries/highlights.scm  highlighting, with Neovim's capture names
queries/injections.scm  Rust inside a `rust` block
queries/folds.scm       folding
queries/helix/          the same queries with Helix's capture names
test/corpus/            trees the grammar must produce
test/highlight/         highlighting the queries must produce
bindings/rust/          the grammar as a Rust crate, and its tests
```

The queries for Zed are in [../zed](../zed).

## What it is, and is not

It is a second parser of the language, kept in step with the real one by a
test: every `.rim` file in this repository must parse without an error. It
was also run over 4,948 files of crates imported with `rim import`, with
none failing.

It does not decide what a name means. `Vec[u8].new()` and `items[0]` are one
shape to it, as they are to Rustim's own parser before it looks at the
spelling; the queries color a Capitalized name as a type. And a string is
one token: the code inside the braces of a format string is not highlighted
on its own.

## Working on it

`tree-sitter` is the [command line tool](https://tree-sitter.github.io/tree-sitter/creating-parsers/1-getting-started.html)
(0.26 was used).

```
tree-sitter generate          # grammar.js -> src/parser.c
tree-sitter test              # test/corpus and test/highlight
tree-sitter parse file.rim    # print a tree
cargo test -p tree-sitter-rustim
```

`cargo test` needs only a C compiler. It parses the repository's Rustim
files, checks that every query fits the grammar, and checks that the Helix
and Zed queries are the main ones renamed (`RIM_BLESS=1` rewrites them).

After a change to the language: change `grammar.js` or `src/scanner.c`, run
`tree-sitter generate`, and add a case to `test/corpus`.

The same tests hold this grammar to the one in the language reference
(`docs/spec.md`, Appendix A): a rule there is a kind of node here, by the
same name, and every rule is read somewhere in `tests/golden`. The two
short lists at the top of `bindings/rust/spec.rs` are the differences that
are meant. After a change to either grammar, `RIM_BLESS=1 cargo test -p
tree-sitter-rustim` rewrites the table of the appendix.

## Setting up an editor

See [../README.md](../README.md).
