#!/usr/bin/env bash
# Experimental: Rust's compiler as a PS4 program, with Cranelift in place of LLVM.
# Usage: OPENORBIS=/path/to/toolchain ./build.sh [check]
# Needs: rustup component add rust-src rustc-dev
# files/ (the libraries the test carries) is filled from the first build, see README.md.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
sys="$(rustc --print sysroot)"
if [ ! -d "$here/compiler" ]; then
    cp -r "$sys/lib/rustlib/rustc-src/rust/compiler" "$sys/lib/rustlib/rustc-src/rust/Cargo.lock" "$here/"
    mkdir -p "$here/library"
    cp -r "$sys/lib/rustlib/src/rust/library/proc_macro" "$here/library/"
    python3 "$here/macros.py" "$here/../horizon/work/crates/horizon-mod-api-macros" "$here/macros"
    # serde's derives, of the version the game is built with.
    serde="$(sed -n '/^name = "serde_derive"/{n;s/version = "\(.*\)"/\1/p}' "$here/../horizon/work/Cargo.lock")"
    python3 "$here/macros.py" "$(echo "${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/"serde_derive-$serde")" "$here/serde-macros"
    patch -d "$here" -p1 --quiet < "$here/compiler.patch"
fi
export PS4_UNWIND=1 CFG_RELEASE=1.100.1 CFG_RELEASE_CHANNEL=stable CFG_VERSION="1.100.1 (20ddd0171 2026-11-25)"
export CFG_VER_HASH=20ddd01716a87c0fcf06ae4752d85a4abc15bcdf CFG_VER_DATE=2026-11-25 CFG_SHORT_COMMIT_HASH=20ddd0171
export CFG_COMPILER_HOST_TRIPLE=x86_64-scei-freebsd RUSTC_INSTALL_BINDIR=bin CFG_LIBDIR_RELATIVE=lib
# The sources come without the documentation tests some crates include: empty files do.
for _ in $(seq 8); do
    if CARGO_COMMAND="${1:-build}" CARGO_ARGS="--keep-going -Zbuild-std=std,panic_abort,panic_unwind,proc_macro" \
        "$here/../build.sh" rustc 2>&1 | tee "$here/build.log"; then exit 0; fi
    missing="$(grep -oE "couldn't read \`[^\`]+\`" "$here/build.log" | cut -d'`' -f2)" || exit 1
    for f in $missing; do f="$(realpath -m "$here/$f")"; case "$f" in "$here"/*) mkdir -p "$(dirname "$f")"; touch "$f" ;; esac; done
done
exit 1
