//! Native Linux `/dev/uinput` Xbox 360 virtual controller and `udev` diagnostics.
//!
//! Creates an on-demand virtual Xbox 360 controller (`BUS_USB`, VID `0x045e`,
//! PID `0x028e`, 11 buttons + D-pad + 2 analog sticks + 2 analog triggers) for
//! the lifetime of a launched game when opt-in `virtual_xbox_pad` is enabled.
//!
//! Coordinates single-owner `EVIOCGRAB` through [`crate::InGameInputRouter`]:
//! - While gameplay is active, physical `evdev` events are remapped with the
//!   game's active button profile and emitted on `/dev/uinput`.
//! - When the in-game overlay or `LiveOsk` acquires an [`crate::InputLease`],
//!   held buttons and deflected axes on the virtual pad are immediately
//!   neutralized and input diverts cleanly to the overlay channel (zero
//!   `EBUSY`, zero double-input).
//! - Blocks in `libc::poll` when idle (0% idle CPU) and destroys the virtual
//!   device via `UI_DEV_DESTROY` and closes all file descriptors on [`Drop`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use crate::grab::InGameInputRouter;
use crate::input::{ControllerKind, PadButton};

/// Default Linux `uinput` character device path.
pub const UINPUT_DEVICE_PATH: &str = "/dev/uinput";

/// Linux `EV_SYN` / `EV_KEY` / `EV_ABS` event types and Xbox 360 codes.
pub const EV_SYN: u16 = 0x00;
pub const EV_KEY: u16 = 0x01;
pub const EV_ABS: u16 = 0x03;
pub const SYN_REPORT: u16 = 0x00;

pub const ABS_X: u16 = 0x00;
pub const ABS_Y: u16 = 0x01;
pub const ABS_Z: u16 = 0x02;
pub const ABS_RX: u16 = 0x03;
pub const ABS_RY: u16 = 0x04;
pub const ABS_RZ: u16 = 0x05;
pub const ABS_HAT0X: u16 = 0x10;
pub const ABS_HAT0Y: u16 = 0x11;

pub const BTN_SOUTH: u16 = 0x130;
pub const BTN_EAST: u16 = 0x131;
pub const BTN_NORTH: u16 = 0x133;
pub const BTN_WEST: u16 = 0x134;
pub const BTN_TL: u16 = 0x136;
pub const BTN_TR: u16 = 0x137;
pub const BTN_TL2: u16 = 0x138;
pub const BTN_TR2: u16 = 0x139;
pub const BTN_SELECT: u16 = 0x13a;
pub const BTN_START: u16 = 0x13b;
pub const BTN_MODE: u16 = 0x13c;
pub const BTN_THUMBL: u16 = 0x13d;
pub const BTN_THUMBR: u16 = 0x13e;
pub const BTN_DPAD_UP: u16 = 0x220;
pub const BTN_DPAD_DOWN: u16 = 0x221;
pub const BTN_DPAD_LEFT: u16 = 0x222;
pub const BTN_DPAD_RIGHT: u16 = 0x223;

/// Accessibility status of Linux `/dev/uinput` for creating virtual controllers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UinputStatus {
    /// `/dev/uinput` exists and is writable by the current user.
    Available,
    /// `/dev/uinput` device node does not exist (`uinput` kernel module absent).
    MissingDevice,
    /// `/dev/uinput` exists but the current user lacks write permissions.
    PermissionDenied { path: String, hint: String },
    /// Non-Linux host where `/dev/uinput` does not apply.
    Unsupported,
}

impl UinputStatus {
    /// Whether virtual Xbox 360 controller creation is ready on this host.
    pub fn is_available(&self) -> bool {
        matches!(self, Self::Available)
    }
}

/// Pure classifier for `/dev/uinput` probe outcomes, shared by runtime checks
/// and cross-platform unit tests.
pub fn classify_uinput_probe(
    path: &str,
    exists: bool,
    error_kind: Option<std::io::ErrorKind>,
) -> UinputStatus {
    if !exists {
        return UinputStatus::MissingDevice;
    }
    match error_kind {
        None => UinputStatus::Available,
        Some(std::io::ErrorKind::NotFound) => UinputStatus::MissingDevice,
        Some(std::io::ErrorKind::PermissionDenied) => UinputStatus::PermissionDenied {
            path: path.to_owned(),
            hint: "Install steam-devices or game-devices-udev, or add your user to the input group (then log out and back in).".to_owned(),
        },
        Some(_) => UinputStatus::PermissionDenied {
            path: path.to_owned(),
            hint: "Check udev rules for /dev/uinput (steam-devices or game-devices-udev) and ensure the uinput kernel module is loaded.".to_owned(),
        },
    }
}

