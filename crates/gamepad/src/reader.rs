//! The controller reader thread. It blocks in gilrs (epoll on Linux) until an
//! event arrives or the next directional repeat / battery refresh is due, so
//! an idle controller costs no CPU.

mod batch;
#[cfg(target_os = "linux")]
pub(crate) mod capture;
mod events;
#[cfg(target_os = "linux")]
mod guide;
mod probe;
#[cfg(target_os = "linux")]
pub(crate) mod steam;
mod trigger;
use batch::StickSampleBatch;
use trigger::TriggerLatch;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use futures::channel::mpsc::UnboundedSender;
use gilrs::ev::filter::{Filter as _, axis_dpad_to_button};
use gilrs::ff::Effect;
use gilrs::{Button, GamepadId, Gilrs, GilrsBuilder, MappingSource, PowerInfo};

use super::input::{
    Chord, Chords, ControllerKind, Deduper, GamepadInput, GuideTap, HoldTimer, PadButton,
    PadIdentity, Repeater, RightStickScroll, SelectStartChord, SteamIgnoreList, StickAxis,
};
use super::telemetry::{CIRCULARITY_SECTORS, LivePadSnapshot, PollingRateMeter, TelemetryBridge};
use super::{Battery, ControllerInfo};
use crate::CAPTURE_NONE;
use parking_lot::Mutex;

/// Minimum interval between telemetry notifications to GPUI (~60Hz cap).
const TELEMETRY_INTERVAL: Duration = Duration::from_millis(16);
/// Fallback wake interval on platforms where `gilrs::Waker` is a no-op (non-Linux)
/// while the Calibrate & test tab is open so rumble/reset stays prompt.
const TELEMETRY_WAKE: Duration = Duration::from_millis(32);

/// Next wake deadline for live telemetry.
///
/// On Linux (`has_waker == true`), `gilrs::Waker` interrupts `epoll` immediately
/// via `eventfd` on `acquire`, guard `drop`, `queue_rumble`, and `request_reset`,
/// so an idle controller sleeps with `None` (0% idle CPU, 0 wakeups/s).
/// On non-Linux targets (`has_waker == false`), `gilrs::Waker` is a no-op so we
/// keep the bounded `TELEMETRY_WAKE` fallback while telemetry is active.
pub(super) fn telemetry_deadline(
    telemetry_on: bool,
    live_dirty: bool,
    last_sent: Instant,
    now: Instant,
    has_waker: bool,
) -> Option<Instant> {
    if !telemetry_on {
        return None;
    }
    if live_dirty {
        Some(last_sent + TELEMETRY_INTERVAL)
    } else if has_waker {
        None
    } else {
        Some(now + TELEMETRY_WAKE)
    }
}

/// How often battery levels are re-read while a controller is connected.
const BATTERY_REFRESH: Duration = Duration::from_secs(30);
/// Analog trigger threshold for a digital press (e.g. L2 / R2 / LT / RT).
const TRIGGER_PRESS: f32 = 0.5;
/// Analog trigger release threshold (hysteresis).
const TRIGGER_RELEASE: f32 = 0.25;

/// One Linux event device held by `grab` while Big Picture sits in front of a
/// running game, together with the exact per-device `evdev_code -> PadButton`
/// map resolved by `gilrs` (SDL GameControllerDB + physical calibration) so
/// grabbed input matches `gilrs` 1:1 on every controller (including Xbox One S
/// Bluetooth / GuliKit / 8BitDo HID devices).
#[derive(Debug, Clone)]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "used only on Linux")
)]
pub struct GrabDevice {
    pub path: PathBuf,
    pub kind: ControllerKind,
    /// Stable controller identity key (`"vvvv:pppp"` or `"name:<lowercase>"`)
    /// used to look up per-controller game remaps.
    pub profile_key: String,
    /// Per-device `evdev_code -> PadButton` map with global UI calibration applied.
    pub key_map: HashMap<u16, PadButton>,
    /// Uncalibrated physical `evdev_code -> PadButton` map (with Xbox face fix only)
    /// used by the virtual Xbox 360 pad so per-game remap profiles apply cleanly.
    pub raw_key_map: HashMap<u16, PadButton>,
}

