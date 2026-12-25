//! Deterministic capacitive trackpad processors for the Steam Controller's
//! left and right dual touchpads.
//!
//! Supports direct relative Mouse, Trackball with exponential velocity decay
//! and haptic tick detents, Joystick Move / Camera, Scroll Wheel, and
//! 4-way / 8-way D-Pad (touch or click activation).

use serde::{Deserialize, Serialize};

use crate::protocol::{HapticPad, HapticPulse};

/// Operating mode of a Steam Controller capacitive touchpad.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackpadMode {
    /// Emulated trackball with flick momentum and exponential decay.
    #[default]
    Trackball,
    /// Direct relative mouse delta without spin inertia.
    Mouse,
    /// Virtual analog stick for movement (left stick output).
    JoystickMove,
    /// Virtual analog stick for camera control (right stick output).
    JoystickCamera,
    /// Vertical/circular scroll wheel with haptic detents.
    ScrollWheel,
    /// 4-way directional pad.
    DPad4,
    /// 8-way directional pad allowing diagonals.
    DPad8,
    /// Pad ignored by the software mapper.
    Disabled,
}

impl TrackpadMode {
    pub const ALL: [Self; 8] = [
        Self::Trackball,
        Self::Mouse,
        Self::JoystickMove,
        Self::JoystickCamera,
        Self::ScrollWheel,
        Self::DPad4,
        Self::DPad8,
        Self::Disabled,
    ];
}

/// Tuning parameters for one Steam Controller touchpad.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackpadConfig {
    pub mode: TrackpadMode,
    /// Pointer / stick sensitivity multiplier (`0.2..=4.0`, default `1.0`).
    pub sensitivity: f32,
    /// Trackball friction factor (`0.05..=1.0`; higher stops faster).
    pub trackball_friction: f32,
    /// Emit subtle voice-coil haptic ticks during trackball/scroll motion.
    pub haptics_enabled: bool,
    /// Require physical pad click for D-Pad modes (`false` = touch activates).
    pub dpad_requires_click: bool,
    /// Normalized inner deadzone radius (`0.0..=0.5`).
    pub deadzone: f32,
    /// Invert vertical axis output.
    pub invert_y: bool,
}

impl Default for TrackpadConfig {
    fn default() -> Self {
        Self {
            mode: TrackpadMode::Trackball,
            sensitivity: 1.0,
            trackball_friction: 0.25,
            haptics_enabled: true,
            dpad_requires_click: false,
            deadzone: 0.15,
            invert_y: false,
        }
    }
}

/// Output produced by one tick of [`TrackpadProcessor`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrackpadOutput {
    /// Relative mouse delta `(dx, dy)` in sub-pixel units.
    pub mouse_delta: (f32, f32),
    /// Relative scroll ticks `(vertical, horizontal)`.
    pub scroll: (i32, i32),
    /// Normalized analog stick output `(x, y)` in `-1.0..=1.0` (`+y` is down for Linux/Xbox).
    pub stick: Option<(f32, f32)>,
    /// D-Pad digital directions `(up, down, left, right)`.
    pub dpad: (bool, bool, bool, bool),
    /// Optional haptic tick to transmit to the controller.
    pub haptic: Option<HapticPulse>,
}

/// Stateful, pure-math trackpad processor.
#[derive(Debug, Clone)]
pub struct TrackpadProcessor {
    pad: HapticPad,
    was_touched: bool,
    last_pos: (i16, i16),
    /// Current trackball angular velocity in pointer units per second.
    velocity: (f32, f32),
    /// Distance accumulator for haptic tick emission.
    haptic_accum: f32,
    /// Sub-step accumulator for scroll detents.
    scroll_accum: f32,
}

impl TrackpadProcessor {
    /// Units of pointer travel per haptic tick pulse.
    const HAPTIC_TICK_STEP: f32 = 18.0;
    /// Minimum trackball speed below which spin settles cleanly to zero.
    const TRACKBALL_STOP_SPEED: f32 = 4.0;
    /// Scale turning raw `i16` pad deltas into sensible cursor pixels at sensitivity 1.0.
    const MOUSE_SCALE: f32 = 1.0 / 280.0;

    pub fn new(pad: HapticPad) -> Self {
        Self {
            pad,
            was_touched: false,
            last_pos: (0, 0),
            velocity: (0.0, 0.0),
            haptic_accum: 0.0,
            scroll_accum: 0.0,
        }
    }