/// Probe whether `/dev/uinput` is present and writable by the current user.
#[cfg(target_os = "linux")]
pub fn check_uinput_access() -> UinputStatus {
    kernel::check_uinput_access()
}

/// Probe whether `/dev/uinput` is present and writable (unsupported outside Linux).
#[cfg(not(target_os = "linux"))]
pub fn check_uinput_access() -> UinputStatus {
    UinputStatus::Unsupported
}

/// A single kernel input event to emit on the virtual Xbox 360 device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VirtualEvent {
    pub kind: u16,
    pub code: u16,
    pub value: i32,
}

impl VirtualEvent {
    pub const fn new(kind: u16, code: u16, value: i32) -> Self {
        Self { kind, code, value }
    }

    pub const fn syn() -> Self {
        Self::new(EV_SYN, SYN_REPORT, 0)
    }
}

/// Parse a string-keyed physical-to-logical remap map (`"south" -> "east"`)
/// into [`PadButton`] pairs, ignoring unknown ids.
pub fn parse_button_remap(raw: &BTreeMap<String, String>) -> HashMap<PadButton, PadButton> {
    let mut out = HashMap::new();
    for (phys_id, logical_id) in raw {
        if let (Some(phys), Some(logical)) = (
            PadButton::from_any_id(phys_id),
            PadButton::from_any_id(logical_id),
        ) {
            out.insert(phys, logical);
        }
    }
    out
}

/// Fallback physical `EV_KEY` code to [`PadButton`] mapping when a device has
/// no explicit per-device `gilrs` table (used in tests and unmapped pads).
fn fallback_raw_button(code: u16, kind: ControllerKind) -> Option<PadButton> {
    let xbox_raw = matches!(kind, ControllerKind::Xbox | ControllerKind::Generic);
    Some(match code {
        BTN_SOUTH => PadButton::South,
        BTN_EAST => PadButton::East,
        BTN_NORTH => {
            if xbox_raw {
                PadButton::West
            } else {
                PadButton::North
            }
        }
        BTN_WEST => {
            if xbox_raw {
                PadButton::North
            } else {
                PadButton::West
            }
        }
        BTN_TL => PadButton::LeftShoulder,
        BTN_TR => PadButton::RightShoulder,
        BTN_TL2 => PadButton::LeftTrigger,
        BTN_TR2 => PadButton::RightTrigger,
        BTN_THUMBL => PadButton::LeftStickClick,
        BTN_THUMBR => PadButton::RightStickClick,
        BTN_SELECT => PadButton::Select,
        BTN_START => PadButton::Start,
        BTN_MODE => PadButton::Guide,
        BTN_DPAD_UP => PadButton::DPadUp,
        BTN_DPAD_DOWN => PadButton::DPadDown,
        BTN_DPAD_LEFT => PadButton::DPadLeft,
        BTN_DPAD_RIGHT => PadButton::DPadRight,
        _ => return None,
    })
}

/// Target Xbox 360 Linux `xpad` output code for a logical [`PadButton`].
enum XboxTarget {
    Key(u16),
    Trigger(u16),
    Hat { axis: u16, dir: i32 },
}

