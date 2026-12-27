//! Live telemetry snapshots, force-feedback rumble playback, and input event dispatch.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gilrs::ff::{BaseEffect, BaseEffectType, EffectBuilder, Envelope, Repeat, Replay, Ticks};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};

use super::super::ControllerInfo;
use super::super::input::{
    AxisChange, Chord, ControllerKind, GamepadInput, HoldRelease, PadButton, PadIdentity,
    SelectStartEvent,
};
use super::super::telemetry::{CIRCULARITY_SECTORS, RumbleCommand, RumblePattern, button_bit};
use super::probe::{ConnectionProbe, detect_connection_kind, face_fix};
use super::{HoldEvent, Message, Reader, Source, TRIGGER_PRESS, battery, pad_button};
use crate::{CAPTURE_CALIBRATED, CAPTURE_NONE};

/// Compute `(play_for, ramp)` in `gilrs` 50ms ticks for `RumblePattern::Pulse`
/// (`Wave`), guaranteeing `attack_length + fade_length < play_for` as asserted
/// by `gilrs::ff::Envelope::at`.
pub(super) fn pulse_envelope_ticks(duration_ms: u32) -> (Ticks, Ticks) {
    let dur = duration_ms.clamp(400, 1500);
    let play_for = Ticks::from_ms(dur);
    let mut ramp_ms = dur.saturating_sub(100) / 2;
    let mut ramp = Ticks::from_ms(ramp_ms);
    while ramp + ramp >= play_for && ramp_ms > 0 {
        ramp_ms = ramp_ms.saturating_sub(50);
        ramp = Ticks::from_ms(ramp_ms);
    }
    (play_for, ramp)
}

#[inline]
fn norm_axis(v: f32) -> f32 {
    let clamped = v.clamp(-1.0, 1.0);
    if clamped.abs() < 1e-4 { 0.0 } else { clamped }
}

impl Reader {
    pub(super) fn clear_telemetry_peaks(&mut self) {
        self.left_sectors = [0.0; CIRCULARITY_SECTORS];
        self.right_sectors = [0.0; CIRCULARITY_SECTORS];
        self.stick_batch.clear();
    }

    pub(super) fn finish_telemetry_batch(&mut self, gilrs: &Gilrs) {
        if !self.shared.telemetry.is_active() {
            self.stick_batch.clear();
            return;
        }
        self.stick_batch
            .flush(&mut self.left_sectors, &mut self.right_sectors);
        if self.live_dirty
            && let Some(id) = self.live_pad_id
        {
            self.sync_live_snapshot_from_pad(id, gilrs);
        }
        self.live_snap.left_sectors = self.left_sectors;
        self.live_snap.right_sectors = self.right_sectors;
        self.live_snap.reset_epoch = self.live_reset_epoch;
    }

    pub(super) fn sync_live_snapshot_from_pad(&mut self, id: GamepadId, gilrs: &Gilrs) {
        if self.devices.get(&id).is_none_or(|d| d.ignored) {
            return;
        }
        if self.live_pad_id != Some(id) {
            self.live_pad_id = Some(id);
            self.polling_meter.reset();
            self.clear_telemetry_peaks();
        }
        let Some(device) = self.devices.get(&id) else {
            return;
        };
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

        if self.live_snap.identity != device.identity {
            self.live_snap.identity = device.identity.clone();
        }
        self.live_snap.kind = device.kind;
        self.live_snap.left_stick = (lx, ly);
        self.live_snap.right_stick = (rx, ry);
        self.live_snap.left_sectors = self.left_sectors;
        self.live_snap.right_sectors = self.right_sectors;
        self.live_snap.reset_epoch = self.live_reset_epoch;
        self.live_snap.left_trigger = lt.clamp(0.0, 1.0);
        self.live_snap.right_trigger = rt.clamp(0.0, 1.0);
        self.live_snap.pressed_mask = mask;
        self.live_snap.polling_hz = self.polling_meter.hz();
        self.live_snap.rumble_supported = pad.is_ff_supported();
        self.live_dirty = true;
    }

