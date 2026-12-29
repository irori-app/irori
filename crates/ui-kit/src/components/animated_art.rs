//! Pure GPUI artwork placeholders and single-frame animated artwork overlay
//! helpers shared across `irori-ui` and feature crates.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Background, Hsla, Img, IntoElement, ObjectFit, ParentElement as _, Pixels,
    Rems, RenderImage, SharedString, Styled as _, StyledImage as _, div, img, linear_color_stop,
    linear_gradient, rems,
};

/// Overlay a single decoded `RenderImage` frame cleanly over a static art layer.
pub fn animated_frame_overlay(
    frame: Arc<RenderImage>,
    radius: Pixels,
    fit: ObjectFit,
    opacity: f32,
) -> AnyElement {
    let mut el = img(frame)
        .absolute()
        .inset_0()
        .size_full()
        .rounded(radius)
        .object_fit(fit);
    if opacity < 1.0 {
        el = el.opacity(opacity);
    }
    el.into_any_element()
}

/// Static loading surface. In a grid, independent skeleton pulses can keep
/// every visible tile scheduling frames while even one request is pending.
#[derive(Default, IntoElement)]
pub struct Placeholder {
    style: gpui_kit::StyleRefinement,
}

impl gpui_kit::Styled for Placeholder {
    fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
        &mut self.style
    }
}

impl gpui_kit::RenderOnce for Placeholder {
    fn render(self, _: &mut gpui_kit::Window, cx: &mut App) -> impl IntoElement {
        div()
            .w_full()
            .h_4()
            .bg(cx.theme().skeleton)
            .when(crate::surface::is_night(cx), |d| {
                d.bg(crate::surface::night_wash(
                    cx.theme().muted,
                    cx.theme().foreground,
                    0.07,
                ))
            })
            .refine_style(&self.style)
    }
}

/// Fills its parent while art is on its way.
pub fn art_loading() -> AnyElement {
    Placeholder::default().size_full().into_any_element()
}

/// Background for art that does not exist: a quiet diagonal wash, so a game
/// without art reads as designed rather than broken.
pub fn missing_art_fill(cx: &App) -> Background {
    let theme = cx.theme();
    linear_gradient(
        160.,
        linear_color_stop(theme.border, 0.),
        linear_color_stop(theme.muted, 0.7),
    )
}

/// Fills its parent when a game has no art of this kind: the wash with a
/// centred gamepad.
pub fn art_missing(cx: &App) -> AnyElement {
    let theme = cx.theme();
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .bg(missing_art_fill(cx))
        .child(
            Icon::new(IconName::Gamepad2)
                .large()
                .text_color(theme.muted_foreground),
        )
        .into_any_element()
}

/// Side of a program icon on a stand-in cover `width` wide and `ratio`
/// times as tall: about half the cover, most of it on a thumbnail too small
/// for a title.
pub fn icon_side(width: Rems, ratio: f32) -> Rems {
    let short = width.0.min(width.0 * ratio);
    if width.0 < 5. {
        rems(short * 0.75)
    } else {
        rems((short * 0.45).min(8.))
    }
}

/// A stand-in cover `width` wide and `ratio` times as tall with the game's
/// program icon centred on the quiet wash, whole and never stretched, and the
/// title in `text` under it when there is room.
pub fn program_icon_cover(
    icon: Img,
    title: &SharedString,
    width: Rems,
    ratio: f32,
    text: Hsla,
    cx: &App,
) -> AnyElement {
    let side = icon_side(width, ratio);
    let icon = icon.w(side).h(side).object_fit(ObjectFit::Contain);
    if width.0 < 5. {
        return v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .bg(missing_art_fill(cx))
            .child(icon)
            .into_any_element();
    }
    v_flex()
        .size_full()
        .p_3()
        .gap_2()
        .bg(missing_art_fill(cx))
        .child(
            v_flex()
                .flex_1()
                .min_h_0()
                .items_center()
                .justify_center()
                .child(icon),
        )
        .child(
            div()
                .when_else(width.0 < 9., |d| d.text_sm(), |d| d.text_lg())
                .font_bold()
                .line_clamp(3)
                .text_color(text)
                .child(title.clone()),
        )
        .into_any_element()
}
