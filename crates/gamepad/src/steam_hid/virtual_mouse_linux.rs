//! Virtual Xbox 360 gamepad and virtual mouse event synthesizer for the native
//! Steam Controller driver, plus Linux `/dev/uinput` emitter.
//!
//! Kept in its own module so `crates/gamepad/src/uinput_linux/kernel.rs` stays
//! below the 800-line file ceiling while sharing identical Xbox 360 event codes.

use irori_steam_controller::{MappedOutput, MouseDelta, VirtualPadState};

use crate::uinput_linux::{
    ABS_HAT0X, ABS_HAT0Y, ABS_RX, ABS_RY, ABS_RZ, ABS_X, ABS_Y, ABS_Z, BTN_EAST, BTN_MODE,
    BTN_NORTH, BTN_SELECT, BTN_SOUTH, BTN_START, BTN_THUMBL, BTN_THUMBR, BTN_TL, BTN_TR, BTN_WEST,
    EV_ABS, EV_KEY, VirtualEvent,
};

/// Linux `EV_REL` event type and relative mouse axis/button codes.
pub const EV_REL: u16 = 0x02;
pub const REL_X: u16 = 0x00;
pub const REL_Y: u16 = 0x01;
pub const REL_HWHEEL: u16 = 0x06;
pub const REL_WHEEL: u16 = 0x08;
pub const BTN_LEFT: u16 = 0x110;
pub const BTN_RIGHT: u16 = 0x111;
pub const BTN_MIDDLE: u16 = 0x112;

/// Device names advertised via `/dev/uinput` (both contain `"Irori Virtual"` so
/// `is_ignored_device` prevents `gilrs` from double-counting them in UI loops).
pub const VIRTUAL_SC_PAD_NAME: &str = "Irori Virtual Steam Controller Pad";
pub const VIRTUAL_SC_MOUSE_NAME: &str = "Irori Virtual Steam Controller Mouse";

/// Stateful diff engine turning [`MappedOutput`] frames into minimal Linux
/// `uinput` event batches for virtual gamepad and virtual mouse devices.
#[derive(Debug, Clone, Default)]
pub struct VirtualOutputDiff {
    prev_pad: VirtualPadState,
    prev_mouse_buttons: (bool, bool, bool),
}

impl VirtualOutputDiff {
    /// Produce minimal changed Xbox 360 gamepad events for `next`.
    pub fn diff_pad(&mut self, next: VirtualPadState) -> Vec<VirtualEvent> {
        let mut out = Vec::new();
        let p = self.prev_pad;

        let keys = [
            (BTN_SOUTH, p.south, next.south),
            (BTN_EAST, p.east, next.east),
            // Linux xpad maps X (West) to BTN_NORTH and Y (North) to BTN_WEST.
            (BTN_NORTH, p.west, next.west),
            (BTN_WEST, p.north, next.north),
            (BTN_TL, p.left_shoulder, next.left_shoulder),
            (BTN_TR, p.right_shoulder, next.right_shoulder),
            (BTN_SELECT, p.select, next.select),
            (BTN_START, p.start, next.start),
            (BTN_MODE, p.guide, next.guide),
            (BTN_THUMBL, p.left_stick_click, next.left_stick_click),
            (BTN_THUMBR, p.right_stick_click, next.right_stick_click),
        ];
        for (code, old, cur) in keys {
            if old != cur {
                out.push(VirtualEvent::new(EV_KEY, code, i32::from(cur)));
            }
        }

        let old_hx = i32::from(p.dpad_right) - i32::from(p.dpad_left);
        let new_hx = i32::from(next.dpad_right) - i32::from(next.dpad_left);
        let old_hy = i32::from(p.dpad_down) - i32::from(p.dpad_up);
        let new_hy = i32::from(next.dpad_down) - i32::from(next.dpad_up);

        let axes = [
            (
                ABS_X,
                i32::from(p.left_stick.0),
                i32::from(next.left_stick.0),
            ),
            (
                ABS_Y,
                i32::from(p.left_stick.1),
                i32::from(next.left_stick.1),
            ),
            (
                ABS_RX,
                i32::from(p.right_stick.0),
                i32::from(next.right_stick.0),
            ),
            (
                ABS_RY,
                i32::from(p.right_stick.1),
                i32::from(next.right_stick.1),
            ),
            (
                ABS_Z,
                i32::from(p.left_trigger),
                i32::from(next.left_trigger),
            ),
            (
                ABS_RZ,
                i32::from(p.right_trigger),
                i32::from(next.right_trigger),
            ),
            (ABS_HAT0X, old_hx, new_hx),
            (ABS_HAT0Y, old_hy, new_hy),
        ];
        for (code, old, cur) in axes {
            if old != cur {
                out.push(VirtualEvent::new(EV_ABS, code, cur));
            }
        }

        self.prev_pad = next;
        if !out.is_empty() {
            out.push(VirtualEvent::syn());
        }
        out
    }

