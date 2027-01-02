//! Frame-rate-independent exponential smooth scrolling for discrete mouse-wheel
//! input (`ScrollDelta::Lines`).
//!
//! Pixel-precise input (`ScrollDelta::Pixels`: touchpads, trackpads, touch
//! drags, and [`crate::middle_scroll::MiddleScroll`]) cancels any in-flight
//! glide and passes straight through to GPUI with zero added latency.
//!
//! Idle cost is strictly zero: no timers, threads, or `on_next_frame`
//! callbacks exist unless a discrete wheel glide is actively converging.

use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::VirtualListScrollHandle;
use gpui_kit::component::scroll::ScrollbarHandle;
use gpui_kit::{
    App, Bounds, Context, Div, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Point, ScrollDelta, ScrollHandle, ScrollStrategy, ScrollWheelEvent, Size, Styled as _,
    WeakEntity, Window, div, point, px,
};

/// Exponential smoothing time constant in seconds.
///
/// At 60 Hz (16.7 ms), frame 1 covers ~26% of a notch for immediate tactile
/// response; a 60 px notch settles within [`SETTLE_EPSILON_PX`] in ~260 ms
/// with mathematically guaranteed zero overshoot.
const TAU_SECS: f32 = 0.055;

/// Remaining distance (px) at which the glide snaps cleanly to target and stops.
const SETTLE_EPSILON_PX: f32 = 0.5;

/// Cap per-frame `dt` (seconds) so a frame hitch never causes a huge jump.
const MAX_DT_SECS: f32 = 0.05;

/// Drift threshold (px) between `last_applied_y` and the live scroll offset
/// that indicates an external mutation (scrollbar drag, keyboard jump, resize).
const EXTERNAL_DRIFT_PX: f32 = 1.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum StepOutcome {
    Idle,
    Waiting,
    Moved(f32),
    Settled(f32),
}

#[derive(Debug, Clone)]
struct SmoothScrollCore {
    active: bool,
    current_y: f32,
    target_y: f32,
    last_applied_y: f32,
    last_tick: Instant,
}

impl Default for SmoothScrollCore {
    fn default() -> Self {
        Self {
            active: false,
            current_y: 0.0,
            target_y: 0.0,
            last_applied_y: 0.0,
            last_tick: Instant::now(),
        }
    }
}

impl SmoothScrollCore {
    fn cancel(&mut self) {
        self.active = false;
    }

    fn has_external_drift(&self, live_y: f32) -> bool {
        (live_y - self.last_applied_y).abs() > EXTERNAL_DRIFT_PX
    }

    /// Accumulate a vertical wheel delta (GPUI offset space: negative scrolls
    /// down, valid offsets lie in `[-max_y, 0.0]`). Returns `true` when the
    /// glide is active and needs frame stepping.
    fn add_wheel_delta(&mut self, live_y: f32, max_y: f32, delta_y: f32, now: Instant) -> bool {
        let max_y = max_y.max(0.0);
        let live_y = live_y.clamp(-max_y, 0.0);

        if !self.active || self.has_external_drift(live_y) {
            let target = (live_y + delta_y).clamp(-max_y, 0.0);
            if (target - live_y).abs() <= SETTLE_EPSILON_PX {
                self.active = false;
                return false;
            }
            self.active = true;
            self.current_y = live_y;
            self.target_y = target;
            self.last_applied_y = live_y;
            self.last_tick = now;
            return true;
        }

        let remaining = self.target_y - self.current_y;
        let next_target = if remaining * delta_y < 0.0 {
            // Reversing direction mid-glide pivots immediately from the
            // current visual position instead of coasting the wrong way.
            self.current_y + delta_y
        } else {
            self.target_y + delta_y
        };
        self.target_y = next_target.clamp(-max_y, 0.0);
        if (self.target_y - self.current_y).abs() <= SETTLE_EPSILON_PX {
            self.active = false;
            return false;
        }
        true
    }

