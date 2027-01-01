//! GPUI on the PS4: one full-screen window on the TV, and Options to quit. With `pad-mouse`, the
//! controller is a mouse too.

/// What gpui-fast-platform offers on a desktop.
pub fn application() -> gpui::Application {
    gpui::Application::with_platform(Ps4Platform::new())
}

/// Likewise.
pub fn current_platform(_headless: bool) -> Rc<dyn Platform> {
    Ps4Platform::new()
}

use anyhow::Result;
use futures::channel::oneshot;
use gpui::*;
use gpui_wgpu::{CosmicTextSystem, GpuContext, WgpuRenderer, WgpuSurfaceConfig};
use raw_window_handle as raw;
use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

const WIDTH: i32 = 1920;
const HEIGHT: i32 = 1080;

#[cfg(target_vendor = "scei")]
#[link(name = "SceUserService")]
extern "C" {
    fn sceUserServiceInitialize(parameters: *const u8) -> i32;
    fn sceUserServiceGetInitialUser(user: *mut i32) -> i32;
}
#[cfg(target_vendor = "scei")]
#[link(name = "ScePad")]
extern "C" {
    fn scePadInit() -> i32;
    fn scePadOpen(user: i32, kind: i32, index: i32, parameters: *const u8) -> i32;
    fn scePadGetHandle(user: i32, kind: i32, index: i32) -> i32;
    fn scePadReadState(handle: i32, data: *mut u8) -> i32;
}

#[cfg(target_vendor = "scei")]
#[link(name = "SceSystemService")]
extern "C" {
    fn sceSystemServiceLoadExec(path: *const u8, arguments: *const *const u8) -> i32;
}

/// Replaces the launcher with the game, which the package carries; with `compile_first`, with
/// the mod compiler, which starts the game when it is done. Returns only the console's error
/// code, or zero while the console is about to do it.
pub fn start_game(compile_first: bool) -> i32 {
    let compiler = compile_first && Path::new("/app0/compiler.bin").is_file();
    let program = if compiler { c"/app0/compiler.bin" } else { c"/app0/client.bin" };
    eprintln!("launcher: starting {}", if compiler { "the mod compiler" } else { "the game" });
    // SAFETY: a terminated path and an empty, terminated argument list.
    let result = unsafe { sceSystemServiceLoadExec(program.as_ptr().cast(), [std::ptr::null()].as_ptr()) };
    eprintln!("launcher: sceSystemServiceLoadExec = {result:#x}");
    result
}

/// The console's on-screen keyboard. The system draws it over the launcher, which keeps drawing
/// and asks each time whether the player is done.
#[cfg(target_vendor = "scei")]
pub mod keyboard {
    use std::sync::Mutex;

    #[link(name = "SceSysmodule")]
    extern "C" {
        fn sceSysmoduleLoadModule(module: u16) -> i32;
    }
    #[link(name = "SceCommonDialog")]
    extern "C" {
        fn sceCommonDialogInitialize() -> i32;
    }
    #[link(name = "SceImeDialog")]
    extern "C" {
        fn sceImeDialogInit(setting: *const Setting, extended: *const u8) -> i32;
        fn sceImeDialogGetStatus() -> i32;
        fn sceImeDialogGetResult(result: *mut [i32; 4]) -> i32;
        fn sceImeDialogTerm() -> i32;
    }

    /// OrbisImeDialogSetting. The system's characters are UTF-16.
    #[repr(C)]
    struct Setting {
        user: i32,
        kind: i32,
        languages: u64,
        enter_label: i32,
        input_method: i32,
        filter: usize,
        option: u32,
        max_length: u32,
        buffer: *mut u16,
        x: f32,
        y: f32,
        horizontal: i32,
        vertical: i32,
        placeholder: *const u16,
        title: *const u16,
        reserved: [u8; 16],
    }
    const _: () = assert!(size_of::<Setting>() == 96);

