//! Elevated tonal surfaces, hairline dividers, popover frames, and rounded
//! interactive primitives shared across Irori's desktop and overlay screens.
//!
//! Art-backdrop-backed glass panels (`glass_panel`, `glass_menu_surface`,
//! backdrop path/cache globals) stay in `irori-ui::surface`, which re-exports
//! everything from this module.

mod imprint;
pub use imprint::{Jacket, imprint};

use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, BoxShadow, Div, ElementId, Global, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, Rems, Stateful, StatefulInteractiveElement as _, Styled as _, div, point,
    px, rems,
};

use crate::reduce_transparency;
use crate::style::{ICON_CONTRAST, legible};

/// One resolved name for the shell and its backend-free controls.
pub const NIGHT_NAME: &str = "Irori Night";

pub fn is_night(cx: &App) -> bool {
    cx.theme().theme_name().as_ref() == NIGHT_NAME
}

/// A single opaque background quad. No image layer, shadow or transparent
/// window required. Foreground content remains on the dark end of the wash.
pub fn night_wash(base: Hsla, tint: Hsla, amount: f32) -> gpui_kit::Background {
    gpui_kit::linear_gradient(
        145.,
        gpui_kit::linear_color_stop(base.blend(tint.opacity(amount.clamp(0., 0.21))), 0.),
        gpui_kit::linear_color_stop(base, 0.78),
    )
}

/// Night uses a short vertical rule at the start of a title. It occupies
/// existing padding where possible. No extra focus target or image layer.
pub fn section_rule<T: gpui_kit::Styled>(title: T, cx: &App) -> T {
    if is_night(cx) {
        title.border_l_2().border_color(cx.theme().primary).pl_2()
    } else {
        title
    }
}

/// Top-left corner radius of the desktop shell's main content pane (`Some`
/// while the sidebar is visible), so full-bleed backdrops and sticky top
/// headers clip cleanly to the shell's rounded corner instead of leaking a
/// square 90-degree corner behind the border curve.
#[derive(Default)]
struct ContentTopLeftRadius(Option<Rems>);

impl Global for ContentTopLeftRadius {}

/// Publish the main content pane's top-left corner radius (`Some` while the
/// sidebar is visible and the content pane rounds its top-left corner).
pub fn set_content_top_left_radius(radius: Option<Rems>, cx: &mut App) {
    if cx
        .try_global::<ContentTopLeftRadius>()
        .is_some_and(|current| current.0 == radius)
    {
        return;
    }
    cx.set_global(ContentTopLeftRadius(radius));
}

/// The main content pane's top-left corner radius, if the shell rounds it.
pub fn content_top_left_radius(cx: &App) -> Option<Rems> {
    cx.try_global::<ContentTopLeftRadius>().and_then(|c| c.0)
}

/// Whisper-quiet 1 px hairline color derived from the active theme's ink.
pub fn hairline_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.07 } else { 0.09 };
    theme.foreground.opacity(alpha)
}

/// Slightly stronger hairline for floating panels, popovers, and menus.
pub fn hairline_strong(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.12 } else { 0.14 };
    theme.foreground.opacity(alpha)
}

/// 1 px top specular rim highlight for floating glass surfaces.
pub fn specular_color(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.mode.is_dark() {
        theme.foreground.opacity(0.11)
    } else {
        theme.background.opacity(0.85)
    }
}

/// Translucent neutral hover wash for squircle buttons, menu rows, and list
/// items.
pub fn hover_wash(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.08 } else { 0.06 };
    theme.foreground.opacity(alpha)
}

/// Pressed-state wash slightly stronger than [`hover_wash`].
pub fn active_wash(cx: &App) -> Hsla {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.13 } else { 0.10 };
    theme.foreground.opacity(alpha)
}

/// Horizontal 1 px hairline divider inside a card or menu.
pub fn hairline(cx: &App) -> Div {
    div().w_full().h(px(1.)).bg(hairline_color(cx))
}

/// Vertical 1 px hairline divider separating cells inside a strip.
pub fn hairline_vertical(cx: &App) -> Div {
    div().w(px(1.)).h_full().bg(hairline_color(cx))
}