/// Settings shared with the GPUI side, updated live when settings change.
pub struct SharedConfig {
    pub disabled: AtomicBool,
    #[cfg(target_os = "linux")]
    guide_in_game: AtomicBool,
    #[cfg(target_os = "linux")]
    steam: steam::Requests,
    #[cfg(target_os = "linux")]
    pub(crate) capture: capture::Request,
    #[cfg(target_os = "linux")]
    pub(crate) uinput: crate::uinput_linux::Hotplug,
    pub initial_ms: AtomicU32,
    pub repeat_ms: AtomicU32,
    /// The active Guide + button chords, lock-free packed by [`pack_chords`].
    chords: AtomicU64,
    /// The event devices of the controllers read (Linux), which the overlay
    /// holds from the game while it is open.
    pub devices: Mutex<Vec<GrabDevice>>,
    /// Live telemetry bridge (opt-in 60Hz snapshots + one-shot rumble commands).
    pub telemetry: Arc<TelemetryBridge>,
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
            #[cfg(target_os = "linux")]
            guide_in_game: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            steam: Default::default(),
            #[cfg(target_os = "linux")]
            capture: Default::default(),
            #[cfg(target_os = "linux")]
            uinput: Default::default(),
            initial_ms: AtomicU32::new(initial_ms),
            repeat_ms: AtomicU32::new(repeat_ms),
            chords: AtomicU64::new(pack_chords(chords)),
            devices: Mutex::new(Vec::new()),
            telemetry: Arc::new(TelemetryBridge::default()),
            hold_button: AtomicU8::new(0),
            hold_ms: AtomicU32::new(1000),
            big_picture: AtomicBool::new(false),
            focus_changes: AtomicU64::new(0),
            capturing,
        }
    }

    /// Follow the overlay's chord settings.
    pub fn set_chords(&self, chords: Chords) {
        self.chords.store(pack_chords(chords), Ordering::Relaxed);
    }

    pub fn chords(&self) -> Chords {
        unpack_chords(self.chords.load(Ordering::Relaxed))
    }

    /// Follow `iroriUi.bigPictureHoldButton` and `bigPictureHoldMs`.
    pub fn set_hold(&self, ui: &irori_core::settings::UiPrefs) {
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

    pub fn timing(&self) -> (Duration, Duration) {
        (
            Duration::from_millis(self.initial_ms.load(Ordering::Relaxed) as u64),
            Duration::from_millis(self.repeat_ms.load(Ordering::Relaxed) as u64),
        )
    }
}

/// Pack a [`PadButton`] into one byte (`0` = none, `1..=17` = index in `CALIBRATION_ORDER`).
fn encode_pad_button(btn: Option<PadButton>) -> u64 {
    let Some(btn) = btn else {
        return 0;
    };
    super::bindings::CALIBRATION_ORDER
        .iter()
        .position(|&b| b == btn)
        .map_or(0, |ix| (ix + 1) as u64)
}

fn decode_pad_button(code: u64) -> Option<PadButton> {
    let ix = usize::try_from(code.checked_sub(1)?).ok()?;
    super::bindings::CALIBRATION_ORDER.get(ix).copied()
}

/// [`Chords`] packed lock-free into a single `u64` for [`SharedConfig`].
fn pack_chords(chords: Chords) -> u64 {
    let (vol_up, vol_down) = chords
        .volume
        .map_or((None, None), |(u, d)| (Some(u), Some(d)));
    encode_pad_button(chords.clip)
        | (encode_pad_button(chords.screenshot) << 8)
        | (encode_pad_button(chords.moment) << 16)
        | (encode_pad_button(vol_up) << 24)
        | (encode_pad_button(vol_down) << 32)
        | (encode_pad_button(chords.osk) << 40)
}