    const LENGTH: usize = 256;
    /// What the system reads and writes while the keyboard is up: the text, and the title. In
    /// the program's own memory, not the heap's: the system's keyboard is another process, and
    /// closed at the first letter when the text was on the heap.
    static mut TYPED: [u16; LENGTH + 1] = [0; LENGTH + 1];
    static mut TITLE: [u16; 8] = [0; 8];
    /// Whether the keyboard is up, and so has the two.
    static OPEN: Mutex<bool> = Mutex::new(false);

    fn open_flag() -> std::sync::MutexGuard<'static, bool> {
        OPEN.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_open() -> bool {
        *open_flag()
    }

    /// Shows the keyboard, empty. False when it is up already or the console refuses.
    pub fn open() -> bool {
        let mut open = open_flag();
        if *open {
            return false;
        }
        let mut title = [0u16; 8];
        for (to, from) in title.iter_mut().zip("Horizon".encode_utf16()) {
            *to = from;
        }
        // SAFETY: no keyboard is up, and the lock is held: nothing else has the two.
        unsafe {
            (&raw mut TYPED).write([0; LENGTH + 1]);
            (&raw mut TITLE).write(title);
        }
        let mut user = 0;
        // SAFETY: the setting lives through the call; what it points to is kept until the dialog
        // ends.
        let result = unsafe {
            sceSysmoduleLoadModule(0x0096);
            sceCommonDialogInitialize();
            super::sceUserServiceGetInitialUser(&mut user);
            let setting = Setting {
                user,
                kind: 0,
                languages: 0,
                enter_label: 0,
                input_method: 0,
                filter: 0,
                option: 0,
                max_length: LENGTH as u32,
                buffer: (&raw mut TYPED).cast(),
                x: 960.,
                y: 540.,
                horizontal: 1,
                vertical: 1,
                placeholder: std::ptr::null(),
                title: (&raw const TITLE).cast(),
                reserved: [0; 16],
            };
            sceImeDialogInit(&setting, std::ptr::null())
        };
        if result != 0 {
            eprintln!("launcher: sceImeDialogInit = {result:#x}");
            return false;
        }
        eprintln!("launcher: keyboard open");
        *open = true;
        true
    }

    /// None while the player types (or no keyboard is up); then once the text, or `Some(None)`
    /// when they gave up.
    pub fn poll() -> Option<Option<String>> {
        let mut open = open_flag();
        if !*open {
            return None;
        }
        // SAFETY: the dialog this module opened; `result` has room for an OrbisDialogResult.
        unsafe {
            let status = sceImeDialogGetStatus();
            static LAST: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
            if LAST.swap(status, std::sync::atomic::Ordering::Relaxed) != status {
                eprintln!("launcher: keyboard status {status:#x}");
            }
            // Running: anything else but finished (2) is the console's own business, unless it
            // has no dialog any more (0) or answers with an error.
            if status != 0 && status != 2 && status > 0 {
                return None;
            }
            LAST.store(-1, std::sync::atomic::Ordering::Relaxed);
            // The end status, then reserved bytes the system refuses unless they are zero.
            let mut result = [0i32; 4];
            let code = sceImeDialogGetResult(&mut result);
            sceImeDialogTerm();
            *open = false;
            let buffer = (&raw const TYPED).read();
            let end = buffer.iter().position(|&c| c == 0).unwrap_or(LENGTH);
            eprintln!("launcher: keyboard closed, result {code:#x}, answer {}, {end} characters", result[0]);
            if code != 0 || result[0] != 0 {
                return Some(None);
            }
            Some(Some(String::from_utf16_lossy(&buffer[..end])))
        }
    }
}

