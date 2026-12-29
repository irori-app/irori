//! Idle presentation storage for mapped windows. The owner decides when
//! background trimming is appropriate and owns the session notifications.
use gpui_kit::{Task, Window};
use std::time::{Duration, Instant};

const BACKGROUND_QUIET: Duration = Duration::from_secs(2);

/// One delayed trim per quiet interval in the background. A real
/// hide has its own, more aggressive, platform resource release.
#[derive(Default)]
pub struct BackgroundSurface {
    pending: Option<Task<()>>,
    trimmed: bool,
    last_frame: Option<Instant>,
}

impl BackgroundSurface {
    fn eligible(enabled: bool, active: bool, visible: bool) -> bool {
        enabled && !active && visible
    }

    /// Clock ticks, download progress and other updates can recreate the
    /// presentation surface. Debounce them without spawning a task per frame.
    pub fn frame(&mut self) -> bool {
        if self.pending.is_some() {
            self.last_frame = Some(Instant::now());
        }
        std::mem::take(&mut self.trimmed)
    }

    fn remaining(&self, now: Instant) -> Option<Duration> {
        let elapsed = now.saturating_duration_since(self.last_frame?);
        (elapsed < BACKGROUND_QUIET).then(|| BACKGROUND_QUIET - elapsed)
    }

    fn arm(&mut self, eligible: bool) -> bool {
        if !eligible {
            self.pending = None;
            self.trimmed = false;
            self.last_frame = None;
            return false;
        }
        self.pending.is_none() && !self.trimmed
    }

    /// Schedule at most one timer. Report a return to visible use, even
    /// if the compositor hasn't switched keyboard focus yet.
    pub fn sync(
        &mut self,
        enabled: bool,
        window: &mut Window,
        schedule: impl FnOnce(&mut Window, Duration) -> Task<()>,
    ) -> bool {
        let eligible = Self::eligible(enabled, window.is_window_active(), window.is_visible());
        let returning = self.trimmed && !eligible && window.is_visible();
        if self.arm(eligible) {
            self.pending = Some(schedule(window, BACKGROUND_QUIET));
        }
        if returning {
            window.refresh();
        }
        returning
    }

    /// A redraw during the delay extends the quiet period.
    pub fn retry_after(&self) -> Option<Duration> {
        self.remaining(Instant::now())
    }

    /// Revalidate both host policy and native window state at timer expiry.
    pub fn trim(&mut self, enabled: bool, window: &mut Window) -> bool {
        self.pending = None;
        self.last_frame = None;
        self.trimmed = Self::eligible(enabled, window.is_window_active(), window.is_visible())
            && window.trim_background_surface();
        self.trimmed
    }
}

#[cfg(test)]
#[path = "background_tests.rs"]
mod tests;
