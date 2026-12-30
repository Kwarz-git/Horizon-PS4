//! Writes where the program crashed: the signal, the module and offset of the faulting
//! instruction, and the return addresses found on the stack. Structures as the PS4's (FreeBSD)
//! kernel lays them out; the offsets in the context are ps4-kit's, measured on hardware.

use std::fmt::Write;

use crate::report;

#[repr(C)]
struct Action {
    handler: extern "C" fn(i32, *const u8, *const u8),
    flags: i32,
    mask: [u32; 4],
}

#[repr(C)]
struct Segment {
    address: u64,
    size: u32,
    protection: i32,
}

#[repr(C)]
struct Module {
    size: u64,
    name: [u8; 256],
    segments: [Segment; 4],
    segment_count: u32,
    fingerprint: [u8; 20],
}

#[link(name = "kernel")]
unsafe extern "C" {
    fn sigaction(signal: i32, action: *const Action, old: *mut Action) -> i32;
    fn sceKernelGetModuleList(handles: *mut i32, count: usize, available: *mut usize) -> i32;
    fn sceKernelGetModuleInfo(handle: i32, info: *mut Module) -> i32;
}

/// A line built without the heap, which may be what broke.
struct Line {
    bytes: [u8; 200],
    length: usize,
}

impl Write for Line {
    fn write_str(&mut self, text: &str) -> std::fmt::Result {
        let room = (self.bytes.len() - self.length).min(text.len());
        self.bytes[self.length..self.length + room].copy_from_slice(&text.as_bytes()[..room]);
        self.length += room;
        Ok(())
    }
}

macro_rules! log {
    ($($argument:tt)*) => {{
        let mut line = Line { bytes: [0; 200], length: 0 };
        let _ = write!(line, $($argument)*);
        report::line(std::str::from_utf8(&line.bytes[..line.length]).unwrap_or("?"));
    }};
}

/// Logs `address` as `module+offset`; false if it is in no module's code.
fn locate(label: &str, address: u64) -> bool {
    let mut handles = [0i32; 128];
    let mut count = 0;
    // SAFETY: the list and each information block are as large as announced.
    unsafe {
        if sceKernelGetModuleList(handles.as_mut_ptr(), handles.len(), &mut count) != 0 {
            return false;
        }
        for &handle in handles.iter().take(count) {
            let mut module: Module = std::mem::zeroed();
            module.size = size_of::<Module>() as u64;
            if sceKernelGetModuleInfo(handle, &mut module) != 0 {
                continue;
            }
            for segment in module.segments.iter().take(module.segment_count as usize) {
                let offset = address.wrapping_sub(segment.address);
                if segment.protection & 4 != 0 && offset < u64::from(segment.size) {
                    let end = module.name.iter().position(|&b| b == 0).unwrap_or(0);
                    let name = std::str::from_utf8(&module.name[..end]).unwrap_or("?");
                    log!("  {label} {name}+{offset:#x}");
                    return true;
                }
            }
        }
    }
    false
}

extern "C" fn crashed(signal: i32, information: *const u8, context: *const u8) {
    // SAFETY: the kernel passes its siginfo_t (address at byte 24) and ucontext_t (registers from
    // byte 0x40). The stack is read upwards from the interrupted frame, a few hundred bytes.
    unsafe {
        let fault = information.add(24).cast::<u64>().read_unaligned();
        let register = |index: usize| context.add(0x40).cast::<u64>().add(index).read_unaligned();
        let (rip, rsp) = (register(20), register(23));
        log!("CRASH signal {signal}, address {fault:#x}, rip {rip:#x}, rsp {rsp:#x}");
        locate("at", rip);
        let mut found = 0;
        for index in 0..256 {
            let word = (rsp as *const u64).add(index).read_volatile();
            if locate("stack", word) {
                found += 1;
                if found == 16 {
                    break;
                }
            }
        }
    }
    report::line("CRASH end");
    report::notify("Horizon GPU : plantage, details dans le journal");
    loop {
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}

pub fn install() {
    const SA_SIGINFO: i32 = 0x40;
    let action = Action { handler: crashed, flags: SA_SIGINFO, mask: [0; 4] };
    // SIGILL, SIGABRT, SIGFPE, SIGBUS, SIGSEGV, SIGSYS.
    for signal in [4, 6, 8, 10, 11, 12] {
        // SAFETY: a whole action whose handler stays valid.
        let result = unsafe { sigaction(signal, &action, std::ptr::null_mut()) };
        if result != 0 {
            report::line(&format!("sigaction {signal} = {result}"));
        }
    }
}
