//! Irori's motion: a few shared tempos and helpers so every animation moves
//! the same way. GPUI renders all of them in their end state while the user
//! reduces motion (the shell keeps `App::reduce_motion` in sync with the
//! setting), so callers need no checks of their own.

mod transfer;
pub use transfer::{TransferBar, transfer_ring};

use std::time::Duration;

use gpui_kit::component::progress::Progress;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, AnyView, Context, Div, ElementId, Hsla, IntoElement,
    ParentElement as _, SpringAnimation, SpringConfig, Styled, Task, div, linear_color_stop,
    linear_gradient, px, rems,
};

/// Feedback to a pointer or key: hover lifts, presses.
pub const QUICK: Duration = Duration::from_millis(140);
/// A window surface or panel settling into place.
pub const PANEL: Duration = Duration::from_millis(180);
/// Blending artwork, where a larger change needs a little longer.
pub const STANDARD: Duration = Duration::from_millis(240);
/// Critically damped spring for hover and focus.
pub const HOVER_SPRING: SpringConfig = SpringConfig::new(2025.0, 90.0, 1.0);

/// A unit interval. Retarget the running spring on reversal, start new rows
/// at rest and stop within half a percent of the destination.
pub fn emphasis(active: bool) -> SpringAnimation<f32> {
    SpringAnimation::new(HOVER_SPRING)
        .to(if active { 1.0 } else { 0.0 })
        .with_epsilon(0.005)
}

/// Keep text, the focus ring and hit target immediate. Only the low-contrast
/// background follows selection, so a wrapping tab row never needs measuring.
pub fn selection_fill<E: IntoElement + Styled + 'static>(
    id: impl Into<ElementId>,
    element: E,
    selected: bool,
    fill: Hsla,
) -> AnyElement {
    element
        .with_spring(id, emphasis(selected), move |el, amount| {
            if amount > 0.0 {
                el.bg(fill.opacity(amount))
            } else {
                el
            }
        })
        .into_any_element()
}

/// Fast start, gentle stop: the curve for things entering.
pub fn enter_curve() -> impl Fn(f32) -> f32 {
    gpui_kit::ease_out_quint()
}

/// Easing curve that holds at `0.0` until `delay_fraction` of the total
/// duration has elapsed, then runs `ease_out_quint` to `1.0`. At `t >= 1.0`
/// (including `reduce_motion`) it always returns `1.0`.
pub fn delayed_ease_out(delay_fraction: f32) -> impl Fn(f32) -> f32 {
    let split = delay_fraction.clamp(0.0, 0.95);
    let ease = gpui_kit::ease_out_quint();
    move |raw| {
        if raw >= 1.0 {
            1.0
        } else if raw <= split {
            0.0
        } else {
            ease(((raw - split) / (1.0 - split)).clamp(0.0, 1.0))
        }
    }
}

/// Fades `element` in over [`STANDARD`] the first time it renders under `id`.
/// A new `id` plays it again.
pub fn fade_in<E>(id: impl Into<ElementId>, element: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(STANDARD).with_easing(enter_curve()),
            |el, t| el.opacity(t),
        )
        .into_any_element()
}

/// Switch content in place. Keep the first frame readable during repeated
/// navigation. Leave stable chrome and scroll controls outside this layer.
pub fn content_in<E>(id: impl Into<ElementId>, element: E) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(QUICK).with_easing(enter_curve()),
            |el, t| el.opacity(0.78 + 0.22 * t),
        )
        .into_any_element()
}

/// Fades `element` out from `1.0` to `0.0` over `duration` (one-shot). Under
/// `reduce_motion`, resolves immediately to `0.0` opacity.
pub fn fade_out<E>(id: impl Into<ElementId>, element: E, duration: Duration) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(duration).with_easing(enter_curve()),
            |el, t| el.opacity((1.0 - t).clamp(0.0, 1.0)),
        )
        .into_any_element()
}

/// Fades `element` in while it settles `rise` pixels upward into place. For
/// elements in normal flow (it offsets them with relative positioning).
pub fn rise_in<E>(id: impl Into<ElementId>, element: E, rise: f32) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(PANEL).with_easing(enter_curve()),
            move |el, t| {
                el.opacity(0.6 + 0.4 * t)
                    .relative()
                    .top(px(rise * (1.0 - t)))
            },
        )
        .into_any_element()
}