#[cfg(not(target_vendor = "scei"))]
use host_pad::*;
/// A scripted controller, to run the platform on a PC (`host-test.sh`): the cursor moves up to
/// the buttons, clicks, then presses Options.
#[cfg(not(target_vendor = "scei"))]
mod host_pad {
    use std::sync::atomic::{AtomicU32, Ordering};
    static READS: AtomicU32 = AtomicU32::new(0);
    pub unsafe fn sceSystemServiceLoadExec(_: *const u8, _: *const *const u8) -> i32 {
        0
    }
    pub unsafe fn sceUserServiceInitialize(_: *const u8) -> i32 {
        0
    }
    pub unsafe fn sceUserServiceGetInitialUser(_: *mut i32) -> i32 {
        0
    }
    pub unsafe fn scePadInit() -> i32 {
        0
    }
    pub unsafe fn scePadOpen(_: i32, _: i32, _: i32, _: *const u8) -> i32 {
        1
    }
    pub unsafe fn scePadGetHandle(_: i32, _: i32, _: i32) -> i32 {
        1
    }
    pub unsafe fn scePadReadState(_: i32, data: *mut u8) -> i32 {
        let read = READS.fetch_add(1, Ordering::Relaxed);
        let buttons: u32 = match read {
            60..70 | 90..100 => super::CROSS,
            150.. => super::OPTIONS,
            _ => 0,
        };
        let stick_y: u8 = if (10..24).contains(&read) { 40 } else { 128 };
        // SAFETY: `data` has room for a whole pad state.
        unsafe {
            data.cast::<u32>().write(buttons);
            data.add(4).cast::<[u8; 4]>().write([128, stick_y, 128, 128]);
        }
        0
    }
}

const OPTIONS: u32 = 0x8;
const CROSS: u32 = 0x4000;
const CIRCLE: u32 = 0x2000;

fn screen() -> Bounds<Pixels> {
    Bounds::new(point(px(0.), px(0.)), size(px(WIDTH as f32), px(HEIGHT as f32)))
}

/// The controller, read once a frame and turned into mouse and key events.
struct Pad {
    handle: i32,
    buttons: u32,
    cursor: (f32, f32),
    read: Instant,
}

impl Pad {
    fn open() -> Self {
        let mut user = 0;
        // SAFETY: null parameters ask for the defaults; `user` receives one id.
        let handle = unsafe {
            sceUserServiceInitialize(std::ptr::null());
            sceUserServiceGetInitialUser(&mut user);
            scePadInit();
            let opened = scePadOpen(user, 0, 0, std::ptr::null());
            // The launcher's own controller reader may have opened it first.
            if opened < 0 { scePadGetHandle(user, 0, 0) } else { opened }
        };
        eprintln!("launcher: controller {handle:#x}");
        Self { handle, buttons: 0, cursor: (960., 800.), read: Instant::now() }
    }

    /// What changed since the last call, and whether Options was pressed.
    fn poll(&mut self) -> (Vec<PlatformInput>, bool) {
        let mut events = Vec::new();
        let elapsed = self.read.elapsed().as_secs_f32().min(0.05);
        self.read = Instant::now();
        // More than OrbisPadData, suitably aligned: the buttons, then the sticks, come first.
        let mut data = [0u64; 64];
        // SAFETY: room for more than one OrbisPadData.
        if self.handle < 0 || unsafe { scePadReadState(self.handle, data.as_mut_ptr().cast()) } != 0 {
            return (events, false);
        }
        let b = data[0].to_ne_bytes();
        let buttons = u32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
        let pressed = buttons & !self.buttons;
        let released = self.buttons & !buttons;
        self.buttons = buttons;
        if !cfg!(feature = "pad-mouse") {
            return (events, pressed & OPTIONS != 0);
        }

        // Past a dead zone, and faster the further the stick is pushed.
        let axis = |value: u8| {
            let v = (f32::from(value) - 128.) / 127.;
            if v.abs() < 0.15 { 0. } else { v * v.abs() * 1400. }
        };
        let moved = (axis(b[4]) * elapsed, axis(b[5]) * elapsed);
        let held = (buttons & CROSS != 0).then_some(MouseButton::Left);
        if moved != (0., 0.) {
            self.cursor.0 = (self.cursor.0 + moved.0).clamp(0., WIDTH as f32 - 1.);
            self.cursor.1 = (self.cursor.1 + moved.1).clamp(0., HEIGHT as f32 - 1.);
        }
        let position = point(px(self.cursor.0), px(self.cursor.1));
        let modifiers = Modifiers::default();
        if moved != (0., 0.) {
            events.push(PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: held,
                modifiers,
            }));
        }
        if pressed & CROSS != 0 {
            events.push(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }));
        }
        if released & CROSS != 0 {
            events.push(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            }));
        }
        if pressed & CIRCLE != 0 {
            let keystroke = Keystroke { modifiers, key: "escape".into(), key_char: None };
            events.push(PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }));
        }
        (events, pressed & OPTIONS != 0)
    }
}

