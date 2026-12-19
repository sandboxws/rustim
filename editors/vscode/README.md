# Rustim for VS Code

For Rustim (`.rim`) files:

- syntax highlighting, comment toggling, bracket matching and indentation
  rules. Raw `rust` blocks and raw macro bodies are highlighted as Rust;
- through the language server (`rim lsp`): syntax errors and Rustim's own
  lints as you type, rustc's errors and warnings on save, formatting, the
  outline, and with rust-analyzer installed, hover, go to definition, find
  references, completion, rename, signature help, type and parameter hints,
  and a quick fix that imports a name;
- a code lens over each test, each `fn main` and each single-file program
  that runs it in a terminal.

## Install from this repository

The language server is part of `rim`, so install that first
(`cargo install --path crates/rim`). Then:

```
cd editors/vscode
npm install
ln -s "$(pwd)" ~/.vscode/extensions/rustim-1.0.0
```

and reload VS Code. `npm install` fetches the one dependency, the library VS
Code extensions use to talk to a language server. To build an installable
package instead:

```
cd editors/vscode && npm install && npx @vscode/vsce package && code --install-extension rustim-1.0.0.vsix
```

## Settings

| Setting | Default | Meaning |
|---|---|---|
| `rustim.server.path` | `rim` | the `rim` program to run as the server |
| `rustim.rustAnalyzer.enable` | `true` | use rust-analyzer for hover, definitions and completion |
| `rustim.rustAnalyzer.path` | empty | the rust-analyzer to use; empty means the one on `PATH` |

"Rustim: Restart Language Server" in the command palette restarts the server,
which is needed after adding or removing a member of a Cargo workspace.

Without `rim` on the path the extension still highlights; it shows one
warning that the server could not be started.

The grammar in `syntaxes/rustim.tmLanguage.json` is a standard TextMate
grammar, so it also works in other editors that read that format. For other
editors see [../README.md](../README.md).

## Tests

```
cargo build -p rustim-cli
cd editors/vscode && npm install && npm test
```

`npm test` starts the VS Code that is installed (the `code` command, or the
program named by `VSCODE`) with this extension and a profile of its own in a
temporary directory, opens a small project, and checks what the editor then
shows: the language of a `.rim` file, a syntax error, formatting, the
outline, and a hover from rust-analyzer. `RIM` chooses the `rim` to test; the
default is `target/debug/rim`. On Linux without a display, run it under
`xvfb-run`.
