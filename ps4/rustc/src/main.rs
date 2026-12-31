//! Rust's compiler as a console program, with Cranelift in place of LLVM.
//! Compiles /data/rustc-test/test.rs and writes what happened to /data/rustc-test/log.txt.
extern crate rustc_codegen_cranelift;
extern crate rustc_driver_impl;
extern crate rustc_interface;

use std::os::fd::IntoRawFd;

unsafe extern "C" {
    fn dup2(from: i32, to: i32) -> i32;
}

struct WithCranelift;

impl rustc_driver_impl::Callbacks for WithCranelift {
    fn config(&mut self, config: &mut rustc_interface::interface::Config) {
        config.make_codegen_backend = Some(Box::new(|_| rustc_codegen_cranelift::__rustc_codegen_backend()));
    }
}

/// What the compiler reads, carried in the program and put where it looks.
fn unpack() {
    const LIB: &str = "/data/rustc-test/sysroot/lib/rustlib/x86_64-scei-freebsd/lib";
    std::fs::create_dir_all(LIB).unwrap();
    let target = include_bytes!("../files/target.json");
    std::fs::write("/data/rustc-test/x86_64-scei-freebsd.json", target).unwrap();
    std::fs::write("/data/rustc-test/sysroot/lib/rustlib/x86_64-scei-freebsd/target.json", target).unwrap();
    std::fs::write(format!("{LIB}/libcompiler_builtins-bae8b12e03f0c85f.rmeta"), include_bytes!("../files/compiler_builtins.rmeta")).unwrap();
    std::fs::write(format!("{LIB}/libcore-e91f0842c1a8c5e9.rmeta"), include_bytes!("../files/core.rmeta")).unwrap();
    std::fs::write(
        "/data/rustc-test/test.rs",
        "#![no_std]\n\npub fn answer(x: u32) -> u32 {\n    (0..x).map(|i| i * 2).sum()\n}\n",
    )
    .unwrap();
}

fn main() {
    let _ = std::fs::create_dir_all("/data/rustc-test");
    let log = std::fs::File::create("/data/rustc-test/log.txt").unwrap().into_raw_fd();
    unsafe {
        dup2(log, 1);
        dup2(log, 2);
    }
    std::panic::set_hook(Box::new(|why| eprintln!("panic: {why}")));
    eprintln!("start");
    unpack();
    let began = std::time::Instant::now();
    let args = |list: &str| list.split(' ').map(str::to_owned).collect::<Vec<_>>();
    for line in [
        "rustc -vV",
        "rustc /data/rustc-test/test.rs --crate-type rlib --edition 2024 --target /data/rustc-test/x86_64-scei-freebsd.json -Zunstable-options --sysroot /data/rustc-test/sysroot -Cpanic=abort --emit=obj -o /data/rustc-test/test.o",
    ] {
        eprintln!("> {line}");
        rustc_driver_impl::run_compiler(&args(line), &mut WithCranelift);
        eprintln!("done after {:.1} s", began.elapsed().as_secs_f32());
    }
    let size = std::fs::metadata("/data/rustc-test/test.o").map(|m| m.len());
    eprintln!("test.o: {size:?}");
    eprintln!("finished");
    // The program stays until it is closed: a console program that returns shows an error.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(60));
    }
}

// Two functions of the library that the console lacks. The compiler starts no other program
// here: they answer "not supported".
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_addchdir(_: *mut u8, _: *const u8) -> i32 {
    78
}
#[unsafe(no_mangle)]
extern "C" fn posix_spawn_file_actions_addchdir_np(_: *mut u8, _: *const u8) -> i32 {
    78
}

// The console has no current directory to ask for: the compiler's is its own folder.
#[unsafe(no_mangle)]
unsafe extern "C" fn getcwd(into: *mut u8, size: usize) -> *mut u8 {
    let here = b"/data/rustc-test\0";
    if into.is_null() || size < here.len() {
        return std::ptr::null_mut();
    }
    unsafe { std::ptr::copy_nonoverlapping(here.as_ptr(), into, here.len()) };
    into
}
