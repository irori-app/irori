//! Zero-idle-CPU right-stick smooth scrolling state machine.
//!
//! While the right stick rests inside [`RIGHT_STICK_DEADZONE`],
//! [`RightStickScroll::deadline`] returns `None` so the blocking controller
//! reader thread sleeps with 0% idle CPU. Deflecting past the deadzone schedules
//! ~60 Hz pixel scroll ticks using a quadratic response curve.

use std::time::{Duration, Instant};

use super::ControllerKind;

/// Radial deadzone for the right stick (`0.0..1.0`).
pub const RIGHT_STICK_DEADZONE: f32 = 0.22;
/// Tick interval while the right stick is deflected (~60 Hz).
pub const SCROLL_TICK_INTERVAL: Duration = Duration::from_millis(16);
/// Maximum scroll distance per 16 ms tick at full deflection (pixels).
pub const SCROLL_MAX_PX_PER_TICK: f32 = 24.0;

/// Compute `(dx, dy)` pixel wheel deltas for raw right-stick coordinates `(x, y)`
/// where `x` is right-positive and `y` is up-positive (gilrs convention).
///
/// GPUI's `ScrollDelta::Pixels` moves content with the delta:
/// - negative `dy` scrolls down the page (stick pushed down, `y < 0`)
/// - positive `dy` scrolls up the page (stick pushed up, `y > 0`)
/// - negative `dx` scrolls right (stick pushed right, `x > 0`)
/// - positive `dx` scrolls left (stick pushed left, `x < 0`)
pub fn right_stick_scroll_delta(x: f32, y: f32) -> Option<(f32, f32)> {
    let x = x.clamp(-1.0, 1.0);
    let y = y.clamp(-1.0, 1.0);
    let mag = (x * x + y * y).sqrt();
    if !mag.is_finite() || mag <= RIGHT_STICK_DEADZONE {
        return None;
    }
    let effective = ((mag - RIGHT_STICK_DEADZONE) / (1.0 - RIGHT_STICK_DEADZONE)).clamp(0.0, 1.0);
    let speed = effective * effective * SCROLL_MAX_PX_PER_TICK;
    if speed < 0.1 {
        return None;
    }
    let dx = -(x / mag) * speed;
    let dy = (y / mag) * speed;
    Some((dx, dy))
}

/// Tracks the currently deflected right stick for periodic scroll emission.
#[derive(Debug, Default)]
pub struct RightStickScroll {
    active: Option<ActiveScroll>,
}

#[derive(Debug, Clone, Copy)]
struct ActiveScroll {
    device: usize,
    kind: ControllerKind,
    x: f32,
    y: f32,
    next_tick: Instant,
}

impl RightStickScroll {
    /// Update right-stick axes for `device`. When the stick returns inside the
    /// deadzone on the active device, clears the schedule so [`Self::deadline`]
    /// returns `None` (0% idle CPU).
    pub fn update(&mut self, device: usize, x: f32, y: f32, kind: ControllerKind, now: Instant) {
        if right_stick_scroll_delta(x, y).is_some() {
            let next_tick = match self.active {
                Some(prev) if prev.device == device => prev.next_tick,
                _ => now,
            };
            self.active = Some(ActiveScroll {
                device,
                kind,
                x,
                y,
                next_tick,
            });
        } else if self.active.is_some_and(|a| a.device == device) {
            self.active = None;
        }
    }

    /// Forget a disconnected device.
    pub fn forget_device(&mut self, device: usize) {
        if self.active.is_some_and(|a| a.device == device) {
            self.active = None;
        }
    }

    /// Stop scrolling immediately (e.g. capture mode or controller disabled).
    pub fn reset(&mut self) {
        self.active = None;
    }

    /// Next wake deadline, or `None` when centered so epoll/blocking wait uses 0% CPU.
    pub fn deadline(&self) -> Option<Instant> {
        self.active.map(|a| a.next_tick)
    }

