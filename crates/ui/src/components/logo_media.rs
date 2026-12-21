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

    let composite = h_flex()
        .flex_row_reverse()
        .w_auto()
        .h(rems(logo_h))
        .max_w(rems(max_w))
        .items_center()
        .overflow_hidden()
        .child(media_el)
        .child(logo_box);

    h_flex()
        .w_full()
        .max_w_full()
        .when(centered, |d| d.justify_center())
        .child(composite)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::{
        Bounds, Image, ImageFormat, IntoElement, ParentElement as _, Pixels, Render, Styled as _,
        div, img, px,
    };

    use super::*;

    fn test_svg(w: u32, h: u32, fill: &str) -> Arc<Image> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}"><rect width="{w}" height="{h}" fill="{fill}"/></svg>"#
        );
        Arc::new(Image::from_bytes(ImageFormat::Svg, svg.into_bytes()))
    }

    #[gpui_kit::test]
    fn logo_with_media_overlaps_behind_right_edge_and_honors_alignment(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        struct Harness {
            logo: Arc<Image>,
            media: Arc<Image>,
            centered: bool,
            outer_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
            logo_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
            media_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
        }

        impl Render for Harness {
            fn render(
                &mut self,
                _: &mut gpui_kit::Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let outer = Rc::clone(&self.outer_bounds);
                let logo_b = Rc::clone(&self.logo_bounds);
                let media_b = Rc::clone(&self.media_bounds);
                let el = logo_with_media_custom(
                    img(self.logo.clone()),
                    Some(img(self.media.clone())),
                    5.0,
                    24.0,
                    self.centered,
                    None,
                    LogoMediaHooks {
                        on_logo_bounds: Some(Box::new(move |b| logo_b.set(b))),
                        media_transform: Some(Box::new(move |m| {
                            div()
                                .on_children_prepainted(move |children, _, _| {
                                    media_b.set(children.first().copied());
                                })
                                .child(m)
                                .into_any_element()
                        })),
                    },
                );
                div()
                    .w(px(640.0))
                    .h(px(160.0))
                    .on_children_prepainted(move |children, _, _| {
                        outer.set(children.first().copied());
                    })
                    .child(el)
            }
        }

        let logo = test_svg(240, 80, "#ffffff");
        let media = test_svg(100, 100, "#ff0000");

        for centered in [false, true] {
            let outer_bounds = Rc::new(Cell::new(None));
            let logo_bounds = Rc::new(Cell::new(None));
            let media_bounds = Rc::new(Cell::new(None));
            let ob = Rc::clone(&outer_bounds);
            let lb = Rc::clone(&logo_bounds);
            let mb = Rc::clone(&media_bounds);
            let (l, m) = (logo.clone(), media.clone());

            let (_view, vcx) = cx.add_window_view(move |_, _| Harness {
                logo: l,
                media: m,
                centered,
                outer_bounds: ob,
                logo_bounds: lb,
                media_bounds: mb,
            });
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                let _ = window.draw(cx);
            });

            let outer = outer_bounds.get().expect("outer bounds measured");
            let logo_rect = logo_bounds.get().expect("logo bounds measured");
            let media_rect = media_bounds.get().expect("media bounds measured");

            assert!(
                logo_rect.left() < media_rect.left(),
                "logo must sit left of media (centered={centered}): logo={logo_rect:?}, media={media_rect:?}"
            );
            assert!(
                media_rect.left() < logo_rect.right(),
                "media must overlap behind logo right edge (centered={centered}): logo={logo_rect:?}, media={media_rect:?}"
            );
            assert!(
                media_rect.right() <= outer.right() + px(1.0),
                "media must stay inside outer bounds (centered={centered}): outer={outer:?}, media={media_rect:?}"
            );
            if centered {
                let left_margin = f32::from(logo_rect.left() - outer.left());
                let right_margin = f32::from(outer.right() - media_rect.right());
                assert!(
                    left_margin > 20.0 && (left_margin - right_margin).abs() < 4.0,
                    "centered composite should sit centered: left={left_margin}, right={right_margin}"
                );
            } else {
                let left_offset = f32::from(logo_rect.left() - outer.left());
                assert!(
                    left_offset.abs() < 2.0,
                    "left-aligned composite must stay at left edge, got offset {left_offset}"
                );
            }
        }
    }
}
