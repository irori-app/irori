//! Debounced analog/digital trigger latch for `EventType::ButtonChanged`.

use super::{TRIGGER_PRESS, TRIGGER_RELEASE};

/// Debounced trigger state driven exclusively by `EventType::ButtonChanged`.
///
/// Tracks the `Code` (raw u32) that latched the trigger and locks onto an
/// analog axis code once seen, so controllers emitting both a digital button
/// (`BTN_TL2`) and an analog axis (`ABS_Z`) for the same trigger cannot
/// release/re-press each other mid-pull.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct TriggerLatch {
    pressed: bool,
    held_code: Option<u32>,
    analog_code: Option<u32>,
}

impl TriggerLatch {
    pub(super) fn update(&mut self, value: f32, code: u32) -> Option<bool> {
        let is_fractional = value > 0.0 && value < 1.0;
        if is_fractional && self.analog_code.is_none() {
            self.analog_code = Some(code);
        }
        if let Some(analog) = self.analog_code
            && code != analog
        {
            if self.pressed && self.held_code == Some(code) && value < TRIGGER_RELEASE {
                self.pressed = false;
                self.held_code = None;
                return Some(false);
            }
            return None;
        }
        if !self.pressed && value >= TRIGGER_PRESS {
            self.pressed = true;
            self.held_code = Some(code);
            Some(true)
        } else if self.pressed && value < TRIGGER_RELEASE {
            if self.held_code.is_some_and(|c| c != code) {
                return None;
            }
            self.pressed = false;
            self.held_code = None;
            Some(false)
        } else {
            None
        }
    }
}
