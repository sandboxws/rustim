# Editor support

Two parts, which an editor can use together or alone:

- `rim lsp`, a language server. Any editor that speaks the Language Server
  Protocol can use it; it talks on stdin and stdout.
- Syntax highlighting: a TextMate grammar in the VS Code extension, and a
  tree-sitter grammar in [tree-sitter-rustim](tree-sitter-rustim) for
  Neovim, Helix and Zed.

## The language server

| Feature | Needs |
|---|---|
| syntax errors as you type | nothing |
| Rustim's own lints as you type, at the levels of `[package.metadata.rustim.lints]` | nothing |
| rustc's errors and warnings, on open and on save | cargo |
| formatting (the same as `rim fmt`) | nothing |
| outline of the file | nothing |
| code lenses that run a test, `fn main` or a single-file program | nothing |
| hover, go to definition, type definition, implementations, references | rust-analyzer |
| completion, with the `use` line of a name not yet imported | rust-analyzer |
| rename, across the `.rim` and `.rs` files of the project | rust-analyzer |
| signature help | rust-analyzer |
| hints: types that were not written, parameter names | rust-analyzer |
| quick fix: import a name that is not in scope | rust-analyzer |

If the editor reports file changes (`workspace/didChangeWatchedFiles`, as
VS Code does), a change to a `Cargo.toml` starts rust-analyzer again, and a
`.rim` or `.rs` file changed outside the editor, by `git checkout` say, is
checked again, and rust-analyzer is given its new Rust.

A `.rim` file in no package is a single-file program, as `rim run` takes it,
and has every row too: the server checks it and runs rust-analyzer on it in
the package that `rim run` builds it in, in the cache directory (spec 12).

A code lens carries the command `rustim.run`, which the editor carries out,
with one argument: `{ "kind", "label", "range", "cwd", "args" }`, and for a
test `"testPath"`, the name `cargo test` gives it. It means: run `rim` with
`args` in the directory `cwd`, such as `rim test rim_tests::adds -- --exact`.
The VS Code extension runs it in a terminal; another editor needs a handler
of its own for the command. The custom request `rim/runnables`, with a
`textDocument`, answers the same list without the lenses, for any `.rim`
file: one that is not open is read from disk. An editor that can do
neither can run `rim test FILE.rim:LINE`, the test written over a line,
and `rim test FILE.rim`, the tests written in a file: `rim` gives them
their names.

Rustim does no type checking of its own, so for the rust-analyzer rows the server
runs rust-analyzer on the Rust it generates and translates positions in both
directions. `rustup component add rust-analyzer` installs it. Signatures in a
hover and in the completion list are respelled as Rustim (`-> &Shape?`, not
`-> Option<&Shape>`); documentation is shown as its author wrote it. Without
rust-analyzer, or with `rim lsp --no-rust-analyzer`, the other rows still
work.

`rim lsp --rust-analyzer <path>` or the `RIM_RUST_ANALYZER` environment
variable chooses a particular rust-analyzer.

## VS Code

See [vscode/README.md](vscode/README.md).

## Neovim (0.11 or later)

```lua
vim.filetype.add({ extension = { rim = "rustim" } })

vim.lsp.config("rim", {
  cmd = { "rim", "lsp" },
  filetypes = { "rustim" },
  root_markers = { "Cargo.toml" },
})
vim.lsp.enable("rim")
```

For highlighting, build the parser and put it and the queries where Neovim
looks for them (any directory of `runtimepath` will do):

```
cd editors/tree-sitter-rustim
mkdir -p ~/.local/share/nvim/site/parser ~/.local/share/nvim/site/queries/rustim
cc -O2 -shared -fPIC -I src src/parser.c src/scanner.c -o ~/.local/share/nvim/site/parser/rustim.so
cp queries/*.scm ~/.local/share/nvim/site/queries/rustim/
```

```lua
vim.api.nvim_create_autocmd("FileType", {
  pattern = "rustim",
  callback = function()
    vim.treesitter.start()
    vim.wo.foldmethod = "expr"
    vim.wo.foldexpr = "v:lua.vim.treesitter.foldexpr()"
  end,
})
```

A `rust` block is highlighted as Rust if a Rust parser is installed.

## Helix

In `~/.config/helix/languages.toml`:

```toml
[language-server.rim]
command = "rim"
args = ["lsp"]

[[language]]
name = "rustim"
scope = "source.rustim"
file-types = ["rim"]
roots = ["Cargo.toml"]
comment-tokens = ["//", "///", "//!"]
block-comment-tokens = { start = "/*", end = "*/" }
indent = { tab-width = 2, unit = "  " }
language-servers = ["rim"]

[[grammar]]
name = "rustim"
source = { path = "/path/to/rustim/editors/tree-sitter-rustim" }
```

Then build the grammar and give Helix its queries:

```
hx --grammar build
mkdir -p ~/.config/helix/runtime/queries/rustim
cp editors/tree-sitter-rustim/queries/helix/*.scm ~/.config/helix/runtime/queries/rustim/
```

## Zed

[zed](zed) is an extension with the grammar, highlighting, the outline,
bracket matching and the language server. It starts `rim lsp` with the
`rim` on the PATH, or with the one the settings name:

```json
"lsp": { "rim": { "binary": { "path": "/path/to/rim" } } }
```

Each `test "..."` gets a run button, whose tasks run
`rim test file.rim:LINE`, the test written there, or `rim test file.rim`,
the tests of the file. Zed builds the extension's code for WebAssembly,
with Rust installed by rustup.

Zed builds the grammar from a Git repository, at the commit named in
`zed/extension.toml`, so the extension as it is in the repository works
once that commit is on GitHub. To install it from a checkout instead:

```
editors/zed/dev-extension.sh
```

This writes `target/zed-extension`, a copy of the extension that takes the
grammar from the checkout, at its last commit. In Zed, run
`zed: install dev extension` and choose that directory. Run the script
again after committing a change to the grammar.

The Helix and Zed setups were written from those editors' documentation and
checked against the grammar (every query compiles), but have not been run in
the editors themselves. The Neovim one was run in Neovim 0.12.

## Limits

- Rename changes a name where it is written in a `.rim` or `.rs` file. A use
  that exists only in the generated Rust has nothing to change.
- The only code action is the import fix. rust-analyzer's other assists are
  edits to the generated Rust.
- Completion inserts a name, and a `use` line where one is needed. Other
  edits that rust-analyzer adds to a completion are to the generated Rust
  and are left out.
- rustc's errors are as fresh as the last save, as with rust-analyzer's own
  `cargo check`.
- A string is one token to the highlighters: the code inside the braces of a
  format string has the string's color.
