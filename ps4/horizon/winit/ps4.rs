//! winit on the PS4: one window that is the whole screen, and an event loop with redraws, user
//! events and timers. No input yet. Copied into winit as `platform_impl/ps4/mod.rs` by
//! `ps4/horizon/fetch.sh`; winit's code for Orbital, the closest platform, is what selects it.

use std::cell::Cell;
use std::collections::VecDeque;
use std::fmt;
use std::marker::PhantomData;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Instant;

use smol_str::SmolStr;

use crate::cursor::Cursor;
use crate::dpi::{PhysicalPosition, PhysicalSize, Position, Size};
use crate::error::{self, EventLoopError};
use crate::event::{self, StartCause};
use crate::event_loop::{self, ControlFlow, DeviceEvents};
use crate::keyboard::{Key, NativeKeyCode, PhysicalKey};
use crate::platform_impl::Fullscreen;
use crate::window::{
    self, CustomCursor as RootCustomCursor, CustomCursorSource, ImePurpose, Theme,
    WindowId as RootWindowId,
};

pub(crate) use crate::cursor::{
    NoCustomCursor as PlatformCustomCursor, NoCustomCursor as PlatformCustomCursorSource,
};
pub(crate) use crate::icon::NoIcon as PlatformIcon;

const SCREEN: (u32, u32) = (1920, 1080);

#[derive(Default, Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub(crate) struct PlatformSpecificEventLoopAttributes {}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct PlatformSpecificWindowAttributes;

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct WindowId(u64);

impl WindowId {
    pub const fn dummy() -> Self {
        WindowId(u64::MAX)
    }
}

impl From<WindowId> for u64 {
    fn from(id: WindowId) -> Self {
        id.0
    }
}

impl From<u64> for WindowId {
    fn from(id: u64) -> Self {
        Self(id)
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct DeviceId;

impl DeviceId {
    pub const fn dummy() -> Self {
        DeviceId
    }
}

#[derive(Debug, Clone, Eq, PartialEq, Hash)]
pub struct KeyEventExtra {
    pub key_without_modifiers: Key,
    pub text_with_all_modifiers: Option<SmolStr>,
}

pub(crate) fn physicalkey_to_scancode(_: PhysicalKey) -> Option<u32> {
    None
}

pub(crate) fn scancode_to_physicalkey(_: u32) -> PhysicalKey {
    PhysicalKey::Unidentified(NativeKeyCode::Unidentified)
}

#[derive(Clone, Debug)]
pub struct OsError;

impl fmt::Display for OsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the PS4 window system failed")
    }
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MonitorHandle;

impl MonitorHandle {
    pub fn name(&self) -> Option<String> {
        Some("PS4".to_owned())
    }

    pub fn size(&self) -> PhysicalSize<u32> {
        SCREEN.into()
    }

    pub fn position(&self) -> PhysicalPosition<i32> {
        (0, 0).into()
    }

    pub fn scale_factor(&self) -> f64 {
        1.0
    }

    pub fn refresh_rate_millihertz(&self) -> Option<u32> {
        Some(60_000)
    }