    /// Clear velocity and touch state (called on mode switches or overlay grab).
    pub fn reset(&mut self) {
        self.was_touched = false;
        self.last_pos = (0, 0);
        self.velocity = (0.0, 0.0);
        self.haptic_accum = 0.0;
        self.scroll_accum = 0.0;
    }

    /// Current trackball velocity `(vx, vy)` for telemetry and tests.
    pub fn velocity(&self) -> (f32, f32) {
        self.velocity
    }

    /// Whether the trackball still has active spin momentum.
    pub fn is_spinning(&self) -> bool {
        let speed = (self.velocity.0 * self.velocity.0 + self.velocity.1 * self.velocity.1).sqrt();
        speed >= Self::TRACKBALL_STOP_SPEED
    }

    /// Advance the processor by `dt_secs` with current touch state and raw `i16`
    /// pad position (`+y` is up in hardware reports).
    pub fn update(
        &mut self,
        touched: bool,
        clicked: bool,
        pos: (i16, i16),
        cfg: &TrackpadConfig,
        dt_secs: f32,
    ) -> TrackpadOutput {
        let dt = dt_secs.clamp(0.0005, 0.1);
        match cfg.mode {
            TrackpadMode::Disabled => {
                self.reset();
                TrackpadOutput::default()
            }
            TrackpadMode::Mouse => self.update_mouse(touched, pos, cfg, dt, false),
            TrackpadMode::Trackball => self.update_mouse(touched, pos, cfg, dt, true),
            TrackpadMode::JoystickMove | TrackpadMode::JoystickCamera => {
                self.velocity = (0.0, 0.0);
                self.was_touched = touched;
                self.last_pos = pos;
                let stick = if touched {
                    Some(self.compute_joystick(pos, cfg))
                } else {
                    Some((0.0, 0.0))
                };
                TrackpadOutput {
                    stick,
                    ..TrackpadOutput::default()
                }
            }
            TrackpadMode::ScrollWheel => self.update_scroll(touched, pos, cfg),
            TrackpadMode::DPad4 => self.update_dpad(touched, clicked, pos, cfg, false),
            TrackpadMode::DPad8 => self.update_dpad(touched, clicked, pos, cfg, true),
        }
    }

    fn update_mouse(
        &mut self,
        touched: bool,
        pos: (i16, i16),
        cfg: &TrackpadConfig,
        dt: f32,
        trackball: bool,
    ) -> TrackpadOutput {
        let mut out = TrackpadOutput::default();
        let sens = cfg.sensitivity.clamp(0.1, 5.0);
        let y_sign = if cfg.invert_y { 1.0 } else { -1.0 };

        if touched {
            if self.was_touched {
                let raw_dx = f32::from(pos.0) - f32::from(self.last_pos.0);
                let raw_dy = f32::from(pos.1) - f32::from(self.last_pos.1);
                let dx = raw_dx * Self::MOUSE_SCALE * sens;
                let dy = raw_dy * Self::MOUSE_SCALE * sens * y_sign;
                out.mouse_delta = (dx, dy);

                if trackball {
                    let inst_vx = dx / dt;
                    let inst_vy = dy / dt;
                    // Exponential low-pass filter on finger velocity for clean flick release.
                    self.velocity.0 = self.velocity.0 * 0.45 + inst_vx * 0.55;
                    self.velocity.1 = self.velocity.1 * 0.45 + inst_vy * 0.55;
                } else {
                    self.velocity = (0.0, 0.0);
                }

                let dist = (dx * dx + dy * dy).sqrt();
                out.haptic = self.accumulate_haptic(dist, cfg.haptics_enabled);
            } else {
                // Finger landed: brake any coasting trackball immediately.
                self.velocity = (0.0, 0.0);
            }
            self.last_pos = pos;
            self.was_touched = true;
            return out;
        }

        self.was_touched = false;
        if !trackball {
            self.velocity = (0.0, 0.0);
            return out;
        }

        let speed = (self.velocity.0 * self.velocity.0 + self.velocity.1 * self.velocity.1).sqrt();
        if speed < Self::TRACKBALL_STOP_SPEED {
            self.velocity = (0.0, 0.0);
            return out;
        }

        let dx = self.velocity.0 * dt;
        let dy = self.velocity.1 * dt;
        out.mouse_delta = (dx, dy);

        // Exponential velocity decay driven by configured friction (`0.05..=1.0`).
        let friction = cfg.trackball_friction.clamp(0.05, 1.0);
        let decay = (-friction * 10.0 * dt).exp();
        self.velocity.0 *= decay;
        self.velocity.1 *= decay;

        let dist = (dx * dx + dy * dy).sqrt();
        out.haptic = self.accumulate_haptic(dist, cfg.haptics_enabled);
        out
    }

