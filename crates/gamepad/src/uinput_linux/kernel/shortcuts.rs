//! The virtual pad already owns EVIOCGRAB. Consume only the configured
//! shortcut before remapping, keeping unrelated game input flowing.

use super::*;

impl GameDeviceState {
    pub(in crate::uinput_linux) fn reset_edges(&mut self) {
        self.guide_focus = None;
        self.select_start.reset();
        self.pad.reset();
        self.private_axes.clear();
        self.diverted_keys.clear();
        self.swallow_releases.clear();
    }

    pub(in crate::uinput_linux) fn process_game_event(
        &mut self,
        id: usize,
        ev: VirtualEvent,
        guide: &mut GuideTap,
        shared: &SharedConfig,
        send: impl Fn(Message),
    ) -> Vec<VirtualEvent> {
        let focus = shared.focus_changes.load(Ordering::Acquire);
        let now = Instant::now();
        if self
            .guide_focus
            .is_some_and(|seen| seen != focus || !guide.held(id, now))
            || shared.disabled.load(Ordering::Acquire)
            || shared.capturing.load(Ordering::Acquire) != crate::CAPTURE_NONE
        {
            guide.forget(id);
            self.guide_focus = None;
        }
        if ev.kind == EV_KEY && self.diverted_keys.contains(&ev.code) {
            if matches!(ev.value, 0 | 1) {
                self.diverted_keys.remove(&ev.code);
            }
            // The corresponding up may have been queued before the
            // diversion ended. Never suppress a fresh gameplay press.
            if ev.value != 1 {
                return Vec::new();
            }
        }
        if ev.kind == EV_KEY && self.swallow_releases.contains(&ev.code) {
            if ev.value == 0 {
                self.swallow_releases.remove(&ev.code);
            }
            return Vec::new();
        }
        let kind = self.kind;
        let send_guide = |chord| {
            let msg = if shared.guide_enabled() {
                Message::InGameGuide {
                    kind,
                    chord,
                    focus,
                    dispatch: None,
                }
            } else if let Some(chord) = chord {
                Message::Chord(chord)
            } else {
                Message::Input {
                    input: GamepadInput::Guide,
                    kind,
                }
            };
            send(msg);
        };
        let mut chord = |button| {
            if let Some(action) = Chord::of(button, shared.chords())
                && guide.chord(id, now)
            {
                send_guide(Some(action));
                return true;
            }
            false
        };
        if ev.kind == EV_ABS
            && (self.guide_focus.is_some() || self.private_axes.contains_key(&ev.code))
        {
            return self.process_axis(ev, &mut chord, shared);
        }
        if ev.kind == EV_KEY
            && matches!(ev.value, 0 | 1)
            && let Some(button) = self.pad.resolve_button(ev.code)
        {
            if button == PadButton::Guide {
                if ev.value == 1 {
                    if self.guide_focus.is_none()
                        && !shared.disabled.load(Ordering::Acquire)
                        && shared.capturing.load(Ordering::Acquire) == crate::CAPTURE_NONE
                    {
                        self.guide_focus = Some(focus);
                        guide.press(id, now);
                    }
                } else {
                    self.guide_focus = None;
                    if guide.release(id, now) {
                        send_guide(None);
                    }
                }
                return Vec::new();
            }
            // Some pads send both a trigger key and a continuous trigger axis.
            let analog = match button {
                PadButton::LeftTrigger => self.mapper.axis_ranges.contains_key(&ABS_Z),
                PadButton::RightTrigger => self.mapper.axis_ranges.contains_key(&ABS_RZ),
                _ => false,
            };
            if self.guide_focus.is_some()
                && ev.value == 1
                && (if analog {
                    Chord::of(button, shared.chords()).is_some()
                } else {
                    chord(button)
                })
            {
                self.swallow_releases.insert(ev.code);
                return Vec::new();
            }
            match self.select_start.update(button, ev.value == 1) {
                SelectStartEvent::Triggered => {
                    // The first partner may already have reached the game.
                    let release = self
                        .mapper
                        .release_physical_buttons(&[PadButton::Select, PadButton::Start]);
                    send(Message::BackStart);
                    return release;
                }
                SelectStartEvent::SwallowRelease => return Vec::new(),
                _ => {}
            }
        }
        self.mapper.map_event(ev.kind, ev.code, ev.value)
    }

    fn process_axis(
        &mut self,
        ev: VirtualEvent,
        chord: &mut impl FnMut(PadButton) -> bool,
        shared: &SharedConfig,
    ) -> Vec<VirtualEvent> {
        let axis = ev.code;
        let previous = self.private_axes.get(&axis).copied();
        let (button, level) = match axis {
            ABS_HAT0X => (
                if ev.value < 0 {
                    PadButton::DPadLeft
                } else {
                    PadButton::DPadRight
                },
                ev.value.signum(),
            ),
            ABS_HAT0Y => (
                if ev.value < 0 {
                    PadButton::DPadUp
                } else {
                    PadButton::DPadDown
                },
                ev.value.signum(),
            ),
            ABS_Z | ABS_RZ => {
                let button = if axis == ABS_Z {
                    PadButton::LeftTrigger
                } else {
                    PadButton::RightTrigger
                };
                let range = self
                    .mapper
                    .axis_ranges
                    .get(&axis)
                    .copied()
                    .unwrap_or((0, 255));
                let value = crate::uinput_linux::scale_trigger(ev.value, range);
                if previous.is_none()
                    && (1..128).contains(&value)
                    && self.guide_focus.is_some()
                    && Chord::of(button, shared.chords()).is_some()
                {
                    return Vec::new();
                }
                (
                    button,
                    i32::from(value >= if previous.is_some() { 64 } else { 128 }),
                )
            }
            _ => return self.mapper.map_event(ev.kind, axis, ev.value),
        };
        if previous == Some(level) {
            return Vec::new();
        }
        self.private_axes.remove(&axis);
        if level != 0 && chord(button) {
            self.private_axes.insert(axis, level);
            // Neutralize an already deflected hat or partially pressed trigger.
            return self.mapper.map_event(
                ev.kind,
                axis,
                self.mapper
                    .axis_ranges
                    .get(&axis)
                    .filter(|_| matches!(axis, ABS_Z | ABS_RZ))
                    .map_or(0, |r| r.0),
            );
        }
        if previous.is_some() && level == 0 {
            return Vec::new();
        }
        self.mapper.map_event(ev.kind, axis, ev.value)
    }
}
