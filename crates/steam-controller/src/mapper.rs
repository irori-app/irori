//! End-to-end pure Steam Controller input mapper.
//!
//! Combines raw [`SteamControllerState`], left/right [`TrackpadProcessor`]s,
//! [`GyroProcessor`], rear grip [`PaddleBinding`]s, and desktop/game chord
//! detection (`Steam + RightPadClick`) into a single [`MappedOutput`] frame
//! consumed by platform output backends (`/dev/uinput`, `SendInput`,
//! `CGEventPost`, and `DsuServer`).

use crate::gyro::{GyroOutput, GyroProcessor};
use crate::profile::{PaddleBinding, SteamControllerProfile};
use crate::protocol::{HapticPad, HapticPulse};
use crate::state::{Buttons, ImuReading, SteamControllerState};
use crate::trackpad::{TrackpadMode, TrackpadProcessor};

/// Logical virtual mouse button emitted by trackpads or rear paddles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Accumulated relative pointer and wheel deltas for one frame.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MouseDelta {
    pub dx: i32,
    pub dy: i32,
    pub wheel_y: i32,
    pub wheel_x: i32,
    pub left: bool,
    pub right: bool,
    pub middle: bool,
}

impl MouseDelta {
    pub fn has_motion_or_scroll(self) -> bool {
        self.dx != 0 || self.dy != 0 || self.wheel_y != 0 || self.wheel_x != 0
    }
}

/// Normalized Xbox 360 virtual gamepad state synthesized from a Steam Controller.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct VirtualPadState {
    pub south: bool,
    pub east: bool,
    pub west: bool,
    pub north: bool,
    pub left_shoulder: bool,
    pub right_shoulder: bool,
    pub select: bool,
    pub start: bool,
    pub guide: bool,
    pub left_stick_click: bool,
    pub right_stick_click: bool,
    pub dpad_up: bool,
    pub dpad_down: bool,
    pub dpad_left: bool,
    pub dpad_right: bool,
    /// `-32768..=32767` (`+y` is down, matching Linux `xpad` / Xbox 360).
    pub left_stick: (i16, i16),
    /// `-32768..=32767` (`+y` is down, matching Linux `xpad` / Xbox 360).
    pub right_stick: (i16, i16),
    /// `0..=255`.
    pub left_trigger: u8,
    /// `0..=255`.
    pub right_trigger: u8,
}

/// Stack-allocated batch of up to two trackpad haptic pulses (left + right pad),
/// avoiding heap allocations in the 125-500 Hz input mapping loop.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HapticBatch {
    pulses: [Option<HapticPulse>; 2],
    len: u8,
}

impl HapticBatch {
    pub fn push(&mut self, pulse: HapticPulse) {
        let idx = usize::from(self.len);
        if let Some(slot) = self.pulses.get_mut(idx) {
            *slot = Some(pulse);
            self.len += 1;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    pub fn iter(&self) -> std::iter::Flatten<std::slice::Iter<'_, Option<HapticPulse>>> {
        self.pulses
            .get(..self.len())
            .unwrap_or(&[])
            .iter()
            .flatten()
    }
}

impl<'a> IntoIterator for &'a HapticBatch {
    type Item = &'a HapticPulse;
    type IntoIter = std::iter::Flatten<std::slice::Iter<'a, Option<HapticPulse>>>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

/// Output produced by one tick of [`SteamControllerMapper`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MappedOutput {
    pub pad: VirtualPadState,
    pub mouse: MouseDelta,
    pub haptics: HapticBatch,
    pub dsu_imu: Option<ImuReading>,
    /// True on the rising edge of `Steam + RightPadClick` chord to toggle
    /// desktop / lizard mode while a game is running.
    pub desktop_toggle_chord: bool,
}

/// Stateful pure-Rust Steam Controller mapper.
#[derive(Debug, Clone)]
pub struct SteamControllerMapper {
    left_pad: TrackpadProcessor,
    right_pad: TrackpadProcessor,
    gyro: GyroProcessor,
    frac_mouse_x: f32,
    frac_mouse_y: f32,
    prev_toggle_chord: bool,
}

impl Default for SteamControllerMapper {
    fn default() -> Self {
        Self::new()
    }
}

impl SteamControllerMapper {
    pub fn new() -> Self {
        Self {
            left_pad: TrackpadProcessor::new(HapticPad::Left),
            right_pad: TrackpadProcessor::new(HapticPad::Right),
            gyro: GyroProcessor::default(),
            frac_mouse_x: 0.0,
            frac_mouse_y: 0.0,
            prev_toggle_chord: false,
        }
    }

