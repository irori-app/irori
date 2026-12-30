//! Shared main-display dimensions cached on Linux display probes for HUD layout.

use std::sync::atomic::{AtomicU64, Ordering};

static DISPLAY: AtomicU64 = AtomicU64::new((1920 << 32) | 1080);

/// Record the active main display dimensions (`width` x `height`).
pub fn set_display_size(width: u32, height: u32) {
    if width > 0 && height > 0 {
        DISPLAY.store(
            (u64::from(width) << 32) | u64::from(height),
            Ordering::Relaxed,
        );
    }
}

/// Return the last recorded main display dimensions (defaults to `1920x1080`).
pub fn display_size() -> (u32, u32) {
    let size = DISPLAY.load(Ordering::Relaxed);
    ((size >> 32) as u32, size as u32)
}
