# Releasing Rustim

What a release consists of, and the order to do it in. Nothing here runs by
itself except step 3: a tag starts the release workflow.

The repository must be public from step 3 on: Homebrew downloads the
release's source archive, Zed fetches the grammar, and crates.io and the
marketplace link to it.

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
   lock file), `editors/zed/extension.toml`, `editors/zed/Cargo.toml` and
   `editors/tree-sitter-rustim/tree-sitter.json`; the tag in the `url` of
   `packaging/homebrew/rustim.rb`; the `rustim-X.Y.Z` in `README.md` and
   `editors/vscode/README.md`. Write the release notes as the first section
   of `CHANGELOG.md`, and add a section to `editors/vscode/CHANGELOG.md`:
   in each, the `Unreleased` section, if there is one, named for the
   version.
   `cargo test -p rustim-cli --test release` checks that all of these
   agree, and that each package has the `LICENSE`. Commit.
2. **Check.**
   - On Linux, `just ci` passes: the tests, clippy, the oldest Rust the
     `rust-version` names, the playground, the optimized speed and fuzz
     tests of the README, 100,000 generated programs, the corpus of
     crates, the tree-sitter grammar's tests, and the Zed extension, built
     for WebAssembly as Zed builds it. On Windows,
     `just test`, `just clippy` and `just vscode` pass. (The CI workflow
     that ran these is in `.github/workflows-disabled`.)
   - On a Mac, `just test` passes, with the components of Rust that the
     `justfile` names.
   - `cargo package -p rustim -p rustim-cli` builds both crates from their
     packages alone, as crates.io will.
   - `cargo test -p rustim-cli --test release -- --include-ignored` checks
     that the commit `rev` names in `editors/zed/extension.toml` has this
     grammar. If the grammar changed, commit and push it, then set `rev`
     to that commit's full hash.
   - In `editors/vscode`, `npx @vscode/vsce package`, unzip the `.vsix`,
     and run `RIM_VSCODE_EXTENSION=<unzipped>/extension node test/run.js`:
     the checks in VS Code, on what the marketplace will install.
3. **Tag.** `git tag vX.Y.Z && git push origin vX.Y.Z`. The release
   workflow builds `rim` for Linux (x86-64, ARM), macOS (ARM, Intel) and
   Windows, and makes a GitHub release with the archives, `SHA256SUMS`, and
   `rustim.rb`: the Homebrew formula with this release's URL and checksum.
   Its notes are the section of `CHANGELOG.md` for the version.
4. **crates.io**, in this order, because the tool depends on the library:
   `cargo publish -p rustim`, then `cargo publish -p rustim-cli`.
5. **Homebrew.** Copy `rustim.rb` from the release into the tap repository
   (`homebrew-rustim`, as `Formula/rustim.rb`). Then
   `brew install <owner>/rustim/rustim` works.
6. **VS Code.** In `editors/vscode`: `npx @vscode/vsce publish`, with the
   package checked in step 2. Publishing needs the publisher `rustim` on
   the marketplace, and a token for it.
7. **Zed.** Open a pull request on `zed-industries/extensions` that adds
   this repository as a submodule, at the commit of the tag, and an entry
   in `extensions.toml` with `path = "editors/zed"`. The grammar's `rev`
   was checked in step 2.
8. **Website.** `website/build.sh`, then publish the `website` directory.

## After a release

Install from what was published, on a machine that has never built Rustim:
the binary from the release page, `cargo install rustim-cli`, and the
Homebrew formula. With each one: `rim new hello && cd hello && rim run`,
then `rim test`.
