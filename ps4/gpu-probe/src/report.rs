//! Says what is happening, in a file and in notifications: a GPU fault leaves nothing else.

use std::fs::OpenOptions;
use std::io::Write;

/// `/data/horizon_<crate>.txt`. `PROBE_NAME`, at build time, keeps variants apart.
pub fn path() -> String {
    let name = env!("CARGO_PKG_NAME").replace('-', "_");
    match option_env!("PROBE_NAME") {
        Some(variant) => format!("/data/horizon_{name}_{variant}.txt"),
        None => format!("/data/horizon_{name}.txt"),
    }
}

pub fn line(text: &str) {
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path()) {
        let _ = writeln!(file, "{text}");
        let _ = file.sync_all();
    }
}

pub fn notify(text: &str) {
    // OrbisNotificationRequest: eleven integers, a flag, then the message at byte 45.
    const SIZE: usize = 0xC30;
    #[link(name = "kernel")]
    unsafe extern "C" {
        fn sceKernelSendNotificationRequest(device: i32, request: *const u8, size: usize, blocking: i32) -> i32;
    }
    let mut request = [0u8; SIZE];
    request[16..20].copy_from_slice(&(-1i32).to_ne_bytes()); // targetId: whoever is there
    let length = text.len().min(1023);
    request[45..45 + length].copy_from_slice(&text.as_bytes()[..length]);
    // SAFETY: a whole, zero-terminated request that outlives the call.
    unsafe { sceKernelSendNotificationRequest(0, request.as_ptr(), SIZE, 0) };
}

/// What the PS4 patches of Mesa ask of the application: a place for their trace of the driver's
/// start, and a way to raise the priority of its submission thread (left as it is).
#[unsafe(no_mangle)]
extern "C" fn ps4_boot_trace(stage: *const std::ffi::c_char) {
    if !stage.is_null() {
        // SAFETY: Mesa passes a string that ends in a zero.
        let stage = unsafe { std::ffi::CStr::from_ptr(stage) };
        line(&format!("mesa {}", stage.to_string_lossy()));
    }
}

#[unsafe(no_mangle)]
extern "C" fn ps4_boost_thread() {}
