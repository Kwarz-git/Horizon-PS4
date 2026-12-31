#!/usr/bin/env bash
# Copies the launcher's wgpu-hal into third_party/ with the PS4 patch. Run once before building.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
registry="$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/index.crates.io-*/wgpu-hal-30.0.2 | head -1)"
rm -rf "$here/third_party"; mkdir -p "$here/third_party"
cp -r "$registry" "$here/third_party/wgpu-hal"
patch -d "$here/third_party/wgpu-hal" -p1 --quiet < "$here/patches/0001-wgpu-hal-ps4.patch"