    pub fn video_modes(&self) -> impl Iterator<Item = VideoModeHandle> {
        std::iter::once(VideoModeHandle)
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct VideoModeHandle;

impl VideoModeHandle {
    pub fn size(&self) -> PhysicalSize<u32> {
        SCREEN.into()
    }

    pub fn bit_depth(&self) -> u16 {
        32
    }

    pub fn refresh_rate_millihertz(&self) -> u32 {
        60_000
    }

    pub fn monitor(&self) -> MonitorHandle {
        MonitorHandle
    }
}

/// What wakes a waiting loop, and what it then finds.
#[derive(Default)]
struct Pending {
    awake: bool,
    creates: VecDeque<WindowId>,
    redraws: VecDeque<WindowId>,
    destroys: VecDeque<WindowId>,
    windows: u64,
}

#[derive(Default)]
struct Shared {
    pending: Mutex<Pending>,
    wake: Condvar,
}

impl Shared {
    fn pending(&self) -> std::sync::MutexGuard<'_, Pending> {
        self.pending.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn change(&self, change: impl FnOnce(&mut Pending)) {
        let mut pending = self.pending();
        change(&mut pending);
        pending.awake = true;
        self.wake.notify_all();
    }

    /// Returns when woken, or at `deadline`: true if it was the deadline.
    fn wait(&self, deadline: Option<Instant>) -> bool {
        let mut pending = self.pending();
        while !pending.awake {
            match deadline {
                None => {
                    pending = self.wake.wait(pending).unwrap_or_else(|e| e.into_inner());
                },
                Some(deadline) => {
                    let Some(left) = deadline.checked_duration_since(Instant::now()) else {
                        return true;
                    };
                    pending = self
                        .wake
                        .wait_timeout(pending, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                },
            }
        }
        false
    }
}

pub struct EventLoop<T: 'static> {
    window_target: event_loop::ActiveEventLoop,
    user_events_sender: mpsc::Sender<T>,
    user_events_receiver: mpsc::Receiver<T>,
}

impl<T: 'static> EventLoop<T> {
    pub(crate) fn new(_: &PlatformSpecificEventLoopAttributes) -> Result<Self, EventLoopError> {
        let (user_events_sender, user_events_receiver) = mpsc::channel();
        Ok(Self {
            window_target: event_loop::ActiveEventLoop {
                p: ActiveEventLoop {
                    control_flow: Cell::new(ControlFlow::default()),
                    exit: Cell::new(false),
                    shared: Arc::default(),
                },
                _marker: PhantomData,
            },
            user_events_sender,
            user_events_receiver,
        })
    }

    pub fn run<F>(self, mut handler: F) -> Result<(), EventLoopError>
    where
        F: FnMut(event::Event<T>, &event_loop::ActiveEventLoop),
    {
        let target = &self.window_target;
        let shared = target.p.shared.clone();
        let mut start_cause = StartCause::Init;
        let window = |id, event| event::Event::WindowEvent { window_id: RootWindowId(id), event };
        loop {
            handler(event::Event::NewEvents(start_cause), target);
            if start_cause == StartCause::Init {
                handler(event::Event::Resumed, target);
            }
            // Only what is pending now: a handler that asks again is served on the next turn.
            let (creates, destroys) = {
                let mut pending = shared.pending();
                pending.awake = false;
                (std::mem::take(&mut pending.creates), std::mem::take(&mut pending.destroys))
            };
            for id in creates {
                handler(window(id, event::WindowEvent::Resized(SCREEN.into())), target);
                handler(window(id, event::WindowEvent::Focused(true)), target);
            }
            for id in destroys {
                handler(window(id, event::WindowEvent::Destroyed), target);
            }
            while let Ok(event) = self.user_events_receiver.try_recv() {
                handler(event::Event::UserEvent(event), target);
            }
            let redraws = std::mem::take(&mut shared.pending().redraws);
            for id in redraws {
                handler(window(id, event::WindowEvent::RedrawRequested), target);
            }
            handler(event::Event::AboutToWait, target);
            if target.p.exiting() {
                break;
            }
            let requested_resume = match target.p.control_flow() {
                ControlFlow::Poll => {
                    start_cause = StartCause::Poll;
                    continue;
                },
                ControlFlow::Wait => None,
                ControlFlow::WaitUntil(instant) => Some(instant),
            };
            let start = Instant::now();
            start_cause = match requested_resume {
                Some(requested_resume) if shared.wait(Some(requested_resume)) => {
                    StartCause::ResumeTimeReached { start, requested_resume }
                },
                Some(_) => StartCause::WaitCancelled { start, requested_resume },
                None => {
                    shared.wait(None);
                    StartCause::WaitCancelled { start, requested_resume }
                },
            };
        }
        handler(event::Event::LoopExiting, target);
        Ok(())
    }

    pub fn window_target(&self) -> &event_loop::ActiveEventLoop {
        &self.window_target
    }

    pub fn create_proxy(&self) -> EventLoopProxy<T> {
        EventLoopProxy {
            sender: self.user_events_sender.clone(),
            shared: self.window_target.p.shared.clone(),
        }
    }
}

pub struct EventLoopProxy<T: 'static> {
    sender: mpsc::Sender<T>,
    shared: Arc<Shared>,
}

impl<T> EventLoopProxy<T> {
    pub fn send_event(&self, event: T) -> Result<(), event_loop::EventLoopClosed<T>> {
        self.sender
            .send(event)
            .map_err(|mpsc::SendError(event)| event_loop::EventLoopClosed(event))?;
        self.shared.change(|_| {});
        Ok(())
    }
}

impl<T> Clone for EventLoopProxy<T> {
    fn clone(&self) -> Self {
        Self { sender: self.sender.clone(), shared: self.shared.clone() }
    }
}

impl<T> Unpin for EventLoopProxy<T> {}

pub struct ActiveEventLoop {
    control_flow: Cell<ControlFlow>,
    exit: Cell<bool>,
    shared: Arc<Shared>,
}

impl ActiveEventLoop {
    pub fn create_custom_cursor(&self, source: CustomCursorSource) -> RootCustomCursor {
        let _ = source.inner;
        RootCustomCursor { inner: PlatformCustomCursor }
    }

    pub fn primary_monitor(&self) -> Option<MonitorHandle> {
        Some(MonitorHandle)
    }

    pub fn available_monitors(&self) -> VecDeque<MonitorHandle> {
        VecDeque::from([MonitorHandle])
    }

