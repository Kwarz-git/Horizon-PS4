//! gilrs on the PS4: the controller of the user who started the game, read through libScePad.
//! Copied into gilrs-core as `platform/ps4/mod.rs` by `ps4/horizon/fetch.sh`.

use crate::{AxisInfo, Event, EventType, PlatformError, PowerInfo};
use std::collections::VecDeque;
use std::fmt::{Display, Formatter, Result as FmtResult};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub const IS_Y_AXIS_REVERSED: bool = true;

/// How often the controller is read.
const PERIOD: Duration = Duration::from_millis(4);

#[link(name = "SceUserService")]
extern "C" {
    fn sceUserServiceInitialize(parameters: *const u8) -> i32;
    fn sceUserServiceGetInitialUser(user: *mut i32) -> i32;
}

#[link(name = "ScePad")]
extern "C" {
    fn scePadInit() -> i32;
    fn scePadOpen(user: i32, kind: i32, index: i32, parameters: *const u8) -> i32;
    fn scePadGetHandle(user: i32, kind: i32, index: i32) -> i32;
    fn scePadReadState(handle: i32, data: *mut u8) -> i32;
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
#[cfg_attr(feature = "serde-serialize", derive(serde::Serialize, serde::Deserialize))]
pub struct EvCode(u16);

impl EvCode {
    pub fn into_u32(self) -> u32 {
        u32::from(self.0)
    }
}

impl Display for EvCode {
    fn fmt(&self, f: &mut Formatter) -> FmtResult {
        self.0.fmt(f)
    }
}

pub mod native_ev_codes {
    use super::EvCode;

    pub const AXIS_LSTICKX: EvCode = EvCode(0);
    pub const AXIS_LSTICKY: EvCode = EvCode(1);
    pub const AXIS_LEFTZ: EvCode = EvCode(2);
    pub const AXIS_RSTICKX: EvCode = EvCode(3);
    pub const AXIS_RSTICKY: EvCode = EvCode(4);
    pub const AXIS_RIGHTZ: EvCode = EvCode(5);
    pub const AXIS_DPADX: EvCode = EvCode(6);
    pub const AXIS_DPADY: EvCode = EvCode(7);
    pub const AXIS_RT: EvCode = EvCode(8);
    pub const AXIS_LT: EvCode = EvCode(9);
    pub const AXIS_RT2: EvCode = EvCode(10);
    pub const AXIS_LT2: EvCode = EvCode(11);

    pub const BTN_SOUTH: EvCode = EvCode(12);
    pub const BTN_EAST: EvCode = EvCode(13);
    pub const BTN_C: EvCode = EvCode(14);
    pub const BTN_NORTH: EvCode = EvCode(15);
    pub const BTN_WEST: EvCode = EvCode(16);
    pub const BTN_Z: EvCode = EvCode(17);
    pub const BTN_LT: EvCode = EvCode(18);
    pub const BTN_RT: EvCode = EvCode(19);
    pub const BTN_LT2: EvCode = EvCode(20);
    pub const BTN_RT2: EvCode = EvCode(21);
    pub const BTN_SELECT: EvCode = EvCode(22);
    pub const BTN_START: EvCode = EvCode(23);
    pub const BTN_MODE: EvCode = EvCode(24);
    pub const BTN_LTHUMB: EvCode = EvCode(25);
    pub const BTN_RTHUMB: EvCode = EvCode(26);

    pub const BTN_DPAD_UP: EvCode = EvCode(27);
    pub const BTN_DPAD_DOWN: EvCode = EvCode(28);
    pub const BTN_DPAD_LEFT: EvCode = EvCode(29);
    pub const BTN_DPAD_RIGHT: EvCode = EvCode(30);
}

use native_ev_codes as code;

/// The bits of OrbisPadData's buttons.
const BUTTONS: [(u32, EvCode); 16] = [
    (0x4000, code::BTN_SOUTH),   // cross
    (0x2000, code::BTN_EAST),    // circle
    (0x8000, code::BTN_WEST),    // square
    (0x1000, code::BTN_NORTH),   // triangle
    (0x400, code::BTN_LT),       // L1
    (0x800, code::BTN_RT),       // R1
    (0x100, code::BTN_LT2),      // L2
    (0x200, code::BTN_RT2),      // R2
    (0x100000, code::BTN_SELECT), // touch pad
    (0x8, code::BTN_START),      // options
    (0x2, code::BTN_LTHUMB),
    (0x4, code::BTN_RTHUMB),
    (0x10, code::BTN_DPAD_UP),
    (0x40, code::BTN_DPAD_DOWN),
    (0x80, code::BTN_DPAD_LEFT),
    (0x20, code::BTN_DPAD_RIGHT),
];

/// The four stick axes, in the order of OrbisPadData's bytes 4 to 7.
const STICKS: [EvCode; 4] = [
    code::AXIS_LSTICKX,
    code::AXIS_LSTICKY,
    code::AXIS_RSTICKX,
    code::AXIS_RSTICKY,
];

#[derive(Debug)]
pub struct Gilrs {
    gamepad: Gamepad,
    buttons: u32,
    sticks: [u8; 4],
    events: VecDeque<Event>,
    read: Instant,
}

impl Gilrs {
    pub(crate) fn new() -> Result<Self, PlatformError> {
        let mut user = 0;
        // SAFETY: null parameters ask for the defaults; `user` receives one id.
        let handle = unsafe {
            sceUserServiceInitialize(std::ptr::null());
            sceUserServiceGetInitialUser(&mut user);
            scePadInit();
            let opened = scePadOpen(user, 0, 0, std::ptr::null());
            // Already open: the game opens its controller reader again after closing it.
            if opened < 0 {
                scePadGetHandle(user, 0, 0)
            } else {
                opened
            }
        };
        if handle < 0 {
            log::warn!("no controller: scePadOpen = {handle:#x}");
        }
        Ok(Self {
            gamepad: Gamepad { handle },
            buttons: 0,
            sticks: [128; 4],
            events: VecDeque::new(),
            read: Instant::now(),
        })
    }

    fn poll(&mut self) {
        if self.gamepad.handle < 0 || self.read.elapsed() < PERIOD {
            return;
        }
        self.read = Instant::now();
        // More than OrbisPadData, suitably aligned: the buttons, then the sticks, come first.
        let mut data = [0u64; 64];
        // SAFETY: room for more than one OrbisPadData.
        if unsafe { scePadReadState(self.gamepad.handle, data.as_mut_ptr().cast()) } != 0 {
            return;
        }
        let b = data[0].to_ne_bytes();
        let buttons = u32::from_ne_bytes([b[0], b[1], b[2], b[3]]);
        let changed = buttons ^ self.buttons;
        self.buttons = buttons;
        for (bit, button) in BUTTONS {
            if changed & bit != 0 {
                let event = if buttons & bit != 0 {
                    EventType::ButtonPressed(crate::EvCode(button))
                } else {
                    EventType::ButtonReleased(crate::EvCode(button))
                };
                self.events.push_back(Event::new(0, event));
            }
        }
        for (i, axis) in STICKS.into_iter().enumerate() {
            let value = b[4 + i];
            if value != self.sticks[i] {
                self.sticks[i] = value;
                let event = EventType::AxisValueChanged(i32::from(value), crate::EvCode(axis));
                self.events.push_back(Event::new(0, event));
            }
        }
    }

    pub(crate) fn next_event(&mut self) -> Option<Event> {
        if self.events.is_empty() {
            self.poll();
        }
        self.events.pop_front()
    }

    pub(crate) fn next_event_blocking(&mut self, timeout: Option<Duration>) -> Option<Event> {
        let start = Instant::now();
        loop {
            if let Some(event) = self.next_event() {
                return Some(event);
            }
            if timeout.is_some_and(|timeout| start.elapsed() >= timeout) {
                return None;
            }
            std::thread::sleep(PERIOD);
        }
    }

    pub fn gamepad(&self, id: usize) -> Option<&Gamepad> {
        (id == 0 && self.gamepad.handle >= 0).then_some(&self.gamepad)
    }

    /// Returns index greater than index of last connected gamepad.
    pub fn last_gamepad_hint(&self) -> usize {
        usize::from(self.gamepad.handle >= 0)
    }
}

#[derive(Debug)]
pub struct Gamepad {
    handle: i32,
}

impl Gamepad {
    pub fn name(&self) -> &str {
        "PS4 Controller"
    }

    // In no mapping database: gilrs then maps the codes above by what they are called.
    pub fn uuid(&self) -> Uuid {
        Uuid::from_u128(0x0300_0000_4c05_0000_cc09_0000_5053_3400)
    }

    // Sony's DualShock 4, which gives the game PlayStation button pictures.
    pub fn vendor_id(&self) -> Option<u16> {
        Some(0x054c)
    }

    pub fn product_id(&self) -> Option<u16> {
        Some(0x09cc)
    }

    pub fn power_info(&self) -> PowerInfo {
        PowerInfo::Unknown
    }

    pub fn is_ff_supported(&self) -> bool {
        false
    }

    pub fn ff_device(&self) -> Option<FfDevice> {
        None
    }

    pub fn buttons(&self) -> &[EvCode] {
        const ALL: [EvCode; 16] = {
            let mut all = [EvCode(0); 16];
            let mut i = 0;
            while i < 16 {
                all[i] = BUTTONS[i].1;
                i += 1;
            }
            all
        };
        &ALL
    }

    pub fn axes(&self) -> &[EvCode] {
        &STICKS
    }

    pub(crate) fn axis_info(&self, axis: EvCode) -> Option<&AxisInfo> {
        const STICK: AxisInfo = AxisInfo { min: 0, max: 255, deadzone: Some(18) };
        STICKS.contains(&axis).then_some(&STICK)
    }

    pub fn is_connected(&self) -> bool {
        self.handle >= 0
    }
}

#[derive(Debug)]
pub struct FfDevice;

impl FfDevice {
    /// Vibration is not sent yet.
    pub fn set_ff_state(&mut self, _strong: u16, _weak: u16, _min_duration: Duration) {}
}