/// What a renderer is made for. The PS4 has one screen: the handles name nothing.
#[derive(Clone, Debug)]
struct Screen;
impl raw::HasWindowHandle for Screen {
    fn window_handle(&self) -> Result<raw::WindowHandle<'_>, raw::HandleError> {
        let handle = raw::RawWindowHandle::Xlib(raw::XlibWindowHandle::new(1));
        // SAFETY: the patched wgpu-hal reads no handle.
        Ok(unsafe { raw::WindowHandle::borrow_raw(handle) })
    }
}
impl raw::HasDisplayHandle for Screen {
    fn display_handle(&self) -> Result<raw::DisplayHandle<'_>, raw::HandleError> {
        let handle = raw::RawDisplayHandle::Xlib(raw::XlibDisplayHandle::new(None, 0));
        // SAFETY: as above.
        Ok(unsafe { raw::DisplayHandle::borrow_raw(handle) })
    }
}

#[derive(Default)]
struct Callbacks {
    frame: Option<Box<dyn FnMut(RequestFrameOptions)>>,
    input: Option<Box<dyn FnMut(PlatformInput) -> DispatchEventResult>>,
}

/// What the run loop and the window both reach.
struct Shared {
    renderer: RefCell<WgpuRenderer>,
    callbacks: RefCell<Callbacks>,
    handler: RefCell<Option<PlatformInputHandler>>,
    cursor: Cell<(f32, f32)>,
    drawn: Cell<u64>,
}

#[derive(Debug)]
struct Tv;
impl PlatformDisplay for Tv {
    fn id(&self) -> DisplayId {
        DisplayId::new(1)
    }
    fn uuid(&self) -> Result<uuid::Uuid> {
        Ok(uuid::Uuid::from_u128(0x505334))
    }
    fn bounds(&self) -> Bounds<Pixels> {
        screen()
    }
    fn refresh_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs_f64(1. / 60.))
    }
}

struct Ps4Window(Rc<Shared>);

impl raw::HasWindowHandle for Ps4Window {
    fn window_handle(&self) -> Result<raw::WindowHandle<'_>, raw::HandleError> {
        Screen.window_handle().map(|h| {
            // SAFETY: as in `Screen`.
            unsafe { raw::WindowHandle::borrow_raw(h.as_raw()) }
        })
    }
}
impl raw::HasDisplayHandle for Ps4Window {
    fn display_handle(&self) -> Result<raw::DisplayHandle<'_>, raw::HandleError> {
        // SAFETY: as in `Screen`.
        Ok(unsafe { raw::DisplayHandle::borrow_raw(Screen.display_handle()?.as_raw()) })
    }
}

