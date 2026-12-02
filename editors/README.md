# Editor support

`rim lsp` is a language server. Any editor that speaks the Language Server
Protocol can use it; it talks on stdin and stdout.

| Feature | Needs |
|---|---|
| syntax errors as you type | nothing |
| rustc's errors and warnings, on open and on save | cargo |
| formatting (the same as `rim fmt`) | nothing |
| outline of the file | nothing |
| hover, go to definition, type definition, implementations, references | rust-analyzer |
| completion | rust-analyzer |

Rustim does no type checking of its own, so for the last two rows the server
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
comment-token = "//"
indent = { tab-width = 2, unit = "  " }
language-servers = ["rim"]
```

## Limits

- Rename and code actions are not offered: rust-analyzer's edits are edits to
  the generated Rust.
- Completion inserts names only. It does not add `use` lines.
- rustc's errors are as fresh as the last save, as with rust-analyzer's own
  `cargo check`.
- After adding or removing a workspace member, restart the server.
