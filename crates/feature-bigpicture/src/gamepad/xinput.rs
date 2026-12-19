//! Background XInput reader for Windows in-game shortcuts.
//!
//! `Windows.Gaming.Input` (used by the main `gilrs` reader thread) delivers no
//! controller input while a game window has focus. While a game Irori started
//! runs, this thread polls XInput (which answers regardless of focus) for:
//!
//! - `Select + Start` (`Back + Start`) to switch between the running game and
//!   Big Picture.
//! - `Guide + button` chords (screenshot, mark moment, volume up/down) via
//!   `XInputGetStateEx` (ordinal `100` in `xinput1_4.dll` / `xinput1_3.dll`),
//!   falling back to standard `XInputGetState` (Back + Start only) if ordinal
//!   `100` is unavailable.
//!
//! When no game is running, the thread parks on its `Condvar` at 0% CPU.

#![cfg_attr(
    windows,
    expect(unsafe_code, reason = "Win32 XInput dynamic library FFI")
)]

use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use parking_lot::{Condvar, Mutex};

use super::capture::CAPTURE_NONE;
use super::input::{BackStart, Chord, XInputChords};
use super::reader::{Message, SharedConfig};

/// How often connected controllers are read while a game runs.
const POLL: Duration = Duration::from_millis(50);
/// How often XInput slots are rescanned while no controller is connected.
const RESCAN: Duration = Duration::from_secs(1);

/// Undocumented ordinal for `XInputGetStateEx` in `xinput1_4.dll` / `xinput1_3.dll`.
const XINPUT_GET_STATE_EX_ORDINAL: usize = 100;
/// `LOAD_LIBRARY_SEARCH_SYSTEM32`: load XInput only from System32 to avoid DLL planting.
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// UTF-16 `"xinput1_4.dll\0"`.
const XINPUT_1_4: [u16; 14] = [
    b'x' as u16,
    b'i' as u16,
    b'n' as u16,
    b'p' as u16,
    b'u' as u16,
    b't' as u16,
    b'1' as u16,
    b'_' as u16,
    b'4' as u16,
    b'.' as u16,
    b'd' as u16,
    b'l' as u16,
    b'l' as u16,
    0,
];

/// UTF-16 `"xinput1_3.dll\0"`.
const XINPUT_1_3: [u16; 14] = [
    b'x' as u16,
    b'i' as u16,
    b'n' as u16,
    b'p' as u16,
    b'u' as u16,
    b't' as u16,
    b'1' as u16,
    b'_' as u16,
    b'3' as u16,
    b'.' as u16,
    b'd' as u16,
    b'l' as u16,
    b'l' as u16,
    0,
];

#[repr(C)]
#[derive(Default)]
#[allow(
    dead_code,
    reason = "FFI struct fields match Windows XInput ABI layout"
)] // C ABI layout for `XInputGetStateEx` (ordinal 100).
struct XInputGamepadEx {
    w_buttons: u16,
    b_left_trigger: u8,
    b_right_trigger: u8,
    s_thumb_lx: i16,
    s_thumb_ly: i16,
    s_thumb_rx: i16,
    s_thumb_ry: i16,
}

#[repr(C)]
#[derive(Default)]
#[allow(
    dead_code,
    reason = "FFI struct fields match Windows XInput ABI layout"
)] // C ABI layout for `XInputGetStateEx` (ordinal 100).
struct XInputStateEx {
    dw_packet_number: u32,
    gamepad: XInputGamepadEx,
    // `xinput1_3.dll` ordinal 100 writes a trailing `DWORD` beyond `XINPUT_STATE`.
    _unknown: u32,
}

type XInputGetStateExFn = unsafe extern "system" fn(u32, *mut XInputStateEx) -> u32;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(
        lp_lib_file_name: *const u16,
        h_file: *mut c_void,
        dw_flags: u32,
    ) -> *mut c_void;
    fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
    fn FreeLibrary(h_module: *mut c_void) -> i32;
}

struct XInputEx {
    module: *mut c_void,
    get_state_ex: XInputGetStateExFn,
}