    /// Produce minimal relative mouse motion, scroll, and button events.
    pub fn diff_mouse(&mut self, mouse: MouseDelta) -> Vec<VirtualEvent> {
        let mut out = Vec::new();
        if mouse.dx != 0 {
            out.push(VirtualEvent::new(EV_REL, REL_X, mouse.dx));
        }
        if mouse.dy != 0 {
            out.push(VirtualEvent::new(EV_REL, REL_Y, mouse.dy));
        }
        if mouse.wheel_y != 0 {
            out.push(VirtualEvent::new(EV_REL, REL_WHEEL, mouse.wheel_y));
        }
        if mouse.wheel_x != 0 {
            out.push(VirtualEvent::new(EV_REL, REL_HWHEEL, mouse.wheel_x));
        }
        let (pl, pr, pm) = self.prev_mouse_buttons;
        for (code, old, cur) in [
            (BTN_LEFT, pl, mouse.left),
            (BTN_RIGHT, pr, mouse.right),
            (BTN_MIDDLE, pm, mouse.middle),
        ] {
            if old != cur {
                out.push(VirtualEvent::new(EV_KEY, code, i32::from(cur)));
            }
        }
        self.prev_mouse_buttons = (mouse.left, mouse.right, mouse.middle);
        if !out.is_empty() {
            out.push(VirtualEvent::syn());
        }
        out
    }

    /// Emit release/zero events for every held virtual gamepad and mouse input.
    pub fn neutralize_all(&mut self) -> (Vec<VirtualEvent>, Vec<VirtualEvent>) {
        let pad = self.diff_pad(VirtualPadState::default());
        let mouse = self.diff_mouse(MouseDelta::default());
        (pad, mouse)
    }

    /// Convenience helper producing both virtual pad and mouse event slices.
    pub fn diff_mapped(&mut self, mapped: &MappedOutput) -> (Vec<VirtualEvent>, Vec<VirtualEvent>) {
        (self.diff_pad(mapped.pad), self.diff_mouse(mapped.mouse))
    }
}

#[cfg(target_os = "linux")]
pub(super) use linux_uinput::SteamVirtualOutputs;

