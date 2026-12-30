#!/usr/bin/env bash
# Fetches Horizon (LGPL-3.0) at the commit the port is made against into work/, and applies the
# patches of patches/. Running it again starts over from that commit.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
commit=2b709dca39c6773a630b03e8445a5d119c4867ea
work="$here/work"
if [ ! -d "$work/.git" ]; then
    git init -q "$work"
    git -C "$work" remote add origin https://github.com/horizon-rust/horizon
fi
git -C "$work" cat-file -e "$commit^{commit}" 2>/dev/null || git -C "$work" fetch -q --depth 1 origin "$commit"
git -C "$work" checkout -q -f "$commit"
git -C "$work" clean -qfd
for patch in "$here"/patches/*.patch; do git -C "$work" apply "$patch"; done
echo "Horizon $commit with $(ls "$here"/patches/*.patch | wc -l) patch(es) in $work"
