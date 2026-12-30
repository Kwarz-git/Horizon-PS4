//! Builds ps4-kit's presenter (the surface and swapchain RADV does not have on the console) and
//! links it with RADV.

use std::path::PathBuf;
use std::process::Command;

include!("../mesa/link.rs");

fn main() {
    let mesa = link_radv();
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
