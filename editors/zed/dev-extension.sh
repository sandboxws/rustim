#!/bin/sh
# Write a copy of this extension that Zed can install from this checkout
# (`zed: install dev extension`), with the grammar taken from here instead
# of GitHub. Zed builds the grammar as it is in the last commit, so commit
# a change to it before running this again.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out="$root/target/zed-extension"

rev=$(git -C "$root" rev-parse HEAD)
if [ -n "$(git -C "$root" status --porcelain -- editors/tree-sitter-rustim)" ]; then
  echo "note: editors/tree-sitter-rustim has changes that are not committed; Zed builds commit $rev without them" >&2
fi

rm -rf "$out"
mkdir -p "$out"
cp -R "$here/languages" "$out/languages"
cp -R "$here/src" "$out/src"
cp "$here/Cargo.toml" "$here/LICENSE" "$out/"
if [ -f "$here/Cargo.lock" ]; then cp "$here/Cargo.lock" "$out/"; fi
sed -e "s|^repository = \"https://github.com/[^\"]*\"\$|repository = \"file://$root\"|" \
    -e "s|^rev = .*|rev = \"$rev\"|" \
    "$here/extension.toml" > "$out/extension.toml"

echo "Written $out"
echo "In Zed: zed: install dev extension, and choose that directory."
