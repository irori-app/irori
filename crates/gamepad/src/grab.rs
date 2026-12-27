//! Holding the controllers from the game while the in-game overlay is open.
//!
//! In-game Guide capture uses `EVIOCGRAB` on the existing gilrs queue.
//! The router hands that grab to a drawer or OSK lease, so the original
//! reader keeps the same mapping, timestamp, chords and release edges.
//!
//! Other pads use the same queue and a separate observer for the neutral
//! check. The reader wakes on lease changes and gilrs hotplug, even if
//! there were no controllers at acquire. It drains private releases for
//! at most `RELEASE_WAIT`. A separate hidraw/HIDAPI client can still see
//! these inputs.

#![cfg_attr(
    target_os = "linux",
    expect(unsafe_code, reason = "Linux evdev ioctl and read/write FFI")
)]

#[cfg(target_os = "linux")]
pub(crate) mod guide;
#[cfg(target_os = "linux")]
pub(crate) mod guide_file;
#[cfg(target_os = "linux")]
pub use guide::GuideDispatch;
mod router;

pub use router::{ExternalGrabOwner, InGameInputRouter, InputLease, InputOwner};

use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;

use super::reader::{GrabDevice, Message, SharedConfig};

/// The longest the grab is kept after the overlay closed, waiting for the
/// buttons to be let go. Only the Linux grab waits.
#[cfg(target_os = "linux")]
pub const RELEASE_WAIT: std::time::Duration = std::time::Duration::from_millis(800);

/// The controllers held from the game; dropping it lets go of them.
pub struct Grab {
    #[cfg(target_os = "linux")]
    shared: Arc<SharedConfig>,
}

#[cfg(target_os = "linux")]
impl Grab {
    /// Subscribe to the reader's current and future sources. Adopted
    /// Guide files already on this queue stay with their reservation.
    pub fn start(
        _devices: Vec<GrabDevice>,
        shared: Arc<SharedConfig>,
        _tx: UnboundedSender<Message>,
    ) -> Option<Self> {
        shared.capture.set_local(true);
        shared.telemetry.wake_reader();
        Some(Self { shared })
    }
}

#[cfg(not(target_os = "linux"))]
impl Grab {
    /// Windows and macOS offer no grab a program may use (see
    /// `overlay::support`): the game sees the overlay's presses too.
    pub fn start(
        _devices: Vec<GrabDevice>,
        _shared: Arc<SharedConfig>,
        _tx: UnboundedSender<Message>,
    ) -> Option<Self> {
        None
    }
}

impl Drop for Grab {
    fn drop(&mut self) {
        #[cfg(target_os = "linux")]
        {
            self.shared.capture.set_local(false);
            self.shared.telemetry.wake_reader();
        }
    }
}

#[cfg(target_os = "linux")]
mod linux {
    /// `EVIOCGRAB`, `_IOW('E', 0x90, int)`, in the generic ioctl encoding
    /// of x86-64 and arm64, the architectures Irori ships for.
    pub(super) const EVIOCGRAB: u64 = 0x4004_4590;

    /// `EVIOCGABS(axis)`, `_IOR('E', 0x40 + axis, struct input_absinfo)`.
    pub(super) fn eviocgabs(axis: u16) -> u64 {
        let size = std::mem::size_of::<libc::input_absinfo>() as u64;
        (2 << 30) | (size << 16) | (u64::from(b'E') << 8) | (0x40 + u64::from(axis))
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use crate::Chords;
    use std::sync::atomic::AtomicU8;

    #[test]
    fn empty_overlay_stays_subscribed_for_the_next_controller() {
        let shared = Arc::new(SharedConfig::new(
            false,
            300,
            50,
            Chords::default(),
            Arc::new(AtomicU8::new(0)),
        ));
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let grab = Grab::start(Vec::new(), shared.clone(), tx);
        assert!(
            grab.is_some(),
            "a controller can connect after the drawer opens"
        );
    }
}