    pub(super) fn record_telemetry_event(&mut self, event: &gilrs::Event, gilrs: &Gilrs) {
        if !self.shared.telemetry.is_active() {
            return;
        }
        let reset_epoch = self.shared.telemetry.reset_epoch();
        if reset_epoch != self.live_reset_epoch {
            self.live_reset_epoch = reset_epoch;
            self.clear_telemetry_peaks();
        }
        if self.devices.get(&event.id).is_none_or(|d| d.ignored) {
            return;
        }
        if matches!(
            event.event,
            EventType::AxisChanged(_, _, _)
                | EventType::ButtonChanged(_, _, _)
                | EventType::ButtonPressed(_, _)
                | EventType::ButtonReleased(_, _)
        ) {
            if self.live_pad_id != Some(event.id) {
                self.live_pad_id = Some(event.id);
                self.polling_meter.reset();
                self.clear_telemetry_peaks();
            }
            if let Ok(dur) = event.time.duration_since(UNIX_EPOCH) {
                self.polling_meter.record(dur.as_nanos() as u64);
            } else if let Ok(dur) = SystemTime::now().duration_since(UNIX_EPOCH) {
                self.polling_meter.record(dur.as_nanos() as u64);
            }
            let pad = gilrs.gamepad(event.id);
            let left_stick = (
                norm_axis(pad.value(Axis::LeftStickX)),
                norm_axis(-pad.value(Axis::LeftStickY)),
            );
            let right_stick = (
                norm_axis(pad.value(Axis::RightStickX)),
                norm_axis(-pad.value(Axis::RightStickY)),
            );
            self.stick_batch.push(
                usize::from(event.id),
                event.time,
                left_stick,
                right_stick,
                &mut self.left_sectors,
                &mut self.right_sectors,
            );
            self.live_dirty = true;
        }
    }

    pub(super) fn flush_telemetry(&mut self, now: Instant) {
        self.live_dirty = false;
        self.last_telemetry_sent = now;
        self.shared.telemetry.publish(self.live_snap.clone());
        let _ = self.tx.unbounded_send(Message::Telemetry);
    }

    pub(super) fn stop_rumble(&mut self) {
        if let Some((effect, _)) = self.active_rumble.take() {
            let _ = effect.stop();
        }
    }