    pub fn listen_device_events(&self, _allowed: DeviceEvents) {}

    #[cfg(feature = "rwh_05")]
    pub fn raw_display_handle_rwh_05(&self) -> rwh_05::RawDisplayHandle {
        rwh_05::RawDisplayHandle::Orbital(rwh_05::OrbitalDisplayHandle::empty())
    }

    pub fn system_theme(&self) -> Option<Theme> {
        None
    }

    #[cfg(feature = "rwh_06")]
    pub fn raw_display_handle_rwh_06(
        &self,
    ) -> Result<rwh_06::RawDisplayHandle, rwh_06::HandleError> {
        Ok(rwh_06::RawDisplayHandle::Orbital(rwh_06::OrbitalDisplayHandle::new()))
    }

    pub fn set_control_flow(&self, control_flow: ControlFlow) {
        self.control_flow.set(control_flow)
    }

    pub fn control_flow(&self) -> ControlFlow {
        self.control_flow.get()
    }

    pub(crate) fn exit(&self) {
        self.exit.set(true);
    }

    pub(crate) fn exiting(&self) -> bool {
        self.exit.get()
    }

    pub(crate) fn owned_display_handle(&self) -> OwnedDisplayHandle {
        OwnedDisplayHandle
    }
}

#[derive(Clone)]
pub(crate) struct OwnedDisplayHandle;

impl OwnedDisplayHandle {
    #[cfg(feature = "rwh_05")]
    pub fn raw_display_handle_rwh_05(&self) -> rwh_05::RawDisplayHandle {
        rwh_05::OrbitalDisplayHandle::empty().into()
    }

    #[cfg(feature = "rwh_06")]
    pub fn raw_display_handle_rwh_06(
        &self,
    ) -> Result<rwh_06::RawDisplayHandle, rwh_06::HandleError> {
        Ok(rwh_06::OrbitalDisplayHandle::new().into())
    }
}

pub struct Window {
    id: WindowId,
    shared: Arc<Shared>,
    title: Mutex<String>,
}

impl Window {
    pub(crate) fn new(
        el: &ActiveEventLoop,
        attributes: window::WindowAttributes,
    ) -> Result<Self, error::OsError> {
        let shared = el.shared.clone();
        let mut id = WindowId(0);
        shared.change(|pending| {
            pending.windows += 1;
            id = WindowId(pending.windows);
            pending.creates.push_back(id);
        });
        Ok(Self { id, shared, title: Mutex::new(attributes.title) })
    }

    pub(crate) fn maybe_queue_on_main(&self, f: impl FnOnce(&Self) + Send + 'static) {
        f(self)
    }

    pub(crate) fn maybe_wait_on_main<R: Send>(&self, f: impl FnOnce(&Self) -> R + Send) -> R {
        f(self)
    }

    pub fn id(&self) -> WindowId {
        self.id
    }

    pub fn primary_monitor(&self) -> Option<MonitorHandle> {
        Some(MonitorHandle)
    }

    pub fn available_monitors(&self) -> VecDeque<MonitorHandle> {
        VecDeque::from([MonitorHandle])
    }

    pub fn current_monitor(&self) -> Option<MonitorHandle> {
        Some(MonitorHandle)
    }

    pub fn scale_factor(&self) -> f64 {
        1.0
    }

    pub fn request_redraw(&self) {
        let id = self.id;
        self.shared.change(|pending| {
            if !pending.redraws.contains(&id) {
                pending.redraws.push_back(id);
            }
        });
    }

    pub fn pre_present_notify(&self) {}

    pub fn reset_dead_keys(&self) {}

    pub fn inner_position(&self) -> Result<PhysicalPosition<i32>, error::NotSupportedError> {
        Ok((0, 0).into())
    }

    pub fn outer_position(&self) -> Result<PhysicalPosition<i32>, error::NotSupportedError> {
        self.inner_position()
    }

    pub fn set_outer_position(&self, _: Position) {}

    pub fn inner_size(&self) -> PhysicalSize<u32> {
        SCREEN.into()
    }

    pub fn request_inner_size(&self, _: Size) -> Option<PhysicalSize<u32>> {
        Some(SCREEN.into())
    }

    pub fn outer_size(&self) -> PhysicalSize<u32> {
        SCREEN.into()
    }

    pub fn set_min_inner_size(&self, _: Option<Size>) {}

    pub fn set_max_inner_size(&self, _: Option<Size>) {}