impl PlatformWindow for Ps4Window {
    fn bounds(&self) -> Bounds<Pixels> {
        screen()
    }
    fn is_maximized(&self) -> bool {
        true
    }
    fn window_bounds(&self) -> WindowBounds {
        WindowBounds::Fullscreen(screen())
    }
    fn content_size(&self) -> Size<Pixels> {
        screen().size
    }
    fn resize(&mut self, _: Size<Pixels>) {}
    fn scale_factor(&self) -> f32 {
        1.
    }
    fn appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }
    fn display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(Tv))
    }
    fn mouse_position(&self) -> Point<Pixels> {
        let (x, y) = self.0.cursor.get();
        point(px(x), px(y))
    }
    fn modifiers(&self) -> Modifiers {
        Modifiers::default()
    }
    fn capslock(&self) -> Capslock {
        Capslock::default()
    }
    fn set_input_handler(&mut self, handler: PlatformInputHandler) {
        *self.0.handler.borrow_mut() = Some(handler);
    }
    fn take_input_handler(&mut self) -> Option<PlatformInputHandler> {
        self.0.handler.borrow_mut().take()
    }
    fn prompt(
        &self,
        _: PromptLevel,
        _: &str,
        _: Option<&str>,
        _: &[PromptButton],
    ) -> Option<oneshot::Receiver<usize>> {
        None
    }
    fn activate(&self) {}
    fn is_active(&self) -> bool {
        true
    }
    fn visibility(&self) -> WindowVisibility {
        WindowVisibility::Visible
    }
    fn is_hovered(&self) -> bool {
        true
    }
    fn background_appearance(&self) -> WindowBackgroundAppearance {
        WindowBackgroundAppearance::Opaque
    }
    fn set_title(&mut self, _: &str) {}
    fn set_background_appearance(&self, _: WindowBackgroundAppearance) {}
    fn minimize(&self) {}
    fn zoom(&self) {}
    fn toggle_fullscreen(&self) {}
    fn is_fullscreen(&self) -> bool {
        true
    }
    fn on_request_frame(&self, callback: Box<dyn FnMut(RequestFrameOptions)>) {
        self.0.callbacks.borrow_mut().frame = Some(callback);
    }
    fn on_input(&self, callback: Box<dyn FnMut(PlatformInput) -> DispatchEventResult>) {
        self.0.callbacks.borrow_mut().input = Some(callback);
    }
    fn on_active_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_visibility_change(&self, _: Box<dyn FnMut(WindowVisibility)>) {}
    fn on_hover_status_change(&self, _: Box<dyn FnMut(bool)>) {}
    fn on_resize(&self, _: Box<dyn FnMut(Size<Pixels>, f32)>) {}
    fn on_moved(&self, _: Box<dyn FnMut()>) {}
    fn on_display_changed(&self, _: Box<dyn FnMut()>) {}
    fn on_should_close(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_hit_test_window_control(&self, _: Box<dyn FnMut() -> Option<WindowControlArea>>) {}
    fn on_close(&self, _: Box<dyn FnOnce()>) {}
    fn on_appearance_changed(&self, _: Box<dyn FnMut()>) {}
    fn draw(&self, scene: &Scene) {
        let drawn = self.0.renderer.borrow_mut().draw(scene);
        if drawn {
            let count = self.0.drawn.get() + 1;
            self.0.drawn.set(count);
            if count == 1 {
                eprintln!("launcher: first frame drawn");
            }
        }
    }
    fn sprite_atlas(&self) -> Arc<dyn PlatformAtlas> {
        self.0.renderer.borrow().sprite_atlas().clone()
    }
    fn is_subpixel_rendering_supported(&self) -> bool {
        false
    }
    fn gpu_specs(&self) -> Option<GpuSpecs> {
        self.0.renderer.borrow().gpu_specs()
    }
    fn update_ime_position(&self, _: Bounds<Pixels>) {}
}

struct Layout;
impl PlatformKeyboardLayout for Layout {
    fn id(&self) -> &str {
        "ps4"
    }
    fn name(&self) -> &str {
        "PS4"
    }
}

pub struct Ps4Platform {
    dispatcher: Arc<ThreadedDispatcher>,
    text: Arc<CosmicTextSystem>,
    gpu: GpuContext,
    window: RefCell<Option<Rc<Shared>>>,
    active: Cell<Option<AnyWindowHandle>>,
    quit: Cell<bool>,
}

