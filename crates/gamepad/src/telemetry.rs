//! Opt-in live controller telemetry (60Hz max) and one-shot rumble commands
//! for the Settings -> Controller -> Calibrate & test experience.
//!
//! When no [`TelemetryGuard`] is alive, the reader thread performs zero
//! telemetry formatting and sends zero messages.

use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

#[cfg(test)]
use super::bindings::CALIBRATION_ORDER;
use super::input::{ControllerKind, PadButton, PadIdentity};

/// Angular resolution for stick circularity tracking (`72` sectors = `5°` per bin).
pub const CIRCULARITY_SECTORS: usize = 72;

/// Minimum radial deflection (`25%`) required before a sample contributes to a
/// circularity boundary sector.
pub const SECTOR_MIN_RADIUS: f32 = 0.25;

/// Record one raw `(x, y)` stick coordinate into the peak-radius sector array.
pub fn record_circularity_sector(sectors: &mut [f32; CIRCULARITY_SECTORS], pos: (f32, f32)) {
    let r = pos.0.hypot(pos.1);
    if r >= SECTOR_MIN_RADIUS {
        let angle = pos.1.atan2(pos.0).rem_euclid(TAU);
        let idx =
            ((angle / TAU) * CIRCULARITY_SECTORS as f32).floor() as usize % CIRCULARITY_SECTORS;
        let clamped = r.min(1.45);
        if clamped > sectors[idx] {
            sectors[idx] = clamped;
        }
    }
}

/// Minimum interval between telemetry notifications to GPUI (~60Hz cap).
pub(crate) const TELEMETRY_INTERVAL: Duration = Duration::from_millis(16);
/// Fallback wake interval on platforms where `gilrs::Waker` is a no-op (non-Linux)
/// while the Calibrate & test tab is open so rumble/reset stays prompt.
pub(crate) const TELEMETRY_WAKE: Duration = Duration::from_millis(32);