    /// Advance the glide by `dt_secs` seconds toward `target_y`.
    fn step(&mut self, dt_secs: f32, max_y: f32) -> StepOutcome {
        if !self.active {
            return StepOutcome::Idle;
        }
        let max_y = max_y.max(0.0);
        self.target_y = self.target_y.clamp(-max_y, 0.0);
        self.current_y = self.current_y.clamp(-max_y, 0.0);

        let diff = self.target_y - self.current_y;
        if diff.abs() <= SETTLE_EPSILON_PX {
            let final_y = self.target_y;
            self.current_y = final_y;
            self.last_applied_y = final_y;
            self.active = false;
            return StepOutcome::Settled(final_y);
        }

        let dt = dt_secs.clamp(0.0, MAX_DT_SECS);
        if dt <= 0.0 {
            return StepOutcome::Waiting;
        }

        let alpha = 1.0 - (-dt / TAU_SECS).exp();
        let next_y = (self.current_y + diff * alpha).clamp(-max_y, 0.0);
        if (self.target_y - next_y).abs() <= SETTLE_EPSILON_PX {
            let final_y = self.target_y;
            self.current_y = final_y;
            self.last_applied_y = final_y;
            self.active = false;
            StepOutcome::Settled(final_y)
        } else {
            self.current_y = next_y;
            self.last_applied_y = next_y;
            StepOutcome::Moved(next_y)
        }
    }
}

#[derive(Default)]
struct SmoothScrollState {
    core: SmoothScrollCore,
    scheduled: bool,
}

#[derive(Clone, Default)]
struct SmoothScroll {
    state: Rc<RefCell<SmoothScrollState>>,
}

impl SmoothScroll {
    fn cancel(&self) {
        self.state.borrow_mut().core.cancel();
    }

    fn wrap<V: 'static>(
        &self,
        handle: &ScrollHandle,
        enabled: bool,
        content: impl IntoElement,
        on_wheel: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) -> Div {
        let controller = self.clone();
        let handle = handle.clone();
        div().relative().size_full().min_h_0().child(content).child(
            // Transparent HitboxBehavior::Normal overlay painted after `content`
            // so its Bubble-phase scroll listener runs before `content`'s own
            // scroll listener while respecting `.occlude()` overlays in front.
            div().absolute().inset_0().on_scroll_wheel(cx.listener(
                move |this, event: &ScrollWheelEvent, window, cx| {
                    on_wheel(this, window, cx);
                    if !enabled || cx.reduce_motion() {
                        controller.cancel();
                        return;
                    }
                    match event.delta {
                        ScrollDelta::Lines(_) => {
                            let delta_y =
                                f32::from(event.delta.pixel_delta(window.line_height()).y);
                            if delta_y == 0.0 {
                                return;
                            }
                            cx.stop_propagation();
                            controller.enqueue_wheel(delta_y, &handle, window, cx);
                        }
                        ScrollDelta::Pixels(_) => {
                            controller.cancel();
                        }
                    }
                },
            )),
        )
    }

    fn enqueue_wheel<V: 'static>(
        &self,
        delta_y: f32,
        handle: &ScrollHandle,
        window: &mut Window,
        cx: &mut Context<V>,
    ) {
        let live_y = f32::from(handle.offset().y);
        let max_y = f32::from(handle.max_offset().y).max(0.0);
        let now = Instant::now();
        let should_schedule = {
            let mut state = self.state.borrow_mut();
            let active = state.core.add_wheel_delta(live_y, max_y, delta_y, now);
            if active && !state.scheduled {
                state.scheduled = true;
                true
            } else {
                false
            }
        };
        if should_schedule {
            schedule_next_frame(
                self.state.clone(),
                handle.clone(),
                cx.entity().downgrade(),
                window,
            );
        }
    }
}

/// Drop-in [`VirtualListScrollHandle`] wrapper that smoothly interpolates
/// discrete mouse-wheel scrolling (`ScrollDelta::Lines`) while preserving
/// instant pixel-precise trackpad/touch/`MiddleScroll` input and cancelling
/// cleanly on programmatic jumps, keyboard navigation, and scrollbar drags.
#[derive(Clone)]
pub struct SmoothVirtualListScrollHandle {
    inner: VirtualListScrollHandle,
    smooth: SmoothScroll,
}

impl Default for SmoothVirtualListScrollHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl Deref for SmoothVirtualListScrollHandle {
    type Target = VirtualListScrollHandle;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

impl ScrollbarHandle for SmoothVirtualListScrollHandle {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.inner.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        self.inner.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.smooth.cancel();
        self.inner.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        self.inner.content_size()
    }

    fn start_drag(&self) {
        self.smooth.cancel();
        self.inner.start_drag();
    }

    fn end_drag(&self) {
        self.inner.end_drag();
    }
}

