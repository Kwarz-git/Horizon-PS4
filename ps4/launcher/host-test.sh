#!/usr/bin/env bash
# Runs the launcher's platform on a Linux PC with a software Vulkan driver (lavapipe), no window
# and a scripted controller: what can be checked without a console. Passes if it draws, takes
# the clicks and closes.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here"
./fetch.sh
# The same headless surface the console's patch uses, for this run only.
instance=third_party/wgpu-hal/src/vulkan/instance.rs
sed -i 's/if cfg!(target_vendor = "scei") {/if true {/; s/#\[cfg(target_vendor = "scei")\]\n        {/&/' "$instance"
python3 - "$instance" <<'PY'
import sys
path = sys.argv[1]
text = open(path).read()
marker = '#[cfg(target_vendor = "scei")]\n        {\n            let _ = (display_handle, window_handle);'
assert text.count(marker) == 1
open(path, "w").write(text.replace(marker, marker.split("\n", 1)[1]))
PY
trap './fetch.sh' EXIT
log="$(mktemp)"
RUSTUP_TOOLCHAIN=1.100.1 cargo run --release --target x86_64-unknown-linux-gnu 2>&1 | tee "$log" | grep -E '^(launcher:|error|thread)|panicked|BorrowMut|RefCell' || true
grep -q 'first frame drawn' "$log" && grep -q 'clicked' "$log" && grep -q 'launcher: closing' "$log" && ! grep -q panicked "$log" && echo PASS
