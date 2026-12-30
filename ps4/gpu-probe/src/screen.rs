//! The television, through VideoOut: two linear 1080p buffers written by the CPU.

pub const WIDTH: usize = 1920;
pub const HEIGHT: usize = 1080;

#[link(name = "kernel")]
unsafe extern "C" {
    fn sceKernelGetDirectMemorySize() -> usize;
    fn sceKernelAllocateDirectMemory(start: i64, end: i64, size: usize, alignment: usize, kind: i32, out: *mut i64) -> i32;
    fn sceKernelMapDirectMemory(address: *mut *mut u8, size: usize, protection: i32, flags: i32, physical: i64, alignment: usize) -> i32;
}

#[link(name = "SceVideoOut")]
unsafe extern "C" {
    fn sceVideoOutOpen(user: i32, bus: i32, index: i32, parameter: *const u8) -> i32;
    fn sceVideoOutSetBufferAttribute(attribute: *mut u64, format: u32, tiling: u32, aspect: u32, width: u32, height: u32, pitch: u32);
    fn sceVideoOutRegisterBuffers(handle: i32, first: i32, addresses: *const *mut u8, count: i32, attribute: *const u64) -> i32;
    fn sceVideoOutSetFlipRate(handle: i32, rate: i32) -> i32;
    fn sceVideoOutSubmitFlip(handle: i32, index: i32, mode: u32, argument: i64) -> i32;
}

#[link(name = "SceSystemService")]
unsafe extern "C" {
    fn sceSystemServiceHideSplashScreen() -> i32;
}

pub struct Screen {
    handle: i32,
    buffers: [*mut u8; 2],
    next: usize,
    frames: i64,
}

/// Written before each call, so that after a crash the last line names it.
fn trace(text: &str) {
    crate::report::line(&format!("  screen: {text}"));
}

fn check(call: &str, result: i32) -> Result<i32, String> {
    trace(&format!("{call} = {result:#x}"));
    if result < 0 { Err(format!("{call}: {result:#010x}")) } else { Ok(result) }
}

impl Screen {
    pub fn open() -> Result<Self, String> {
        const ALIGNMENT: usize = 2 << 20;
        const FRAME: usize = (WIDTH * HEIGHT * 4).next_multiple_of(ALIGNMENT);
        // SAFETY: the calls get valid pointers, and the mapping is checked before use.
        unsafe {
            trace("sceVideoOutOpen");
            let handle = check("sceVideoOutOpen", sceVideoOutOpen(0xff, 0, 0, std::ptr::null()))?;
            let mut physical = 0;
            trace("sceKernelGetDirectMemorySize");
            let end = sceKernelGetDirectMemorySize() as i64;
            trace(&format!("allocate {} bytes below {end:#x}", 2 * FRAME));
            check("allocate", sceKernelAllocateDirectMemory(0, end, 2 * FRAME, ALIGNMENT, 3 /* write-combining */, &mut physical))?;
            let mut base = std::ptr::null_mut();
            trace(&format!("map {physical:#x}"));
            check("map", sceKernelMapDirectMemory(&mut base, 2 * FRAME, 0x33 /* CPU and GPU */, 0, physical, ALIGNMENT))?;
            let buffers = [base, base.add(FRAME)];
            let mut attribute = [0u64; 16];
            trace(&format!("attribute, buffers at {base:p}"));
            sceVideoOutSetBufferAttribute(attribute.as_mut_ptr(), 0x8000_0000 /* A8R8G8B8 sRGB */, 1 /* linear */, 0, WIDTH as u32, HEIGHT as u32, WIDTH as u32);
            trace("sceVideoOutRegisterBuffers");
            check("register", sceVideoOutRegisterBuffers(handle, 0, buffers.as_ptr(), 2, attribute.as_ptr()))?;
            trace("sceVideoOutSetFlipRate");
            check("flip rate", sceVideoOutSetFlipRate(handle, 0))?;
            Ok(Self { handle, buffers, next: 0, frames: 0 })
        }
    }

    /// Shows `pixels` (0xAARRGGBB, row after row).
    pub fn show(&mut self, pixels: &[u32]) -> Result<(), String> {
        assert_eq!(pixels.len(), WIDTH * HEIGHT);
        // SAFETY: each buffer is a mapping of at least one frame, not on screen while written.
        unsafe {
            trace("first pixel");
            self.buffers[self.next].cast::<u32>().write_volatile(pixels[0]);
            trace("copy the frame");
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), self.buffers[self.next].cast::<u32>(), pixels.len());
            self.frames += 1;
            trace("sceVideoOutSubmitFlip");
            check("flip", sceVideoOutSubmitFlip(self.handle, self.next as i32, 1 /* on vsync */, self.frames))?;
            trace("sceSystemServiceHideSplashScreen");
            sceSystemServiceHideSplashScreen();
            trace("shown");
        }
        self.next ^= 1;
        Ok(())
    }
}