impl SmoothVirtualListScrollHandle {
    /// Create a new smooth-scrolling virtual-list handle.
    pub fn new() -> Self {
        Self {
            inner: VirtualListScrollHandle::new(),
            smooth: SmoothScroll::default(),
        }
    }

    /// Cancel any active wheel glide immediately.
    pub fn cancel(&self) {
        self.smooth.cancel();
    }

    /// Cancel any active wheel glide and defer a virtual-list item jump.
    pub fn scroll_to_item(&self, ix: usize, strategy: ScrollStrategy) {
        self.smooth.cancel();
        self.inner.scroll_to_item(ix, strategy);
    }

    /// Cancel any active wheel glide and set the scroll offset directly.
    pub fn set_offset(&self, offset: Point<Pixels>) {
        self.smooth.cancel();
        self.inner.set_offset(offset);
    }

    /// Wrap a `v_virtual_list` element so discrete `ScrollDelta::Lines` wheel
    /// events glide smoothly while `ScrollDelta::Pixels`, horizontal wheels,
    /// `.occlude()` popovers, and `reduce_motion` pass straight through.
    ///
    /// Preserves the wrapped child's full flex size (`size_full().min_h_0()`).
    pub fn wrap<V: 'static>(
        &self,
        enabled: bool,
        content: impl IntoElement,
        on_wheel: impl Fn(&mut V, &mut Window, &mut Context<V>) + 'static,
        cx: &mut Context<V>,
    ) -> Div {
        self.smooth
            .wrap(self.inner.base_handle(), enabled, content, on_wheel, cx)
    }
}

fn schedule_next_frame<V: 'static>(
    state: Rc<RefCell<SmoothScrollState>>,
    handle: ScrollHandle,
    view: WeakEntity<V>,
    window: &mut Window,
) {
    window.on_next_frame(move |window, cx| {
        step_frame(state, handle, view, window, cx);
    });
}

fn step_frame<V: 'static>(
    state: Rc<RefCell<SmoothScrollState>>,
    handle: ScrollHandle,
    view: WeakEntity<V>,
    window: &mut Window,
    cx: &mut App,
) {
    let offset = handle.offset();
    let live_y = f32::from(offset.y);
    let max_y = f32::from(handle.max_offset().y).max(0.0);

    if view.upgrade().is_none() {
        let mut st = state.borrow_mut();
        st.scheduled = false;
        st.core.cancel();
        return;
    }

    if cx.reduce_motion() {
        let snap = {
            let mut st = state.borrow_mut();
            st.scheduled = false;
            let snap = (st.core.active && !st.core.has_external_drift(live_y))
                .then_some(st.core.target_y.clamp(-max_y, 0.0));
            st.core.cancel();
            snap
        };
        if let Some(target_y) = snap {
            handle.set_offset(point(offset.x, px(target_y)));
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                state.borrow_mut().core.cancel();
            }
        }
        return;
    }

    let now = Instant::now();
    let outcome = {
        let mut st = state.borrow_mut();
        st.scheduled = false;
        if !st.core.active {
            StepOutcome::Idle
        } else if st.core.has_external_drift(live_y) {
            st.core.cancel();
            StepOutcome::Idle
        } else {
            let dt = now
                .saturating_duration_since(st.core.last_tick)
                .as_secs_f32();
            st.core.last_tick = now;
            st.core.step(dt, max_y)
        }
    };

    match outcome {
        StepOutcome::Idle => {}
        StepOutcome::Waiting => {
            let mut st = state.borrow_mut();
            if st.core.active && !st.scheduled {
                st.scheduled = true;
                drop(st);
                schedule_next_frame(state, handle, view, window);
            }
        }
        StepOutcome::Moved(next_y) => {
            handle.set_offset(point(offset.x, px(next_y)));
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                state.borrow_mut().core.cancel();
                return;
            }
            let mut st = state.borrow_mut();
            if st.core.active && !st.scheduled {
                st.scheduled = true;
                drop(st);
                schedule_next_frame(state, handle, view, window);
            }
        }
        StepOutcome::Settled(final_y) => {
            handle.set_offset(point(offset.x, px(final_y)));
            if view.update(cx, |_, cx| cx.notify()).is_err() {
                state.borrow_mut().core.cancel();
            }
        }
    }
}

#[cfg(test)]
#[path = "smooth_scroll_tests.rs"]
mod tests;
