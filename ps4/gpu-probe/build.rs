//! Compiles the shaders and links the RADV archives that `../mesa/build-mesa.sh` built.

use std::path::PathBuf;
use std::process::Command;

include!("../mesa/link.rs");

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

    link_radv();
}
