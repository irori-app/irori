//! Raw Linux input events of a controller Irori holds from the game (see
//! `grab.rs`), turned into the same inputs gilrs would give. While a device
//! is grabbed gilrs sees nothing of it, so Irori reads its events itself.
//!
//! The kernel's gamepad codes name buttons by position (`BTN_SOUTH` is the
//! bottom face button on every family), as gilrs does, so the button map
//! (`bindings`) applies unchanged. Only what the overlay needs is read: the bottom and
//! right face buttons, the shoulders, Guide, the D-pad (as buttons or as a
//! hat) and the left stick. Pure logic, tested without hardware.

use std::collections::{BTreeSet, HashMap};

use super::input::{AxisChange, ControllerKind, GamepadInput, PadButton, StickAxis};

pub(crate) const EV_KEY: u16 = 0x01;
pub(crate) const EV_ABS: u16 = 0x03;

pub(crate) const ABS_X: u16 = 0x00;
pub(crate) const ABS_Y: u16 = 0x01;
pub(crate) const ABS_Z: u16 = 0x02;
pub(crate) const ABS_RZ: u16 = 0x05;
pub(crate) const ABS_HAT0X: u16 = 0x10;
pub(crate) const ABS_HAT0Y: u16 = 0x11;

const TRIGGER_PRESS: f32 = 0.5;
const TRIGGER_RELEASE: f32 = 0.25;

const BTN_SOUTH: u16 = 0x130;
const BTN_EAST: u16 = 0x131;
const BTN_NORTH: u16 = 0x133;
const BTN_WEST: u16 = 0x134;
const BTN_TL: u16 = 0x136;
const BTN_TR: u16 = 0x137;
const BTN_TL2: u16 = 0x138;
const BTN_TR2: u16 = 0x139;
const BTN_SELECT: u16 = 0x13a;
const BTN_START: u16 = 0x13b;
const BTN_MODE: u16 = 0x13c;
const BTN_DPAD_UP: u16 = 0x220;
const BTN_DPAD_DOWN: u16 = 0x221;
const BTN_DPAD_LEFT: u16 = 0x222;
const BTN_DPAD_RIGHT: u16 = 0x223;

