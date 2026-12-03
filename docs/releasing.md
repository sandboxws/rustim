# Releasing Rustim

What a release consists of, and the order to do it in. Nothing here runs by
itself except step 3: a tag starts the release workflow.

The workflows are switched off for now: they are in `.github/workflows-tmp`,
where GitHub does not look. Move the directory back to `.github/workflows`
to switch them on; steps 2 and 3 need them.

## Names

| Where | Name | Installs |
|---|---|---|
| crates.io | `rustim` | the compiler library |
| crates.io | `rustim-cli` | the `rim` command (`rim` is taken on crates.io by a text editor) |
| GitHub Releases | `rim-vX.Y.Z-<target>.tar.gz` / `.zip` | the `rim` binary |
| Homebrew | `rustim` (formula in `packaging/homebrew`) | the `rim` binary, built from source |
| VS Code marketplace | publisher `rustim`, extension `rustim` | `editors/vscode` |
| Zed extensions | id `rustim` | `editors/zed` |

## Steps

1. **Version.** Set `version` in the root `Cargo.toml` (`[workspace.package]`)
   and the `version` of the `rustim` dependency in `crates/rim/Cargo.toml`;
   `version` in `editors/vscode/package.json` (and `npm install` for its
   lock file), `editors/zed/extension.toml` and
   `editors/tree-sitter-rustim/tree-sitter.json`; the tag in the `url` of
   `packaging/homebrew/rustim.rb`; a section in `editors/vscode/CHANGELOG.md`.
   Commit.
2. **Check.** CI is green on `main`. Locally:
   `cargo package -p rustim -p rustim-cli` builds both crates from their
   packages alone, as crates.io will.
3. **Tag.** `git tag vX.Y.Z && git push origin vX.Y.Z`. The release
   workflow builds `rim` for Linux (x86-64, ARM), macOS (ARM, Intel) and
   Windows, and makes a GitHub release with the archives, `SHA256SUMS`, and
   `rustim.rb`: the Homebrew formula with this release's URL and checksum.
4. **crates.io**, in this order, because the tool depends on the library:
   `cargo publish -p rustim`, then `cargo publish -p rustim-cli`.
5. **Homebrew.** Copy `rustim.rb` from the release into the tap repository
   (`homebrew-rustim`, as `Formula/rustim.rb`). Then
   `brew install <owner>/rustim/rustim` works.
6. **VS Code.** In `editors/vscode`: `npx @vscode/vsce package`, try the
   `.vsix` (`code --install-extension rustim-X.Y.Z.vsix`), then
   `npx @vscode/vsce publish`. Publishing needs a token for the publisher.
7. **Zed.** In `editors/zed/extension.toml`, set the grammar's `rev` to the
   commit of the tag (a full hash: the extension registry does not take a
   branch name). Then open a pull request on `zed-industries/extensions` that
   adds this repository as a submodule and an entry in `extensions.toml`,
   with `path = "editors/zed"`.
8. **Website.** `website/build.sh`, then publish the `website` directory.

## After a release

Install from what was published, on a machine that has never built Rustim:
the binary from the release page, `cargo install rustim-cli`, and the
Homebrew formula. With each one: `rim new hello && cd hello && rim run`,
then `rim test`.