fn unpack_chords(bits: u64) -> Chords {
    let clip = decode_pad_button(bits & 0xFF);
    let screenshot = decode_pad_button((bits >> 8) & 0xFF);
    let moment = decode_pad_button((bits >> 16) & 0xFF);
    let volume = decode_pad_button((bits >> 24) & 0xFF).zip(decode_pad_button((bits >> 32) & 0xFF));
    let osk = decode_pad_button((bits >> 40) & 0xFF);
    Chords {
        clip,
        screenshot,
        moment,
        osk,
        volume,
    }
}

/// What the reader reports to the GPUI side.
pub enum Message {
    /// Input bound to its source connection and in-game lease.
    #[cfg(target_os = "linux")]
    Routed(capture::Routed),
    /// A Linux Guide action tied to the game and focus that saw the press.
    #[cfg(target_os = "linux")]
    InGameGuide {
        kind: ControllerKind,
        chord: Option<Chord>,
        focus: u64,
        dispatch: Option<crate::grab::GuideDispatch>,
    },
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
    /// Throttled (~60Hz) notification that [`TelemetryBridge::latest`] updated.
    Telemetry,
    /// `Select + Start` (`Back + Start`) pressed together on a controller:
    /// toggle between a running game and Big Picture (or the overlay if on).
    BackStart,
    /// Continuous right-stick scroll delta (pixels per tick) for desktop screens.
    Scroll {
        dx: f32,
        dy: f32,
        kind: ControllerKind,
    },
}

/// How holding the button that opens Big Picture goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldEvent {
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
    route: Route,
    stick_x: StickAxis,
    stick_y: StickAxis,
    right_stick_x: f32,
    right_stick_y: f32,
    left_trigger: TriggerLatch,
    right_trigger: TriggerLatch,
    /// Kernel driver name, read once when it connects (Linux).
    driver: Option<String>,
    /// Linux input `id/bustype` (`0x0003` USB, `0x0005` Bluetooth), read once on connect.
    bus_type: Option<u16>,
    /// Parent USB device `product` descriptor string, read once on connect (Linux).
    usb_product: Option<String>,
    /// Its Bluetooth address, read once when it connects (Linux).
    bluetooth: Option<String>,
    /// Its top and left face buttons come in each other's names (see
    /// [`swaps_north_west`]).
    swap_north_west: bool,
}

use probe::*;

/// Pull the next `gilrs` event with only `axis_dpad_to_button` applied,
/// bypassing the default `Jitter` and `deadzone` filters so telemetry reads
/// raw unfiltered stick axes while Big Picture still applies its own
/// hysteresis thresholds (`StickAxis` / `TRIGGER_PRESS`).
fn next_raw_event(
    gilrs: &mut Gilrs,
    blocking: bool,
    deadline: Option<Instant>,
) -> Option<gilrs::Event> {
    loop {
        let raw = if blocking {
            let timeout = deadline.map(|d| d.saturating_duration_since(Instant::now()));
            gilrs.next_event_blocking(timeout)
        } else {
            gilrs.next_event()
        };
        let ev = raw.filter_ev(&axis_dpad_to_button, gilrs);
        match ev {
            Some(ev) if ev.is_dropped() => {
                // A hat already held at connect has no prior down in
                // gilrs. Its first centre report still wakes the neutral
                // gate, without generating a D-pad button or navigation.
                #[cfg(target_os = "linux")]
                if let Some(gilrs::EventType::AxisChanged(axis, value, _)) = raw.map(|ev| ev.event)
                    && capture::dropped_hat_center(axis, value)
                {
                    return raw;
                }
                continue;
            }
            Some(ev) => {
                gilrs.update(&ev);
                return Some(ev);
            }
            None => return None,
        }
    }
}

