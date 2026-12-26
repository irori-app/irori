//! One-shot Year in review motion primitives: staggered entrance, number
//! count-up, bar and ring fill, slow backdrop zoom, crossfade, and auto-advance
//! segment progress. All animations stop at completion (0% idle CPU) and render
//! statically when `reduce_motion` is enabled.

use std::time::Duration;

use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, v_flex};
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Entity, Hsla, IntoElement,
    ObjectFit, ParentElement as _, SharedString, Styled as _, StyledImage as _, div, img,
    linear_color_stop, linear_gradient, px, relative, rems,
};
use irori_ui::art::{LruImageCache, ambient};
use irori_ui::components::{ArtBackdrop, strongest_legible_weight};
use irori_ui::motion::{delayed_ease_out, enter_curve, stagger_rise_in};

const STAGGER_STEP_MS: u64 = 65;
const ENTER_MS: u64 = 320;
const COUNT_MS: u64 = 680;
const BAR_MS: u64 = 520;
const RING_MS: u64 = 720;
const ZOOM_MS: u64 = 6_500;
const ZOOM_INSET_PX: f32 = 22.0;
const RISE_PX: f32 = 14.0;

/// True when the user or host requested reduced motion.
pub fn reduced(cx: &App) -> bool {
    irori_ui::style::reduce_motion(cx) || cx.reduce_motion()
}

/// Staggered one-shot fade + upward settle keyed by `(slide_key, slot)`.
pub fn stagger(
    slide_key: u64,
    slot: usize,
    element: impl IntoElement + 'static,
    cx: &App,
) -> AnyElement {
    let wrapped = div().child(element);
    if reduced(cx) {
        return wrapped.into_any_element();
    }
    let delay = Duration::from_millis((slot as u64).saturating_mul(STAGGER_STEP_MS));
    let id = SharedString::from(format!("yr-stag-{slide_key}-{slot}"));
    stagger_rise_in(id, wrapped, RISE_PX, delay, Duration::from_millis(ENTER_MS))
}

/// Staggered one-shot entrance for a `flex_1()` grid/row card with `min_w`.
pub fn stagger_flex(
    slide_key: u64,
    slot: usize,
    min_w_rem: f32,
    element: impl IntoElement + 'static,
    cx: &App,
) -> AnyElement {
    let wrapped = v_flex().flex_1().min_w(rems(min_w_rem)).child(element);
    if reduced(cx) {
        return wrapped.into_any_element();
    }
    let delay = Duration::from_millis((slot as u64).saturating_mul(STAGGER_STEP_MS));
    let id = SharedString::from(format!("yr-stag-{slide_key}-{slot}"));
    stagger_rise_in(id, wrapped, RISE_PX, delay, Duration::from_millis(ENTER_MS))
}

/// One-shot count-up display value that animates from `0` to `target` using
/// `format_val`, snapping directly to `target` under `reduce_motion`.
pub fn count_up(
    id: impl Into<ElementId>,
    target: u64,
    delay_ms: u64,
    size_rem: f32,
    format_val: impl Fn(u64) -> SharedString + 'static,
    cx: &App,
) -> AnyElement {
    let base = div()
        .text_size(rems(size_rem))
        .line_height(relative(1.05))
        .font_extrabold();
    if reduced(cx) || target == 0 {
        return base.child(format_val(target)).into_any_element();
    }
    let delay = Duration::from_millis(delay_ms);
    let total = delay.saturating_add(Duration::from_millis(COUNT_MS));
    let split = (delay.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 0.9);
    base.with_animation(
        id,
        Animation::new(total).with_easing(delayed_ease_out(split)),
        move |el, t| {
            let val = if t >= 0.999 {
                target
            } else {
                ((target as f64) * f64::from(t)).round() as u64
            };
            el.opacity((t * 3.0).clamp(0.0, 1.0)).child(format_val(val))
        },
    )
    .into_any_element()
}

/// Horizontal fill bar that grows one-shot from `0` to `fraction`.
pub fn grow_h_bar(
    id: impl Into<ElementId>,
    fraction: f32,
    height_rem: f32,
    min_frac: f32,
    delay_ms: u64,
    (fill, track): (Hsla, Hsla),
    cx: &App,
) -> Div {
    let target = fraction.clamp(0.0, 1.0).max(min_frac);
    let inner = div().h_full().rounded_full().bg(fill);
    let animated = if reduced(cx) {
        inner.w(relative(target)).into_any_element()
    } else {
        let delay = Duration::from_millis(delay_ms);
        let total = delay.saturating_add(Duration::from_millis(BAR_MS));
        let split = (delay.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 0.9);
        inner
            .with_animation(
                id,
                Animation::new(total).with_easing(delayed_ease_out(split)),
                move |el, t| el.w(relative((target * t).max(min_frac * t))),
            )
            .into_any_element()
    };
    div()
        .w_full()
        .h(rems(height_rem))
        .rounded_full()
        .bg(track)
        .overflow_hidden()
        .child(animated)
}

/// Vertical column bar that grows upward one-shot from `0` to `fraction`.
pub fn grow_v_bar(
    id: impl Into<ElementId>,
    fraction: f32,
    delay_ms: u64,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    let target = fraction.clamp(0.03, 1.0);
    let bar = div().w_full().min_h(px(3.)).rounded_t(px(4.)).bg(color);
    if reduced(cx) {
        return bar.h(relative(target)).into_any_element();
    }
    let delay = Duration::from_millis(delay_ms);
    let total = delay.saturating_add(Duration::from_millis(BAR_MS));
    let split = (delay.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 0.9);
    bar.with_animation(
        id,
        Animation::new(total).with_easing(delayed_ease_out(split)),
        move |el, t| el.h(relative((target * t).max(0.01))),
    )
    .into_any_element()
}

