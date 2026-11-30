//! The controller reader thread. It blocks in gilrs (epoll on Linux) until an
//! event arrives or the next directional repeat / battery refresh is due, so
//! an idle controller costs no CPU.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
#[cfg(target_os = "linux")]
use gilrs::LinuxGamepadExt as _;
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, GilrsBuilder, MappingSource, PowerInfo};

use super::capture::{CAPTURE_CALIBRATED, CAPTURE_NONE};
use super::input::{
    AxisChange, Chord, Chords, ControllerKind, Deduper, GamepadInput, GuideTap, HoldRelease,
    HoldTimer, PadButton, PadIdentity, Repeater, SteamIgnoreList, StickAxis, is_ignored_device,
};
use super::{Battery, ControllerInfo};
use parking_lot::Mutex;

/// How often battery levels are re-read while a controller is connected.
const BATTERY_REFRESH: Duration = Duration::from_secs(30);
/// Analog trigger threshold for a digital press (e.g. L2 / R2 / LT / RT).
const TRIGGER_PRESS: f32 = 0.5;
/// Analog trigger release threshold (hysteresis).
const TRIGGER_RELEASE: f32 = 0.25;

/// Settings shared with the GPUI side, updated live when settings change.
pub(crate) struct SharedConfig {
    pub disabled: AtomicBool,
    pub initial_ms: AtomicU32,
    pub repeat_ms: AtomicU32,
    /// The in-game overlay's chords that are on (Guide + RB / Up / Down),
    /// as [`Self::set_chords`] packs them.
    chords: AtomicU8,
    /// The event devices of the controllers read (Linux), which the overlay
    /// holds from the game while it is open.
    pub devices: Mutex<Vec<(PathBuf, ControllerKind)>>,
    /// The button held to open Big Picture: 0 none, 1 Start, 2 Select.
    pub hold_button: AtomicU8,
    pub hold_ms: AtomicU32,
    /// Big Picture is showing, so holding the button does nothing special.
    pub big_picture: AtomicBool,
    /// Counts the times one of Irori's windows gained or lost the focus: a
    /// Guide held across that may have had its release taken by another
    /// program.
    pub focus_changes: AtomicU64,
    /// Button capture mode (`CAPTURE_NONE`, `CAPTURE_CALIBRATED`, or
    /// `CAPTURE_RAW`): sends [`Message::RawButton`] presses and suppresses
    /// normal navigation, holds, directional repeat, and chords until cleared.
    pub capturing: Arc<AtomicU8>,
}

impl SharedConfig {
    pub fn new(
        disabled: bool,
        initial_ms: u32,
        repeat_ms: u32,
        chords: Chords,
        capturing: Arc<AtomicU8>,
    ) -> Self {
        Self {
            disabled: AtomicBool::new(disabled),
            initial_ms: AtomicU32::new(initial_ms),
            repeat_ms: AtomicU32::new(repeat_ms),
            chords: AtomicU8::new(pack(chords)),
            devices: Mutex::new(Vec::new()),
            hold_button: AtomicU8::new(0),
            hold_ms: AtomicU32::new(1000),
            big_picture: AtomicBool::new(false),
            focus_changes: AtomicU64::new(0),
            capturing,
        }
    }

    /// Follow the overlay's chord settings.
    pub(crate) fn set_chords(&self, chords: Chords) {
        self.chords.store(pack(chords), Ordering::Relaxed);
    }

    fn chords(&self) -> Chords {
        let bits = self.chords.load(Ordering::Relaxed);
        Chords {
            screenshot: bits & 1 != 0,
            volume: bits & 2 != 0,
            moment: bits & 4 != 0,
        }
    }

    /// Follow `iroriUi.bigPictureHoldButton` and `bigPictureHoldMs`.
    pub(crate) fn set_hold(&self, ui: &irori_core::settings::UiPrefs) {
        let code = match super::input::hold_button(ui.big_picture_hold_button) {
            None => 0,
            Some(PadButton::Select) => 2,
            Some(_) => 1,
        };
        self.hold_button.store(code, Ordering::Relaxed);
        self.hold_ms
            .store(ui.big_picture_hold().as_millis() as u32, Ordering::Relaxed);
    }

    /// The button held to open Big Picture, unless it is showing.
    fn hold(&self) -> Option<(PadButton, Duration)> {
        if self.big_picture.load(Ordering::Relaxed) {
            return None;
        }
        let button = match self.hold_button.load(Ordering::Relaxed) {
            1 => PadButton::Start,
            2 => PadButton::Select,
            _ => return None,
        };
        let ms = self.hold_ms.load(Ordering::Relaxed);
        Some((button, Duration::from_millis(u64::from(ms))))
    }

