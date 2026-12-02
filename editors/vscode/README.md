# Rustim for VS Code

Syntax highlighting, comment toggling, bracket matching and indentation rules
for Rustim (`.rim`) files. Raw `rust` blocks and raw macro bodies are
highlighted as Rust.

## Install from this repository

```
ln -s "$(pwd)/editors/vscode" ~/.vscode/extensions/rustim-0.1.0
```

Then reload VS Code. To build an installable package instead:

```
cd editors/vscode && npx @vscode/vsce package && code --install-extension rustim-0.1.0.vsix
```

The grammar in `syntaxes/rustim.tmLanguage.json` is a standard TextMate
grammar, so it also works in other editors that read that format.
