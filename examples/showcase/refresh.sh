#!/bin/sh
# Write expected/ and rust/ again from the programs in src/bin: what each
# one prints, and the Rust that `rim emit` writes for it. Run it after
# changing a program, then read the diff. `RIM=path/to/rim` picks the rim.
set -eu
cd "$(dirname "$0")"
rim=${RIM:-rim}
# Without rustfmt, `rim emit` formats with a library that drops comments.
if ! rustfmt --version >/dev/null 2>&1; then
  echo "rustfmt is needed: rustup component add rustfmt" >&2
  exit 1
fi
for src in src/bin/*.rim src/bin/*/main.rim; do
  [ -f "$src" ] || continue
  name=$(basename "$src" .rim)
  [ "$name" = main ] && name=$(basename "$(dirname "$src")")
  NO_COLOR=1 "$rim" run --bin "$name" > "expected/$name.txt"
  "$rim" emit "$src" > "rust/$name.rs"
  echo "$name"
done
