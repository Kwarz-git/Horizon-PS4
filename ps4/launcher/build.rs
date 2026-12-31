//! The console's libraries, on the console.

include!("link.rs");

fn main() {
    // On a PC (`host-test.sh`), the system's own Vulkan driver and no boot shim.
    if std::env::var("CARGO_CFG_TARGET_VENDOR").as_deref() == Ok("scei") {
        link_console(std::path::Path::new(".."));
    }
}
