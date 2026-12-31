//! Loads the mods of `/data/horizon/native-mods` (files made by ps4/horizon/modpack.py). Each was
//! linked against this very build of the game: nothing is looked up by name.

use std::ffi::{c_int, c_void};

const FOLDER: &str = "/data/horizon/native-mods";
/// The console's page.
const PAGE: usize = 0x4000;

/// A place in the game, from which the others are counted.
#[unsafe(no_mangle)]
static horizon_ps4_anchor: u8 = 0;

unsafe extern "C" {
    fn sceKernelMmap(
        at: *const c_void,
        length: usize,
        protection: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
        out: *mut *mut u8,
    ) -> c_int;
    fn sceKernelMprotect(at: *const c_void, length: usize, protection: c_int) -> c_int;
}

// The system's thread-local storage, which the game only imports: a mod reaches it through
// these, whose addresses modpack.py knows.
macro_rules! imports {
    ($($export:ident => $name:ident($($arg:ident),*);)*) => {
        #[allow(clashing_extern_declarations)]
        unsafe extern "C" {
            $(fn $name($($arg: usize),*) -> usize;)*
        }
        $(#[unsafe(no_mangle)]
        unsafe extern "C" fn $export($($arg: usize),*) -> usize {
            unsafe { $name($($arg),*) }
        })*
        fn keep_imports() {
            $(std::hint::black_box($export as *const ());)*
        }
    };
}

imports! {
    horizon_ps4_import_pthread_getspecific => pthread_getspecific(key);
    horizon_ps4_import_pthread_setspecific => pthread_setspecific(key, value);
    horizon_ps4_import_pthread_key_create => pthread_key_create(key, destructor);
    horizon_ps4_import_pthread_key_delete => pthread_key_delete(key);
}

pub fn load_all() {
    keep_imports();
    let Ok(entries) = std::fs::read_dir(FOLDER) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "hps4") {
            continue;
        }
        let shown = path.display();
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|b| load(&b)) {
            Ok(()) => eprintln!("Horizon: mod loaded from {shown}"),
            Err(why) => eprintln!("Horizon: {shown} not loaded: {why}"),
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.0.split_at_checked(n).ok_or("the file is cut short")?;
        self.0 = rest;
        Ok(head)
    }
    fn number(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap_or_default()))
    }
}

fn load(file: &[u8]) -> Result<(), String> {
    let mut read = Reader(file);
    if read.bytes(8)? != b"HPS4MOD1" {
        return Err("not a mod file".into());
    }
    let build = read.bytes(32)?;
    if option_env!("HORIZON_PS4_BUILD").map(str::as_bytes) != Some(build) {
        return Err("made for another build of the game".into());
    }
    let anchor = read.number()?;
    let size = read.number()? as usize;
    let entry = read.number()? as usize;
    if size == 0 || size > 256 << 20 || size % PAGE != 0 || entry >= size {
        return Err("a size is wrong".into());
    }
    let mut image = std::ptr::null_mut();
    // SAFETY: new memory of our own: readable and writable, anonymous and private.
    let why = unsafe { sceKernelMmap(std::ptr::null(), size, 3, 0x1002, -1, 0, &mut image) };
    if why != 0 {
        return Err(format!("no memory (0x{why:x})"));
    }
    let game = (&raw const horizon_ps4_anchor as u64).wrapping_sub(anchor);

    let mut protections = Vec::new();
    for _ in 0..read.number()? {
        let (at, length, memory) = (read.number()? as usize, read.number()? as usize, read.number()? as usize);
        let protection = read.number()? as c_int;
        if at % PAGE != 0 || length > memory || at.checked_add(memory).is_none_or(|end| end > size) {
            return Err("a segment is wrong".into());
        }
        let bytes = read.bytes(length)?;
        // SAFETY: inside the mapping, checked above.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), image.add(at), length) };
        protections.push((at, memory.next_multiple_of(PAGE), protection));
    }
    for _ in 0..read.number()? {
        let (at, in_game, value) = (read.number()? as usize, read.number()? != 0, read.number()?);
        if at.checked_add(8).is_none_or(|end| end > size) {
            return Err("a relocation is wrong".into());
        }
        let base = if in_game { game } else { image as u64 };
        // SAFETY: inside the mapping, checked above.
        unsafe { image.add(at).cast::<u64>().write_unaligned(base.wrapping_add(value)) };
    }
    for (at, length, protection) in protections {
        // SAFETY: whole pages of the mapping.
        let why = unsafe { sceKernelMprotect(image.add(at).cast(), length, protection) };
        if why != 0 {
            return Err(format!("memory not protected (0x{why:x})"));
        }
    }
    // SAFETY: the function modpack.py named, built by this compiler against this game.
    let describe: fn() -> horizon_mod_host::BuiltinMod =
        unsafe { std::mem::transmute(image.add(entry)) };
    horizon_mod_host::register_builtin(describe());
    Ok(())
}