/// Next wake deadline for live telemetry.
///
/// On Linux (`has_waker == true`), `gilrs::Waker` interrupts `epoll` immediately
/// via `eventfd` on `acquire`, guard `drop`, `queue_rumble`, and `request_reset`,
/// so an idle controller sleeps with `None` (0% idle CPU, 0 wakeups/s).
/// On non-Linux targets (`has_waker == false`), `gilrs::Waker` is a no-op so we
/// keep the bounded `TELEMETRY_WAKE` fallback while telemetry is active.
pub(crate) fn telemetry_deadline(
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

/// Bit index for `button` in [`LivePadSnapshot::pressed_mask`], matching
/// [`crate::bindings::CALIBRATION_ORDER`] in O(1) without a linear scan.
pub const fn button_bit(button: PadButton) -> u32 {
    let ix: u32 = match button {
        PadButton::DPadUp => 0,
        PadButton::DPadDown => 1,
        PadButton::DPadLeft => 2,
        PadButton::DPadRight => 3,
        PadButton::South => 4,
        PadButton::East => 5,
        PadButton::West => 6,
        PadButton::North => 7,
        PadButton::LeftShoulder => 8,
        PadButton::LeftTrigger => 9,
        PadButton::RightShoulder => 10,
        PadButton::RightTrigger => 11,
        PadButton::LeftStickClick => 12,
        PadButton::RightStickClick => 13,
        PadButton::Select => 14,
        PadButton::Start => 15,
        PadButton::Guide => 16,
    };
    1u32 << ix
}

/// Live analog and button telemetry snapshot for the active controller.
#[derive(Debug, Clone, PartialEq)]
pub struct LivePadSnapshot {
    pub identity: PadIdentity,
    pub kind: ControllerKind,
    /// Left stick raw axes `(-1.0..=1.0)`, with Y oriented down-positive for screen rendering.
    pub left_stick: (f32, f32),
    /// Right stick raw axes `(-1.0..=1.0)`, with Y oriented down-positive for screen rendering.
    pub right_stick: (f32, f32),
    /// Peak left stick reach per `5°` sector accumulated in the reader thread at full hardware rate.
    pub left_sectors: [f32; CIRCULARITY_SECTORS],
    /// Peak right stick reach per `5°` sector accumulated in the reader thread at full hardware rate.
    pub right_sectors: [f32; CIRCULARITY_SECTORS],
    /// Monotonic reset epoch echoed from [`TelemetryBridge::request_reset`].
    pub reset_epoch: u64,
    /// Analog left trigger travel (`0.0..=1.0`).
    pub left_trigger: f32,
    /// Analog right trigger travel (`0.0..=1.0`).
    pub right_trigger: f32,
    /// Bitmask over [`crate::bindings::CALIBRATION_ORDER`] of currently held physical buttons.
    pub pressed_mask: u32,
    /// Measured rolling average hardware polling rate in Hz (`0` while idle).
    pub polling_hz: u16,
    /// Whether the controller reports force-feedback (rumble) support.
    pub rumble_supported: bool,
}

impl Default for LivePadSnapshot {
    fn default() -> Self {
        Self {
            identity: PadIdentity::default(),
            kind: ControllerKind::Xbox,
            left_stick: (0.0, 0.0),
            right_stick: (0.0, 0.0),
            left_sectors: [0.0; CIRCULARITY_SECTORS],
            right_sectors: [0.0; CIRCULARITY_SECTORS],
            reset_epoch: 0,
            left_trigger: 0.0,
            right_trigger: 0.0,
            pressed_mask: 0,
            polling_hz: 0,
            rumble_supported: false,
        }
    }
}

impl LivePadSnapshot {
    /// Normalized travel for triggers, or a binary level on digital-only pads.
    /// Keep the measured travel when a controller reports both signals.
    pub fn button_level(&self, button: PadButton) -> f32 {
        let travel = match button {
            PadButton::LeftTrigger => self.left_trigger,
            PadButton::RightTrigger => self.right_trigger,
            _ => 0.,
        };
        if travel == 0. && self.is_pressed(button) {
            1.
        } else {
            travel.clamp(0., 1.)
        }
    }

    /// Whether `button` is currently held down in this snapshot.
    pub fn is_pressed(&self, button: PadButton) -> bool {
        (self.pressed_mask & button_bit(button)) != 0
    }
}

/// Waveform pattern for a one-shot rumble test.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RumblePattern {
    #[default]
    Steady,
    Burst,
    Pulse,
    /// Alternates left grip (strong) and right grip (weak) to test stereo motor balance.
    Alternate,
    /// Double lub-dub rhythm (strong left thump followed by crisp right tap, twice).
    Heartbeat,
}

/// One-shot rumble pulse request sent from GPUI to the `gilrs` reader thread.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RumbleCommand {
    pub(crate) reader_id: Option<usize>,
    /// Heavy low-frequency motor strength (`0.0..=1.0`, left grip).
    pub strong: f32,
    /// Light high-frequency motor strength (`0.0..=1.0`, right grip).
    pub weak: f32,
    /// Pulse duration in milliseconds (clamped to `100..=1500`).
    pub duration_ms: u32,
    /// Playback pattern (`Steady`, `Burst`, or `Pulse`).
    pub pattern: RumblePattern,
}

impl RumbleCommand {
    /// Address the selected hardware even if a different pad moved last.
    pub fn for_controller(mut self, pad: &super::ControllerInfo) -> Self {
        self.reader_id = pad.reader_id;
        self
    }

    pub fn new(strong: f32, weak: f32, duration: Duration) -> Self {
        Self::with_pattern(strong, weak, duration, RumblePattern::Steady)
    }

    pub fn with_pattern(
        strong: f32,
        weak: f32,
        duration: Duration,
        pattern: RumblePattern,
    ) -> Self {
        Self {
            reader_id: None,
            strong: strong.clamp(0.0, 1.0),
            weak: weak.clamp(0.0, 1.0),
            duration_ms: (duration.as_millis() as u32).clamp(100, 1500),
            pattern,
        }
    }

