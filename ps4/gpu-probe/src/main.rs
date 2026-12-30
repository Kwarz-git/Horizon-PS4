//! First picture from the GPU: shows a plain background (the television path alone), draws a
//! triangle with Vulkan, shows it. Progress goes to notifications and `/data/horizon_gpu_probe.txt`.
#![no_main]

mod crash;
mod render;
mod report;
mod screen;

use std::time::Duration;

use screen::{HEIGHT, Screen, WIDTH};

fn run() -> Result<(), String> {
    // SAFETY: the address of a function, only logged: it places the program in memory.
    report::line(&format!("main at {:p}", main as *const ()));
    report::line("step screen");
    let mut screen = Screen::open()?;
    report::line("step background");
    let background = vec![render::BACKGROUND; WIDTH * HEIGHT];
    screen.show(&background)?;
    report::notify("Horizon GPU : ecran OK, lancement de Vulkan");
    std::thread::sleep(Duration::from_secs(3));

    let pixels = render::triangle().map_err(|error| format!("Vulkan: {error}"))?;
    let at = |x: usize, y: usize| pixels[y * WIDTH + x];
    let (center, corner) = (at(WIDTH / 2, HEIGHT / 2), at(8, 8));
    report::line(&format!("     center {center:#010x}, corner {corner:#010x}"));
    screen.show(&pixels)?;
    if center == render::BACKGROUND || corner != render::BACKGROUND {
        return Err("the picture is not the expected triangle".to_owned());
    }
    Ok(())
}

#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let _ = std::fs::remove_file(report::PATH);
    report::line("Horizon PS4 gpu probe 3");
    crash::install();
    match run() {
        Ok(()) => {
            report::line("ok   triangle");
            report::notify("Horizon GPU : triangle OK !");
        }
        Err(error) => {
            report::line(&format!("FAIL {error}"));
            report::notify(&format!("Horizon GPU : echec : {error}"));
        }
    }
    loop {
        std::thread::sleep(Duration::from_secs(1));
    }
}
