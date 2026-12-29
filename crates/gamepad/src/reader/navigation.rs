//! Desktop left stick. Resolve one cardinal direction per report and use the
//! existing repeat deadline. D-pad and Big Screen keep their configured timing.

use super::super::input::{AxisChange, STICK_PRESS, STICK_RELEASE};
use super::{Duration, GamepadId, GamepadInput, Instant, Ordering, Reader, Source};
use crate::CAPTURE_NONE;

#[derive(Default)]
pub(super) struct DesktopStick {
    x: f32,
    y: f32,
    active: Option<(GamepadInput, Instant)>,
    wait_for_center: bool,
}

impl DesktopStick {
    fn sample(&mut self, horizontal: bool, value: f32) {
        let axis = if horizontal { &mut self.x } else { &mut self.y };
        *axis = if value.is_finite() {
            value.clamp(-1., 1.)
        } else {
            0.
        };
    }

    fn cancel(&mut self) {
        let threshold = if self.active.is_some() || self.wait_for_center {
            STICK_RELEASE
        } else {
            STICK_PRESS
        };
        self.wait_for_center = self.x.abs().max(self.y.abs()) >= threshold;
        self.active = None;
    }

    fn direction(&self) -> Option<GamepadInput> {
        use GamepadInput::{Down, Left, Right, Up};
        // Keep the active axis through diagonal noise. A deliberate pivot or
        // release can change direction without a trip through the centre.
        let (x, y) = (self.x.abs(), self.y.abs());
        let previous = self.active.map(|(d, _)| d);
        let horizontal = match previous {
            Some(Left | Right) if x >= STICK_RELEASE && y < x + 0.14 => true,
            Some(Up | Down) if y >= STICK_RELEASE && x < y + 0.14 => false,
            _ => x > y,
        };
        let (value, positive, negative) = if horizontal {
            (self.x, Right, Left)
        } else {
            (self.y, Up, Down)
        };
        let direction = if value > 0. { positive } else { negative };
        let threshold = if previous == Some(direction) {
            STICK_RELEASE
        } else {
            STICK_PRESS
        };
        (value.abs() >= threshold).then_some(direction)
    }

    fn settle(&mut self, now: Instant) -> Option<(Option<GamepadInput>, Option<GamepadInput>)> {
        // A held stick may keep sending noisy samples while a window loses
        // and regains focus. Require a real release before starting over.
        if self.wait_for_center {
            self.cancel();
            return None;
        }
        let old = self.active.map(|(d, _)| d);
        let next = self.direction();
        if old == next {
            return None;
        }
        self.active = next.map(|d| (d, now));
        Some((old, next))
    }

    fn interval(&self, base: Duration, now: Instant) -> Duration {
        let Some((direction, start)) = self.active else {
            return base;
        };
        let force = match direction {
            GamepadInput::Left | GamepadInput::Right => self.x.abs(),
            _ => self.y.abs(),
        };
        // Light pressure allows precise steps. Only a sustained full tilt
        // accelerates. Do not make a deliberately fast user setting slower at full tilt.
        let strength = ((force - STICK_PRESS) / (1. - STICK_PRESS)).clamp(0., 1.);
        let ramp = (now.saturating_duration_since(start).as_secs_f32() / 0.9).min(1.);
        let factor = 1. + (1. - strength) * 1.5 - strength * ramp * 0.25;
        base.mul_f64(f64::from(factor))
            .max(base.min(Duration::from_millis(42)))
    }
}

