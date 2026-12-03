//! The controller reader thread. It blocks in gilrs (epoll on Linux) until an
//! event arrives or the next directional repeat / battery refresh is due, so
//! an idle controller costs no CPU.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures::channel::mpsc::UnboundedSender;
#[cfg(target_os = "linux")]
use gilrs::LinuxGamepadExt as _;
use gilrs::ev::filter::{Filter as _, axis_dpad_to_button};
use gilrs::ff::{
    BaseEffect, BaseEffectType, Effect, EffectBuilder, Envelope, Repeat, Replay, Ticks,
};
use gilrs::{Axis, Button, EventType, GamepadId, Gilrs, GilrsBuilder, MappingSource, PowerInfo};

use super::capture::{CAPTURE_CALIBRATED, CAPTURE_NONE};
use super::input::{
    AxisChange, Chord, Chords, ControllerKind, Deduper, GamepadInput, GuideTap, HoldRelease,
    HoldTimer, PadButton, PadIdentity, Repeater, SteamIgnoreList, StickAxis, is_ignored_device,
    is_steam_virtual_gamepad,
};
use super::telemetry::{
    CIRCULARITY_SECTORS, LivePadSnapshot, PollingRateMeter, RumbleCommand, RumblePattern,
    TelemetryBridge, button_bit, record_circularity_sector,
};
use super::{Battery, ConnectionKind, ControllerInfo};
use parking_lot::Mutex;

/// Minimum interval between telemetry notifications to GPUI (~60Hz cap).
const TELEMETRY_INTERVAL: Duration = Duration::from_millis(16);
/// Maximum wake interval while the Calibrate & test tab is open (for prompt rumble).
const TELEMETRY_WAKE: Duration = Duration::from_millis(32);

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
    /// The active Guide + button chords, lock-free packed by [`pack_chords`].
    chords: AtomicU64,
    /// The event devices of the controllers read (Linux), which the overlay
    /// holds from the game while it is open.
    pub devices: Mutex<Vec<(PathBuf, ControllerKind)>>,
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
    pub(crate) fn set_chords(&self, chords: Chords) {
        self.chords.store(pack_chords(chords), Ordering::Relaxed);
    }

    fn chords(&self) -> Chords {
        unpack_chords(self.chords.load(Ordering::Relaxed))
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
}