    pub(crate) fn timing(&self) -> (Duration, Duration) {
        (
            Duration::from_millis(self.initial_ms.load(Ordering::Relaxed) as u64),
            Duration::from_millis(self.repeat_ms.load(Ordering::Relaxed) as u64),
        )
    }
}

/// [`Chords`] as the bits [`SharedConfig`] keeps.
fn pack(chords: Chords) -> u8 {
    u8::from(chords.screenshot) | (u8::from(chords.volume) << 1) | (u8::from(chords.moment) << 2)
}

/// What the reader reports to the GPUI side.
pub(crate) enum Message {
    Input {
        input: GamepadInput,
        kind: ControllerKind,
    },
    /// A button press intercepted during remapping or calibration capture.
    RawButton {
        button: PadButton,
        kind: ControllerKind,
        identity: PadIdentity,
    },
    Controllers(Vec<ControllerInfo>),
    /// A button pressed with Guide held.
    Chord(Chord),
    /// Holding the button that opens Big Picture.
    Hold(HoldEvent),
    /// Back + Start pressed together while a game has the focus (Windows,
    /// `gamepad::xinput`): open or close the overlay.
    // Only the Windows reader sends it.
    #[cfg_attr(not(windows), allow(dead_code))]
    BackStart,
}

/// How holding the button that opens Big Picture goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoldEvent {
    /// Held: Big Picture opens after this long unless it is let go.
    Started(Duration),
    /// Let go too early, or its controller went away.
    Cancelled,
    /// Held long enough: open Big Picture.
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    DPad,
    Stick,
}

struct Device {
    kind: ControllerKind,
    identity: PadIdentity,
    ignored: bool,
    stick_x: StickAxis,
    stick_y: StickAxis,
    left_trigger_pressed: bool,
    right_trigger_pressed: bool,
    /// Its Bluetooth address, read once when it connects (Linux).
    bluetooth: Option<String>,
    /// Its top and left face buttons come in each other's names (see
    /// [`swaps_north_west`]).
    swap_north_west: bool,
}

/// Whether a pad's top and left face buttons must be swapped back.
///
/// The kernel's `xpad` driver reports an Xbox pad's left button (X) as
/// `BTN_X` and its top one (Y) as `BTN_Y`, and the kernel also names those
/// codes `BTN_NORTH` and `BTN_WEST`. SDL's mapping database undoes that per
/// device (its xpad entries read `x:b2,y:b3`), and gilrs uses the database
/// when it lists the pad. A pad it doesn't list (a GameSir G7 SE, `3537:1010`)
/// gets gilrs' default mapping, which reads the codes by their positional
/// names, so X arrives as North and Y as West. Only that case is changed:
/// pads with an SDL mapping and other drivers (hid-playstation,
/// hid-nintendo) already report positions right.
fn swaps_north_west(default_mapping: bool, driver: Option<&str>) -> bool {
    default_mapping && driver == Some("xpad")
}

/// `button` as the pad means it.
fn face_fix(button: PadButton, swap_north_west: bool) -> PadButton {
    match button {
        PadButton::North if swap_north_west => PadButton::West,
        PadButton::West if swap_north_west => PadButton::North,
        other => other,
    }
}

/// The kernel driver of `pad`'s event device: the name of
/// `/sys/class/input/<eventN>/device/device/driver`, where `device` is the
/// input device and its parent the USB interface the driver holds.
#[cfg(target_os = "linux")]
fn kernel_driver(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    let node = pad.devpath().file_name()?;
    let link = std::path::Path::new("/sys/class/input")
        .join(node)
        .join("device/device/driver");
    let target = std::fs::read_link(link).ok()?;
    Some(target.file_name()?.to_string_lossy().into_owned())
}

