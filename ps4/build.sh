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

# OpenOrbis' linker script gathers `.data` but not `.data.*` (same for TLS and for constructors with
# a priority). create-fself drops the sections left apart: initialised variables read as zero on the
# console. ps4-kit patches the script the same way.
sed -e 's/\*(\.data);$/*(.data .data.*);/' -e 's/\*(\.data)$/*(.data .data.*)/' \
    -e 's/\*(\.tdata);/*(.tdata .tdata.*);/' -e 's/\*(\.tbss);/*(.tbss .tbss.*);/' \
    -e 's/\*(\.init_array);/KEEP(*(SORT_BY_INIT_PRIORITY(.init_array.*))); KEEP(*(.init_array));/' \
    "$OPENORBIS/link.x" > "$stubs/link.x"
grep -qF '*(.data .data.*)' "$stubs/link.x" || { echo "unexpected $OPENORBIS/link.x" >&2; exit 1; }

flags=(-L "native=$stubs" --cfg 'libc_unstable_freebsd_version="11"' -C force-unwind-tables=yes)
# The console's kqueue predates what `mio` asks of FreeBSD (its waker fails with EINVAL):
# use mio's poll(2) selector and pipe waker instead.
flags+=(--cfg mio_unsupported_force_poll_poll)
# Order matters: the shim and libkernel go before the libraries `std` names, so that the
# kernel's functions (FreeBSD numbering) win over OpenOrbis' musl ones (Linux numbering).
for arg in "$stubs/freebsd_shim.o" "$stubs/heap.o" "-L$OPENORBIS/lib" -lkernel; do
    flags+=("-Zpre-link-arg=$arg")
done
for arg in --no-gc-sections --script "$stubs/link.x" -pie "-L$OPENORBIS/lib" \
    "$OPENORBIS/lib/crt1.o" -lc -lkernel -lunwind -lSceNet -lSceSystemService "-Map=$stubs/link.map"; do
    flags+=(-C "link-arg=$arg")
done
# Cargo does not relink when only one of these changed: their hash is part of the command line.
inputs="$(cat "$stubs/freebsd_shim.o" "$stubs/heap.o" "$stubs/link.x" | sha256sum | cut -c1-16)"
flags+=(-C "link-arg=--defsym=ps4_inputs_$inputs=0")
# The target aborts on a panic. A program that must catch one (the console's compiler: a compile
# error is a panic) sets PS4_UNWIND, since cargo says nothing of its profile's unwinding.
[ -z "${PS4_UNWIND:-}" ] || flags+=(-C panic=unwind)
# Separated by 0x1f so that paths with spaces survive.
CARGO_ENCODED_RUSTFLAGS="$(IFS=$'\x1f'; echo "${flags[*]}")"
export CARGO_ENCODED_RUSTFLAGS

# C code of dependencies (built by the `cc` crate) is compiled against the console's headers.
export CC_x86_64_scei_freebsd=clang-18 CXX_x86_64_scei_freebsd=clang++-18 AR_x86_64_scei_freebsd=llvm-ar-18
# With a Mesa build next to it, ps4-kit's corrected libc headers come first.
overlay=()
if [ -n "${MESA_BUILD:-}" ] && [ -d "$MESA_BUILD/../sysroot/libc-overlay" ]; then
    overlay=(-isystem "$MESA_BUILD/../sysroot/libc-overlay")
fi
export CFLAGS_x86_64_scei_freebsd="--target=x86_64-pc-freebsd12-elf -include $here/shim/missing.h -march=btver2 -funwind-tables -D__PS4__ -D__OPENORBIS__ -D_BSD_SOURCE -D__BSD_VISIBLE -isysroot $OPENORBIS ${overlay[*]} -isystem $OPENORBIS/include"
export CXXFLAGS_x86_64_scei_freebsd="-nostdinc++ -isystem $OPENORBIS/include/c++/v1 $CFLAGS_x86_64_scei_freebsd"
export RUSTC_BOOTSTRAP=1 __CARGO_TESTS_ONLY_SRC_ROOT="$src/library"

cd "$here/$crate"
# CARGO_ARGS: extra arguments for cargo, e.g. --no-default-features.
# shellcheck disable=SC2086
cargo "${CARGO_COMMAND:-build}" --release ${CARGO_ARGS:-} --target "$here/x86_64-scei-freebsd.json" \
    -Zbuild-std=std,panic_abort -Zjson-target-spec
