//! External 6-DoF IMU slot registry for [`super::DsuServer`].
//!
//! Allows HID-backed controllers such as the Valve Steam Controller to publish
//! 6-DoF motion samples into Cemuhook DSU across Linux, Windows, and macOS
//! while preserving 0% idle CPU: the waker fires and firmware IMU streaming
//! activates only while [`has_active_subscribers`] is `true`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use once_cell::sync::Lazy;
use parking_lot::Mutex;

use super::protocol::{ImuSample, MAX_SLOTS, SlotInfo};

type WakeFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone)]
struct ExternalSlotEntry {
    id: u64,
    info: SlotInfo,
    latest: Option<ImuSample>,
    seq: u64,
    last_sent_seq: u64,
    packet_num: u32,
}

struct ExternalImuRegistry {
    next_id: AtomicU64,
    active_subscribers: AtomicBool,
    slots: Mutex<Vec<ExternalSlotEntry>>,
    waker: Mutex<Option<WakeFn>>,
}

impl ExternalImuRegistry {
    fn new() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            active_subscribers: AtomicBool::new(false),
            slots: Mutex::new(Vec::new()),
            waker: Mutex::new(None),
        }
    }

    fn wake(&self) {
        let cb = self.waker.lock().clone();
        if let Some(f) = cb {
            f();
        }
    }
}

static REGISTRY: Lazy<ExternalImuRegistry> = Lazy::new(ExternalImuRegistry::new);

/// RAII handle representing one registered external IMU controller slot.
/// Dropping automatically unregisters the slot from [`super::DsuServer`].
pub struct ExternalImuHandle {
    id: u64,
}

impl ExternalImuHandle {
    /// Publish a fresh 6-DoF sample. Wakes the running DSU server only while
    /// at least one emulator holds an active DSU subscription.
    pub fn publish_sample(&self, sample: ImuSample) {
        let mut updated = false;
        {
            let mut slots = REGISTRY.slots.lock();
            if let Some(entry) = slots.iter_mut().find(|e| e.id == self.id) {
                entry.latest = Some(sample);
                entry.seq = entry.seq.wrapping_add(1);
                updated = true;
            }
        }
        if updated && REGISTRY.active_subscribers.load(Ordering::Acquire) {
            REGISTRY.wake();
        }
    }
}

impl Drop for ExternalImuHandle {
    fn drop(&mut self) {
        let mut slots = REGISTRY.slots.lock();
        slots.retain(|e| e.id != self.id);
        drop(slots);
        REGISTRY.wake();
    }
}

/// Register an external 6-DoF IMU controller slot (for example a Valve Steam
/// Controller) with the process-wide DSU motion server.
pub fn register_external_imu(info: SlotInfo) -> ExternalImuHandle {
    let id = REGISTRY.next_id.fetch_add(1, Ordering::Relaxed);
    {
        let mut slots = REGISTRY.slots.lock();
        slots.push(ExternalSlotEntry {
            id,
            info,
            latest: None,
            seq: 0,
            last_sent_seq: 0,
            packet_num: 0,
        });
    }
    REGISTRY.wake();
    ExternalImuHandle { id }
}

/// Whether the built-in DSU motion server currently has at least one unexpired
/// emulator subscription. Checked lock-free by HID workers to gate IMU power.
pub fn has_active_subscribers() -> bool {
    REGISTRY.active_subscribers.load(Ordering::Acquire)
}

pub(super) fn set_active_subscribers(active: bool) {
    REGISTRY.active_subscribers.store(active, Ordering::Release);
}

pub(super) fn set_waker(waker: Option<WakeFn>) {
    *REGISTRY.waker.lock() = waker;
}

/// Snapshot metadata for all registered external IMU slots.
pub(super) fn snapshot_external_slots() -> Vec<SlotInfo> {
    REGISTRY
        .slots
        .lock()
        .iter()
        .map(|e| e.info.clone())
        .collect()
}

/// Merge kernel `evdev` IMU slots and registered external IMU slots into the
/// 4-slot DSU array (`0..4`).
pub(super) fn merge_slots(
    evdev_slots: &[SlotInfo],
    external: &[SlotInfo],
) -> [SlotInfo; MAX_SLOTS] {
    let mut out = std::array::from_fn(|i| SlotInfo::disconnected(i as u8));
    for (next_ix, info) in evdev_slots
        .iter()
        .chain(external.iter())
        .take(MAX_SLOTS)
        .enumerate()
    {
        let mut assigned = info.clone();
        assigned.slot = next_ix as u8;
        out[next_ix] = assigned;
    }
    out
}

/// Drain newly published external IMU samples ready to transmit over UDP,
/// returning `(slot_info, packet_num, sample)` using the slot index offset
/// after `evdev_count`.
pub(super) fn take_pending_external_samples(evdev_count: usize) -> Vec<(SlotInfo, u32, ImuSample)> {
    let mut slots = REGISTRY.slots.lock();
    let mut out = Vec::new();
    for (rel_ix, entry) in slots.iter_mut().enumerate() {
        let slot_ix = evdev_count + rel_ix;
        if slot_ix >= MAX_SLOTS {
            break;
        }
        if entry.seq != entry.last_sent_seq
            && let Some(sample) = entry.latest
        {
            entry.last_sent_seq = entry.seq;
            entry.packet_num = entry.packet_num.wrapping_add(1);
            let mut info = entry.info.clone();
            info.slot = slot_ix as u8;
            out.push((info, entry.packet_num, sample));
        }
    }
    out
}
