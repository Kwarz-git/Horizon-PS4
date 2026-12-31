//! The first screen of the PS4 launcher: proves the desktop launcher's interface library draws
//! and takes input on the console.
mod ps4;

use gpui::{
    div, prelude::*, px, rgb, App, Application, Context, FontWeight, MouseButton, Point, Pixels,
    Window, WindowOptions,
};
use std::borrow::Cow;

const BACKGROUND: u32 = 0x16181f;
const PANEL: u32 = 0x22252f;
const TEXT: u32 = 0xecedf2;
const DIM: u32 = 0x9a9da8;
const VIOLET: u32 = 0x9b87ff;

struct Home {
    cursor: Point<Pixels>,
    chosen: Option<&'static str>,
    clicks: u32,
    /// Why the console did not start the game.
    error: Option<i32>,
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |name: &'static str, cx: &mut Context<Self>| {
            div()
                .id(name)
                .w(px(320.))
                .p(px(24.))
                .rounded(px(12.))
                .bg(rgb(PANEL))
                .hover(|style| style.bg(rgb(VIOLET)))
                .text_size(px(32.))
                .flex()
                .justify_center()
                .child(name)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.chosen = Some(name);
                        this.clicks += 1;
                        eprintln!("launcher: clicked {name}");
                        if name == "Play" {
                            this.error = Some(ps4::start_game()).filter(|&code| code != 0);
                        }
                        cx.notify();
                    }),
                )
        };
        let said = match self.chosen {
            _ if self.error.is_some() => {
                format!("The console did not start the game: {:#x}", self.error.unwrap_or(0))
            }
            Some("Play") => "Starting the game...".into(),
            Some(name) => format!("{name}: click #{}", self.clicks),
            None => "Left stick: cursor    Cross: click    Options: quit".into(),
        };
        div()
            .size_full()
            .bg(rgb(BACKGROUND))
            .text_color(rgb(TEXT))
            .font_family("Geist")
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(40.))
            .on_mouse_move(cx.listener(|this, event: &gpui::MouseMoveEvent, _, cx| {
                this.cursor = event.position;
                cx.notify();
            }))
            .child(
                div()
                    .text_size(px(96.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Horizon"),
            )
            .child(div().text_size(px(28.)).text_color(rgb(DIM)).child(said))
            .child(
                div()
                    .flex()
                    .gap(px(24.))
                    .child(button("Play", cx))
                    .child(button("Versions", cx))
                    .child(button("Mods", cx)),
            )
            // The console has no pointer of its own.
            .child(
                div()
                    .absolute()
                    .left(self.cursor.x - px(9.))
                    .top(self.cursor.y - px(9.))
                    .size(px(18.))
                    .rounded_full()
                    .bg(rgb(VIOLET))
                    .border_2()
                    .border_color(rgb(TEXT)),
            )
    }
}

fn main() {
    Application::with_platform(ps4::Ps4Platform::new()).run(|cx: &mut App| {
        let fonts: [&[u8]; 2] = [
            include_bytes!("../../horizon/work/crates/horizon-theme/fonts/Geist-Regular.ttf"),
            include_bytes!("../../horizon/work/crates/horizon-theme/fonts/Geist-SemiBold.ttf"),
        ];
        if let Err(error) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec()) {
            eprintln!("launcher: fonts: {error}");
        }
        let opened = cx.open_window(WindowOptions::default(), |_, cx| {
            cx.new(|_| Home {
                cursor: gpui::point(px(960.), px(800.)),
                chosen: None,
                clicks: 0,
                error: None,
            })
        });
        match opened {
            Ok(_) => eprintln!("launcher: window open"),
            Err(error) => eprintln!("launcher: no window: {error:#}"),
        }
    });
}
