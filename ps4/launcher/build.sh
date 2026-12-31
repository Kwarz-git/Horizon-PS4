#!/usr/bin/env bash
# Builds the launcher for the PS4 and packages it with the game. Needs ../horizon/package.sh and
# fetch.sh run first, OPENORBIS and MESA_BUILD.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export CARGO_PROFILE_RELEASE_LTO=off
export GAME="$here/../horizon/work/out/horizon-client.elf"
[ -f "$GAME" ] || { echo "no $GAME: run ../horizon/package.sh first" >&2; exit 1; }
export ICON="$here/../horizon/sce_sys/icon0.png"
exec "$here/../package.sh" launcher HRZN00011 "Horizon Launcher"
