#!/usr/bin/env bash
# Experimental (MIXINS.md): a copy of work/ in staged/ that mods can patch. horizon-stage gives
# each of the game's functions a slot a patched copy can be put in, and makes its internals public.
# Needs fetch.sh run first. Build staged/ as work/ is built.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$here/work" staged="$here/staged"
commit=94a28eb7fe228b2986138f1e9a7c390ac1a7ff3d
export RUSTUP_TOOLCHAIN=1.100.1
# The tool runs on this computer: its own build folder, kept between runs.
cargo build -q --locked --release --manifest-path "$work/Cargo.toml" --target-dir "$here/stage-tool" \
    -p horizon-stage --bin horizon-stage
mkdir -p "$staged"
# A fresh copy, but its build folder.
find "$staged" -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} +
tar -C "$work" --exclude=./target --exclude=./out --exclude=./.git -cf - . | tar -C "$staged" -xf -
"$here/stage-tool/release/horizon-stage" "$staged" "$staged/points.json" "$staged/internals.json" "$commit"
