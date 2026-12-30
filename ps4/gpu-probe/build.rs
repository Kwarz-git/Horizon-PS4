//! Compiles the shaders and links the RADV archives that `../mesa/build-mesa.sh` built.

use std::path::PathBuf;
use std::process::Command;

fn main() {
    if std::env::var_os("CARGO_FEATURE_VULKAN").is_none() {
        println!("cargo:rustc-link-arg=-lSceVideoOut");
        println!("cargo:rustc-link-arg=-lSceSystemService");
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    for shader in ["triangle.vert", "triangle.frag"] {
        println!("cargo:rerun-if-changed=shaders/{shader}");
        let status = Command::new("glslangValidator")
            .args(["-V", "--quiet", "-o"])
            .arg(out.join(format!("{shader}.spv")))
            .arg(format!("shaders/{shader}"))
            .status()
            .expect("glslangValidator is needed (package glslang-tools)");
        assert!(status.success(), "{shader} does not compile");
    }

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
}
