#!/usr/bin/env bash
# The crates of tests/corpus/crates.tsv, downloaded to target/corpus/crates/
# and unpacked there, each checked against the sha256 the list gives. A
# crate already there is kept. `RIM_CORPUS=serde,syn` takes only those.
set -euo pipefail
cd "$(dirname "$0")/../.."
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