impl Reader {
    pub(super) fn sync_navigation(&mut self) {
        let desktop = self.shared.desktop_navigation.load(Ordering::Relaxed)
            && !self.shared.big_picture.load(Ordering::Relaxed);
        let focus = self.shared.focus_changes.load(Ordering::Relaxed);
        let blocked =
            !self.enabled() || self.shared.capturing.load(Ordering::Acquire) != CAPTURE_NONE;
        if self.desktop == desktop && self.nav_focus == focus && self.nav_blocked == blocked {
            return;
        }
        let stay_on_desktop = desktop && self.desktop;
        let reset = desktop || self.desktop || blocked;
        self.desktop = desktop;
        self.nav_focus = focus;
        self.nav_blocked = blocked;
        if reset {
            self.pending_stick = None;
            self.held.clear();
            self.repeater.reset();
            self.right_scroll.reset();
            for device in self.devices.values_mut() {
                if stay_on_desktop {
                    device.navigation.cancel();
                } else {
                    device.navigation = DesktopStick::default();
                }
                device.right_stick_x = 0.;
                device.right_stick_y = 0.;
                device.stick_x = Default::default();
                device.stick_y = Default::default();
            }
        }
    }

    pub(super) fn legacy_axis(&mut self, id: GamepadId, horizontal: bool, value: f32) {
        let Some(device) = self.devices.get_mut(&id) else {
            return;
        };
        if device.ignored {
            return;
        }
        let changes = if horizontal {
            device.stick_x.update(value)
        } else {
            device.stick_y.update(value)
        };
        for change in changes {
            let (positive, pressed) = match change {
                AxisChange::Press(p) => (p, true),
                AxisChange::Release(p) => (p, false),
            };
            let input = match (horizontal, positive) {
                (true, true) => GamepadInput::Right,
                (true, false) => GamepadInput::Left,
                (false, true) => GamepadInput::Up,
                (false, false) => GamepadInput::Down,
            };
            if pressed {
                if self.shared.capturing.load(Ordering::Acquire) == CAPTURE_NONE {
                    self.press(id, Source::Stick, input);
                }
            } else {
                self.release(id, Source::Stick, input);
            }
        }
    }

    pub(super) fn sample_stick(&mut self, id: GamepadId, horizontal: bool, value: f32) {
        let Some(device) = self.devices.get_mut(&id).filter(|pad| !pad.ignored) else {
            return;
        };
        device.navigation.sample(horizontal, value);
        if self.nav_blocked {
            device.navigation.cancel();
            return;
        }
        // The only pending report can be the other axis of this same pad.
        if self.pending_stick.replace((id, horizontal)).is_some() {
            self.flush_stick();
        }
    }

    pub(super) fn flush_stick(&mut self) {
        let Some((id, _)) = self.pending_stick.take() else {
            return;
        };
        let Some((old, next)) = self
            .devices
            .get_mut(&id)
            .filter(|d| !d.ignored)
            .and_then(|d| d.navigation.settle(Instant::now()))
        else {
            return;
        };
        if let Some(old) = old {
            self.release(id, Source::Stick, old);
        }
        if let Some(next) = next {
            self.press(id, Source::Stick, next);
        }
    }

    pub(super) fn reconcile_directions(&mut self) {
        let old = self.held.last().copied();
        self.held
            .retain(|(id, ..)| self.devices.get(id).is_some_and(|pad| !pad.ignored));
        if let Some(&(id, source, input)) = self.held.last() {
            if old != Some((id, source, input)) && self.repeater.held().is_some() {
                self.repeater.press(input, Instant::now());
            }
        } else {
            self.repeater.reset();
        }
    }

    pub(super) fn poll_navigation(&mut self, now: Instant) {
        let Some(&(id, source, held)) = self.held.last() else {
            return;
        };
        if self.repeater.deadline().is_none_or(|at| at > now) {
            return;
        }
        let (initial, base) = self.shared.timing();
        let interval = if self.desktop && source == Source::Stick {
            self.devices
                .get(&id)
                .map_or(base, |d| d.navigation.interval(base, now))
        } else {
            base
        };
        self.repeater.set_timing(initial, interval);
        if let Some(input) = self.repeater.poll(now)
            && input == held
        {
            self.emit(id, input, self.held_kind());
        }
    }
}

#[cfg(test)]
mod tests;
