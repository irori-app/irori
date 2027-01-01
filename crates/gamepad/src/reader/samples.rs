//! Per-device input frames for the controller grid and the selected tester.
use super::events::norm_axis;
use super::{Device, Message, Reader, TRIGGER_PRESS, probe::face_fix};
use crate::input::PadButton;
use crate::telemetry::button_bit;
use gilrs::{Axis, Button, GamepadId, Gilrs};
use std::time::Instant;

impl Reader {
    pub(super) fn read_controls(
        sample: &mut crate::telemetry::LivePadSnapshot,
        device: &Device,
        id: GamepadId,
        gilrs: &Gilrs,
    ) {
        let pad = gilrs.gamepad(id);
        let lx = norm_axis(pad.value(Axis::LeftStickX));
        // gilrs reports Y up-positive; invert for screen coordinates (down-positive).
        let ly = norm_axis(-pad.value(Axis::LeftStickY));
        let rx = norm_axis(pad.value(Axis::RightStickX));
        let ry = norm_axis(-pad.value(Axis::RightStickY));
        let read_trigger = |btn: Button, axis: Axis| -> f32 {
            if let Some(data) = pad.button_data(btn) {
                return data.value().clamp(0.0, 1.0);
            }
            if let Some(data) = pad.axis_data(axis) {
                return ((data.value() + 1.0) * 0.5).clamp(0.0, 1.0);
            }
            0.0
        };
        let lt = read_trigger(Button::LeftTrigger2, Axis::LeftZ);
        let rt = read_trigger(Button::RightTrigger2, Axis::RightZ);

        let mut mask = 0u32;
        for (raw_btn, pad_btn) in [
            (Button::South, PadButton::South),
            (Button::East, PadButton::East),
            (Button::West, PadButton::West),
            (Button::North, PadButton::North),
            (Button::LeftTrigger, PadButton::LeftShoulder),
            (Button::RightTrigger, PadButton::RightShoulder),
            (Button::LeftTrigger2, PadButton::LeftTrigger),
            (Button::RightTrigger2, PadButton::RightTrigger),
            (Button::LeftThumb, PadButton::LeftStickClick),
            (Button::RightThumb, PadButton::RightStickClick),
            (Button::Select, PadButton::Select),
            (Button::Start, PadButton::Start),
            (Button::Mode, PadButton::Guide),
            (Button::DPadUp, PadButton::DPadUp),
            (Button::DPadDown, PadButton::DPadDown),
            (Button::DPadLeft, PadButton::DPadLeft),
            (Button::DPadRight, PadButton::DPadRight),
        ] {
            if pad.is_pressed(raw_btn) {
                let fixed = face_fix(pad_btn, device.swap_north_west);
                mask |= button_bit(fixed);
            }
        }
        if lt >= TRIGGER_PRESS {
            mask |= button_bit(PadButton::LeftTrigger);
        }
        if rt >= TRIGGER_PRESS {
            mask |= button_bit(PadButton::RightTrigger);
        }

        if sample.identity != device.identity {
            sample.identity = device.identity.clone();
        }
        sample.kind = device.kind;
        sample.left_stick = (lx, ly);
        sample.right_stick = (rx, ry);
        sample.left_trigger = lt.clamp(0.0, 1.0);
        sample.right_trigger = rt.clamp(0.0, 1.0);
        sample.pressed_mask = mask;
        sample.rumble_supported = pad.is_ff_supported();
    }

    pub(super) fn flush_telemetry(&mut self, now: Instant, gilrs: &Gilrs) {
        self.live_dirty = false;
        self.last_telemetry_sent = now;
        // Sample the other controllers once per published frame, never per raw event.
        self.shared
            .telemetry
            .publish_devices(gilrs.gamepads().filter_map(|(id, _)| {
                let device = self.devices.get(&id).filter(|d| !d.ignored)?;
                let sample = if Some(id) == self.live_pad_id {
                    self.live_snap.clone()
                } else {
                    let mut sample = crate::telemetry::LivePadSnapshot::default();
                    Self::read_controls(&mut sample, device, id, gilrs);
                    sample
                };
                Some((usize::from(id), sample))
            }));
        self.shared.telemetry.publish(self.live_snap.clone());
        if let Err(error) = self.tx.unbounded_send(Message::Telemetry) {
            tracing::debug!(%error, "controller telemetry receiver closed");
        }
    }
}