pub struct RingAnim {
    pub id: &'static str,
    pub anim_key: SharedString,
    pub size_rem: f32,
    pub color: Hsla,
    pub percent: f32,
    pub a11y: SharedString,
}

/// Animated `ProgressCircle` that sweeps smoothly from `0%` to `percent` once.
pub fn grow_ring(spec: RingAnim, center: AnyElement, cx: &App) -> AnyElement {
    let target = spec.percent.clamp(0.0, 100.0);
    let ring = ProgressCircle::new(spec.id)
        .size(rems(spec.size_rem))
        .color(spec.color)
        .accessibility_label(spec.a11y)
        .child(center);
    if reduced(cx) {
        return ring.value(target).into_any_element();
    }
    ring.with_animation(
        spec.anim_key,
        Animation::new(Duration::from_millis(RING_MS)).with_easing(enter_curve()),
        move |r, t| r.value(target * t),
    )
    .into_any_element()
}

/// Ambient game-art backdrop with a subtle, non-looping one-shot zoom per story
/// and clean crossfade. Falls back to static [`ArtBackdrop`] under `reduce_motion`.
pub fn zoom_backdrop(
    art: Option<String>,
    prev_art: Option<String>,
    slide_key: u64,
    cache: &Entity<LruImageCache>,
    cx: &mut App,
) -> AnyElement {
    if reduced(cx) {
        return ArtBackdrop::new(art).image_cache(cache).into_any_element();
    }
    let bg = cx.theme().background;
    let base = div()
        .absolute()
        .inset_0()
        .size_full()
        .overflow_hidden()
        .bg(bg);
    let curr_ambient = art.as_deref().and_then(|u| ambient(u, cx));
    let prev_ambient = prev_art.as_deref().and_then(|u| ambient(u, cx));

    let make_scrim = || {
        div().absolute().inset_0().size_full().bg(linear_gradient(
            180.,
            linear_color_stop(bg.opacity(0.), 0.2),
            linear_color_stop(bg.opacity(0.24), 1.),
        ))
    };

    let mut container = base;

    // Outgoing backdrop layer fades out smoothly during crossfade.
    if let Some(prev) = prev_ambient
        && curr_ambient
            .as_ref()
            .is_none_or(|c| c.backdrop != prev.backdrop)
    {
        let prev_layer = div()
            .absolute()
            .top(px(-ZOOM_INSET_PX))
            .bottom(px(-ZOOM_INSET_PX))
            .left(px(-ZOOM_INSET_PX))
            .right(px(-ZOOM_INSET_PX))
            .child(
                img(prev.backdrop)
                    .size_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(0.45)
                    .image_cache(cache),
            );
        container = container.child(irori_ui::motion::fade_out(
            SharedString::from(format!("yr-bg-out-{slide_key}")),
            div()
                .absolute()
                .inset_0()
                .size_full()
                .overflow_hidden()
                .child(prev_layer),
            Duration::from_millis(320),
        ));
    }

    // Current backdrop layer fades in and performs one gentle Ken Burns zoom.
    if let Some(curr) = curr_ambient {
        let th = cx.theme();
        let max_weight = if th.mode.is_dark() { 0.72 } else { 0.42 };
        let weight = strongest_legible_weight(
            bg,
            &[th.foreground, th.muted_foreground],
            [curr.darkest, curr.lightest],
            max_weight,
        );
        if weight > 0. {
            let path = curr.backdrop.clone();
            let cache_clone = cache.clone();
            let zoom_frame = div()
                .absolute()
                .child(
                    img(path)
                        .size_full()
                        .object_fit(ObjectFit::Cover)
                        .opacity(weight)
                        .image_cache(&cache_clone),
                )
                .with_animation(
                    SharedString::from(format!("yr-bg-zoom-{slide_key}")),
                    Animation::new(Duration::from_millis(ZOOM_MS))
                        .with_easing(gpui_kit::ease_in_out),
                    |el, t| {
                        let inset = -ZOOM_INSET_PX * t;
                        el.top(px(inset))
                            .bottom(px(inset))
                            .left(px(inset))
                            .right(px(inset))
                    },
                );
            let fade_layer = div()
                .absolute()
                .inset_0()
                .size_full()
                .overflow_hidden()
                .child(zoom_frame)
                .child(make_scrim())
                .with_animation(
                    SharedString::from(format!("yr-bg-in-{slide_key}")),
                    Animation::new(Duration::from_millis(340)).with_easing(enter_curve()),
                    |el, t| el.opacity(t),
                );
            container = container.child(fade_layer);
        }
    }

    container.into_any_element()
}

/// Active top-bar segment fill: smoothly sweeps from `start_frac` to `1.0`
/// over `remaining` while auto-advance is playing, or holds statically when
/// paused/off/reduced-motion (0% idle CPU).
pub fn segment_fill(
    anim_id: SharedString,
    color: Hsla,
    running: bool,
    start_frac: f32,
    remaining: Duration,
    cx: &App,
) -> AnyElement {
    let clamped = start_frac.clamp(0.0, 1.0);
    let bar = div().h_full().rounded_full().bg(color);
    if !running || reduced(cx) || remaining.is_zero() {
        return bar.w(relative(clamped)).into_any_element();
    }
    bar.with_animation(anim_id, Animation::new(remaining), move |el, t| {
        let frac = (clamped + (1.0 - clamped) * t).clamp(0.0, 1.0);
        el.w(relative(frac))
    })
    .into_any_element()
}
