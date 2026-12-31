#!/usr/bin/env bash
# Builds Horizon's client for the PS4 and packages it as horizon/work/out/*.pkg.
# Needs fetch.sh run first, OPENORBIS and MESA_BUILD.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export BIN=horizon-client ICON="$here/sce_sys/icon0.png"
# Without LTO: a shorter build while the port is being worked on.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_ARGS="-p horizon-game --bin horizon-client --no-default-features --features horizon-extras,system-allocator,controllers,audio"
# The mods of mods/mods.txt, built into the game.
python3 "$here/mods.py"
exec "$here/../package.sh" horizon/work HRZN00010 "Horizon"