struct Reader {
    shared: Arc<SharedConfig>,
    tx: UnboundedSender<Message>,
    devices: HashMap<GamepadId, Device>,
    held: Vec<(GamepadId, Source, GamepadInput)>,
    repeater: Repeater,
    right_scroll: RightStickScroll,
    dedupe: Deduper,
    guide: GuideTap,
    #[cfg(target_os = "linux")]
    grabs: guide::GuideGrabs,
    #[cfg(target_os = "linux")]
    sources: HashMap<GamepadId, capture::Pad>,
    #[cfg(target_os = "linux")]
    capture_seen: u64,
    #[cfg(target_os = "linux")]
    mirror: Option<steam::Mirror>,
    #[cfg(target_os = "linux")]
    retired_mirror: Option<steam::Retired<GamepadId>>,
    hold: HoldTimer,
    /// [`SharedConfig::focus_changes`] when last looked at.
    focus_seen: u64,
    /// The button the hold under way is on.
    holding: Option<PadButton>,
    /// Per-device `Select + Start` (`Back + Start`) chord tracking.
    select_start: HashMap<GamepadId, SelectStartChord>,
    steam_ignored: SteamIgnoreList,
    controllers: Vec<ControllerInfo>,
    last_battery: Instant,
    /// Live telemetry snapshot updated only while [`TelemetryBridge::is_active`].
    live_snap: LivePadSnapshot,
    live_pad_id: Option<GamepadId>,
    live_dirty: bool,
    telemetry_was_active: bool,
    last_telemetry_sent: Instant,
    polling_meter: PollingRateMeter,
    left_sectors: [f32; CIRCULARITY_SECTORS],
    right_sectors: [f32; CIRCULARITY_SECTORS],
    stick_batch: StickSampleBatch,
    live_reset_epoch: u64,
    /// Keep the active force-feedback effect alive until its stop deadline.
    active_rumble: Option<(Effect, Instant)>,
}