    /// Immediately stop any active vibration on the controller.
    pub fn stop() -> Self {
        Self {
            reader_id: None,
            strong: 0.0,
            weak: 0.0,
            duration_ms: 0,
            pattern: RumblePattern::Steady,
        }
    }
}

/// Shared reader/UI telemetry coordination state (reference-counted active guard +
/// latest snapshot + one-shot pending rumble command).
#[derive(Default)]
pub struct TelemetryBridge {
    active_listeners: AtomicUsize,
    reset_epoch: AtomicU64,
    latest: Mutex<LivePadSnapshot>,
    devices: Mutex<Vec<(usize, LivePadSnapshot)>>,
    pending_rumble: Mutex<Option<RumbleCommand>>,
    waker: Mutex<Option<gilrs::Waker>>,
}

impl TelemetryBridge {
    pub fn set_waker(&self, waker: gilrs::Waker) {
        *self.waker.lock() = Some(waker);
    }

    pub(crate) fn wake_reader(&self) {
        if let Some(waker) = self.waker.lock().as_ref() {
            waker.wake();
        }
    }

    pub fn is_active(&self) -> bool {
        self.active_listeners.load(Ordering::Acquire) > 0
    }

    pub fn acquire(self: &Arc<Self>) -> TelemetryGuard {
        self.active_listeners.fetch_add(1, Ordering::AcqRel);
        self.wake_reader();
        TelemetryGuard {
            bridge: Arc::clone(self),
        }
    }

    pub fn request_reset(&self) -> u64 {
        let next = self.reset_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        {
            let mut latest = self.latest.lock();
            latest.left_sectors = [0.0; CIRCULARITY_SECTORS];
            latest.right_sectors = [0.0; CIRCULARITY_SECTORS];
            latest.reset_epoch = next;
        }
        // The previous session may have ended while a key was still held.
        self.devices.lock().clear();
        self.wake_reader();
        next
    }

    pub fn reset_epoch(&self) -> u64 {
        self.reset_epoch.load(Ordering::Acquire)
    }

    pub fn publish(&self, snap: LivePadSnapshot) {
        *self.latest.lock() = snap;
    }

    pub fn latest(&self) -> LivePadSnapshot {
        self.latest.lock().clone()
    }

    pub(crate) fn publish_devices(&self, devices: impl Iterator<Item = (usize, LivePadSnapshot)>) {
        let mut slots = self.devices.lock();
        slots.clear();
        slots.extend(devices);
    }

    /// Lookup by live hardware slot, never by model name or shared profile.
    pub fn for_controller(&self, pad: &super::ControllerInfo) -> Option<LivePadSnapshot> {
        let Some(id) = pad.reader_id else {
            // A provider without a gilrs handle has only a primary snapshot.
            let snap = self.latest();
            return (snap.identity == pad.identity()).then_some(snap);
        };
        self.devices
            .lock()
            .iter()
            .find(|(slot, sample)| {
                *slot == id
                    && sample.identity.vendor == pad.vendor
                    && sample.identity.product == pad.product
                    && sample.identity.name == pad.name
            })
            .map(|(_, sample)| sample.clone())
    }

    pub fn queue_rumble(&self, cmd: RumbleCommand) {
        *self.pending_rumble.lock() = Some(cmd);
        self.wake_reader();
    }

    pub fn take_rumble(&self) -> Option<RumbleCommand> {
        self.pending_rumble.lock().take()
    }
}

/// RAII guard keeping live telemetry streaming enabled while held.
pub struct TelemetryGuard {
    bridge: Arc<TelemetryBridge>,
}

impl Drop for TelemetryGuard {
    fn drop(&mut self) {
        if self.bridge.active_listeners.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.bridge.wake_reader();
        }
    }
}

