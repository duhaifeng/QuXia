#!/usr/bin/env bash
# Both platform scripts stage only their own artifacts, next to the release build.
set -euo pipefail
umask 022
cd "$(dirname "${BASH_SOURCE[0]}")/.."

if [[ $# -gt 1 || ( $# -eq 1 && $1 != --skip-build ) ]]; then
    echo "Usage: bash $0 [--skip-build]" >&2
    exit 2
fi

export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target}"
if [[ $# -eq 0 ]]; then
    cargo build --release -p quxia-desktop --locked
fi

binary="$CARGO_TARGET_DIR/release/quxia"
if [[ ! -f "$binary" || ! -x "$binary" ]]; then
    echo "Missing native executable: $binary" >&2
    exit 1
fi

version=$(awk -F '"' '/^version *=/ { print $2; exit }' crates/desktop/Cargo.toml)
if [[ ! $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Expected a release version in crates/desktop/Cargo.toml" >&2
    exit 1
fi

out="$CARGO_TARGET_DIR/release/bundle/native"
mkdir -p "$out"
work=$(mktemp -d "$out/.quxia.XXXXXX")
trap 'rm -rf "$work"' EXIT
