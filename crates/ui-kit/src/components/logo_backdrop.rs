//! Contrast-aware backdrop shells for transparent game logos.
//!
//! Logos that already contrast well with the active surface pass through
//! untouched; dark logos over dark themes receive a subtle frosted-light halo
//! and light logos over light themes receive a subtle smoked-glass scrim so
//! wordmarks stay legible without boxing every logo.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, BoxShadow, Img, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Pixels, Styled as _, StyledImage as _, div, linear_color_stop,
    linear_gradient, point, px, rems,
};

/// Adaptive contrast backing drawn behind a transparent game logo.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogoBackdrop {
    /// No backing needed (logo contrasts naturally with the surface).
    #[default]
    None,
    /// Soft frosted-light halo behind predominantly dark logos on dark surfaces.
    LightHalo,
    /// Subtle smoked-glass scrim behind predominantly light logos on light surfaces.
    DarkScrim,
}

/// Wrap `content` in the requested [`LogoBackdrop`] shell, or return `content`
/// unchanged when `backdrop` is [`LogoBackdrop::None`].
pub fn logo_backdrop_shell(backdrop: LogoBackdrop, content: AnyElement) -> AnyElement {
    match backdrop {
        LogoBackdrop::None => content,
        LogoBackdrop::LightHalo => h_flex()
            .debug_selector(|| "logo-backdrop-light-halo".into())
            .items_center()
            .max_w_full()
            .px_3()
            .py_1p5()
            .rounded(rems(0.85))
            .bg(linear_gradient(
                180.,
                linear_color_stop(gpui_kit::white().opacity(0.64), 0.),
                linear_color_stop(gpui_kit::white().opacity(0.76), 1.),
            ))
            .border_1()
            .border_color(gpui_kit::white().opacity(0.28))
            .shadow(vec![BoxShadow {
                color: gpui_kit::white().opacity(0.18),
                offset: point(px(0.), px(2.)),
                blur_radius: px(18.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(content)
            .into_any_element(),
        LogoBackdrop::DarkScrim => h_flex()
            .debug_selector(|| "logo-backdrop-dark-scrim".into())
            .items_center()
            .max_w_full()
            .px_3()
            .py_1p5()
            .rounded(rems(0.85))
            .bg(linear_gradient(
                180.,
                linear_color_stop(gpui_kit::black().opacity(0.52), 0.),
                linear_color_stop(gpui_kit::black().opacity(0.64), 1.),
            ))
            .border_1()
            .border_color(gpui_kit::white().opacity(0.14))
            .shadow(vec![BoxShadow {
                color: gpui_kit::black().opacity(0.18),
                offset: point(px(0.), px(3.)),
                blur_radius: px(16.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(content)
            .into_any_element(),
    }
}

/// Vertical height cap for physical media relative to `logo_h`.
const MEDIA_H_RATIO: f32 = 0.94;
/// Maximum width share of `max_w` allocated to the physical media cutout.
const MEDIA_W_RATIO: f32 = 0.44;
/// Maximum width share of `max_w` allocated to the foreground logo when media is shown.
const LOGO_W_WITH_MEDIA_RATIO: f32 = 0.72;
/// Horizontal tuck behind the foreground logo's right edge (~20% of typical cutout width).
const OVERLAP_H_RATIO: f32 = 0.24;

/// Callback invoked with the foreground logo's painted window bounds.
pub type LogoBoundsFn = Box<dyn Fn(Option<Bounds<Pixels>>) + 'static>;
/// Optional transform applied to the physical-media element (e.g. splash fade-in).
pub type MediaTransformFn = Box<dyn FnOnce(AnyElement) -> AnyElement>;

/// Optional layout measurement, media-animation, and contrast-backdrop hooks
/// for [`compose_game_logo`].
#[derive(Default)]
pub struct LogoMediaHooks {
    pub on_logo_bounds: Option<LogoBoundsFn>,
    pub media_transform: Option<MediaTransformFn>,
    pub backdrop: LogoBackdrop,
}

/// Lay out the logo and optional physical medium after callers attach image caches.
pub fn compose_game_logo(
    logo: Img,
    media: Option<Img>,
    logo_h: f32,
    max_w: f32,
    centered: bool,
    hooks: LogoMediaHooks,
) -> AnyElement {
    let Some(media) = media else {
        let logo_el = logo
            .h(rems(logo_h))
            .max_w(rems(max_w))
            .object_fit(ObjectFit::Contain);
        let holder = div()
            .h(rems(logo_h))
            .max_w_full()
            .overflow_hidden()
            .when_some(hooks.on_logo_bounds, |d, cb| {
                d.on_children_prepainted(move |children, _, _| cb(children.first().copied()))
            })
            .child(logo_el);
        let framed = logo_backdrop_shell(hooks.backdrop, holder.into_any_element());
        return if centered {
            h_flex()
                .w_full()
                .justify_center()
                .child(framed)
                .into_any_element()
        } else if hooks.backdrop != LogoBackdrop::None {
            h_flex()
                .w_full()
                .items_center()
                .child(framed)
                .into_any_element()
        } else {
            framed
        };
    };

    let media_h = logo_h * MEDIA_H_RATIO;
    let media_max_w = (max_w * MEDIA_W_RATIO).max(media_h * 0.75);
    let logo_max_w = (max_w * LOGO_W_WITH_MEDIA_RATIO).max(logo_h);
    let overlap = (logo_h * OVERLAP_H_RATIO).min(media_max_w * 0.35);

    let media_box = div()
        .flex_shrink_0()
        .h(rems(media_h))
        .max_w(rems(media_max_w))
        .ml(rems(-overlap))
        .flex()
        .items_center()
        .child(
            media
                .h(rems(media_h))
                .max_w(rems(media_max_w))
                .object_fit(ObjectFit::Contain),
        )
        .into_any_element();
    let media_el = match hooks.media_transform {
        Some(f) => f(media_box),
        None => media_box,
    };

    // Foreground logo is the second child in `flex_row_reverse`, so it lays out
    // on the left and paints ON TOP of the physical media cutout behind its right edge.
    let logo_box = div()
        .flex_shrink_0()
        .h(rems(logo_h))
        .max_w(rems(logo_max_w))
        .flex()
        .items_center()
        .when_some(hooks.on_logo_bounds, |d, cb| {
            d.on_children_prepainted(move |children, _, _| cb(children.first().copied()))
        })
        .child(
            logo.h(rems(logo_h))
                .max_w(rems(logo_max_w))
                .object_fit(ObjectFit::Contain),
        );
    let logo_el = logo_backdrop_shell(hooks.backdrop, logo_box.into_any_element());

    // `flex_row_reverse` paints `media_el` FIRST (behind) and `logo_el` SECOND
    // (on top) while placing `logo_el` on the left and `media_el` on the right.
    // Give the flex container an explicit `w_full()` so Taffy never collapses an
    // auto-width `flex_row_reverse` container to 0 px around async-decoded images:
    // `.justify_start()` (`JustifyContent::Start`, physical left in LTR) anchors
    // `logo_el` to the left edge and `.justify_center()` centers the composite.
    h_flex()
        .w_full()
        .max_w_full()
        .when(hooks.backdrop == LogoBackdrop::None, |d| {
            d.h(rems(logo_h)).overflow_hidden()
        })
        .when(!centered, |d| d.max_w(rems(max_w)).justify_start())
        .when(centered, |d| d.justify_center())
        .flex_row_reverse()
        .items_center()
        .child(media_el)
        .child(logo_el)
        .into_any_element()
}