impl XInputEx {
    fn load() -> Option<Self> {
        for dll in [&XINPUT_1_4, &XINPUT_1_3] {
            // SAFETY: `dll` is a static NUL-terminated UTF-16 string and
            // `LOAD_LIBRARY_SEARCH_SYSTEM32` restricts lookup to System32.
            let module = unsafe {
                LoadLibraryExW(dll.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
            };
            if module.is_null() {
                continue;
            }
            // SAFETY: `module` is a valid HMODULE; integer ordinal in the low
            // 16 bits (`MAKEINTRESOURCEA(100)`) is documented by Win32.
            let proc = unsafe { GetProcAddress(module, XINPUT_GET_STATE_EX_ORDINAL as *const u8) };
            if proc.is_null() {
                // SAFETY: `module` was returned by `LoadLibraryExW`.
                unsafe { FreeLibrary(module) };
                continue;
            }
            // SAFETY: `proc` points to `XInputGetStateEx` (ordinal 100).
            let get_state_ex =
                unsafe { std::mem::transmute::<*const c_void, XInputGetStateExFn>(proc) };
            return Some(Self {
                module,
                get_state_ex,
            });
        }
        None
    }

    fn read_slots(&self) -> [Option<(u16, u8, u8)>; 4] {
        let mut out = [None; 4];
        for (slot, entry) in out.iter_mut().enumerate() {
            let mut state = XInputStateEx::default();
            // SAFETY: `state` is properly aligned and initialized for ordinal 100.
            if unsafe { (self.get_state_ex)(slot as u32, &mut state) } == 0 {
                *entry = Some((
                    state.gamepad.w_buttons,
                    state.gamepad.b_left_trigger,
                    state.gamepad.b_right_trigger,
                ));
            }
        }
        out
    }
}

impl Drop for XInputEx {
    fn drop(&mut self) {
        if !self.module.is_null() {
            // SAFETY: `self.module` was returned by `LoadLibraryExW`.
            unsafe { FreeLibrary(self.module) };
        }
    }
}

/// Whether the thread should read the controllers now.
#[derive(Default)]
pub(crate) struct Wanted {
    on: Mutex<bool>,
    changed: Condvar,
}

impl Wanted {
    pub(crate) fn set(&self, on: bool) {
        let mut now = self.on.lock();
        if *now != on {
            *now = on;
            self.changed.notify_all();
        }
    }

    fn wait(&self) {
        let mut on = self.on.lock();
        while !*on {
            self.changed.wait(&mut on);
        }
    }

    fn is_on(&self) -> bool {
        *self.on.lock()
    }
}

/// Fallback standard XInput read when `XInputGetStateEx` is unavailable.
fn read_standard() -> [Option<(u16, u8, u8)>; 4] {
    use windows_sys::Win32::UI::Input::XboxController::{XINPUT_STATE, XInputGetState};
    let mut out = [None; 4];
    for (slot, entry) in out.iter_mut().enumerate() {
        // SAFETY: XInputGetState writes one XINPUT_STATE into the local.
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        // SAFETY: `slot` is 0..4 and `state` is a valid aligned local pointer for this call.
        if unsafe { XInputGetState(slot as u32, &mut state) } == 0 {
            *entry = Some((
                state.Gamepad.wButtons,
                state.Gamepad.bLeftTrigger,
                state.Gamepad.bRightTrigger,
            ));
        }
    }
    out
}

/// Start the background XInput thread; `wanted` turns polling on and off.
pub(crate) fn start(wanted: Arc<Wanted>, shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) {
    let spawned = std::thread::Builder::new()
        .name("irori-xinput".into())
        .spawn(move || {
            let xinput_ex = XInputEx::load();
            let mut back_start = BackStart::default();
            let mut guide_chords = XInputChords::default();
            loop {
                wanted.wait();
                let slots = match xinput_ex.as_ref() {
                    Some(ex) => ex.read_slots(),
                    None => read_standard(),
                };
                let active = !shared.disabled.load(Ordering::Relaxed)
                    && shared.capturing.load(Ordering::Acquire) == CAPTURE_NONE;
                if active {
                    let chords = shared.chords();
                    for (slot, reading) in slots.iter().enumerate() {
                        let (buttons, lt, rt) = reading.unwrap_or((0, 0, 0));
                        if back_start.update(slot, buttons) {
                            let _ = tx.unbounded_send(Message::BackStart);
                        }
                        for chord in guide_chords.update(slot, buttons, lt, rt, chords) {
                            // Replay buffer (`gpu-screen-recorder`) is Linux-only.
                            if chord != Chord::Clip {
                                let _ = tx.unbounded_send(Message::Chord(chord));
                            }
                        }
                    }
                } else {
                    back_start = BackStart::default();
                    guide_chords = XInputChords::default();
                }
                let connected = slots.iter().any(Option::is_some);
                std::thread::sleep(if connected { POLL } else { RESCAN });
                if !wanted.is_on() {
                    // Presses held across a pause start again from nothing.
                    back_start = BackStart::default();
                    guide_chords = XInputChords::default();
                }
            }
        });
    if let Err(e) = spawned {
        tracing::warn!("starting the Windows in-game XInput reader: {e}");
    }
}