fn xbox360_target(button: PadButton) -> XboxTarget {
    match button {
        PadButton::South => XboxTarget::Key(BTN_SOUTH),
        PadButton::East => XboxTarget::Key(BTN_EAST),
        // Linux xpad reports X (West) as BTN_NORTH (0x133 / BTN_X) and Y (North) as BTN_WEST (0x134 / BTN_Y).
        PadButton::West => XboxTarget::Key(BTN_NORTH),
        PadButton::North => XboxTarget::Key(BTN_WEST),
        PadButton::LeftShoulder => XboxTarget::Key(BTN_TL),
        PadButton::RightShoulder => XboxTarget::Key(BTN_TR),
        PadButton::LeftTrigger => XboxTarget::Trigger(ABS_Z),
        PadButton::RightTrigger => XboxTarget::Trigger(ABS_RZ),
        PadButton::LeftStickClick => XboxTarget::Key(BTN_THUMBL),
        PadButton::RightStickClick => XboxTarget::Key(BTN_THUMBR),
        PadButton::Select => XboxTarget::Key(BTN_SELECT),
        PadButton::Start => XboxTarget::Key(BTN_START),
        PadButton::Guide => XboxTarget::Key(BTN_MODE),
        PadButton::DPadUp => XboxTarget::Hat {
            axis: ABS_HAT0Y,
            dir: -1,
        },
        PadButton::DPadDown => XboxTarget::Hat {
            axis: ABS_HAT0Y,
            dir: 1,
        },
        PadButton::DPadLeft => XboxTarget::Hat {
            axis: ABS_HAT0X,
            dir: -1,
        },
        PadButton::DPadRight => XboxTarget::Hat {
            axis: ABS_HAT0X,
            dir: 1,
        },
    }
}

fn scale_stick(value: i32, (min, max): (i32, i32)) -> i32 {
    let span = i64::from(max) - i64::from(min);
    if span <= 0 {
        return 0;
    }
    let clamped = i64::from(value).clamp(i64::from(min), i64::from(max));
    let scaled = ((clamped - i64::from(min)) * 65535) / span - 32768;
    scaled.clamp(-32768, 32767) as i32
}

fn scale_trigger(value: i32, (min, max): (i32, i32)) -> i32 {
    let span = i64::from(max) - i64::from(min);
    if span <= 0 {
        return 0;
    }
    let clamped = i64::from(value).clamp(i64::from(min), i64::from(max));
    let scaled = ((clamped - i64::from(min)) * 255) / span;
    scaled.clamp(0, 255) as i32
}

/// Pure physical-to-Xbox-360 event translator tracking live virtual button and
/// axis state so overlay transitions can neutralize every held input cleanly.
#[derive(Debug, Clone)]
pub struct VirtualPadMapper {
    kind: ControllerKind,
    raw_key_map: HashMap<u16, PadButton>,
    remap: HashMap<PadButton, PadButton>,
    axis_ranges: HashMap<u16, (i32, i32)>,
    held_keys: BTreeSet<u16>,
    active_axes: BTreeMap<u16, i32>,
    hat_x_neg: bool,
    hat_x_pos: bool,
    hat_y_neg: bool,
    hat_y_pos: bool,
    prev_hat: (i32, i32),
    dirty: bool,
}

impl VirtualPadMapper {
    pub fn new(
        kind: ControllerKind,
        raw_key_map: HashMap<u16, PadButton>,
        remap: HashMap<PadButton, PadButton>,
    ) -> Self {
        Self {
            kind,
            raw_key_map,
            remap,
            axis_ranges: HashMap::new(),
            held_keys: BTreeSet::new(),
            active_axes: BTreeMap::new(),
            hat_x_neg: false,
            hat_x_pos: false,
            hat_y_neg: false,
            hat_y_pos: false,
            prev_hat: (0, 0),
            dirty: false,
        }
    }

    /// Record the hardware `(min, max)` range for a physical absolute axis.
    pub fn set_axis_range(&mut self, axis: u16, min: i32, max: i32) {
        if max > min {
            self.axis_ranges.insert(axis, (min, max));
        }
    }

    /// Resolve a physical `EV_KEY` code to its logical [`PadButton`] after the
    /// active game remap profile is applied.
    pub fn resolve_logical_button(&self, code: u16) -> Option<PadButton> {
        let physical = if !self.raw_key_map.is_empty() {
            self.raw_key_map.get(&code).copied()
        } else {
            fallback_raw_button(code, self.kind)
        }?;
        Some(self.remap.get(&physical).copied().unwrap_or(physical))
    }

    /// Translate one raw physical `evdev` event into Xbox 360 virtual events.
    pub fn map_event(&mut self, kind: u16, code: u16, value: i32) -> Vec<VirtualEvent> {
        match kind {
            EV_KEY => self.map_key(code, value),
            EV_ABS => self.map_abs(code, value),
            EV_SYN if code == SYN_REPORT && self.dirty => {
                self.dirty = false;
                vec![VirtualEvent::syn()]
            }
            _ => Vec::new(),
        }
    }

