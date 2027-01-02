//! The raw capture used to detect a controller suppresses the reader's normal
//! stick navigation. Translate deliberate deflections once, never on a timer.
use super::*;
use gamepad::input::{STICK_PRESS, STICK_RELEASE};

#[derive(Default)]
pub(super) struct Motion {
    left: bool,
    right: bool,
    kind: Option<ControllerKind>,
}

impl Motion {
    pub(super) fn prime(&mut self, snap: &LivePadSnapshot) {
        self.kind = Some(snap.kind);
        self.left = false;
        self.right = false;
        Self::edge(&mut self.left, snap.left_stick);
        Self::edge(&mut self.right, snap.right_stick);
    }
    fn edge(held: &mut bool, (x, y): (f32, f32)) -> Option<GamepadInput> {
        let reach = x.abs().max(y.abs());
        if reach < STICK_RELEASE {
            *held = false;
        }
        if *held || reach < STICK_PRESS {
            return None;
        }
        *held = true;
        Some(if x.abs() > y.abs() {
            if x > 0. {
                GamepadInput::Right
            } else {
                GamepadInput::Left
            }
        } else if y > 0. {
            GamepadInput::Down
        } else {
            GamepadInput::Up
        })
    }
}

impl Studio {
    pub(in crate::controller_map) fn on_snapshot(
        &mut self,
        snap: &LivePadSnapshot,
        w: &mut Window,
        cx: &mut Context<ButtonMapPanel>,
    ) -> bool {
        if self.capture.is_none() {
            return false;
        }
        let changed = self.motion.kind != Some(snap.kind);
        if changed || self.busy {
            self.motion.prime(snap);
            // A timed trial locks the editor, but telemetry still drives the diagram.
            return changed || self.trial.is_some();
        }
        let edge = Motion::edge(&mut self.motion.left, snap.left_stick);
        let right = Motion::edge(&mut self.motion.right, snap.right_stick);
        if self.listening {
            if edge.is_some() || right.is_some() {
                self.draft.input = if edge.is_some() {
                    "stick.left"
                } else {
                    "stick.right"
                }
                .into();
                self.listening = false;
                self.cursor = 2;
                self.focus_item();
                return true;
            }
            return false;
        }
        // A stick being tested can never change an option or start a trial.
        if self.page == Page::Test && self.keyboard.is_none() {
            return true;
        }
        if self.page == Page::Save
            && self.keyboard.is_none()
            && let Some(input @ (GamepadInput::Down | GamepadInput::Up)) = right
        {
            let mut pos = self.details.offset();
            pos.y += w.rem_size() * if input == GamepadInput::Down { -6. } else { 6. };
            self.details.set_offset(pos);
            return true;
        }
        let Some(input) = edge else { return false };
        if self.keyboard.is_some() {
            self.type_key(input, w, cx);
            return true;
        }
        match input {
            GamepadInput::Down => self.move_cursor(1),
            GamepadInput::Up => self.move_cursor(-1),
            GamepadInput::Left => self.activate(-1, w, cx),
            GamepadInput::Right => self.activate(1, w, cx),
            _ => return false,
        }
        true
    }
}
