#!/usr/bin/env bash
# Cross-compiles a crate of this directory for PS4 and packages it.
# Usage: OPENORBIS=/path/to/OpenOrbis/PS4Toolchain ./build.sh std-probe
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
crate="${1:?crate directory, e.g. std-probe}"
: "${OPENORBIS:?set OPENORBIS to the OpenOrbis PS4Toolchain directory (v0.5.2)}"
export RUSTUP_TOOLCHAIN=1.100.1

# std with the patches of std-patches/, in a private copy of rust-src.
src="$here/.std-src"
stock="$(rustc --print sysroot)/lib/rustlib/src/rust"
[ -d "$stock/library" ] || { echo "run: rustup component add rust-src --toolchain $RUSTUP_TOOLCHAIN" >&2; exit 1; }
stamp="$(cat "$here"/std-patches/*.patch | sha256sum)"
if [ "$(cat "$src/.stamp" 2>/dev/null)" != "$stamp" ]; then
    rm -rf "$src"; mkdir -p "$src"
    cp -r "$stock/library" "$src/library"
    for patch in "$here"/std-patches/*.patch; do patch -d "$src" -p1 --quiet < "$patch"; done
    echo "$stamp" > "$src/.stamp"
fi

# Libraries `std` names on FreeBSD that the console does not have: empty archives
# satisfy the linker, and anything really missing shows up as an undefined symbol.
stubs="$here/.stubs"
mkdir -p "$stubs"
for lib in execinfo gcc_s kvm memstat procstat devstat; do
    [ -f "$stubs/lib$lib.a" ] || llvm-ar-18 rcs "$stubs/lib$lib.a"
done

cc=(clang-18 --target=x86_64-pc-freebsd12-elf -march=btver2 -O2 -fPIC -funwind-tables -ffreestanding)
"${cc[@]}" -Wall -Wextra -Werror -c "$here/shim/freebsd_shim.c" -o "$stubs/freebsd_shim.o"
"${cc[@]}" -isystem "$OPENORBIS/include" -c "$here/shim/heap.c" -o "$stubs/heap.o"

flags=(-L "native=$stubs" --cfg 'libc_unstable_freebsd_version="11"' -C force-unwind-tables=yes)
# Order matters: the shim and libkernel go before the libraries `std` names, so that the
# kernel's functions (FreeBSD numbering) win over OpenOrbis' musl ones (Linux numbering).
for arg in "$stubs/freebsd_shim.o" "$stubs/heap.o" "-L$OPENORBIS/lib" -lkernel; do
    flags+=("-Zpre-link-arg=$arg")
done
for arg in --no-gc-sections --script "$OPENORBIS/link.x" -pie "-L$OPENORBIS/lib" \
    "$OPENORBIS/lib/crt1.o" -lc -lkernel -lunwind -lSceNet -lSceRandom "-Map=$stubs/link.map"; do
    flags+=(-C "link-arg=$arg")
done
# Separated by 0x1f so that paths with spaces survive.
CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${flags[*]}")"
export CARGO_ENCODED_RUSTFLAGS
export RUSTC_BOOTSTRAP=1 __CARGO_TESTS_ONLY_SRC_ROOT="$src/library"

cd "$here/$crate"
cargo build --release --target "$here/x86_64-scei-ps4.json" \
    -Zbuild-std=std,panic_abort -Zjson-target-spec
