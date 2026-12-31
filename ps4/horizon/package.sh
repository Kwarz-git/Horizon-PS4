#!/usr/bin/env bash
# Builds Horizon's client for the PS4 and packages it as horizon/work/out/*.pkg.
# Needs fetch.sh run first, OPENORBIS and MESA_BUILD.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
export BIN=horizon-client ICON="$here/sce_sys/icon0.png"
# Without LTO: a shorter build while the port is being worked on.
export CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16
export CARGO_ARGS="-p horizon-game --bin horizon-client --no-default-features --features horizon-extras,system-allocator,controllers,audio --keep-going"
# Marks this build: a mod file is made for one.
export HORIZON_PS4_BUILD="$(head -c16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
# The mods of mods/mods.txt, built into the game.
python3 "$here/mods.py"
"$here/../package.sh" horizon/work HRZN00010 "Horizon"
echo "$HORIZON_PS4_BUILD" > "$here/work/out/client.id"
# The mods of mods/loadable.txt, one file each.
for shim in "$here"/work/crates/horizon-ps4-mod-*/; do
    [ -d "$shim" ] || continue
    id="${shim%/}"; id="${id##*/horizon-ps4-mod-}"; id="${id//-/_}"
    # A mod that cannot be made into a file is left out, and said; the others go on.
    python3 "$here/modpack.py" "$id" "$here/work/out/$id.hps4" || echo "modpack: $id left out"
done