    /// Emit release/zero events for every held virtual button and deflected
    /// axis followed by `SYN_REPORT` when the overlay opens.
    pub fn neutralize_events(&mut self) -> Vec<VirtualEvent> {
        let mut out = Vec::new();
        for code in std::mem::take(&mut self.held_keys) {
            out.push(VirtualEvent::new(EV_KEY, code, 0));
        }
        for (axis, _) in std::mem::take(&mut self.active_axes) {
            out.push(VirtualEvent::new(EV_ABS, axis, 0));
        }
        self.hat_x_neg = false;
        self.hat_x_pos = false;
        self.hat_y_neg = false;
        self.hat_y_pos = false;
        self.prev_hat = (0, 0);
        self.dirty = false;
        if !out.is_empty() {
            out.push(VirtualEvent::syn());
        }
        out
    }

    /// Release specific physical buttons (after remap resolution) on the virtual
    /// pad if currently held, followed by `SYN_REPORT`. Used when an overlay
    /// chord (`Select + Start`) consumes a combo mid-press.
    pub fn release_physical_buttons(&mut self, buttons: &[PadButton]) -> Vec<VirtualEvent> {
        let mut out = Vec::new();
        for &phys in buttons {
            let logical = self.remap.get(&phys).copied().unwrap_or(phys);
            out.extend(self.emit_logical_button(logical, false));
        }
        if !out.is_empty() {
            self.dirty = false;
            out.push(VirtualEvent::syn());
        }
        out
    }

    fn emit_logical_button(&mut self, logical: PadButton, pressed: bool) -> Vec<VirtualEvent> {
        match xbox360_target(logical) {
            XboxTarget::Key(out_code) => {
                let changed = if pressed {
                    self.held_keys.insert(out_code)
                } else {
                    self.held_keys.remove(&out_code)
                };
                if changed {
                    self.dirty = true;
                    vec![VirtualEvent::new(EV_KEY, out_code, i32::from(pressed))]
                } else {
                    Vec::new()
                }
            }
            XboxTarget::Trigger(axis) => {
                let val = if pressed { 255 } else { 0 };
                self.record_axis(axis, val)
            }
            XboxTarget::Hat { axis, dir } => {
                match (axis, dir) {
                    (ABS_HAT0X, -1) => self.hat_x_neg = pressed,
                    (ABS_HAT0X, 1) => self.hat_x_pos = pressed,
                    (ABS_HAT0Y, -1) => self.hat_y_neg = pressed,
                    (ABS_HAT0Y, 1) => self.hat_y_pos = pressed,
                    _ => {}
                }
                let val = if axis == ABS_HAT0X {
                    i32::from(self.hat_x_pos) - i32::from(self.hat_x_neg)
                } else {
                    i32::from(self.hat_y_pos) - i32::from(self.hat_y_neg)
                };
                self.record_axis(axis, val)
            }
        }
    }

    fn record_axis(&mut self, axis: u16, value: i32) -> Vec<VirtualEvent> {
        if value == 0 {
            self.active_axes.remove(&axis);
        } else {
            self.active_axes.insert(axis, value);
        }
        self.dirty = true;
        vec![VirtualEvent::new(EV_ABS, axis, value)]
    }

    fn map_key(&mut self, code: u16, value: i32) -> Vec<VirtualEvent> {
        if value != 0 && value != 1 {
            return Vec::new();
        }
        let Some(physical) = (if !self.raw_key_map.is_empty() {
            self.raw_key_map.get(&code).copied()
        } else {
            fallback_raw_button(code, self.kind)
        }) else {
            return Vec::new();
        };
        // Avoid double-firing digital trigger keys when an analog trigger axis exists
        // and the trigger itself was not remapped to a non-trigger button.
        let logical = self.remap.get(&physical).copied().unwrap_or(physical);
        if (physical == PadButton::LeftTrigger
            && logical == PadButton::LeftTrigger
            && self.axis_ranges.contains_key(&ABS_Z))
            || (physical == PadButton::RightTrigger
                && logical == PadButton::RightTrigger
                && self.axis_ranges.contains_key(&ABS_RZ))
        {
            return Vec::new();
        }
        self.emit_logical_button(logical, value == 1)
    }