/// Staggered one-shot fade + rise after `delay`. Resolves immediately to its
/// final static state when `App::reduce_motion` is enabled.
pub fn stagger_rise_in<E>(
    id: impl Into<ElementId>,
    element: E,
    rise: f32,
    delay: Duration,
    duration: Duration,
) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    let total = delay.saturating_add(duration);
    if total.is_zero() {
        return element.into_any_element();
    }
    let split = (delay.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 0.95);
    element
        .with_animation(
            id,
            Animation::new(total).with_easing(delayed_ease_out(split)),
            move |el, t| el.opacity(t).relative().top(px(rise * (1.0 - t))),
        )
        .into_any_element()
}

/// Fades `element` in while it slides `distance` pixels in from its right
/// (from its left when negative), such as a panel opening at a window's
/// edge. For elements in normal flow (it offsets them with relative
/// positioning).
pub fn slide_in<E>(id: impl Into<ElementId>, element: E, distance: f32) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(PANEL).with_easing(enter_curve()),
            move |el, t| {
                el.opacity(0.6 + 0.4 * t)
                    .relative()
                    .left(px(distance * (1.0 - t)))
            },
        )
        .into_any_element()
}

/// Absolute left-edge sheets keep their controls on screen, even on the
/// first frame. Travel is independent of panel width and scales with text.
pub fn left_sheet_in<E>(id: impl Into<ElementId>, sheet: E, inset_rem: f32) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    sheet
        .with_animation(
            id,
            Animation::new(PANEL).with_easing(enter_curve()),
            move |el, t| {
                el.left(rems(inset_rem - 0.75 * (1.0 - t)))
                    .opacity(0.82 + 0.18 * t)
            },
        )
        .into_any_element()
}

/// Absolute right-edge sheets keep their controls on screen, even on the
/// first frame. Travel is independent of panel width and scales with text.
pub fn right_sheet_in<E>(id: impl Into<ElementId>, sheet: E, inset_rem: f32) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    sheet
        .with_animation(
            id,
            Animation::new(PANEL).with_easing(enter_curve()),
            move |el, t| {
                el.right(rems(inset_rem - 0.75 * (1.0 - t)))
                    .opacity(0.82 + 0.18 * t)
            },
        )
        .into_any_element()
}

/// Slides a bar pinned to the top of its parent (`absolute().top_0()`) down
/// into view by `distance` pixels while it fades in.
pub fn drop_in<E>(id: impl Into<ElementId>, element: E, distance: f32) -> AnyElement
where
    E: IntoElement + Styled + 'static,
{
    element
        .with_animation(
            id,
            Animation::new(PANEL).with_easing(enter_curve()),
            move |el, t| el.opacity(0.6 + 0.4 * t).top(px(-distance * (1.0 - t))),
        )
        .into_any_element()
}

/// Critically damped spring (≈175 ms settle) for crossfading panel views
/// without remounting their element tree.
pub const PANEL_FADE_SPRING: SpringConfig = SpringConfig::new(1800.0, 84.9, 1.0);

/// Absolute full-size panel layer wrapped in a stable keyed spring opacity
/// animation so entering, settled, and leaving views keep one `ElementId`.
pub fn panel_crossfade_layer(
    id: impl Into<ElementId>,
    view: AnyView,
    target: f32,
    initial: f32,
) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(view)
        .with_spring(
            id,
            SpringAnimation::new(PANEL_FADE_SPRING)
                .to(target)
                .from(initial)
                .with_epsilon(0.005),
            |el, opacity| el.opacity(opacity.clamp(0.0, 1.0)),
        )
        .into_any_element()
}

/// Soft top-edge feather gradient behind body content directly under a hero
/// banner so the banner's opaque `bg` bottom edge dissolves smoothly into the
/// blurred backdrop below with no horizontal cut.
pub fn hero_seam_fade(height_rem: f32, bg: Hsla) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(rems(height_rem))
        .bg(linear_gradient(
            180.,
            linear_color_stop(bg, 0.),
            linear_color_stop(bg.opacity(0.), 1.),
        ))
}

/// Tracks the previous active backdrop URL during [`STANDARD`] fades so
/// switching games blends art-to-art and drops the underlay once settled.
#[derive(Default)]
pub struct BackdropHistory {
    current: Option<String>,
    previous: Option<String>,
    clear_task: Option<Task<()>>,
}

