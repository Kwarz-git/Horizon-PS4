//! Rust's compiler as a console program, with Cranelift in place of LLVM: it makes the file the
//! game loads for each Rust mod installed by the launcher (mods.rs), then starts the game. The
//! launcher's package carries it: Play goes through it when a Rust mod is installed.
//! What happened is in /data/horizon/modkit/log.txt.
#![feature(proc_macro_internals)]
#![allow(internal_features)]
extern crate proc_macro;
extern crate rustc_codegen_cranelift;
extern crate rustc_driver_impl;
extern crate rustc_interface;
extern crate rustc_metadata;
extern crate rustc_proc_macro;

mod mods;

use std::os::fd::IntoRawFd;
use std::sync::atomic::{AtomicI32, Ordering};

unsafe extern "C" {
    fn __real_write(fd: i32, from: *const u8, size: usize) -> isize;
    fn __real_writev(fd: i32, vectors: *const u8, count: i32) -> isize;
    fn fsync(fd: i32) -> i32;
}

/// Where what the compiler says goes: standard output and error lead nowhere on the console.
static LOG: AtomicI32 = AtomicI32::new(-1);

fn to_log(fd: i32) -> i32 {
    let log = LOG.load(Ordering::Relaxed);
    if (fd == 1 || fd == 2) && log >= 0 { log } else { fd }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_write(fd: i32, from: *const u8, size: usize) -> isize {
    unsafe {
        let written = __real_write(to_log(fd), from, size);
        if fd == 1 || fd == 2 {
            fsync(to_log(fd));
        }
        written
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn __wrap_writev(fd: i32, vectors: *const u8, count: i32) -> isize {
    unsafe {
        let written = __real_writev(to_log(fd), vectors, count);
        if fd == 1 || fd == 2 {
            fsync(to_log(fd));
        }
        written
    }
}

struct WithCranelift;

impl rustc_driver_impl::Callbacks for WithCranelift {
    fn config(&mut self, config: &mut rustc_interface::interface::Config) {
        config.make_codegen_backend = Some(Box::new(|_| rustc_codegen_cranelift::__rustc_codegen_backend()));
    }
}

/// The libraries travel in the package as one file (for each: the length of its name and of its
/// content, the name, the content); the compiler works in /data.
fn unpack(from: &str, to: &std::path::Path) -> std::io::Result<()> {
    use std::io::Read;
    let mut from = std::io::BufReader::new(std::fs::File::open(from)?);
    loop {
        let mut head = [0; 12];
        match from.read_exact(&mut head) {
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            other => other?,
        }
        let mut name = vec![0; u32::from_le_bytes(head[..4].try_into().unwrap()) as usize];
        from.read_exact(&mut name)?;
        let path = to.join(String::from_utf8_lossy(&name).as_ref());
        std::fs::create_dir_all(path.parent().unwrap())?;
        let size = u64::from_le_bytes(head[4..].try_into().unwrap());
        std::io::copy(&mut (&mut from).take(size), &mut std::fs::File::create(path)?)?;
    }
}

/// The mods' macros, which the compiler cannot load from a library here.
fn add_macros() {
    // Both sides of the bridge are the same source built twice: the compiler's copy and the
    // library's have the same layout, as they do between a PC's compiler and a macro library.
    let part = |macros: &'static [proc_macro::bridge::client::Client]| unsafe {
        std::mem::transmute::<
            &'static [proc_macro::bridge::client::Client],
            &'static [rustc_proc_macro::bridge::client::Client],
        >(macros)
    };
    let _ = rustc_metadata::BUILTIN_MACROS.set(vec![
        ("horizon_mod_api_macros", part(horizon_mod_api_macros::DECLS)),
        ("serde_derive", part(horizon_serde_derive::DECLS)),
    ]);
}

#[cfg(target_vendor = "scei")]
#[link(name = "SceSystemService")]
unsafe extern "C" {
    fn sceSystemServiceLoadExec(path: *const u8, arguments: *const *const u8) -> i32;
}

/// Shows the console's own notification: the only sign of life of a program that draws nothing.
fn notify(message: &str) {
    #[cfg(target_vendor = "scei")]
    {
        #[link(name = "kernel")]
        unsafe extern "C" {
            fn sceKernelSendNotificationRequest(device: i32, request: *const u8, size: usize, blocking: i32) -> i32;
        }
        // The system's request: 3120 bytes, the target user (-1, all) at 16, the text at 45.
        let mut request = [0u8; 3120];
        request[16..20].copy_from_slice(&(-1i32).to_le_bytes());
        let length = message.len().min(1023);
        request[45..45 + length].copy_from_slice(&message.as_bytes()[..length]);
        // SAFETY: a request of the size the system expects, only read.
        unsafe { sceKernelSendNotificationRequest(0, request.as_ptr(), request.len(), 0) };
    }
    eprintln!("notification: {message}");
}

fn main() {
    add_macros();
    let kit = std::path::Path::new(mods::KIT);
    let _ = std::fs::create_dir_all(kit);
    let log = std::fs::File::create(kit.join("log.txt")).unwrap().into_raw_fd();
    LOG.store(log, Ordering::Relaxed);
    std::panic::set_hook(Box::new(|why| eprintln!("panic: {why}")));
    eprintln!("start");
    // The libraries match one build of the game: unpacked again when the package brings others.
    let carried = "/app0/rustc-data.bin";
    let stamp = format!("{:?}", std::fs::metadata(carried).map(|m| (m.len(), m.modified().ok())));
    if std::path::Path::new(carried).is_file()
        && std::fs::read_to_string(kit.join("unpacked")).ok().as_deref() != Some(&stamp)
    {
        notify("Horizon: getting the mod compiler ready (first time only).");
        for old in ["sysroot", "deps"] {
            let _ = std::fs::remove_dir_all(kit.join(old));
        }
        match unpack(carried, kit) {
            Ok(()) => drop(std::fs::write(kit.join("unpacked"), stamp)),
            Err(e) => eprintln!("unpack: {e}"),
        }
    }
    // Said at the first mod that has to be compiled: with none, the game starts without a word.
    let mut compiled = false;
    // On a thread with a deep stack: the console's own is small, and reading a large mod (Dynamic
    // Trees) ended the program there.
    let mut compile = |args: &[String]| {
        if !std::mem::replace(&mut compiled, true) {
            notify("Horizon: compiling your mods. The screen stays black, please wait.");
        }
        rustc_driver_impl::catch_fatal_errors(|| rustc_driver_impl::run_compiler(args, &mut WithCranelift)).is_ok()
    };
    let (ready, failed) = std::thread::scope(|scope| {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn_scoped(scope, || mods::make_all(&mut compile))
            .expect("a thread for the mods")
            .join()
            .unwrap_or((0, 1))
    });
    eprintln!("finished");
    // In the launcher's package the game follows; alone, the player closes the program.
    let then = if std::path::Path::new("/app0/client.bin").is_file() { "Starting the game." } else { "Close this app and play." };
    if failed > 0 {
        notify(&format!("Horizon: {ready} mod(s) ready, {failed} not supported yet. {then}"));
    } else if compiled {
        notify(&format!("Horizon: {ready} mod(s) ready. {then}"));
    }
    #[cfg(target_vendor = "scei")]
    if std::path::Path::new("/app0/client.bin").is_file() {
        // SAFETY: a terminated path and an empty, terminated argument list.
        unsafe { sceSystemServiceLoadExec(c"/app0/client.bin".as_ptr().cast(), [std::ptr::null()].as_ptr()) };
    }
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
    let here = b"/data/horizon/modkit\0";
    if into.is_null() || size < here.len() {
        return std::ptr::null_mut();
    }
    unsafe { std::ptr::copy_nonoverlapping(here.as_ptr(), into, here.len()) };
    into
}

// Unwinding (a compile error is one) needs the program's own error tables, which musl's walk of
// the program headers does not find on the console: it describes them itself.
#[repr(C)]
struct ProgramHeader {
    kind: u32,
    flags: u32,
    offset: u64,
    address: u64,
    physical: u64,
    file_size: u64,
    size: u64,
    align: u64,
}

#[repr(C)]
struct ProgramInfo {
    base: u64,
    name: *const u8,
    headers: *const ProgramHeader,
    count: u16,
    added: u64,
    removed: u64,
    tls_module: usize,
    tls_data: *mut u8,
}

unsafe extern "C" {
    static __eh_frame_hdr_start: u8;
    static __eh_frame_hdr_end: u8;
}

#[unsafe(no_mangle)]
unsafe extern "C" fn dl_iterate_phdr(
    each: unsafe extern "C" fn(*mut ProgramInfo, usize, *mut u8) -> i32,
    data: *mut u8,
) -> i32 {
    let tables = (&raw const __eh_frame_hdr_start) as u64;
    let size = (&raw const __eh_frame_hdr_end) as u64 - tables;
    let header = |kind, address, size| ProgramHeader {
        kind, flags: 5, offset: 0, address, physical: address, file_size: size, size, align: 8,
    };
    // One loaded part that holds every address of the program, and its table of error frames.
    let headers = [header(1, 0, 1 << 47), header(0x6474_e550, tables, size)];
    let mut info = ProgramInfo {
        base: 0, name: c"".as_ptr().cast(), headers: headers.as_ptr(), count: 2,
        added: 0, removed: 0, tls_module: 0, tls_data: std::ptr::null_mut(),
    };
    unsafe { each(&mut info, size_of::<ProgramInfo>(), data) }
}