/// Soft elevation shadow for floating panels, drawers, palettes, and menus.
pub fn elevation_shadow(cx: &App) -> Vec<BoxShadow> {
    if is_night(cx) {
        return vec![BoxShadow {
            color: gpui_kit::black().opacity(0.44),
            offset: point(px(0.), px(5.)),
            blur_radius: px(16.),
            spread_radius: px(-2.),
            inset: false,
        }];
    }
    let dark = cx.theme().mode.is_dark();
    let shadow_ink = if dark {
        cx.theme().background.opacity(0.68)
    } else {
        cx.theme().foreground.opacity(0.16)
    };
    let close_ink = if dark {
        cx.theme().background.opacity(0.42)
    } else {
        cx.theme().foreground.opacity(0.08)
    };
    vec![
        BoxShadow {
            color: shadow_ink,
            offset: point(px(0.), px(16.)),
            blur_radius: px(42.),
            spread_radius: px(-6.),
            inset: false,
        },
        BoxShadow {
            color: close_ink,
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
            inset: false,
        },
    ]
}

/// Unpadded tonal surface card for grouped rows, KPI strips, and inspectors.
pub fn surface_box(cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .rounded(if is_night(cx) {
            theme.radius
        } else {
            theme.radius_lg
        })
        .when_else(
            is_night(cx),
            |d| {
                d.bg(night_wash(theme.secondary, theme.foreground, 0.026))
                    .border_color(hairline_strong(cx))
            },
            |d| d.bg(theme.secondary).border_color(hairline_color(cx)),
        )
        .border_1()
}

/// Padded tonal surface column (`p_4`, `gap_3`) replacing hard-bordered boxes.
pub fn surface(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .p_4()
        .gap_3()
        .rounded(if is_night(cx) {
            theme.radius
        } else {
            theme.radius_lg
        })
        .when_else(
            is_night(cx),
            |d| {
                d.bg(night_wash(theme.secondary, theme.foreground, 0.026))
                    .border_color(hairline_strong(cx))
            },
            |d| d.bg(theme.secondary).border_color(hairline_color(cx)),
        )
        .border_1()
}

/// Subtle recessed surface for nested rows or code/log blocks inside a surface
/// without adding a second heavy card border.
pub fn surface_inset(cx: &App) -> Div {
    let theme = cx.theme();
    let alpha = if theme.mode.is_dark() { 0.45 } else { 0.60 };
    div()
        .rounded(theme.radius)
        .bg(theme.muted.opacity(alpha))
        .border_1()
        .border_color(hairline_color(cx))
}

/// Frosted glass popover container matching Library Display, Filters, and Edit tabs
/// popovers. Use with `Popover::new(...).appearance(false)`.
pub fn popover_frame(content: impl IntoElement, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let is_dark = theme.mode.is_dark();
    let solid = reduce_transparency(cx) || is_night(cx);
    let glass_bg = if solid {
        theme.popover
    } else {
        theme.popover.opacity(if is_dark { 0.95 } else { 0.98 })
    };
    let specular = specular_color(cx);
    v_flex()
        .relative()
        .overflow_hidden()
        .p_3()
        .rounded(rems(0.9))
        .bg(glass_bg)
        .when(is_night(cx), |d| {
            d.bg(night_wash(theme.popover, theme.primary, 0.045))
        })
        .text_color(theme.popover_foreground)
        .border_1()
        .border_color(hairline_strong(cx))
        .shadow(elevation_shadow(cx))
        .child(
            div()
                .absolute()
                .top_0()
                .left(rems(0.85))
                .right(rems(0.85))
                .h(px(1.))
                .bg(specular),
        )
        .child(content)
        .into_any_element()
}

/// Circular colored icon halo (`tone.opacity(0.16)` circle + contrast-checked icon)
/// shared by toasts, tour balloons, popovers, and status banners.
pub fn icon_halo(icon: IconName, tone: Hsla, diameter: Rems, cx: &App) -> Div {
    let theme = cx.theme();
    let fg = legible(tone, &[theme.popover, theme.secondary], ICON_CONTRAST, cx);
    let icon_size = diameter * 0.52;
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(diameter)
        .rounded_full()
        .when(is_night(cx), |d| d.rounded(diameter * 0.27))
        .bg(tone.opacity(0.16))
        .child(Icon::new(icon).size(icon_size).text_color(fg))
}

/// Compact rounded squircle icon button with a translucent hover wash.
pub fn squircle_button(id: impl Into<ElementId>, cx: &App) -> Stateful<Div> {
    let hover = hover_wash(cx);
    let active = active_wash(cx);
    let fg = cx.theme().foreground;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(rems(1.8))
        .rounded(rems(0.55))
        .text_color(cx.theme().muted_foreground)
        .cursor_pointer()
        .hover(move |s| s.bg(hover).text_color(fg))
        .active(move |s| s.bg(active).text_color(fg))
}
