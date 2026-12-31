//! Rust's compiler as a console program, with Cranelift in place of LLVM.
//! Compiles /data/rustc-test/test.rs and writes what happened to /data/rustc-test/log.txt.
#![feature(proc_macro_internals)]
#![allow(internal_features)]
extern crate proc_macro;
extern crate rustc_codegen_cranelift;
extern crate rustc_driver_impl;
extern crate rustc_interface;
extern crate rustc_metadata;
extern crate rustc_proc_macro;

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

/// The libraries and the mod travel in the package as one file (for each: the length of its
/// name and of its content, the name, the content); the compiler works in /data.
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

/// Turns the compiled objects into the file the game loads. link.txt: the game's symbols,
/// its mark, the mod's entry function, the file to write, then the objects.
fn convert() -> Result<String, String> {
    let read = |path: &str| std::fs::read(path).map_err(|e| format!("{path}: {e}"));
    let text = |path: &str| read(path).map(|d| String::from_utf8_lossy(&d).into_owned());
    let list = text("/data/rustc-test/link.txt")?;
    let [symbols, token, entry, out, objects @ ..] = &list.split_whitespace().collect::<Vec<_>>()[..] else {
        return Err("link.txt is incomplete".into());
    };
    let game = text(symbols)?
        .lines()
        .filter_map(|l| l.split_once(' '))
        .filter_map(|(a, n)| Some((n.to_owned(), u64::from_str_radix(a, 16).ok()?)))
        .collect();
    let objects = objects.iter().map(|o| read(o)).collect::<Result<Vec<_>, _>>()?;
    let objects: Vec<&[u8]> = objects.iter().map(Vec::as_slice).collect();
    let file = hps4_link::link(&objects, &game, token, entry)?;
    std::fs::create_dir_all(std::path::Path::new(out).parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::write(out, file).map_err(|e| format!("{out}: {e}"))?;
    Ok(out.to_string())
}

/// The mods' macros, which the compiler cannot load from a library here.
fn add_macros() {
    // Both sides of the bridge are the same source built twice: the compiler's copy and the
    // library's have the same layout, as they do between a PC's compiler and a macro library.
    let macros = unsafe {
        std::mem::transmute::<
            &'static [proc_macro::bridge::client::Client],
            &'static [rustc_proc_macro::bridge::client::Client],
        >(horizon_mod_api_macros::DECLS)
    };
    let _ = rustc_metadata::BUILTIN_MACROS.set(vec![("horizon_mod_api_macros", macros)]);
}

fn main() {
    add_macros();
    let _ = std::fs::create_dir_all("/data/rustc-test");
    let log = std::fs::File::create("/data/rustc-test/log.txt").unwrap().into_raw_fd();
    LOG.store(log, Ordering::Relaxed);
    std::panic::set_hook(Box::new(|why| eprintln!("panic: {why}")));
    eprintln!("start");
    let carried = "/app0/rustc-data.bin";
    if std::path::Path::new(carried).is_file() {
        // Libraries of an earlier test must not be found beside this one's.
        for old in ["sysroot", "deps", "mod", "shim"] {
            let _ = std::fs::remove_dir_all(format!("/data/rustc-test/{old}"));
        }
        eprintln!("unpack: {:?}", unpack(carried, std::path::Path::new("/data/rustc-test")));
    }
    let began = std::time::Instant::now();
    let args = |list: &str| list.split(' ').map(str::to_owned).collect::<Vec<_>>();
    // The commands are read from a file: one argument or several a line, a blank line between
    // two commands.
    let commands = std::fs::read_to_string("/data/rustc-test/command.txt").unwrap_or_default();
    for command in std::iter::once("rustc -vV").chain(commands.split("\n\n")) {
        let line = command.split_whitespace().collect::<Vec<_>>().join(" ");
        if line.is_empty() {
            continue;
        }
        eprintln!("> {line}");
        rustc_driver_impl::run_compiler(&args(&line), &mut WithCranelift);
        eprintln!("done after {:.1} s", began.elapsed().as_secs_f32());
    }
    match convert() {
        Ok(out) => eprintln!("mod written: {out} after {:.1} s", began.elapsed().as_secs_f32()),
        Err(why) => eprintln!("mod not written: {why}"),
    }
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
