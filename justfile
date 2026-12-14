# Rustim's tasks.
#
#   just                 list the recipes
#   just ci              the checks of a release on Linux, in order
#   just test -p rustim --test golden

set shell := ["bash", "-euo", "pipefail", "-c"]

# The Rust that tests and lints: what CI's RUST was. Each release of Rust
# brings new clippy lints, so this moves on purpose. Exported, so that it
# also picks the cargo, rustfmt and rust-analyzer the tests start
# themselves, in directories of their own. It needs them all:
# `rustup toolchain install 1.100 --component clippy,rustfmt,rust-analyzer`.
# Without rustfmt, generated Rust is formatted in-process, which drops
# comments, and tests of `rim eject` and of that formatting fail.
export RUSTUP_TOOLCHAIN := env("RUSTIM_RUST", "1.100")

_default:
    @just --list --unsorted

# Build the workspace.
[group('dev')]
build:
    cargo build --workspace

# Run the tests: every one, or what the arguments name, e.g. `just test -p rustim --test golden`.
[group('dev')]
[positional-arguments]
test *args:
    if [ $# -eq 0 ]; then cargo test --workspace --no-fail-fast; else cargo test "$@"; fi

# Clippy on the whole workspace, where a warning fails.
[group('dev')]
clippy:
    cargo clippy --workspace --all-targets -- -D warnings

# The oldest Rust that builds the compiler and the tool: `rust-version` in Cargo.toml.
[group('dev')]
msrv:
    cargo +1.88 check -p rustim -p rustim-cli --all-targets

# The speed test, which means something only when optimized: 100,000 lines in under a second.
[group('dev')]
speed:
    cargo test --release -p rustim --test speed -- --nocapture

# The fuzz test, at `n` damaged files; a case that fails is written to target/fuzz/.
[group('dev')]
fuzz n="300000":
    RIM_FUZZ={{ n }} cargo test --release -p rustim --test fuzz

# `n` generated programs checked against a model of the spec, then read by the tree-sitter grammar; a case that fails is written to target/generated/. They run on half the cores, or on `RIM_GENERATED_THREADS` threads.
[group('dev')]
generated n="100000" seed="0":
    RIM_GENERATED={{ n }} RIM_GENERATED_SEED={{ seed }} cargo test --release -p rustim-cli --test generated -- --nocapture generated_programs
    RIM_GENERATED={{ n }} RIM_GENERATED_SEED={{ seed }} cargo test --release -p tree-sitter-rustim -- --nocapture generated_programs

# The crates of tests/corpus/crates.tsv through `rim import`, downloaded to target/corpus/crates/ first; target/corpus/report.md says what stays Rust and why. Then those with a lock in tests/corpus/locks/ run their own tests as Rust and as Rustim. `RIM_CORPUS=serde,syn` takes only those; imports run on half the cores, or on `RIM_CORPUS_THREADS` threads.
[group('dev')]
corpus:
    #!/usr/bin/env bash
    set -euo pipefail
    dir=target/corpus/crates
    mkdir -p "$dir"
    sum() { if command -v sha256sum > /dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }
    grep -v '^#' tests/corpus/crates.tsv | while IFS=$'\t' read -r name version sha; do
        if [ -d "$dir/$name-$version" ]; then continue; fi
        if [ -n "${RIM_CORPUS:-}" ] && [[ ",$RIM_CORPUS," != *",$name,"* ]]; then continue; fi
        file="$dir/$name-$version.crate"
        curl -sSfL -o "$file" "https://static.crates.io/crates/$name/$name-$version.crate"
        if [ "$(sum "$file")" != "$sha" ]; then
            echo "$name $version: the download is not the .crate that tests/corpus/crates.tsv names" >&2
            exit 1
        fi
        tar -xzf "$file" -C "$dir"
    done
    cargo test --release -p rustim-cli --test corpus -- --ignored --nocapture --test-threads=1

# The playground: its compiler built for WebAssembly, and its tests.
[group('dev')]
website:
    website/build.sh
    node tests/playground.mjs

# The tree-sitter grammar: its parser is what grammar.js generates, and its corpus and highlighting tests pass.
[group('dev')]
tree-sitter:
    #!/usr/bin/env bash
    set -euo pipefail
    cd editors/tree-sitter-rustim
    before=$(mktemp -d)
    trap '/bin/rm -rf "$before"' EXIT
    cp -R src "$before/src"
    npx --yes tree-sitter-cli@0.26.3 generate
    if ! diff -r "$before/src" src > /dev/null; then
        echo "editors/tree-sitter-rustim/src was not what grammar.js generates. It is now: read the diff." >&2
        exit 1
    fi
    npx --yes tree-sitter-cli@0.26.3 test

# The VS Code extension, in a real VS Code.
[group('dev')]
vscode:
    cargo build -p rustim-cli
    cd editors/vscode && npm ci && npm test

# What CI ran on Linux, in order: the tests, clippy, the MSRV, the playground, speed and fuzz, the generated programs and the corpus, the grammar.
[group('dev')]
ci: test clippy msrv website speed fuzz generated corpus tree-sitter

# Recipes for one's own machines, kept out of git.
import? 'local.just'