/// Rolling hardware polling rate estimator (exponentially smoothed interval over
/// recent input events, immune to idle pauses).
pub(crate) struct PollingRateMeter {
    last_ns: Option<u64>,
    avg_us: f64,
    samples: u32,
}

impl PollingRateMeter {
    pub(crate) fn new() -> Self {
        Self {
            last_ns: None,
            avg_us: 0.0,
            samples: 0,
        }
    }

    /// Record a hardware input event timestamp in nanoseconds.
    pub(crate) fn record(&mut self, now_ns: u64) {
        if let Some(prev) = self.last_ns
            && now_ns > prev
        {
            let dt_us = (now_ns - prev) as f64 / 1000.0;
            // Ignore sub-0.25ms coalesced bursts and >50ms idle gaps.
            if (250.0..=50_000.0).contains(&dt_us) {
                if self.samples == 0 {
                    self.avg_us = dt_us;
                } else {
                    self.avg_us = self.avg_us * 0.85 + dt_us * 0.15;
                }
                self.samples = self.samples.saturating_add(1);
            }
        }
        self.last_ns = Some(now_ns);
    }

    /// Current estimated polling rate in Hz (`0` until at least 3 valid intervals arrive).
    pub(crate) fn hz(&self) -> u16 {
        if self.samples < 3 || self.avg_us <= 0.0 {
            return 0;
        }
        let raw = (1_000_000.0 / self.avg_us).round();
        (raw as u32).clamp(1, 8000) as u16
    }

    pub(crate) fn reset(&mut self) {
        self.last_ns = None;
        self.avg_us = 0.0;
        self.samples = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_rate_meter_estimates_500hz_and_ignores_idle_gaps() {
        let mut meter = PollingRateMeter::new();
        let mut ts = 1_000_000_000u64;
        // 500 Hz = 2ms (2_000_000 ns) between events.
        for _ in 0..16 {
            meter.record(ts);
            ts += 2_000_000;
        }
        let hz = meter.hz();
        assert!((480..=520).contains(&hz), "expected ~500 Hz, got {hz}");

        // Idle gap of 2 seconds should not drag down the measured rate.
        ts += 2_000_000_000;
        meter.record(ts);
        let after_idle = meter.hz();
        assert!(
            (480..=520).contains(&after_idle),
            "idle gap must not distort rate, got {after_idle}"
        );
    }

    #[test]
    fn identical_models_have_distinct_inputs_and_vibration_targets() {
        let bridge = TelemetryBridge::default();
        let mut pad = crate::ControllerInfo::new("Pro", ControllerKind::Nintendo, None, None);
        let sample = |mask| LivePadSnapshot {
            identity: pad.identity(),
            pressed_mask: mask,
            ..Default::default()
        };
        bridge.publish_devices([(2, sample(1)), (7, sample(4))].into_iter());
        pad.reader_id = Some(7);
        assert_eq!(bridge.for_controller(&pad).unwrap().pressed_mask, 4);
        assert_eq!(
            RumbleCommand::stop().for_controller(&pad).reader_id,
            Some(7)
        );
        let second = pad.clone();
        pad.reader_id = Some(2);
        assert!(!pad.same_device(&second));
        assert_eq!(bridge.for_controller(&pad).unwrap().pressed_mask, 1);
        bridge.request_reset();
        assert!(bridge.for_controller(&pad).is_none());
    }

    #[test]
    fn telemetry_guard_tracks_active_count_and_releases_on_drop() {
        let bridge = Arc::new(TelemetryBridge::default());
        assert!(!bridge.is_active());
        let g1 = bridge.acquire();
        assert!(bridge.is_active());
        let g2 = bridge.acquire();
        drop(g1);
        assert!(bridge.is_active());
        drop(g2);
        assert!(!bridge.is_active());
    }

    #[test]
    fn button_bit_matches_calibration_order_indices() {
        for (ix, &button) in CALIBRATION_ORDER.iter().enumerate() {
            assert_eq!(button_bit(button), 1u32 << ix, "mismatch for {button:?}");
        }
    }
}