impl Ps4Platform {
    pub fn new() -> Rc<Self> {
        Rc::new(Self {
            dispatcher: Arc::new(ThreadedDispatcher::new()),
            text: Arc::new(CosmicTextSystem::new_without_system_fonts("Geist")),
            gpu: Default::default(),
            window: RefCell::new(None),
            active: Cell::new(None),
            quit: Cell::new(false),
        })
    }
}

impl Platform for Ps4Platform {
    fn platform_info(&self) -> PlatformInfo {
        PlatformInfo { os: OperatingSystem::FreeBsd, target: PlatformTarget::Native }
    }
    fn background_executor(&self) -> BackgroundExecutor {
        BackgroundExecutor::new(self.dispatcher.clone())
    }
    fn foreground_executor(&self) -> ForegroundExecutor {
        ForegroundExecutor::new(self.dispatcher.clone())
    }
    fn text_system(&self) -> Arc<dyn PlatformTextSystem> {
        self.text.clone()
    }

    fn run(&self, on_finish_launching: Box<dyn 'static + FnOnce()>) {
        on_finish_launching();
        let mut pad = Pad::open();
        while !self.quit.get() {
            let start = Instant::now();
            self.dispatcher.run_ready_main_tasks();
            let (events, options) = pad.poll();
            // Options belongs to the keyboard while it is up.
            #[cfg(target_vendor = "scei")]
            let options = options && !keyboard::is_open();
            if options {
                break;
            }
            let Some(shared) = self.window.borrow().clone() else {
                std::thread::sleep(Duration::from_millis(16));
                continue;
            };
            shared.cursor.set(pad.cursor);
            // Taken out while called: a callback may register another. Each borrow ends with its
            // statement (in an `if let`, it would last the whole block).
            let input = shared.callbacks.borrow_mut().input.take();
            if let Some(mut input) = input {
                for event in events {
                    input(event);
                }
                shared.callbacks.borrow_mut().input.get_or_insert(input);
            }
            let frame = shared.callbacks.borrow_mut().frame.take();
            if let Some(mut frame) = frame {
                frame(RequestFrameOptions::default());
                shared.callbacks.borrow_mut().frame.get_or_insert(frame);
            }
            std::thread::sleep(Duration::from_millis(16).saturating_sub(start.elapsed()));
        }
        eprintln!("launcher: closing");
    }
    fn quit(&self) {
        self.quit.set(true);
    }
    fn restart(&self, _: Option<PathBuf>, _: Vec<std::ffi::OsString>) {}
    fn activate(&self, _: bool) {}
    fn hide(&self) {}
    fn hide_other_apps(&self) {}
    fn unhide_other_apps(&self) {}
    fn displays(&self) -> Vec<Rc<dyn PlatformDisplay>> {
        vec![Rc::new(Tv)]
    }
    fn primary_display(&self) -> Option<Rc<dyn PlatformDisplay>> {
        Some(Rc::new(Tv))
    }
    fn on_displays_changed(&self, _: Box<dyn FnMut()>) {}
    fn active_window(&self) -> Option<AnyWindowHandle> {
        self.active.get()
    }
    fn open_window(&self, handle: AnyWindowHandle, _: WindowParams) -> Result<Box<dyn PlatformWindow>> {
        let renderer = WgpuRenderer::new(
            self.gpu.clone(),
            &Screen,
            WgpuSurfaceConfig {
                size: size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
                transparent: false,
                preferred_present_mode: None,
            },
            None,
        )?;
        let shared = Rc::new(Shared {
            renderer: RefCell::new(renderer),
            callbacks: RefCell::new(Callbacks::default()),
            handler: RefCell::new(None),
            cursor: Cell::new((960., 800.)),
            drawn: Cell::new(0),
        });
        *self.window.borrow_mut() = Some(shared.clone());
        self.active.set(Some(handle));
        Ok(Box::new(Ps4Window(shared)))
    }
    fn window_appearance(&self) -> WindowAppearance {
        WindowAppearance::Dark
    }
    fn open_url(&self, _: &str) {}
    fn on_open_urls(&self, _: Box<dyn FnMut(Vec<String>)>) {}
    fn register_url_scheme(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn prompt_for_paths(&self, _: PathPromptOptions) -> oneshot::Receiver<Result<Option<Vec<PathBuf>>>> {
        let (send, receive) = oneshot::channel();
        let _ = send.send(Ok(None));
        receive
    }
    fn prompt_for_new_path(&self, _: &Path, _: Option<&str>) -> oneshot::Receiver<Result<Option<PathBuf>>> {
        let (send, receive) = oneshot::channel();
        let _ = send.send(Ok(None));
        receive
    }
    fn can_select_mixed_files_and_dirs(&self) -> bool {
        false
    }
    fn reveal_path(&self, _: &Path) {}
    fn open_with_system(&self, _: &Path) {}
    fn on_quit(&self, _: Box<dyn FnMut() -> bool>) {}
    fn on_reopen(&self, _: Box<dyn FnMut()>) {}
    fn on_system_sleep(&self, _: Box<dyn FnMut()>) {}
    fn on_system_wake(&self, _: Box<dyn FnMut()>) {}
    fn set_menus(&self, _: Vec<Menu>, _: &Keymap) {}
    fn set_dock_menu(&self, _: Vec<MenuItem>, _: &Keymap) {}
    fn on_app_menu_action(&self, _: Box<dyn FnMut(&dyn Action)>) {}
    fn on_will_open_app_menu(&self, _: Box<dyn FnMut()>) {}
    fn on_validate_app_menu_command(&self, _: Box<dyn FnMut(&dyn Action) -> bool>) {}
    fn thermal_state(&self) -> ThermalState {
        ThermalState::Nominal
    }
    fn on_thermal_state_change(&self, _: Box<dyn FnMut()>) {}
    fn prevent_idle_sleep(&self, _: &str) -> Task<Result<ActivityGuard>> {
        Task::ready(Ok(ActivityGuard::noop()))
    }
    fn app_path(&self) -> Result<PathBuf> {
        Ok("/app0".into())
    }
    fn path_for_auxiliary_executable(&self, name: &str) -> Result<PathBuf> {
        Ok(Path::new("/app0").join(name))
    }
    fn set_cursor_style(&self, _: CursorStyle) {}
    fn hide_cursor_until_mouse_moves(&self) {}
    fn is_cursor_visible(&self) -> bool {
        true
    }
    fn should_auto_hide_scrollbars(&self) -> bool {
        false
    }
    fn read_from_clipboard(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_clipboard(&self, _: ClipboardItem) {}
    fn read_from_primary(&self) -> Option<ClipboardItem> {
        None
    }
    fn write_to_primary(&self, _: ClipboardItem) {}
    fn write_credentials(&self, _: &str, _: &str, _: &[u8]) -> Task<Result<()>> {
        Task::ready(Err(anyhow::anyhow!("no keychain on the PS4")))
    }
    fn read_credentials(&self, _: &str) -> Task<Result<Option<(String, Vec<u8>)>>> {
        Task::ready(Ok(None))
    }
    fn delete_credentials(&self, _: &str) -> Task<Result<()>> {
        Task::ready(Ok(()))
    }
    fn keyboard_layout(&self) -> Box<dyn PlatformKeyboardLayout> {
        Box::new(Layout)
    }
    fn keyboard_mapper(&self) -> Rc<dyn PlatformKeyboardMapper> {
        Rc::new(DummyKeyboardMapper)
    }
    fn on_keyboard_layout_change(&self, _: Box<dyn FnMut()>) {}
}
