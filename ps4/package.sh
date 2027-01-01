#!/usr/bin/env bash
# Builds a crate and packages it as an installable PKG in <crate>/out/.
# Usage: OPENORBIS=/path/to/OpenOrbis/PS4Toolchain ./package.sh std-probe TITLE_ID "Title"
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
crate="${1:?crate directory}" title_id="${2:?title id, e.g. HRZN00001}" title="${3:?title}"
: "${OPENORBIS:?set OPENORBIS to the OpenOrbis PS4Toolchain directory (v0.5.2)}"
# PkgTool is a .NET program; this avoids its dependency on libicu.
export DOTNET_SYSTEM_GLOBALIZATION_INVARIANT=1
export OO_PS4_TOOLCHAIN="$OPENORBIS"  # create-fself reads this name

"$here/build.sh" "$crate"
# BIN and ICON: for a workspace, whose Cargo.toml names no program.
name="${BIN:-$(sed -n 's/^name = "\(.*\)"/\1/p' "$here/$crate/Cargo.toml" | head -1)}"
out="$here/$crate/out"
elf="$out/$name.elf"
rm -rf "$out"; mkdir -p "$out/sce_sys/about" "$out/sce_module"
# The executable cargo just linked.
cp "$here/$crate/target/x86_64-scei-freebsd/release/$name" "$elf"
llvm-strip-18 --strip-debug "$elf"
# The SDK's default program authority ID. ps4-kit's own ID and authentication info made
# sceVideoOutOpen crash on a PS4 Slim (CE-34878-0), so they are not used.
"$OPENORBIS/bin/linux/create-fself" -in="$elf" -out="$out/$name.oelf" \
    --eboot "$out/eboot.bin" --paid 0x3800000000000011
# A second writable segment makes the console refuse to start the program (CE-41839-5).
[ "$(llvm-readelf-18 -lW "$out/$name.oelf" | grep -cE '^ *LOAD .* RW ')" = 1 ] ||
    { echo "$name.oelf: expected one writable segment" >&2; exit 1; }

# GAME: a second program, carried as client.bin for the first one to start.
extra=""
if [ -n "${GAME:-}" ]; then
    "$OPENORBIS/bin/linux/create-fself" -in="$GAME" -out="$out/client.oelf" \
        --eboot "$out/client.bin" --paid 0x3800000000000011
    extra=client.bin
fi

# COMPILER: the mod compiler (rustc/), carried as compiler.bin; EXTRA_FILE is then its data.
if [ -n "${COMPILER:-}" ]; then
    "$OPENORBIS/bin/linux/create-fself" -in="$COMPILER" -out="$out/compiler.oelf" \
        --eboot "$out/compiler.bin" --paid 0x3800000000000011
    extra="$extra compiler.bin"
fi

# The console gives programs no list of certificate authorities: carry Mozilla's, as the build
# machine has it (Debian and Ubuntu: the ca-certificates package).
awk 1 /usr/share/ca-certificates/mozilla/*.crt >"$out/cacert.pem"

# Modules every package carries: they come from the SDK and are not kept in this repository.
sample="$OPENORBIS/samples/hello_world"
cp "$sample"/sce_module/*.prx "$out/sce_module/"
cp "$sample/sce_sys/about/right.sprx" "$out/sce_sys/about/"
cp "${ICON:-$here/$crate/sce_sys/icon0.png}" "$out/sce_sys/icon0.png"

content_id="IV0000-${title_id}_00-HORIZONPS4000000"
tool="$OPENORBIS/bin/linux/PkgTool.Core"
sfo="$out/sce_sys/param.sfo"
"$tool" sfo_new "$sfo"
set_entry() { "$tool" sfo_setentry "$sfo" "$1" --type "$2" --maxsize "$3" --value "$4"; }
set_entry APP_TYPE Integer 4 1
set_entry APP_VER Utf8 8 1.00
set_entry ATTRIBUTE Integer 4 0
set_entry CATEGORY Utf8 4 gd
set_entry CONTENT_ID Utf8 48 "$content_id"
set_entry DOWNLOAD_DATA_SIZE Integer 4 0
set_entry SYSTEM_VER Integer 4 0
set_entry TITLE Utf8 128 "$title"
set_entry TITLE_ID Utf8 12 "$title_id"
set_entry VERSION Utf8 8 1.00

# The game loads WebAssembly mods with one shared Rust std, which it reads from beside itself.
if [ -n "${GAME:-}" ] || [ "$name" = horizon-client ]; then
    (cd "$here/horizon/work" &&
        cargo +1.100.1 run --locked --release -p cargo-horizon-mod -- wasm-std "$out/horizon-wasm-std.wasm")
    extra="$extra horizon-wasm-std.wasm"
fi

# EXTRA_FILE: one more file for the package to carry, under its own name.
if [ -n "${EXTRA_FILE:-}" ]; then
    cp "$EXTRA_FILE" "$out/"
    extra="$extra $(basename "$EXTRA_FILE")"
fi

cd "$out"
"$OPENORBIS/bin/linux/create-gp4" -out pkg.gp4 --content-id="$content_id" --files \
    "eboot.bin cacert.pem sce_sys/about/right.sprx sce_sys/param.sfo sce_sys/icon0.png $extra $(echo sce_module/*.prx)"
"$tool" pkg_build pkg.gp4 .
ls -l "$out/$content_id.pkg"