    fn map_abs(&mut self, code: u16, value: i32) -> Vec<VirtualEvent> {
        match code {
            ABS_X | ABS_Y | ABS_RX | ABS_RY => {
                let range = self
                    .axis_ranges
                    .get(&code)
                    .copied()
                    .unwrap_or((-32768, 32767));
                self.record_axis(code, scale_stick(value, range))
            }
            ABS_Z | ABS_RZ => {
                let range = self.axis_ranges.get(&code).copied().unwrap_or((0, 255));
                let scaled = scale_trigger(value, range);
                let physical = if code == ABS_Z {
                    PadButton::LeftTrigger
                } else {
                    PadButton::RightTrigger
                };
                let logical = self.remap.get(&physical).copied().unwrap_or(physical);
                match xbox360_target(logical) {
                    XboxTarget::Trigger(axis) => self.record_axis(axis, scaled),
                    _ => self.emit_logical_button(logical, scaled >= 128),
                }
            }
            ABS_HAT0X | ABS_HAT0Y => self.map_hat(code, value.signum()),
            _ => Vec::new(),
        }
    }

    fn map_hat(&mut self, axis: u16, new_val: i32) -> Vec<VirtualEvent> {
        let (old_val, neg_btn, pos_btn) = if axis == ABS_HAT0X {
            let old = self.prev_hat.0;
            self.prev_hat.0 = new_val;
            (old, PadButton::DPadLeft, PadButton::DPadRight)
        } else {
            let old = self.prev_hat.1;
            self.prev_hat.1 = new_val;
            (old, PadButton::DPadUp, PadButton::DPadDown)
        };
        if old_val == new_val {
            return Vec::new();
        }
        let mut out = Vec::new();
        if old_val < 0 {
            let logical = self.remap.get(&neg_btn).copied().unwrap_or(neg_btn);
            out.extend(self.emit_logical_button(logical, false));
        } else if old_val > 0 {
            let logical = self.remap.get(&pos_btn).copied().unwrap_or(pos_btn);
            out.extend(self.emit_logical_button(logical, false));
        }
        if new_val < 0 {
            let logical = self.remap.get(&neg_btn).copied().unwrap_or(neg_btn);
            out.extend(self.emit_logical_button(logical, true));
        } else if new_val > 0 {
            let logical = self.remap.get(&pos_btn).copied().unwrap_or(pos_btn);
            out.extend(self.emit_logical_button(logical, true));
        }
        out
    }
}

/// Active Linux `/dev/uinput` virtual Xbox 360 pad session tied to one running
/// game. Dropping stops the thread, releases `EVIOCGRAB`, destroys the virtual
/// device via `UI_DEV_DESTROY`, and unregisters from [`InGameInputRouter`].
pub struct VirtualXboxPadSession {
    #[cfg(target_os = "linux")]
    stop: Option<std::os::fd::OwnedFd>,
    #[cfg(target_os = "linux")]
    thread: Option<std::thread::JoinHandle<()>>,
    #[cfg(target_os = "linux")]
    router: Arc<InGameInputRouter>,
    #[cfg(target_os = "linux")]
    owner: Arc<dyn crate::grab::ExternalGrabOwner>,
}

impl VirtualXboxPadSession {
    /// Start a virtual Xbox 360 session using the process-wide
    /// [`InGameInputRouter`] if gamepad support has been installed.
    pub fn start_from_global_router(
        remaps: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Option<Self> {
        let router = crate::input_router()?;
        Self::start_with_router(router, remaps)
    }

    /// Start a virtual Xbox 360 session coordinated with `router` and `remaps`
    /// (keyed by controller `profile_key`). Returns `None` outside Linux, when
    /// no physical controllers are connected, or if `/dev/uinput` cannot open.
    #[cfg(target_os = "linux")]
    pub fn start_with_router(
        router: Arc<InGameInputRouter>,
        remaps: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Option<Self> {
        kernel::start_session(router, remaps)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn start_with_router(
        _router: Arc<InGameInputRouter>,
        _remaps: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Option<Self> {
        None
    }
}

impl Drop for VirtualXboxPadSession {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        {
            drop(self.stop.take());
            if let Some(handle) = self.thread.take()
                && handle.join().is_err()
            {
                tracing::warn!("virtual Xbox 360 pad thread panicked during shutdown");
            }
            self.router.unregister_external_owner_if(&self.owner);
        }
    }
}

#[cfg(target_os = "linux")]
mod kernel;
#[cfg(target_os = "linux")]
pub(crate) use kernel::{Hotplug, Target};

#[cfg(test)]
mod tests;
