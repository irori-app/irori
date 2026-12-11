// Copyright 2016-2018 Mateusz Sieczko and other GilRs Developers
//
// Licensed under the Apache License, Version 2.0, <LICENSE-APACHE or
// http://apache.org/licenses/LICENSE-2.0> or the MIT license <LICENSE-MIT or
// http://opensource.org/licenses/MIT>, at your option. This file may not be
// copied, modified, or distributed except according to those terms.

//! Irori patch: read the Xbox Guide button on Windows via `XInputGetStateEx`
//! (ordinal 100 in `xinput1_4.dll` / `xinput1_3.dll`).
//!
//! `Windows.Gaming.Input.GamepadReading.Buttons` omits the Guide button
//! entirely, so `gilrs-core`'s WGI backend otherwise never emits `BTN_MODE`
//! for Xbox and XInput controllers.

pub(crate) const MAX_XINPUT_SLOTS: usize = 4;

/// Bitmask for the Xbox Guide button in `XINPUT_GAMEPAD.wButtons`, exposed by
/// `XInputGetStateEx` (ordinal 100).
pub(crate) const XINPUT_GAMEPAD_GUIDE: u16 = 0x0400;

/// Tracks Guide button presses across XInput's four slots and maps them onto
/// connected WGI `Gamepad` controllers with balanced press/release events.
#[derive(Debug, Default)]
pub(crate) struct GuideTracker<K> {
    held_target: [Option<K>; MAX_XINPUT_SLOTS],
}

impl<K: Eq + Clone> GuideTracker<K> {
    pub(crate) fn clear(&mut self) {
        self.held_target = [None, None, None, None];
    }

    /// Reconcile the latest per-slot Guide states against currently connected
    /// WGI gamepads, invoking `emit(controller, pressed)` on state edges.
    pub(crate) fn sync<T>(
        &mut self,
        gamepads: &[(K, T)],
        slots: [bool; MAX_XINPUT_SLOTS],
        mut emit: impl FnMut(&T, bool),
    ) {
        // 1. Drop slots pointing at controllers that disconnected; `gilrs`
        //    already receives `EventType::Disconnected` for them.
        for target in &mut self.held_target {
            if let Some(key) = target.as_ref() {
                if !gamepads.iter().any(|(gk, _)| gk == key) {
                    *target = None;
                }
            }
        }

        // 2. Emit releases when a slot lets go (or disconnects from XInput)
        //    and no other slot still holds the same target controller.
        for (slot, &pressed) in slots.iter().enumerate() {
            if !pressed {
                if let Some(old_key) = self.held_target[slot].take() {
                    let still_held = self
                        .held_target
                        .iter()
                        .any(|other| other.as_ref() == Some(&old_key));
                    if !still_held {
                        if let Some((_, ctrl)) = gamepads.iter().find(|(gk, _)| *gk == old_key) {
                            emit(ctrl, false);
                        }
                    }
                }
            }
        }

        // 3. Emit presses for newly held slots, matching slot index first and
        //    falling back to the first WGI gamepad when XInput slot indices
        //    have gaps (for example, a single controller on slot 1 or 2).
        for (slot, &pressed) in slots.iter().enumerate() {
            if pressed && self.held_target[slot].is_none() {
                if let Some((target_key, ctrl)) = gamepads.get(slot).or_else(|| gamepads.first()) {
                    let already_held = self
                        .held_target
                        .iter()
                        .any(|other| other.as_ref() == Some(target_key));
                    self.held_target[slot] = Some(target_key.clone());
                    if !already_held {
                        emit(ctrl, true);
                    }
                }
            }
        }
    }
}

#[cfg(target_os = "windows")]
mod ffi {
    use std::ffi::c_void;
    use std::ptr;

    use super::{MAX_XINPUT_SLOTS, XINPUT_GAMEPAD_GUIDE};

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
    #[allow(dead_code)]
    pub(super) struct XInputGamepad {
        pub w_buttons: u16,
        pub b_left_trigger: u8,
        pub b_right_trigger: u8,
        pub s_thumb_lx: i16,
        pub s_thumb_ly: i16,
        pub s_thumb_rx: i16,
        pub s_thumb_ry: i16,
    }

    #[repr(C)]
    #[derive(Default)]
    #[allow(dead_code)]
    pub(super) struct XInputStateEx {
        pub dw_packet_number: u32,
        pub gamepad: XInputGamepad,
        // `xinput1_3.dll` ordinal 100 writes a trailing `DWORD` beyond `XINPUT_STATE`.
        pub _unknown: u32,
    }