    pub(super) fn play_rumble(&mut self, cmd: RumbleCommand, gilrs: &mut Gilrs) {
        self.stop_rumble();
        if cmd.strong <= 0.01 && cmd.weak <= 0.01 {
            return;
        }
        let target_id = self
            .live_pad_id
            .filter(|id| self.devices.get(id).is_some_and(|d| !d.ignored))
            .or_else(|| {
                gilrs
                    .gamepads()
                    .find(|(id, pad)| {
                        self.devices.get(id).is_some_and(|d| !d.ignored) && pad.is_ff_supported()
                    })
                    .map(|(id, _)| id)
            });
        let Some(id) = target_id else {
            return;
        };
        let mut builder = EffectBuilder::new();
        let push_motors =
            |builder: &mut EffectBuilder, scheduling: Replay, envelope: Envelope, scale: f32| {
                let s = (cmd.strong * scale).clamp(0.0, 1.0);
                let w = (cmd.weak * scale).clamp(0.0, 1.0);
                if s > 0.01 {
                    builder.add_effect(BaseEffect {
                        kind: BaseEffectType::Strong {
                            magnitude: (s * f32::from(u16::MAX)).round() as u16,
                        },
                        scheduling,
                        envelope,
                    });
                }
                if w > 0.01 {
                    builder.add_effect(BaseEffect {
                        kind: BaseEffectType::Weak {
                            magnitude: (w * f32::from(u16::MAX)).round() as u16,
                        },
                        scheduling,
                        envelope,
                    });
                }
            };

        let total_ms = match cmd.pattern {
            RumblePattern::Steady => {
                let dur = cmd.duration_ms.clamp(100, 1500);
                let replay = Replay {
                    after: Ticks::from_ms(0),
                    play_for: Ticks::from_ms(dur),
                    with_delay: Ticks::from_ms(0),
                };
                push_motors(&mut builder, replay, Envelope::default(), 1.0);
                dur
            }
            RumblePattern::Burst => {
                // Three crisp taps across both motors (~485ms total).
                for step in 0..3u32 {
                    let replay = Replay {
                        after: Ticks::from_ms(step * 185),
                        play_for: Ticks::from_ms(110),
                        with_delay: Ticks::from_ms(0),
                    };
                    push_motors(&mut builder, replay, Envelope::default(), 1.0);
                }
                485
            }
            RumblePattern::Pulse => {
                // Smooth swell up and fade down while staying strictly below
                // `play_for` in gilrs' 50ms tick quantization (`attack + fade < dur`).
                let dur = cmd.duration_ms.clamp(400, 1500);
                let (play_for, ramp) = pulse_envelope_ticks(dur);
                let replay = Replay {
                    after: Ticks::from_ms(0),
                    play_for,
                    with_delay: Ticks::from_ms(0),
                };
                let env = Envelope {
                    attack_length: ramp,
                    attack_level: 0.15,
                    fade_length: ramp,
                    fade_level: 0.10,
                };
                push_motors(&mut builder, replay, env, 1.0);
                dur
            }
            RumblePattern::Alternate => {
                // Stereo L -> R -> L -> R sweep across both grips (~795ms total).
                let mag_s = (cmd.strong.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
                let mag_w = (cmd.weak.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
                for (step, is_left) in [(0u32, true), (210, false), (420, true), (630, false)] {
                    let scheduling = Replay {
                        after: Ticks::from_ms(step),
                        play_for: Ticks::from_ms(165),
                        with_delay: Ticks::from_ms(0),
                    };
                    if is_left && mag_s > 0 {
                        builder.add_effect(BaseEffect {
                            kind: BaseEffectType::Strong { magnitude: mag_s },
                            scheduling,
                            envelope: Envelope::default(),
                        });
                    } else if !is_left && mag_w > 0 {
                        builder.add_effect(BaseEffect {
                            kind: BaseEffectType::Weak { magnitude: mag_w },
                            scheduling,
                            envelope: Envelope::default(),
                        });
                    }
                }
                795
            }
            RumblePattern::Heartbeat => {
                // Double lub-dub: deep left thump + crisp right echo, twice (~740ms total).
                let mag_s = (cmd.strong.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
                let mag_w = (cmd.weak.clamp(0.0, 1.0) * f32::from(u16::MAX)).round() as u16;
                for base in [0u32, 460u32] {
                    if mag_s > 0 {
                        builder.add_effect(BaseEffect {
                            kind: BaseEffectType::Strong { magnitude: mag_s },
                            scheduling: Replay {
                                after: Ticks::from_ms(base),
                                play_for: Ticks::from_ms(115),
                                with_delay: Ticks::from_ms(0),
                            },
                            envelope: Envelope::default(),
                        });
                    }
                    if mag_w > 0 {
                        builder.add_effect(BaseEffect {
                            kind: BaseEffectType::Weak { magnitude: mag_w },
                            scheduling: Replay {
                                after: Ticks::from_ms(base + 165),
                                play_for: Ticks::from_ms(105),
                                with_delay: Ticks::from_ms(0),
                            },
                            envelope: Envelope::default(),
                        });
                    }
                }
                740
            }
        };
        builder.repeat(Repeat::For(Ticks::from_ms(total_ms)));
        match builder.gamepads(&[id]).finish(gilrs) {
            Ok(effect) => {
                if let Err(err) = effect.play() {
                    tracing::warn!("failed to play rumble effect: {err}");
                }
                let stop_at = Instant::now() + Duration::from_millis(u64::from(total_ms) + 40);
                self.active_rumble = Some((effect, stop_at));
            }
            Err(err) => {
                tracing::warn!("failed to create rumble effect: {err}");
            }
        }
    }

    pub(super) fn publish_controllers(&mut self, gilrs: &Gilrs) {
        let controllers: Vec<ControllerInfo> = gilrs
            .gamepads()
            .filter(|(id, _)| self.devices.get(id).is_some_and(|d| !d.ignored))
            .map(|(id, pad)| {
                let uuid = pad.uuid();
                let sdl_guid = uuid.iter().any(|&b| b != 0).then(|| {
                    use std::fmt::Write as _;
                    let mut hex = String::with_capacity(32);
                    for b in uuid {
                        let _ = write!(hex, "{b:02x}");
                    }
                    hex
                });
                let dev = self.devices.get(&id);
                let pad_battery = battery(pad.power_info());
                let connection = detect_connection_kind(&ConnectionProbe {
                    bus_type: dev.and_then(|d| d.bus_type),
                    has_bluetooth_addr: dev.is_some_and(|d| d.bluetooth.is_some()),
                    driver: dev.and_then(|d| d.driver.as_deref()),
                    name: pad.name(),
                    usb_product: dev.and_then(|d| d.usb_product.as_deref()),
                    vendor: pad.vendor_id(),
                    product: pad.product_id(),
                    sdl_guid: sdl_guid.as_deref(),
                    battery: pad_battery,
                });
                ControllerInfo {
                    name: pad.name().to_string(),
                    kind: dev.map(|d| d.kind).unwrap_or_default(),
                    battery: pad_battery,
                    connection,
                    rumble_supported: pad.is_ff_supported(),
                    vendor: pad.vendor_id(),
                    product: pad.product_id(),
                    sdl_guid,
                    bluetooth: dev.and_then(|d| d.bluetooth.clone()),
                }
            })
            .collect();
        if controllers != self.controllers {
            self.controllers = controllers.clone();
            super::super::set_connected(controllers.clone());
            let _ = self.tx.unbounded_send(Message::Controllers(controllers));
        }
    }

    pub(super) fn handle(&mut self, ev: gilrs::Event, gilrs: &Gilrs) {
        let (id, event) = (ev.id, ev.event);
        #[cfg(target_os = "linux")]
        if self.filter_mirror_event(&ev)
            || self.filter_guide_event(&ev, gilrs)
            || (!matches!(event, EventType::Connected | EventType::Disconnected)
                && self.filter_capture(&ev, gilrs))
        {
            return;
        }
        // A Guide whose release may have gone elsewhere is let go (see
        // `GuideTap`): the focus moved, or controllers came or went.
        let focus = self.shared.focus_changes.load(Ordering::Relaxed);
        if focus != self.focus_seen {
            self.focus_seen = focus;
            self.guide.reset();
            // Clear any in-flight Select+Start chord when focus flips (e.g.
            // when `EVIOCGRAB` takes or drops exclusive ownership of evdev and
            // swallows a release), so the next press triggers on the first try.
            for chord in self.select_start.values_mut() {
                chord.reset();
            }
        }
        match event {
            EventType::Connected | EventType::Disconnected => {
                self.guide.forget(usize::from(id));
                self.select_start.remove(&id);
                self.refresh_devices(gilrs);
            }
            EventType::ButtonPressed(button, code) => {
                // Triggers are handled exclusively via `EventType::ButtonChanged`
                // (gilrs always emits `ButtonChanged` for both digital 1.0/0.0 and
                // analog values; ignoring `ButtonPressed`/`ButtonReleased` avoids
                // double-firing when gilrs's `0.65` axis release fires while the
                // trigger is still above our `0.50` press threshold).
                if matches!(button, Button::LeftTrigger2 | Button::RightTrigger2) {
                    return;
                }
                let Some(raw) = pad_button(button) else {
                    return;
                };
                let (button, kind, identity) = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    if device.ignored {
                        return;
                    }
                    let fixed = face_fix(raw, device.swap_north_west);
                    (fixed, device.kind, device.identity.clone())
                };
                self.handle_button_pressed(id, button, kind, identity, (gilrs, code));
            }
            EventType::ButtonReleased(button, _) => {
                if matches!(button, Button::LeftTrigger2 | Button::RightTrigger2) {
                    return;
                }
                let Some(raw) = pad_button(button) else {
                    return;
                };
                let (button, kind, identity) = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    if device.ignored {
                        return;
                    }
                    let fixed = face_fix(raw, device.swap_north_west);
                    (fixed, device.kind, device.identity.clone())
                };
                self.handle_button_released(id, button, kind, &identity);
            }
            EventType::ButtonChanged(
                button @ (Button::LeftTrigger2 | Button::RightTrigger2),
                value,
                code,
            ) => {
                let Some(raw) = pad_button(button) else {
                    return;
                };
                let transition = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    if device.ignored {
                        return;
                    }
                    let latch = if raw == PadButton::LeftTrigger {
                        &mut device.left_trigger
                    } else {
                        &mut device.right_trigger
                    };
                    latch
                        .update(value, code.into_u32())
                        .map(|pressed| (pressed, device.kind, device.identity.clone()))
                };
                if let Some((pressed, kind, identity)) = transition {
                    if pressed {
                        self.handle_button_pressed(id, raw, kind, identity, (gilrs, code));
                    } else {
                        self.handle_button_released(id, raw, kind, &identity);
                    }
                }
            }
            EventType::AxisChanged(axis @ (Axis::LeftStickX | Axis::LeftStickY), value, _) => {
                let Some(device) = self.devices.get_mut(&id) else {
                    return;
                };
                if device.ignored {
                    return;
                }
                let horizontal = axis == Axis::LeftStickX;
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
            EventType::AxisChanged(axis @ (Axis::RightStickX | Axis::RightStickY), value, _) => {
                let (x, y, kind) = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    if device.ignored {
                        return;
                    }
                    if axis == Axis::RightStickX {
                        device.right_stick_x = value;
                    } else {
                        device.right_stick_y = value;
                    }
                    (device.right_stick_x, device.right_stick_y, device.kind)
                };
                if self.shared.capturing.load(Ordering::Acquire) == CAPTURE_NONE && self.enabled() {
                    self.right_scroll
                        .update(usize::from(id), x, y, kind, Instant::now());
                } else {
                    self.right_scroll.reset();
                }
            }
            _ => {}
        }
    }

