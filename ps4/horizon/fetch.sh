#!/usr/bin/env bash
# Fetches Horizon (LGPL-3.0) at the commit the port is made against into work/, and applies the
# patches of patches/. Running it again starts over from that commit.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
commit=94a28eb7fe228b2986138f1e9a7c390ac1a7ff3d
work="$here/work"
if [ ! -d "$work/.git" ]; then
    git init -q "$work"
    git -C "$work" remote add origin https://github.com/horizon-rust/horizon
fi
git -C "$work" cat-file -e "$commit^{commit}" 2>/dev/null || git -C "$work" fetch -q --depth 1 origin "$commit"
git -C "$work" checkout -q -f "$commit"
git -C "$work" clean -qfd
# winit gets a PS4 platform: a copy of the released crate (cargo checks it against Cargo.lock),
# with winit/ps4.rs added and the patches of patches/ applied to it.
cargo fetch -q --locked --manifest-path "$work/Cargo.toml"
winit=("${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/winit-0.30.13)
mkdir -p "$work/third_party"
# Copies of an earlier run: a file their own .gitignore hides survives the clean above.
rm -rf "$work/third_party/winit" "$work/third_party/gilrs-core" "$work/third_party/cpal" "$work/third_party/tokio"
cp -r "${winit[0]}" "$work/third_party/winit"
mkdir "$work/third_party/winit/src/platform_impl/ps4"
cp "$here/winit/ps4.rs" "$work/third_party/winit/src/platform_impl/ps4/mod.rs"
# Likewise the controller library, with gilrs/ps4.rs.
gilrs=("${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/gilrs-core-0.6.8)
cp -r "${gilrs[0]}" "$work/third_party/gilrs-core"
mkdir "$work/third_party/gilrs-core/src/platform/ps4"
cp "$here/gilrs/ps4.rs" "$work/third_party/gilrs-core/src/platform/ps4/mod.rs"
# And the audio library, with cpal/ps4.rs.
cpal=("${CARGO_HOME:-$HOME/.cargo}"/registry/src/*/cpal-0.16.0)
cp -r "${cpal[0]}" "$work/third_party/cpal"
mkdir "$work/third_party/cpal/src/host/ps4"
cp "$here/cpal/ps4.rs" "$work/third_party/cpal/src/host/ps4/mod.rs"
for patch in "$here"/patches/*.patch; do git -C "$work" apply "$patch"; done
python3 "$here/mods.py"
echo "Horizon $commit with $(ls "$here"/patches/*.patch | wc -l) patch(es) in $work"
