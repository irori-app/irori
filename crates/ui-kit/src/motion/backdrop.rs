//! An outgoing art key lives for one switch at most. Hold no textures here.
use std::time::{Duration, Instant};

use gpui_kit::{Context, SharedString, Task};

use super::{STANDARD, enter_curve};

/// Resolve the host's effect once, when the selection changes.
pub struct BackdropCurve {
    duration: Duration,
    opacity: Box<dyn Fn(Duration) -> f32>,
}

impl BackdropCurve {
    pub fn new(duration: Duration, opacity: impl Fn(Duration) -> f32 + 'static) -> Self {
        Self {
            duration: duration.min(STANDARD),
            opacity: Box::new(opacity),
        }
    }

    pub fn native() -> Self {
        let ease = enter_curve();
        Self::new(STANDARD, move |t| {
            ease(t.as_secs_f32() / STANDARD.as_secs_f32())
        })
    }
}

struct Switch {
    previous: SharedString,
    start: Instant,
    curve: BackdropCurve,
    _deadline: Task<()>,
}

/// Paint only the current art once the deadline has passed.
pub struct BackdropFrame {
    pub previous: Option<SharedString>,
    pub opacity: f32,
}

impl BackdropFrame {
    const STILL: Self = Self {
        previous: None,
        opacity: 1.,
    };
}

#[derive(Default)]
pub struct BackdropHistory {
    current: Option<SharedString>,
    active: Option<Switch>,
    last_switch: Option<Instant>,
}

impl BackdropHistory {
    #[cfg(test)]
    pub(super) fn has_underlay(&self) -> bool {
        self.active.is_some()
    }

    #[cfg(test)]
    pub(super) fn current_key(&self) -> Option<&str> {
        self.current.as_deref()
    }

    /// Standard timing for callers that draw their own fade.
    pub fn sync<V: 'static>(
        &mut self,
        next: Option<&str>,
        cx: &mut Context<V>,
        clear: impl FnMut(&mut V, &mut Context<V>) + 'static,
    ) -> Option<String> {
        self.transition(
            next,
            Instant::now(),
            false,
            cx,
            |_| Some(BackdropCurve::native()),
            clear,
        )
        .previous
        .map(|key| key.to_string())
    }

    /// A hidden or reduced frame interrupts even when the URL did not change.
    /// Repeated navigation replaces the selection without queueing fades.
    pub fn transition<V: 'static>(
        &mut self,
        next: Option<&str>,
        now: Instant,
        immediate: bool,
        cx: &mut Context<V>,
        resolve: impl FnOnce(&Context<V>) -> Option<BackdropCurve>,
        mut clear: impl FnMut(&mut V, &mut Context<V>) + 'static,
    ) -> BackdropFrame {
        let Some(url) = next else {
            self.clear();
            return BackdropFrame::STILL;
        };
        let changed = self.current.as_deref() != Some(url);
        if immediate || cx.reduce_motion() {
            self.clear_previous();
            if changed {
                self.current = Some(url.to_owned().into());
            }
            return BackdropFrame::STILL;
        }
        if changed {
            self.active = None;
            let Some(previous) = self.current.replace(url.to_owned().into()) else {
                return BackdropFrame::STILL;
            };
            if self
                .last_switch
                .replace(now)
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(80))
            {
                return BackdropFrame::STILL;
            }
            let Some(curve) = resolve(cx).filter(|c| !c.duration.is_zero()) else {
                return BackdropFrame::STILL;
            };
            // Finish even if the new image never arrives and no redraw is requested.
            let timer = cx.background_executor().timer(curve.duration);
            self.active = Some(Switch {
                previous,
                start: now,
                curve,
                _deadline: cx.spawn(async move |view, cx| {
                    timer.await;
                    view.update(cx, |view, cx| clear(view, cx)).ok();
                }),
            });
        }
        let Some(switch) = &self.active else {
            return BackdropFrame::STILL;
        };
        let elapsed = now.saturating_duration_since(switch.start);
        if elapsed >= switch.curve.duration {
            self.active = None;
            return BackdropFrame::STILL;
        }
        let opacity = (switch.curve.opacity)(elapsed);
        BackdropFrame {
            previous: Some(switch.previous.clone()),
            opacity: if opacity.is_finite() {
                opacity.clamp(0., 1.)
            } else {
                1.
            },
        }
    }

    /// Drop only the outgoing layer and its timer. Keep the current selection.
    pub fn clear_previous(&mut self) -> bool {
        self.last_switch = None;
        self.active.take().is_some()
    }

    /// Leaving the route invalidates both keys, including the starting image.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}
