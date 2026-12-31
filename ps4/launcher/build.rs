//! Links RADV, ps4-kit's presenter and the game's boot shim, reporting to the launcher's file.

include!("../mesa/link.rs");

fn main() {
    let mesa = link_radv();
    build_presenter(&mesa);
    let source = "../horizon/boot.c";
    println!("cargo:rerun-if-changed={source}");
    let object = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("boot.o");
    let status = std::process::Command::new("clang-18")
        .args(["--target=x86_64-pc-freebsd12-elf", "-O1", "-march=btver2", "-ffreestanding"])
        .args(["-fPIC", "-funwind-tables", "-Wall", "-Werror"])
        .arg("-DREPORT=\"/data/horizon_launcher.txt\"")
        .args(["-c", source, "-o"])
        .arg(&object)
        .status()
        .expect("clang-18");
    assert!(status.success(), "boot.c does not compile");
    println!("cargo:rustc-link-arg={}", object.display());
    for name in [
        "main", "sysctl", "getcwd", "chdir", "write", "writev", "pthread_create", "realpath",
        "readlink", "futimens", "utimensat", "getrandom", "getaddrinfo", "freeaddrinfo",
        "socket", "accept4", "connect", "ioctl", "fcntl", "setsockopt", "getsockopt",
        "getpeername", "getsockname", "poll", "send", "recv",
    ] {
        println!("cargo:rustc-link-arg=--wrap={name}");
    }
    for symbol in [
        "__unw_add_dynamic_eh_frame_section",
        "__unw_remove_dynamic_eh_frame_section",
        "posix_spawn_file_actions_addchdir",
        "posix_spawn_file_actions_addchdir_np",
    ] {
        println!("cargo:rustc-link-arg=--defsym={symbol}=0");
    }
}
