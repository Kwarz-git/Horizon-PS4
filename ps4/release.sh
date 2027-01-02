#!/usr/bin/env bash
# Builds the package a release carries, as ps4/horizon/work/launcher/out/*.pkg: the launcher, the
# game, and the compiler that makes the game's mods on the console.
# Needs horizon/fetch.sh run first, OPENORBIS, MESA_BUILD, and the toolchain's rust-src and
# rustc-dev components.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
work="$here/horizon/work"
export RUSTUP_TOOLCHAIN=1.100.1
made="$here/.release"
rm -rf "$made"; mkdir -p "$made"

echo "release: the game"
# Marks this build: a mod file is made for one.
export HORIZON_PS4_BUILD="$(head -c16 /dev/urandom | od -An -tx1 | tr -d ' \n')"
python3 "$here/horizon/mods.py"
# One codegen unit (Horizon's own release profile keeps its largest crates in 16) and no LTO: a mod
# links against the game's symbols. Two jobs: four run a 16 GB machine out of memory.
CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-2}" CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_LTO=off \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 \
    CARGO_ARGS="-p horizon-game --bin horizon-client --no-default-features --features horizon-extras,system-allocator,controllers,audio --message-format=json-render-diagnostics" \
    "$here/build.sh" horizon/work >"$made/game.json"
mkdir -p "$work/out"
cp "$work/target/x86_64-scei-freebsd/release/horizon-client" "$work/out/horizon-client.elf"
llvm-strip-18 --strip-debug "$work/out/horizon-client.elf"
echo "$HORIZON_PS4_BUILD" >"$work/out/client.id"

echo "release: what the compiler needs of the game"
llvm-nm-18 --defined-only --extern-only "$work/out/horizon-client.elf" | awk '{print $1, $3}' >"$made/game.syms"
grep -q "^[0-9a-f]* horizon_ps4_anchor$" "$made/game.syms"
grep '^{' "$made/game.json" >"$made/game.clean.json"
python3 "$here/rustc/payload.py" "$made/game.clean.json" "$made/game.syms" "$made/rustc-data.bin"
# The disk of a build machine is short.
[ -z "${CI:-}" ] || rm -rf "$work/target"

echo "release: the mod compiler"
CARGO_PROFILE_RELEASE_STRIP=false "$here/rustc/build.sh"
cp "$here/rustc/target/x86_64-scei-freebsd/release/rustc-probe" "$made/compiler.elf"
llvm-strip-18 --strip-debug "$made/compiler.elf"
[ -z "${CI:-}" ] || rm -rf "$here/rustc/target"

echo "release: the launcher and the package"
cargo fetch -q --manifest-path "$work/launcher/Cargo.toml"
COMPILER="$made/compiler.elf" EXTRA_FILE="$made/rustc-data.bin" "$here/launcher/real/build.sh"
