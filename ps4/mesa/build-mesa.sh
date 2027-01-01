#!/usr/bin/env bash
# Builds RADV (Mesa's Vulkan driver for AMD GPUs) for the PS4 as static libraries.
# The PS4 patches and the header fixes are ps4-kit's (https://github.com/iHaiDeeZ/ps4-kit, MIT),
# applied to Mesa 26.0.8. Both are fetched at pinned commits.
# Usage: OPENORBIS=/path/to/OpenOrbis/PS4Toolchain ./build-mesa.sh [work directory]
# Needs: clang-18 lld-18 llvm-18 meson (1.4 or newer) ninja python3-mako python3-yaml glslang-tools libdrm-dev flex bison
set -euo pipefail
: "${OPENORBIS:?set OPENORBIS to the OpenOrbis PS4Toolchain directory (v0.5.2)}"
here="$(cd "$(dirname "$0")" && pwd)"
work="$(mkdir -p "${1:-$here/work}" && cd "${1:-$here/work}" && pwd)"

KIT_COMMIT=a59130492a134443ba7ce747e56968127fe11142
MESA_COMMIT=60e95b787857afbc9a00b693b91c0d9c8923a430 # tag mesa-26.0.8

# fetch <directory> <url> <commit>
fetch() {
    [ -d "$1/.git" ] && return
    git init -q "$1"
    git -C "$1" fetch -q --depth 1 "$2" "$3"
    git -C "$1" checkout -q FETCH_HEAD
}
fetch "$work/ps4-kit" https://github.com/iHaiDeeZ/ps4-kit "$KIT_COMMIT"
# A mirror of gitlab.freedesktop.org/mesa/mesa; the commit hash pins the contents.
fetch "$work/mesa" https://github.com/chaotic-cx/mesa-mirror "$MESA_COMMIT"
if [ "$(git -C "$work/mesa" rev-parse HEAD)" = "$MESA_COMMIT" ]; then
    git -C "$work/mesa" -c user.name=build -c user.email=build@localhost \
        am -q "$work"/ps4-kit/gpu/mesa-patches/*.patch
fi

# The patches log under another port's folder.
{ grep -rl '/data/Crema/gpu' "$work/mesa/src" || true; } | xargs -r sed -i 's#/data/Crema/gpu#/data/horizon_gpu#g'

# The hang report needs the first unfinished submission's commands. The CPU had run more than 100
# submissions past it when a hang was noticed, and only 16 were kept.
sed -i 's/} recent\[16\];/} recent[256];/' "$work/mesa/src/amd/common/ac_ps4_drm.c"
grep -q '} recent\[256\];' "$work/mesa/src/amd/common/ac_ps4_drm.c"
# The system ends a hung app within seconds, maybe while the report is being written: line by line,
# so that what was written stays.
report="$work/mesa/src/amd/common/ac_ps4_drm.c"
grep -q 'setvbuf(f' "$report" ||
    sed -i 's|^\( *\)FILE \*f = fopen("/data/horizon_gpu/gpu-hang.txt", "w");$|&\n\1if (f) setvbuf(f, NULL, _IOLBF, 4096);|' "$report"
grep -q 'setvbuf(f' "$report"

# With /data/horizon/ps4-shaders (the shader test), every draw and dispatch leaves a mark that the
# GPU writes once it is finished: the hang report then shows which one never did.
python3 - "$work/mesa/src/amd/vulkan/radv_cmd_buffer.c" <<'PY'
import sys
path = sys.argv[1]
source = open(path).read()
anchor = "   if (radv_device_fault_detection_enabled(device) || device->trace_bo)\n      radv_cmd_buffer_trace_emit(cmd_buffer);\n}\n"
mark = """#ifdef __PS4__
   static int ps4_marks = -1;
   if (ps4_marks < 0) {
      /* fopen, not access: with access, the console's reports had no mark at all. */
      FILE *ps4_file = fopen("/data/horizon/ps4-shaders", "r");
      ps4_marks = ps4_file != NULL;
      if (ps4_file)
         fclose(ps4_file);
   }
   unsigned ps4_offset;
   void *ps4_mark;
   if (ps4_marks && !dgc && radv_cmd_buffer_upload_alloc(cmd_buffer, 4, &ps4_offset, &ps4_mark)) {
      *(uint32_t *)ps4_mark = 0;
      radeon_check_space(device->ws, cs->b, 16);
      radv_cs_emit_write_event_eop(cs, pdev->info.gfx_level, V_028A90_BOTTOM_OF_PIPE_TS, 0, EOP_DST_SEL_MEM,
                                   EOP_INT_SEL_NONE, EOP_DATA_SEL_VALUE_32BIT,
                                   radv_buffer_get_va(cmd_buffer->upload.upload_bo) + ps4_offset, 1,
                                   cmd_buffer->gfx9_eop_bug_va);
   }
#endif

