#!/usr/bin/env bash
# Builds Horizon's desktop launcher for the PS4, packaged with the game, as
# ../../horizon/work/launcher/out/*.pkg. Needs ../../horizon/fetch.sh and package.sh run first,
# OPENORBIS and MESA_BUILD. Experimental: only Play is adapted to the console.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
ps4="$here/../.."
work="$ps4/horizon/work"
"$here/../fetch.sh"
if [ ! -d "$work/third_party/tokio" ]; then
    tokio="$(ls -d "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/tokio-1.54.2 | head -1)"
    cp -r "$tokio" "$work/third_party/tokio"
    for patch in "$here"/*.patch; do git -C "$work" apply "$patch"; done
fi
export GAME="$work/out/horizon-client.elf"
[ -f "$GAME" ] || { echo "no $GAME: run ../../horizon/package.sh first" >&2; exit 1; }
export HORIZON_PS4_VERSION="$(cat "$ps4/VERSION")"
export BIN=horizon-launcher ICON="$ps4/horizon/sce_sys/icon0.png" CARGO_ARGS="--bin horizon-launcher"
# create-fself needs the symbols the launcher's own profile strips.
export CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
exec "$ps4/package.sh" horizon/work/launcher HRZN00011 "Horizon Launcher"