#[cfg(target_os = "linux")]
mod linux_uinput {
    #![expect(
        unsafe_code,
        reason = "Linux /dev/uinput ioctl setup, event writes, and UI_DEV_DESTROY FFI"
    )]

    use std::ffi::CString;
    use std::os::fd::{AsRawFd as _, FromRawFd as _, OwnedFd};

    use irori_steam_controller::MappedOutput;

    use super::{
        BTN_LEFT, BTN_MIDDLE, BTN_RIGHT, EV_REL, REL_HWHEEL, REL_WHEEL, REL_X, REL_Y,
        VIRTUAL_SC_MOUSE_NAME, VIRTUAL_SC_PAD_NAME, VirtualOutputDiff,
    };
    use crate::uinput_linux::{
        ABS_HAT0X, ABS_HAT0Y, ABS_RX, ABS_RY, ABS_RZ, ABS_X, ABS_Y, ABS_Z, BTN_EAST, BTN_MODE,
        BTN_NORTH, BTN_SELECT, BTN_SOUTH, BTN_START, BTN_THUMBL, BTN_THUMBR, BTN_TL, BTN_TR,
        BTN_WEST, EV_ABS, EV_KEY, UINPUT_DEVICE_PATH, VirtualEvent,
    };

    const BUS_USB: u16 = 0x03;
    const XBOX360_VENDOR: u16 = 0x045e;
    const XBOX360_PRODUCT: u16 = 0x028e;
    const XBOX360_VERSION: u16 = 0x0110;
    const VALVE_VENDOR: u16 = 0x28de;
    const VIRTUAL_MOUSE_PRODUCT: u16 = 0x11f0;
    const UINPUT_MAX_NAME_SIZE: usize = 80;

    const UI_DEV_CREATE: u64 = 0x5501;
    const UI_DEV_DESTROY: u64 = 0x5502;
    const UI_DEV_SETUP: u64 = 0x405c_5503;
    const UI_ABS_SETUP: u64 = 0x401c_5504;
    const UI_SET_EVBIT: u64 = 0x4004_5564;
    const UI_SET_KEYBIT: u64 = 0x4004_5565;
    const UI_SET_RELBIT: u64 = 0x4004_5566;
    const UI_SET_ABSBIT: u64 = 0x4004_5567;

    const XBOX360_KEYS: [u16; 11] = [
        BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START, BTN_MODE,
        BTN_THUMBL, BTN_THUMBR,
    ];

    const XBOX360_AXES: [(u16, i32, i32, i32, i32); 8] = [
        (ABS_X, -32768, 32767, 16, 128),
        (ABS_Y, -32768, 32767, 16, 128),
        (ABS_RX, -32768, 32767, 16, 128),
        (ABS_RY, -32768, 32767, 16, 128),
        (ABS_Z, 0, 255, 0, 0),
        (ABS_RZ, 0, 255, 0, 0),
        (ABS_HAT0X, -1, 1, 0, 0),
        (ABS_HAT0Y, -1, 1, 0, 0),
    ];

    #[repr(C)]
    struct UinputSetup {
        id: libc::input_id,
        name: [u8; UINPUT_MAX_NAME_SIZE],
        ff_effects_max: u32,
    }

    #[repr(C)]
    struct UinputAbsSetup {
        code: u16,
        _pad: u16,
        absinfo: libc::input_absinfo,
    }

    fn open_uinput() -> std::io::Result<OwnedFd> {
        let c_path = CString::new(UINPUT_DEVICE_PATH)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "bad path"))?;
        // SAFETY: `c_path` is a valid NUL-terminated path and flags are plain constants.
        let raw = unsafe {
            libc::open(
                c_path.as_ptr(),
                libc::O_WRONLY | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `raw` is a freshly opened descriptor owned uniquely here.
        Ok(unsafe { OwnedFd::from_raw_fd(raw) })
    }

    fn ioctl_u32(fd: &OwnedFd, req: u64, val: u16) -> std::io::Result<()> {
        // SAFETY: `fd` is an open `/dev/uinput` descriptor and `val` is passed by value.
        if unsafe { libc::ioctl(fd.as_raw_fd(), req as _, libc::c_int::from(val)) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn setup_device(
        fd: &OwnedFd,
        vendor: u16,
        product: u16,
        version: u16,
        name: &str,
    ) -> std::io::Result<()> {
        let mut setup = UinputSetup {
            id: libc::input_id {
                bustype: BUS_USB,
                vendor,
                product,
                version,
            },
            name: [0u8; UINPUT_MAX_NAME_SIZE],
            ff_effects_max: 0,
        };
        let bytes = name.as_bytes();
        let len = bytes.len().min(UINPUT_MAX_NAME_SIZE - 1);
        setup.name[..len].copy_from_slice(&bytes[..len]);
        // SAFETY: `setup` is a valid initialized `UinputSetup` struct alive for the ioctl.
        if unsafe {
            libc::ioctl(
                fd.as_raw_fd(),
                UI_DEV_SETUP as _,
                &setup as *const UinputSetup,
            )
        } < 0
        {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: device capabilities and setup struct were configured above.
        if unsafe { libc::ioctl(fd.as_raw_fd(), UI_DEV_CREATE as _) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn write_events(fd: &OwnedFd, events: &[VirtualEvent]) {
        if events.is_empty() {
            return;
        }
        let mut buf: Vec<libc::input_event> = Vec::with_capacity(events.len());
        for ev in events {
            // SAFETY: `libc::input_event` is plain integers.
            let mut raw: libc::input_event = unsafe { std::mem::zeroed() };
            raw.type_ = ev.kind;
            raw.code = ev.code;
            raw.value = ev.value;
            buf.push(raw);
        }
        let byte_len = std::mem::size_of_val(buf.as_slice());
        // SAFETY: `buf` is a contiguous initialized array of `byte_len` bytes.
        let written = unsafe { libc::write(fd.as_raw_fd(), buf.as_ptr().cast(), byte_len) };
        if written < 0 {
            tracing::debug!(
                "writing steam controller uinput events: {}",
                std::io::Error::last_os_error()
            );
        }
    }

    struct UinputNode {
        fd: OwnedFd,
    }

    impl Drop for UinputNode {
        fn drop(&mut self) {
            // SAFETY: `self.fd` is a created uinput node being torn down on Drop.
            unsafe {
                libc::ioctl(self.fd.as_raw_fd(), UI_DEV_DESTROY as _);
            }
        }
    }

    /// Pair of on-demand Linux `/dev/uinput` virtual Xbox 360 gamepad and
    /// virtual mouse nodes driven by the Steam Controller HID worker.
    pub(in super::super) struct SteamVirtualOutputs {
        pad: Option<UinputNode>,
        mouse: Option<UinputNode>,
        diff: VirtualOutputDiff,
    }

    impl SteamVirtualOutputs {
        pub(in super::super) fn new() -> Self {
            Self {
                pad: None,
                mouse: None,
                diff: VirtualOutputDiff::default(),
            }
        }

        pub(in super::super) fn ensure_pad(&mut self) {
            if self.pad.is_some() {
                return;
            }
            match create_xbox_pad() {
                Ok(node) => self.pad = Some(node),
                Err(err) => {
                    tracing::warn!("creating virtual Steam Controller Xbox pad: {err}");
                }
            }
        }

        pub(in super::super) fn ensure_mouse(&mut self) {
            if self.mouse.is_some() {
                return;
            }
            match create_virtual_mouse() {
                Ok(node) => self.mouse = Some(node),
                Err(err) => {
                    tracing::warn!("creating virtual Steam Controller mouse: {err}");
                }
            }
        }

        pub(in super::super) fn emit_game_output(&mut self, mapped: &MappedOutput) {
            self.ensure_pad();
            if mapped.mouse.has_motion_or_scroll()
                || mapped.mouse.left
                || mapped.mouse.right
                || mapped.mouse.middle
            {
                self.ensure_mouse();
            }
            let (pad_ev, mouse_ev) = self.diff.diff_mapped(mapped);
            if let Some(pad) = &self.pad {
                write_events(&pad.fd, &pad_ev);
            }
            if let Some(mouse) = &self.mouse {
                write_events(&mouse.fd, &mouse_ev);
            }
        }

        pub(in super::super) fn emit_desktop_mouse(&mut self, mapped: &MappedOutput) {
            self.ensure_mouse();
            let mouse_ev = self.diff.diff_mouse(mapped.mouse);
            if let Some(mouse) = &self.mouse {
                write_events(&mouse.fd, &mouse_ev);
            }
        }

        pub(in super::super) fn neutralize(&mut self) {
            let (pad_ev, mouse_ev) = self.diff.neutralize_all();
            if let Some(pad) = &self.pad {
                write_events(&pad.fd, &pad_ev);
            }
            if let Some(mouse) = &self.mouse {
                write_events(&mouse.fd, &mouse_ev);
            }
        }

        pub(in super::super) fn destroy_pad(&mut self) {
            self.neutralize();
            self.pad = None;
        }
    }

    fn create_xbox_pad() -> std::io::Result<UinputNode> {
        let fd = open_uinput()?;
        ioctl_u32(&fd, UI_SET_EVBIT, EV_KEY)?;
        ioctl_u32(&fd, UI_SET_EVBIT, EV_ABS)?;
        for key in XBOX360_KEYS {
            ioctl_u32(&fd, UI_SET_KEYBIT, key)?;
        }
        for (axis, min, max, fuzz, flat) in XBOX360_AXES {
            ioctl_u32(&fd, UI_SET_ABSBIT, axis)?;
            let setup = UinputAbsSetup {
                code: axis,
                _pad: 0,
                absinfo: libc::input_absinfo {
                    value: 0,
                    minimum: min,
                    maximum: max,
                    fuzz,
                    flat,
                    resolution: 0,
                },
            };
            // SAFETY: `setup` is a valid `UinputAbsSetup` struct alive during the ioctl.
            if unsafe {
                libc::ioctl(
                    fd.as_raw_fd(),
                    UI_ABS_SETUP as _,
                    &setup as *const UinputAbsSetup,
                )
            } < 0
            {
                return Err(std::io::Error::last_os_error());
            }
        }
        setup_device(
            &fd,
            XBOX360_VENDOR,
            XBOX360_PRODUCT,
            XBOX360_VERSION,
            VIRTUAL_SC_PAD_NAME,
        )?;
        Ok(UinputNode { fd })
    }

    fn create_virtual_mouse() -> std::io::Result<UinputNode> {
        let fd = open_uinput()?;
        ioctl_u32(&fd, UI_SET_EVBIT, EV_KEY)?;
        ioctl_u32(&fd, UI_SET_EVBIT, EV_REL)?;
        for key in [BTN_LEFT, BTN_RIGHT, BTN_MIDDLE] {
            ioctl_u32(&fd, UI_SET_KEYBIT, key)?;
        }
        for axis in [REL_X, REL_Y, REL_WHEEL, REL_HWHEEL] {
            ioctl_u32(&fd, UI_SET_RELBIT, axis)?;
        }
        setup_device(
            &fd,
            VALVE_VENDOR,
            VIRTUAL_MOUSE_PRODUCT,
            0x0100,
            VIRTUAL_SC_MOUSE_NAME,
        )?;
        Ok(UinputNode { fd })
    }
}