    fn handle_button_pressed(
        &mut self,
        id: GamepadId,
        raw_button: PadButton,
        kind: ControllerKind,
        identity: PadIdentity,
        _source: (&Gilrs, gilrs::ev::Code),
    ) {
        let capture_mode = self.shared.capturing.load(Ordering::Acquire);
        if capture_mode != CAPTURE_NONE {
            let button = if capture_mode == CAPTURE_CALIBRATED {
                super::super::bindings::translate_physical(raw_button, &identity)
            } else {
                raw_button
            };
            self.repeater.reset();
            self.right_scroll.reset();
            self.guide.reset();
            for chord in self.select_start.values_mut() {
                chord.reset();
            }
            if self.hold.cancel() {
                self.holding = None;
                self.send_hold(HoldEvent::Cancelled);
            }
            if let Some(mapped) = super::super::bindings::input(button, kind)
                && !self.dedupe.accept(mapped, usize::from(id), Instant::now())
            {
                return;
            }
            let _ = self.tx.unbounded_send(Message::RawButton {
                button,
                kind,
                identity,
            });
            return;
        }
        let button = super::super::bindings::translate_physical(raw_button, &identity);
        let now = Instant::now();
        let input = super::super::bindings::input(button, kind);
        #[cfg(target_os = "linux")]
        if !self.guide_edge(id, button, true) {
            return;
        }
        if input == Some(GamepadInput::Guide) {
            self.guide.press(usize::from(id), now);
            #[cfg(target_os = "linux")]
            self.grab_guide(id, _source, now);
            return;
        }
        // Match calibrated physical buttons before navigation or hold
        // shortcuts, including buttons with no assigned navigation job.
        if let Some(chord) = Chord::of(button, self.shared.chords())
            && self.guide.chord(usize::from(id), now)
        {
            #[cfg(target_os = "linux")]
            if self.guide_chord(id, kind, chord, now) {
                return;
            }
            if self.enabled() {
                self.send_for(id, Message::Chord(chord));
            }
            return;
        }
        if matches!(button, PadButton::Select | PadButton::Start)
            && self
                .select_start
                .entry(id)
                .or_default()
                .update(button, true)
                == SelectStartEvent::Triggered
        {
            if self.hold.cancel() {
                self.holding = None;
                self.send_hold(HoldEvent::Cancelled);
            }
            if self.enabled() {
                self.send_for(id, Message::BackStart);
            }
            return;
        }
        #[cfg(target_os = "linux")]
        if self.local_capture() && matches!(button, PadButton::Select | PadButton::Start) {
            // While grabbed, only a release without the partner is a tap.
            return;
        }
        // The button that opens Big Picture when held: its own input
        // waits for the release.
        if self.enabled()
            && let Some((hold, duration)) = self.shared.hold()
            && hold == button
        {
            self.hold.press(usize::from(id), Instant::now(), duration);
            self.holding = Some(button);
            self.send_hold(HoldEvent::Started(duration));
            return;
        }
        let Some(input) = input else {
            return;
        };
        self.press(id, Source::DPad, input);
    }