#[cfg(not(target_os = "linux"))]
fn kernel_driver(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

/// The Bluetooth address of `pad`, for turning it off from the overlay.
#[cfg(target_os = "linux")]
fn bluetooth_address(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    irori_services::bluetooth::address_of(pad.devpath())
}

#[cfg(not(target_os = "linux"))]
fn bluetooth_address(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

struct Reader {
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    devices: HashMap<GamepadId, Device>,
    held: Vec<(GamepadId, Source, GamepadInput)>,
    repeater: Repeater,
    dedupe: Deduper,
    guide: GuideTap,
    hold: HoldTimer,
    /// [`SharedConfig::focus_changes`] when last looked at.
    focus_seen: u64,
    /// The button the hold under way is on.
    holding: Option<PadButton>,
    steam_ignored: SteamIgnoreList,
    controllers: Vec<ControllerInfo>,
    last_battery: Instant,
}

/// Run the reader until the GPUI side drops its receiver.
pub(crate) fn run(shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) {
    let mut gilrs = match GilrsBuilder::new().with_force_feedback(false).build() {
        Ok(g) => g,
        Err(e) => {
            tracing::warn!("controller support unavailable: {e}");
            return;
        }
    };
    let (initial, interval) = shared.timing();
    let mut reader = Reader {
        shared,
        tx,
        devices: HashMap::new(),
        held: Vec::new(),
        repeater: Repeater::new(initial, interval),
        dedupe: Deduper::default(),
        guide: GuideTap::default(),
        hold: HoldTimer::default(),
        focus_seen: 0,
        holding: None,
        steam_ignored: SteamIgnoreList::from_env(),
        controllers: Vec::new(),
        last_battery: Instant::now(),
    };
    reader.refresh_devices(&gilrs);

    loop {
        if reader.tx.is_closed() {
            return;
        }
        let (initial, interval) = reader.shared.timing();
        reader.repeater.set_timing(initial, interval);

        let now = Instant::now();
        let battery_due =
            (!reader.controllers.is_empty()).then(|| reader.last_battery + BATTERY_REFRESH);
        let deadline = [
            reader.repeater.deadline(),
            battery_due,
            reader.hold.deadline(),
        ]
        .into_iter()
        .flatten()
        .min();
        let timeout = deadline.map(|d| d.saturating_duration_since(now));

        let started = Instant::now();
        match gilrs.next_event_blocking(timeout) {
            Some(event) => reader.handle(event.id, event.event, &gilrs),
            None if timeout.is_none() && started.elapsed() < Duration::from_millis(1) => {
                // The backend failed without blocking (epoll error); back off
                // instead of spinning.
                std::thread::sleep(Duration::from_millis(250));
            }
            None => {}
        }

        let now = Instant::now();
        if reader.shared.capturing.load(Ordering::Acquire) != CAPTURE_NONE {
            reader.repeater.reset();
            if reader.hold.cancel() {
                reader.holding = None;
                reader.send_hold(HoldEvent::Cancelled);
            }
        } else {
            if let Some(input) = reader.repeater.poll(now) {
                let kind = reader.held_kind();
                reader.emit(input, kind);
            }
            if reader.hold.poll(now) {
                reader.send_hold(HoldEvent::Completed);
            }
        }
        if battery_due.is_some_and(|due| now >= due) {
            reader.last_battery = now;
            reader.publish_controllers(&gilrs);
        }
    }
}

fn pad_button(button: Button) -> Option<PadButton> {
    Some(match button {
        Button::South => PadButton::South,
        Button::East => PadButton::East,
        Button::West => PadButton::West,
        Button::North => PadButton::North,
        Button::LeftTrigger => PadButton::LeftShoulder,
        Button::RightTrigger => PadButton::RightShoulder,
        Button::LeftTrigger2 => PadButton::LeftTrigger,
        Button::RightTrigger2 => PadButton::RightTrigger,
        Button::LeftThumb => PadButton::LeftStickClick,
        Button::RightThumb => PadButton::RightStickClick,
        Button::Start => PadButton::Start,
        Button::Select => PadButton::Select,
        Button::Mode => PadButton::Guide,
        Button::DPadUp => PadButton::DPadUp,
        Button::DPadDown => PadButton::DPadDown,
        Button::DPadLeft => PadButton::DPadLeft,
        Button::DPadRight => PadButton::DPadRight,
        _ => return None,
    })
}

fn battery(info: PowerInfo) -> Battery {
    match info {
        PowerInfo::Wired => Battery::Wired,
        PowerInfo::Discharging(level) => Battery::Discharging(level),
        PowerInfo::Charging(level) => Battery::Charging(level),
        PowerInfo::Charged => Battery::Full,
        PowerInfo::Unknown => Battery::Unknown,
    }
}

impl Reader {
    fn enabled(&self) -> bool {
        !self.shared.disabled.load(Ordering::Relaxed)
    }

    fn held_kind(&self) -> ControllerKind {
        self.held
            .last()
            .and_then(|(id, ..)| self.devices.get(id))
            .map(|d| d.kind)
            .unwrap_or_default()
    }

    fn emit(&mut self, input: GamepadInput, kind: ControllerKind) {
        if !self.enabled() {
            self.repeater.reset();
            return;
        }
        let _ = self.tx.unbounded_send(Message::Input { input, kind });
    }

    fn send_hold(&self, event: HoldEvent) {
        let _ = self.tx.unbounded_send(Message::Hold(event));
    }

    fn refresh_devices(&mut self, gilrs: &Gilrs) {
        let mut devices = HashMap::new();
        for (id, pad) in gilrs.gamepads() {
            let (vendor, product, name) = (pad.vendor_id(), pad.product_id(), pad.name());
            let previous = self.devices.remove(&id);
            devices.insert(
                id,
                Device {
                    kind: ControllerKind::detect(vendor, product, name),
                    identity: PadIdentity {
                        vendor,
                        product,
                        name: name.to_string(),
                    },
                    ignored: is_ignored_device(vendor, product, name)
                        || self.steam_ignored.ignores(vendor, product),
                    stick_x: previous.as_ref().map(|d| d.stick_x).unwrap_or_default(),
                    stick_y: previous.as_ref().map(|d| d.stick_y).unwrap_or_default(),
                    left_trigger_pressed: previous.as_ref().is_some_and(|d| d.left_trigger_pressed),
                    right_trigger_pressed: previous
                        .as_ref()
                        .is_some_and(|d| d.right_trigger_pressed),
                    swap_north_west: match &previous {
                        Some(previous) => previous.swap_north_west,
                        None => swaps_north_west(
                            pad.mapping_source() == MappingSource::Driver,
                            kernel_driver(&pad).as_deref(),
                        ),
                    },
                    bluetooth: match previous {
                        Some(previous) => previous.bluetooth,
                        None => bluetooth_address(&pad),
                    },
                },
            );
        }
        for gone in self.devices.keys() {
            if !devices.contains_key(gone) && self.hold.cancel_device(usize::from(*gone)) {
                self.holding = None;
                self.send_hold(HoldEvent::Cancelled);
            }
        }
        self.devices = devices;
        self.publish_paths(gilrs);
        let devices = &self.devices;
        self.held.retain(|(id, ..)| devices.contains_key(id));
        if self.held.is_empty() {
            self.repeater.reset();
        }
        self.publish_controllers(gilrs);
    }

    /// Tell the overlay which event devices to hold from the game.
    #[cfg(target_os = "linux")]
    fn publish_paths(&self, gilrs: &Gilrs) {
        let paths = gilrs
            .gamepads()
            .filter_map(|(id, pad)| {
                let device = self.devices.get(&id).filter(|d| !d.ignored)?;
                Some((pad.devpath().to_path_buf(), device.kind))
            })
            .collect();
        *self.shared.devices.lock() = paths;
    }

    #[cfg(not(target_os = "linux"))]
    fn publish_paths(&self, _gilrs: &Gilrs) {}

    fn publish_controllers(&mut self, gilrs: &Gilrs) {
        let controllers: Vec<ControllerInfo> = gilrs
            .gamepads()
            .filter(|(id, _)| self.devices.get(id).is_some_and(|d| !d.ignored))
            .map(|(id, pad)| ControllerInfo {
                name: pad.name().to_string(),
                kind: self.devices.get(&id).map(|d| d.kind).unwrap_or_default(),
                battery: battery(pad.power_info()),
                vendor: pad.vendor_id(),
                product: pad.product_id(),
                bluetooth: self.devices.get(&id).and_then(|d| d.bluetooth.clone()),
            })
            .collect();
        if controllers != self.controllers {
            self.controllers = controllers.clone();
            super::set_connected(controllers.clone());
            let _ = self.tx.unbounded_send(Message::Controllers(controllers));
        }
    }

    fn handle(&mut self, id: GamepadId, event: EventType, gilrs: &Gilrs) {
        // A Guide whose release may have gone elsewhere is let go (see
        // `GuideTap`): the focus moved, or controllers came or went.
        let focus = self.shared.focus_changes.load(Ordering::Relaxed);
        if focus != self.focus_seen {
            self.focus_seen = focus;
            self.guide.reset();
        }
        match event {
            EventType::Connected | EventType::Disconnected => {
                self.guide.reset();
                self.refresh_devices(gilrs);
            }
            EventType::ButtonPressed(button, _) => {
                let Some(raw) = pad_button(button) else {
                    return;
                };
                let (button, kind, identity, already_down) = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    if device.ignored {
                        return;
                    }
                    let fixed = face_fix(raw, device.swap_north_west);
                    let already = match fixed {
                        PadButton::LeftTrigger => {
                            let prev = device.left_trigger_pressed;
                            device.left_trigger_pressed = true;
                            prev
                        }
                        PadButton::RightTrigger => {
                            let prev = device.right_trigger_pressed;
                            device.right_trigger_pressed = true;
                            prev
                        }
                        _ => false,
                    };
                    (fixed, device.kind, device.identity.clone(), already)
                };
                if !already_down {
                    self.handle_button_pressed(id, button, kind, identity);
                }
            }
            EventType::ButtonReleased(button, _) => {
                let Some(raw) = pad_button(button) else {
                    return;
                };
                let (button, kind, identity) = {
                    let Some(device) = self.devices.get_mut(&id) else {
                        return;
                    };
                    let fixed = face_fix(raw, device.swap_north_west);
                    match fixed {
                        PadButton::LeftTrigger => device.left_trigger_pressed = false,
                        PadButton::RightTrigger => device.right_trigger_pressed = false,
                        _ => {}
                    }
                    (fixed, device.kind, device.identity.clone())
                };
                self.handle_button_released(id, button, kind, &identity);
            }
            EventType::ButtonChanged(
                button @ (Button::LeftTrigger2 | Button::RightTrigger2),
                value,
                _,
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
                    let slot = if raw == PadButton::LeftTrigger {
                        &mut device.left_trigger_pressed
                    } else {
                        &mut device.right_trigger_pressed
                    };
                    if !*slot && value >= TRIGGER_PRESS {
                        *slot = true;
                        Some((true, device.kind, device.identity.clone()))
                    } else if *slot && value < TRIGGER_RELEASE {
                        *slot = false;
                        Some((false, device.kind, device.identity.clone()))
                    } else {
                        None
                    }
                };
                if let Some((pressed, kind, identity)) = transition {
                    if pressed {
                        self.handle_button_pressed(id, raw, kind, identity);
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
            _ => {}
        }
    }

    fn handle_button_pressed(
        &mut self,
        id: GamepadId,
        raw_button: PadButton,
        kind: ControllerKind,
        identity: PadIdentity,
    ) {
        let capture_mode = self.shared.capturing.load(Ordering::Acquire);
        if capture_mode != CAPTURE_NONE {
            let button = if capture_mode == CAPTURE_CALIBRATED {
                super::bindings::translate_physical(raw_button, &identity)
            } else {
                raw_button
            };
            self.repeater.reset();
            self.guide.reset();
            if self.hold.cancel() {
                self.holding = None;
                self.send_hold(HoldEvent::Cancelled);
            }
            if let Some(mapped) = super::bindings::input(button, kind)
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
        let button = super::bindings::translate_physical(raw_button, &identity);
        // `None`: the user gave this button no job (or it is a trigger / stick click).
        let input = super::bindings::input(button, kind);
        if input == Some(GamepadInput::Guide) {
            self.guide.press(usize::from(id), Instant::now());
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
        // A chord with Guide held (X: a clip; with the overlay's
        // shortcuts RB: a screenshot, Up/Down: the volume), even
        // while a game has the window.
        let Some(input) = input else {
            return;
        };
        let chords = self.shared.chords();
        if let Some(chord) = Chord::of(input, chords)
            && self.guide.chord(usize::from(id), Instant::now())
        {
            if self.enabled() {
                let _ = self.tx.unbounded_send(Message::Chord(chord));
            }
            return;
        }
        self.press(id, Source::DPad, input);
    }

    fn handle_button_released(
        &mut self,
        id: GamepadId,
        raw_button: PadButton,
        kind: ControllerKind,
        identity: &PadIdentity,
    ) {
        let button = super::bindings::translate_physical(raw_button, identity);
        let input = super::bindings::input(button, kind);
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
            self.emit(input, kind);
        } else {
            self.emit(input, kind);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unmapped_xpad_pads_swap_their_top_and_left_buttons() {
        assert!(swaps_north_west(true, Some("xpad")));
        // SDL's database already maps the pad.
        assert!(!swaps_north_west(false, Some("xpad")));
        // Other drivers report positions as the kernel names them.
        assert!(!swaps_north_west(true, Some("playstation")));
        assert!(!swaps_north_west(true, Some("nintendo")));
        assert!(!swaps_north_west(true, None));
    }

    #[test]
    fn a_swapped_pad_reads_x_on_the_left_and_y_on_top() {
        assert_eq!(face_fix(PadButton::North, true), PadButton::West);
        assert_eq!(face_fix(PadButton::West, true), PadButton::North);
        assert_eq!(face_fix(PadButton::South, true), PadButton::South);
        assert_eq!(face_fix(PadButton::East, true), PadButton::East);
        assert_eq!(face_fix(PadButton::North, false), PadButton::North);
        assert_eq!(face_fix(PadButton::West, false), PadButton::West);
    }
}
