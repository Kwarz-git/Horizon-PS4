// Links the RADV archives that `build-mesa.sh` built. Included by the build scripts of the crates.

/// Returns the directory of the Mesa build.
fn link_radv() -> std::path::PathBuf {
    use std::path::PathBuf;
    println!("cargo:rerun-if-env-changed=MESA_BUILD");
    let mesa = std::env::var("MESA_BUILD").unwrap_or_else(|_| "../mesa/work/build".into());
    let mesa = PathBuf::from(mesa).canonicalize().expect("run ../mesa/build-mesa.sh first");
    // Whole archives: much of the driver is only reached through tables of weak symbols.
    println!("cargo:rustc-link-arg=--whole-archive");
    for library in [
        // First: OpenOrbis' libc defines these C11 thread functions too, and Mesa's must win.
        "c11/impl/libmesa_util_c11",
        "amd/vulkan/libvulkan_radeon",
        "amd/common/libamd_common",
        "amd/compiler/libaco",
        "amd/addrlib/libaddrlib",
        "vulkan/util/libvulkan_util",
        "compiler/spirv/libvtn",
        "compiler/nir/libnir",
        "compiler/libcompiler",
        "util/libxmlconfig",
        "util/libmesa_util",
        "util/libmesa_util_simd",
        "util/libmesa_util_clflush",
        "util/libmesa_util_clflushopt",
        "util/libparson",
        "util/blake3/libblake3",
    ] {
        let archive = mesa.join(format!("src/{library}.a"));
        println!("cargo:rerun-if-changed={}", archive.display());
        println!("cargo:rustc-link-arg={}", archive.display());
    }
    println!("cargo:rustc-link-arg=--no-whole-archive");
    for library in ["c++", "SceGnmDriver", "SceVideoOut", "SceSystemService"] {
        println!("cargo:rustc-link-arg=-l{library}");
    }
    mesa
}

/// Builds and links ps4-kit's presenter: the surface and swapchain RADV does not have on the console.
fn build_presenter(mesa: &std::path::Path) {
    use std::path::PathBuf;
    use std::process::Command;
    // build-mesa.sh leaves ps4-kit and the patched headers next to the build directory.
    let work = mesa.parent().unwrap();
    let openorbis = PathBuf::from(std::env::var("OPENORBIS").expect("set OPENORBIS"));
    let presenter = work.join("ps4-kit/gpu/ps4_vk_wsi.cpp");
    let object = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("ps4_vk_wsi.o");
    println!("cargo:rerun-if-changed={}", presenter.display());
    let status = Command::new("clang++-18")
        .args(["-target", "x86_64-pc-freebsd12-elf", "-std=c++20", "-O2", "-march=btver2"])
        .args(["-fPIC", "-funwind-tables", "-nostdinc++"])
        .args(["-D_GNU_SOURCE", "-D__PS4__", "-D__OPENORBIS__", "-D__ORBIS__", "-DPS4"])
        .args(["-D__BSD_VISIBLE", "-D_BSD_SOURCE"])
        // Missing from OpenOrbis' headers (the values of Sony's VideoOut interface).
        .args(["-DORBIS_VIDEO_OUT_FLIP_HSYNC=2", "-DORBIS_VIDEO_OUT_TILING_MODE_LINEAR=1"])
        .arg("-isysroot")
        .arg(&openorbis)
        .arg("-isystem")
        .arg(openorbis.join("include/c++/v1"))
        .arg("-isystem")
        .arg(work.join("sysroot/libc-overlay"))
        .arg("-isystem")
        .arg(openorbis.join("include"))
        .arg("-I")
        .arg(work.join("mesa/include"))
        .arg("-c")
        .arg(&presenter)
        .arg("-o")
        .arg(&object)
        .status()
        .expect("clang++-18");
    assert!(status.success(), "the presenter does not compile");
    println!("cargo:rustc-link-arg={}", object.display());
}
