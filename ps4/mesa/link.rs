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