/// Run the reader until the GPUI side drops its receiver.
pub fn run(shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) {
    let mut gilrs = match GilrsBuilder::new()
        .with_force_feedback(true)
        .with_default_filters(false)
        .set_update_state(false)
        .build()
    {
        Ok(g) => g,
        Err(e) => {
            tracing::warn!("controller support unavailable: {e}");
            return;
        }
    };
    shared.telemetry.set_waker(gilrs.waker());
    let mut reader = Reader::new(shared, tx);
    reader.refresh_devices(&gilrs);

    loop {
        if reader.tx.is_closed() {
            return;
        }
        let (initial, interval) = reader.shared.timing();
        reader.repeater.set_timing(initial, interval);

        let now = Instant::now();
        let telemetry_on = reader.shared.telemetry.is_active();
        if let Some(cmd) = reader.shared.telemetry.take_rumble() {
            reader.play_rumble(cmd, &mut gilrs);
        }
        let battery_due =
            (!reader.controllers.is_empty()).then(|| reader.last_battery + BATTERY_REFRESH);
        let telemetry_due = telemetry_deadline(
            telemetry_on,
            reader.live_dirty,
            reader.last_telemetry_sent,
            now,
            cfg!(target_os = "linux"),
        );
        let rumble_due = reader.active_rumble.as_ref().map(|(_, stop_at)| *stop_at);
        let deadline = [
            #[cfg(target_os = "linux")]
            reader.grabs.deadline(),
            #[cfg(target_os = "linux")]
            reader.capture_deadline(),
            #[cfg(target_os = "linux")]
            reader.mirror.as_ref().and_then(steam::Mirror::deadline),
            reader.repeater.deadline(),
            reader.right_scroll.deadline(),
            battery_due,
            reader.hold.deadline(),
            telemetry_due,
            rumble_due,
        ]
        .into_iter()
        .flatten()
        .min();

        let started = Instant::now();
        match next_raw_event(&mut gilrs, true, deadline) {
            Some(event) => {
                reader.record_telemetry_event(&event, &gilrs);
                reader.handle(event, &gilrs);
                while let Some(more) = next_raw_event(&mut gilrs, false, None) {
                    reader.record_telemetry_event(&more, &gilrs);
                    reader.handle(more, &gilrs);
                }
                reader.finish_telemetry_batch(&gilrs);
            }
            None if deadline.is_none() && started.elapsed() < Duration::from_millis(1) => {
                // The backend failed without blocking (epoll error); back off
                // instead of spinning.
                std::thread::sleep(Duration::from_millis(250));
            }
            None => {}
        }

        let now = Instant::now();
        #[cfg(target_os = "linux")]
        {
            reader.settle_guides(&gilrs, now);
            reader.settle_capture(&gilrs, now);
            reader.settle_mirror(&gilrs, now);
        }
        let telemetry_active = reader.shared.telemetry.is_active();
        if reader
            .active_rumble
            .as_ref()
            .is_some_and(|(_, stop_at)| now >= *stop_at)
        {
            reader.stop_rumble();
        }
        if let Some(cmd) = reader.shared.telemetry.take_rumble() {
            reader.play_rumble(cmd, &mut gilrs);
        }
        let reset_epoch = reader.shared.telemetry.reset_epoch();
        if reset_epoch != reader.live_reset_epoch {
            reader.live_reset_epoch = reset_epoch;
            reader.clear_telemetry_peaks();
            if telemetry_active {
                reader.live_snap.left_sectors = reader.left_sectors;
                reader.live_snap.right_sectors = reader.right_sectors;
                reader.live_snap.reset_epoch = reset_epoch;
                reader.flush_telemetry(now);
            }
        }
        if telemetry_active {
            if !reader.telemetry_was_active {
                reader.clear_telemetry_peaks();
                // Push an immediate baseline snapshot as soon as the Test tab opens
                // so resting drift, triggers, and rumble support show before any stick motion.
                if let Some(id) = reader
                    .live_pad_id
                    .filter(|id| reader.devices.get(id).is_some_and(|d| !d.ignored))
                    .or_else(|| {
                        gilrs
                            .gamepads()
                            .find(|(id, _)| reader.devices.get(id).is_some_and(|d| !d.ignored))
                            .map(|(id, _)| id)
                    })
                {
                    reader.sync_live_snapshot_from_pad(id, &gilrs);
                    reader.flush_telemetry(now);
                }
            }
            if reader.live_dirty
                && now.duration_since(reader.last_telemetry_sent) >= TELEMETRY_INTERVAL
            {
                reader.flush_telemetry(now);
            }
        }
        reader.telemetry_was_active = telemetry_active;
        if reader.shared.capturing.load(Ordering::Acquire) != CAPTURE_NONE || !reader.enabled() {
            reader.repeater.reset();
            reader.right_scroll.reset();
            if reader.hold.cancel() {
                reader.holding = None;
                reader.send_hold(HoldEvent::Cancelled);
            }
        } else {
            if let Some(input) = reader.repeater.poll(now)
                && let Some(&(id, ..)) = reader.held.last()
            {
                reader.emit(id, input, reader.held_kind());
            }
            if let Some((dx, dy, kind)) = reader.right_scroll.poll(now)
                && let Err(e) = reader.tx.unbounded_send(Message::Scroll { dx, dy, kind })
            {
                tracing::debug!("gamepad scroll channel closed: {e}");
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
    fn new(shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) -> Self {
        let (initial, interval) = shared.timing();
        let now = Instant::now();
        let initial_reset_epoch = shared.telemetry.reset_epoch();
        Self {
            shared,
            tx,
            devices: HashMap::new(),
            held: Vec::new(),
            repeater: Repeater::new(initial, interval),
            right_scroll: RightStickScroll::default(),
            dedupe: Deduper::default(),
            guide: GuideTap::default(),
            #[cfg(target_os = "linux")]
            grabs: guide::GuideGrabs::default(),
            #[cfg(target_os = "linux")]
            sources: HashMap::new(),
            #[cfg(target_os = "linux")]
            capture_seen: 0,
            #[cfg(target_os = "linux")]
            mirror: None,
            #[cfg(target_os = "linux")]
            retired_mirror: None,
            hold: HoldTimer::default(),
            focus_seen: 0,
            holding: None,
            select_start: HashMap::new(),
            steam_ignored: SteamIgnoreList::from_env(),
            controllers: Vec::new(),
            last_battery: now,
            live_snap: LivePadSnapshot::default(),
            live_pad_id: None,
            live_dirty: false,
            telemetry_was_active: false,
            last_telemetry_sent: now,
            polling_meter: PollingRateMeter::new(),
            left_sectors: [0.0; CIRCULARITY_SECTORS],
            right_sectors: [0.0; CIRCULARITY_SECTORS],
            stick_batch: StickSampleBatch::default(),
            live_reset_epoch: initial_reset_epoch,
            active_rumble: None,
        }
    }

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

    fn send_for(&self, _id: GamepadId, message: Message) {
        #[cfg(target_os = "linux")]
        let message = self.route(_id, message);
        if self.tx.unbounded_send(message).is_err() {
            tracing::debug!("gamepad channel closed");
        }
    }

    fn emit(&mut self, id: GamepadId, input: GamepadInput, kind: ControllerKind) {
        if !self.enabled() {
            self.repeater.reset();
            return;
        }
        self.send_for(id, Message::Input { input, kind });
    }

    fn send_hold(&self, event: HoldEvent) {
        let _ = self.tx.unbounded_send(Message::Hold(event));
    }

    fn refresh_devices(&mut self, gilrs: &Gilrs) {
        let mut devices = HashMap::new();
        for (id, pad) in gilrs.gamepads() {
            let (vendor, product, name) = (pad.vendor_id(), pad.product_id(), pad.name());
            let route =
                Route::classify(vendor, product, [name, pad.os_name()], &self.steam_ignored);
            let previous = self.devices.remove(&id);
            let (
                stick_x,
                stick_y,
                right_stick_x,
                right_stick_y,
                left_trigger,
                right_trigger,
                driver,
                bus_type,
                usb_product,
                bluetooth,
                swap_north_west,
            ) = match previous {
                Some(prev) => (
                    prev.stick_x,
                    prev.stick_y,
                    prev.right_stick_x,
                    prev.right_stick_y,
                    prev.left_trigger,
                    prev.right_trigger,
                    prev.driver,
                    prev.bus_type,
                    prev.usb_product,
                    prev.bluetooth,
                    prev.swap_north_west,
                ),
                None => {
                    let driver = kernel_driver(&pad);
                    let swap_north_west = swaps_north_west(
                        pad.mapping_source() == MappingSource::Driver,
                        driver.as_deref(),
                    );
                    (
                        StickAxis::default(),
                        StickAxis::default(),
                        0.0,
                        0.0,
                        TriggerLatch::default(),
                        TriggerLatch::default(),
                        driver,
                        input_bus_type(&pad),
                        usb_product_string(&pad),
                        bluetooth_address(&pad),
                        swap_north_west,
                    )
                }
            };
            devices.insert(
                id,
                Device {
                    kind: ControllerKind::detect(vendor, product, name),
                    identity: PadIdentity {
                        vendor,
                        product,
                        name: name.to_string(),
                    },
                    route,
                    ignored: route.ignored(false),
                    stick_x,
                    stick_y,
                    right_stick_x,
                    right_stick_y,
                    left_trigger,
                    right_trigger,
                    driver,
                    bus_type,
                    usb_product,
                    bluetooth,
                    swap_north_west,
                },
            );
        }
        for gone in self.devices.keys() {
            if !devices.contains_key(gone) {
                self.right_scroll.forget_device(usize::from(*gone));
                if self.hold.cancel_device(usize::from(*gone)) {
                    self.holding = None;
                    self.send_hold(HoldEvent::Cancelled);
                }
            }
        }
        self.devices = devices;
        let has_source = self.devices.values().any(|d| d.route == Route::Source);
        for d in self.devices.values_mut() {
            d.ignored = d.route.ignored(has_source);
        }
        #[cfg(target_os = "linux")]
        {
            self.classify_steam(gilrs, has_source);
            self.sources.retain(|id, _| self.devices.contains_key(id));
            self.settle_capture(gilrs, Instant::now());
        }
        self.select_start
            .retain(|id, _| self.devices.contains_key(id));
        self.publish_paths(gilrs);
        let devices = &self.devices;
        self.held.retain(|(id, ..)| devices.contains_key(id));
        if self.held.is_empty() {
            self.repeater.reset();
        }
        self.publish_controllers(gilrs);
    }

    #[cfg(not(target_os = "linux"))]
    fn publish_paths(&self, _gilrs: &Gilrs) {}
}

#[cfg(test)]
mod tests;