fn unpack_chords(bits: u64) -> Chords {
    let clip = decode_pad_button(bits & 0xFF);
    let screenshot = decode_pad_button((bits >> 8) & 0xFF);
    let moment = decode_pad_button((bits >> 16) & 0xFF);
    let volume = decode_pad_button((bits >> 24) & 0xFF).zip(decode_pad_button((bits >> 32) & 0xFF));
    Chords {
        clip,
        screenshot,
        moment,
        volume,
    }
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
    /// Throttled (~60Hz) notification that [`TelemetryBridge::latest`] updated.
    Telemetry,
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

/// Linux input `id/bustype` (`0x0003` = USB, `0x0005` = Bluetooth), read once on connect.
#[cfg(target_os = "linux")]
fn input_bus_type(pad: &gilrs::Gamepad<'_>) -> Option<u16> {
    let node = pad.devpath().file_name()?;
    let raw = std::fs::read_to_string(
        std::path::Path::new("/sys/class/input")
            .join(node)
            .join("device/id/bustype"),
    )
    .ok()?;
    u16::from_str_radix(raw.trim(), 16).ok()
}

#[cfg(not(target_os = "linux"))]
fn input_bus_type(_pad: &gilrs::Gamepad<'_>) -> Option<u16> {
    None
}

/// USB device `product` string (e.g. "Xbox Wireless Adapter for Windows" or
/// "8BitDo Ultimate 2.4g Receiver") read once from the sysfs USB ancestor.
#[cfg(target_os = "linux")]
fn usb_product_string(pad: &gilrs::Gamepad<'_>) -> Option<String> {
    let node = pad.devpath().file_name()?;
    let start = std::path::Path::new("/sys/class/input")
        .join(node)
        .join("device");
    let mut cur = std::fs::canonicalize(start).ok()?;
    for _ in 0..5 {
        if cur.join("idVendor").is_file()
            && let Ok(product) = std::fs::read_to_string(cur.join("product"))
        {
            let trimmed = product.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if !cur.pop() {
            break;
        }
    }
    None
}

#[cfg(not(target_os = "linux"))]
fn usb_product_string(_pad: &gilrs::Gamepad<'_>) -> Option<String> {
    None
}

const BUS_USB: u16 = 0x0003;
const BUS_BLUETOOTH: u16 = 0x0005;

struct ConnectionProbe<'a> {
    bus_type: Option<u16>,
    has_bluetooth_addr: bool,
    driver: Option<&'a str>,
    name: &'a str,
    usb_product: Option<&'a str>,
    vendor: Option<u16>,
    product: Option<u16>,
    sdl_guid: Option<&'a str>,
    battery: Battery,
}

fn is_wireless_dongle_driver(driver: &str) -> bool {
    matches!(
        driver,
        "xone_dongle"
            | "xone-dongle"
            | "xow"
            | "hid-logitech-dj"
            | "hid-logitech-hidpp"
            | "hid-steam"
    )
}

fn is_known_wireless_dongle_vid_pid(vendor: u16, product: u16) -> bool {
    match vendor {
        // Microsoft Xbox Wireless Adapter (Xbox 360 & Xbox One / Series dongles)
        0x045e => matches!(product, 0x0291 | 0x0719 | 0x02e6 | 0x02fe),
        // Valve Steam Controller wireless dongle
        0x28de => product == 0x1142,
        // Sony DualShock 4 USB Wireless Adaptor
        0x054c => product == 0x0ba0,
        // Logitech F710 wireless gamepad receiver
        0x046d => product == 0xc21f,
        // 8BitDo 2.4G & Ultimate wireless receivers
        0x2dc8 => matches!(product, 0x3010..=0x301a | 0x3106..=0x310a),
        _ => false,
    }
}

fn has_wireless_24ghz_marker(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    [
        "2.4g",
        "2.4 ghz",
        "2.4ghz",
        "wireless adapter",
        "wireless adaptor",
        "wireless receiver",
        "wireless dongle",
        "dongle",
        "receiver",
        "lightspeed",
        "slipstream",
        "hyperspeed",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn detect_connection_kind(probe: &ConnectionProbe<'_>) -> ConnectionKind {
    // SDL GUID starts with 16-bit little-endian Linux bustype ("0500" = BT, "0300" = USB).
    let guid_bus = probe.sdl_guid.and_then(|g| {
        if g.len() < 4 {
            return None;
        }
        let lo = u8::from_str_radix(&g[0..2], 16).ok()?;
        let hi = u8::from_str_radix(&g[2..4], 16).ok()?;
        Some(u16::from_le_bytes([lo, hi]))
    });
    let effective_bus = probe.bus_type.or(guid_bus);

    // 1. Bluetooth is unambiguous via kernel bus or Bluetooth MAC address.
    if probe.has_bluetooth_addr || effective_bus == Some(BUS_BLUETOOTH) {
        return ConnectionKind::Bluetooth;
    }

    // 2. Known 2.4 GHz USB wireless receivers / dongles.
    if probe.driver.is_some_and(is_wireless_dongle_driver) {
        return ConnectionKind::Wireless24GHz;
    }
    if let (Some(v), Some(p)) = (probe.vendor, probe.product)
        && is_known_wireless_dongle_vid_pid(v, p)
    {
        return ConnectionKind::Wireless24GHz;
    }
    if has_wireless_24ghz_marker(probe.name)
        || probe.usb_product.is_some_and(has_wireless_24ghz_marker)
    {
        return ConnectionKind::Wireless24GHz;
    }
    // A USB-bus controller reporting a discharging battery cannot be powered over a wire.
    if effective_bus == Some(BUS_USB) && matches!(probe.battery, Battery::Discharging(_)) {
        return ConnectionKind::Wireless24GHz;
    }

    // 3. Standard wired USB controller.
    if effective_bus == Some(BUS_USB) || matches!(probe.battery, Battery::Wired) {
        return ConnectionKind::Wired;
    }

    ConnectionKind::Unknown
}

/// Coalesces X and Y axis events sharing the same hardware report timestamp
/// (e.g. one Linux `evdev` `SYN_REPORT` packet) before committing the stick
/// coordinates into the high-rate circularity sector arrays. Prevents phantom
/// `(new_x, old_y)` corner spikes while capturing every real 125 Hz - 1000 Hz report.
#[derive(Clone, Copy)]
struct PendingStickSample {
    pad_key: usize,
    time: SystemTime,
    left: (f32, f32),
    right: (f32, f32),
}

#[derive(Default)]
struct StickSampleBatch {
    pending: Option<PendingStickSample>,
}

impl StickSampleBatch {
    fn push(
        &mut self,
        pad_key: usize,
        time: SystemTime,
        left: (f32, f32),
        right: (f32, f32),
        left_sectors: &mut [f32; CIRCULARITY_SECTORS],
        right_sectors: &mut [f32; CIRCULARITY_SECTORS],
    ) {
        if let Some(prev) = self.pending
            && (prev.pad_key != pad_key || prev.time != time)
        {
            record_circularity_sector(left_sectors, prev.left);
            record_circularity_sector(right_sectors, prev.right);
        }
        self.pending = Some(PendingStickSample {
            pad_key,
            time,
            left,
            right,
        });
    }

    fn flush(
        &mut self,
        left_sectors: &mut [f32; CIRCULARITY_SECTORS],
        right_sectors: &mut [f32; CIRCULARITY_SECTORS],
    ) {
        if let Some(sample) = self.pending.take() {
            record_circularity_sector(left_sectors, sample.left);
            record_circularity_sector(right_sectors, sample.right);
        }
    }

    fn clear(&mut self) {
        self.pending = None;
    }
}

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
            Some(ev) if ev.is_dropped() => continue,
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
pub(crate) fn run(shared: Arc<SharedConfig>, tx: UnboundedSender<Message>) {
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
    let (initial, interval) = shared.timing();
    let now = Instant::now();
    let initial_reset_epoch = shared.telemetry.reset_epoch();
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
    };
    reader.refresh_devices(&gilrs);

    loop {
        if reader.tx.is_closed() {
            return;
        }
        let (initial, interval) = reader.shared.timing();
        reader.repeater.set_timing(initial, interval);

        let now = Instant::now();
        let telemetry_on = reader.shared.telemetry.is_active();
        if telemetry_on && let Some(cmd) = reader.shared.telemetry.take_rumble() {
            reader.play_rumble(cmd, &mut gilrs);
        }
        let battery_due =
            (!reader.controllers.is_empty()).then(|| reader.last_battery + BATTERY_REFRESH);
        let telemetry_due = telemetry_on.then(|| {
            if reader.live_dirty {
                reader.last_telemetry_sent + TELEMETRY_INTERVAL
            } else {
                now + TELEMETRY_WAKE
            }
        });
        let rumble_due = reader.active_rumble.as_ref().map(|(_, stop_at)| *stop_at);
        let deadline = [
            reader.repeater.deadline(),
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
                reader.handle(event.id, event.event, &gilrs);
                while let Some(more) = next_raw_event(&mut gilrs, false, None) {
                    reader.record_telemetry_event(&more, &gilrs);
                    reader.handle(more.id, more.event, &gilrs);
                }
                reader.finish_telemetry_batch();
            }
            None if deadline.is_none() && started.elapsed() < Duration::from_millis(1) => {
                // The backend failed without blocking (epoll error); back off
                // instead of spinning.
                std::thread::sleep(Duration::from_millis(250));
            }
            None => {}
        }

        let now = Instant::now();
        let telemetry_active = reader.shared.telemetry.is_active();
        if reader
            .active_rumble
            .as_ref()
            .is_some_and(|(_, stop_at)| now >= *stop_at || !telemetry_active)
        {
            reader.stop_rumble();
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
            if let Some(cmd) = reader.shared.telemetry.take_rumble() {
                reader.play_rumble(cmd, &mut gilrs);
            }
            if reader.live_dirty
                && now.duration_since(reader.last_telemetry_sent) >= TELEMETRY_INTERVAL
            {
                reader.flush_telemetry(now);
            }
        }
        reader.telemetry_was_active = telemetry_active;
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
            let (
                stick_x,
                stick_y,
                left_trigger_pressed,
                right_trigger_pressed,
                driver,
                bus_type,
                usb_product,
                bluetooth,
                swap_north_west,
            ) = match previous {
                Some(prev) => (
                    prev.stick_x,
                    prev.stick_y,
                    prev.left_trigger_pressed,
                    prev.right_trigger_pressed,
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
                        false,
                        false,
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
                    ignored: is_ignored_device(vendor, product, name)
                        || self.steam_ignored.ignores(vendor, product),
                    stick_x,
                    stick_y,
                    left_trigger_pressed,
                    right_trigger_pressed,
                    driver,
                    bus_type,
                    usb_product,
                    bluetooth,
                    swap_north_west,
                },
            );
        }
        // When Steam runs in the background on desktop, it creates a virtual
        // uinput mirror ("Steam Virtual Gamepad", 28de:11ff) alongside the real
        // physical pad. Ignore the mirror whenever a real physical controller is
        // already visible, while preserving it on Steam Deck Gaming Mode / Remote
        // Play where Steam hides the physical device via SteamIgnoreList.
        let has_physical = devices.values().any(|d| {
            !d.ignored
                && !is_steam_virtual_gamepad(
                    d.identity.vendor,
                    d.identity.product,
                    &d.identity.name,
                )
        });
        if has_physical {
            for d in devices.values_mut() {
                if is_steam_virtual_gamepad(d.identity.vendor, d.identity.product, &d.identity.name)
                {
                    d.ignored = true;
                }
            }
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
        let mut paths = Vec::new();
        for (id, pad) in gilrs.gamepads() {
            let Some(device) = self.devices.get(&id).filter(|d| !d.ignored) else {
                continue;
            };
            paths.push((pad.devpath().to_path_buf(), device.kind));
        }
        *self.shared.devices.lock() = paths;
    }

    #[cfg(not(target_os = "linux"))]
    fn publish_paths(&self, _gilrs: &Gilrs) {}

    fn clear_telemetry_peaks(&mut self) {
        self.left_sectors = [0.0; CIRCULARITY_SECTORS];
        self.right_sectors = [0.0; CIRCULARITY_SECTORS];
        self.stick_batch.clear();
    }

    fn finish_telemetry_batch(&mut self) {
        if !self.shared.telemetry.is_active() {
            self.stick_batch.clear();
            return;
        }
        self.stick_batch
            .flush(&mut self.left_sectors, &mut self.right_sectors);
        self.live_snap.left_sectors = self.left_sectors;
        self.live_snap.right_sectors = self.right_sectors;
        self.live_snap.reset_epoch = self.live_reset_epoch;
    }

    fn sync_live_snapshot_from_pad(&mut self, id: GamepadId, gilrs: &Gilrs) {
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
        let norm_axis = |v: f32| -> f32 {
            let clamped = v.clamp(-1.0, 1.0);
            if clamped.abs() < 1e-4 { 0.0 } else { clamped }
        };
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

        self.live_snap = LivePadSnapshot {
            identity: device.identity.clone(),
            kind: device.kind,
            left_stick: (lx, ly),
            right_stick: (rx, ry),
            left_sectors: self.left_sectors,
            right_sectors: self.right_sectors,
            reset_epoch: self.live_reset_epoch,
            left_trigger: lt.clamp(0.0, 1.0),
            right_trigger: rt.clamp(0.0, 1.0),
            pressed_mask: mask,
            polling_hz: self.polling_meter.hz(),
            rumble_supported: pad.is_ff_supported(),
        };
        self.live_dirty = true;
    }

    fn record_telemetry_event(&mut self, event: &gilrs::Event, gilrs: &Gilrs) {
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
            if let Ok(dur) = event.time.duration_since(UNIX_EPOCH) {
                self.polling_meter.record(dur.as_nanos() as u64);
            } else if let Ok(dur) = SystemTime::now().duration_since(UNIX_EPOCH) {
                self.polling_meter.record(dur.as_nanos() as u64);
            }
            self.sync_live_snapshot_from_pad(event.id, gilrs);
            self.stick_batch.push(
                usize::from(event.id),
                event.time,
                self.live_snap.left_stick,
                self.live_snap.right_stick,
                &mut self.left_sectors,
                &mut self.right_sectors,
            );
        }
    }

    fn flush_telemetry(&mut self, now: Instant) {
        self.live_dirty = false;
        self.last_telemetry_sent = now;
        self.shared.telemetry.publish(self.live_snap.clone());
        let _ = self.tx.unbounded_send(Message::Telemetry);
    }

    fn stop_rumble(&mut self) {
        if let Some((effect, _)) = self.active_rumble.take() {
            let _ = effect.stop();
        }
    }

    fn play_rumble(&mut self, cmd: RumbleCommand, gilrs: &mut Gilrs) {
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
                // Smooth swell up and fade down.
                let dur = cmd.duration_ms.clamp(400, 1500);
                let ramp = dur / 2;
                let replay = Replay {
                    after: Ticks::from_ms(0),
                    play_for: Ticks::from_ms(dur),
                    with_delay: Ticks::from_ms(0),
                };
                let env = Envelope {
                    attack_length: Ticks::from_ms(ramp),
                    attack_level: 0.15,
                    fade_length: Ticks::from_ms(ramp),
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
        if let Ok(effect) = builder.gamepads(&[id]).finish(gilrs) {
            let _ = effect.play();
            let stop_at = Instant::now() + Duration::from_millis(u64::from(total_ms) + 40);
            self.active_rumble = Some((effect, stop_at));
        }
    }

    fn publish_controllers(&mut self, gilrs: &Gilrs) {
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
        // A chord with Guide held (clip, screenshot, moment, volume), even
        // while a game has focus or if the button has no UI navigation job.
        let chords = self.shared.chords();
        if let Some(chord) = Chord::of(button, chords)
            && self.guide.chord(usize::from(id), Instant::now())
        {
            if self.enabled() {
                let _ = self.tx.unbounded_send(Message::Chord(chord));
            }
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

    #[test]
    fn detects_bluetooth_wireless_24ghz_and_wired_connections() {
        // Bluetooth via Linux BUS_BLUETOOTH or SDL GUID header "0500".
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_BLUETOOTH),
                has_bluetooth_addr: false,
                driver: Some("hid-playstation"),
                name: "DualSense Wireless Controller",
                usb_product: None,
                vendor: Some(0x054c),
                product: Some(0x0ce6),
                sdl_guid: None,
                battery: Battery::Discharging(80),
            }),
            ConnectionKind::Bluetooth
        );
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: None,
                has_bluetooth_addr: false,
                driver: None,
                name: "Xbox Wireless Controller",
                usb_product: None,
                vendor: Some(0x045e),
                product: Some(0x0b13),
                sdl_guid: Some("050000005e040000130b000009050000"),
                battery: Battery::Discharging(65),
            }),
            ConnectionKind::Bluetooth
        );

        // 2.4 GHz via xone_dongle driver, known VID:PID, marker, or discharging on USB.
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("xone_dongle"),
                name: "Xbox Wireless Controller",
                usb_product: None,
                vendor: Some(0x045e),
                product: Some(0x0b12),
                sdl_guid: None,
                battery: Battery::Full,
            }),
            ConnectionKind::Wireless24GHz
        );
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("xpad"),
                name: "8BitDo Ultimate 2.4G Wireless Controller",
                usb_product: None,
                vendor: Some(0x2dc8),
                product: Some(0x3106),
                sdl_guid: None,
                battery: Battery::Unknown,
            }),
            ConnectionKind::Wireless24GHz
        );
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("hid-generic"),
                name: "GuliKit Controller",
                usb_product: Some("GuliKit Wireless Adapter"),
                vendor: Some(0x1234),
                product: Some(0x5678),
                sdl_guid: None,
                battery: Battery::Unknown,
            }),
            ConnectionKind::Wireless24GHz
        );
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("xpad"),
                name: "Generic Pad",
                usb_product: None,
                vendor: Some(0x1234),
                product: Some(0x5678),
                sdl_guid: None,
                battery: Battery::Discharging(50),
            }),
            ConnectionKind::Wireless24GHz
        );

        // Wired USB (including DualSense charging on a USB cable).
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("hid-playstation"),
                name: "DualSense Wireless Controller",
                usb_product: Some("DualSense Wireless Controller"),
                vendor: Some(0x054c),
                product: Some(0x0ce6),
                sdl_guid: None,
                battery: Battery::Charging(40),
            }),
            ConnectionKind::Wired
        );
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(BUS_USB),
                has_bluetooth_addr: false,
                driver: Some("xpad"),
                name: "Microsoft Xbox Series S|X Controller",
                usb_product: None,
                vendor: Some(0x045e),
                product: Some(0x0b12),
                sdl_guid: None,
                battery: Battery::Wired,
            }),
            ConnectionKind::Wired
        );

        // Virtual devices stay Unknown.
        assert_eq!(
            detect_connection_kind(&ConnectionProbe {
                bus_type: Some(0x0006),
                has_bluetooth_addr: false,
                driver: None,
                name: "Virtual Gamepad",
                usb_product: None,
                vendor: None,
                product: None,
                sdl_guid: None,
                battery: Battery::Unknown,
            }),
            ConnectionKind::Unknown
        );
    }

    #[test]
    fn stick_sample_batch_coalesces_same_timestamp_xy_without_phantom_spike() {
        let mut batch = StickSampleBatch::default();
        let mut left = [0.0; CIRCULARITY_SECTORS];
        let mut right = [0.0; CIRCULARITY_SECTORS];
        let t1 = UNIX_EPOCH + Duration::from_millis(100);
        let t2 = UNIX_EPOCH + Duration::from_millis(102);

        // Simulated evdev SYN_REPORT at t1: ABS_X updates to 0.707 while ABS_Y is
        // still 1.0 (phantom radius 1.225), then ABS_Y updates to 0.707 at the
        // same timestamp (true unit radius 1.0).
        batch.push(0, t1, (0.707, 1.0), (0.0, 0.0), &mut left, &mut right);
        batch.push(0, t1, (0.707, 0.707), (0.0, 0.0), &mut left, &mut right);

        // Next hardware packet at t2 (2ms later) commits t1's true (0.707, 0.707)
        // and buffers t2's (1.0, 0.0).
        batch.push(0, t2, (1.0, 0.0), (0.0, 0.0), &mut left, &mut right);
        batch.flush(&mut left, &mut right);

        let peak = left.iter().copied().fold(0.0f32, f32::max);
        assert!(
            peak <= 1.01,
            "same-timestamp split X/Y must not create phantom >1.0 spike, got {peak}"
        );
        // Both t1 (~45°) and t2 (0°) packets were recorded.
        let sampled = left.iter().filter(|&&r| r >= 0.95).count();
        assert_eq!(sampled, 2, "expected both distinct packets to be recorded");
    }
}