"""
if "ps4_marks" not in source:
    assert source.count(anchor) == 1
    source = source.replace(anchor, mark + anchor)
    source = source.replace('#include "radv_cmd_buffer.h"\n', '#include <stdio.h>\n#include "radv_cmd_buffer.h"\n', 1)
    open(path, "w").write(source)
PY

# 0xffff1000 is a NOP of one dword. The report's walker read it as one of 16385, and so skipped
# the whole of the game's command list.
grep -q 'h == 0xffff1000' "$report" ||
    sed -i '/^ps4_walk_ib(/,/^}/ s/^\( *\)if (type == 2) {$/\1if (h == 0xffff1000) {\n\1   i++;\n\1   continue;\n\1}\n&/' "$report"
grep -q 'h == 0xffff1000' "$report"

export CLANG_VER=18 PSB="$work" PS4_SYSROOT="$work/sysroot" PS4_KIT="$work/ps4-kit"
bash "$work/ps4-kit/toolchain/prepare-sysroot.sh" > "$work/sysroot.log" 2>&1 ||
    { tail -20 "$work/sysroot.log"; exit 1; }

flags="'-target', 'x86_64-pc-freebsd12-elf', '-D_GNU_SOURCE', '-D__PS4__', '-D__OPENORBIS__',
  '-D__ORBIS__', '-DPS4', '-D__BSD_VISIBLE', '-D_BSD_SOURCE', '-fPIC', '-funwind-tables',
  '-march=btver2', '-isysroot', '$OPENORBIS', '-isystem', '$PS4_SYSROOT/libc-overlay',
  '-isystem', '$PS4_KIT/gpu/mesa-overlay', '-isystem', '$OPENORBIS/include',
  '-I/usr/include/libdrm'"
link="'-fuse-ld=/usr/bin/ld.lld-18', '-nostdlib', '-Wl,-m,elf_x86_64', '-Wl,-pie',
  '-Wl,--eh-frame-hdr', '-Wl,--script,$OPENORBIS/link.x', '-L$OPENORBIS/lib',
  '$OPENORBIS/lib/crt1.o', '-lkernel', '-lc', '-lSceLibcInternal'"
# Only libdrm's headers: there is no DRM on the console.
mkdir -p "$work/pkgconfig"
printf 'Name: libdrm_amdgpu\nDescription: headers only\nVersion: 2.4.125\nCflags: -I/usr/include/libdrm\nLibs:\n' \
    > "$work/pkgconfig/libdrm_amdgpu.pc"
cat > "$work/cross.ini" <<END
[binaries]
c = 'clang-18'
cpp = 'clang++-18'
ar = 'llvm-ar-18'
strip = 'llvm-strip-18'
pkg-config = 'pkg-config'

[properties]
needs_exe_wrapper = true
# Exported by a system library, so meson's link test finds it, but declared by no header.
has_function_qsort_s = false
pkg_config_libdir = '$work/pkgconfig'

[built-in options]
c_args = [$flags]
cpp_args = ['-nostdinc++', '-isystem', '$OPENORBIS/include/c++/v1', $flags]
c_link_args = [$link]
cpp_link_args = [$link, '$OPENORBIS/lib/libc++.a', '$OPENORBIS/lib/libunwind.a']

[host_machine]
system = 'freebsd'
cpu_family = 'x86_64'
cpu = 'x86_64'
endian = 'little'
END

if [ ! -f "$work/build/build.ninja" ]; then
    meson setup "$work/build" "$work/mesa" --cross-file="$work/cross.ini" \
        -Dbuildtype=release -Db_ndebug=true -Ddefault_library=static -Dvulkan-drivers=amd \
        -Dgallium-drivers= -Dplatforms= -Dllvm=disabled -Damd-use-llvm=false -Dopengl=false \
        -Dgles1=disabled -Dgles2=disabled -Dglx=disabled -Degl=disabled -Dgbm=disabled \
        -Dzstd=disabled -Dexpat=disabled -Dxmlconfig=disabled -Dvalgrind=disabled \
        -Dlibunwind=disabled -Dlmsensors=disabled -Dbuild-tests=false -Dshader-cache=disabled -Dzlib=disabled \
        -Dvulkan-layers= -Dtools= -Dvideo-codecs= -Dspirv-tools=disabled -Dperfetto=false \
        -Dselinux=false -Dradv-build-id="$(cat "$PS4_KIT"/gpu/mesa-patches/*.patch | sha1sum | cut -c1-40)" \
        > "$work/setup.log" || { tail -30 "$work/setup.log"; exit 1; }
fi
# Only the libraries: Mesa's tools do not link for the PS4.
ninja -C "$work/build" src/amd/vulkan/libvulkan_radeon.a src/amd/common/libamd_common.a \
    src/amd/compiler/libaco.a src/amd/addrlib/libaddrlib.a src/vulkan/util/libvulkan_util.a \
    src/compiler/spirv/libvtn.a src/compiler/nir/libnir.a src/compiler/libcompiler.a \
    src/util/libxmlconfig.a src/util/libmesa_util.a src/util/libmesa_util_simd.a \
    src/util/libmesa_util_clflush.a src/util/libmesa_util_clflushopt.a src/util/libparson.a \
    src/util/blake3/libblake3.a src/c11/impl/libmesa_util_c11.a