/// The button a key code is, of those the overlay and grabbed Big Picture read.
/// On raw Linux `evdev` (bypassing SDL/gilrs), Xbox-family pads report their
/// left button (`X`) as `BTN_NORTH` (`0x133` / `BTN_X`) and top button (`Y`)
/// as `BTN_WEST` (`0x134` / `BTN_Y`).
fn button(code: u16, kind: ControllerKind) -> Option<PadButton> {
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

/// A change of one input: pressed (`true`) or released.
pub(crate) type Transition = (GamepadInput, bool);

/// One grabbed controller's state.
#[derive(Debug, Clone)]
pub(crate) struct RawPad {
    kind: ControllerKind,
    /// Exact per-device `evdev` keycode -> [`PadButton`] map exported by `gilrs`.
    /// When empty (unit tests or unmapped pads), falls back to [`button`].
    key_map: HashMap<u16, PadButton>,
    /// The left stick's range on each axis, from the device.
    x_range: Option<(i32, i32)>,
    y_range: Option<(i32, i32)>,
    /// Analog trigger ranges (`ABS_Z` = LT/L2, `ABS_RZ` = RT/R2).
    lt_range: Option<(i32, i32)>,
    rt_range: Option<(i32, i32)>,
    stick_x: StickAxis,
    stick_y: StickAxis,
    stick_held: [bool; 2],
    trigger_held: [bool; 2],
    hat: (i32, i32),
    keys: BTreeSet<u16>,
}

impl RawPad {
    #[cfg(test)]
    pub(crate) fn new(kind: ControllerKind) -> Self {
        Self::with_key_map(kind, HashMap::new())
    }

    pub(crate) fn with_key_map(kind: ControllerKind, key_map: HashMap<u16, PadButton>) -> Self {
        Self {
            kind,
            key_map,
            x_range: None,
            y_range: None,
            lt_range: None,
            rt_range: None,
            stick_x: StickAxis::default(),
            stick_y: StickAxis::default(),
            stick_held: [false; 2],
            trigger_held: [false; 2],
            hat: (0, 0),
            keys: BTreeSet::new(),
        }
    }

    /// Resolve a raw Linux `EV_KEY` code to a logical [`PadButton`], preferring
    /// the exact per-device `gilrs` SDL mapping when present.
    pub(crate) fn resolve_button(&self, code: u16) -> Option<PadButton> {
        if !self.key_map.is_empty() {
            self.key_map.get(&code).copied()
        } else {
            button(code, self.kind)
        }
    }

    /// Give the left stick's range on `axis` (`ABS_X` or `ABS_Y`).
    pub(crate) fn set_range(&mut self, axis: u16, min: i32, max: i32) {
        if max <= min {
            return;
        }
        match axis {
            ABS_X => self.x_range = Some((min, max)),
            ABS_Y => self.y_range = Some((min, max)),
            ABS_Z => self.lt_range = Some((min, max)),
            ABS_RZ => self.rt_range = Some((min, max)),
            _ => {}
        }
    }

    /// Whether anything is still pressed or deflected, so releasing the grab
    /// now would hand the game a release it never saw pressed.
    #[cfg(test)]
    pub(crate) fn any_held(&self) -> bool {
        !self.keys.is_empty()
            || self.hat != (0, 0)
            || self.stick_held.iter().any(|h| *h)
            || self.trigger_held.iter().any(|h| *h)
    }

    /// Abandon edges from a previous diversion, keeping calibration.
    #[cfg(target_os = "linux")]
    pub(crate) fn reset(&mut self) {
        self.keys.clear();
        self.hat = (0, 0);
        self.trigger_held = [false; 2];
        self.stick_held = [false; 2];
        self.stick_x = StickAxis::default();
        self.stick_y = StickAxis::default();
    }

    /// Feed one event; returns the inputs it presses and releases.
    pub(crate) fn event(&mut self, kind: u16, code: u16, value: i32) -> Vec<Transition> {
        match kind {
            EV_KEY => self.key(code, value),
            EV_ABS => self.abs(code, value),
            _ => Vec::new(),
        }
    }

    fn key(&mut self, code: u16, value: i32) -> Vec<Transition> {
        let Some(button) = self.resolve_button(code) else {
            return Vec::new();
        };
        // When the controller exposes an analog trigger axis (`ABS_Z` / `ABS_RZ`),
        // let `abs()` own that trigger exclusively so pads emitting both `BTN_TL2`
        // and `ABS_Z` (e.g. DualSense / DualShock 4) never fire twice per pull.
        if (button == PadButton::LeftTrigger && self.lt_range.is_some())
            || (button == PadButton::RightTrigger && self.rt_range.is_some())
        {
            return Vec::new();
        }
        let Some(input) = super::bindings::input(button, self.kind) else {
            return Vec::new();
        };
        match value {
            // 2 is the kernel's autorepeat; directions repeat on Irori's timing.
            0 => {
                if self.keys.remove(&code) {
                    vec![(input, false)]
                } else {
                    Vec::new()
                }
            }
            1 => {
                if self.keys.insert(code) {
                    vec![(input, true)]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    fn abs(&mut self, code: u16, value: i32) -> Vec<Transition> {
        match code {
            ABS_HAT0X => {
                let old = self.hat.0;
                self.hat.0 = value.signum();
                hat_change(old, self.hat.0, GamepadInput::Left, GamepadInput::Right)
            }
            ABS_HAT0Y => {
                let old = self.hat.1;
                self.hat.1 = value.signum();
                // The hat's negative Y is up.
                hat_change(old, self.hat.1, GamepadInput::Up, GamepadInput::Down)
            }
            ABS_X | ABS_Y => {
                let horizontal = code == ABS_X;
                let range = if horizontal {
                    self.x_range
                } else {
                    self.y_range
                };
                let Some(normalized) = range.map(|r| normalize(value, r)) else {
                    return Vec::new();
                };
                // The kernel's Y grows downwards, gilrs's upwards.
                let changes = if horizontal {
                    self.stick_x.update(normalized)
                } else {
                    self.stick_y.update(-normalized)
                };
                let slot = usize::from(!horizontal);
                changes
                    .into_iter()
                    .map(|change| {
                        let (positive, pressed) = match change {
                            AxisChange::Press(p) => (p, true),
                            AxisChange::Release(p) => (p, false),
                        };
                        self.stick_held[slot] = pressed;
                        let input = match (horizontal, positive) {
                            (true, true) => GamepadInput::Right,
                            (true, false) => GamepadInput::Left,
                            (false, true) => GamepadInput::Up,
                            (false, false) => GamepadInput::Down,
                        };
                        (input, pressed)
                    })
                    .collect()
            }
            ABS_Z | ABS_RZ => {
                let left = code == ABS_Z;
                let range = if left { self.lt_range } else { self.rt_range };
                let Some((min, max)) = range else {
                    return Vec::new();
                };
                let span = (i64::from(max) - i64::from(min)) as f32;
                if span <= 0.0 {
                    return Vec::new();
                }
                let frac = ((i64::from(value) - i64::from(min)) as f32 / span).clamp(0.0, 1.0);
                let slot = usize::from(!left);
                let button = if left {
                    PadButton::LeftTrigger
                } else {
                    PadButton::RightTrigger
                };
                let Some(input) = super::bindings::input(button, self.kind) else {
                    return Vec::new();
                };
                if !self.trigger_held[slot] && frac >= TRIGGER_PRESS {
                    self.trigger_held[slot] = true;
                    vec![(input, true)]
                } else if self.trigger_held[slot] && frac < TRIGGER_RELEASE {
                    self.trigger_held[slot] = false;
                    vec![(input, false)]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }
}

/// `value` in `range` as `-1.0..=1.0`.
fn normalize(value: i32, (min, max): (i32, i32)) -> f32 {
    let span = (i64::from(max) - i64::from(min)) as f32;
    let offset = (i64::from(value) - i64::from(min)) as f32;
    (offset / span * 2.0 - 1.0).clamp(-1.0, 1.0)
}

/// What a hat axis moving from `old` to `new` (-1, 0 or 1) presses and
/// releases.
fn hat_change(
    old: i32,
    new: i32,
    negative: GamepadInput,
    positive: GamepadInput,
) -> Vec<Transition> {
    let of = |v: i32| match v {
        -1 => Some(negative),
        1 => Some(positive),
        _ => None,
    };
    if old == new {
        return Vec::new();
    }
    of(old)
        .map(|i| (i, false))
        .into_iter()
        .chain(of(new).map(|i| (i, true)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use GamepadInput::*;

    #[test]
    fn buttons_map_by_position_like_gilrs() {
        let mut pad = RawPad::new(ControllerKind::Xbox);
        assert_eq!(pad.event(EV_KEY, BTN_SOUTH, 1), [(Confirm, true)]);
        assert!(pad.any_held());
        assert_eq!(pad.event(EV_KEY, BTN_SOUTH, 2), []);
        assert_eq!(pad.event(EV_KEY, BTN_SOUTH, 0), [(Confirm, false)]);
        assert!(!pad.any_held());
        assert_eq!(pad.event(EV_KEY, BTN_SOUTH, 0), [], "no double release");
        assert_eq!(pad.event(EV_KEY, BTN_TR, 1), [(NextPage, true)]);
        assert_eq!(pad.event(EV_KEY, BTN_MODE, 1), [(Guide, true)]);
        assert_eq!(
            pad.event(EV_KEY, 0x2c0, 1),
            [],
            "a button the overlay ignores"
        );

        let mut nintendo = RawPad::new(ControllerKind::Nintendo);
        assert_eq!(nintendo.event(EV_KEY, BTN_EAST, 1), [(Confirm, true)]);

        // Xbox raw evdev maps 0x133 (BTN_X) -> West (Alt) and 0x134 (BTN_Y) -> North (Search).
        let mut xbox = RawPad::new(ControllerKind::Xbox);
        assert_eq!(xbox.event(EV_KEY, BTN_NORTH, 1), [(Alt, true)]);
        assert_eq!(xbox.event(EV_KEY, BTN_WEST, 1), [(Search, true)]);
        let mut ps = RawPad::new(ControllerKind::PlayStation5);
        assert_eq!(ps.event(EV_KEY, BTN_NORTH, 1), [(Search, true)]);
        assert_eq!(ps.event(EV_KEY, BTN_WEST, 1), [(Alt, true)]);
    }

    #[test]
    fn per_device_key_map_fixes_bluetooth_hid_controllers() {
        // Xbox One S Bluetooth / GuliKit XW (045e:02e0) emits sequential HID codes
        // where 0x134 = LB, 0x135 = RB, 0x136 = Select, 0x137 = Start.
        let mut map = HashMap::new();
        map.insert(0x134, PadButton::LeftShoulder);
        map.insert(0x135, PadButton::RightShoulder);
        map.insert(0x136, PadButton::Select);
        map.insert(0x137, PadButton::Start);
        map.insert(0x133, PadButton::North);
        let mut pad = RawPad::with_key_map(ControllerKind::Xbox, map);
        assert_eq!(pad.resolve_button(0x134), Some(PadButton::LeftShoulder));
        assert_eq!(pad.resolve_button(0x136), Some(PadButton::Select));
        assert_eq!(pad.resolve_button(0x137), Some(PadButton::Start));
        assert_eq!(pad.event(EV_KEY, 0x134, 1), [(PrevPage, true)]);
        assert_eq!(pad.event(EV_KEY, 0x135, 1), [(NextPage, true)]);
        assert_eq!(pad.event(EV_KEY, 0x137, 1), [(Menu, true)]);
        assert_eq!(pad.event(EV_KEY, 0x133, 1), [(Search, true)]);
    }

    #[test]
    fn the_hat_presses_and_releases_directions() {
        let mut pad = RawPad::new(ControllerKind::PlayStation5);
        assert_eq!(pad.event(EV_ABS, ABS_HAT0Y, -1), [(Up, true)]);
        assert_eq!(pad.event(EV_ABS, ABS_HAT0Y, 1), [(Up, false), (Down, true)]);
        assert!(pad.any_held());
        assert_eq!(pad.event(EV_ABS, ABS_HAT0Y, 0), [(Down, false)]);
        assert_eq!(pad.event(EV_ABS, ABS_HAT0X, 1), [(Right, true)]);
        assert_eq!(pad.event(EV_ABS, ABS_HAT0X, 1), []);
        assert_eq!(pad.event(EV_ABS, ABS_HAT0X, 0), [(Right, false)]);
        assert!(!pad.any_held());
    }

    #[test]
    fn the_stick_needs_its_range_and_reads_y_upwards() {
        let mut pad = RawPad::new(ControllerKind::Xbox);
        assert_eq!(pad.event(EV_ABS, ABS_Y, -32768), [], "no range yet");
        pad.set_range(ABS_X, -32768, 32767);
        pad.set_range(ABS_Y, -32768, 32767);
        pad.set_range(ABS_HAT0X, 0, 0);
        assert_eq!(pad.event(EV_ABS, ABS_Y, -32768), [(Up, true)]);
        assert!(pad.any_held());
        assert_eq!(pad.event(EV_ABS, ABS_Y, -100), [(Up, false)]);
        assert!(!pad.any_held());
        // A stick reporting 0..255, centred at 128.
        pad.set_range(ABS_X, 0, 255);
        assert_eq!(pad.event(EV_ABS, ABS_X, 128), []);
        assert_eq!(pad.event(EV_ABS, ABS_X, 255), [(Right, true)]);
    }

    #[test]
    fn triggers_map_both_digital_buttons_and_analog_axes_with_hysteresis() {
        let mut pad = RawPad::new(ControllerKind::PlayStation5);
        assert_eq!(pad.event(EV_KEY, BTN_TL2, 1), [(PrevTrigger, true)]);
        assert_eq!(pad.event(EV_KEY, BTN_TL2, 0), [(PrevTrigger, false)]);
        assert_eq!(pad.event(EV_KEY, BTN_TR2, 1), [(NextTrigger, true)]);
        assert_eq!(pad.event(EV_KEY, BTN_TR2, 0), [(NextTrigger, false)]);

        pad.set_range(ABS_Z, 0, 255);
        pad.set_range(ABS_RZ, 0, 255);
        // Once analog ranges are present, digital BTN_TL2/BTN_TR2 are ignored so
        // DualSense/DualShock pads emitting both events do not double-fire.
        assert_eq!(pad.event(EV_KEY, BTN_TL2, 1), []);
        assert_eq!(pad.event(EV_ABS, ABS_Z, 50), []);
        assert_eq!(pad.event(EV_ABS, ABS_Z, 200), [(PrevTrigger, true)]);
        assert!(pad.any_held());
        // Still above release threshold (25%) -> stays held.
        assert_eq!(pad.event(EV_ABS, ABS_Z, 100), []);
        // Drops below release threshold -> releases.
        assert_eq!(pad.event(EV_ABS, ABS_Z, 20), [(PrevTrigger, false)]);
        assert_eq!(pad.event(EV_KEY, BTN_TL2, 0), []);
        assert!(!pad.any_held());
        assert_eq!(pad.event(EV_KEY, BTN_TR2, 1), []);
        assert_eq!(pad.event(EV_ABS, ABS_RZ, 255), [(NextTrigger, true)]);
        assert_eq!(pad.event(EV_ABS, ABS_RZ, 0), [(NextTrigger, false)]);
        assert_eq!(pad.event(EV_KEY, BTN_TR2, 0), []);
    }
}
