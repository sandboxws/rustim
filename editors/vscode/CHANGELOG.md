# Changes

## Unreleased

- A code lens over each test and each `fn main` runs it in a terminal, as
  does one over the first statement of a single-file program.
- The language server reports Rustim's own lints as you type:
  `dense_body`, a function or test that runs over 20 lines without a blank
  line.

## 1.0.0

The first version.

- Syntax highlighting, comment toggling, bracket matching and indentation
  rules for `.rim` files; Rust highlighting inside `rust` blocks.
- A client for `rim lsp`: syntax errors as you type, rustc's errors on save,
  formatting, the outline.
- With rust-analyzer: hover, go to definition, find references, completion,
  rename, signature help, type and parameter hints, and the import fix.
