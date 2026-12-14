#!/bin/sh
# Write THIRD-PARTY-LICENSES.txt (README, Development): the license texts come
# from cargo-about, which crates are built from Cargo itself. cargo-about 0.8.4
# loses a built crate behind a target-specific optional dependency
# (yeslogic-fontconfig-sys); such a crate is added with its own license file.
# Needs cargo-about and jq.
set -eu
cd "$(dirname "$0")/.."
out=THIRD-PARTY-LICENSES.txt
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
line=$(printf '%080d' 0 | tr 0 =)

cargo about generate --locked -c packaging/about.toml -o "$out" packaging/about.hbs
# "name version" of every crate built into the programs for Linux and Windows
for target in x86_64-unknown-linux-gnu x86_64-pc-windows-gnu; do
    cargo tree --locked -e normal --target "$target" --prefix none --format '{p}'
done | sed 's/ v/ /; s/ (.*//' | grep -v '^open-dl120th ' | sort -u > "$tmp/built"
sed -n 's/^- //p' "$out" | sort -u > "$tmp/listed"
cargo metadata --locked --format-version 1 > "$tmp/meta"

comm -23 "$tmp/built" "$tmp/listed" | while read -r name version; do
    pkg=".packages[] | select(.name == \"$name\" and .version == \"$version\")"
    dir=$(dirname "$(jq -r "$pkg.manifest_path" "$tmp/meta")")
    find "$dir" -maxdepth 1 -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' \) | sort > "$tmp/files"
    if [ ! -s "$tmp/files" ]; then
        echo "$name $version has no license file: add its text by hand" >&2
        exit 1
    fi
    printf '\n%s\n%s, used by:\n- %s %s\n' "$line" "$(jq -r "$pkg.license" "$tmp/meta")" "$name" "$version"
    while read -r file; do
        printf '\n'
        cat "$file"
    done < "$tmp/files"
done >> "$out"

# the rest of Cargo.lock, so that the test can compare the file with it whole
sed -n 's/^- //p' "$out" | sort -u > "$tmp/listed"
awk -F'"' '/^name = "/ { name = $2 } /^version = "/ { print name " " $2 }' Cargo.lock |
    grep -v '^open-dl120th ' | sort -u > "$tmp/locked"
{
    printf '\n%s\n' "$line"
    echo 'Also in Cargo.lock, but built neither for Linux nor for Windows:'
    comm -23 "$tmp/locked" "$tmp/listed" | sed 's/^/- /'
} >> "$out"