    /// Emit a scroll delta when due. After a stall, emits once and reschedules
    /// from `now` instead of bursting missed ticks.
    pub fn poll(&mut self, now: Instant) -> Option<(f32, f32, ControllerKind)> {
        let active = self.active.as_mut()?;
        if now < active.next_tick {
            return None;
        }
        let Some((dx, dy)) = right_stick_scroll_delta(active.x, active.y) else {
            self.active = None;
            return None;
        };
        let mut next = active.next_tick + SCROLL_TICK_INTERVAL;
        if next <= now {
            next = now + SCROLL_TICK_INTERVAL;
        }
        active.next_tick = next;
        Some((dx, dy, active.kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_stick_has_no_deadline_for_zero_idle_cpu() {
        let now = Instant::now();
        let mut scroll = RightStickScroll::default();
        assert_eq!(scroll.deadline(), None);
        assert_eq!(scroll.poll(now), None);

        // Drift inside deadzone must keep deadline at None.
        scroll.update(1, 0.10, -0.15, ControllerKind::Xbox, now);
        assert_eq!(scroll.deadline(), None);
        assert_eq!(scroll.poll(now + Duration::from_secs(1)), None);
    }

    #[test]
    fn deflection_emits_curved_scroll_and_clears_on_release() {
        let t0 = Instant::now();
        let mut scroll = RightStickScroll::default();

        // Push down slightly (y = -0.5) -> gentle negative dy (scroll down).
        scroll.update(1, 0.0, -0.5, ControllerKind::PlayStation5, t0);
        assert_eq!(scroll.deadline(), Some(t0));
        let (dx_soft, dy_soft, kind) = scroll.poll(t0).expect("immediate first tick");
        assert_eq!(kind, ControllerKind::PlayStation5);
        assert!(dx_soft.abs() < 1e-4);
        assert!(dy_soft < 0.0, "pushing down scrolls down (dy < 0)");

        // Push down fully (y = -1.0) -> much faster than 2x soft (quadratic curve).
        scroll.update(1, 0.0, -1.0, ControllerKind::PlayStation5, t0);
        assert_eq!(scroll.poll(t0 + Duration::from_millis(8)), None);
        let (_, dy_full, _) = scroll
            .poll(t0 + SCROLL_TICK_INTERVAL)
            .expect("second tick at 16ms");
        assert!((dy_full - (-SCROLL_MAX_PX_PER_TICK)).abs() < 1e-3);
        assert!(
            dy_full.abs() > dy_soft.abs() * 3.0,
            "nonlinear curve should accelerate near full tilt: soft={dy_soft}, full={dy_full}"
        );

        // Push right (x = +1.0) -> negative dx.
        scroll.update(1, 1.0, 0.0, ControllerKind::Xbox, t0 + SCROLL_TICK_INTERVAL);
        let (dx_right, dy_right, _) = scroll
            .poll(t0 + SCROLL_TICK_INTERVAL * 2)
            .expect("horizontal tick");
        assert!((dx_right - (-SCROLL_MAX_PX_PER_TICK)).abs() < 1e-3);
        assert!(dy_right.abs() < 1e-4);

        // Returning to center clears deadline immediately.
        scroll.update(
            1,
            0.0,
            0.0,
            ControllerKind::Xbox,
            t0 + SCROLL_TICK_INTERVAL * 2,
        );
        assert_eq!(scroll.deadline(), None);
        assert_eq!(scroll.poll(t0 + Duration::from_secs(1)), None);
    }

    #[test]
    fn stall_reschedules_without_burst_and_disconnect_or_reset_clears() {
        let t0 = Instant::now();
        let mut scroll = RightStickScroll::default();
        scroll.update(7, 0.0, 1.0, ControllerKind::Xbox, t0);
        assert!(scroll.poll(t0).is_some());

        // Long stall: emits only once, then waits another interval.
        let after_stall = t0 + Duration::from_secs(2);
        assert!(scroll.poll(after_stall).is_some());
        assert!(scroll.poll(after_stall).is_none());
        assert_eq!(scroll.deadline(), Some(after_stall + SCROLL_TICK_INTERVAL));

        // Disconnect clears only matching device.
        scroll.forget_device(99);
        assert!(scroll.deadline().is_some());
        scroll.forget_device(7);
        assert_eq!(scroll.deadline(), None);

        // Reset clears unconditionally.
        scroll.update(3, 0.0, -1.0, ControllerKind::Nintendo, after_stall);
        assert!(scroll.deadline().is_some());
        scroll.reset();
        assert_eq!(scroll.deadline(), None);
    }
}
