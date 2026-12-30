//! Presentation of collapsed layers and their reading time. GPUI owns dismissal.
use std::{
    cell::Cell,
    collections::HashMap,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gpui_kit::base::{ElementExt as _, ToastMotion};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::{
    Animation, AnimationExt as _, App, Bounds, Context, Div, EntityId, FocusHandle, Global, Hsla,
    InteractiveElement as _, IntoElement as _, ParentElement as _, Pixels, Styled as _, Window,
    div, relative, rems,
};

// gpui-component 0.8 starts this countdown after the stack's entry transition.
const TIMEOUT: Duration = Duration::from_secs(5);

/// The whole stack, including gaps and persistent siblings, pauses as one.
/// Only a mounted card owns a strong reference. Never keep a window alive.
#[derive(Default)]
struct Surfaces(HashMap<EntityId, Weak<Surface>>);
impl Global for Surfaces {}

pub(super) struct Surface {
    id: EntityId,
    focus: FocusHandle,
    bounds: Cell<Option<Bounds<Pixels>>>,
    open_height: Cell<Option<Pixels>>,
    countdown: Cell<Countdown>,
}

impl Surface {
    pub(super) fn mounted(cx: &mut Context<Notification>) -> Rc<Self> {
        let surface = Rc::new(Self {
            id: cx.entity_id(),
            focus: cx.focus_handle(),
            bounds: Cell::default(),
            open_height: Cell::default(),
            countdown: Cell::new(Countdown::new(cx.background_executor().now())),
        });
        let live = &mut cx.default_global::<Surfaces>().0;
        live.retain(|_, s| s.strong_count() > 0);
        live.insert(surface.id, Rc::downgrade(&surface));
        surface
    }

    /// Match the layer height to the newest card so a taller card behind
    /// it never leaves text or a clickable action hanging out of the stack.
    pub(super) fn layer(&self, window: &mut Window, cx: &mut App) -> Layer {
        let mounted = window.notifications(cx);
        let front = mounted.last().map(|note| note.entity_id());
        let mut front_height = None;
        let mut area: Option<Bounds<Pixels>> = None;
        let focused = window.focused(cx);
        let live = &cx.global::<Surfaces>().0;
        for surface in mounted
            .iter()
            .filter_map(|n| live.get(&n.entity_id()).and_then(Weak::upgrade))
        {
            if focused.as_ref().is_some_and(|f| {
                f.contains(&surface.focus, window) || surface.focus.contains(f, window)
            }) {
                return Layer::Reading;
            }
            if let Some(bounds) = surface.bounds.get() {
                if Some(surface.id) == front && surface.id != self.id {
                    front_height = Some(bounds.size.height);
                }
                area = Some(area.map_or(bounds, |a| a.union(&bounds)));
            }
        }
        if area.is_some_and(|b| b.contains(&window.mouse_position())) {
            Layer::Reading
        } else {
            front_height.map_or(Layer::Front, Layer::Covered)
        }
    }

    pub(super) fn finish(
        self: &Rc<Self>,
        card: Div,
        timed: bool,
        tone: Hsla,
        layer: Layer,
        reveal: f32,
        cx: &App,
    ) -> Div {
        let state = self.clone();
        let covered = matches!(layer, Layer::Covered(_));
        let card = card
            .track_focus(&self.focus)
            .on_prepaint(move |bounds, _, _| {
                state.bounds.set(Some(bounds));
                if !covered {
                    state.open_height.set(Some(bounds.size.height));
                }
            });
        let paused = matches!(layer, Layer::Reading);
        let mut clock = self.countdown.get();
        let remaining = clock.sample(cx.background_executor().now(), paused);
        self.countdown.set(clock);
        if let Layer::Covered(height) = layer {
            let from = self.open_height.get().unwrap_or(height);
            return card.h(height + (from - height) * reveal);
        }
        if !timed || cx.reduce_motion() {
            return card;
        }
        let card = card.pb_1();
        if remaining.is_zero() {
            return card;
        }
        let track = div()
            .debug_selector(|| "toast-time".into())
            .absolute()
            .bottom_1p5()
            .left_4()
            .right_4()
            .rounded_full()
            .bg(tone.opacity(0.14))
            .h(rems(0.125));
        let ink = div()
            .debug_selector(|| "toast-remaining".into())
            .h_full()
            .rounded_full()
            .bg(tone.opacity(0.86))
            .w(relative(remaining.as_secs_f32() / TIMEOUT.as_secs_f32()));
        let ink = if paused {
            ink.into_any_element()
        } else {
            // Only sample during the five-second read window. Let the shell
            // sleep on hover, on keyboard focus and with reduced motion.
            let frames = Animation::new(TIMEOUT + ToastMotion::sonner().duration).with_max_fps(24.);
            ink.with_animation("read-time", frames, |bar, _| bar)
                .into_any_element()
        };
        card.child(track.child(ink))
    }
}

// Fade the contents *while* the layer moves back. Hiding them in one
// frame otherwise leaves an empty, full-size card until the stack settles.
pub(super) enum Layer {
    Front,
    Covered(Pixels),
    Reading,
}

impl Layer {
    pub(super) fn reveal(&self, window: &mut Window, cx: &mut App) -> f32 {
        use gpui_kit::base::motion::{Spring, spring};
        let covered = matches!(self, Self::Covered(_));
        let response = if covered {
            ToastMotion::sonner().duration
        } else {
            crate::motion::PANEL
        };
        spring(
            "layer-visibility",
            if covered { 0.0_f32 } else { 1.0 },
            Spring::new(response),
            window,
            cx,
        )
    }
}

#[derive(Clone, Copy)]
struct Countdown {
    last: Instant,
    remaining: Duration,
    paused: bool,
}

impl Countdown {
    fn new(now: Instant) -> Self {
        Self {
            last: now + ToastMotion::sonner().duration,
            remaining: TIMEOUT,
            paused: false,
        }
    }

    fn sample(&mut self, now: Instant, paused: bool) -> Duration {
        if !self.paused {
            self.remaining = self
                .remaining
                .saturating_sub(now.saturating_duration_since(self.last));
        }
        self.last = self.last.max(now);
        self.paused = paused;
        self.remaining
    }
}

#[test]
fn countdown_excludes_entry_and_the_entire_reading_pause() {
    let now = Instant::now();
    let shown = now + ToastMotion::sonner().duration;
    let mut clock = Countdown::new(now);
    assert_eq!(clock.sample(now, false), TIMEOUT);
    assert_eq!(clock.sample(shown, false), TIMEOUT);
    assert_eq!(
        clock.sample(shown + Duration::from_secs(2), true),
        Duration::from_secs(3)
    );
    assert_eq!(
        clock.sample(shown + Duration::from_secs(12), false),
        Duration::from_secs(3)
    );
    assert_eq!(
        clock.sample(shown + Duration::from_secs(16), false),
        Duration::ZERO
    );
}