    fn compute_joystick(&self, pos: (i16, i16), cfg: &TrackpadConfig) -> (f32, f32) {
        let nx = (f32::from(pos.0) / 32_767.0).clamp(-1.0, 1.0);
        let raw_ny = (f32::from(pos.1) / 32_767.0).clamp(-1.0, 1.0);
        // Hardware +Y is up; virtual Xbox stick +Y is down unless inverted.
        let ny = if cfg.invert_y { raw_ny } else { -raw_ny };
        let mag = (nx * nx + ny * ny).sqrt();
        let dz = cfg.deadzone.clamp(0.0, 0.5);
        if mag <= dz {
            return (0.0, 0.0);
        }
        let scaled = (((mag - dz) / (1.0 - dz)) * cfg.sensitivity.clamp(0.2, 3.0)).clamp(0.0, 1.0);
        let factor = scaled / mag;
        (
            (nx * factor).clamp(-1.0, 1.0),
            (ny * factor).clamp(-1.0, 1.0),
        )
    }

    fn update_scroll(
        &mut self,
        touched: bool,
        pos: (i16, i16),
        cfg: &TrackpadConfig,
    ) -> TrackpadOutput {
        let mut out = TrackpadOutput::default();
        self.velocity = (0.0, 0.0);
        if !touched {
            self.was_touched = false;
            self.scroll_accum = 0.0;
            return out;
        }
        if self.was_touched {
            let dy = (f32::from(pos.1) - f32::from(self.last_pos.1)) / 4_096.0
                * cfg.sensitivity.clamp(0.2, 4.0);
            let signed = if cfg.invert_y { -dy } else { dy };
            self.scroll_accum += signed;
            let ticks = self.scroll_accum.trunc() as i32;
            if ticks != 0 {
                self.scroll_accum -= ticks as f32;
                out.scroll = (ticks, 0);
                if cfg.haptics_enabled {
                    out.haptic = Some(HapticPulse::tick(self.pad));
                }
            }
        }
        self.last_pos = pos;
        self.was_touched = true;
        out
    }

    fn update_dpad(
        &mut self,
        touched: bool,
        clicked: bool,
        pos: (i16, i16),
        cfg: &TrackpadConfig,
        allow_diagonals: bool,
    ) -> TrackpadOutput {
        self.velocity = (0.0, 0.0);
        self.was_touched = touched;
        self.last_pos = pos;
        let active = if cfg.dpad_requires_click {
            clicked
        } else {
            touched
        };
        if !active {
            return TrackpadOutput::default();
        }
        let nx = f32::from(pos.0) / 32_767.0;
        let ny = f32::from(pos.1) / 32_767.0;
        let mag = (nx * nx + ny * ny).sqrt();
        if mag < cfg.deadzone.clamp(0.05, 0.5) {
            return TrackpadOutput::default();
        }
        let dpad = if allow_diagonals {
            let thresh = 0.3827; // sin(22.5 deg)
            let ux = nx / mag;
            let uy = ny / mag;
            (uy > thresh, uy < -thresh, ux < -thresh, ux > thresh)
        } else if nx.abs() >= ny.abs() {
            (false, false, nx < 0.0, nx > 0.0)
        } else {
            (ny > 0.0, ny < 0.0, false, false)
        };
        TrackpadOutput {
            dpad,
            ..TrackpadOutput::default()
        }
    }

    fn accumulate_haptic(&mut self, dist: f32, enabled: bool) -> Option<HapticPulse> {
        if !enabled {
            self.haptic_accum = 0.0;
            return None;
        }
        self.haptic_accum += dist;
        if self.haptic_accum >= Self::HAPTIC_TICK_STEP {
            self.haptic_accum %= Self::HAPTIC_TICK_STEP;
            Some(HapticPulse::tick(self.pad))
        } else {
            None
        }
    }
}
