//! First picture from the GPU: shows a plain background (the television path alone), draws a
//! triangle with Vulkan, shows it. Progress goes to notifications and `/data/horizon_gpu_probe.txt`.
#![no_main]

mod crash;
#[cfg(feature = "vulkan")]
mod render;
mod report;
mod screen;

use std::time::Duration;

use screen::{HEIGHT, Screen, WIDTH};

const BACKGROUND: u32 = 0xff20_2840;

fn run() -> Result<(), String> {
    // SAFETY: the address of a function, only logged: it places the program in memory.
    report::line(&format!("main at {:p}", main as *const ()));
    report::line("step screen");
    let mut screen = Screen::open()?;
    report::line("step background");
    let background = vec![BACKGROUND; WIDTH * HEIGHT];
    screen.show(&background)?;
    report::notify("Horizon GPU : ecran OK");
    std::thread::sleep(Duration::from_secs(3));
    #[cfg(feature = "vulkan")]
    draw(&mut screen)?;
    Ok(())
}

#[cfg(feature = "vulkan")]
fn draw(screen: &mut Screen) -> Result<(), String> {

    let pixels = render::triangle().map_err(|error| format!("Vulkan: {error}"))?;
    let at = |x: usize, y: usize| pixels[y * WIDTH + x];
    let (center, corner) = (at(WIDTH / 2, HEIGHT / 2), at(8, 8));
    report::line(&format!("     center {center:#010x}, corner {corner:#010x}"));
    screen.show(&pixels)?;
    if center == BACKGROUND || corner != BACKGROUND {
        return Err("the picture is not the expected triangle".to_owned());
    }
    Ok(())
}

#[unsafe(no_mangle)]
extern "C" fn main(_argc: i32, _argv: *const *const u8) -> i32 {
    let _ = std::fs::remove_file(report::path());
    report::line("Horizon PS4 gpu probe 3");
    crash::install();
    match run() {
        Ok(()) => {
            report::line("ok   done");
            report::notify("Horizon GPU : test OK !");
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