    fn handle_button_released(
        &mut self,
        id: GamepadId,
        raw_button: PadButton,
        kind: ControllerKind,
        identity: &PadIdentity,
    ) {
        let button = super::super::bindings::translate_physical(raw_button, identity);
        #[cfg(target_os = "linux")]
        if !self.guide_edge(id, button, false) {
            return;
        }
        if matches!(button, PadButton::Select | PadButton::Start) {
            let event = self
                .select_start
                .entry(id)
                .or_default()
                .update(button, false);
            if event == SelectStartEvent::SwallowRelease {
                return;
            }
            #[cfg(target_os = "linux")]
            if self.local_capture() {
                if let SelectStartEvent::SingleTap(tap) = event
                    && let Some(input) = crate::bindings::input(tap, kind)
                {
                    self.press(id, Source::DPad, input);
                }
                return;
            }
        }
        let input = super::super::bindings::input(button, kind);
        let capturing = self.shared.capturing.load(Ordering::Acquire) != CAPTURE_NONE;
        if self.holding == Some(button) {
            if capturing {
                self.holding = None;
                if self.hold.cancel() {
                    self.send_hold(HoldEvent::Cancelled);
                }
                return;
            }
            match self.hold.release(usize::from(id), Instant::now()) {
                HoldRelease::NotHeld => {}
                HoldRelease::Tap => {
                    self.holding = None;
                    self.send_hold(HoldEvent::Cancelled);
                    if let Some(input) = input {
                        self.press(id, Source::DPad, input);
                    }
                    return;
                }
                HoldRelease::Completed => {
                    self.holding = None;
                    self.send_hold(HoldEvent::Completed);
                    return;
                }
                HoldRelease::AfterOpening => {
                    self.holding = None;
                    return;
                }
            }
        }
        match input {
            Some(GamepadInput::Guide) if capturing => {
                self.guide.reset();
            }
            Some(GamepadInput::Guide) if self.guide.release(usize::from(id), Instant::now()) => {
                #[cfg(target_os = "linux")]
                if self.dispatch_guide(id, kind, None) {
                    return;
                }
                self.press(id, Source::DPad, GamepadInput::Guide);
            }
            Some(GamepadInput::Guide) => {}
            Some(input) if input.is_directional() => {
                self.release(id, Source::DPad, input);
            }
            _ => {}
        }
    }

    fn press(&mut self, id: GamepadId, source: Source, input: GamepadInput) {
        let now = Instant::now();
        let kind = self.devices.get(&id).map(|d| d.kind).unwrap_or_default();
        if !self.dedupe.accept(input, usize::from(id), now) {
            return;
        }
        if input.is_directional() {
            self.held.retain(|h| !(h.0 == id && h.1 == source));
            self.held.push((id, source, input));
            let input = self.repeater.press(input, now);
            self.emit(id, input, kind);
        } else {
            self.emit(id, input, kind);
        }
    }

    fn release(&mut self, id: GamepadId, source: Source, input: GamepadInput) {
        self.held
            .retain(|h| !(h.0 == id && h.1 == source && h.2 == input));
        match self.held.last() {
            Some(&(_, _, still)) if still != input => {
                if self.repeater.held() == Some(input) {
                    self.repeater.press(still, Instant::now());
                }
            }
            Some(_) => {}
            None => self.repeater.release(input),
        }
    }
}
