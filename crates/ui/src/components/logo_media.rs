//! GPU-composited game logo with optional transparent cartridge or disc art
//! tucked behind the logo's right edge (~20% overlap).

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, Bounds, Entity, Img, IntoElement, ObjectFit, ParentElement as _, Pixels,
    Styled as _, StyledImage as _, div, rems,
};

use crate::art::LruImageCache;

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

/// Optional layout measurement and media-animation hooks for [`logo_with_media_custom`].
#[derive(Default)]
pub struct LogoMediaHooks {
    pub on_logo_bounds: Option<LogoBoundsFn>,
    pub media_transform: Option<MediaTransformFn>,
}

/// Render `logo` alone when `media` is `None`, or composite `media` slightly
/// behind the right edge of `logo` on the GPU using `flex_row_reverse` draw order.
pub fn logo_with_media(
    logo: Img,
    media: Option<Img>,
    logo_h: f32,
    max_w: f32,
    centered: bool,
    image_cache: Option<&Entity<LruImageCache>>,
) -> AnyElement {
    logo_with_media_custom(
        logo,
        media,
        logo_h,
        max_w,
        centered,
        image_cache,
        LogoMediaHooks::default(),
    )
}

/// Variant of [`logo_with_media`] accepting optional foreground-logo bounds
/// reporting and media element transformation (used by Big Picture Page ->
/// Launch Splash glide so only the foreground logo is measured).
pub fn logo_with_media_custom(
    logo: Img,
    media: Option<Img>,
    logo_h: f32,
    max_w: f32,
    centered: bool,
    image_cache: Option<&Entity<LruImageCache>>,
    hooks: LogoMediaHooks,
) -> AnyElement {
    let apply_cache = |i: Img| match image_cache {
        Some(cache) => i.image_cache(cache),
        None => i,
    };

    let Some(media) = media else {
        let logo_el = apply_cache(logo)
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
        return if centered {
            h_flex()
                .w_full()
                .justify_center()
                .child(holder)
                .into_any_element()
        } else {
            holder.into_any_element()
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
            apply_cache(media)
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
            apply_cache(logo)
                .h(rems(logo_h))
                .max_w(rems(logo_max_w))
                .object_fit(ObjectFit::Contain),
        );

    // `flex_row_reverse` paints `media_el` FIRST (behind) and `logo_box` SECOND
    // (on top) while placing `logo_box` on the left and `media_el` on the right.
    // Give the flex container an explicit `w_full()` so Taffy never collapses an
    // auto-width `flex_row_reverse` container to 0 px around async-decoded images:
    // `.justify_start()` (`JustifyContent::Start`, physical left in LTR) anchors
    // `logo_box` to the left edge and `.justify_center()` centers the composite.
    h_flex()
        .w_full()
        .max_w_full()
        .h(rems(logo_h))
        .when(!centered, |d| d.max_w(rems(max_w)).justify_start())
        .when(centered, |d| d.justify_center())
        .flex_row_reverse()
        .items_center()
        .overflow_hidden()
        .child(media_el)
        .child(logo_box)
        .into_any_element()
}

#[cfg(test)]
mod tests;