    /// Reset all trackball velocities, sub-pixel accumulators, and gyro smoothing.
    pub fn reset(&mut self) {
        self.left_pad.reset();
        self.right_pad.reset();
        self.gyro.reset();
        self.frac_mouse_x = 0.0;
        self.frac_mouse_y = 0.0;
        self.prev_toggle_chord = false;
    }

    /// Whether either trackpad is currently coasting with trackball momentum.
    pub fn has_active_inertia(&self) -> bool {
        self.left_pad.is_spinning() || self.right_pad.is_spinning()
    }

    /// Map a decoded [`SteamControllerState`] through `profile` for a tick of
    /// `dt_secs` seconds.
    pub fn update(
        &mut self,
        state: &SteamControllerState,
        profile: &SteamControllerProfile,
        dt_secs: f32,
        dsu_subscribed: bool,
    ) -> MappedOutput {
        let mut out = MappedOutput::default();
        let b = state.buttons;

        // Detect `Steam + RightPadClick` chord on rising edge to switch between
        // Game Mode and Desktop/Lizard Mode (essential on restricted Wayland compositors).
        let toggle_chord_now = b.contains(Buttons::STEAM) && b.contains(Buttons::RIGHT_PAD_CLICK);
        out.desktop_toggle_chord = toggle_chord_now && !self.prev_toggle_chord;
        self.prev_toggle_chord = toggle_chord_now;

        let mode_shift = (b.contains(Buttons::LEFT_GRIP)
            && profile.left_grip == PaddleBinding::ModeShift)
            || (b.contains(Buttons::RIGHT_GRIP) && profile.right_grip == PaddleBinding::ModeShift);

        let mut right_cfg = profile.right_pad;
        if mode_shift {
            right_cfg.sensitivity *= 0.45;
        }

        let left_out = self.left_pad.update(
            b.left_pad_touched(),
            b.contains(Buttons::LEFT_PAD_CLICK),
            state.left_pad,
            &profile.left_pad,
            dt_secs,
        );
        let right_out = self.right_pad.update(
            b.right_pad_touched(),
            b.contains(Buttons::RIGHT_PAD_CLICK),
            state.right_pad,
            &right_cfg,
            dt_secs,
        );
        let gyro_out: GyroOutput = self
            .gyro
            .update(state, &profile.gyro, dt_secs, dsu_subscribed);

        if let Some(h) = left_out.haptic {
            out.haptics.push(h);
        }
        if let Some(h) = right_out.haptic {
            out.haptics.push(h);
        }
        out.dsu_imu = gyro_out.dsu_sample;

        // Base digital buttons
        out.pad.south = b.contains(Buttons::A);
        out.pad.east = b.contains(Buttons::B);
        out.pad.west = b.contains(Buttons::X);
        out.pad.north = b.contains(Buttons::Y);
        out.pad.left_shoulder = b.contains(Buttons::LEFT_BUMPER);
        out.pad.right_shoulder = b.contains(Buttons::RIGHT_BUMPER);
        out.pad.select = b.contains(Buttons::BACK);
        out.pad.start = b.contains(Buttons::START);
        out.pad.guide = b.contains(Buttons::STEAM) && !toggle_chord_now;
        out.pad.left_stick_click = b.stick_clicked();
        out.pad.right_stick_click = b.contains(Buttons::RIGHT_PAD_CLICK)
            && !matches!(
                right_cfg.mode,
                TrackpadMode::Mouse | TrackpadMode::Trackball
            )
            && !toggle_chord_now;

        // Dual-stage triggers: full click guarantees 255 even if analog ADC lags slightly.
        out.pad.left_trigger = if b.contains(Buttons::LEFT_TRIGGER_CLICK) {
            255
        } else {
            state.left_trigger
        };
        out.pad.right_trigger = if b.contains(Buttons::RIGHT_TRIGGER_CLICK) {
            255
        } else {
            state.right_trigger
        };

        // Physical thumbstick (+Y up -> invert to Xbox +Y down).
        let phys_lx = state.stick.0;
        let phys_ly = invert_i16(state.stick.1);
        out.pad.left_stick = (phys_lx, phys_ly);

        // Trackpad D-pad and stick contributions
        let (lu, ld, ll, lr) = left_out.dpad;
        let (ru, rd, rl, rr) = right_out.dpad;
        out.pad.dpad_up = lu || ru;
        out.pad.dpad_down = ld || rd;
        out.pad.dpad_left = ll || rl;
        out.pad.dpad_right = lr || rr;

        if profile.left_pad.mode == TrackpadMode::JoystickMove
            && let Some((sx, sy)) = left_out.stick
            && (sx != 0.0 || sy != 0.0)
        {
            out.pad.left_stick = (norm_to_i16(sx), norm_to_i16(sy));
        }
        let mut rx = 0.0f32;
        let mut ry = 0.0f32;
        if matches!(
            right_cfg.mode,
            TrackpadMode::JoystickCamera | TrackpadMode::JoystickMove
        ) && let Some((sx, sy)) = right_out.stick
        {
            rx += sx;
            ry += sy;
        }
        rx = (rx + gyro_out.right_stick_delta.0).clamp(-1.0, 1.0);
        ry = (ry + gyro_out.right_stick_delta.1).clamp(-1.0, 1.0);
        out.pad.right_stick = (norm_to_i16(rx), norm_to_i16(ry));

        // Relative mouse + wheel aggregation with sub-pixel remainder preservation.
        self.frac_mouse_x +=
            left_out.mouse_delta.0 + right_out.mouse_delta.0 + gyro_out.mouse_delta.0;
        self.frac_mouse_y +=
            left_out.mouse_delta.1 + right_out.mouse_delta.1 + gyro_out.mouse_delta.1;
        let dx = self.frac_mouse_x.trunc() as i32;
        let dy = self.frac_mouse_y.trunc() as i32;
        self.frac_mouse_x -= dx as f32;
        self.frac_mouse_y -= dy as f32;
        out.mouse.dx = dx;
        out.mouse.dy = dy;
        out.mouse.wheel_y = left_out.scroll.0 + right_out.scroll.0;
        out.mouse.wheel_x = left_out.scroll.1 + right_out.scroll.1;

        if profile.right_pad_click_is_mouse_left
            && matches!(
                right_cfg.mode,
                TrackpadMode::Mouse | TrackpadMode::Trackball
            )
            && b.contains(Buttons::RIGHT_PAD_CLICK)
            && !toggle_chord_now
        {
            out.mouse.left = true;
        }
        if profile.left_pad_click_is_mouse_right
            && matches!(
                profile.left_pad.mode,
                TrackpadMode::ScrollWheel | TrackpadMode::Mouse | TrackpadMode::Trackball
            )
            && b.contains(Buttons::LEFT_PAD_CLICK)
        {
            out.mouse.right = true;
        }

        // Rear grip paddles
        if b.contains(Buttons::LEFT_GRIP) {
            apply_paddle(profile.left_grip, &mut out.pad, &mut out.mouse);
        }
        if b.contains(Buttons::RIGHT_GRIP) {
            apply_paddle(profile.right_grip, &mut out.pad, &mut out.mouse);
        }

        out
    }
}

fn invert_i16(v: i16) -> i16 {
    if v == i16::MIN { i16::MAX } else { -v }
}

fn norm_to_i16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32_767.0).round() as i16
}

fn apply_paddle(binding: PaddleBinding, pad: &mut VirtualPadState, mouse: &mut MouseDelta) {
    match binding {
        PaddleBinding::None | PaddleBinding::ModeShift => {}
        PaddleBinding::South => pad.south = true,
        PaddleBinding::East => pad.east = true,
        PaddleBinding::West => pad.west = true,
        PaddleBinding::North => pad.north = true,
        PaddleBinding::LeftShoulder => pad.left_shoulder = true,
        PaddleBinding::RightShoulder => pad.right_shoulder = true,
        PaddleBinding::LeftStickClick => pad.left_stick_click = true,
        PaddleBinding::RightStickClick => pad.right_stick_click = true,
        PaddleBinding::MouseLeft => mouse.left = true,
        PaddleBinding::MouseRight => mouse.right = true,
        PaddleBinding::MouseMiddle => mouse.middle = true,
    }
}
