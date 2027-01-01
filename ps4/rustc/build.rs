//! The game's own start (ps4/horizon/boot.c): the crash report, and the calls the console refuses
//! that are answered there. What the compiler says goes to /data/horizon_compiler.txt.
fn main() {
    let source = std::env::var("PS4_BOOT").unwrap_or_else(|_| "../horizon/boot.c".into());
    println!("cargo:rerun-if-env-changed=PS4_BOOT");
    println!("cargo:rerun-if-changed={source}");
    let object = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("boot.o");
    let status = std::process::Command::new("clang-18")
        .args(["--target=x86_64-pc-freebsd12-elf", "-O1", "-march=btver2", "-ffreestanding"])
        .args(["-fPIC", "-funwind-tables", "-Wall", "-Werror", "-DREPORT=\"/data/horizon_compiler.txt\""])
        .args(["-c", &source, "-o"])
        .arg(&object)
        .status()
        .expect("clang-18");
    assert!(status.success(), "boot.c does not compile");
    println!("cargo:rustc-link-arg={}", object.display());
    for name in [
        "main", "sysctl", "getcwd", "chdir", "write", "writev", "pthread_create", "realpath", "readlink",
        "futimens", "utimensat", "getrandom", "getaddrinfo", "freeaddrinfo", "socket", "accept4", "connect",
        "ioctl", "fcntl", "setsockopt", "getsockopt", "getpeername", "getsockname", "poll", "send", "recv",
        "__libc_start_main", "link", "linkat", "renameat", "posix_fallocate",
    ] {
        println!("cargo:rustc-link-arg=--wrap={name}");
    }
    for symbol in ["__unw_add_dynamic_eh_frame_section", "__unw_remove_dynamic_eh_frame_section"] {
        println!("cargo:rustc-link-arg=--defsym={symbol}=0");
    }
}