impl BackdropHistory {
    /// Update the active backdrop URL and return the outgoing URL to render
    /// underneath while the new backdrop fades in.
    pub fn sync<V: 'static>(
        &mut self,
        next: Option<&str>,
        cx: &mut Context<V>,
        mut clear_fn: impl FnMut(&mut V, &mut Context<V>) + 'static,
    ) -> Option<String> {
        if cx.reduce_motion() {
            self.clear_previous();
        }
        if self.current.as_deref() != next {
            match next {
                Some(url) => {
                    let prev = self.current.replace(url.to_owned());
                    if prev.is_some() && !cx.reduce_motion() {
                        self.previous = prev;
                        let clear_after = STANDARD + Duration::from_millis(40);
                        self.clear_task = Some(cx.spawn(async move |this, cx| {
                            cx.background_executor().timer(clear_after).await;
                            this.update(cx, |this, cx| clear_fn(this, cx)).ok();
                        }));
                    } else {
                        self.previous = None;
                        self.clear_task = None;
                    }
                }
                None => self.clear(),
            }
        }
        self.previous.clone()
    }

    /// Drop only the outgoing underlay once its transition has settled.
    pub fn clear_previous(&mut self) {
        self.previous = None;
        self.clear_task = None;
    }

    /// Clear active and previous URLs plus any pending timer.
    pub fn clear(&mut self) {
        self.current = None;
        self.previous = None;
        self.clear_task = None;
    }
}

/// Critically damped spring (≈400 ms response) for progress bars.
const PROGRESS_SPRING: SpringConfig = SpringConfig::new(200.0, 28.3, 1.0);

/// A progress bar that glides to each new percentage instead of jumping, as
/// download progress arrives in steps. `None` shows the indeterminate bar.
pub fn gliding_progress(id: impl Into<ElementId>, percent: Option<f32>) -> AnyElement {
    let id = id.into();
    let bar = Progress::new(id.clone()).loading(percent.is_none());
    match percent {
        Some(percent) => bar
            .with_spring(
                id,
                SpringAnimation::new(PROGRESS_SPRING)
                    .to(percent)
                    .with_epsilon(0.05),
                |bar, value: f32| bar.value(value),
            )
            .into_any_element(),
        None => bar.into_any_element(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_ease_out_holds_zero_then_reaches_one() {
        let curve = delayed_ease_out(0.25);
        assert_eq!(curve(0.0), 0.0);
        assert_eq!(curve(0.25), 0.0);
        let mid = curve(0.625);
        assert!(
            mid > 0.5 && mid < 1.0,
            "expected ease-out progress, got {mid}"
        );
        assert_eq!(curve(1.0), 1.0);
        assert_eq!(curve(1.5), 1.0);
    }

    struct Selection {
        active: bool,
        entering: bool,
    }

    impl gpui_kit::Render for Selection {
        fn render(&mut self, _: &mut gpui_kit::Window, _: &mut Context<Self>) -> impl IntoElement {
            let row = div()
                .size_full()
                .child(crate::components::art_loading())
                .child(selection_fill(
                    "active",
                    div(),
                    self.active,
                    gpui_kit::white(),
                ));
            if self.entering {
                content_in("tab", row)
            } else {
                row.into_any_element()
            }
        }
    }

    #[gpui_kit::test]
    fn static_rows_and_placeholders_do_not_tick(cx: &mut gpui_kit::TestAppContext) {
        cx.update(gpui_kit::component::init);
        let window = cx.open_window(gpui_kit::size(px(160.), px(80.)), |_, _| Selection {
            active: true,
            entering: false,
        });
        let frame = |cx: &mut gpui_kit::TestAppContext| {
            cx.run_until_parked();
            window
                .update(cx, |_, w, cx| w.simulate_next_frame(cx))
                .unwrap()
        };
        assert_eq!(frame(cx), 0);
        window
            .update(cx, |row, _, cx| {
                row.active = false;
                cx.notify();
            })
            .unwrap();
        assert!(frame(cx) > 0);
        // Opt out during a reversal. Flush the previously scheduled frame,
        // then verify neither a fresh tab nor the selection queues more.
        cx.update(|cx| cx.set_reduce_motion(true));
        window
            .update(cx, |row, _, cx| {
                row.active = true;
                row.entering = true;
                cx.notify();
            })
            .unwrap();
        frame(cx);
        assert_eq!(frame(cx), 0);
    }

    #[gpui_kit::test]
    fn reducing_motion_drops_an_in_flight_underlay_even_without_a_url_change(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::AppContext as _;
        let history = cx.new(|_| BackdropHistory::default());
        history.update(cx, |h, cx| {
            h.sync(Some("a"), cx, |h, _| h.clear_previous());
            assert_eq!(
                h.sync(Some("b"), cx, |h, _| h.clear_previous()).as_deref(),
                Some("a")
            );
            assert!(h.clear_task.is_some());
        });
        cx.update(|cx| cx.set_reduce_motion(true));
        history.update(cx, |h, cx| {
            assert!(h.sync(Some("b"), cx, |h, _| h.clear_previous()).is_none());
            assert!(h.clear_task.is_none());
            assert_eq!(h.current.as_deref(), Some("b"));
        });
    }
}
