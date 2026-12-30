//! A textured cube turning on the television through `wgpu`, the graphics layer Horizon draws
//! with. Progress goes to notifications and `/data/horizon_wgpu_probe.txt`.
#![no_main]

#[path = "../../gpu-probe/src/crash.rs"]
mod crash;
mod cube;
#[path = "../../gpu-probe/src/report.rs"]
mod report;

use std::time::Duration;

/// Errors of `wgpu` and of its driver layer go to the report.
struct Logger;

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            report::line(&format!("{} {}", record.level(), record.args()));
        }
    }

    fn flush(&self) {}
}

#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let _ = std::fs::remove_file(report::path());
    report::line("Horizon PS4 wgpu probe 1");
    crash::install();
    std::panic::set_hook(Box::new(|info| {
        report::line(&format!("PANIC {info}"));
        report::notify("Horizon wgpu : panique, details dans le journal");
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    }));
    let _ = log::set_logger(&Logger);
    log::set_max_level(log::LevelFilter::Warn);

    if let Err(error) = cube::run() {
        report::line(&format!("FAIL {error}"));
        report::notify(&format!("Horizon wgpu : echec : {error}"));
    }
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