    type XInputGetStateExFn = unsafe extern "system" fn(u32, *mut XInputStateEx) -> u32;

    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryExW(
            lp_lib_file_name: *const u16,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const u8) -> *const c_void;
        fn FreeLibrary(h_module: *mut c_void) -> i32;
    }

    pub(crate) struct XInputGuide {
        module: *mut c_void,
        get_state_ex: XInputGetStateExFn,
    }

    impl XInputGuide {
        pub(crate) fn load() -> Option<Self> {
            for dll in [&XINPUT_1_4, &XINPUT_1_3] {
                // SAFETY: `dll` is a static NUL-terminated UTF-16 string and
                // `LOAD_LIBRARY_SEARCH_SYSTEM32` restricts lookup to System32.
                let module = unsafe {
                    LoadLibraryExW(dll.as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32)
                };
                if module.is_null() {
                    continue;
                }
                // SAFETY: `module` is a valid HMODULE; passing an integer ordinal
                // in the low 16 bits (`MAKEINTRESOURCEA(100)`) is documented by Win32.
                let proc =
                    unsafe { GetProcAddress(module, XINPUT_GET_STATE_EX_ORDINAL as *const u8) };
                if proc.is_null() {
                    // SAFETY: `module` was returned by `LoadLibraryExW`.
                    unsafe {
                        FreeLibrary(module);
                    }
                    continue;
                }
                // SAFETY: `proc` is non-null and points to `XInputGetStateEx` (ordinal 100)
                // in Microsoft's XInput DLL with `extern "system"` ABI.
                let get_state_ex: XInputGetStateExFn = unsafe { std::mem::transmute(proc) };
                return Some(Self {
                    module,
                    get_state_ex,
                });
            }
            debug!(
                "XInputGetStateEx (ordinal 100) unavailable; Guide button not polled via XInput"
            );
            None
        }

        pub(crate) fn read_guide_buttons(&self) -> [bool; MAX_XINPUT_SLOTS] {
            let mut out = [false; MAX_XINPUT_SLOTS];
            for (slot, pressed) in out.iter_mut().enumerate() {
                let mut state = XInputStateEx::default();
                // SAFETY: `self.get_state_ex` is valid for the lifetime of `self.module`,
                // and `state` has `#[repr(C)]` storage covering both 1.4 and 1.3 layouts.
                let status = unsafe { (self.get_state_ex)(slot as u32, &mut state) };
                *pressed = status == 0 && (state.gamepad.w_buttons & XINPUT_GAMEPAD_GUIDE) != 0;
            }
            out
        }
    }

    impl Drop for XInputGuide {
        fn drop(&mut self) {
            // SAFETY: `self.module` was returned by `LoadLibraryExW` and is freed once.
            unsafe {
                FreeLibrary(self.module);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub(crate) use ffi::XInputGuide;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_edges_once_per_press_and_release() {
        let mut tracker = GuideTracker::default();
        let pads = [("pad-a", "A")];
        let mut events = Vec::new();

        tracker.sync(&pads, [true, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [true, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });

        assert_eq!(events, vec![("A", true), ("A", false)]);
    }

    #[test]
    fn maps_sparse_xinput_slot_to_first_wgi_gamepad() {
        let mut tracker = GuideTracker::default();
        let pads = [("pad-a", "A")];
        let mut events = Vec::new();

        tracker.sync(&pads, [false, false, true, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });

        assert_eq!(events, vec![("A", true), ("A", false)]);
    }

    #[test]
    fn release_stays_on_original_gamepad_when_another_disconnects() {
        let mut tracker = GuideTracker::default();
        let two_pads = [("pad-a", "A"), ("pad-b", "B")];
        let only_b = [("pad-b", "B")];
        let mut events = Vec::new();

        // Press Guide on slot 1 -> pad B.
        tracker.sync(&two_pads, [false, true, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        // Pad A unplugs while Guide is still held on pad B.
        tracker.sync(&only_b, [false, true, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        // Release Guide on slot 1 -> releases on pad B.
        tracker.sync(&only_b, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });

        assert_eq!(events, vec![("B", true), ("B", false)]);
    }

    #[test]
    fn disconnect_while_held_prunes_and_recovers_on_reconnect() {
        let mut tracker = GuideTracker::default();
        let pads = [("pad-a", "A")];
        let empty: [(&str, &str); 0] = [];
        let mut events = Vec::new();

        tracker.sync(&pads, [true, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&empty, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.clear();
        tracker.sync(&pads, [true, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });

        assert_eq!(events, vec![("A", true), ("A", true)]);
    }

    #[test]
    fn overlapping_slots_on_same_target_stay_balanced() {
        let mut tracker = GuideTracker::default();
        let pads = [("pad-a", "A")];
        let mut events = Vec::new();

        tracker.sync(&pads, [true, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [true, true, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [false, true, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });
        tracker.sync(&pads, [false, false, false, false], |ctrl, down| {
            events.push((*ctrl, down));
        });

        assert_eq!(events, vec![("A", true), ("A", false)]);
    }

    #[test]
    fn guide_bitmask_matches_xinput_get_state_ex() {
        assert_eq!(XINPUT_GAMEPAD_GUIDE, 0x0400);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn state_ex_layout_covers_xinput_1_3_and_1_4() {
        assert!(std::mem::size_of::<ffi::XInputStateEx>() >= 20);
    }
}
