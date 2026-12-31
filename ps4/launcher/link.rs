// What a launcher's build script links on the console: RADV, ps4-kit's presenter and the game's
// boot shim, reporting to the launcher's file. Included by both build scripts.

include!("../mesa/link.rs");

fn link_console(ps4: &std::path::Path) {
    let mesa = link_radv();
    build_presenter(&mesa);
    let source = ps4.join("horizon/boot.c");
    println!("cargo:rerun-if-changed={}", ps4.join("horizon/files.h").display());
    println!("cargo:rerun-if-changed={}", source.display());
    let object = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("boot.o");
    let status = std::process::Command::new("clang-18")
        .args(["--target=x86_64-pc-freebsd12-elf", "-O1", "-march=btver2", "-ffreestanding"])
        .args(["-fPIC", "-funwind-tables", "-Wall", "-Werror"])
        .args(["-DREPORT=\"/data/horizon_launcher.txt\"", "-DIS_LAUNCHER"])
        .arg("-c")
        .arg(&source)
        .arg("-o")
        .arg(&object)
        .status()
        .expect("clang-18");
    assert!(status.success(), "boot.c does not compile");
    println!("cargo:rustc-link-arg={}", object.display());
    for name in [
        "main", "sysctl", "getcwd", "chdir", "write", "writev", "pthread_create", "realpath",
        "readlink", "futimens", "utimensat", "getrandom", "getaddrinfo", "freeaddrinfo",
        "socket", "accept4", "connect", "ioctl", "fcntl", "setsockopt", "getsockopt",
        "getpeername", "getsockname", "poll", "send", "recv", "dl_iterate_phdr", "__libc_start_main", "posix_spawn", "posix_spawnp", "fork",
        "link", "linkat", "renameat", "posix_fallocate",
    ] {
        println!("cargo:rustc-link-arg=--wrap={name}");
    }
    println!("cargo:rustc-link-arg=--defsym=getmntinfo@FBSD_1.0=ps4_no_mounts");
    for symbol in [
        "__unw_add_dynamic_eh_frame_section",
        "__unw_remove_dynamic_eh_frame_section",
        "posix_spawn_file_actions_addchdir",
        "posix_spawn_file_actions_addchdir_np",
    ] {
        println!("cargo:rustc-link-arg=--defsym={symbol}=0");
    }
}
