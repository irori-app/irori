//! A confirmed, per-connection EVIOCGRAB on the reader's existing queue.
//! The reader holds the file. The router coordinates panel leases and wakes
//! the reader for teardown without waiting for an ioctl on the UI thread.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::InGameInputRouter;
use crate::SharedConfig;

pub(crate) struct GuideClaim {
    pub path: PathBuf,
    focus: u64,
    pending: AtomicBool,
    pub adopted: AtomicBool,
    pub closed: AtomicBool,
}

impl GuideClaim {
    pub fn new(path: PathBuf, focus: u64) -> Self {
        Self {
            path,
            focus,
            pending: AtomicBool::new(false),
            adopted: AtomicBool::new(false),
            closed: AtomicBool::new(false),
        }
    }

    pub fn current(&self, shared: &SharedConfig) -> bool {
        !self.closed.load(Ordering::Acquire)
            && shared.guide_enabled()
            && self.focus == shared.focus_changes.load(Ordering::Acquire)
    }

    pub fn pending(&self) -> bool {
        self.pending.load(Ordering::Acquire)
    }
}

/// Keeps the early grab through dispatch, including a failed window open,
/// cooldown rejection or closed receiver. The UI's existing acquire adopts
/// the grab before this guard drops.
pub struct GuideDispatch {
    claim: Arc<GuideClaim>,
    shared: Arc<SharedConfig>,
}

impl GuideDispatch {
    pub fn is_current(&self) -> bool {
        self.claim.current(&self.shared)
    }
}

impl Drop for GuideDispatch {
    fn drop(&mut self) {
        self.claim.pending.store(false, Ordering::Release);
        self.shared.telemetry.wake_reader();
    }
}

pub(crate) struct GuideReservation {
    pub router: Arc<InGameInputRouter>,
    pub claim: Arc<GuideClaim>,
}

impl GuideReservation {
    pub fn dispatch(&self) -> Option<GuideDispatch> {
        if self.claim.adopted.load(Ordering::Acquire)
            || self.claim.pending.swap(true, Ordering::AcqRel)
        {
            return None;
        }
        Some(GuideDispatch {
            claim: self.claim.clone(),
            shared: self.router.shared().clone(),
        })
    }
}

impl Drop for GuideReservation {
    fn drop(&mut self) {
        self.router.finish_guide(&self.claim);
    }
}