    pub fn title(&self) -> String {
        self.title.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_title(&self, title: &str) {
        *self.title.lock().unwrap_or_else(|e| e.into_inner()) = title.to_owned();
    }

    pub fn set_transparent(&self, _: bool) {}

    pub fn set_blur(&self, _: bool) {}

    pub fn set_visible(&self, _: bool) {}

    pub fn is_visible(&self) -> Option<bool> {
        Some(true)
    }

    pub fn resize_increments(&self) -> Option<PhysicalSize<u32>> {
        None
    }

    pub fn set_resize_increments(&self, _: Option<Size>) {}

    pub fn set_resizable(&self, _: bool) {}

    pub fn is_resizable(&self) -> bool {
        false
    }

    pub fn set_minimized(&self, _: bool) {}

    pub fn is_minimized(&self) -> Option<bool> {
        Some(false)
    }

    pub fn set_maximized(&self, _: bool) {}

    pub fn is_maximized(&self) -> bool {
        true
    }

    pub(crate) fn set_fullscreen(&self, _: Option<Fullscreen>) {}

    pub(crate) fn fullscreen(&self) -> Option<Fullscreen> {
        Some(Fullscreen::Borderless(Some(MonitorHandle)))
    }

    pub fn set_decorations(&self, _: bool) {}

    pub fn is_decorated(&self) -> bool {
        false
    }

    pub fn set_window_level(&self, _: window::WindowLevel) {}

    pub fn set_window_icon(&self, _: Option<crate::icon::Icon>) {}

    pub fn set_ime_cursor_area(&self, _: Position, _: Size) {}

    pub fn set_ime_allowed(&self, _: bool) {}

    pub fn set_ime_purpose(&self, _: ImePurpose) {}

    pub fn focus_window(&self) {}

    pub fn request_user_attention(&self, _: Option<window::UserAttentionType>) {}

    pub fn set_cursor(&self, _: Cursor) {}

    pub fn set_cursor_position(&self, _: Position) -> Result<(), error::ExternalError> {
        Err(not_supported())
    }

    // Nothing moves a pointer out of the only window.
    pub fn set_cursor_grab(&self, _: window::CursorGrabMode) -> Result<(), error::ExternalError> {
        Ok(())
    }

    pub fn set_cursor_visible(&self, _: bool) {}

    pub fn drag_window(&self) -> Result<(), error::ExternalError> {
        Err(not_supported())
    }

    pub fn drag_resize_window(
        &self,
        _: window::ResizeDirection,
    ) -> Result<(), error::ExternalError> {
        Err(not_supported())
    }

    pub fn show_window_menu(&self, _: Position) {}

    pub fn set_cursor_hittest(&self, _: bool) -> Result<(), error::ExternalError> {
        Err(not_supported())
    }

    // The handles only name the one screen: the PS4 build of wgpu-hal looks at neither.
    #[cfg(feature = "rwh_04")]
    pub fn raw_window_handle_rwh_04(&self) -> rwh_04::RawWindowHandle {
        rwh_04::RawWindowHandle::Orbital(rwh_04::OrbitalHandle::empty())
    }

    #[cfg(feature = "rwh_05")]
    pub fn raw_window_handle_rwh_05(&self) -> rwh_05::RawWindowHandle {
        rwh_05::RawWindowHandle::Orbital(rwh_05::OrbitalWindowHandle::empty())
    }

    #[cfg(feature = "rwh_05")]
    pub fn raw_display_handle_rwh_05(&self) -> rwh_05::RawDisplayHandle {
        rwh_05::RawDisplayHandle::Orbital(rwh_05::OrbitalDisplayHandle::empty())
    }

    #[cfg(feature = "rwh_06")]
    pub fn raw_window_handle_rwh_06(&self) -> Result<rwh_06::RawWindowHandle, rwh_06::HandleError> {
        let window = std::ptr::NonNull::<u8>::dangling().cast();
        Ok(rwh_06::RawWindowHandle::Orbital(rwh_06::OrbitalWindowHandle::new(window)))
    }

    #[cfg(feature = "rwh_06")]
    pub fn raw_display_handle_rwh_06(
        &self,
    ) -> Result<rwh_06::RawDisplayHandle, rwh_06::HandleError> {
        Ok(rwh_06::RawDisplayHandle::Orbital(rwh_06::OrbitalDisplayHandle::new()))
    }

    pub fn set_enabled_buttons(&self, _: window::WindowButtons) {}

    pub fn enabled_buttons(&self) -> window::WindowButtons {
        window::WindowButtons::empty()
    }

    pub fn theme(&self) -> Option<Theme> {
        None
    }

    pub fn has_focus(&self) -> bool {
        true
    }

    pub fn set_theme(&self, _: Option<Theme>) {}

    pub fn set_content_protected(&self, _: bool) {}
}

impl Drop for Window {
    fn drop(&mut self) {
        let id = self.id;
        self.shared.change(|pending| pending.destroys.push_back(id));
    }
}

fn not_supported() -> error::ExternalError {
    error::ExternalError::NotSupported(error::NotSupportedError::new())
}

